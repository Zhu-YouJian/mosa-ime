<#
    test/run_test.ps1 — 魔沙输入法 TSF 端到端测试驱动（.NET Framework 4.x + csc，零外部依赖）

    用法（Windows PowerShell 5.1）:
      powershell -ExecutionPolicy Bypass -File test\run_test.ps1                # 默认 WPF 宿主
      powershell -ExecutionPolicy Bypass -File test\run_test.ps1 -Host winforms # RichTextBox 宿主
      powershell -ExecutionPolicy Bypass -File test\run_test.ps1 -NoActivate    # 只验注册 + COM 创建

    退出码:
      0  通过（打字模式上屏「你好」且已断言 TIP 是魔沙 / -NoActivate 注册与 COM 创建成功）
      1  上屏内容不符（含什么都没上屏）
      2  DLL 加载 / DllRegisterServer / COM 创建失败
      3  MosaActivateForTest 返回非 0（HRESULT 见运行日志）
      4  dist 下找不到 mosa_ime.dll（先跑 shell/build.ps1）
      5  激活后断言「当前 TIP = 魔沙」失败（系统 IME 可能抢键），未打字
      10 TSF 链路通、引擎未就绪（上屏 "nihao"）；或激活失败时英文布局原样上屏
#>
[CmdletBinding()]
param(
    # 参数名不能叫 $Host（PowerShell 只读自动变量），对外用 -Host 走别名
    [Alias('Host')]
    [ValidateSet('winforms', 'wpf')]
    [string]$HostKind = 'wpf',

    [switch]$NoActivate
)

$ErrorActionPreference = 'Stop'

$testDir  = $PSScriptRoot
$repoRoot = Split-Path -Parent $testDir
$binDir   = Join-Path $testDir 'bin'

function Find-Csc {
    $direct = 'C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe'
    if (Test-Path $direct) { return $direct }
    foreach ($root in @('C:\Windows\Microsoft.NET\Framework64', 'C:\Windows\Microsoft.NET\Framework')) {
        if (-not (Test-Path $root)) { continue }
        $hit = Get-ChildItem $root -Directory -Filter 'v4*' -ErrorAction SilentlyContinue |
               Sort-Object Name -Descending |
               ForEach-Object { Join-Path $_.FullName 'csc.exe' } |
               Where-Object { Test-Path $_ } |
               Select-Object -First 1
        if ($hit) { return $hit }
    }
    return $null
}

# 日志可能被 .NET 以 UTF-8 或系统 ANSI(936) 写出，两种都试
function Read-LogText([string]$path) {
    if (-not (Test-Path $path)) { return '' }
    try {
        $bytes = [System.IO.File]::ReadAllBytes($path)
        if ($bytes.Length -eq 0) { return '' }
        $utf8 = [System.Text.Encoding]::UTF8.GetString($bytes)
        if ($utf8.IndexOf([char]0xFFFD) -ge 0) {
            return [System.Text.Encoding]::GetEncoding(936).GetString($bytes)
        }
        return $utf8.TrimStart([char]0xFEFF)
    }
    catch { return '' }
}

Write-Host '=== 魔沙输入法 TSF 端到端测试 ===' -ForegroundColor Cyan
Write-Host ("宿主: {0}   模式: {1}" -f $HostKind, $(if ($NoActivate) { '--no-activate（只验注册/COM）' } else { '完整打字' }))
Write-Host "仓库根: $repoRoot"
Write-Host "测试目录: $testDir"

# ---- 1. 找 csc ----
$csc = Find-Csc
if (-not $csc) {
    Write-Host '[错误] 未找到 csc.exe（需要 .NET Framework 4.x）' -ForegroundColor Red
    exit 1
}
$fwDir  = Split-Path -Parent $csc
$wpfDir = Join-Path $fwDir 'WPF'
Write-Host "csc: $csc"

# ---- 2. 组装编译命令 ----
if ($HostKind -eq 'wpf') {
    $src = Join-Path $testDir 'MosaImeWpfTest.cs'
    $exe = Join-Path $binDir 'MosaImeWpfTest.exe'
    $refs = @(
        (Join-Path $wpfDir 'PresentationFramework.dll'),
        (Join-Path $wpfDir 'PresentationCore.dll'),
        (Join-Path $wpfDir 'WindowsBase.dll'),
        (Join-Path $fwDir 'System.Xaml.dll')
    )
    $hostDesc = 'WPF TextBox（TSF 支持更可靠）'
}
else {
    $src = Join-Path $testDir 'MosaImeTest.cs'
    $exe = Join-Path $binDir 'MosaImeTest.exe'
    $refs = @(
        (Join-Path $fwDir 'System.Windows.Forms.dll'),
        (Join-Path $fwDir 'System.Drawing.dll')
    )
    $hostDesc = 'WinForms RichTextBox'
}

