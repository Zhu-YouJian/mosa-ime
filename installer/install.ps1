# 魔沙输入法 安装脚本（注册 TSF 需要管理员权限，会弹一次 UAC）
# 用法：右键“使用 PowerShell 运行”，或在终端执行 powershell -ExecutionPolicy Bypass -File install.ps1
$ErrorActionPreference = 'Stop'
$clsid = '{7C3E2A10-9B4D-4F6E-8A21-5D0C9E7B3F41}'
$src = $PSScriptRoot
$target = Join-Path $env:LOCALAPPDATA 'MosaIME'

# 0. 自提权（TSF 文本服务必须写 HKLM）
$principal = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Write-Host '注册输入法需要管理员权限，正在请求提权...' -ForegroundColor Yellow
    Start-Process powershell.exe -Verb RunAs -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`""
    exit
}

function Fail($msg) { Write-Host "安装失败：$msg" -ForegroundColor Red; exit 1 }

Write-Host '魔沙输入法 安装程序' -ForegroundColor Cyan
Write-Host "安装目录：$target"

# 1. 升级前先注销旧 DLL
$oldDll = Join-Path $target 'mosa_ime.dll'
if (Test-Path $oldDll) {
    Write-Host '检测到旧版本，先卸载注册...'
    Get-Process tenth -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith($target) } | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Process regsvr32.exe -ArgumentList "/s `"$oldDll`"" -Wait -ErrorAction SilentlyContinue
}

# 2. 复制文件
New-Item -ItemType Directory -Force -Path $target | Out-Null
foreach ($item in @('mosa_ime.dll', 'runtime', 'engine', 'install.ps1', 'uninstall.ps1', 'install.cmd', 'README.md', 'LICENSE')) {
    $p = Join-Path $src $item
    if (Test-Path $p) {
        Copy-Item $p -Destination $target -Recurse -Force
    }
}
foreach ($required in @('mosa_ime.dll', 'runtime\tenth.exe', 'engine\engine.th', 'engine\dict.tsv')) {
    if (-not (Test-Path (Join-Path $target $required))) { Fail "缺少文件 $required" }
}

# 3. 引擎自启动（隐藏窗口）
$vbs = @'
Set fso = CreateObject("Scripting.FileSystemObject")
Set sh = CreateObject("WScript.Shell")
root = fso.GetParentFolderName(WScript.ScriptFullName)
sh.CurrentDirectory = root
sh.Environment("PROCESS")("MOSA_DICT") = root & "\engine\dict.tsv"
sh.Run """" & root & "\runtime\tenth.exe"" run engine\engine.th", 0, False
'@
Set-Content -Path (Join-Path $target 'engine.vbs') -Value $vbs -Encoding ASCII

$startup = [Environment]::GetFolderPath('Startup')
$shortcut = Join-Path $startup 'MosaIME Engine.lnk'
$ws = New-Object -ComObject WScript.Shell
$sc = $ws.CreateShortcut($shortcut)
$sc.TargetPath = Join-Path $target 'engine.vbs'
$sc.WorkingDirectory = $target
$sc.WindowStyle = 7
$sc.Description = '魔沙输入法 引擎'
$sc.Save()

# 4. 注册 TSF 文本服务（DLL 内部写 HKCU）
$dll = Join-Path $target 'mosa_ime.dll'
$p = Start-Process regsvr32.exe -ArgumentList "/s `"$dll`"" -Wait -PassThru
Start-Sleep -Milliseconds 500
if (-not (Test-Path "HKCU:\Software\Classes\CLSID\$clsid\InprocServer32")) {
    Fail "DLL 注册失败（regsvr32 退出码 $($p.ExitCode)）。请确认系统为 Windows 10/11 x64。"
}

# 4b. 确保输入法出现在 Win+Space 列表里。
#     TSF 的 profile API 在非提权/部分系统上会返回 E_FAIL 并把 Enable 留成 0，
#     这里直接补用户语言列表与 profile 键，避免“注册成功但列表里没有”。
$profileGuid = '{A1B2C3D4-E5F6-4A7B-9C8D-0E1F2A3B4C5D}'
$entry = "0804:$clsid$profileGuid"
$langKey = 'HKCU:\Control Panel\International\User Profile\zh-Hans-CN'
New-Item -Path $langKey -Force | Out-Null
Set-ItemProperty -Path $langKey -Name $entry -Value 1 -Type DWord
Set-ItemProperty -Path "HKCU:\Software\Microsoft\CTF\TIP\$clsid" -Name Enable -Value '1' -Type String
Set-ItemProperty -Path "HKCU:\Software\Microsoft\CTF\TIP\$clsid\LanguageProfile\0x00000804\$profileGuid" -Name Enable -Value 1 -Type DWord

# 刷新输入法宿主，让列表立即出现
Stop-Process -Name ctfmon -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 300
Start-Process 'C:\Windows\System32\ctfmon.exe' -ErrorAction SilentlyContinue
Stop-Process -Name TextInputHost -Force -ErrorAction SilentlyContinue

# 5. 写入“应用和功能”卸载项
$uninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\MosaIME'
New-Item -Path $uninstallKey -Force | Out-Null
$uninstaller = Join-Path $target 'MosaIME-Uninstall.exe'
$uninstallCmd = if (Test-Path $uninstaller) { "`"$uninstaller`"" } else { "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$target\uninstall.ps1`"" }
Set-ItemProperty -Path $uninstallKey -Name DisplayName -Value '魔沙输入法'
Set-ItemProperty -Path $uninstallKey -Name DisplayVersion -Value '1.0.1'
Set-ItemProperty -Path $uninstallKey -Name Publisher -Value 'Zhu-YouJian'
Set-ItemProperty -Path $uninstallKey -Name InstallLocation -Value $target
Set-ItemProperty -Path $uninstallKey -Name DisplayIcon -Value $dll
Set-ItemProperty -Path $uninstallKey -Name UninstallString -Value $uninstallCmd
Set-ItemProperty -Path $uninstallKey -Name NoModify -Value 1 -Type DWord
Set-ItemProperty -Path $uninstallKey -Name NoRepair -Value 1 -Type DWord

# 6. 立即启动引擎，减少首次输入等待
Start-Process -FilePath (Join-Path $target 'engine.vbs') -WindowStyle Hidden

Write-Host ''
Write-Host '安装完成。' -ForegroundColor Green
Write-Host '按 Win + Space 切换到「魔沙输入法」即可使用。'
Write-Host '如果语言列表里暂时没有，注销或重启一次后再试。'
