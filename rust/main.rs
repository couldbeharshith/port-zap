#[cfg(not(all(windows, target_arch = "x86_64")))]
compile_error!("Port Zap currently supports Windows x64.");

mod args;
mod display;
mod free;
mod inspect;

use std::process::ExitCode;

fn inspect_cli(options: &args::Options) -> std::io::Result<ExitCode> {
    if options.kill {
        return Err(std::io::Error::other("cleanup is pending in the Rust port"));
    }
    let (send, interrupt) = std::sync::mpsc::channel();
    if options.watch {
        ctrlc::set_handler(move || {
            let _ = send.send(());
        })
        .map_err(std::io::Error::other)?;
    }
    let mut previous = None;
    loop {
        let snapshot = inspect::snapshot(options)?;
        previous = Some(display::show(
            options,
            &snapshot,
            previous.as_ref(),
            &mut std::io::stdout().lock(),
        )?);
        if !options.watch {
            return Ok(ExitCode::SUCCESS);
        }
        if interrupt
            .recv_timeout(std::time::Duration::from_secs(options.interval))
            .is_ok()
        {
            return Ok(ExitCode::from(130));
        }
    }
}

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
        Ok(Some(options)) => match inspect_cli(&options) {
            Ok(code) => code,
            Err(err) if err.kind() == std::io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("pz: {err}");
                ExitCode::FAILURE
            }
        },
        Err(error) => {
            eprintln!("pz: error: {error}");
            ExitCode::from(2)
        }
    }
}
