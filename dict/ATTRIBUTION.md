# 词库来源与许可（ATTRIBUTION）

`dict/dict.tsv` 是下列 MIT 授权数据的**衍生作品**。许可原文见 `dict/licenses/`。

## 1. 词与词频 — jieba

| 项 | 值 |
|---|---|
| 来源 URL | https://raw.githubusercontent.com/fxsjy/jieba/master/jieba/dict.txt |
| 上游项目 | https://github.com/fxsjy/jieba |
| 许可 | MIT — Copyright (c) 2013 Sun Junyi |
| 许可原文 | `dict/licenses/jieba-LICENSE.txt` |
| 本地缓存 | `dict/_src/jieba_dict.txt`（349,046 行，SHA-256 `7197C321…8E12A8`） |
| 原始字段 | `词 频 词性`（空白分隔） |

对 jieba 数据的修改：

1. 解析每行前三段的 `词`、`频`，丢弃无法解析或词频 ≤ 0 的行。
2. 只保留由 CJK 基本区汉字（U+4E00–U+9FFF）组成的词；含字母、数字、标点、空白的词（如 `AT&T`、`C#`、`c++`）全部丢弃。
3. 按词频降序取前 120,000 条；输出时按拼音字节序重排，词频为原始整数，未做缩放。
4. 新增 `pinyin` 列（原数据没有），见下节；另有 2 条条目（朝阳、单县）经 `tools/polyphone_overrides.tsv` 人工修正。

## 2. 拼音 — pypinyin（主要）

| 项 | 值 |
|---|---|
| 上游项目 | https://github.com/mozillazg/python-pinyin |
| 版本 | 0.55.0（构建时实测） |
| 许可 | MIT — Copyright (c) 2016 mozillazg |
| 许可原文 | `dict/licenses/pypinyin-LICENSE.txt` |
| 用法 | 构建期工具依赖：`lazy_pinyin(word, style=Style.NORMAL)`，其自带词组词典用于多音消歧 |

被调用方式与修改：仅取 API 返回的逐字无声调拼音，再做 `ä/ü → v` 归一化（pypinyin 的 `lv` 直接输出为 `lv`）、剔除 a–z 以外字符。pypinyin 的代码与其拼音词典**不随本仓库分发**，只作为构建工具安装使用。

## 3. 拼音 — pinyin-data（回退源）

| 项 | 值 |
|---|---|
| 来源 URL | https://raw.githubusercontent.com/mozillazg/pinyin-data/master/pinyin.txt |
| 上游项目 | https://github.com/mozillazg/pinyin-data |
| 版本 | 0.16.1（文件头 `# version: 0.16.1`） |
| 许可 | MIT — Copyright (c) 2016 mozillazg |
| 许可原文 | `dict/licenses/pinyin-data-LICENSE.txt` |
| 本地缓存 | `dict/_src/pinyin_data.txt`（SHA-256 `57F110A0…D6D0F`） |

用途：仅当 `pypinyin` 无法安装/导入时的回退方案（`U+XXXX: pīn1,pīn2` 单字读音，取第一个读音、去声调）。本仓库当前交付的 `dict.tsv` **没有**使用该源生成，但构建脚本保留了完整路径，回退源已随缓存与许可一并说明。

## 4. 本仓库产出

`dict/dict.tsv` 由上述数据衍生，按 MIT 分发，保留 jieba 与 pypinyin / pinyin-data 的版权与许可声明。再分发时请一并保留 `dict/licenses/` 与 `dict/ATTRIBUTION.md`。

## 5. 复现

`py -3 tools/build_dict.py`（细节见 `dict/README.md`）。数据源可用 `--refresh` 重新拉取；`dict/_src/` 为下载缓存，不入库。
