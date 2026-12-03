#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""构建 dict/dict.tsv（格式见 docs/SPEC.md §5：pinyin\\tword\\tfreq，UTF-8，按 pinyin 字节升序）。

数据源（均可离线复用，缓存于 dict/_src/）：
  * 词与词频  https://raw.githubusercontent.com/fxsjy/jieba/master/jieba/dict.txt   (MIT)
  * 拼音      pypinyin（优先，带词组多音消歧，MIT）
              或 pinyin-data pinyin.txt 回退（单字读音，MIT）

用法：
  py -3 tools/build_dict.py                 # 生成 dict/dict.tsv 并做抽查
  py -3 tools/build_dict.py --limit 120000  # 指定条数
  py -3 tools/build_dict.py --refresh       # 重新下载数据源
  py -3 tools/build_dict.py --offline       # 只用本地缓存，不联网
"""

import argparse
import os
import re
import sys
import time
import unicodedata
import urllib.request
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
DICT_DIR = REPO / "dict"
SRC_DIR = DICT_DIR / "_src"
OVERRIDE_PATH = REPO / "tools" / "polyphone_overrides.tsv"
OUT_PATH = DICT_DIR / "dict.tsv"

JIEBA_URL = "https://raw.githubusercontent.com/fxsjy/jieba/master/jieba/dict.txt"
PINYIN_DATA_URL = "https://raw.githubusercontent.com/mozillazg/pinyin-data/master/pinyin.txt"

# 只保留纯汉字词（CJK 基本区）；含字母/数字/标点/空白的词一律丢弃。
HAN_RE = re.compile(r"^[\u4e00-\u9fff]+$")
NON_AZ_RE = re.compile(r"[^a-z]")

# 常见多音词抽查表：word -> 期望拼音
POLYPHONE_CHECKS = {
    "银行": "yinhang",
    "重庆": "chongqing",
    "音乐": "yinyue",
    "长大": "zhangda",
    "重新": "chongxin",
    "行长": "hangzhang",
    "朝阳": "chaoyang",
    "厦门": "xiamen",
    "西藏": "xizang",
    "长沙": "changsha",
    "生长": "shengzhang",
    "快乐": "kuaile",
    "女儿": "nver",
    "绿色": "lvse",
    "旅行": "lvxing",
    "便宜": "pianyi",
    "睡觉": "shuijiao",
    "觉得": "juede",
    "还是": "haishi",
    "传记": "zhuanji",
    "投降": "touxiang",
    "供给": "gongji",
    "血液": "xueye",
    "地壳": "diqiao",
    "秘鲁": "bilu",
    "的确": "dique",
    "重复": "chongfu",
    "重要": "zhongyao",
    "教室": "jiaoshi",
    "广东": "guangdong",
}

SAMPLES = ["nihao", "zhongguo", "shurufa", "women", "beijing", "chongqing"]


def log(msg):
    print(msg, flush=True)


def fetch(url, path, refresh=False, offline=False):
    """下载到缓存；已有缓存则直接复用。"""
    path = Path(path)
    if path.exists() and not refresh:
        return path
    if offline:
        if not path.exists():
            sys.exit("缺少本地缓存 %s，且指定了 --offline" % path)
        return path
    log("下载 %s" % url)
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_suffix(path.suffix + ".part")
    req = urllib.request.Request(url, headers={"User-Agent": "mosa-ime-build/1.0"})
    with urllib.request.urlopen(req, timeout=60) as r, open(tmp, "wb") as f:
        f.write(r.read())
    os.replace(tmp, path)
    return path


def read_text(path):
    # 先按 UTF-8 严格解码；失败再退回 UTF-8-SIG
    raw = Path(path).read_bytes()
    for enc in ("utf-8", "utf-8-sig"):
        try:
            return raw.decode(enc)
        except UnicodeDecodeError:
            continue
    sys.exit("无法解码 %s" % path)


def read_jieba(path):
    """jieba dict.txt: 每行 `词 频 词性`（空白分隔），返回 word -> freq。"""
    words = {}
    for line in read_text(path).splitlines():
        parts = line.split()
        if len(parts) < 2:
            continue
        word, freq = parts[0], parts[1]
        if not HAN_RE.match(word):
            continue
        try:
            n = int(freq)
        except ValueError:
            continue
        if n <= 0:
            continue
        if word not in words or n > words[word]:
            words[word] = n
    return words


def strip_tones(s):
    """pinyin-data 的带调拼音 -> 无调（ǎ -> a，ü -> v）。"""
    s = unicodedata.normalize("NFD", s)
    s = "".join(c for c in s if not unicodedata.combining(c))
    return s.replace("ü", "v").replace("Ü", "v")


class PinyinEngine(object):
    """返回 word -> 无调无分隔拼音（a-z，ü 写作 v）。"""

    def __init__(self, pinyin_data_path, offline=False):
        self.name = ""
        self.kind = ""
        self._char_map = None
        try:
            from pypinyin import Style, lazy_pinyin
        except ImportError:
            log("未找到 pypinyin，回退到 pinyin-data 单字映射（无词组消歧）")
            self._init_fallback(pinyin_data_path, offline)
            return
        self.kind = "pypinyin"
        self.name = "pypinyin %s" % getattr(__import__("pypinyin"), "__version__", "?")

        def engine(word):
            parts = lazy_pinyin(word, style=Style.NORMAL)
            if len(parts) != len(word):
                return None
            out = []
            for p in parts:
                p = NON_AZ_RE.sub("", p.lower())
                if not p:
                    return None
                out.append(p)
            return "".join(out)

        self._fn = engine

    def _init_fallback(self, pinyin_data_path, offline=False):
        self.kind = "pinyin-data"
        self.name = "pinyin-data（字符级）"
        m = {}
        for line in read_text(pinyin_data_path).splitlines():
            line = line.split("#", 1)[0].strip()
            if not line or ":" not in line:
                continue
            cp, reading = line.split(":", 1)
            if not cp.startswith("U+"):
                continue
            try:
                ch = chr(int(cp[2:], 16))
            except ValueError:
                continue
            first = reading.split(",")[0].strip()
            p = NON_AZ_RE.sub("", strip_tones(first).lower())
            if p:
                m[ch] = p
        if not m:
            sys.exit("pinyin-data 解析失败：%s" % pinyin_data_path)
        self._char_map = m

        def engine(word):
            out = []
            for ch in word:
                p = self._char_map.get(ch)
                if not p:
                    return None
                out.append(p)
            return "".join(out)

        self._fn = engine

    def __call__(self, word):
        return self._fn(word)


def load_overrides(path):
    """人工修正表：word \\t pinyin（# 注释行忽略）。"""
    table = {}
    if not Path(path).exists():
        return table
    for line in read_text(path).splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        parts = line.split("\t")
        if len(parts) < 2:
            parts = line.split()
        if len(parts) < 2:
            continue
        word, pinyin = parts[0].strip(), parts[1].strip().lower()
        if not HAN_RE.match(word) or not pinyin or NON_AZ_RE.search(pinyin):
            log("警告：忽略非法覆盖行 %r" % line)
            continue
        table[word] = pinyin
    return table


