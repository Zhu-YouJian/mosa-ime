# 魔沙输入法 · Mosa IME

Windows 10 / 11 上的轻量拼音输入法。离线、无广告、安装包 5.8 MB。

选中「魔沙输入法」后，在任意支持输入法的程序里输入拼音，会弹出候选窗，按空格或数字选字上屏。词库和用户记录都保存在本机，不联网。

![魔沙输入法候选窗](docs/screenshot-crop.png)

## 功能

- **全拼输入**：输入 `nihao`，候选窗出现「你好」
- **键盘操作**：空格 / 数字键上屏，`↑` `↓` 选择，`PageUp` `PageDown` 翻页，`Backspace` 删字母，`Esc` 取消
- **本地学习**：记录你选过的词，常用词逐渐前移
- **离线词库**：约 12 万条常用词，安装后即可使用
- **完全离线**：不联网、无账号、无广告、无遥测
- **干净卸载**：文件装在用户目录，卸载时一并清理

## 系统要求

- Windows 10 或 Windows 11，64 位
- 仅支持 64 位程序；32 位程序无法加载本输入法

## 安装

1. 打开 [最新版本](https://github.com/Zhu-YouJian/mosa-ime/releases/latest)，下载 `MosaIME-v1.0.1-win-x64.zip`
2. 解压到任意目录
3. 双击 `install.cmd`，在 UAC 提示中点「是」
4. 按 `Win + Space`，在列表中选择「魔沙输入法」

安装会做三件事：

- 把程序复制到 `%LOCALAPPDATA%\MosaIME\`
- 向 Windows 注册输入法（需要管理员权限，所以会弹一次 UAC）
- 添加一个开机启动项，用于提前加载词库

如果按 `Win + Space` 没看到「魔沙输入法」，先注销并重新登录；仍然没有的话，重新运行一次 `install.cmd`。

## 使用

| 按键 | 作用 |
|---|---|
| `a`–`z`、`'` | 输入拼音 |
| `Space` | 上屏当前候选；没有候选时上屏原拼音 |
| `1`–`9` | 上屏对应候选 |
| `↑` `↓` | 移动选择 |
| `PageUp` / `PageDown` | 翻页 |
| `Backspace` | 删除一个字母 |
| `Enter` | 上屏首个候选 |
| `Esc` | 取消本次输入 |

## 卸载

打开「设置 → 应用 → 已安装的应用」，找到「魔沙输入法」并卸载；或运行安装目录里的 `uninstall.ps1`（需要管理员权限）。

## 常见问题

**按 Win + Space 看不到「魔沙输入法」**

Windows 会缓存输入法列表。先注销/重新登录；如果还没有，重新运行 `install.cmd`。注册输入法需要写系统级配置，UAC 提示是正常的。

**只能打拼音，没有候选窗**

检查任务管理器里有没有 `tenth.exe`（词库引擎）。没有的话，重新运行 `install.cmd`；或者关闭正在打字的程序再试一次。

**安装时提示"未知发布者"**

安装包没有做代码签名，SmartScreen 会拦一下。点「更多信息」→「仍要运行」即可。

**为什么安装要管理员权限？**

Windows 的输入法必须注册到系统级（HKLM），普通权限写不进去。程序本身装在用户目录，卸载不需要残留。

**32 位程序里能用吗？**

不能。当前只提供 64 位版本。

## 技术说明

给想了解实现的人：

- `shell/`：Windows TSF 文本服务（Rust + windows-rs），负责接收按键、显示组合串、画候选窗、上屏
- `engine/`：拼音引擎，用 Tenth 编写，运行在 Tenth 运行时上；通过本机 TCP 提供候选查询
- `dict/`：离线词库（jieba 词频 + pypinyin 注音，MIT 许可）
- `runtime/`：Tenth 运行时

壳和引擎是两个进程：引擎崩溃或重启不会影响正在打字的程序；壳只负责很薄的输入法协议层。

## 从源码构建

需要：Rust（MSVC 工具链）、Windows SDK、PowerShell 5.1、Python 3（仅重建词库时需要）。

```powershell
# 1. 构建输入法 DLL（输出到 dist\mosa_ime.dll）
powershell -ExecutionPolicy Bypass -File shell\build.ps1

# 2. 重新生成词库（可选；仓库已带 dict\dict.tsv）
py -3 -m pip install pypinyin
py -3 tools\build_dict.py

# 3. 打包发布 zip（输出到 dist\MosaIME-v1.0.1-win-x64.zip）
powershell -ExecutionPolicy Bypass -File installer\package.ps1
```

端到端测试（需要先注册输入法）：

```powershell
powershell -ExecutionPolicy Bypass -File test\run_test.ps1
```

## 目录结构

| 目录 | 内容 |
|---|---|
| `shell/` | TSF 输入法壳（Rust） |
| `engine/` | 拼音引擎（Tenth 脚本） |
| `dict/` | 词库与第三方许可 |
| `runtime/` | Tenth 运行时 |
| `installer/` | 安装、卸载、打包脚本 |
| `test/` | 端到端测试宿主 |
| `docs/` | 截图与接口约定 |

## 已知限制

- 仅支持全拼；双拼、简拼、简繁转换、云输入、皮肤尚未实现
- 仅支持 64 位 Windows
- 候选窗样式较简单，位置在部分程序中可能需要调整
- 未做代码签名，SmartScreen 会提示

## 版本记录

- **v1.0.1**：修复多程序同时使用时候选窗不出现；修复 Win + Space 列表偶发丢失
- **v1.0.0**：首个版本

## 赞助

如果这个输入法对你有用，可以请作者喝杯咖啡。赞助用于词库和兼容性维护。

| 微信支付 | 微信赞赏 | 支付宝 |
|---|---|---|
| ![微信支付](docs/donate/wechat-pay.png) | ![微信赞赏](docs/donate/wechat-reward.png) | ![支付宝](docs/donate/alipay.png) |

## 许可证

本项目代码采用 MIT 许可证，见 [LICENSE](LICENSE)。
词库与第三方组件的来源和许可见 [dict/ATTRIBUTION.md](dict/ATTRIBUTION.md) 与 [runtime/LICENSE-Tenth.txt](runtime/LICENSE-Tenth.txt)。

---

## English

Mosa IME is a lightweight, offline Pinyin input method for Windows 10/11 (x64).

Download the latest `MosaIME-v1.0.1-win-x64.zip` from [Releases](https://github.com/Zhu-YouJian/mosa-ime/releases/latest), extract it, run `install.cmd` (one UAC prompt), then press `Win + Space` and pick **魔沙输入法**.

Features: full Pinyin input, a candidate window that follows the caret, local word-frequency learning, a ~120k-entry offline dictionary, no network access, no telemetry.

The TSF shell is written in Rust; the Pinyin engine is written in Tenth and runs as a separate local process over TCP, so an engine crash cannot take down the host application.