if (-not (Test-Path $src)) {
    Write-Host "[错误] 缺源码: $src" -ForegroundColor Red
    exit 1
}
$missingRefs = @($refs | Where-Object { -not (Test-Path $_) })
if ($missingRefs.Count -gt 0) {
    Write-Host ('[错误] 缺少程序集引用: ' + ($missingRefs -join ', ')) -ForegroundColor Red
    exit 1
}
if (-not (Test-Path $binDir)) { New-Item -ItemType Directory -Path $binDir -Force | Out-Null }

$cscArgs = @('/nologo', '/target:winexe')
foreach ($r in $refs) { $cscArgs += "/r:$r" }
$cscArgs += "/out:$exe"
$cscArgs += $src

Write-Host ''
Write-Host '--- 编译 ---' -ForegroundColor Cyan
Write-Host ("宿主: {0}" -f $hostDesc)
Write-Host ("命令: csc {0}" -f ($cscArgs -join ' '))

$compileLog = Join-Path $binDir ("compile_{0}.log" -f $HostKind)
Push-Location $repoRoot
try {
    & $csc @cscArgs 2>&1 | Tee-Object -FilePath $compileLog | ForEach-Object { Write-Host $_ }
    $cscExit = $LASTEXITCODE
}
finally {
    Pop-Location
}
if ($cscExit -ne 0) {
    Write-Host ("[错误] 编译失败，csc 退出码 {0}（日志 {1}）" -f $cscExit, $compileLog) -ForegroundColor Red
    exit 1
}
Write-Host ("[编译成功] {0}" -f $exe) -ForegroundColor Green

# ---- 3. 检查 dist DLL（打包布局优先）----
$dllCandidates = @(
    (Join-Path $repoRoot 'dist\MosaIME\mosa_ime.dll'),
    (Join-Path $repoRoot 'dist\mosa_ime.dll')
)
$dll = $dllCandidates | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $dll) {
    Write-Host ''
    Write-Host '[待集成] 未找到 dist\MosaIME\mosa_ime.dll，也没有 dist\mosa_ime.dll' -ForegroundColor Yellow
    Write-Host '先跑 shell/build.ps1 产出壳 DLL，再重跑本脚本。' -ForegroundColor Yellow
    Write-Host '（编译环节已通过，测试宿主待壳产物即可联调。）' -ForegroundColor Yellow
    exit 4
}
Write-Host ("DLL: {0}" -f $dll)

# ---- 4. 运行 ----
$env:MOSA_ROOT = $repoRoot
Write-Host ''
Write-Host '--- 运行 ---' -ForegroundColor Cyan
Write-Host ("MOSA_ROOT={0}" -f $env:MOSA_ROOT)

$outLog = Join-Path $binDir ("stdout_{0}.log" -f $HostKind)
$errLog = Join-Path $binDir ("stderr_{0}.log" -f $HostKind)
Remove-Item $outLog, $errLog -ErrorAction SilentlyContinue

if ($NoActivate) { Write-Host ("命令行: {0} --no-activate" -f $exe) }
else { Write-Host ("命令行: {0}" -f $exe) }

# 注意：PS 5.1 的 Start-Process -PassThru 不返回 ExitCode（只有 -Wait 才有），
# 这里直接用 .NET Process API：既拿得到真实退出码，又能加 60s 超时。
$psi = New-Object System.Diagnostics.ProcessStartInfo
$psi.FileName = $exe
$psi.WorkingDirectory = $repoRoot
$psi.UseShellExecute = $false
$psi.RedirectStandardOutput = $true
$psi.RedirectStandardError = $true
$psi.CreateNoWindow = $true
if ($NoActivate) { $psi.Arguments = '--no-activate' }

$proc = New-Object System.Diagnostics.Process
$proc.StartInfo = $psi
$sw = [System.Diagnostics.Stopwatch]::StartNew()
[void]$proc.Start()
$outBuf = New-Object System.IO.MemoryStream
$errBuf = New-Object System.IO.MemoryStream
$tOut = $proc.StandardOutput.BaseStream.CopyToAsync($outBuf)
$tErr = $proc.StandardError.BaseStream.CopyToAsync($errBuf)

