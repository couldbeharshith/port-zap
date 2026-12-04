# Port Zap

Port Zap is a Windows CLI for inspecting local TCP and UDP ports and stopping development servers by project. Run it from the checkout you want to clear before starting your next app.

## Download for Windows x64

Sign in to GitHub, open the latest successful run for the branch you want to try, and download **port-zap-windows-x64** under **Artifacts**. The ZIP contains `pz.exe`, its SHA-256 checksum, a quick guide, and dependency notices. The executable runs without Python, Rust, or a separate Visual C++ Redistributable install. [Windows x64 builds](https://github.com/couldbeharshith/port-zap/actions/workflows/windows-x64.yml)

Extract the ZIP and open PowerShell in the extracted folder.

```powershell
$expected = (Get-Content .\pz.exe.sha256 -Raw).Trim()
if ((Get-FileHash .\pz.exe -Algorithm SHA256).Hash -ne $expected) {
    throw 'Port Zap checksum mismatch'
}
.\pz.exe --help
```

For a per-user installation and examples you can run from your own projects, see the [quick guide](QUICKSTART.md).

The branch also builds preview packages for WinGet, npm, pnpm, Bun, pip, and uv. See the [distribution guide](packaging/RELEASING.md) for preview downloads and the planned registry commands.

## Build from source

With Rust 1.89 or newer and the x64 MSVC build tools, run the following from the checkout.

```powershell
cargo build --release --locked
.\target\release\pz.exe --help
```

Run the executable by its full path from the project you want to inspect or clear. Python is required for the reference CLI and the test server fixtures. The Rust executable uses the native Windows APIs for endpoint ownership, process handles and exclusive socket binds.

## Install the Python reference CLI

From the repository directory, install with Python 3.10 or newer. The package installs the `pz` command and its runtime dependency, `psutil`.

```powershell
py -3 -m pip install .
pz --help
```

To run from a checkout, install `psutil` in your Python environment and invoke `py -3 path\to\pz.py`. A batch launcher on your PATH can call that file by its absolute path. Run the launcher from the project you want to inspect or clear.

## Switch projects

```powershell
cd D:\projects\my-app
pz -dev --dry-run     # See exactly which processes qualify
pz -dev -k           # Review the batch and confirm once
pz -dev -k -f        # Same checks, skip the prompt
```

Use `pz -dev -a -k` to review eligible servers across all projects in your Windows session. `--all` is the long spelling of `-a`. The preview includes process names, PIDs, ports and project paths. Stopping a process closes every connection it owns.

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

Port Zap checks account, Windows session, executable, process creation time, critical-process status and active service ownership. It protects the invoking shell and its ancestors, known system and desktop processes, and shared infrastructure such as Docker and common databases. An inaccessible identity is skipped. Run it as your usual development user.

After confirmation, Port Zap rechecks the selected endpoint and terminates through a handle held since the preview. In dev mode, a recognized Uvicorn `--reload` supervisor can share its socket with one directly verified worker. Both appear in the preview. An ambiguous worker blocks that cleanup.

Termination is immediate. Port Zap checks the affected ports afterward and reports a port that stays busy or has been reclaimed. If a supervisor keeps restarting a server, stop it in its original terminal with Ctrl+C. For unrecognized servers, inspect the owner with `pz PORT -d` before choosing an explicit port cleanup.

| Exit code | Meaning |
| --- | --- |
| `0` | Completed, no matches, or cancelled at the prompt |
| `1` | Error, an intended target was skipped, or a checked port remains busy |
| `2` | Invalid arguments |
| `130` | Interrupted |

## Development

```powershell
py -3 -m pip install -e ".[test]"
py -3 -m unittest discover -s tests -v
cargo test --locked
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
```

The Rust suite includes the same cleanup scenarios as the Python suite. It runs the compiled CLI against disposable listeners, including a real Uvicorn reload supervisor and worker. Install the Python test extra with the interpreter selected by `py -3` before running Cargo tests. To use a different interpreter for the Rust fixtures, set `PZ_TEST_PYTHON` to its executable path.

To stage the same files as the CI artifact locally, put cargo-about 0.9.3 on PATH and run `pwsh -NoProfile -File packaging/stage-windows-x64.ps1`. The files appear in `target/port-zap-windows-x64` after the executable passes its smoke tests.

To compare the Python CLI with a Windows x64 release build, run `py -3 benchmarks/compare.py`. The benchmark checks responses and times inspection, watch, free-port search, confirmation, refusal and termination against disposable fixtures. Node selector timing also runs when Node.js is on PATH. The default is seven measured samples per implementation and workload after warm-up. Use `--samples` to change the count, `--baseline PATH` to include an earlier Rust release, and `--output FILE` to save median and p95 timings. The watch refresh interval includes the configured wait. See the [Windows benchmark results](benchmarks/WINDOWS-X64.md) for executable locations, timings and limitations.

The Windows integration tests launch disposable loopback listeners. Source files live in `src/` and install as the `port_zap` Python package. Project matching lives in `src/projects.py`, command recognition in `src/processes.py`, and termination policy in `src/safety.py`. The `src/cleanup.py` module handles preview, confirmation, revalidation and port verification. Native Windows calls are confined to `src/windows.py`.
