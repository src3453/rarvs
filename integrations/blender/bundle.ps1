# Build rarvs-ffi and pack the Blender extension into target\blender\rarvs-<version>.zip.
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot\..\..").Path

cargo build -p rarvs-ffi --release --manifest-path "$root\Cargo.toml"
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }

$out = "$root\target\blender"
$stage = "$out\rarvs"
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force "$stage\bin" | Out-Null
Copy-Item "$PSScriptRoot\rarvs\__init__.py", "$PSScriptRoot\rarvs\blender_manifest.toml" $stage
Copy-Item "$root\target\release\rarvs_ffi.dll" "$stage\bin"

$version = (Select-String -Path "$stage\blender_manifest.toml" -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$zip = "$out\rarvs-$version.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path "$stage\*" -DestinationPath $zip
Write-Host "Built $zip"
