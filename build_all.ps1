#Requires -Version 5.1
<#
.SYNOPSIS
    Build release archives of both Modifile binaries for Windows and Linux.

.DESCRIPTION
    Windows is built natively: the desktop app (Tauri; needs Node.js for its
    front end) shipped as modifile-gui.exe, plus the CLI. Linux is built by
    handing the job to build_all.sh inside WSL, because the Linux build needs a
    C toolchain for aws-lc-sys and the GUI's system headers — none of which
    exist on the Windows side, so there is no honest way to cross-compile it.

    Both halves match .github\workflows\release.yml: the Tauri app as
    modifile-gui — a plain exe on Windows, an AppImage on Linux (see
    build_all.sh for why).

    The archives land in dist\ alongside a SHA256SUMS.txt, ready to attach to a
    GitHub Release. Pushing a v* tag does the same thing on GitHub's runners
    (see .github\workflows\release.yml), and that is the better path for a real
    release: it builds Linux on Ubuntu 22.04, so the binary also runs on older
    distros than whatever WSL happens to have installed.

.EXAMPLE
    .\build_all.ps1
    Build and package both platforms into dist\.

.EXAMPLE
    .\build_all.ps1 -Bootstrap
    Install the Rust toolchain and headers inside WSL first (prompts for sudo),
    then build. Only needed once.

.EXAMPLE
    .\build_all.ps1 -WindowsOnly
    Skip the Linux half entirely.
#>
[CmdletBinding()]
param(
    # Build only the Windows archive.
    [switch]$WindowsOnly,
    # Build only the Linux archive.
    [switch]$LinuxOnly,
    # Install the Linux build prerequisites inside WSL before building.
    [switch]$Bootstrap,
    # Skip modifile-gui and its dependencies; CLI only.
    [switch]$CliOnly,
    # Where the archives go. Default: dist\ next to this script.
    [string]$OutDir,
    # WSL distribution to build Linux in. Default: your default distro.
    [string]$Distro
)

$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
if (-not $OutDir) { $OutDir = Join-Path $root 'dist' }

function Say($text) { Write-Host "`n==> $text" -ForegroundColor Cyan }

# Run a native tool and fail on its exit code, not on what it prints. Windows
# PowerShell turns a native program's stderr into errors whenever output is
# redirected (`.\build_all.ps1 *> build.log`), and with Stop that aborts on a
# mere warning — cargo and Vite both report progress on stderr.
function Invoke-Tool([string]$what, [scriptblock]$command) {
    $saved = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try { & $command } finally { $ErrorActionPreference = $saved }
    if ($LASTEXITCODE -ne 0) { throw "$what failed (exit $LASTEXITCODE)" }
}
function Warn($text) { Write-Host "warning: $text" -ForegroundColor Yellow }

$cargoToml = Join-Path $root 'Cargo.toml'
$match = Select-String -Path $cargoToml -Pattern '^version\s*=\s*"(.+)"' | Select-Object -First 1
if (-not $match) { throw "could not read version from $cargoToml" }
$version = $match.Matches[0].Groups[1].Value

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$doWindows = -not $LinuxOnly
$doLinux = -not $WindowsOnly
$linuxFailed = $false

# ---------------------------------------------------------------- Windows ---

