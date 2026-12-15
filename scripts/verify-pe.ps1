<#
.SYNOPSIS
    Verifies that a file is a PE/COFF executable for the expected
    architecture (ARM64 Machine 0xAA64 by default, or x64 0x8664).

.DESCRIPTION
    Reads the PE headers directly (no external PE tools needed):
      * DOS header signature 'MZ' (0x5A4D, bytes 0x4D 0x5A)
      * e_lfanew (Int32 at offset 0x3C) pointing at the 'PE\0\0' signature
      * COFF header Machine field (UInt16, little-endian), expected
        0xAA64 (ARM64) or 0x8664 (x64), per -ExpectMachine
      * COFF NumberOfSections and SizeOfOptionalHeader
      * OptionalHeader Magic (UInt16, little-endian), expected 0x20B (PE32+)

    The reusable function Verify-PeMachine is defined in this file and
    returns a PSCustomObject. To reuse it, dot-source this script and
    call the function:

        . .\scripts\verify-pe.ps1
        $info = Verify-PeMachine -Path .\target\aarch64-pc-windows-msvc\release\PassGen-Next.exe
        $info.MachineHex          # '0xAA64'
        $info.NumberOfSections
        $info.OptionalHeaderMagicHex  # '0x20B'

    When dot-sourced the script body (the main block at the bottom) does
    not run, so no -Path argument is needed for dot-sourcing. When the
    script is executed directly, -Path is required.

    Verify-PeMachine throws a descriptive error on a non-PE file and, by
    default, on a Machine mismatch against -ExpectMachine (default
    0xAA64, preserving the original ARM64-only behaviour). Pass
    -AllowNonArm64 to get the result object back instead of a throw for
    inspection purposes (the object then has IsArm64 = $false when the
    binary is not ARM64; MatchesExpected reflects -ExpectMachine).

    Compatibility: Windows PowerShell 5.1 only syntax (no PS7 operators).

.PARAMETER Path
    Path to the PE file to verify. Required when executing this script
    directly; optional when dot-sourcing only to import Verify-PeMachine.

.PARAMETER ExpectMachine
    Expected COFF Machine value: 0xAA64 (ARM64, default) or 0x8664
    (x64). Any other value is rejected. When not given, the historical
    ARM64 expectation applies unchanged.

.EXAMPLE
    powershell -File .\scripts\verify-pe.ps1 -Path .\target\aarch64-pc-windows-msvc\release\PassGen-Next.exe

.EXAMPLE
    powershell -File .\scripts\verify-pe.ps1 -Path .\target\x86_64-pc-windows-msvc\release\PassGen-Next.exe -ExpectMachine 0x8664

.EXAMPLE
    . .\scripts\verify-pe.ps1
    Verify-PeMachine -Path .\some.exe

.NOTES
    Exit behaviour: this script never calls 'exit'. On failure it throws,
    so 'powershell -File' exits non-zero, while callers using '&' or
    dot-sourcing stay in control (a throw propagates to the caller).
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $false, Position = 0)]
    [string]$Path,

    [Parameter(Mandatory = $false)]
    [int]$ExpectMachine = 0xAA64
)

