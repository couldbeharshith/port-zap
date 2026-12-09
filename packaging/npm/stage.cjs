'use strict';

const assert = require('node:assert/strict');
const { execFileSync } = require('node:child_process');
const { createHash } = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');

const root = path.resolve(__dirname, '../..');
const [artifactDirectory, outputDirectory] = process.argv.slice(2);
assert(artifactDirectory && outputDirectory, 'usage: node packaging/npm/stage.cjs ARTIFACT_DIRECTORY OUTPUT_DIRECTORY');
const artifacts = path.resolve(artifactDirectory);
const output = path.resolve(outputDirectory);
const { packages } = JSON.parse(execFileSync('cargo', ['metadata', '--locked', '--no-deps', '--format-version', '1'], { cwd: root, encoding: 'utf8' }));
const version = packages.find(pkg => pkg.name === 'port-zap').version;
const manifest = { ...require('./package.json'), version };
const stage = path.join(output, 'npm');
fs.mkdirSync(path.join(stage, 'bin'), { recursive: true });
fs.writeFileSync(path.join(stage, 'package.json'), JSON.stringify(manifest, null, 2) + '\n');
fs.copyFileSync(path.join(__dirname, 'pz.cjs'), path.join(stage, 'bin', 'pz.cjs'));
fs.chmodSync(path.join(stage, 'bin', 'pz.cjs'), 0o755);
for (const name of ['README.md', 'LICENSE']) fs.copyFileSync(path.join(root, name), path.join(stage, name));

for (const [os, prefix] of [['win32', 'windows'], ['darwin', 'macos'], ['linux', 'linux']]) {
  for (const arch of ['x64', 'arm64']) {
    const target = `${os}-${arch}`;
    const source = path.join(artifacts, `port-zap-${prefix}-${arch}`);
    const dest = path.join(stage, 'native', target);
    const binary = os === 'win32' ? 'pz.exe' : 'pz';
    const bytes = fs.readFileSync(path.join(source, binary));
    const expected = fs.readFileSync(path.join(source, `${binary}.sha256`), 'utf8').trim().split(/\s+/)[0];
    assert.equal(createHash('sha256').update(bytes).digest('hex'), expected.toLowerCase(), `checksum mismatch for ${target}`);
    fs.mkdirSync(dest, { recursive: true });
    fs.writeFileSync(path.join(dest, binary), bytes);
    fs.chmodSync(path.join(dest, binary), 0o755);
    fs.copyFileSync(path.join(source, 'THIRD-PARTY-NOTICES.txt'), path.join(dest, 'THIRD-PARTY-NOTICES.txt'));
  }
}
console.log(stage);
