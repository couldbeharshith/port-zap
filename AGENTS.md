# Port Zap

Port Zap (`pz`) is a local CLI for inspecting TCP and UDP endpoints and stopping verified development servers on x64 and ARM64 Windows, macOS, and Linux. The primary workflow is `pz -dev -k` from the project to clear.

## Code map

The Rust binary lives in `rust/`. Build with `cargo build --release --locked` and verify with `cargo test --locked`, `cargo fmt --check`, and `cargo clippy --locked --all-targets -- -D warnings`. Install the fixture dependency from `tests/requirements.txt` before running integration tests.

The Rust entry point and parser are in `rust/main.rs` and `rust/args.rs`. Endpoint enumeration, metadata and filtering live in `rust/inspect.rs`, output in `rust/display.rs`, and bind probing in `rust/free.rs`. Project and command verification live in `rust/projects.rs` and `rust/recognition.rs`. Keep cleanup policy in `rust/cleanup.rs` and raw Windows calls in `rust/windows.rs`. Rust CLI integration tests live in `tests/windows_cli.rs`.

Darwin and Linux native calls live in `rust/macos.rs`, `rust/linux.rs`, and their sibling subdirectories. Native CLI integration tests live in `tests/windows_cli.rs` and `tests/unix_cli.rs`. The universal npm package in `packaging/npm/` bundles all six release executables. Other binary formats are staged per target.

## CLI contract

- Inspection is read-only. `-dev` includes common development ports and runtime labels. `-dev --dry-run` uses the same target planning as cleanup and bypasses termination. `-f` skips only the confirmation and requires `-k`.
- Preserve exact, case-insensitive flag spellings and aliases, comma- or space-separated ports, inclusive port ranges and process-name globs. Filters combine with AND, with OR across `-node`, `-py` and `-uvicorn`. Keep argument validation ahead of process handling.
- Keep JSON stdout machine-readable. A regular snapshot is an array. Watch and tree modes wrap rows in `Ports`, with `Opened` and `Closed` for watch and `Trees` for tree mode. Watch emits one JSON object per line. Keep terminal control characters escaped in text output from process metadata.
- `-free` checks exclusive binds for the selected protocols on IPv4 and IPv6 where available. A successful probe describes availability at that moment. Preserve exit codes `0` for success, cancellation or no matches, `1` for an operational failure, skipped target or busy port, `2` for invalid arguments, and `130` for interruption.

## Cleanup invariants

- Bulk dev cleanup requires a recognizable app command and a TCP listener. A display label, common port, outbound connection or general runtime name is insufficient. Other cleanup modes default to TCP listeners and UDP bindings. `-e` explicitly selects established TCP owners outside dev cleanup. An unrecognized owner requires an explicit port or exact process name.
- Derive scope from the caller's working directory and the target's resolved project. A Git root includes its packages while a nested checkout stays separate. Without a marker, compare working directories exactly. Reject ambiguous project paths and cross-project launch arguments. `-a` and `--all` widen project scope within the caller's OS session.
- Fail closed on missing or changed process identity, access errors or lost endpoint ownership. Preserve the protections for the current account and session, shell ancestry, critical processes, active Windows services, protected executables and shared infrastructure. Apply them even with an explicit port or `-f`.
- Hold and reuse the Windows process handle from preview through termination. Recheck identity, eligibility and the selected endpoint immediately before stopping. The Uvicorn `--reload` case previews one verified direct worker and revalidates it before stopping. Report remaining owners or failed exclusive binds without following replacement processes.
- On macOS, retain and recheck the target's audit token and use identity-bound signaling. If the API is unavailable or the same-account audit session cannot be verified, refuse cleanup. Protect launchd services, processes direct-parented by launchd, and system or privileged processes.
- On Linux, retain a pidfd through termination. Verify the same unprivileged account, POSIX session, and namespaces. Protect managed services, system or privileged processes, and processes directly parented by init.

## Development and verification

- Use native runners for process and socket integration tests. Install the Uvicorn fixture with `py -3 -m pip install -r tests/requirements.txt` on Windows or `python3 -m pip install -r tests/requirements.txt` on macOS and Linux, then run `cargo test --locked` from the repo root.
- Exercise the checkout with `cargo run --locked -- --help`. When checking an installed command or local launcher, run from a separate project directory and verify the caller's working directory, arguments and exit status pass through.
- Use disposable loopback listeners with OS-assigned ports for termination tests. With existing processes, use inspection or `--dry-run`. For changes to cleanup or recognition, test both eligibility and refusal, especially PID reuse, endpoint handoff and neighboring or nested projects.
- Keep native calls in the operating system backend. Keep CLI help and the README in sync with user-visible changes, and comments focused on platform behavior or safety rationale.
