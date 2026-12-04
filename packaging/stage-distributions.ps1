# Run with PowerShell 7 after stage-windows-x64.ps1.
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
    $package.version = $version
    $package | ConvertTo-Json | Set-Content (Join-Path $npm.FullName 'package.json')
    Copy-Item (Join-Path $bundle.FullName 'QUICKSTART.md') (Join-Path $npm.FullName 'README.md')
    Copy-Item (Join-Path $bundle.FullName 'pz.exe'), (Join-Path $bundle.FullName 'THIRD-PARTY-NOTICES.txt') $npm.FullName
    npm pack $npm.FullName --ignore-scripts --pack-destination $output.FullName
} finally {
    Pop-Location
}
