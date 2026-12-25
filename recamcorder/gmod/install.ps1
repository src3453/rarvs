# Build the Garry's Mod module and copy it and the Lua add-on into the game.
#
#   powershell -ExecutionPolicy Bypass -File recamcorder\gmod\install.ps1 [-GarrysMod <folder>]
#
# Close the game first: it keeps the DLL open until it exits.
param([string]$GarrysMod)
$ErrorActionPreference = 'Stop'

if (-not $GarrysMod) {
    $steam = (Get-ItemProperty 'HKCU:\Software\Valve\Steam').SteamPath
    $libraries = @($steam) + (Select-String -Path (Join-Path $steam 'steamapps\libraryfolders.vdf') -Pattern '"path"\s+"(.+)"' |
        ForEach-Object { $_.Matches[0].Groups[1].Value -replace '\\\\', '\' })
    $GarrysMod = $libraries | ForEach-Object { Join-Path $_ 'steamapps\common\GarrysMod' } |
        Where-Object { Test-Path (Join-Path $_ 'garrysmod') } | Select-Object -First 1
    if (-not $GarrysMod) { throw 'Garry''s Mod was not found; pass -GarrysMod <folder>' }
}
$game = Join-Path $GarrysMod 'garrysmod'
if (-not (Test-Path (Join-Path $game 'lua'))) { throw "$GarrysMod is not a Garry's Mod folder" }

$root = Resolve-Path (Join-Path $PSScriptRoot '..\..')
Push-Location $root
try {
    # The gmod profile unwinds on a panic, so an error cannot take the game down.
    cargo build -p recam-gmod --lib --profile gmod
    if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }

    $bin = Join-Path $game 'lua\bin'
    $addon = Join-Path $game 'addons\recamcorder'
    # The add-on was called RARVS before. Both would filter the picture one after the other.
    $old = (Join-Path $game 'addons\rarvs'), (Join-Path $bin 'gmcl_rarvs_win64.dll') | Where-Object { Test-Path $_ }
    if ($old) {
        throw "Delete the earlier version first (your settings in garrysmod\data\rarvs are kept and taken over):`n$($old -join "`n")"
    }
    New-Item -ItemType Directory -Force $bin, $addon | Out-Null
    Copy-Item 'target\gmod\recam_gmod.dll' (Join-Path $bin 'gmcl_recamcorder_win64.dll') -Force
    Copy-Item 'recamcorder\gmod\addon\*' $addon -Recurse -Force
    Write-Host "Installed: $bin\gmcl_recamcorder_win64.dll"
    Write-Host "Installed: $addon"
}
finally {
    Pop-Location
}