function Verify-PeMachine {
    <#
    .SYNOPSIS
        Reads PE/COFF headers and verifies Machine == 0xAA64 (ARM64)
        by default, or == 0x8664 (x64) with -ExpectMachine 0x8664.
    .DESCRIPTION
        Returns a PSCustomObject with Path, Machine, MachineHex,
        MachineName, NumberOfSections, SizeOfOptionalHeader,
        OptionalHeaderMagic, OptionalHeaderMagicHex, OptionalHeaderType,
        IsArm64, IsPE32Plus, ExpectedMachine, ExpectedMachineHex,
        ExpectedMachineName and MatchesExpected. Throws on a non-PE
        file, on truncated headers, and (unless -AllowNonArm64 is
        given) on Machine mismatch against -ExpectMachine.
    #>
    [CmdletBinding()]
    param(
        [Parameter(Mandatory = $true, Position = 0)]
        [string]$Path,

        [Parameter(Mandatory = $false)]
        [int]$ExpectMachine = 0xAA64,

        [switch]$AllowNonArm64
    )

    if ([string]::IsNullOrWhiteSpace($Path)) {
        throw "Verify-PeMachine: -Path is required and must not be empty."
    }
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        throw "Verify-PeMachine: PE file not found: $Path"
    }
    if ($ExpectMachine -notin @(0xAA64, 0x8664)) {
        throw ("Verify-PeMachine: -ExpectMachine must be 0xAA64 (ARM64) or 0x8664 (x64), got 0x{0:X4}." -f $ExpectMachine)
    }
    $fullPath = (Resolve-Path -LiteralPath $Path).ProviderPath

    $expectedMachine = $ExpectMachine

    $stream = $null
    $reader = $null
    $machine = $null
    $numberOfSections = $null
    $sizeOfOptionalHeader = $null
    $optionalHeaderMagic = $null

    try {
        $stream = [System.IO.File]::OpenRead($fullPath)
        $reader = New-Object System.IO.BinaryReader($stream)
        $fileLength = $stream.Length

        if ($fileLength -lt 64) {
            throw "Not a PE file ($fullPath): file is only $fileLength byte(s), smaller than the 64-byte DOS header."
        }

        # DOS header: 'MZ' = bytes 0x4D 0x5A (little-endian value 0x5A4D).
        $mzByte0 = $reader.ReadByte()
        $mzByte1 = $reader.ReadByte()
        if ($mzByte0 -ne 0x4D -or $mzByte1 -ne 0x5A) {
            throw ("Not a PE file ({0}): DOS header MZ (0x5A4D) not found, found 0x{1:X2} 0x{2:X2}." -f $fullPath, $mzByte0, $mzByte1)
        }

        # e_lfanew: Int32 little-endian at offset 0x3C.
        [void]$stream.Seek(0x3C, [System.IO.SeekOrigin]::Begin)
        $eLfanew = $reader.ReadInt32()
        if ($eLfanew -lt 0 -or $eLfanew -gt ($fileLength - 24)) {
            throw ("Not a PE file ({0}): e_lfanew offset {1} is out of range for a {2}-byte file." -f $fullPath, $eLfanew, $fileLength)
        }

        # PE signature 'PE\0\0' at e_lfanew.
        [void]$stream.Seek($eLfanew, [System.IO.SeekOrigin]::Begin)
        $signature = $reader.ReadBytes(4)
        if ($signature.Length -lt 4 -or $signature[0] -ne 0x50 -or $signature[1] -ne 0x45 -or $signature[2] -ne 0x00 -or $signature[3] -ne 0x00) {
            throw "Not a PE file ($fullPath): PE signature (PE\0\0) not found at e_lfanew offset $eLfanew."
        }

        # COFF header (20 bytes) immediately follows the signature:
        #   Machine              UInt16 at +0
        #   NumberOfSections     UInt16 at +2
        #   TimeDateStamp        UInt32 at +4
        #   PointerToSymbolTable UInt32 at +8
        #   NumberOfSymbols      UInt32 at +12
        #   SizeOfOptionalHeader UInt16 at +16
        #   Characteristics      UInt16 at +18
        $machine = $reader.ReadUInt16()
        $numberOfSections = $reader.ReadUInt16()
        $null = $reader.ReadBytes(12)
        $sizeOfOptionalHeader = $reader.ReadUInt16()
        $null = $reader.ReadUInt16()

        # OptionalHeader Magic: UInt16 little-endian at COFF+20.
        # PE32+ = 0x20B (expected for ARM64 Windows), PE32 = 0x10B.
        if ($sizeOfOptionalHeader -ge 2) {
            if (($stream.Position + 2) -gt $fileLength) {
                throw "Truncated PE file ($fullPath): OptionalHeader Magic lies beyond end of file."
            }
            $optionalHeaderMagic = $reader.ReadUInt16()
        }
    }
    finally {
        if ($null -ne $reader) {
            $reader.Dispose()
        }
        if ($null -ne $stream) {
            $stream.Dispose()
        }
    }

    $machineName = switch ([int]$machine) {
        0xAA64 { 'ARM64' }
        0x8664 { 'x64 (AMD64)' }
        0x014C { 'x86 (I386)' }
        0x01C0 { 'ARM' }
        0x01C4 { 'ARMNT (ARMv7 Thumb-2)' }
        0x01F0 { 'PowerPCBE' }
        0xA641 { 'ARM64EC' }
        0x0200 { 'IA64' }
        default { 'Unknown' }
    }

    $machineHex = '0x{0:X4}' -f [int]$machine

    if ($null -ne $optionalHeaderMagic) {
        $optionalHeaderMagicHex = '0x{0:X}' -f [int]$optionalHeaderMagic
        if ([int]$optionalHeaderMagic -eq 0x20B) {
            $optionalHeaderType = 'PE32+'
        }
        elseif ([int]$optionalHeaderMagic -eq 0x10B) {
            $optionalHeaderType = 'PE32'
        }
        else {
            $optionalHeaderType = 'Unknown'
        }
    }
    else {
        $optionalHeaderMagicHex = $null
        $optionalHeaderType = 'None'
    }

    $expectedMachineName = switch ([int]$expectedMachine) {
        0xAA64 { 'ARM64' }
        0x8664 { 'x64 (AMD64)' }
        default { 'Unknown' }
    }
    $expectedMachineHex = '0x{0:X4}' -f [int]$expectedMachine

    $result = [PSCustomObject]@{
        Path                    = $fullPath
        Machine                 = [int]$machine
        MachineHex              = $machineHex
        MachineName             = $machineName
        NumberOfSections        = [int]$numberOfSections
        SizeOfOptionalHeader    = [int]$sizeOfOptionalHeader
        OptionalHeaderMagic     = $optionalHeaderMagic
        OptionalHeaderMagicHex  = $optionalHeaderMagicHex
        OptionalHeaderType      = $optionalHeaderType
        IsArm64                 = ([int]$machine -eq 0xAA64)
        IsPE32Plus              = ($optionalHeaderMagic -eq 0x20B)
        ExpectedMachine         = [int]$expectedMachine
        ExpectedMachineHex      = $expectedMachineHex
        ExpectedMachineName     = $expectedMachineName
        MatchesExpected         = ([int]$machine -eq [int]$expectedMachine)
    }

    if (-not $result.MatchesExpected -and -not $AllowNonArm64) {
        throw ("PE Machine mismatch for '{0}': expected {1} ({2}) but found {3} ({4}). " +
               'Refusing to treat it as the expected architecture binary.') -f $fullPath, $expectedMachineHex, $expectedMachineName, $machineHex, $machineName
    }

    return $result
}

