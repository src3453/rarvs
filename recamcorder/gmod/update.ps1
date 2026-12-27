#Requires -Version 7
# Bring the Garry's Mod add-on up to date with the app: regenerate the list of
# parameters, build, run the checks, and install only if all of them pass.
#
#   pwsh -File recamcorder\gmod\update.ps1 [-GarrysMod <folder>] [-NoInstall]
#
# Close the game first (not needed with -NoInstall). Nothing is committed.
param([string]$GarrysMod, [switch]$NoInstall)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
[Console]::OutputEncoding = [Text.Encoding]::UTF8

function Write-Step([string]$text) { Write-Host "`n== $text" -ForegroundColor Cyan }
function Assert-Exit([string]$what) { if ($LASTEXITCODE -ne 0) { throw "$what failed (exit code $LASTEXITCODE)" } }
function Assert-Closed {
    if (Get-Process gmod -ErrorAction Ignore) { throw 'Close Garry''s Mod first: it keeps the DLL open until it exits' }
}

if (-not $NoInstall) { Assert-Closed }
Push-Location (Join-Path $PSScriptRoot '..\..')
try {
    Write-Step 'List of parameters'
    # Before the build: the check programs contain the list.
    $list = node --disable-warning=ExperimentalWarning recamcorder/gmod/generate-params.mjs
    Assert-Exit 'generate-params.mjs'
    $list | Write-Host
    if ("$list" -notmatch '(\d+) parameters in') { throw 'generate-params.mjs did not print the number of parameters' }
    $count = $Matches[1]
    $readme = Join-Path $PSScriptRoot 'README.md'
    $text = Get-Content $readme -Raw
    # "\u9805\u76ee" is the word for "items" after the number.
    $pattern = '\d+(?= \u9805\u76ee\u3092\u7de8\u96c6)'
    if ($text -notmatch $pattern) { Write-Warning 'README.md no longer states the number of parameters' }
    elseif ($Matches[0] -ne $count) {
        Set-Content $readme ($text -replace $pattern, $count) -NoNewline -Encoding utf8NoBOM
        Write-Host "README.md: $($Matches[0]) -> $count parameters"
    }

    Write-Step 'Build'
    cargo build -p recam-gmod -p recam-core --lib --example active --example mock_host --profile gmod
    Assert-Exit 'cargo build'

    Write-Step 'Check: round trip through the DLL'
    # On its own, so that the timings mean something.
    $png = Join-Path ([IO.Path]::GetTempPath()) "recam-mock-$PID.png"
    try {
        $out = & target\gmod\examples\mock_host.exe $png ex
        $out | Write-Host
        Assert-Exit 'mock_host'
    }
    finally { Remove-Item $png -ErrorAction Ignore }
    # It prints an error of the module without failing.
    if ("$out" -notmatch 'error ""') { throw 'mock_host: the module reported an error' }

    Write-Step 'Check: Lua, and which parameters are grey'
    $checks = 'check-lua.py', 'check-active.py' | ForEach-Object -Parallel {
        $PSNativeCommandUseErrorActionPreference = $false
        $out = uv run --no-project --with lupa "recamcorder/gmod/$_" 2>&1 | ForEach-Object { "$_" }
        [pscustomobject]@{ Name = $_; Exit = $LASTEXITCODE; Out = $out }
    }
    foreach ($c in $checks) { $c.Out | Write-Host }
    foreach ($c in $checks) { if ($c.Exit -ne 0) { throw "$($c.Name) failed (exit code $($c.Exit))" } }
    # check-active.py prints what it finds and succeeds all the same.
    $active = ($checks | Where-Object Name -eq 'check-active.py').Out
    $found = @($active -match '(different|effect): ')
    if ($found.Count -lt 2) { throw 'check-active.py printed no results' }
    $bad = @($found -notmatch '(different|effect): none\s*$')
    if ($bad) { throw "check-active.py found differences:`n$($bad -join "`n")" }

    if ($NoInstall) {
        Write-Host "`nAll checks passed; not installed (-NoInstall)." -ForegroundColor Green
        return
    }

    Write-Step 'Install'
    Assert-Closed
    $target = if ($GarrysMod) { @{ GarrysMod = $GarrysMod } } else { @{} }
    & (Join-Path $PSScriptRoot 'install.ps1') @target 6>&1 | Tee-Object -Variable log | Out-Host
    $dll, $addon, $ssao = $log | ForEach-Object { if ("$_" -match '^Installed: (.+)$') { $Matches[1] } }
    if (-not $ssao) { throw 'install.ps1 did not say where it installed' }

    Write-Step 'Compare the installed files'
    $pairs = @(, @((Resolve-Path 'target\gmod\recam_gmod.dll').Path, $dll))
    $extra = @()
    foreach ($a in @(@('addon', $addon), @('ssao', $ssao))) {
        $source, $installed = (Join-Path $PSScriptRoot $a[0]), $a[1]
        $names = Get-ChildItem $source -Recurse -File | ForEach-Object { [IO.Path]::GetRelativePath($source, $_.FullName) }
        foreach ($n in $names) { $pairs += , @((Join-Path $source $n), (Join-Path $installed $n)) }
        # Left for the user to delete: they may not be ours.
        $extra += Get-ChildItem $installed -Recurse -File | Where-Object { [IO.Path]::GetRelativePath($installed, $_.FullName) -notin $names } | ForEach-Object FullName
    }
    foreach ($p in $pairs) {
        if ((Get-FileHash -LiteralPath $p[0]).Hash -ne (Get-FileHash -LiteralPath $p[1]).Hash) { throw "Not the same after installing: $($p[1])" }
    }
    Write-Host "$($pairs.Count) files are the same"
    if ($extra) { Write-Warning "Installed but not in the repository:`n$($extra -join "`n")" }

    Write-Host "`nUpdated. Start the game to use it." -ForegroundColor Green
}
finally {
    Pop-Location
}
