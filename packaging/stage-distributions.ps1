# Run with PowerShell 7, npm, and Python with wheel after stage-windows-x64.ps1.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

Push-Location (Join-Path $PSScriptRoot '..')
try {
    $metadata = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
    $version = ($metadata.packages | Where-Object name -eq 'port-zap').version
    $bundle = Get-Item -LiteralPath 'target/port-zap-windows-x64'
    $output = New-Item -ItemType Directory -Force -Path "target/distribution/$version"

    $zip = Join-Path $output.FullName 'port-zap-windows-x64.zip'
    Compress-Archive -Path (Join-Path $bundle.FullName '*') -DestinationPath $zip -Force
    $zipHash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash
    $winget = New-Item -ItemType Directory -Force -Path (Join-Path $output.FullName 'winget')
    foreach ($template in Get-ChildItem packaging/winget -Filter '*.yaml') {
        $content = (Get-Content -LiteralPath $template.FullName -Raw).Replace('@VERSION@', $version)
        $content.Replace('@ZIP_SHA256@', $zipHash) |
            Set-Content -LiteralPath (Join-Path $winget.FullName $template.Name) -NoNewline
    }

    $npm = New-Item -ItemType Directory -Force -Path (Join-Path $output.FullName 'npm')

    $package = Get-Content -Raw packaging/npm/package.json | ConvertFrom-Json
    $package | Add-Member -NotePropertyName version -NotePropertyValue $version
    $package | ConvertTo-Json | Set-Content (Join-Path $npm.FullName 'package.json')
    Copy-Item (Join-Path $bundle.FullName 'QUICKSTART.md') (Join-Path $npm.FullName 'README.md')
    Copy-Item 'LICENSE', (Join-Path $bundle.FullName 'pz.exe'), (Join-Path $bundle.FullName 'THIRD-PARTY-NOTICES.txt') $npm.FullName
    npm pack $npm.FullName --ignore-scripts --pack-destination $output.FullName

    # Wheel installers put .data/scripts on the environment's Scripts path.
    $wheel = Join-Path $output.FullName 'wheel'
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
Tag: py3-none-win_amd64

"@ | Set-Content (Join-Path $distInfo 'WHEEL')
    python -m wheel pack $wheel --dest-dir $output.FullName
} finally {
    Pop-Location
}
