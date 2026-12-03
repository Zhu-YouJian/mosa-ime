<#
.SYNOPSIS
    Unregister the Mosa IME text service for the current user.
#>
[CmdletBinding()]
param(
    [string]$Dll = (Join-Path (Split-Path $PSScriptRoot -Parent) 'dist\mosa_ime.dll')
)

$ErrorActionPreference = 'Continue'
$clsid = '{7C3E2A10-9B4D-4F6E-8A21-5D0C9E7B3F41}'
$profileGuid = '{A1B2C3D4-E5F6-4A7B-9C8D-0E1F2A3B4C5D}'

if (-not (Test-Path $Dll)) {
    Write-Error "DLL not found: $Dll"
    exit 1
}
$Dll = (Resolve-Path $Dll).Path

$proc = Start-Process -FilePath 'regsvr32.exe' -ArgumentList '/u', '/s', "`"$Dll`"" -Wait -PassThru
$code = $proc.ExitCode
Write-Host "regsvr32 /u /s exited with $code"

$inproc = "HKCU:\Software\Classes\CLSID\$clsid"
$tipKey = "HKCU:\Software\Microsoft\CTF\TIP\$clsid\LanguageProfile\0x00000804\$profileGuid"
if (Test-Path $inproc) { Write-Warning "CLSID key still present: $inproc" }
if (Test-Path $tipKey) { Write-Warning "TSF language profile still present: $tipKey" }

Write-Host 'unregister: done'
exit 0