def build(limit, refresh, offline, out_path):
    t0 = time.perf_counter()

    jieba_path = fetch(JIEBA_URL, SRC_DIR / "jieba_dict.txt", refresh, offline)
    pinyin_data_path = SRC_DIR / "pinyin_data.txt"
    if not pinyin_data_path.exists():
        pinyin_data_path = fetch(PINYIN_DATA_URL, pinyin_data_path, refresh, offline)

    words = read_jieba(jieba_path)
    log("jieba 词条（过滤后）：%d" % len(words))

    engine = PinyinEngine(pinyin_data_path, offline)
    log("拼音引擎：%s" % engine.name)

    overrides = load_overrides(OVERRIDE_PATH)
    log("覆盖表：%d 条（%s）" % (len(overrides), OVERRIDE_PATH.relative_to(REPO)))

    # 1) 全量算拼音，保留所有字都能映射的词
    pinyins = {}
    unmapped = 0
    for word in words:
        p = overrides.get(word) or engine(word)
        if not p:
            unmapped += 1
            continue
        pinyins[word] = p
    log("可映射词条：%d（丢弃 %d）" % (len(pinyins), unmapped))

    # 2) 按词频取前 N 条
    picked = sorted(pinyins.items(), key=lambda kv: (-words[kv[0]], kv[0]))[:limit]
    log("取前 %d 条（实际 %d）" % (limit, len(picked)))

    # 3) 按 pinyin 字节升序输出；同音按词频降序，便于引擎直接取前 N
    rows = sorted(
        ((p, w, words[w]) for w, p in picked),
        key=lambda r: (r[0].encode("utf-8"), -r[2], r[1].encode("utf-8")),
    )
    # 去重（同 pinyin + 同 word）
    dedup, seen = [], set()
    for p, w, f in rows:
        if (p, w) in seen:
            continue
        seen.add((p, w))
        dedup.append((p, w, f))
    rows = dedup

    # 4) 写文件（UTF-8 无 BOM，LF）
    out_path.parent.mkdir(parents=True, exist_ok=True)
    buf = "".join("%s\t%s\t%d\n" % r for r in rows)
    out_path.write_bytes(buf.encode("utf-8"))

    # 5) 自检：排序正确
    prev = b""
    for p, _, _ in rows:
        b = p.encode("utf-8")
        if b < prev:
            sys.exit("排序自检失败：%s" % p)
        prev = b

    elapsed = time.perf_counter() - t0
    size = out_path.stat().st_size
    return rows, elapsed, size, engine


