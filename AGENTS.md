# Port Zap

Port Zap (`pz`) is a local Windows CLI for inspecting TCP and UDP endpoints and stopping verified development servers. The primary workflow is `pz -dev -k` from the project to clear. The package requires Python 3.10 or newer and uses `psutil` as its sole runtime dependency.

## Code map

The Windows x64 Rust binary lives in `rust/`. Build with `cargo build --release --locked` and verify with `cargo test --locked`, `cargo fmt --check`, and `cargo clippy --locked --all-targets -- -D warnings`. Install the Python test extra for the real server fixtures before running either suite.

The Rust entry point and parser are in `rust/main.rs` and `rust/args.rs`. Endpoint enumeration, metadata and filtering live in `rust/inspect.rs`, output in `rust/display.rs`, and bind probing in `rust/free.rs`. Project and command verification live in `rust/projects.rs` and `rust/recognition.rs`. Keep cleanup policy in `rust/cleanup.rs` and raw Windows calls in `rust/windows.rs`. Rust CLI integration tests live in `tests/windows_cli.rs`.

| File | Responsibility |
| --- | --- |
| `pz.py`, `src/cli.py` | Source and installed entry points, command dispatch, exit handling |
| `src/arguments.py` | Flag aliases, input validation, incompatible modes and CLI help |
| `src/ports.py`, `src/display.py` | Endpoint snapshots, filtering and exclusive bind probes. Table, detail, tree, watch and JSON output live in `src/display.py`. |
| `src/processes.py`, `src/projects.py` | Process metadata, server recognition and project boundaries |
| `src/safety.py`, `src/cleanup.py` | Eligibility, target planning, confirmation, revalidation, termination and port verification |
| `src/windows.py` | Native process handles, session and console checks, active service enumeration |
| `pyproject.toml` | Packaging, the `pz` console entry point, the `src/` to `port_zap` package mapping, dependencies and Ruff settings |

## CLI contract

- Inspection is read-only. `-dev` includes common development ports and runtime labels. `-dev --dry-run` uses the same target planning as cleanup and bypasses termination. `-f` skips only the confirmation and requires `-k`.
- Preserve exact, case-insensitive flag spellings and aliases, comma- or space-separated ports, inclusive port ranges and process-name globs. Filters combine with AND, with OR across `-node`, `-py` and `-uvicorn`. Keep argument validation ahead of process handling.
- Keep JSON stdout machine-readable. A regular snapshot is an array. Watch and tree modes wrap rows in `Ports`, with `Opened` and `Closed` for watch and `Trees` for tree mode. Watch emits one JSON object per line. Keep terminal control characters escaped in text output from process metadata.
- `-free` checks exclusive binds for the selected protocols on IPv4 and IPv6 where available. A successful probe describes availability at that moment. Preserve exit codes `0` for success, cancellation or no matches, `1` for an operational failure, skipped target or busy port, `2` for invalid arguments, and `130` for interruption.

## Cleanup invariants

- Bulk dev cleanup requires a recognizable app command and a TCP listener. A display label, common port, outbound connection or general runtime name is insufficient. Other cleanup modes default to TCP listeners and UDP bindings. `-e` explicitly selects established TCP owners outside dev cleanup. An unrecognized owner requires an explicit port or exact process name.
- Derive scope from the caller's working directory and the target's resolved project. A Git root includes its packages while a nested checkout stays separate. Without a marker, compare working directories exactly. Reject ambiguous project paths and cross-project launch arguments. `-a` and `--all` widen project scope within the caller's Windows session.
- Fail closed on missing or changed process identity, access errors or lost endpoint ownership. Preserve the protections for the current account and session, shell ancestry, critical processes, active Windows services, protected executables and shared infrastructure. Apply them even with an explicit port or `-f`.
- Hold and reuse the Windows process handle from preview through termination. Recheck identity, eligibility and the selected endpoint immediately before stopping. The Uvicorn `--reload` case previews one verified direct worker and revalidates it before stopping. Report remaining owners or failed exclusive binds without following replacement processes.

## Development and verification

- Use Windows for process and socket integration tests. Run `py -3 -m unittest discover -s tests -v` from the repo root. Install with `py -3 -m pip install -e ".[test]"` in a development environment to include the Uvicorn reload test.
- Exercise the checkout with `py -3 pz.py --help`. When checking an installed command or local launcher, run from a separate project directory and verify the caller's working directory, arguments and exit status pass through.
- Use disposable loopback listeners with OS-assigned ports for termination tests. With existing processes, use inspection or `--dry-run`. For changes to cleanup or recognition, test both eligibility and refusal, especially PID reuse, endpoint handoff and neighboring or nested projects.
- Keep native calls in `src/windows.py`, CLI help and the README in sync with user-visible changes, and comments focused on Windows behavior or safety rationale. Use the repository's Ruff configuration (`ruff check .` and `ruff format --check .`).
