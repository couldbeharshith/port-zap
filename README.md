# Port Zap

Port Zap (`pz`) inspects local TCP and UDP ports and stops development servers by project. Run it from the checkout you want to clear.

## Install

With Node.js 22.15 or newer, install the same npm package on all supported platforms.

```sh
npm install --global @couldbeharshith/port-zap
pz --help
```

With Rust 1.89 or newer and a native linker, install from crates.io. Use the MSVC build tools on Windows or Xcode Command Line Tools on macOS.

```sh
cargo install port-zap --locked
pz --help
```

| System | Architecture | Supported releases |
| --- | --- | --- |
| Windows | x64, ARM64 | Windows 10/11 on x64, Windows 11 on ARM64 |
| macOS | Intel, Apple Silicon | macOS 15 or newer for packaged builds |
| Linux | x64, ARM64 | TCP/UDP inspection uses procfs. Cleanup requires Linux 5.3 or newer with accessible pidfds. |

The npm package selects the bundled executable for your OS and the architecture of Node.js. On Linux these executables are statically linked. Windows and macOS preview builds are also available from the [release checks](https://github.com/couldbeharshith/port-zap/actions/workflows/release-check.yml).

macOS lists sockets the current user can inspect. On systems without Darwin audit-token signaling, inspection, watch, and `-free` work and cleanup reports the unavailable API. Linux shows endpoints in the current network namespace and associates owners where procfs permissions allow.

## Switch projects

```powershell
cd D:\projects\my-app
pz -dev --dry-run     # See exactly which processes qualify
pz -dev -k           # Review the batch and confirm once
pz -dev -k -f        # Same checks, skip the prompt
```

Use `pz -dev -a -k` to review eligible servers across all projects in your current OS session. `--all` is the long spelling of `-a`. The preview includes process names, PIDs, ports and project paths. Stopping a process closes every connection it owns.

**Project scope.** Port Zap finds the nearest project marker, such as `.git`, `package.json` or `pyproject.toml`, for both your current directory and the server’s working directory. From a Git root, cleanup includes packages such as `frontend` and `backend`. From a package with its own marker, cleanup stays in that package. Nested Git repositories have their own scope. Without a marker, the working directories must match exactly.

**Server recognition.** Bulk cleanup requires a listening TCP socket and a recognizable server command. Supported examples include Next.js, Vite, Uvicorn, FastAPI, Flask, Django, `python -m http.server`, and project-local entry points such as `node server.js` and `python app.py`. Running `pz -dev` gives a broader inspection view that includes development runtimes, shared services and common ports. Use `--dry-run` for the actual cleanup list.

## Inspect ports

| Command | Result |
| --- | --- |
| `pz` | List local TCP and UDP endpoints |
| `pz 3000,8000 -d -tree` | Show owners, addresses, command lines and related processes |
| `pz -r 3000-9000 -tcp -l` | Find TCP listeners in an inclusive range |
| `pz -p "node*" -e` | Find established connections by process name |
| `pz -py -uvicorn -w -i 2` | Watch matching Python or Uvicorn processes every two seconds |
| `pz -dev -w -json` | Stream one JSON snapshot per line with opened and closed groups |
| `pz 8000 -free` | Find a port at or above 8000 bindable on both TCP and UDP |
| `pz 8000 -k` | Review eligible owners of this specific port, across projects |

Filters combine with AND. Runtime selectors (`-node`, `-py`, `-uvicorn`) combine with OR. Press Ctrl+C to end a watch. A free-port result reflects the moment of the bind check.

## What cleanup verifies

Port Zap checks account, session, executable, process creation time, system process status, and service ownership. Windows checks the active service list. macOS checks launchd services. Linux protects managed services and checks the caller's UID, POSIX session, and namespaces. Port Zap also protects the invoking shell and its ancestors, known system and desktop processes, and shared infrastructure such as Docker and common databases. An inaccessible identity is skipped. Run it as your usual development user.

After confirmation, Port Zap rechecks the selected endpoint. Windows stops through a retained process handle. macOS uses a retained audit token, and Linux signals through a retained pidfd. In dev mode, a recognized Uvicorn `--reload` supervisor can share its socket with one directly verified worker. Both appear in the preview. An ambiguous worker blocks that cleanup.

Termination is immediate. Port Zap checks the affected ports afterward and reports a port that stays busy or has been reclaimed. If a supervisor keeps restarting a server, stop it in its original terminal with Ctrl+C. For unrecognized servers, inspect the owner with `pz PORT -d` before choosing an explicit port cleanup.

| Exit code | Meaning |
| --- | --- |
| `0` | Completed, no matches, or cancelled at the prompt |
| `1` | Error, an intended target was skipped, or a checked port remains busy |
| `2` | Invalid arguments |
| `130` | Interrupted |

## Development

```powershell
py -3 -m pip install -r tests/requirements.txt
cargo test --locked
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
```


On macOS and Linux, install the fixtures with `python3 -m pip install -r tests/requirements.txt` and run the same Cargo checks. Set `PZ_TEST_PYTHON` to select a specific interpreter. Run Linux cleanup tests as a regular user. Set `PZ_TEST_REQUIRE_LINUX_CLEANUP=1` or `PZ_TEST_REQUIRE_MACOS_CLEANUP=1` to require the cleanup fixtures on those systems.

The [release checks](https://github.com/couldbeharshith/port-zap/actions/workflows/release-check.yml) verify the native builds and install the same npm tarball on all six targets. See the [release guide](packaging/RELEASING.md) for distribution details.


The historical Windows benchmark report records the Rust port’s performance against the retired Python CLI and links to the original benchmark harness. [Windows benchmark results](benchmarks/WINDOWS-X64.md)
