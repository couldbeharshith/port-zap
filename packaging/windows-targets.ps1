function Get-WindowsTarget([string] $Architecture) {
    switch ($Architecture) {
        'x64' {
            @{
                Triple = 'x86_64-pc-windows-msvc'
                Machine = 0x8664
                Bundle = 'port-zap-windows-x64'
                Notices = 'packaging/about.toml'
                WheelPlatform = 'win_amd64'
                WingetDirectory = 'winget'
            }
        }
        'arm64' {
            @{
                Triple = 'aarch64-pc-windows-msvc'
                Machine = 0xaa64
                Bundle = 'port-zap-windows-arm64'
                Notices = 'packaging/about-windows-arm64.toml'
                WheelPlatform = 'win_arm64'
                WingetDirectory = 'winget-arm64'
            }
        }
        default { throw "Unsupported Windows architecture: $Architecture" }
    }
}

function Assert-WindowsMachine([string] $Executable, [string] $Architecture) {
    $expected = (Get-WindowsTarget $Architecture).Machine
    $path = (Get-Item -LiteralPath $Executable).FullName
    $reader = [IO.BinaryReader]::new([IO.File]::OpenRead($path))
    try {
        if ($reader.BaseStream.Length -lt 64 -or $reader.ReadUInt16() -ne 0x5a4d) {
            throw "Missing DOS header: $path"
        }
        $reader.BaseStream.Position = 0x3c
        $offset = $reader.ReadUInt32()
        if ($offset -lt 64 -or $offset -gt $reader.BaseStream.Length - 6) {
            throw "Invalid PE header offset: $path"
        }
        $reader.BaseStream.Position = $offset
        if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne $expected) {
            throw "Expected a Windows $Architecture executable: $path"
        }
    } finally {
        $reader.Dispose()
    }
}

function Test-WindowsCli([string] $Command) {
    $PSNativeCommandUseErrorActionPreference = $true
    $helpText = & $Command --help | Out-String
    if ($helpText -notmatch 'Usage: pz') { throw "Expected pz help from $Command" }
    $snapshot = & $Command -tcp -l -json | Out-String | ConvertFrom-Json -NoEnumerate
    if ($snapshot -isnot [array]) { throw "Expected a JSON array from $Command" }
    $preview = & $Command -dev --dry-run -p 'pz-smoke-test-no-such-process' | Out-String
    $cwd = (Get-Location).ProviderPath
    if (-not $preview.Contains("Dev cleanup scope: $cwd")) {
        throw "Expected cleanup to preview the caller's directory: $preview"
    }
    $PSNativeCommandUseErrorActionPreference = $false
    & $Command 65536 2>$null
    if ($LASTEXITCODE -ne 2) { throw "Expected exit code 2 from $Command, got $LASTEXITCODE" }
}
