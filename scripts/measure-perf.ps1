<#
.SYNOPSIS
    Measures PassGen-Next release exe size, PE Machine, and passgen-core
    generate() latency without launching the GUI or touching the clipboard.

.DESCRIPTION
    Steps:
      1. Unless -SkipBuild is given, run:
             cargo build --release --target <exe-target> -p passgen-windows
         (retried a few times on failure, e.g. if another agent briefly
         holds the cargo build lock on the same machine). The exe target
         is -Target when given, otherwise aarch64-pc-windows-msvc (the
         historical default).
      2. Report the exe size in bytes and MB (1 MB = 1048576 bytes; the
         acceptance target is <= 1 MB, reported truthfully either way).
      3. Verify PE Machine via the sibling verify-pe.ps1: 0xAA64 (ARM64)
         for aarch64-pc-windows-msvc, 0x8664 (x64) for
         x86_64-pc-windows-msvc.
      4. Latency: create a throwaway benchmark crate under the system
         Temp directory (independent small project with a path dependency
         on crates\passgen-core; nothing is written into this repo),
         build it --release --offline, and time
         passgen_core::generate() per call with std::time::Instant for:
           * the default Config (length 32, all classes, require_each_type)
           * length 128, all classes selected, require_each_type
         The benchmark crate follows the HOST target by default (no
         --target, as before). When -Target is given it is passed
         through as --target as well (the target's std must already be
         installed; this script reports that clearly instead of
         installing anything). Each configuration is timed -Samples
         times after a short uncounted warm-up. Reports median / p95 /
         max / min / mean in microseconds and whether the default
         configuration is <= 10 ms (10000 us). The temporary crate is
         deleted after measurement.
      5. Idle memory / working set is NOT measured: that requires
         launching the GUI, which this script deliberately never does
         (another agent owns GUI testing on this machine). It is
         reported as unverified, never estimated or fabricated.

    This script never starts PassGen-Next.exe and never touches the
    clipboard. Compatibility: Windows PowerShell 5.1 only.

.PARAMETER Samples
    Number of timed generate() calls per configuration. Default: 1000.

.PARAMETER SkipBuild
    Skip the 'cargo build' of passgen-windows and measure the already
    built target\<exe-target>\release\PassGen-Next.exe.
    The temporary benchmark crate is still built.

.PARAMETER Target
    Optional target triple: 'aarch64-pc-windows-msvc' or
    'x86_64-pc-windows-msvc'. When given, it selects BOTH the
    passgen-windows exe build/PE verification AND the temporary
    benchmark crate build (--target <Target>); the target std must
    already be installed (rustup target add <Target>), otherwise this
    script fails with an explicit message. When not given, behaviour
    is unchanged: the exe defaults to aarch64-pc-windows-msvc and the
    benchmark crate follows the host target. A benchmark binary built
    for a different target than the host only runs via Windows
    emulation (x86_64 on ARM64; aarch64 on x86_64 cannot run and is
    rejected explicitly before execution).

.EXAMPLE
    powershell -File .\scripts\measure-perf.ps1

.EXAMPLE
    powershell -File .\scripts\measure-perf.ps1 -Samples 1000 -SkipBuild

.EXAMPLE
    powershell -File .\scripts\measure-perf.ps1 -Target x86_64-pc-windows-msvc

.NOTES
    Requires cargo/rustc on PATH. The benchmark build uses --offline
    (getrandom/zeroize are already in the local cargo cache from the
    workspace build). Runs under $ErrorActionPreference='Stop'.
    Percentiles: median is the middle value (average of the two middle
    values for even N); p95 uses the nearest-rank method
    (rank = ceil(0.95 * N), 1-based) over the ascending-sorted samples.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $false)]
    [int]$Samples = 1000,

    [Parameter(Mandatory = $false)]
    [switch]$SkipBuild,

    [Parameter(Mandatory = $false)]
    [string]$Target = ''
)

$ErrorActionPreference = 'Stop'

if ($Samples -lt 1) {
    throw "measure-perf.ps1: -Samples must be >= 1, got $Samples."
}
if (-not [string]::IsNullOrWhiteSpace($Target)) {
    if ($Target -notin @('aarch64-pc-windows-msvc', 'x86_64-pc-windows-msvc')) {
        throw "measure-perf.ps1: -Target must be 'aarch64-pc-windows-msvc' or 'x86_64-pc-windows-msvc', got '$Target'."
    }
}
else {
    $Target = ''
}

