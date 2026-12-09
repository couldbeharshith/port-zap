#[cfg(not(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
)))]
compile_error!("Port Zap supports Windows x64 and macOS ARM64.");

mod args;
#[cfg(windows)]
mod cleanup;
mod display;
mod free;
mod inspect;
#[cfg_attr(windows, path = "windows.rs")]
#[cfg_attr(target_os = "macos", path = "macos.rs")]
mod platform;

use std::{
    io::{self, Write},
    process::ExitCode,
    time::{Duration, Instant},
};

fn inspect_cli(options: &args::Options) -> std::io::Result<ExitCode> {
    if !options.watch {
        platform::exit_on_interrupt()?;
        if options.free {
            free::run(options, io::stdout().lock())?;
        } else if options.kill {
            #[cfg(windows)]
            return cleanup::run(options);
            #[cfg(target_os = "macos")]
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "cleanup unavailable on macOS",
            ));
        } else {
            let snapshot = inspect::snapshot(options)?;
            display::show(
                options,
                &snapshot,
                None,
                &mut io::BufWriter::new(io::stdout().lock()),
            )?;
        }
        return Ok(ExitCode::SUCCESS);
    }
    let (send, interrupt) = std::sync::mpsc::channel();
    ctrlc::set_handler(move || {
        let _ = send.send(());
    })
    .map_err(io::Error::other)?;
    run_snapshots(
        options,
        || inspect::snapshot(options),
        |delay| interrupt.recv_timeout(delay).is_ok(),
        &mut io::BufWriter::new(io::stdout().lock()),
    )
}

fn run_snapshots(
    options: &args::Options,
    mut snapshot: impl FnMut() -> std::io::Result<inspect::Snapshot>,
    mut interrupted: impl FnMut(Duration) -> bool,
    out: &mut impl std::io::Write,
) -> std::io::Result<ExitCode> {
    let interval = Duration::from_secs(options.interval);
    let mut previous = None;
    loop {
        let start = Instant::now();
        let snapshot = snapshot()?;
        previous = Some(display::show(options, &snapshot, previous.as_ref(), out)?);
        // Schedule from frame start; skip missed ticks after a slow snapshot.
        let delay = interval.checked_sub(start.elapsed()).unwrap_or(interval);
        if interrupted(delay) {
            return Ok(ExitCode::from(130));
        }
    }
}

fn main() -> ExitCode {
    let argv = std::env::args_os()
        .skip(1)
        .map(|arg| {
            arg.into_string()
                .map_err(|_| "invalid Unicode argument".to_owned())
        })
        .collect::<Result<Vec<_>, _>>();
    let result = match argv.and_then(args::parse) {
        Ok(None) => io::stdout()
            .lock()
            .write_all(args::HELP.as_bytes())
            .map(|()| ExitCode::SUCCESS),
        Ok(Some(options)) => inspect_cli(&options),
        Err(error) => {
            eprintln!("pz: error: {}", display::safe(&error));
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(code) => code,
        Err(err) if err.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("pz: {}", display::safe(&err.to_string()));
            ExitCode::FAILURE
        }
    }
}
