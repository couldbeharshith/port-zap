#[cfg(not(all(windows, target_arch = "x86_64")))]
compile_error!("Port Zap currently supports Windows x64.");

mod args;

use std::process::ExitCode;

fn main() -> ExitCode {
    match args::parse(std::env::args().skip(1)) {
        Ok(None) => {
            print!("{}", args::HELP);
            ExitCode::SUCCESS
        }
        Ok(Some(_)) => {
            eprintln!("pz: endpoint inspection is pending in the Rust port");
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("pz: error: {error}");
            ExitCode::from(2)
        }
    }
}