# Main block: runs only when executed as a script ('& .\verify-pe.ps1 ...'
# or 'powershell -File ...'), not when dot-sourced ('. .\verify-pe.ps1').
$isDotSourced = ($MyInvocation.InvocationName -eq '.')
if (-not $isDotSourced) {
    if ([string]::IsNullOrWhiteSpace($Path)) {
        throw 'verify-pe.ps1: -Path is required. Example: powershell -File .\scripts\verify-pe.ps1 -Path .\target\aarch64-pc-windows-msvc\release\PassGen-Next.exe'
    }

    $ErrorActionPreference = 'Stop'

    $peInfo = Verify-PeMachine -Path $Path -ExpectMachine $ExpectMachine

    Write-Host ('PE file:              {0}' -f $peInfo.Path)
    Write-Host ('Machine:              {0} ({1})' -f $peInfo.MachineHex, $peInfo.MachineName)
    Write-Host ('NumberOfSections:     {0}' -f $peInfo.NumberOfSections)
    if ($null -ne $peInfo.OptionalHeaderMagic) {
        Write-Host ('OptionalHeader Magic: {0} ({1})' -f $peInfo.OptionalHeaderMagicHex, $peInfo.OptionalHeaderType)
    }
    else {
        Write-Warning 'No OptionalHeader present (SizeOfOptionalHeader = 0).'
    }
    if (-not $peInfo.IsPE32Plus) {
        Write-Warning ('Expected PE32+ OptionalHeader Magic 0x20B for a {0} Windows executable, but found {1} ({2}).' -f $peInfo.ExpectedMachineName, $peInfo.OptionalHeaderMagicHex, $peInfo.OptionalHeaderType)
    }
    Write-Host ('Result:               OK - {0} PE (Machine {1}, expected {2} / {3})' -f $peInfo.MachineName, $peInfo.MachineHex, $peInfo.ExpectedMachineHex, $peInfo.ExpectedMachineName)

    # Emit the object so callers using '&' can capture it, e.g.
    #   $info = & .\scripts\verify-pe.ps1 -Path $exe
    Write-Output $peInfo
}