if ($doWindows) {
    Say "Building modifile v$version for Windows"
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
        throw "cargo not found on PATH. Install Rust from https://rustup.rs"
    }

    if ($CliOnly) {
        Invoke-Tool 'cargo build' { cargo build --release --locked -p modifile-cli }
    } else {
        # The desktop app's web front end is compiled into the binary, so it
        # is built first. npm ci only when the install is missing or stale.
        if (-not (Get-Command npm -ErrorAction SilentlyContinue)) {
            throw "npm not found on PATH. Install Node.js (https://nodejs.org), it builds the app's window."
        }
        $ui = Join-Path $root 'crates\modifile-app\ui'
        Push-Location $ui
        try {
            $modules = Join-Path $ui 'node_modules'
            $lock = Join-Path $ui 'package-lock.json'
            if (-not (Test-Path $modules) -or (Get-Item $lock).LastWriteTime -gt (Get-Item $modules).LastWriteTime) {
                Say "Installing the app's front-end packages"
                Invoke-Tool 'npm ci' { npm ci }
            }
            Say "Building the app's front end"
            Invoke-Tool 'npm run build' { npm run build }
        } finally {
            Pop-Location
        }

        Invoke-Tool 'cargo build' { cargo build --release --locked -p modifile-cli -p modifile-app }
        # Shipped as modifile-gui.exe, exactly like the release workflow: the
        # name existing installs and self-update already use.
        $release = Join-Path $root 'target\release'
        Copy-Item -Force (Join-Path $release 'modifile-app.exe') (Join-Path $release 'modifile-gui.exe')
    }

    $name = "modifile-v$version-x86_64-windows"
    $stage = Join-Path $OutDir $name
    if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
    New-Item -ItemType Directory -Force -Path $stage | Out-Null

    $release = Join-Path $root 'target\release'
    Copy-Item (Join-Path $release 'modifile.exe') $stage
    if (-not $CliOnly) { Copy-Item (Join-Path $release 'modifile-gui.exe') $stage }
    Copy-Item (Join-Path $root 'README.md') $stage
    $license = Join-Path $root 'LICENSE'
    if (Test-Path $license) { Copy-Item $license $stage }

    $zip = Join-Path $OutDir "$name.zip"
    if (Test-Path $zip) { Remove-Item -Force $zip }
    Say "Packaging $name.zip"
    Compress-Archive -Path $stage -DestinationPath $zip
    Remove-Item -Recurse -Force $stage

    # The installer (Start menu, Settings -> Apps, PATH) when NSIS is around.
    # Optional: the zip is a complete release on its own, and the workflow
    # builds the installer regardless.
    if (-not $CliOnly) {
        $makensis = Get-Command makensis -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source
        if (-not $makensis) {
            $makensis = @(
                "${env:ProgramFiles(x86)}\NSIS\makensis.exe",
                "$env:ProgramFiles\NSIS\makensis.exe",
                "$env:LOCALAPPDATA\tauri\NSIS\makensis.exe"
            ) | Where-Object { Test-Path $_ } | Select-Object -First 1
        }
        if ($makensis) {
            $setup = Join-Path $OutDir "$name-setup.exe"
            Say "Building $name-setup.exe"
            # Quoted: bare, PowerShell splits -DVERSION=1.2.3 at the first dot.
            Invoke-Tool 'makensis' { & $makensis -V2 "-DVERSION=$version" "-DOUTFILE=$setup" (Join-Path $root 'installer\modifile.nsi') }
        } else {
            Warn "NSIS not found, so no installer this time. Install it with 'winget install NSIS.NSIS'."
        }
    }
}

# ------------------------------------------------------ Linux, through WSL ---

if ($doLinux) {
    $env:WSL_UTF8 = '1'
    $wsl = Get-Command wsl.exe -ErrorAction SilentlyContinue

    if (-not $wsl) {
        Warn "WSL not found, skipping the Linux build."
        Warn "Install it with 'wsl --install', or push a v$version tag and let"
        Warn ".github\workflows\release.yml build Linux on a GitHub runner."
        $linuxFailed = $true
    } else {
        $distroArgs = @()
        if ($Distro) { $distroArgs = @('-d', $Distro) }

        # A relative path would resolve against WSL's own cwd, not this one.
        $wslRoot = (& wsl.exe @distroArgs wslpath -a ($root -replace '\\', '/')) | Select-Object -First 1
        $wslRoot = $wslRoot.Trim()
        if (-not $wslRoot) { throw "could not translate $root into a WSL path" }

        # Cargo writes thousands of small files; on /mnt/c that is painfully
        # slow, so the target directory lives on the Linux filesystem.
        $cmd = "cd '$wslRoot' && bash ./build_all.sh --out '$wslRoot/dist'"
        $cmd += ' --target-dir "$HOME/.cache/modifile-target"'
        if ($Bootstrap) { $cmd += ' --bootstrap' }
        if ($CliOnly) { $cmd += ' --cli-only' }

        Say "Building modifile v$version for Linux in WSL"
        if ($Bootstrap) { Write-Host "(--bootstrap will ask for your WSL sudo password)" }

        & wsl.exe @distroArgs -e bash -lc $cmd
        if ($LASTEXITCODE -ne 0) {
            $linuxFailed = $true
            Warn "The WSL build failed (exit $LASTEXITCODE)."
            Warn "First time here? Run: .\build_all.ps1 -LinuxOnly -Bootstrap"
        }
    }
}

# -------------------------------------------------------------- Checksums ---

$archives = Get-ChildItem -Path $OutDir -File |
    Where-Object { $_.Name -like "modifile-v$version-*" }

if ($archives) {
    # sha256sum's own format, so `sha256sum -c` works on the Linux side.
    $lines = foreach ($a in $archives) {
        $hash = (Get-FileHash -Algorithm SHA256 $a.FullName).Hash.ToLower()
        "$hash  $($a.Name)"
    }
    $sums = Join-Path $OutDir 'SHA256SUMS.txt'
    Set-Content -Path $sums -Value $lines -Encoding ascii

    Say "Archives in $OutDir"
    $lines | ForEach-Object { Write-Host "  $_" }
}

if ($linuxFailed) {
    Write-Host ""
    Warn "Linux archive was not produced."
    exit 1
}
