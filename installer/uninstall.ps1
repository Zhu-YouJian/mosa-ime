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
Remove-ItemProperty -Path 'HKCU:\Control Panel\International\User Profile\zh-Hans-CN' -Name "0804:$clsid{A1B2C3D4-E5F6-4A7B-9C8D-0E1F2A3B4C5D}" -ErrorAction SilentlyContinue

# 文件（被占用时改为下次登录自动清理）
Start-Sleep -Milliseconds 300
try {
    Remove-Item $target -Recurse -Force -ErrorAction Stop
    Write-Host '已卸载。'
} catch {
    $runOnce = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\RunOnce'
    New-Item -Path $runOnce -Force | Out-Null
    Set-ItemProperty -Path $runOnce -Name 'MosaIMECleanup' -Value "cmd /c rd /s /q `"$target`""
    Write-Host '已注销输入法；部分文件被占用，将在下次登录时自动清理。'
}
