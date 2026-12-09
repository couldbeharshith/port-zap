#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."

arch="${1:-arm64}"
case "$arch" in
    arm64) target=aarch64-apple-darwin; wheel_arch=arm64 ;;
    x64) target=x86_64-apple-darwin; wheel_arch=x86_64 ;;
    *) echo "Unsupported macOS architecture: $arch" >&2; exit 2 ;;
esac
bundle="port-zap-macos-$arch"
export MACOSX_DEPLOYMENT_TARGET=15.0
version="$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["package"]["version"])')"
dist="$PWD/target/distribution/$version"
stage="$(mktemp -d)"
trap 'rm -r "$stage"' EXIT
mkdir -p "$dist" "$stage/$bundle"

cargo build --release --locked --target "$target"
install -m 755 "target/$target/release/pz" "$stage/$bundle/pz"
cp QUICKSTART.md LICENSE "$stage/$bundle/"
cargo-about generate --locked --fail --config packaging/about-macos.toml \
    --output-file "$stage/$bundle/THIRD-PARTY-NOTICES.txt" packaging/notices.hbs
(cd "$stage/$bundle" && shasum -a 256 pz > pz.sha256)
mkdir -p "target/$bundle"
cp "$stage/$bundle/"* "target/$bundle/"
tar -czf "$dist/$bundle.tar.gz" -C "$stage" "$bundle"

wheel_stage="$stage/wheel"
info="$wheel_stage/port_zap-$version.dist-info"
scripts="$wheel_stage/port_zap-$version.data/scripts"
mkdir -p "$info/licenses" "$scripts"
cp LICENSE "$stage/$bundle/THIRD-PARTY-NOTICES.txt" "$info/licenses/"
install -m 755 "$stage/$bundle/pz" "$scripts/pz"
cat > "$info/METADATA" <<EOF
Metadata-Version: 2.4
Name: port-zap
Version: $version
Summary: Inspect ports and stop development servers by project
Project-URL: Repository, https://github.com/couldbeharshith/port-zap
License-Expression: MIT
License-File: LICENSE
License-File: THIRD-PARTY-NOTICES.txt

EOF
cat > "$info/WHEEL" <<EOF
Wheel-Version: 1.0
Root-Is-Purelib: false
Tag: py3-none-macosx_${MACOSX_DEPLOYMENT_TARGET/./_}_$wheel_arch

EOF
python3 -m wheel pack "$wheel_stage" --dest-dir "$dist"
