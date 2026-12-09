# Port Zap releases

`port-zap` on crates.io and `@couldbeharshith/port-zap` on npm both install the `pz` command. Cargo builds from source. npm installs one tarball that contains executables for Windows, macOS, and Linux on x64 and ARM64.

## Release checks

1. Update the version in `Cargo.toml` and regenerate `Cargo.lock`. The staging scripts take the package version from Cargo metadata.
2. Push the release candidate and wait for [Cross-platform release checks](https://github.com/couldbeharshith/port-zap/actions/workflows/release-check.yml). The workflow executes native CLI tests, stages each platform, and checks that the same npm tarball installs and runs on all six targets.
3. Download `port-zap-npm-package` from the successful run for the commit being released. Use that tarball when publishing. Verify the crate locally before publishing.

   ```sh
   cargo publish --dry-run --locked
   cargo publish --locked
   npm publish ./couldbeharshith-port-zap-<version>.tgz --access public
   ```

4. Confirm the npm package and Cargo crate are available at the new version, then install them in clean directories and run `pz --help` and a JSON inspection.

## Other release artifacts

The Windows and macOS workflow jobs also stage portable archives and Python wheel previews. Windows jobs generate architecture-specific WinGet preview manifests. Linux builds ship static executables with their licenses and checksums.

For a combined Windows WinGet release, place both staged ZIPs in the same version directory. Run `packaging/stage-distributions.ps1 -IncludeBothArchitectures`, validate the combined manifests in `winget/`, and attach both ZIPs to the matching GitHub release tag before submitting the manifest to `microsoft/winget-pkgs`.

The per-architecture Windows npm tarballs are for preview testing. Publish the verified universal tarball under the public npm package name.