# --- Constants / target-derived values -----------------------------------
$PackageName  = 'passgen-windows'
$BinaryName   = 'PassGen-Next'
$BudgetUs     = 10000    # 10 ms, in microseconds
# Exe target keeps the historical aarch64 default when -Target is absent.
$ExeTargetTriple = if ($Target -ne '') { $Target } else { 'aarch64-pc-windows-msvc' }
# Empty benchmark target means: build the temp crate for the host (no --target).
$BenchTargetTriple = $Target
$ExpectedMachine = if ($ExeTargetTriple -eq 'aarch64-pc-windows-msvc') { 0xAA64 } else { 0x8664 }
$ExpectedMachineHex = if ($ExeTargetTriple -eq 'aarch64-pc-windows-msvc') { '0xAA64' } else { '0x8664' }
$ExpectedMachineName = if ($ExeTargetTriple -eq 'aarch64-pc-windows-msvc') { 'ARM64' } else { 'x64 (AMD64)' }

# --- Resolve repo root from this script's location -----------------------
$ScriptDir = $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($ScriptDir)) {
    $ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
}
if ([string]::IsNullOrWhiteSpace($ScriptDir)) {
    throw 'measure-perf.ps1: cannot determine the script directory ($PSScriptRoot is empty). Run via: powershell -File .\scripts\measure-perf.ps1'
}
$RepoRoot = Split-Path -Parent $ScriptDir
if ([string]::IsNullOrWhiteSpace($RepoRoot)) {
    throw "measure-perf.ps1: cannot determine the repository root from script directory '$ScriptDir'."
}
$CoreCargoDir = Join-Path $RepoRoot 'crates\passgen-core'
$VerifyScript = Join-Path $ScriptDir 'verify-pe.ps1'

function Invoke-CargoWithRetry {
    # Runs cargo from the current location; retries on non-zero exit
    # (e.g. a transient build-lock failure while another agent builds
    # on the same machine). Returns nothing; throws after last attempt.
    param(
        [Parameter(Mandatory = $true)][string[]]$CargoArgs,
        [Parameter(Mandatory = $false)][int]$MaxAttempts = 3,
        [Parameter(Mandatory = $false)][int]$RetryDelaySeconds = 10
    )
    $attempt = 0
    while ($attempt -lt $MaxAttempts) {
        $attempt = $attempt + 1
        Write-Host ("      cargo {0}  (attempt {1}/{2})" -f ($CargoArgs -join ' '), $attempt, $MaxAttempts)
        & cargo @CargoArgs
        if ($LASTEXITCODE -eq 0) {
            return
        }
        $exitCode = $LASTEXITCODE
        if ($attempt -lt $MaxAttempts) {
            Write-Warning ("cargo failed with exit code {0}; waiting {1}s and retrying (possible build lock held by another process) ..." -f $exitCode, $RetryDelaySeconds)
            Start-Sleep -Seconds $RetryDelaySeconds
        }
        else {
            throw ("'cargo {0}' failed with exit code {1} after {2} attempt(s)." -f ($CargoArgs -join ' '), $exitCode, $MaxAttempts)
        }
    }
}

