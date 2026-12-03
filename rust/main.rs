#[cfg(not(all(windows, target_arch = "x86_64")))]
compile_error!("Port Zap currently supports Windows x64.");

mod args;
mod cleanup;
mod display;
mod free;
mod inspect;
mod windows;

use std::process::ExitCode;

fn inspect_cli(options: &args::Options) -> std::io::Result<ExitCode> {
    if options.kill {
        return cleanup::run(options);
    }
    let (send, interrupt) = std::sync::mpsc::channel();
    if options.watch {
        ctrlc::set_handler(move || {
            let _ = send.send(());
        })
        .map_err(std::io::Error::other)?;
    }
    run_snapshots(
        options,
        || inspect::snapshot(options),
        || {
            interrupt
                .recv_timeout(std::time::Duration::from_secs(options.interval))
                .is_ok()
        },
        &mut std::io::stdout().lock(),
    )
}

fn run_snapshots(
    options: &args::Options,
    mut snapshot: impl FnMut() -> std::io::Result<inspect::Snapshot>,
    mut interrupted: impl FnMut() -> bool,
    out: &mut impl std::io::Write,
) -> std::io::Result<ExitCode> {
    let mut previous = None;
    loop {
        let snapshot = snapshot()?;
        previous = Some(display::show(options, &snapshot, previous.as_ref(), out)?);
        if !options.watch {
            return Ok(ExitCode::SUCCESS);
        }
        if interrupted() {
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
