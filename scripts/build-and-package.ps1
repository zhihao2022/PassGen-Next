<#
.SYNOPSIS
    Builds PassGen-Next for aarch64-pc-windows-msvc and packages the
    deliverable exe plus its SHA256 file.

.DESCRIPTION
    Steps:
      1. Check rustc / cargo / rustup are on PATH (clear error, non-zero
         exit if missing). Record 'cargo --version'.
      2. Check 'rustup target list --installed' contains
         aarch64-pc-windows-msvc; if not, run 'rustup target add'
         (this requires network access).
      3. Unless -SkipBuild is given, run:
             cargo build --release --target aarch64-pc-windows-msvc -p passgen-windows
      4. Locate target\aarch64-pc-windows-msvc\release\PassGen-Next.exe
         (error if missing).
      5. Verify with the sibling verify-pe.ps1 that the PE Machine is
         0xAA64 (ARM64); abort packing on any mismatch.
      6. Copy the exe to <OutputDir>\PassGen-Next-v0.1.0-windows-arm64.exe
         and write <OutputDir>\PassGen-Next-v0.1.0-windows-arm64.exe.sha256
         in sha256sum-compatible format:
             <lowercase-hex-sha256><two spaces>PassGen-Next-v0.1.0-windows-arm64.exe
      7. Print the artifact size (bytes and MB), SHA256 and PE Machine
         value for the acceptance record.

    The workspace profile.release already sets opt-level=z, lto=fat,
    codegen-units=1, panic=abort and strip=true, so '--release' gives the
    intended slim binary. No external compression tool is used and no
    system settings are changed.

    Relative paths are resolved against the repository root (the parent
    directory of this script's folder): the script Push-Location's to the
    repo root first, so '-OutputDir .\dist' means <repo>\dist regardless
    of the caller's current directory. Paths containing spaces are safe:
    all file operations use -LiteralPath / quoted variables.

    Compatibility: Windows PowerShell 5.1 only. No PS7-only syntax
    (no ternary operator, no null-coalescing operator, no pipeline-chain
    operators).

.PARAMETER Configuration
    Only 'Release' is supported (default). Any other value is rejected.

.PARAMETER SkipBuild
    Skip the 'cargo build' step and package the already-built artifact
    at target\aarch64-pc-windows-msvc\release\PassGen-Next.exe.

.PARAMETER OutputDir
    Directory for the packaged exe and .sha256 file. Default: .\dist
    (relative to the repository root).

.EXAMPLE
    powershell -File .\scripts\build-and-package.ps1

.EXAMPLE
    powershell -File .\scripts\build-and-package.ps1 -SkipBuild -OutputDir .\dist

.NOTES
    Requires Rust (rustup) with cargo/rustc on PATH. Installing the
    aarch64-pc-windows-msvc target (only if not already installed)
    requires network access. Runs under $ErrorActionPreference='Stop'.
    Note: the deliverable version 'v0.1.0' below must be kept in sync
    with [workspace.package] version in the root Cargo.toml.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $false)]
    [ValidateSet('Release')]
    [string]$Configuration = 'Release',

    [Parameter(Mandatory = $false)]
    [switch]$SkipBuild,

    [Parameter(Mandatory = $false)]
    [string]$OutputDir = '.\dist'
)

$ErrorActionPreference = 'Stop'

# --- Constants -----------------------------------------------------------
$TargetTriple  = 'aarch64-pc-windows-msvc'
$PackageName   = 'passgen-windows'
$BinaryName    = 'PassGen-Next'
$Version       = '0.1.0'
$OutputExeName = "PassGen-Next-v$Version-windows-arm64.exe"

if ($Configuration -ne 'Release') {
    throw "build-and-package.ps1: only -Configuration Release is supported, got '$Configuration'."
}
if ([string]::IsNullOrWhiteSpace($OutputDir)) {
    throw 'build-and-package.ps1: -OutputDir must not be empty.'
}

