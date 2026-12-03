<#
.SYNOPSIS
    Register the Mosa IME text service for the current user (no admin needed).

.DESCRIPTION
    Calls DllRegisterServer through regsvr32 and then verifies:
      * HKCU\Software\Classes\CLSID\{CLSID}\InprocServer32 (DLL path + Apartment)
      * HKCU\Software\Microsoft\CTF\TIP\{CLSID}\LanguageProfile\0x00000804\{PROFILE}
        (written by ITfInputProcessorProfiles::AddLanguageProfile)
#>
[CmdletBinding()]
param(
    [string]$Dll = (Join-Path (Split-Path $PSScriptRoot -Parent) 'dist\mosa_ime.dll')
)

$ErrorActionPreference = 'Continue'
$clsid = '{7C3E2A10-9B4D-4F6E-8A21-5D0C9E7B3F41}'
$profileGuid = '{A1B2C3D4-E5F6-4A7B-9C8D-0E1F2A3B4C5D}'

if (-not (Test-Path $Dll)) {
    Write-Error "DLL not found: $Dll (run shell\build.ps1 first)"
    exit 1
}
$Dll = (Resolve-Path $Dll).Path
Write-Host "registering $Dll"

# regsvr32 is a GUI-subsystem binary: use Start-Process -Wait so the exit code
# and the registry writes are complete before verifying.
$proc = Start-Process -FilePath 'regsvr32.exe' -ArgumentList '/s', "`"$Dll`"" -Wait -PassThru
$code = $proc.ExitCode
Write-Host "regsvr32 /s exited with $code"

$ok = $true
$inproc = "HKCU:\Software\Classes\CLSID\$clsid\InprocServer32"
if (Test-Path $inproc) {
    $props = Get-ItemProperty $inproc
    $path = $props.'(default)'
    $threading = $props.ThreadingModel
    Write-Host "InprocServer32       : $path"
    Write-Host "InprocServer32 ThreadingModel : $threading"
    if ($path -ne $Dll) {
        Write-Warning "InprocServer32 default value differs from $Dll"
        $ok = $false
    }
    if ($threading -ne 'Apartment') {
        Write-Warning "ThreadingModel is '$threading', expected 'Apartment'"
        $ok = $false
    }
} else {
    Write-Warning "missing registry key: $inproc"
    $ok = $false
}

$tipKey = "HKCU:\Software\Microsoft\CTF\TIP\$clsid\LanguageProfile\0x00000804\$profileGuid"
if (Test-Path $tipKey) {
    Write-Host "TSF language profile: present ($tipKey)"
} else {
    Write-Warning "TSF language profile key missing: $tipKey"
    $ok = $false
}

if (-not $ok) {
    Write-Error "registration verification failed"
    exit 1
}
Write-Host 'register: OK'
exit 0
