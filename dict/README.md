# 词库 dict

`dict.tsv` 为输入法词库，格式见 `docs/SPEC.md` §5：

```
pinyin \t word \t freq \n
```

- UTF-8（无 BOM）、`\n` 换行、三列制表符分隔。
- 按 `pinyin` **字节升序**排序；同音词按 `freq` 降序，引擎取前 N 条即为最高频候选。
- `pinyin` 小写 a–z、无声调、无空格、无隔音符，`ü` 写作 `v`（如 `lvse\t绿色`、`nver\t女儿`）。
- `freq` 为整数词频（来自 jieba，未归一化）。

当前交付：**120,000 条，2,477,100 字节（约 2.36 MiB）**。首行 `a	啊	21810`，末行 `zuzubeibei	祖祖辈辈	48`。

## 重建

前置：Python 3.8+（Windows 上 `py -3` 或 `python` 均可），能访问 GitHub raw（或已有缓存）。

```powershell
cd D:\mosa-ime
py -3 -m pip install pypinyin        # 可选但强烈建议：带词组多音消歧
py -3 tools/build_dict.py            # 默认 120000 条，输出 dict/dict.tsv，并打印抽查
```

其他参数：

| 参数 | 作用 |
|---|---|
| `--limit N` | 词条上限，默认 120000 |
| `--out PATH` | 输出到其他路径（默认 `dict/dict.tsv`） |
| `--refresh` | 忽略缓存，重新下载 jieba dict / pinyin-data |
| `--offline` | 只用 `dict/_src/` 缓存，不联网 |

脚本行为：下载并缓存数据源 → 解析 jieba（`词 频 词性`）→ 过滤掉含非汉字/空白/字母的词 → `lazy_pinyin` 逐字取音、去非 a–z、`ü→v` → 应用 `tools/polyphone_overrides.tsv` → 按词频取前 N → 按拼音字节序输出 → 自检排序、打印统计与抽查。

退出行为：数据源缺失/解码失败/排序自检失败均以非 0 退出并打印原因。

## 多音词修正

自动拼音基于 pypinyin 的词组词典，常见多音词（银行 yinhang、重庆 chongqing、音乐 yinyue、长大 zhangda、重新 chongxin、行长 hangzhang、长沙 changsha、西藏 xizang …）已经正确；个别地名/专名仍需人工修正（当前表内 2 条：朝阳 → chaoyang、单县 → shanxian）。修正方式是编辑 `tools/polyphone_overrides.tsv`：

```
# word <TAB> pinyin
朝阳	chaoyang
```

然后重跑 `py -3 tools/build_dict.py`。覆盖只改拼音、不动词频。

## 许可

派生自 jieba dict（MIT）与 pypinyin / pinyin-data（MIT）。来源、许可原文与修改说明见 `ATTRIBUTION.md` 与 `licenses/`。

## 目录

```
dict/
  dict.tsv                    交付词库
  ATTRIBUTION.md              来源/许可/修改说明
  README.md                   本文件
  licenses/                   MIT 许可原文（jieba / pypinyin / pinyin-data）
  _src/                       下载缓存（不入库，可用 --refresh 重建）
tools/
  build_dict.py               构建脚本
  polyphone_overrides.tsv     多音词人工修正表
```