# --- Resolve repo root from this script's location -----------------------
# $PSScriptRoot is <repo>\scripts when run as a file; fall back to the
# script path if it is empty (e.g. some hosts / pasted invocation).
$ScriptDir = $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($ScriptDir)) {
    $ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
}
if ([string]::IsNullOrWhiteSpace($ScriptDir)) {
    throw 'build-and-package.ps1: cannot determine the script directory ($PSScriptRoot is empty). Run via: powershell -File .\scripts\build-and-package.ps1'
}
$RepoRoot = Split-Path -Parent $ScriptDir
if ([string]::IsNullOrWhiteSpace($RepoRoot)) {
    throw "build-and-package.ps1: cannot determine the repository root from script directory '$ScriptDir'."
}

Push-Location -LiteralPath $RepoRoot
try {
    Write-Host "Repository root : $RepoRoot"
    Write-Host "Configuration   : Release"
    Write-Host "Target triple   : $TargetTriple"
    Write-Host "OutputDir       : $OutputDir (resolved against repository root)"
    Write-Host ''

    # --- 1. Toolchain on PATH -------------------------------------------
    Write-Host '[1/7] Checking rustc / cargo / rustup on PATH ...'
    foreach ($tool in @('rustc', 'cargo', 'rustup')) {
        $toolCommand = Get-Command $tool -ErrorAction SilentlyContinue
        if ($null -eq $toolCommand) {
            throw ("Required tool '{0}' was not found on PATH. Install Rust (rustup: https://rustup.rs), reopen the shell so PATH is refreshed, then re-run this script." -f $tool)
        }
        Write-Host ("      {0,-8} {1}" -f $tool, $toolCommand.Source)
    }

    # --- 2. aarch64-pc-windows-msvc target installed? --------------------
    Write-Host '[2/7] Checking installed rustup targets ...'
    $installedRaw = & rustup target list --installed
    if ($LASTEXITCODE -ne 0) {
        throw "'rustup target list --installed' failed with exit code $LASTEXITCODE."
    }
    $installedTargets = @()
    foreach ($line in @($installedRaw)) {
        $trimmed = ([string]$line).Trim()
        if ($trimmed -ne '') {
            $installedTargets += $trimmed
        }
    }
    if ($installedTargets -contains $TargetTriple) {
        Write-Host "      Target $TargetTriple is already installed."
    }
    else {
        Write-Host "      Target $TargetTriple is NOT installed; installing it now (this requires network access) ..."
        & rustup target add $TargetTriple
        if ($LASTEXITCODE -ne 0) {
            throw "'rustup target add $TargetTriple' failed with exit code $LASTEXITCODE. Check network connectivity and re-run."
        }
        Write-Host "      Target $TargetTriple installed."
    }

    $cargoVersion = & cargo --version
    if ($LASTEXITCODE -ne 0) {
        throw "'cargo --version' failed with exit code $LASTEXITCODE."
    }
    $rustcVersion = & rustc --version
    if ($LASTEXITCODE -ne 0) {
        throw "'rustc --version' failed with exit code $LASTEXITCODE."
    }
    Write-Host "      cargo --version : $cargoVersion"
    Write-Host "      rustc --version : $rustcVersion"

    # --- 3. Build ---------------------------------------------------------
    if ($SkipBuild) {
        Write-Host '[3/7] -SkipBuild given: skipping cargo build.'
    }
    else {
        Write-Host "[3/7] Building: cargo build --release --target $TargetTriple -p $PackageName ..."
        & cargo build --release --target $TargetTriple -p $PackageName
        if ($LASTEXITCODE -ne 0) {
            throw "'cargo build --release --target $TargetTriple -p $PackageName' failed with exit code $LASTEXITCODE."
        }
    }

    # --- 4. Locate build artifact ----------------------------------------
    Write-Host '[4/7] Locating build artifact ...'
    $targetDir     = Join-Path $RepoRoot 'target'
    $targetDir     = Join-Path $targetDir $TargetTriple
    $targetDir     = Join-Path $targetDir 'release'
    $sourceExe     = Join-Path $targetDir "$BinaryName.exe"
    if (-not (Test-Path -LiteralPath $sourceExe -PathType Leaf)) {
        throw "Build artifact not found: $sourceExe. Build first (omit -SkipBuild) and confirm the binary name '$BinaryName' in crates/passgen-windows/Cargo.toml."
    }
    Write-Host "      Found: $sourceExe"

    # --- 5. Verify PE Machine == 0xAA64 (ARM64) ---------------------------
    Write-Host '[5/7] Verifying PE header with verify-pe.ps1 (expect Machine 0xAA64 / ARM64) ...'
    $verifyScript = Join-Path $ScriptDir 'verify-pe.ps1'
    if (-not (Test-Path -LiteralPath $verifyScript -PathType Leaf)) {
        throw "PE verification script not found: $verifyScript . It must sit next to build-and-package.ps1 in the scripts folder."
    }
    $peInfo = & $verifyScript -Path $sourceExe
    if ($null -eq $peInfo) {
        throw 'verify-pe.ps1 produced no result; aborting packaging.'
    }
    $peInfo = @($peInfo) | Select-Object -Last 1
    if ($peInfo.MachineHex -ne '0xAA64') {
        throw ("PE verification failed: expected Machine 0xAA64 (ARM64) but got {0} ({1}) for '{2}'. Aborting packaging." -f $peInfo.MachineHex, $peInfo.MachineName, $sourceExe)
    }
    Write-Host ("      Machine: {0} ({1}); NumberOfSections: {2}; OptionalHeader Magic: {3} ({4})" -f $peInfo.MachineHex, $peInfo.MachineName, $peInfo.NumberOfSections, $peInfo.OptionalHeaderMagicHex, $peInfo.OptionalHeaderType)

    # --- 6. Copy to OutputDir and write SHA256 ---------------------------
    Write-Host '[6/7] Copying deliverable and computing SHA256 ...'
    if ([System.IO.Path]::IsPathRooted($OutputDir)) {
        $distPath = [System.IO.Path]::GetFullPath($OutputDir)
    }
    else {
        $distPath = [System.IO.Path]::GetFullPath((Join-Path (Get-Location).ProviderPath $OutputDir))
    }
    if (-not (Test-Path -LiteralPath $distPath)) {
        $null = New-Item -ItemType Directory -Path $distPath
    }

    $destExe = Join-Path $distPath $OutputExeName
    Copy-Item -LiteralPath $sourceExe -Destination $destExe -Force

    $hashResult = Get-FileHash -LiteralPath $destExe -Algorithm SHA256
    $hashValue  = $hashResult.Hash.ToLowerInvariant()
    $shaFile    = $destExe + '.sha256'
    $shaLine    = '{0}  {1}' -f $hashValue, $OutputExeName
    Set-Content -LiteralPath $shaFile -Value $shaLine -Encoding ASCII

    # --- 7. Summary for the acceptance record ----------------------------
    $destItem  = Get-Item -LiteralPath $destExe
    $sizeBytes = $destItem.Length
    $sizeMb    = [Math]::Round($sizeBytes / 1MB, 4)

    Write-Host '[7/7] Done.'
    Write-Host ''
    Write-Host '================ PassGen-Next packaging summary ================'
    Write-Host ("cargo --version : {0}" -f $cargoVersion)
    Write-Host ("rustc --version : {0}" -f $rustcVersion)
    Write-Host ("Source exe      : {0}" -f $sourceExe)
    Write-Host ("Deliverable exe : {0}" -f $destExe)
    Write-Host ("Size (bytes)    : {0}" -f $sizeBytes)
    Write-Host ("Size (MB)       : {0} MB" -f $sizeMb)
    Write-Host ("PE Machine      : {0} ({1})" -f $peInfo.MachineHex, $peInfo.MachineName)
    Write-Host ("NumberOfSections: {0}" -f $peInfo.NumberOfSections)
    Write-Host ("OptionalHeader  : {0} ({1})" -f $peInfo.OptionalHeaderMagicHex, $peInfo.OptionalHeaderType)
    Write-Host ("SHA256          : {0}" -f $hashValue)
    Write-Host ("SHA256 file     : {0}" -f $shaFile)
    Write-Host ("SHA256 line     : {0}" -f $shaLine)
    Write-Host '================================================================'
}
finally {
    Pop-Location
}