if (-not $proc.WaitForExit(60000)) {
    try { $proc.Kill() } catch { }
    $sw.Stop()
    Write-Host '[错误] 测试进程 60s 未退出，已强制终止' -ForegroundColor Red
    exit 1
}
[void]$tOut.Wait(5000)
[void]$tErr.Wait(5000)
$sw.Stop()

$outBytes = $outBuf.ToArray()
$errBytes = $errBuf.ToArray()
[System.IO.File]::WriteAllBytes($outLog, $outBytes)
[System.IO.File]::WriteAllBytes($errLog, $errBytes)

if ($null -eq $proc.ExitCode) {
    Write-Host '[错误] 无法取得测试进程退出码' -ForegroundColor Red
    exit 1
}
$code = [int]$proc.ExitCode

Write-Host ''
Write-Host '--- 测试宿主输出 ---' -ForegroundColor Cyan
$outText = Read-LogText $outLog
if ($outText.Trim().Length -eq 0) {
    # winexe 偶发无法写 stdout 时，退回 exe 自己写的 last_run*.log
    foreach ($fb in @((Join-Path $binDir 'last_run_wpf.log'), (Join-Path $binDir 'last_run.log'))) {
        $t = Read-LogText $fb
        if ($t.Trim().Length -gt 0) { $outText = $t; Write-Host ("(stdout 为空，改读 {0})" -f $fb) -ForegroundColor DarkGray; break }
    }
}
if ($outText.Trim().Length -gt 0) { Write-Host $outText.TrimEnd() }
else { Write-Host '(无输出)' -ForegroundColor DarkGray }

$errText = Read-LogText $errLog
if ($errText.Trim().Length -gt 0) {
    Write-Host '--- stderr ---' -ForegroundColor DarkYellow
    Write-Host $errText.TrimEnd()
}

# ---- 5. 中文诊断 ----
Write-Host ''
Write-Host ("--- 结论（耗时 {0:N1}s，退出码 {1}）---" -f $sw.Elapsed.TotalSeconds, $code) -ForegroundColor Cyan
switch ($code) {
    0 {
        if ($NoActivate) { Write-Host '[通过] DLL 已加载、DllRegisterServer 成功、COM 类可创建' -ForegroundColor Green }
        else { Write-Host '[通过] 上屏「你好」，TSF 链路与引擎均正常' -ForegroundColor Green }
    }
    1 {
        Write-Host '[失败] 上屏内容与期望不符' -ForegroundColor Red
        Write-Host '        排查看上面 RESULT=[]：空 = TSF 没接管按键；乱码 = 编码/字体；其他 = 组合逻辑。' -ForegroundColor Red
        Write-Host '        若 RESULT=[nihao] 但退出码是 1，说明引擎侧查询超时或未启动，检查 runtime\tenth.exe。' -ForegroundColor Red
    }
    2 {
        Write-Host '[失败] DLL 加载 / DllRegisterServer / COM 创建失败（HRESULT 见上方）' -ForegroundColor Red
        Write-Host '        检查 HKCU\Software\Classes\CLSID\{7C3E2A10-9B4D-4F6E-8A21-5D0C9E7B3F41}\InprocServer32。' -ForegroundColor Red
    }
    3 {
        Write-Host '[失败] MosaActivateForTest 返回非 0 —— 测试钩子拿不到 ITfThreadMgr 或激活不了 profile' -ForegroundColor Red
        Write-Host '        HRESULT 已在上方打印；0x80040154=类未注册，0x80004005=E_FAIL，0x80070005=拒绝访问。' -ForegroundColor Red
    }
    4 {
        Write-Host '[待集成] 缺 dist DLL' -ForegroundColor Yellow
    }
    5 {
        Write-Host '[失败] 激活后断言失败：当前线程的激活 TIP 不是魔沙输入法' -ForegroundColor Red
        Write-Host '        说明有别的输入法（如微软拼音）在吃键，测试已停止打字，不会误报「你好」。' -ForegroundColor Red
        Write-Host '        排查看上面的 clsid/guidProfile 实际值：壳的 DllRegisterServer 是否真的注册了 profile。' -ForegroundColor Red
    }
    10 {
        Write-Host '[半通] TSF 链路通、引擎未就绪：按键进了壳，但候选没回来，组合串原样上屏' -ForegroundColor Yellow
        Write-Host '       检查 MOSA_ROOT 下的 engine\engine.th 与 runtime\tenth.exe 是否就位、39391 端口是否可用。' -ForegroundColor Yellow
    }
    default {
        Write-Host ("[失败] 未知退出码 {0}" -f $code) -ForegroundColor Red
    }
}

exit $code
