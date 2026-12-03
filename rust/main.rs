#[cfg(not(all(windows, target_arch = "x86_64")))]
compile_error!("Port Zap currently supports Windows x64.");

mod args;
mod free;

use std::process::ExitCode;

fn main() -> ExitCode {
    match args::parse(std::env::args().skip(1)) {
        Ok(None) => {
            print!("{}", args::HELP);
            ExitCode::SUCCESS
        }
        Ok(Some(options)) if options.free => match free::run(&options, std::io::stdout().lock()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("pz: {error}");
                ExitCode::FAILURE
            }
        },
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
