# Run with PowerShell 7 and cargo-about 0.9.3 on PATH.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

Push-Location (Join-Path $PSScriptRoot '..')
try {
    $target = 'x86_64-pc-windows-msvc'
    cargo build --release --locked --target $target

    $stage = New-Item -ItemType Directory -Force -Path 'target/port-zap-windows-x64'
    $exe = Join-Path $stage.FullName 'pz.exe'
    Copy-Item "target/$target/release/pz.exe" $exe
    Copy-Item 'QUICKSTART.md', 'LICENSE' $stage.FullName

    cargo-about generate --locked --fail --config packaging/about.toml `
        --output-file (Join-Path $stage.FullName 'THIRD-PARTY-NOTICES.txt') packaging/notices.hbs
    (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash |
        Set-Content -LiteralPath (Join-Path $stage.FullName 'pz.exe.sha256') -Encoding ascii

    Push-Location ([IO.Path]::GetTempPath())
    try {
        & $exe --help
        $snapshot = & $exe -tcp -l -json | Out-String | ConvertFrom-Json -NoEnumerate
        if ($snapshot -isnot [array]) { throw 'Expected a JSON array from pz.exe' }

        # An out-of-range port must return the argument error exit code.
        $PSNativeCommandUseErrorActionPreference = $false
        & $exe 65536 2>$null
        if ($LASTEXITCODE -ne 2) { throw "Expected exit code 2, got $LASTEXITCODE" }
    } finally {
        Pop-Location
    }
    # Expose a successful exit code to callers after the expected CLI failure.
    exit 0
} finally {
    Pop-Location
}
