use payments_bench::engine::{run_bench, EngineBenchConfig};
use std::{error::Error, path::PathBuf, process::ExitCode};

const USAGE: &str = "usage: engine <bench.toml> <output-directory>";

fn main() -> ExitCode {
    match execute() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn execute() -> Result<bool, Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let (Some(config_path), Some(output), None) = (args.next(), args.next(), args.next()) else {
        return Err(USAGE.into());
    };
    let config_path = PathBuf::from(config_path);
    let output = PathBuf::from(output);
    let config = EngineBenchConfig::load(&config_path)?;
    run_bench(&config, &config_path, &output)
}
