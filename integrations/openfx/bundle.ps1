# Build the RARVS OpenFX plug-in and lay it out as an OFX bundle.
#
#   powershell -ExecutionPolicy Bypass -File integrations\openfx\bundle.ps1
#
# The result is target\ofx\RARVS.ofx.bundle. Copy that directory (not its
# contents) into C:\Program Files\Common Files\OFX\Plugins, then restart
# DaVinci Resolve.
$ErrorActionPreference = 'Stop'

$root = Resolve-Path (Join-Path $PSScriptRoot '..\..')
Push-Location $root
try {
    cargo build -p rarvs-ofx --release
    $dll = Join-Path $root 'target\release\rarvs_ofx.dll'
    if (-not (Test-Path $dll)) {
        throw "missing $dll; cargo build did not produce the plug-in"
    }

    $bundle = Join-Path $root 'target\ofx\RARVS.ofx.bundle'
    $win64 = Join-Path $bundle 'Contents\Win64'
    $resources = Join-Path $bundle 'Contents\Resources'
    New-Item -ItemType Directory -Force $win64 | Out-Null
    New-Item -ItemType Directory -Force $resources | Out-Null
    Copy-Item $dll (Join-Path $win64 'RARVS.ofx') -Force

    Write-Host "OpenFX bundle: $bundle"
    Write-Host "Install: copy the RARVS.ofx.bundle directory to 'C:\Program Files\Common Files\OFX\Plugins' (administrator)."
}
finally {
    Pop-Location
}
