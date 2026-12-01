#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -ne 2 ]; then
    echo "usage: scripts/profile_engine.sh <bench.toml> <out-dir>" >&2
    exit 2
fi

repo_root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
bench=$(realpath "$1")
out_dir=$(realpath -m "$2")
bench_name=$(basename "$bench" .toml)
perf_data_dir=/home/ubuntu/perf-data
perf_data="$perf_data_dir/$bench_name-$(date -u +%Y%m%dT%H%M%SZ).data"

perf_help=$(perf record -h 2>&1 || true)
if [[ "$perf_help" != *"--control"* \
    || "$perf_help" != *"-D, --delay"* \
    || "$perf_help" != *"-1: start with events disabled"* ]]; then
    echo "perf $(perf --version) lacks the required --control FIFO or -D -1 support" >&2
    exit 2
fi

mkdir -p "$out_dir" "$perf_data_dir"
fifo_dir=$(mktemp -d)
control_fifo="$fifo_dir/control"
acknowledgement_fifo="$fifo_dir/ack"
mkfifo "$control_fifo" "$acknowledgement_fifo"

# One profile at a time: a second run must not snapshot settings another run has relaxed.
lock_file="$perf_data_dir/.profile-engine.lock"
exec 9>"$lock_file"
if ! flock -n 9; then
    echo "another profile_engine.sh run holds $lock_file" >&2
    exit 2
fi

old_perf_event_paranoid=$(sysctl -n kernel.perf_event_paranoid)
old_kptr_restrict=$(sysctl -n kernel.kptr_restrict)

sysctls_relaxed=false
restore_sysctls() {
    if [[ "$sysctls_relaxed" != true ]]; then
        return 0
    fi
    local status=0
    sudo sysctl -w "kernel.perf_event_paranoid=$old_perf_event_paranoid" >/dev/null \
        || { echo "failed to restore kernel.perf_event_paranoid" >&2; status=1; }
    sudo sysctl -w "kernel.kptr_restrict=$old_kptr_restrict" >/dev/null \
        || { echo "failed to restore kernel.kptr_restrict" >&2; status=1; }
    sysctls_relaxed=false
    return "$status"
}

restore_settings() {
    local status=$?
    trap - EXIT
    restore_sysctls || status=1
    rm -rf -- "$fifo_dir"
    exit "$status"
}
trap restore_settings EXIT

# Build before relaxing the host-wide perf settings so they stay relaxed only while profiling.
cargo build --release --manifest-path "$repo_root/Cargo.toml" -p payments-bench --bin engine

sysctls_relaxed=true
sudo sysctl -w kernel.perf_event_paranoid=-1
sudo sysctl -w kernel.kptr_restrict=0

PAYMENTS_PERF_CTL_FIFO="$control_fifo" \
PAYMENTS_PERF_ACK_FIFO="$acknowledgement_fifo" \
    perf record -F 999 -D -1 --control="fifo:$control_fifo,$acknowledgement_fifo" \
        -o "$perf_data" -- "$repo_root/target/release/engine" "$bench" "$out_dir/run"

perf report -i "$perf_data" --no-children --sort symbol --stdio > "$out_dir/perf-symbols.txt"
perf report -i "$perf_data" --no-children --sort comm,dso --stdio > "$out_dir/perf-dso.txt"
restore_sysctls
if [[ ! -s "$out_dir/perf-symbols.txt" ]]; then
    echo "perf-symbols.txt is empty" >&2
    exit 1
fi

echo "$perf_data" > "$out_dir/perf-data-path.txt"
echo "perf data: $perf_data"
echo "symbol report: $out_dir/perf-symbols.txt"
echo "DSO report: $out_dir/perf-dso.txt"