def report(rows, elapsed, size, out_path, engine, limit):
    n = len(rows)
    log("")
    log("=== 统计 ===")
    log("输出：%s" % out_path.relative_to(REPO))
    log("条数：%d（上限 %d）" % (n, limit))
    log("大小：%d 字节（%.2f MiB）" % (size, size / 1024.0 / 1024.0))
    log("构建耗时：%.2f s" % elapsed)
    log("拼音引擎：%s" % engine.name)
    log("首行：%s / 末行：%s" % (
        "%s\t%s\t%d" % rows[0], "%s\t%s\t%d" % rows[-1]))

    index = {}
    for p, w, f in rows:
        index.setdefault(p, []).append((w, f))

    log("")
    log("=== 抽样查询 ===")
    for py in SAMPLES:
        cands = index.get(py, [])
        top = "、".join("%s(%d)" % (w, f) for w, f in cands[:5]) or "<无>"
        log("%-10s -> %-28s 候选 %d" % (py, top, len(cands)))

    log("")
    log("=== 多音词抽查 ===")
    built = {w: (p, f) for p, w, f in rows}
    overrides = load_overrides(OVERRIDE_PATH)
    bad = []
    for word, expect in POLYPHONE_CHECKS.items():
        raw = engine(word)
        final = built.get(word)[0] if word in built else raw
        mark = "OK  " if final == expect else "BAD "
        if final != expect:
            bad.append(word)
        note = "词库内 freq=%d" % built[word][1] if word in built else "词库外"
        if word in overrides:
            note += "，覆盖表"
        log("%s %-4s 期望 %-12s 得到 %-12s（原始 %-12s）%s" % (
            mark, word, expect, final, raw, note))
    log("多音词 %d/%d 正确" % (len(POLYPHONE_CHECKS) - len(bad), len(POLYPHONE_CHECKS)))
    if bad:
        log("仍错的词：%s（可写入 %s 修正）" % ("、".join(bad), OVERRIDE_PATH.name))


def main():
    ap = argparse.ArgumentParser(description="构建 dict/dict.tsv")
    ap.add_argument("--limit", type=int, default=120000, help="词条上限，默认 120000")
    ap.add_argument("--out", default=str(OUT_PATH), help="输出路径")
    ap.add_argument("--refresh", action="store_true", help="重新下载数据源")
    ap.add_argument("--offline", action="store_true", help="只用本地缓存")
    ap.add_argument("-y", "--yes", action="store_true", help="保留参数兼容（未使用）")
    a = ap.parse_args()
    rows, elapsed, size, engine = build(a.limit, a.refresh, a.offline, Path(a.out))
    report(rows, elapsed, size, Path(a.out), engine, a.limit)


if __name__ == "__main__":
    main()
