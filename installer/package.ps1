# 打包 Release：组装 dist\MosaIME 并压缩为 zip
# 前置：dist\mosa_ime.dll（shell/build.ps1 产物）、dict\dict.tsv、engine\engine.th
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$dist = Join-Path $root 'dist'
$pkg = Join-Path $dist 'MosaIME'
$version = '1.0.1'

foreach ($required in @('shell\target\release\mosa_ime.dll', 'dict\dict.tsv', 'engine\engine.th', 'runtime\tenth.exe')) {
    if (-not (Test-Path (Join-Path $root $required))) {
        throw "缺少 $required —— 先构建对应组件"
    }
}

if (Test-Path $pkg) { Remove-Item $pkg -Recurse -Force }
New-Item -ItemType Directory -Force -Path $pkg | Out-Null

Copy-Item (Join-Path $root 'shell\target\release\mosa_ime.dll') $pkg
Copy-Item (Join-Path $root 'runtime') $pkg -Recurse
New-Item -ItemType Directory -Force -Path (Join-Path $pkg 'engine') | Out-Null
Copy-Item (Join-Path $root 'engine\engine.th') (Join-Path $pkg 'engine')
Copy-Item (Join-Path $root 'dict\dict.tsv') (Join-Path $pkg 'engine\dict.tsv')
Copy-Item (Join-Path $root 'installer\install.ps1') $pkg
Copy-Item (Join-Path $root 'installer\uninstall.ps1') $pkg
Copy-Item (Join-Path $root 'installer\install.cmd') $pkg
Copy-Item (Join-Path $root 'README.md') $pkg
Copy-Item (Join-Path $root 'LICENSE') $pkg

# 可选：C# 安装器
$setup = Join-Path $root 'dist\MosaIME-Setup.exe'
if (Test-Path $setup) { Copy-Item $setup $pkg }
$uninst = Join-Path $root 'dist\MosaIME-Uninstall.exe'
if (Test-Path $uninst) { Copy-Item $uninst $pkg }

$zip = Join-Path $dist "MosaIME-v$version-win-x64.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path (Join-Path $pkg '*') -DestinationPath $zip -CompressionLevel Optimal
$size = [math]::Round((Get-Item $zip).Length / 1MB, 1)
Write-Host "打包完成：$zip（$size MB）" -ForegroundColor Green
