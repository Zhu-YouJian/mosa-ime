# 魔沙输入法 — Tenth 拼音引擎

纯 Tenth 实现的拼音查询/学习引擎，进程内 TCP 服务。源码：[`engine.th`](engine.th)，样例词库：[`sample_dict.tsv`](sample_dict.tsv)。

## 运行

```powershell
# 仓库根目录 D:\mosa-ime
& .\runtime\tenth.exe run engine\engine.th
```

环境变量：

| 变量 | 缺省 | 说明 |
|---|---|---|
| `MOSA_DICT` | `engine/dict.tsv` | 词库 TSV 路径；缺失时 stderr 报错并 `exit(1)` |
| `MOSA_PORT` | `39391` | 监听端口（绑定 `127.0.0.1`） |
| `LOCALAPPDATA` | — | 用户词频写到 `%LOCALAPPDATA%\MosaIME\user.tsv`；未设置时退化为当前目录 `user.tsv` |
| `MOSA_SELFTEST` | — | 非空时只加载并跑内置查询样例，不监听端口 |

启动成功后 stdout 只有一行 `READY`（`println` 带换行并立即刷新，已用重定向文件验证可即时读到）。诊断信息全部走 stderr。

仓库不包含真实 `engine/dict.tsv`（由另一路生成）。本地验证用：

```powershell
$env:MOSA_DICT = "engine\sample_dict.tsv"
$env:MOSA_SELFTEST = "1"
& .\runtime\tenth.exe run engine\engine.th
```

## 协议

UTF-8，`\n` 分帧，`\t` 分字段，一次服务一个连接，断开后继续 `accept`。

| 请求 | 响应 |
|---|---|
| `Q\t<pinyin>\t<limit>` | `R\t<n>` + n 行 `C\t<word>\t<score>` |
| `S\t<word>` | `OK` |
| `P` | `OK` |

实现细节：

- 查询对 `pinyin` 做 `trim().to_lower()`；空串、超过 64 字符、`limit<=0` 返回 `R\t0`。
- `limit` 缺省 9，上限夹到 50；每行响应都以 `\n` 结尾。
- 未知命令返回 `ERR\tunknown command`；非法 word（空、含 tab/换行）返回 `ERR\tbad word`。
- 非法 UTF-8 行返回 `ERR\tinvalid utf-8`，连接继续；超过 64 KiB 的行返回 `ERR\tline too long` 并丢弃到下一个换行，连接继续。
- `Q` 的 pinyin 只按前缀匹配；不处理声调、模糊音、双拼、简拼。

## 计分与学习

```
score = dict_freq + user_count * 1000000
```

按 score 降序取前 `limit` 个；同分保持词库顺序。用户每次 `S` 使 `user_count + 1`，所以一次选择等价于 100 万基础词频，能立刻把该词顶到同类前缀首位。

`user.tsv` 每行 `word\tcount`。Tenth 运行时不提供 append 原语，`S` 采用“读旧文件 + 写旧内容 + 追加一行”的方式，文件内容等价于追加；同一 word 每次写的是累计计数，加载时后出现的行覆盖先前的。

## 实测

环境：Windows + `runtime/tenth.exe`，本机 PowerShell。

样例词库 25 条：

```
mosa-engine: dict=engine\sample_dict.tsv entries=25 load_ms=7.0 user=0 user_ms=4.0 ...
mosa-engine: listening 127.0.0.1:39467 total_ms=20.0
READY 后进程 WorkingSet ≈ 11.1 MB
Q nihao   -> R 3 / 你好 1000 / 妮好 80 / 你号 50
Q zhongguo-> R 2 / 中国 1200 / 中过 10
Q nih      -> R 3 / 你好 1000 / 妮好 80 / 你号 50
Q ni 2    -> R 2 / 你 5000 / 呢 2000
S 妮好    -> OK；再 Q nihao -> 妮好 1000080 / 你好 1000 / 你号 50
再 S 两次 -> Q nihao -> 妮好 3000080（user.tsv 追加 妮好 1/2/3）
重启进程后 Q nihao 仍是 妮好 3000080（持久化生效）
```

10 万条词库（2.03 MB，797 个音节 × 约 126 条，CRLF）：

```
mosa-engine: dict=engine\_bench.tsv entries=100000 load_ms=299.0 user=0 user_ms=4.0 ...
mosa-engine: listening 127.0.0.1:39469 total_ms=311.0
READY 后 WorkingSet ≈ 168.8 MB，Private ≈ 180.1 MB
Q a 9     : 首次 20 ms，预热后 3 ms
Q ni 9    : 9 ms
Q zhong 9 : 2 ms
Q nihao 9 : 1 ms
```

内存感觉：**偏重**。10 万条常驻约 169 MB，主要成本是 VM 为每条记录的 pinyin/word 各保留一个字符串对象（3 个 Vec 中 20 万个 String）。也试过“整文件一个字节 Vec + 偏移”的紧凑表示，但 Tenth 的 `Vec` 元素是装箱 Value，2.1M 字节膨胀到约 283 MB，反而更差；折中的“每行一个字符串 + 有效行索引”实测约 136 MB，但每次查询要重新 split，复杂度和收益不成比例，最终保留当前简单实现。若后续必须压内存，建议在运行时侧提供真正的字节串/切片视图，而不是在 Tenth 层绕。

## 已知限制

- **多音/声调**：词库按无音调全拼精确前缀匹配；同一汉字不同读音是不同记录，没有上下文/多音消歧。
- **无模糊音、简拼、双拼、纠错**：只做 `starts_with` 前缀。
- **单连接串行**：一次只服务一个连接，无并发/线程池；一个连接空闲会阻塞 accept。
- **查询最坏情况**：单字母前缀会扫描该前缀下全部条目（10 万词库 `a` 约 630 条，预热 3 ms；若真实词库单前缀上万条，耗时线性上升）。
- **S 写文件是整文件重写**：不是 O(1) append；`user.tsv` 很大时每次 S 会变慢。多进程同时写同一 `user.tsv` 会互相覆盖。
- **超长输入**：>64 KiB 的单行会被丢弃到下一个换行（连接保留）；>64 字符的 pinyin 查询返回 `R\t0`。
- **非法 UTF-8**：用“解码后是否出现 U+FFFD”判定，合法文本中若真的包含 U+FFFD 会被误判为非法（可忽略）。
- **内存**：10 万条约 169 MB WorkingSet，对输入法进程偏高。
- 不读 stdin；进程退出依赖 Ctrl+C / 关闭终端。

## 实现备注（Tenth 陷阱）

- 没有 `append_file` 原生；文件追加只能读改写。
- `String.find` 返回的是**字节**偏移，而 `substring`/`len` 按**码点**计数；在含中文的 word 后找第二个 tab 会错位。代码里改用 `split("\t")` 规避。
- 仅注释的 `if` 块后直接接 `else` 会解析失败；必须让块里有一条语句（代码里用嵌套 `if` 规避）。
- `Vec` 不支持 `v[i] = x` 赋值，要用 `v.set(i, x)`。
- `v.pop()` 返回 `Option`，作为语句丢弃会触发编译警告；不需要返回值时用 `v.set(v.len()-1, …)` 或显式消费。
- TCP 原生是 `tcp_listen`/`tcp_accept`/`tcp_read`/`tcp_write`/`tcp_close`/`tcp_listener_close`，句柄为 1-based 整数；`tcp_read` 返回 `Vec<i64>` 字节，`tcp_write` 可能短写，已用循环写满。
