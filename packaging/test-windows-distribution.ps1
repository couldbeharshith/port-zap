param([ValidateSet('x64', 'arm64')] [string] $Architecture = 'x64')

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
. (Join-Path $PSScriptRoot 'windows-targets.ps1')
$settings = Get-WindowsTarget $Architecture

Push-Location (Join-Path $PSScriptRoot '..')
try {
    $metadata = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
    $version = ($metadata.packages | Where-Object name -eq 'port-zap').version
    $dist = (Get-Item -LiteralPath "target/distribution/$version").FullName
    $npmName = 'port-zap-win32-x64'
    if ($Architecture -eq 'arm64') { $npmName = 'port-zap-win32-arm64' }

    $root = New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid()))
    $archive = Join-Path $root.FullName 'archive'
    $npm = Join-Path $root.FullName 'npm'
    $venv = Join-Path $root.FullName 'venv'
    $project = New-Item -ItemType Directory -Path (Join-Path $root.FullName 'project')
    Set-Content -LiteralPath (Join-Path $project.FullName 'pyproject.toml') -Value ''
    Expand-Archive -LiteralPath (Join-Path $dist "$($settings.Bundle).zip") -DestinationPath $archive
    $archiveExe = Join-Path $archive 'pz.exe'
    $expectedHash = (Get-Content -LiteralPath (Join-Path $archive 'pz.exe.sha256') -Raw).Trim()
    if ((Get-FileHash -LiteralPath $archiveExe).Hash -ne $expectedHash) {
        throw 'Portable executable checksum mismatch'
    }
    npm install --global --ignore-scripts --prefix $npm (Join-Path $dist "couldbeharshith-$npmName-$version.tgz")
    python -m venv $venv
    & (Join-Path $venv 'Scripts/python.exe') -m pip install --no-index (Join-Path $dist "port_zap-$version-py3-none-$($settings.WheelPlatform).whl")
    $npmExe = Join-Path $npm "node_modules/@couldbeharshith/$npmName/pz.exe"
    $pipExe = Join-Path $venv 'Scripts/pz.exe'
    foreach ($exe in $archiveExe, $npmExe, $pipExe) {
        Assert-WindowsMachine $exe $Architecture
        if ((Get-FileHash -LiteralPath $exe).Hash -ne $expectedHash) {
            throw "Packaged executable checksum mismatch: $exe"
        }
    }
    Push-Location $project.FullName
    try {
        foreach ($command in $archiveExe, (Join-Path $npm 'pz.cmd'), $pipExe) {
            Test-WindowsCli $command
        }
    } finally {
        Pop-Location
    }
} finally {
    Pop-Location
}
