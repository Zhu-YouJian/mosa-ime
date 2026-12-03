# 魔沙输入法 · Mosa IME

轻量、离线的 Windows 拼音输入法。

> 只做一件事：把拼音变成汉字。不联网、不弹窗、不驻留广告。

![魔沙输入法候选窗](docs/screenshot-crop.png)

## 特性

- **全拼输入**：输入拼音，候选窗跟随光标
- **顺手的选择**：空格 / 数字键上屏，`↑` `↓` 选择，`PageUp` `PageDown` 翻页，`Esc` 取消
- **越用越顺**：本地记录你的选词频次，常用词自动前移
- **完全离线**：无账号、无云输入、无遥测
- **装进用户目录**：卸载干净；安装时需要管理员确认一次（注册系统输入法）

## 安装

1. 从 [Releases](../../releases) 下载 `MosaIME-v1.0.0-win-x64.zip` 并解压
2. 双击 `install.cmd`（会弹一次 UAC，请点“是”）
3. 安装完成后按 `Win + Space`，切换到「魔沙输入法」

要求：Windows 10 / 11，x64。

## 使用

| 按键 | 作用 |
|---|---|
| `a`–`z`、`'` | 输入拼音 |
| `Space` | 上屏当前候选；无候选时上屏原拼音 |
| `1`–`9` | 上屏对应候选 |
| `↑` `↓` | 移动选择 |
| `PageUp` / `PageDown` | 翻页 |
| `Backspace` | 删除一个字母 |
| `Enter` | 上屏首个候选 |
| `Esc` | 取消本次输入 |

## 卸载

设置 → 应用 → 「魔沙输入法」→ 卸载；或运行安装目录下的 `uninstall.ps1`（需要管理员权限）。

## 技术说明

- 外壳：Windows TSF 文本服务（Rust，`shell/`）
- 引擎：拼音候选与用户学习，运行在 Tenth 运行时上（`engine/engine.th`）
- 词库：jieba 词频 + pypinyin 注音（MIT），来源与许可见 `dict/ATTRIBUTION.md`

Tenth 只出现在实现层，不是本产品的卖点。

## 已知限制

- 仅支持全拼；双拼、简繁转换、云输入、皮肤暂未实现
- 仅 Windows x64；候选窗样式较简单，后续版本改进

## 赞助

如果这个输入法对你有用，可以请作者喝杯咖啡。所有赞助用于词库与兼容性维护。

| 微信支付 | 微信赞赏 | 支付宝 |
|---|---|---|
| ![微信支付](docs/donate/wechat-pay.png) | ![微信赞赏](docs/donate/wechat-reward.png) | ![支付宝](docs/donate/alipay.png) |

## License

MIT，见 [LICENSE](LICENSE)。第三方组件许可见 `dict/ATTRIBUTION.md` 与 `runtime/LICENSE-Tenth.txt`。
