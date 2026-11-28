# Project Progress

## Current State

- Design: approved, reviewed through three adversarial rounds, final review score 9/10.
- Repository setup: complete locally.
- Implementation: not started.
- Authoritative benchmark machine: Apple M4, 24 GB RAM, macOS.

## Active Increment

**Stage 00: feasibility and related-systems spike**

Status: Not started.

### Objective

Verify the current Commonware crate and the separate legacy benchmark harness, research the safety/performance differences among Commonware, Circle Gateway, and TigerBeetle, and decide whether a partial current-Bajillion adapter is feasible.

### Preliminary read-only findings to reproduce

- `commonware-clearing` v2026.11.0 requires Rust 1.95 or newer and is ALPHA.
- Merged PR #5591 provides protocol helpers and end-to-end tests but no clearing benchmark target.
- The published benchmark harness is on closed, unmerged PR #4664 at commit `dd6d60c`, fetchable through `refs/pull/4664/head`, and uses an older API.
- Its direct `cargo bench` path hard-codes 16 worker threads. Stage 00 must use `publication.py --workers 4` or leave the 16-thread path unexecuted and record the safety deviation.
- Most current operator and validator check/settle helpers are store-free; the validator's final apply path uses QMDB. This suggests a partial adapter may be feasible, but no adapter has been built.

### Completion gate

Record all of:

1. A pinned successful smoke run through the merged crate's end-to-end tests, or complete reproducible blocker evidence.
2. A pinned attempt at the legacy PR #4664 harness using `publication.py --workers 4` and its smallest safe fixture, labeled as historical and unpublished. If that wrapper cannot cover the required path, record the hard-coded 16-worker requirement without running it.
3. A source-backed comparison of Commonware, Circle Gateway, and TigerBeetle covering fast path, settlement representation, safety guarantees, published measurements, and missing measurements.
4. A go/no-go recommendation for a partial current-Bajillion adapter, including the treatment of QMDB application.

### Non-goals

- Do not scaffold the controlled benchmark workspace.
- Do not implement settlement strategies.
- Do not implement the Bajillion adapter during this stage.
- Do not add durable storage, saturation tests, Circle traffic, or optimizations.
- Do not use paid cloud resources.

## Completed Increments

- Repository design and agent execution contract.

## Deviations

- The merged current Commonware crate has no official clearing benchmark target. Stage 00 now uses current end-to-end tests for smoke evidence and the unmerged PR #4664 harness only for labeled historical replication.

