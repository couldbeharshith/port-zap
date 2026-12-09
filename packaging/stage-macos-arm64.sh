#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."

target=aarch64-apple-darwin
bundle=port-zap-macos-arm64
export MACOSX_DEPLOYMENT_TARGET=26.0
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
tar -czf "$dist/$bundle.tar.gz" -C "$stage" "$bundle"

npm_stage="$stage/npm"
mkdir "$npm_stage"
cp "$stage/$bundle/pz" LICENSE "$stage/$bundle/THIRD-PARTY-NOTICES.txt" "$npm_stage/"
cp QUICKSTART.md "$npm_stage/README.md"
node -e 'const [source, output, version] = process.argv.slice(1);
const fs = require("node:fs");
const manifest = JSON.parse(fs.readFileSync(source, "utf8"));
fs.writeFileSync(output, JSON.stringify({...manifest, version}, null, 2));' \
    packaging/npm/package-darwin-arm64.json "$npm_stage/package.json" "$version"
(cd "$npm_stage" && npm pack --ignore-scripts --pack-destination "$dist")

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
Tag: py3-none-macosx_${MACOSX_DEPLOYMENT_TARGET/./_}_arm64

EOF
python3 -m wheel pack "$wheel_stage" --dest-dir "$dist"
