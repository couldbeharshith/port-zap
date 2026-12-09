# Run with PowerShell 7 and cargo-about 0.9.3 on PATH.
param(
    [ValidateSet('x64', 'arm64')] [string] $Architecture = 'x64',
    [switch] $SkipSmokeTest
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
. (Join-Path $PSScriptRoot 'windows-targets.ps1')
$settings = Get-WindowsTarget $Architecture

Push-Location (Join-Path $PSScriptRoot '..')
try {
    cargo build --release --locked --target $settings.Triple
    $binary = "target/$($settings.Triple)/release/pz.exe"
    Assert-WindowsMachine $binary $Architecture
    $stage = New-Item -ItemType Directory -Force -Path "target/$($settings.Bundle)"
    $exe = Join-Path $stage.FullName 'pz.exe'
    Copy-Item -LiteralPath $binary -Destination $exe
    Copy-Item 'QUICKSTART.md', 'LICENSE' $stage.FullName
    cargo-about generate --locked --fail --config $settings.Notices `
        --output-file (Join-Path $stage.FullName 'THIRD-PARTY-NOTICES.txt') packaging/notices.hbs
    (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash |
        Set-Content -LiteralPath (Join-Path $stage.FullName 'pz.exe.sha256') -Encoding ascii

    if (-not $SkipSmokeTest) {
        Push-Location ([IO.Path]::GetTempPath())
        try { Test-WindowsCli $exe } finally { Pop-Location }
    }
} finally {
    Pop-Location
}
