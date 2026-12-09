# Run with PowerShell 7, npm, and Python with wheel after stage-windows.ps1.
param(
    [ValidateSet('x64', 'arm64')] [string] $Architecture = 'x64',
    [switch] $IncludeBothArchitectures
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
. (Join-Path $PSScriptRoot 'windows-targets.ps1')
$settings = Get-WindowsTarget $Architecture

Push-Location (Join-Path $PSScriptRoot '..')
try {
    $metadata = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
    $version = ($metadata.packages | Where-Object name -eq 'port-zap').version
    $bundle = Get-Item -LiteralPath "target/$($settings.Bundle)"
    $exe = Join-Path $bundle.FullName 'pz.exe'
    Assert-WindowsMachine $exe $Architecture
    $output = New-Item -ItemType Directory -Force -Path "target/distribution/$version"

    $architectures = @($Architecture)
    $manifestDirectory = $settings.WingetDirectory
    if ($IncludeBothArchitectures) {
        $architectures = @('x64', 'arm64')
        $manifestDirectory = 'winget'
    }
    $installers = foreach ($arch in $architectures) {
        $installerTarget = Get-WindowsTarget $arch
        $zipName = "$($installerTarget.Bundle).zip"
        $zip = Join-Path $output.FullName $zipName
        if ($arch -eq $Architecture) {
            Compress-Archive -Path (Join-Path $bundle.FullName '*') -DestinationPath $zip -Force
        }
        $zipHash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash
        @"
  - Architecture: $arch
    InstallerUrl: https://github.com/couldbeharshith/port-zap/releases/download/v$version/$zipName
    InstallerSha256: '$zipHash'
"@
    }
    $winget = New-Item -ItemType Directory -Force -Path (Join-Path $output.FullName $manifestDirectory)
    foreach ($template in Get-ChildItem packaging/winget -Filter '*.yaml') {
        $content = (Get-Content -LiteralPath $template.FullName -Raw).Replace('@VERSION@', $version)
        $content.Replace('@INSTALLERS@', ($installers -join "`n")) |
            Set-Content -LiteralPath (Join-Path $winget.FullName $template.Name) -NoNewline
    }

    $npm = New-Item -ItemType Directory -Force -Path (Join-Path $output.FullName "npm-$Architecture")

    $package = Get-Content -Raw packaging/npm/package-windows.json | ConvertFrom-Json
    if ($Architecture -eq 'arm64') {
        $package.name = '@couldbeharshith/port-zap-win32-arm64'
        $package.description = 'Windows ARM64 preview of Port Zap'
        $package.cpu = @('arm64')
    }
    $package | Add-Member -NotePropertyName version -NotePropertyValue $version
    $package | ConvertTo-Json | Set-Content (Join-Path $npm.FullName 'package.json')
    Copy-Item (Join-Path $bundle.FullName 'QUICKSTART.md') (Join-Path $npm.FullName 'README.md')
    Copy-Item 'LICENSE', (Join-Path $bundle.FullName 'pz.exe'), (Join-Path $bundle.FullName 'THIRD-PARTY-NOTICES.txt') $npm.FullName
    npm pack $npm.FullName --ignore-scripts --pack-destination $output.FullName

    # Wheel installers put .data/scripts on the environment's Scripts path.
    $wheel = Join-Path $output.FullName "wheel-$Architecture"
    $distInfo = Join-Path $wheel "port_zap-$version.dist-info"
    $scripts = Join-Path $wheel "port_zap-$version.data/scripts"
    $licenses = Join-Path $distInfo 'licenses'
    New-Item -ItemType Directory -Force -Path $scripts, $licenses | Out-Null
    Copy-Item (Join-Path $bundle.FullName 'pz.exe') $scripts
    Copy-Item 'LICENSE', (Join-Path $bundle.FullName 'THIRD-PARTY-NOTICES.txt') $licenses
    @"
Metadata-Version: 2.4
Name: port-zap
Version: $version
Summary: Inspect Windows ports and stop development servers by project
Project-URL: Repository, https://github.com/couldbeharshith/port-zap
License-Expression: MIT
License-File: LICENSE
License-File: THIRD-PARTY-NOTICES.txt

"@ | Set-Content (Join-Path $distInfo 'METADATA')
    @"
Wheel-Version: 1.0
Root-Is-Purelib: false
Tag: py3-none-$($settings.WheelPlatform)

"@ | Set-Content (Join-Path $distInfo 'WHEEL')
    python -m wheel pack $wheel --dest-dir $output.FullName
} finally {
    Pop-Location
}
