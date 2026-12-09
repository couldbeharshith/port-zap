# Port Zap quick guide

## Run from any project

On Apple Silicon macOS, extract the ARM64 archive, verify the executable, and put it on your PATH:

```sh
tar -xzf port-zap-macos-arm64.tar.gz
cd port-zap-macos-arm64
shasum -a 256 -c pz.sha256
mkdir -p "$HOME/.local/bin"
install -m 755 pz "$HOME/.local/bin/pz"
export PATH="$HOME/.local/bin:$PATH"
cd ~/projects/my-app
pz -dev --dry-run
```

Add the PATH line to your shell startup file to keep it in new terminals. Inspect with `pz -dev` on macOS versions without audit-token signaling.

Once you have extracted the Windows ZIP for your architecture, keep `pz.exe` somewhere convenient. This PowerShell example copies it to a per-user folder on the system drive.

```powershell
$bin = Join-Path $env:LOCALAPPDATA 'Programs\PortZap'
New-Item -ItemType Directory -Force $bin | Out-Null
Copy-Item .\pz.exe $bin
Set-Location D:\projects\my-app
& "$bin\pz.exe" -dev --dry-run
```

Replace `D:\projects\my-app` with your project directory. To use the short `pz` command in any terminal, add the executable's folder to your user **Path** in Windows' **Environment Variables** dialog. Open a new terminal and run `Get-Command pz` in PowerShell to confirm that it resolves to your copy.

Run cleanup from the project you want to clear.

## Stop development servers

| Command | What it does |
| --- | --- |
| `pz -dev --dry-run` | Preview this project's eligible servers |
| `pz -dev -k` | Review and confirm cleanup for this project |
| `pz -dev -k -f` | Clean up this project without prompting |
| `pz -dev -a --dry-run` | Preview eligible servers across projects |
| `pz -dev --all -k` | Review and confirm cleanup across projects in your current session |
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
