# 魔沙输入法 — 架构与接口契约 v1

> 本文件是各子任务之间**唯一的接口契约**。实现与契约冲突时，先改契约并在汇报中说明，不许单方面偏离。

## 1. 组件

| 组件 | 形态 | 位置 |
|---|---|---|
| 壳 shell | Windows TSF 文本服务 DLL（Rust cdylib，MSVC 工具链） | `shell/` → 产物 `mosa_ime.dll` |
| 引擎 engine | Tenth 脚本进程，TCP 服务 | `engine/engine.th` |
| 运行时 runtime | Tenth 运行时（随仓库分发） | `runtime/tenth.exe`、`runtime/std/` |
| 词库 dict | TSV | `dict/dict.tsv` |
| 测试 test | C# WinForms 宿主 + 自动化脚本 | `test/` |
| 安装器 installer | PowerShell 脚本 + 打包脚本 | `installer/` |

数据流：应用按键 → TSF 壳 → 组合串 → TCP 查询 → Tenth 引擎（词库/排序/学习）→ 候选 → 候选窗 → 上屏（ITfRange::SetText）。

## 2. 安装布局

安装根目录：`%LOCALAPPDATA%\MosaIME\`

```
MosaIME\
  mosa_ime.dll
  runtime\tenth.exe
  runtime\std\...
  runtime\LICENSE-Tenth.txt
  engine\engine.th
  engine\dict.tsv
  user.tsv          (运行时生成)
```

安装需要管理员权限（TSF 文本服务必须写 HKLM 机器级注册）；安装器自提权，DLL 的 COM 注册同时写 HKCU 与 HKLM，profile 用 `ITfInputProcessorProfiles` 写 HKLM 的 CTF 键。

## 3. 固定标识

| 名称 | 值 |
|---|---|
| CLSID_MosaIme | `{7C3E2A10-9B4D-4F6E-8A21-5D0C9E7B3F41}` |
| GUID_PROFILE | `{A1B2C3D4-E5F6-4A7B-9C8D-0E1F2A3B4C5D}` |
| 语言 | `0x0804`（zh-CN） |
| 显示名 | `魔沙输入法` |
| 英文名 | `Mosa IME` |

## 4. 引擎协议（TCP 127.0.0.1）

端口：环境变量 `MOSA_PORT`，缺省 `39391`。词库路径：`MOSA_DICT`，缺省 `engine/dict.tsv`（相对安装根目录）。

- 编码 UTF-8，`\n` 结尾，字段用 `\t` 分隔。
- 启动完成后必须输出一行 `READY`（stdout，flush），壳据此判断就绪。
- 请求/响应：

| 请求 | 响应 |
|---|---|
| `Q\t<pinyin>\t<limit>` | `R\t<n>` 后跟 n 行 `C\t<word>\t<score>` |
| `S\t<word>` | `OK`（记一次用户选择） |
| `P` | `OK`（心跳） |

- `<pinyin>`：小写 a–z 与 `'`，无空格、无音调。
- `<score>`：整数，越大越靠前。
- 查询超时 500ms。**壳每次查询使用短连接**（连上→一问一答→关闭），避免某个程序长期占用连接把引擎卡在 `accept`；引擎对空闲连接 1.5s 超时断开。

## 5. 词库格式

`pinyin\tword\tfreq\n`，UTF-8，按 pinyin 字节升序；`pinyin` 无音调，`ü` 写作 `v`。`freq` 为整数词频。

## 6. 壳行为

- 组合串：用户键入的 a–z 与 `'`；显示组合时去掉 `'`。
- 每次编辑（键入/退格）向引擎查询 `limit=9`。
- 按键：

| 按键 | 行为 |
|---|---|
| a–z / `'` | 开始或追加组合，查询候选 |
| Backspace | 删除组合串最后一个字符；空则结束组合 |
| Space | 上屏当前选中候选；无候选则上屏原组合串 |
| 1–9 | 上屏对应候选 |
| Enter | 上屏首个候选；无候选则上屏原组合串 |
| Esc | 取消组合，不上屏 |
| Up / Down | 移动选中项 |
| PageUp / PageDown | 翻页（每页 9 个） |

- 候选窗：9 行，行首 `1.`–`9.`，当前项高亮；鼠标点击上屏；跟随光标下方，超出屏幕时夹取；`WS_EX_NOACTIVATE` + 置顶，不抢焦点。
- 失焦：取消组合。
- 上屏成功后向引擎发 `S\t<word>`。
- 非组合状态下，除 a–z / `'` 外的按键一律放行，不得吞键。

## 7. 注册

`DllRegisterServer`：

1. 写 `HKCU\Software\Classes\CLSID\{CLSID}\InprocServer32`：默认值 = DLL 绝对路径，`ThreadingModel` = `Apartment`。
2. `CoCreateInstance(CLSID_TF_InputProcessorProfiles)` → `Register(CLSID)`、`AddLanguageProfile(CLSID, 0x0804, GUID_PROFILE, "魔沙输入法", ...)`、`EnableLanguageProfile(..., TRUE)`。
3. `ITfCategoryMgr::RegisterCategory(CLSID, GUID_TFCAT_TIP_KEYBOARD, CLSID)`。

`DllUnregisterServer` 逆操作。注册失败时返回非 0 HRESULT 并在 `DllRegisterServer` 中可诊断。

**测试钩子**（仅用于自动化验证，不影响产品路径）：DLL 额外导出 `MosaActivateForTest()` / `MosaDeactivateForTest()`：在当前线程创建 `ITfThreadMgr` 并激活/停用本输入法 profile，返回 HRESULT。

## 8. 非目标（v1 明确不做）

云输入、皮肤、双拼、简繁转换、模糊音、自定义短语、多用户配置同步。词库只做全拼精确 + 前缀匹配。
