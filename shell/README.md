# shell — Windows TSF 文本服务（Rust / `windows` crate）

产物：`dist\mosa_ime.dll`（x64，静态 CRT，不依赖 vcruntime140.dll）。

## 构建 / 注册 / 自测

```powershell
# 构建（内部会设 RUSTFLAGS=-C target-feature=+crt-static，cargo 不在 PATH）
powershell -ExecutionPolicy Bypass -File shell\build.ps1

# 注册（HKCU COM + HKCU CTF profile 回退；完整 TSF 注册需要管理员，
# 正式安装走 installer\install.ps1，它会自提权）
powershell -ExecutionPolicy Bypass -File shell\register.ps1
powershell -ExecutionPolicy Bypass -File shell\unregister.ps1

# COM/TSF 自测
shell\target\release\smoke.exe              # CoCreateInstance + QI 四个 TSF 接口
shell\target\release\smoke.exe --activate   # 另建真实 ITfThreadMgr 驱动 Activate/Deactivate + DllCanUnloadNow
$env:MOSA_DEBUG=1   # 打开 %LOCALAPPDATA%\MosaIME\mosa.log
```

`MosaActivateForTest()` / `MosaDeactivateForTest()` 是自动化钩子（当前线程建
`ITfThreadMgr` 并激活/停用 profile），供 `test\run_test.ps1` 调用。

## 已知环境限制（重要）

TSF 只加载注册到 **HKLM** 的 TIP。非管理员运行时
`ITfInputProcessorProfiles::Register/AddLanguageProfile`、
`ITfProfileMgr::RegisterProfile`、`ITfCategoryMgr::RegisterCategory` 会返回
`E_FAIL`，`HKLM\Software\Microsoft\CTF\TIP` 写入被拒绝。因此：

- `DllRegisterServer` 在非提权下只写 HKCU COM / CTF profile / 用户语言列表，
  把 API 的 HRESULT 打到 stderr，仍返回 `S_OK`；
- 完整体验请用 `installer\install.ps1`（自提权）安装；
- 测试宿主 `test\run_test.ps1 -NoActivate` 可在非提权下通过，
  完整打字需在管理员安装/注册后跑。

管理机注册参考（需管理员）：

```powershell
# 1) HKLM\Software\Classes\CLSID\{7C3E2A10-...}\InprocServer32 = <dll 绝对路径>, ThreadingModel=Apartment
# 2) ITfInputProcessorProfiles::Register + AddLanguageProfile(0x0804, GUID_PROFILE) + EnableLanguageProfile
# 3) ITfCategoryMgr::RegisterCategory(CLSID, GUID_TFCAT_TIP_KEYBOARD, CLSID)
# 4) Ensure HKCU\...\User Profile\zh-Hans-CN\0804:{CLSID}{PROFILE}=1 and profile Enable=1
```

## 代码结构

| 文件 | 内容 |
|---|---|
| `src/lib.rs` | 导出、`IClassFactory`、`DllCanUnloadNow` 计数 |
| `src/com.rs` | `ITfTextInputProcessor` / 三个 sink / 按键状态机 / 测试钩子 |
| `src/edit.rs` | `ITfEditSession`：组合建立、更新、上屏、取消、候选窗定位 |
| `src/candidate.rs` | 自绘 GDI 候选窗（9 行、置顶、不抢焦点、点击上屏） |
| `src/engine.rs` | TCP 客户端（`Q/S/P`）：每次查询短连接，未启动时后台拉起 `tenth.exe` |
| `src/reg.rs` | 注册/反注册（HKCU + TSF profile API + CTF 键回退） |
| `src/session.rs` | 共享状态（`UiState` 仅限 TSF apartment 线程） |
| `src/bin/smoke.rs` | 自测程序 |
