# Port Zap

Port Zap is a Windows CLI for inspecting local TCP and UDP ports and stopping development servers by project. Run it from the checkout you want to clear before starting your next app.

## Install on Windows x64

### npm, pnpm, or Bun

Choose one command. The package installs the native `pz` executable.

```powershell
npm install -g @couldbeharshith/port-zap
pnpm add -g @couldbeharshith/port-zap
bun add -g @couldbeharshith/port-zap
```

Open a new terminal and run `pz --help`. [Package on npm](https://www.npmjs.com/package/@couldbeharshith/port-zap)

If npm returns a 404 for the package name, install version 0.1.0 directly from the npm registry tarball.

```powershell
npm install -g https://registry.npmjs.org/@couldbeharshith/port-zap/-/port-zap-0.1.0.tgz
```

### Portable ZIP

Sign in to GitHub, open the latest successful run on `main`, and download **port-zap-windows-x64** under **Artifacts**. The ZIP contains `pz.exe`, its SHA-256 checksum, a quick guide, and dependency notices. The executable runs without Python, Rust, or a separate Visual C++ Redistributable install. [Windows x64 builds](https://github.com/couldbeharshith/port-zap/actions/workflows/windows-x64.yml?query=branch%3Amain+is%3Asuccess)

Extract the ZIP and open PowerShell in the extracted folder.

```powershell
$expected = (Get-Content .\pz.exe.sha256 -Raw).Trim()
if ((Get-FileHash .\pz.exe -Algorithm SHA256).Hash -ne $expected) {
    throw 'Port Zap checksum mismatch'
}
.\pz.exe --help
```

For a per-user installation and examples you can run from your own projects, see the [quick guide](QUICKSTART.md).

### Install with Cargo from Git

This install requires Rust 1.89 or newer and the x64 MSVC build tools.

```powershell
cargo install --locked --git https://github.com/couldbeharshith/port-zap.git --branch main
pz --help
```

### Install a preview package

Download **port-zap-distribution-preview** from the same workflow run. Extract it, open the version folder in PowerShell, and choose one command for the 0.1.0 preview.

| Manager | Local install |
| --- | --- |
| uv | `uv tool install .\port_zap-0.1.0-py3-none-win_amd64.whl` |
| pip | `py -3 -m pip install .\port_zap-0.1.0-py3-none-win_amd64.whl` |

### Registry commands after publication

WinGet submission and publication to crates.io and PyPI are pending.

| Manager | Install |
| --- | --- |
| WinGet | `winget install --id CouldBeHarshith.PortZap --exact --source winget` |
| Cargo | `cargo install port-zap --locked` |
| uv | `uv tool install port-zap` |
| pip | `py -3 -m pip install port-zap` |

Each binary package carries the Rust executable. See the [distribution guide](packaging/RELEASING.md) for PATH setup and release details.

## Build from source

With Rust 1.89 or newer and the x64 MSVC build tools, run the following from the checkout.

```powershell
cargo build --release --locked
.\target\release\pz.exe --help
```

Run the executable by its full path from the project you want to inspect or clear. If you previously installed the now-retired Python CLI, remove it from its original environment before switching to the Rust executable. In PowerShell, use `Get-Command pz` to confirm which installation your shell resolves.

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
py -3 -m pip install -r tests/requirements.txt
cargo test --locked
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
```

The Rust suite runs the compiled CLI against disposable listeners, including a real Uvicorn reload supervisor and worker. Install the fixture requirements with the interpreter selected by `py -3` before running Cargo tests. To use a different interpreter for the fixtures, set `PZ_TEST_PYTHON` to its executable path.

To stage the same files as the CI artifact locally, put cargo-about 0.9.3 on PATH and run `pwsh -NoProfile -File packaging/stage-windows-x64.ps1`. The files appear in `target/port-zap-windows-x64` after the executable passes its smoke tests.

The historical Windows benchmark report records the Rust port’s performance against the retired Python CLI and links to the original benchmark harness. [Windows benchmark results](benchmarks/WINDOWS-X64.md)
