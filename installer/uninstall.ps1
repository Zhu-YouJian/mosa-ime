# 魔沙输入法 卸载脚本（免管理员）
$ErrorActionPreference = 'SilentlyContinue'
$clsid = '{7C3E2A10-9B4D-4F6E-8A21-5D0C9E7B3F41}'
$target = Join-Path $env:LOCALAPPDATA 'MosaIME'

Write-Host '正在卸载 魔沙输入法...'

# 停引擎
Get-Process tenth -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith($target) } | Stop-Process -Force

# 注销 DLL
$dll = Join-Path $target 'mosa_ime.dll'
if (Test-Path $dll) { Start-Process regsvr32.exe -ArgumentList "/s /u `"$dll`"" -Wait }

# 启动项、卸载项
Remove-Item (Join-Path ([Environment]::GetFolderPath('Startup')) 'MosaIME Engine.lnk') -Force
Remove-Item 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\MosaIME' -Recurse -Force
Remove-Item "HKCU:\Software\Classes\CLSID\$clsid" -Recurse -Force

# 文件
Start-Sleep -Milliseconds 300
Remove-Item $target -Recurse -Force

Write-Host '已卸载。'
