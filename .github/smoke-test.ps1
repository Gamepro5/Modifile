# Start the Windows desktop app exactly as users get it and require it to load.
#
#   .github\smoke-test.ps1 path\to\modifile-gui.exe
#
# With MODIFILE_SMOKE_TEST set, the app's page calls back once it has drawn
# and received the game list from the backend, and the app exits 0. A crash
# exits non-zero; a missing WebView2 or a crash dialog would sit waiting for a
# click, which the timeout turns into a failure. Either way no release is built
# from it.
param([Parameter(Mandatory)][string]$Gui)

$ErrorActionPreference = 'Stop'
$env:MODIFILE_SMOKE_TEST = '1'
# A fresh data folder, so the run starts like a first install.
$env:MODIFILE_HOME = Join-Path ([System.IO.Path]::GetTempPath()) "modifile-smoke-$PID"

$process = Start-Process -FilePath (Resolve-Path $Gui) -PassThru
if (-not $process.WaitForExit(120000)) {
    try { $process.Kill() } catch {}
    Write-Host "::error::The app did not finish loading its window within 120 s."
    exit 1
}

if ($process.ExitCode -ne 0) {
    Write-Host "::error::The app exited with code $($process.ExitCode) before its window loaded."
    $crash = Join-Path $env:MODIFILE_HOME 'app-crash.log'
    if (Test-Path $crash) { Write-Host '---- app-crash.log ----'; Get-Content $crash }
    exit 1
}

Write-Host 'Smoke test passed: the app started and loaded its window.'
