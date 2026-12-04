# Run with PowerShell 7 after stage-windows-x64.ps1.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

Push-Location (Join-Path $PSScriptRoot '..')
try {
    $metadata = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
    $version = ($metadata.packages | Where-Object name -eq 'port-zap').version
    $bundle = Get-Item -LiteralPath 'target/port-zap-windows-x64'
    $output = New-Item -ItemType Directory -Force -Path "target/distribution/$version"
    $npm = New-Item -ItemType Directory -Force -Path (Join-Path $output.FullName 'npm')

    $package = Get-Content -Raw packaging/npm/package.json | ConvertFrom-Json
    $package.version = $version
    $package | ConvertTo-Json | Set-Content (Join-Path $npm.FullName 'package.json')
    Copy-Item (Join-Path $bundle.FullName 'QUICKSTART.md') (Join-Path $npm.FullName 'README.md')
    Copy-Item (Join-Path $bundle.FullName 'pz.exe'), (Join-Path $bundle.FullName 'THIRD-PARTY-NOTICES.txt') $npm.FullName
    npm pack $npm.FullName --ignore-scripts --pack-destination $output.FullName
} finally {
    Pop-Location
}