$TempBenchDir = $null
$TempBenchDeleted = $false
try {
    Push-Location -LiteralPath $RepoRoot
    try {
        Write-Host "Repository root : $RepoRoot"
        Write-Host ("Samples         : {0} per configuration (plus warm-up, not counted)" -f $Samples)
        Write-Host ("SkipBuild       : {0}" -f $SkipBuild.IsPresent)
        if ($Target -ne '') {
            Write-Host "Target (-Target) : $Target (exe + benchmark crate --target)"
        }
        else {
            Write-Host 'Target (-Target) : (not specified; exe defaults to aarch64-pc-windows-msvc, benchmark follows host)'
        }
        Write-Host "Exe target      : $ExeTargetTriple (expect PE Machine $ExpectedMachineHex / $ExpectedMachineName)"
        Write-Host 'GUI/clipboard   : never launched / never touched by this script'
        Write-Host ''

        # --- Environment record ---------------------------------------
        Write-Host '[1/5] Toolchain and machine ...'
        foreach ($tool in @('cargo', 'rustc')) {
            $toolCommand = Get-Command $tool -ErrorAction SilentlyContinue
            if ($null -eq $toolCommand) {
                throw "Required tool '$tool' was not found on PATH. Install Rust (rustup), reopen the shell, then re-run this script."
            }
            Write-Host ("      {0,-8} {1}" -f $tool, $toolCommand.Source)
        }
        $cargoVersion = & cargo --version
        if ($LASTEXITCODE -ne 0) { throw "'cargo --version' failed with exit code $LASTEXITCODE." }
        $rustcVersion = & rustc --version
        if ($LASTEXITCODE -ne 0) { throw "'rustc --version' failed with exit code $LASTEXITCODE." }
        $rustcVerbose = & rustc --version --verbose
        $rustcHost = ''
        foreach ($line in @($rustcVerbose)) {
            $trimmed = ([string]$line).Trim()
            if ($trimmed.StartsWith('host:')) {
                $rustcHost = $trimmed.Substring('host:'.Length).Trim()
            }
        }
        $processorName = ''
        try {
            $processorName = (Get-CimInstance Win32_Processor -ErrorAction Stop | Select-Object -First 1 -ExpandProperty Name)
        }
        catch {
            $processorName = $env:PROCESSOR_IDENTIFIER
            if ([string]::IsNullOrWhiteSpace($processorName)) { $processorName = '(unknown)' }
        }
        $osCaption = ''
        try {
            $osCaption = (Get-CimInstance Win32_OperatingSystem -ErrorAction Stop | Select-Object -First 1 -ExpandProperty Caption)
        }
        catch {
            $osCaption = [System.Environment]::OSVersion.VersionString
        }
        $measuredAt = Get-Date -Format 'yyyy-MM-dd HH:mm:ss zzz'
        Write-Host "      cargo --version : $cargoVersion"
        Write-Host "      rustc --version : $rustcVersion"
        Write-Host "      rustc host      : $rustcHost"
        Write-Host "      Machine name    : $env:COMPUTERNAME"
        Write-Host "      Processor       : $processorName"
        Write-Host "      PROCESSOR_ARCH  : $env:PROCESSOR_ARCHITECTURE"
        Write-Host "      OS              : $osCaption"
        Write-Host "      Measured at     : $measuredAt"

        # Effective benchmark target: explicit -Target, else the host.
        $EffectiveBenchTarget = if ($BenchTargetTriple -ne '') { $BenchTargetTriple } else { $rustcHost }
        Write-Host "      Benchmark target: $EffectiveBenchTarget$(if ($BenchTargetTriple -eq '') { ' (host, no --target)' } else { ' (-Target)' })"

        # When -Target is given explicitly, its std must already be
        # installed (this script never installs targets). Fail early
        # with an explicit message instead of a raw cargo error.
        if ($Target -ne '') {
            $rustupCommand = Get-Command rustup -ErrorAction SilentlyContinue
            if ($null -eq $rustupCommand) {
                throw "Required tool 'rustup' was not found on PATH; cannot verify that target '$Target' is installed. Install Rust (rustup), run 'rustup target add $Target', then re-run this script."
            }
            $installedRaw = & rustup target list --installed
            if ($LASTEXITCODE -ne 0) {
                throw "'rustup target list --installed' failed with exit code $LASTEXITCODE."
            }
            $installedTargets = @()
            foreach ($line in @($installedRaw)) {
                $trimmed = ([string]$line).Trim()
                if ($trimmed -ne '') { $installedTargets += $trimmed }
            }
            if ($installedTargets -notcontains $Target) {
                throw "Target '$Target' std is not installed for this toolchain (installed: $($installedTargets -join ', ')). Install it with: rustup target add $Target (requires network), then re-run this script. measure-perf.ps1 does not install targets automatically."
            }
            Write-Host "      Target $Target is installed."
        }
        Write-Host ''

        # --- 2. Build the exe for the exe target (unless -SkipBuild) ---
        if ($SkipBuild) {
            Write-Host '[2/5] -SkipBuild given: not building passgen-windows.'
        }
        else {
            Write-Host "[2/5] Building: cargo build --release --target $ExeTargetTriple -p $PackageName ..."
            Invoke-CargoWithRetry -CargoArgs @('build', '--release', '--target', $ExeTargetTriple, '-p', $PackageName) -MaxAttempts 3 -RetryDelaySeconds 10
        }
        Write-Host ''

        # --- 3. Exe size + PE Machine ----------------------------------
        Write-Host '[3/5] Locating exe, measuring size, verifying PE Machine ...'
        $sourceExe = Join-Path $RepoRoot "target\$ExeTargetTriple\release\$BinaryName.exe"
        if (-not (Test-Path -LiteralPath $sourceExe -PathType Leaf)) {
            throw "Build artifact not found: $sourceExe. Build first (omit -SkipBuild)."
        }
        $exeItem = Get-Item -LiteralPath $sourceExe
        $sizeBytes = [long]$exeItem.Length
        $sizeMb = [Math]::Round($sizeBytes / 1MB, 4)
        $sizeKb = [Math]::Round($sizeBytes / 1KB, 2)
        $withinBudget = ($sizeBytes -le 1MB)
        Write-Host "      Exe             : $sourceExe"
        Write-Host "      Size (bytes)    : $sizeBytes"
        Write-Host "      Size (MB)       : $sizeMb MB (1 MB = 1048576 bytes; target <= 1 MB: $(if ($withinBudget) { 'YES' } else { 'NO' }))"

        if (-not (Test-Path -LiteralPath $VerifyScript -PathType Leaf)) {
            throw "PE verification script not found: $VerifyScript"
        }
        $peInfo = & $VerifyScript -Path $sourceExe -ExpectMachine $ExpectedMachine
        if ($null -eq $peInfo) { throw 'verify-pe.ps1 produced no result.' }
        $peInfo = @($peInfo) | Select-Object -Last 1
        if ($peInfo.MachineHex -ne $ExpectedMachineHex) {
            throw ("PE verification failed: expected Machine {0} ({1}) but got {2} ({3})." -f $ExpectedMachineHex, $ExpectedMachineName, $peInfo.MachineHex, $peInfo.MachineName)
        }
        Write-Host ("      PE Machine      : {0} ({1}); NumberOfSections: {2}; OptionalHeader Magic: {3} ({4})" -f $peInfo.MachineHex, $peInfo.MachineName, $peInfo.NumberOfSections, $peInfo.OptionalHeaderMagicHex, $peInfo.OptionalHeaderType)
        $sha256 = (Get-FileHash -LiteralPath $sourceExe -Algorithm SHA256).Hash.ToLowerInvariant()
        Write-Host "      SHA256          : $sha256"
        Write-Host ''

        # --- 4. Latency micro-benchmark in a temp crate ----------------
        Write-Host '[4/5] Latency micro-benchmark (temporary crate under system Temp) ...'
        if (-not (Test-Path -LiteralPath $CoreCargoDir -PathType Container)) {
            throw "passgen-core directory not found: $CoreCargoDir"
        }
        $tempRoot = [System.IO.Path]::GetTempPath()
        $TempBenchDir = Join-Path $tempRoot ('passgen-bench-' + [System.Guid]::NewGuid().ToString('N'))
        $tempSrcDir = Join-Path $TempBenchDir 'src'
        $null = New-Item -ItemType Directory -Path $tempSrcDir -Force
        Write-Host "      Temp crate      : $TempBenchDir (deleted after measurement)"

        # TOML path: use forward slashes so backslash escaping is a non-issue.
        $corePathToml = $CoreCargoDir.Replace('\', '/')
        $benchCargoToml =
            "[package]`n" +
            "name = `"passgen-bench`"`n" +
            "version = `"0.0.0`"`n" +
            "edition = `"2021`"`n" +
            "`n" +
            "[workspace]`n" +
            "`n" +
            "[dependencies]`n" +
            "passgen-core = { path = `"$corePathToml`" }`n" +
            "`n" +
            "[profile.release]`n" +
            "opt-level = `"z`"`n" +
            "lto = `"fat`"`n" +
            "codegen-units = 1`n" +
            "panic = `"abort`"`n" +
            "strip = true`n"
        [System.IO.File]::WriteAllText((Join-Path $TempBenchDir 'Cargo.toml'), $benchCargoToml, [System.Text.Encoding]::ASCII)

        $benchRs = @'
use passgen_core::{generate, Config};
use std::time::Instant;

fn percentile_us(sorted_ns: &[u128], p: f64) -> f64 {
    if sorted_ns.is_empty() {
        return f64::NAN;
    }
    // Nearest-rank: rank = ceil(p * N), 1-based.
    let rank = (p * sorted_ns.len() as f64).ceil() as usize;
    let idx = rank.saturating_sub(1).min(sorted_ns.len() - 1);
    sorted_ns[idx] as f64 / 1000.0
}

fn run(label: &str, cfg: &Config, n: usize) {
    // Short uncounted warm-up so first-call getrandom/CSPRNG and code
    // page-in costs do not skew the timed samples.
    let warmup = 20usize;
    let mut sink_len: usize = 0;
    for _ in 0..warmup {
        let pw = generate(cfg).expect("warmup generate failed");
        sink_len = sink_len.wrapping_add(pw.len());
    }
    let mut samples_ns: Vec<u128> = Vec::with_capacity(n);
    for _ in 0..n {
        let start = Instant::now();
        let pw = generate(cfg).expect("generate failed");
        let elapsed = start.elapsed();
        // Consume the result so the call cannot be optimized away.
        sink_len = sink_len.wrapping_add(pw.len());
        samples_ns.push(elapsed.as_nanos());
    }
    samples_ns.sort_unstable();
    let count = samples_ns.len() as f64;
    let median_ns = if samples_ns.len() % 2 == 1 {
        samples_ns[samples_ns.len() / 2] as f64
    } else {
        (samples_ns[samples_ns.len() / 2 - 1] as f64 + samples_ns[samples_ns.len() / 2] as f64) / 2.0
    };
    let sum_ns: u128 = samples_ns.iter().sum();
    let mean_us = sum_ns as f64 / count / 1000.0;
    println!(
        "RESULT label={} samples={} median_us={:.3} p95_us={:.3} max_us={:.3} min_us={:.3} mean_us={:.3} total_len={} sink={}",
        label,
        samples_ns.len(),
        median_ns / 1000.0,
        percentile_us(&samples_ns, 0.95),
        samples_ns[samples_ns.len() - 1] as f64 / 1000.0,
        samples_ns[0] as f64 / 1000.0,
        mean_us,
        sink_len,
        sink_len
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let n: usize = if args.len() > 1 {
        args[1].parse().expect("Samples argument must be a positive integer")
    } else {
        1000
    };
    assert!(n >= 1, "Samples must be >= 1");

    let default_cfg = Config::default();
    run("default_len32_all_require", &default_cfg, n);

    let long_cfg = Config {
        length: 128,
        include_upper: true,
        include_lower: true,
        include_digits: true,
        include_symbols: true,
        exclude_ambiguous: false,
        require_each_type: true,
    };
    run("len128_all_require", &long_cfg, n);
}
'@
        [System.IO.File]::WriteAllText((Join-Path $tempSrcDir 'main.rs'), $benchRs, [System.Text.Encoding]::ASCII)

        # Build the bench crate in its own Temp target dir: for the host
        # by default, or for -Target (--target) when explicitly given.
        Push-Location -LiteralPath $TempBenchDir
        try {
            if ($BenchTargetTriple -ne '') {
                Invoke-CargoWithRetry -CargoArgs @('build', '--release', '--offline', '--target', $BenchTargetTriple) -MaxAttempts 3 -RetryDelaySeconds 10
            }
            else {
                Invoke-CargoWithRetry -CargoArgs @('build', '--release', '--offline') -MaxAttempts 3 -RetryDelaySeconds 10
            }
        }
        finally {
            Pop-Location
        }

        if ($BenchTargetTriple -ne '') {
            $benchExe = Join-Path $TempBenchDir "target\$BenchTargetTriple\release\passgen-bench.exe"
            if (-not (Test-Path -LiteralPath $benchExe -PathType Leaf)) {
                throw "Benchmark executable not found: $benchExe (built with --target $BenchTargetTriple)."
            }
        }
        else {
            $benchExe = Join-Path $TempBenchDir "target\release\passgen-bench.exe"
            if (-not (Test-Path -LiteralPath $benchExe -PathType Leaf)) {
                # Newer cargo may place it under the host triple directory.
                $candidate = Join-Path $TempBenchDir "target\$rustcHost\release\passgen-bench.exe"
                if (Test-Path -LiteralPath $candidate -PathType Leaf) {
                    $benchExe = $candidate
                }
                else {
                    throw "Benchmark executable not found under $TempBenchDir\target (looked for passgen-bench.exe)."
                }
            }
        }

        # A cross-target benchmark binary only runs via emulation
        # (x86_64 on ARM64). ARM64 binaries cannot run on an x86_64
        # host at all; say so explicitly instead of failing obscurely.
        if ($BenchTargetTriple -ne '' -and $BenchTargetTriple -ne $rustcHost) {
            if ($BenchTargetTriple -eq 'aarch64-pc-windows-msvc' -and $rustcHost -eq 'x86_64-pc-windows-msvc') {
                throw "Benchmark binary target '$BenchTargetTriple' cannot execute on this x86_64 host (Windows x86_64 cannot run ARM64 binaries). Omit -Target so the benchmark follows the host, or run on an ARM64 host."
            }
            Write-Warning ("Benchmark binary target '{0}' differs from host '{1}': it will run under Windows emulation, so timings reflect emulation, not native execution." -f $BenchTargetTriple, $rustcHost)
        }

        Write-Host ("      Running benchmark ({0} timed samples per configuration) ..." -f $Samples)
        $benchOutput = & $benchExe $Samples
        if ($LASTEXITCODE -ne 0) {
            throw "Benchmark executable failed with exit code $LASTEXITCODE. Output: $benchOutput"
        }

        $results = @{}
        foreach ($line in @($benchOutput)) {
            $text = ([string]$line).Trim()
            Write-Host "      $text"
            if ($text.StartsWith('RESULT ')) {
                $entry = @{}
                foreach ($token in ($text.Substring('RESULT '.Length) -split ' ')) {
                    $pair = $token -split '=', 2
                    if ($pair.Count -eq 2) {
                        $entry[$pair[0]] = $pair[1]
                    }
                }
                if ($entry.ContainsKey('label')) {
                    $results[$entry['label']] = $entry
                }
            }
        }
        if (-not $results.ContainsKey('default_len32_all_require')) {
            throw 'Benchmark output did not contain the default_len32_all_require result.'
        }
        if (-not $results.ContainsKey('len128_all_require')) {
            throw 'Benchmark output did not contain the len128_all_require result.'
        }

        $defaultResult = $results['default_len32_all_require']
        $longResult = $results['len128_all_require']
        $defMedianUs = [double]$defaultResult['median_us']
        $defP95Us = [double]$defaultResult['p95_us']
        $defMaxUs = [double]$defaultResult['max_us']
        $defLe10msMedian = ($defMedianUs -le $BudgetUs)
        $defLe10msP95 = ($defP95Us -le $BudgetUs)
        $defLe10msMax = ($defMaxUs -le $BudgetUs)

        Write-Host ''
        Write-Host '      --- Latency summary (microseconds) ---'
        Write-Host ("      default (len32, all classes, require_each_type): median={0}  p95={1}  max={2}  min={3}  mean={4}  n={5}" -f $defaultResult['median_us'], $defaultResult['p95_us'], $defaultResult['max_us'], $defaultResult['min_us'], $defaultResult['mean_us'], $defaultResult['samples'])
        Write-Host ("      len128  (len128, all classes, require_each_type): median={0}  p95={1}  max={2}  min={3}  mean={4}  n={5}" -f $longResult['median_us'], $longResult['p95_us'], $longResult['max_us'], $longResult['min_us'], $longResult['mean_us'], $longResult['samples'])
        Write-Host ("      Default <= 10 ms (10000 us)? median: {0}; p95: {1}; max: {2}" -f $defLe10msMedian, $defLe10msP95, $defLe10msMax)
        Write-Host ''

        # --- 5. Summary -------------------------------------------------
        Write-Host '[5/5] Done (temporary crate is deleted in the finally block).'
        Write-Host ''
        Write-Host '================ PassGen-Next perf summary ================='
        Write-Host "Measured at          : $measuredAt"
        Write-Host "Machine              : $env:COMPUTERNAME ($processorName, $env:PROCESSOR_ARCHITECTURE, $osCaption)"
        Write-Host "cargo --version      : $cargoVersion"
        Write-Host "rustc --version      : $rustcVersion"
        Write-Host "Build target         : $ExeTargetTriple"
        Write-Host "Benchmark target     : $EffectiveBenchTarget$(if ($BenchTargetTriple -eq '') { ' (host target of the temp crate)' } else { ' (-Target)' })"
        Write-Host "Samples              : $Samples per configuration (+20 warm-up, not counted)"
        Write-Host "Exe                  : $sourceExe"
        Write-Host "Exe size (bytes)     : $sizeBytes"
        Write-Host "Exe size (MB)        : $sizeMb MB (<= 1 MB: $withinBudget)"
        Write-Host "PE Machine           : $($peInfo.MachineHex) ($($peInfo.MachineName))"
        Write-Host "SHA256               : $sha256"
        Write-Host "Default median (us)  : $($defaultResult['median_us'])"
        Write-Host "Default p95 (us)     : $($defaultResult['p95_us'])"
        Write-Host "Default max (us)     : $($defaultResult['max_us'])"
        Write-Host "Default min (us)     : $($defaultResult['min_us'])"
        Write-Host "Default mean (us)    : $($defaultResult['mean_us'])"
        Write-Host "Default <=10ms median/p95/max: $defLe10msMedian / $defLe10msP95 / $defLe10msMax"
        Write-Host "Len128 median (us)   : $($longResult['median_us'])"
        Write-Host "Len128 p95 (us)      : $($longResult['p95_us'])"
        Write-Host "Len128 max (us)      : $($longResult['max_us'])"
        Write-Host "Len128 min (us)      : $($longResult['min_us'])"
        Write-Host "Len128 mean (us)     : $($longResult['mean_us'])"
        Write-Host 'Idle memory/working set: UNVERIFIED (requires launching the GUI; not done here)'
        Write-Host '==============================================================='

        $summary = [PSCustomObject]@{
            MeasuredAt            = $measuredAt
            ComputerName          = $env:COMPUTERNAME
            Processor             = $processorName
            ProcessorArchitecture = $env:PROCESSOR_ARCHITECTURE
            OS                    = $osCaption
            CargoVersion          = [string]$cargoVersion
            RustcVersion          = [string]$rustcVersion
            RustcHost             = $rustcHost
            BuildTarget           = $ExeTargetTriple
            BenchmarkTarget       = $EffectiveBenchTarget
            Samples               = $Samples
            ExePath               = $sourceExe
            ExeSizeBytes          = $sizeBytes
            ExeSizeMB             = $sizeMb
            ExeWithin1MB          = $withinBudget
            MachineHex            = $peInfo.MachineHex
            MachineName           = $peInfo.MachineName
            NumberOfSections      = $peInfo.NumberOfSections
            OptionalHeaderMagicHex = $peInfo.OptionalHeaderMagicHex
            SHA256                = $sha256
            DefaultMedianUs       = $defMedianUs
            DefaultP95Us          = $defP95Us
            DefaultMaxUs          = $defMaxUs
            DefaultMinUs          = [double]$defaultResult['min_us']
            DefaultMeanUs         = [double]$defaultResult['mean_us']
            DefaultLe10msMedian   = $defLe10msMedian
            DefaultLe10msP95      = $defLe10msP95
            DefaultLe10msMax      = $defLe10msMax
            Len128MedianUs        = [double]$longResult['median_us']
            Len128P95Us           = [double]$longResult['p95_us']
            Len128MaxUs           = [double]$longResult['max_us']
            Len128MinUs           = [double]$longResult['min_us']
            Len128MeanUs          = [double]$longResult['mean_us']
            IdleMemory            = 'UNVERIFIED'
            TempBenchDir          = $TempBenchDir
        }
    }
    finally {
        Pop-Location
    }
}
finally {
    # --- Cleanup: delete the temporary benchmark crate ------------------
    if (-not [string]::IsNullOrWhiteSpace($TempBenchDir)) {
        if (Test-Path -LiteralPath $TempBenchDir) {
            try {
                Remove-Item -LiteralPath $TempBenchDir -Recurse -Force -ErrorAction Stop
            }
            catch {
                # One short retry in case a just-exited child still holds a handle.
                Start-Sleep -Seconds 2
                Remove-Item -LiteralPath $TempBenchDir -Recurse -Force -ErrorAction SilentlyContinue
            }
        }
        $TempBenchDeleted = -not (Test-Path -LiteralPath $TempBenchDir)
        Write-Host ''
        Write-Host ("Temp benchmark crate: {0} (deleted={1}, exists={2})" -f $TempBenchDir, $TempBenchDeleted, (Test-Path -LiteralPath $TempBenchDir))
        if (-not $TempBenchDeleted) {
            Write-Warning "Temporary benchmark crate could not be fully deleted: $TempBenchDir"
        }
    }
}

# Emit the summary object for callers capturing '& .\measure-perf.ps1'.
if ($null -ne $summary) {
    $summary | Add-Member -NotePropertyName TempBenchDeleted -NotePropertyValue $TempBenchDeleted -Force
    Write-Output $summary
}
