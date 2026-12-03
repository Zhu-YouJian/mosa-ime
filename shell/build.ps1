<#
.SYNOPSIS
    Build mosa_ime.dll (x64, static CRT) and copy it to <repo>\dist\.
#>
[CmdletBinding()]
param()

$ErrorActionPreference = 'Continue'
$repoRoot = Split-Path $PSScriptRoot -Parent
$cargo = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
if (-not (Test-Path $cargo)) {
    Write-Error "cargo not found at $cargo"
    exit 1
}

# Static CRT: the DLL gets injected into arbitrary host processes and must not
# depend on vcruntime140.dll being present on the target machine.
$env:RUSTFLAGS = '-C target-feature=+crt-static'

Push-Location $PSScriptRoot
try {
    & $cargo build --release 2>&1 | ForEach-Object { Write-Host $_ }
    if ($LASTEXITCODE -ne 0) {
        Write-Error "cargo build failed with exit code $LASTEXITCODE"
        exit 1
    }

    $dll = Join-Path $PSScriptRoot 'target\release\mosa_ime.dll'
    if (-not (Test-Path $dll)) {
        Write-Error "expected build output missing: $dll"
        exit 1
    }
    $dist = Join-Path $repoRoot 'dist'
    New-Item -ItemType Directory -Force -Path $dist | Out-Null
    Copy-Item $dll (Join-Path $dist 'mosa_ime.dll') -Force

    $final = Join-Path $dist 'mosa_ime.dll'
    Write-Host "built: $final"
    Write-Host ("size : {0:N0} bytes" -f (Get-Item $final).Length)
} finally {
    Pop-Location
}
