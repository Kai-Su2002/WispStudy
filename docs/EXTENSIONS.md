# 写扩展：Wisp Study 的对外约定

这一页写给要给 Wisp Study 写扩展的人。扩展是 Wisp Study 之外的独立程序：比如借用浏览器里已登录的会话下载正文和补充材料的油猴脚本加本机接收端（[Wisp Bridge](https://github.com/jarxunlai/wisp-bridge)），或者把图片库里的图送到外部图库的同步工具。它不在 Wisp Study 的进程里跑，也不由 Wisp Study 启动，只通过 `wisp` 命令或 `wisp mcp` 读写文献库。（想给应用里的助手添加工具，由 Wisp Study 在助手需要时启动你的程序，那是插件，见[写插件](PLUGINS.md)。）

为什么不直接链接 `wisp_core` / `wisp_net`、自己打开数据库：文献库的格式由 Wisp Study 维护，会随版本升级。直接写库的程序要是按比用户手上更新的代码编译，就会先把用户的库写成新版本，用户安装的正式版随后拒绝打开它；反过来按旧代码编译，又会漏写新版本才有的东西。`wisp` 和应用一起发布、一起升级，经它写入的永远是应用自己认得的样子。所以：

- 读写文献库只用 `wisp` 命令或 `wisp mcp`；不打开 `wisp-paper.sqlite`，不读写 `session.json`、`settings.json`。
- 浏览器里的抓取、各出版商页面的识别、登录和验证这些事留在扩展里，Wisp Study 不做。

## 找到 `wisp`

应用每次启动时在 `settings.json` 旁边写一个发现文件 `cli.json`：

| 系统 | 位置 |
|---|---|
| macOS | `~/Library/Application Support/WispStudy/cli.json` |
| Windows | `%APPDATA%\WispStudy\cli.json` |
| Linux | `~/.config/WispStudy/cli.json` |
| 设了 `WISP_STUDY_HOME` | `$WISP_STUDY_HOME/cli.json` |

改名前（Wisp Paper）留下的配置文件夹 `WispPaper` 若仍在用、而 `WispStudy` 不存在，文件就在 `WispPaper` 里，和 `settings.json` 在一起。

例如装在「应用程序」里的 macOS 版：

```json
{
  "wisp": "/Applications/Wisp Study.app/Contents/MacOS/wisp",
  "appVersion": "0.25.0",
  "contract": 1
}
```

| 字段 | 含义 |
|---|---|
| `wisp` | `wisp` 命令的绝对路径。应用在自己的程序旁边没找到 `wisp` 时为 `null`，不会写一个不存在的路径。 |
| `appVersion` | 写这个文件的应用版本。 |
| `contract` | 这个应用的约定版本，和 `wisp version` 报的相同。 |

文件说的是最近一次启动的那个应用。各安装包里 `wisp` 都在应用程序旁边：macOS 是 `Wisp Study.app/Contents/MacOS/wisp`，Windows（安装版和 zip 版）是 `WispStudy.exe` 所在文件夹里的 `wisp.exe`，Linux 是解压出的文件夹里的 `wisp`。没有 `cli.json`（应用从没启动过，或是这一版之前的应用）时，可以按这些位置去找，或者让用户指定。

## 约定的版本

```sh
wisp version
```

```json
{
  "appVersion": "0.25.0",
  "contract": 1
}
```

`wisp mcp` 在 `initialize` 的应答里也带上它：`serverInfo.contract`。

```json
{"name": "wisp-study", "title": "Wisp Study", "version": "0.25.0", "contract": 1}
```

现在的约定是第 1 版。它包括这一页写到的东西：`cli.json`、`wisp version`、`list_libraries`，以及 `find_paper`、`add_paper`、`add_files` 三个工具。我们的承诺是：**同一版约定内，参数和结果只增不改。** 不删参数和字段，不改它们的含义，不把可选的参数改成必填；可能出现新的参数、新的字段和新的工具，扩展应当忽略不认识的字段。不能这样做到的改动会让约定版本加一，并写在发布说明里。扩展启动时检查 `contract`，遇到不认识的版本就提示用户，不要硬着头皮写库。

`wisp tools` 列出的其他工具（`list_figures`、`get_paper` 等）也可以用，但不在这份承诺里：它们跟着应用的需要改，改动写在发布说明里。

## 怎么调用

**建议常驻一个 `wisp mcp` 子进程**，而不是每次操作起一个 `wisp`：每次起进程都要重新读设置、打开文献库，一次入库要连着调用好几个工具时尤其明显。`wisp mcp` 在标准输入输出上说 MCP（JSON-RPC 2.0，每条消息一行），先发 `initialize`，再发 `notifications/initialized`，之后每个工具调用是一条 `tools/call`：

```json
{"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "clientInfo": {"name": "wisp-bridge", "version": "0.4.0"}}}
{"jsonrpc": "2.0", "method": "notifications/initialized"}
{"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "find_paper", "arguments": {"doi": "10.1038/s41586-020-2649-2"}}}
```

工具的结果在应答的 `result.structuredContent` 里（`result.content[0].text` 是同一个 JSON 的文字）；工具失败时 `result.isError` 为 `true`，`content[0].text` 是一句给人看的中文。`clientInfo.name` 会作为写入者记在文献库的改动记录里（「MCP · wisp-bridge」），请填扩展自己的名字。只读的扩展用 `wisp mcp --read-only`：会改动文献库的工具既不列出也不能调用。

偶尔调用一次，也可以直接用命令行：`wisp <工具> --参数 值`，参数名把驼峰写成连字符（`paperId` 是 `--paper-id`），数组和对象写成 JSON，布尔值写 `--lookup=false`。成功时标准输出是 JSON、退出码 0；失败时标准错误是一句中文、退出码 1。

`wisp` 和窗口可以同时开着：窗口回到前台时，会发现打开着的文献库被别的程序写过，自己重新读一遍，用户不用再做什么。

### 选哪个文献库

每个工具都接受 `library`（文献库的 ID 或名称）；只有一个文献库时可以省略。用 `list_libraries` 列出文献库，用它的 `openLibrary` 作为默认：

```json
{
  "libraries": [
    {
      "id": "L-1796095892656-88f58957fb524490",
      "name": "计算方法",
      "topic": "Scientific computing",
      "papers": 2,
      "autoSyncHours": 0
    }
  ],
  "openLibrary": "L-1796095892656-88f58957fb524490",
  "openPaper": "P-1796095892701-5d0c2f6be1a94370",
  "openConversation": null
}
```

`openLibrary` 是窗口打开着的文献库的 ID；窗口在首页，或者打开的是首页上还没有建成文献库的对话时为 `null`。应用没在运行时，它是应用上次关闭时打开的那个（下次启动会回到那里）。

`openPaper` 是在那个文献库里打开着的文献的 ID，`openConversation` 是窗口正显示着的对话的 ID（文献的「提问」、文献库的「助手」，或写作页上助手写的对话；新对话要问出第一个问题才有 ID）。没有时为 `null`；`openLibrary` 为 `null` 时这两个也是。应用没在运行时，它们同样是上次关闭时的样子，其中的文献或对话可能已经被删掉。

这三项都来自「设置 › 通用 › 启动」的「回到上次的界面」记下的位置，用户关掉它时都是 `null`。

## `find_paper`：库里有没有这篇

| 参数 | 类型 | 说明 |
|---|---|---|
| `doi` | 字符串 | 可以带 `https://doi.org/` 或 `doi:` 前缀，大小写不计。 |
| `pmid` | 字符串 | PubMed 的 PMID，可以带 `PMID:` 前缀。 |
| `title` | 字符串 | 题目；大小写、标点和空格不计。 |
| `library` | 字符串 | 见上。 |

三个至少给一个。认法和导入去重相同：先 DOI，再 PMID，再题目（给了 DOI 时，题目只认没有 DOI 的条目，同题不同 DOI 是两篇）。文献列表、「筛选」里等待判断的、回收站里的都算。

```json
{
  "paper": {
    "id": "P-1796095903965-7fa9883f68ea1970",
    "title": "Array programming with NumPy",
    "authors": "Harris, Charles R.; Millman, K. Jarrod; van der Walt, Stéfan J.; …",
    "year": 2020,
    "journal": "Nature",
    "doi": "10.1038/s41586-020-2649-2",
    "pmid": "32939066",
    "url": "https://doi.org/10.1038/s41586-020-2649-2",
    "screening": "pending",
    "fulltext": "stored",
    "inInbox": false,
    "inTrash": false
  },
  "matchedBy": "title",
  "files": [
    {"id": "R-1796095915559-65b3515bc07ed774", "kind": "fulltext", "title": "Harris 2020.pdf", "format": "pdf", "note": "", "sizeBytes": 924},
    {"id": "R-1796095915560-2ed7368376aba9cd", "kind": "supplement", "title": "Peer Review File.pdf", "format": "pdf", "note": "同行评议", "sizeBytes": 659},
    {"id": "R-1796095915560-8dcf76913118bb0a", "kind": "supplement", "title": "Supplementary Table 1.csv", "format": "csv", "note": "", "sizeBytes": 28}
  ]
}
```

（这一页的例子都是实际跑出来的，只删节了作者列表，文件路径换成了示意的 `/tmp/bridge/…`；版本号是写这一页时的开发版本。）没找到时是 `{"paper": null, "files": []}`，不是错误。

| 字段 | 含义 |
|---|---|
| `paper.screening` | 收录判断：`pending`（待判断）、`included`（纳入）、`uncertain`（不确定）、`irrelevant`（排除）。判断永远由用户本人做。 |
| `paper.fulltext` | `stored`（有全文文件且读出了文字）、`textless`（有全文文件但没读出文字）、`linked`（只有链接）、`missing`。 |
| `paper.inInbox` | 在「筛选」里等待判断，还不在文献列表里（检索刚带进来的）。 |
| `paper.inTrash` | 在回收站里。 |
| `matchedBy` | `doi`、`pmid` 或 `title`。 |
| `files[]` | 已有的附件：`id`、`kind`（`fulltext` / `supplement` / `other`）、`title`（显示的文件名）、`format`（扩展名）、`note`（备注）、`sizeBytes`。 |

## `add_paper`：建一条文献

| 参数 | 类型 | 说明 |
|---|---|---|
| `doi`、`pmid` | 字符串 | 同 `find_paper`。 |
| `title`、`authors`、`journal`、`abstract`、`url` | 字符串 | 页面上读到的题录。`authors` 用「; 」分隔，例如 `Smith, John; Wang, Li`。 |
| `year` | 整数 | 1800–2200。 |
| `lookup` | 布尔 | 是否按 DOI / PMID 联网查询题录（Crossref、Europe PMC），默认 `true`。 |
| `library` | 字符串 | 见上。 |

- **幂等。** 库里已有（认法同 `find_paper`）时原样返回已有的那条（`outcome` 为 `held`），不改它的任何字段，也不联网；在回收站里的只报告（`in_trash`），不恢复，也不能往上挂文件，请用户在回收站里恢复。在「筛选」里等待判断的仍留在那里。
- **新建的条目直接进文献列表，不进「筛选」**：这是用户在浏览器里亲手点的，和拖进窗口的 PDF 一样。收录判断是 `pending`，由用户在窗口里做。
- **联网查到的题录优先，页面题录只填空白**；联网查不到、离线，或 `lookup` 为 `false` 时，用页面题录建条目，这时必须有 `title`。查询失败的原因在 `lookupError` 里。
- `metadata` 说明新条目的题录来自联网查询（`lookup`）还是页面（`page`）。

```sh
wisp add_paper --doi https://doi.org/10.1038/s41586-020-2649-2 --title "Array programming with NumPy | Nature" --url https://www.nature.com/articles/s41586-020-2649-2 --abstract "Page abstract"
```

```json
{
  "outcome": "added",
  "paper": {
    "id": "P-1796095903965-7fa9883f68ea1970",
    "title": "Array programming with NumPy",
    "authors": "Harris, Charles R.; Millman, K. Jarrod; van der Walt, Stéfan J.; …",
    "year": 2020,
    "journal": "Nature",
    "doi": "10.1038/s41586-020-2649-2",
    "pmid": "32939066",
    "url": "https://doi.org/10.1038/s41586-020-2649-2",
    "screening": "pending",
    "fulltext": "linked",
    "inInbox": false,
    "inTrash": false
  },
  "metadata": "lookup"
}
```

再按 PMID 调一次，是同一篇：

```json
{"outcome": "held", "paper": {"id": "P-1796095903965-7fa9883f68ea1970", "title": "Array programming with NumPy", "…": "…"}}
```

## `add_files`：挂上文件

| 参数 | 类型 | 说明 |
|---|---|---|
| `paperId` | 字符串，必填 | `find_paper` 或 `add_paper` 返回的 `paper.id`。 |
| `files` | 数组，必填 | 要挂上的文件，至少一个；一个文件就是长度为一的数组。 |
| `files[].path` | 字符串，必填 | 本机文件路径，建议用绝对路径。文件被复制进文献库，原文件不动，挂完可以删掉临时文件。 |
| `files[].kind` | 字符串，必填 | `fulltext`（正文）、`supplement`（补充材料、同行评议等附件）、`other`。 |
| `files[].name` | 字符串 | 显示的文件名，省略时用文件本身的名字；扩展名决定格式（临时文件用随机名时就靠它）。 |
| `files[].note` | 字符串 | 备注，最多 2000 个字。 |
| `files[].url` | 字符串 | 文件的来源网址。 |
| `files[].source` | 字符串 | 来源名，例如 `Elsevier`、`Nature`。 |
| `library` | 字符串 | 见上。 |

- **一次写完**：所有文件先读、先复制，再在一个事务里一起写进文献库。有一个文件读不了、不是它说的格式（名为 PDF、内容却是登录页），或者参数不对，就一个也不挂，并报出是第几项。
- **同 SHA256 跳过**：这篇文献已有内容完全相同的文件（同一次调用里重复的也算）时不再复制，保留已有那个的名字和备注，`status` 为 `existing`。
- **所有 PDF 都抽逐页文字**，正文、补充材料和同行评议都一样：`pages` 是读出的页数，读不出文字时是 `textError`。附件的文字在窗口里问这篇文献时会一起读到（附件编号为 S1、S2……），`search_fulltext` 加 `in: all` 也搜得到。
- 不检查正文是否已经有了：给已有正文的文献再挂一个 `fulltext`，它就有两个正文文件。挂之前看 `find_paper` 的 `files`。
- **不改变筛选状态**：给「筛选」里等待判断的文献挂上全文，它仍在「筛选」里等用户判断。回收站里的文献不能挂文件。
- 只接受本机路径，不接受直接传文件内容：先写进临时目录，再把路径交给它。

```sh
wisp add_files --paper-id P-1796095903965-7fa9883f68ea1970 --files '[
  {"path": "/tmp/bridge/dl-7f3a.tmp", "kind": "fulltext", "name": "Harris 2020.pdf", "url": "https://www.nature.com/articles/s41586-020-2649-2.pdf", "source": "Nature"},
  {"path": "/tmp/bridge/dl-91c2.tmp", "kind": "supplement", "name": "Peer Review File.pdf", "note": "同行评议", "url": "https://static-content.springer.com/esm/peer-review.pdf", "source": "Nature"},
  {"path": "/tmp/bridge/dl-0b5e.tmp", "kind": "supplement", "name": "Supplementary Table 1.csv", "source": "Nature"}
]'
```

```json
{
  "paperId": "P-1796095903965-7fa9883f68ea1970",
  "added": 3,
  "existing": 0,
  "files": [
    {"id": "R-1796095915559-65b3515bc07ed774", "kind": "fulltext", "title": "Harris 2020.pdf", "format": "pdf", "note": "", "sizeBytes": 924, "path": "/tmp/bridge/dl-7f3a.tmp", "status": "added", "pages": 2},
    {"id": "R-1796095915560-2ed7368376aba9cd", "kind": "supplement", "title": "Peer Review File.pdf", "format": "pdf", "note": "同行评议", "sizeBytes": 659, "path": "/tmp/bridge/dl-91c2.tmp", "status": "added", "pages": 1},
    {"id": "R-1796095915560-8dcf76913118bb0a", "kind": "supplement", "title": "Supplementary Table 1.csv", "format": "csv", "note": "", "sizeBytes": 28, "path": "/tmp/bridge/dl-0b5e.tmp", "status": "added"}
  ]
}
```

结果里的 `files` 和传入的一一对应、顺序相同，`path` 是传入的路径，其余字段同 `find_paper` 的 `files[]`。同一份同行评议换个名字再挂：

```json
{
  "paperId": "P-1796095903965-7fa9883f68ea1970",
  "added": 0,
  "existing": 1,
  "files": [
    {"id": "R-1796095915560-2ed7368376aba9cd", "kind": "supplement", "title": "Peer Review File.pdf", "format": "pdf", "note": "同行评议", "sizeBytes": 659, "path": "/tmp/bridge/dl-91c2.tmp", "status": "existing"}
  ]
}
```

一个文件不在时，整次调用失败，什么也没写（命令行：标准错误一句中文，退出码 1；MCP：`isError` 为 `true`）：

```
files 的第 1 项：无法打开 /tmp/bridge/missing.pdf: No such file or directory (os error 2)
```

## 一次入库的样子

1. `wisp version`（或 `initialize` 的 `serverInfo.contract`）：确认约定版本是认得的。
2. `list_libraries`：列出文献库，默认选 `openLibrary`。
3. `find_paper`：按页面的 DOI / PMID / 题目找；找到了就用它的 `files` 标出哪些文件已经在库里。
4. 没找到就 `add_paper`，带上页面题录；`outcome` 为 `in_trash` 时告诉用户去回收站恢复。
5. 下载文件、校验（例如拦下伪装成 PDF 的登录页），写进临时目录。
6. `add_files`：一次挂上全部文件。
7. 用户切回 Wisp Study 窗口，就能看到新文献和文件。

## 还没有的

- 反向的触发：在 Wisp Study 里右键，把图片库里的图交给扩展送到外部图库（xuzhougeng/WispStudy#444）。现在扩展可以用 `list_figures` 读图片库。
- 不落盘直接传文件内容。
