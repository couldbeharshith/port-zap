# Windows x64 distribution

The npm package is `@couldbeharshith/port-zap`. The crate and PyPI project use `port-zap`, and the command is `pz`. The npm tarball and Python wheel carry the same `pz.exe` as the ZIP. Cargo compiles the executable on the user's machine and requires Rust and the x64 MSVC build tools.

## Registry install commands

| Manager | Command |
| --- | --- |
| WinGet | `winget install --id CouldBeHarshith.PortZap --exact --source winget` |
| Cargo | `cargo install port-zap --locked` |
| npm | `npm install -g @couldbeharshith/port-zap` |
| pnpm | `pnpm add -g @couldbeharshith/port-zap` |
| Bun | `bun add -g @couldbeharshith/port-zap` |
| uv | `uv tool install port-zap` |
| pip | `py -3 -m pip install port-zap` |

npm and crates.io are live. WinGet and PyPI are pending. Open a new terminal after installing and check `pz --help`. With pip, `pz.exe` goes into the selected Python environment's Scripts directory. Activate that environment or put its Scripts directory on PATH. With uv, run `uv tool update-shell` if its tool directory is missing from PATH.

## Try a branch build

Sign in to GitHub and download `port-zap-distribution-preview` from a successful [Windows x64 workflow run](https://github.com/couldbeharshith/port-zap/actions/workflows/windows-x64.yml). Extract the artifact and open the version directory. For version 1.0.0, choose one of these commands to install from the local package.

```powershell
npm install -g .\couldbeharshith-port-zap-1.0.0.tgz
pnpm add -g .\couldbeharshith-port-zap-1.0.0.tgz
bun add -g .\couldbeharshith-port-zap-1.0.0.tgz
uv tool install .\port_zap-1.0.0-py3-none-win_amd64.whl
py -3 -m pip install .\port_zap-1.0.0-py3-none-win_amd64.whl
```

For Cargo, use `cargo install --path . --locked` from the checkout. Check the WinGet manifests with `winget validate --manifest .\winget`. The installer URL becomes usable when the matching GitHub Release is public.

## Release sequence

1. Confirm the release includes the project's MIT license.
2. Build and verify the candidate on Windows x64. The staging scripts take the package version from `Cargo.toml`. Use Node.js with npm, Python with `wheel`, PowerShell 7, and cargo-about 0.9.3.

   ```powershell
   cargo package --locked
   pwsh -NoProfile -File packaging/stage-windows-x64.ps1
   pwsh -NoProfile -File packaging/stage-distributions.ps1
   winget validate --manifest target/distribution/1.0.0/winget
   ```

3. Attach the exact `port-zap-windows-x64.zip` from the approved candidate to the matching GitHub Release tag, such as `v1.0.0`. The WinGet manifest uses that asset URL and the SHA-256 of the ZIP. Submit its three generated manifests to `microsoft/winget-pkgs` under `manifests/c/CouldBeHarshith/PortZap/<version>/`. Install by package ID after Microsoft accepts the submission.
4. From authenticated maintainer environments, publish the crate with `cargo publish --locked`, publish the tarball with `npm publish <file.tgz> --access public`, and publish the wheel with `uv publish <file.whl>`. npm serves npm, pnpm, and Bun. PyPI serves pip and uv.

## Windows ARM64 distribution

Stage on a Windows 11 Arm runner with ARM64 MSVC build tools, ARM64 Node and Python, PowerShell 7, and cargo-about 0.9.3.

```powershell
pwsh -NoProfile -File packaging/stage-windows.ps1 -Architecture arm64
pwsh -NoProfile -File packaging/stage-distributions.ps1 -Architecture arm64
pwsh -NoProfile -File packaging/test-windows-distribution.ps1 -Architecture arm64
```

The preview includes `port-zap-windows-arm64.zip`, the `@couldbeharshith/port-zap-win32-arm64` npm tarball, the `win_arm64` wheel, and ARM64 WinGet manifests. Publish both Windows wheels under the same PyPI version. The x64 and ARM64 npm tarballs have separate package names.

For a WinGet release offering both architectures, place both staged ZIPs in the same version directory. Rerun `stage-distributions.ps1` with `-IncludeBothArchitectures` on either target, then validate the combined manifests in `winget/`. Attach both ZIPs to the matching release tag before submitting the manifest.

## Apple Silicon macOS distribution

Stage on native ARM64 macOS with Rust 1.89, cargo-about 0.9.3, Node.js with npm, and Python 3.11 or later with wheel installed.

```sh
bash packaging/stage-macos-arm64.sh
```

The bundle, npm tarball, and `macosx_26_0_arm64` wheel appear in `target/distribution/<version>`. The macOS ARM64 workflow stages and smoke-tests the packages and uploads them as `port-zap-macos-arm64-preview`.

Attach the archive to the matching GitHub release. Publish the `@couldbeharshith/port-zap-darwin-arm64` tarball with `npm publish <file.tgz> --access public`. Publish the ARM64 wheel under the same `port-zap` PyPI version as the Windows wheel. Cargo uses one source release for both platforms. If the archive is signed or notarized for public distribution, regenerate the applicable checksums and test the final signed artifacts.
