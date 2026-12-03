# Port Zap quick guide

For the Rust CLI on Windows x64, build with `cargo build --release --locked` and run `target\release\pz.exe` by its full path from your project. The examples below use `pz` for the executable on PATH.

Run `pz` in PowerShell or Command Prompt. To run directly from a checkout with `psutil` installed, use `py -3 path\to\pz.py` with the same options. Run cleanup from the project you want to clear.

## Stop development servers

| Command | What it does |
| --- | --- |
| `pz -dev --dry-run` | Preview this project's eligible servers |
| `pz -dev -k` | Review and confirm cleanup for this project |
| `pz -dev -k -f` | Clean up this project without prompting |
| `pz -dev -a --dry-run` | Preview eligible servers across projects |
| `pz -dev --all -k` | Review and confirm cleanup across projects in your Windows session |
| `pz 3000 -k` | Review and confirm stopping an eligible owner of port 3000 |

Dev cleanup targets recognized TCP servers. `-f` skips the prompt only. All safety checks still apply. Stopping a process closes every connection it owns.

## Inspect, watch, and find ports

| Command | What it does |
| --- | --- |
| `pz` | List local TCP and UDP endpoints |
| `pz -dev` | Inspect common dev ports and recognized runtimes |
| `pz 3000,8000 -d -tree` | Show endpoint details and related processes. Spaces or repeated `--port` flags also work. |
| `pz -r 3000-9000 -tcp -l` | Show TCP listeners in an inclusive range |
| `pz -udp` | Show UDP bindings |
| `pz -p "node*" -e` | Show established TCP connections for matching process names |
| `pz -node -py -uvicorn -w -i 2` | Watch matching Node.js, Python, or Uvicorn/FastAPI endpoints every two seconds. Press Ctrl+C to stop. |
| `pz -dev -w -json` | Stream one JSON snapshot per refresh. Omit `-w` for a single snapshot. |
| `pz 8000 -free` | Find the next port bindable on TCP and UDP, starting at 8000. The default start is 1024. Add `-tcp` or `-udp` to check one protocol, or `-json` for JSON. |
| `pz --help` | Show all flags and aliases |

Filters combine with AND, except `-node`, `-py`, and `-uvicorn`, which match any selected runtime. Cleanup and dry runs use text output and run once.
