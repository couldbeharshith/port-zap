# Compatibility entry point for the Windows x64 build.
& (Join-Path $PSScriptRoot 'stage-windows.ps1') -Architecture x64
