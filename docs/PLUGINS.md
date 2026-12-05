# 写插件：给助手添加自己的工具

这一页写给想给 Wisp Study 的助手添加工具的人。插件是这台电脑上的一个文件夹，里面有一份 `plugin.json` 和它要运行的程序；在「设置 › 自定义 › 插件」里启用之后，助手就能像调用自己的工具一样调用它。

和[扩展](EXTENSIONS.md)的区别：扩展是在 Wisp Study 之外自己运行的程序（比如 Wisp Bridge），经 `wisp` 命令读写文献库；插件是由 Wisp Study 在助手需要时启动的程序，是助手的工具。插件里要读写文献库，同样只经过 `wisp`。

## 先说风险

插件没有沙箱。它的程序以你的身份运行，能读写你的文件、访问网络。所以：

- **插件默认关闭。** 放进插件文件夹的插件要在「插件」页里打开开关才生效，打开时会先问一次。
- **每次运行前询问。** 助手要调用插件的工具时，对话里会出现一张卡片，列出这次调用的全部参数（代码是逐行原样显示的），点「允许」才运行。这类卡片没有「这次对话里都允许」：之前对改动文献库说过的「都允许」也不算数，每一次都要看过再点。唯一的例外是你自己打开的「安装依赖不需同意」（见下面的 [Python 与 R](#python-与-r)），它只放过只写了包名的装包。
- 只启用你自己写的，或来源可信的插件。助手读到的网页、PDF 里可能藏着想让它运行某段代码的文字，卡片上的代码看不懂时就点「不允许」。

`wisp` 命令和 `wisp mcp` 不提供插件的工具：它们只在窗口里的助手那里。

## 自带的 execute_code

`execute_code` 是随应用带的一个插件，也是这套约定的样板。它给助手两个工具。

`execute_code`：写一段代码并运行它，读到输出。

| 参数 | 说明 |
|---|---|
| `language` | `python`、`shell`（macOS 和 Linux 上是 `sh`，Windows 上是 PowerShell）或 `r`（`Rscript`） |
| `code` | 要运行的完整代码 |

`install_packages`：给 Python 或 R 装缺少的包。

| 参数 | 说明 |
|---|---|
| `language` | `python`（用 pip 装）或 `r`（CRAN 上有的从 CRAN 装，其余用 BiocManager 从 Bioconductor 装） |
| `packages` | 包名的列表，如 `["seaborn"]`、`["DESeq2", "ggplot2"]`。Python 的包可以带版本和 extras（`numpy>=1.26`、`pandas[excel]`）；网址、路径、命令行选项都不行 |

- 运行它需要 Python 3：默认是终端里找得到的 `python3`（Windows 上是 `python`），也可以在「Python 与 R」里指定。在它的页面上点「试运行」可以确认这台电脑上跑得起来。
- 代码在插件的工作文件夹里运行（页面上「工作文件夹 › 打开」），上一次写下的文件下一次还在；让助手导出的表格都在那里。
- **画的图直接显示在对话里。** 一次运行写进工作文件夹（和它下面三层以内的文件夹）的 PNG、JPEG、GIF、WebP 图片，会显示在对话里这次调用的下面，点开看大图，和对话一起保存。助手也会被告知图已经显示。一次最多显示最近写下的 8 张，单张超过 30 MB 的不显示。
- 一次运行最长 5 分钟（装包 30 分钟），超时会被终止；在对话里点「停止」也会终止正在运行的代码，连同它启动的进程。
- `execute_code` 这个文件夹由 Wisp Study 维护，启用时会写回原样。要改它，用「从模板新建插件」得到一份自己的副本。

## Python 与 R

「设置 › 自定义 › 插件 › Python 与 R」（`execute_code` 的页面上也有入口）决定插件用哪个 Python、哪个 R，包从哪里下载：

| 设置 | 作用 |
|---|---|
| Python | Python 解释器的完整路径。留空用终端里找得到的 `python3`（Windows 上是 `python`）。系统自带的 Python 往往不允许 pip 往里装包（PEP 668），这时建一个虚拟环境（`python3 -m venv ~/wisp-env`）或 conda 环境，填它的 `bin/python`（Windows 上是 `Scripts\python.exe`），助手装的包就都在那个环境里。 |
| Rscript | `Rscript` 的完整路径，留空用终端里找得到的。 |
| R 包的位置 | R 安装包、先找包的文件夹（加在 `.libPaths()` 最前面，也设为 `R_LIBS_USER`），不存在时会建立。留空则装到 R 默认的位置；默认位置写不进去时装到 `R_LIBS_USER`。 |
| pip 镜像 | pip 下载包的地址（`PIP_INDEX_URL`），可选官方、清华、中科大、阿里云，或填别的地址。 |
| CRAN 镜像 | `install.packages` 下载包的地址（`options(repos)`）。 |
| Bioconductor 镜像 | `BiocManager::install` 下载包的地址（`options(BioC_mirror)`）。 |
| 安装依赖不需同意 | 打开后，助手调用 `install_packages` 时不再先问你，直接安装。只有 `packages` 里全是包名时才这样：带网址、路径、选项的调用照样要你同意。运行代码（`execute_code`）不受影响，每次仍要同意。 |

设了镜像，助手读到的每个插件工具的说明后面都会多一段话，告诉它用户的网络从官方地址下载很慢、要从这些镜像下载（`pip install -i …`、`options(repos = …)`、`options(BioC_mirror = …)`），所以它写的代码里要下载什么，也会用这些地址；`install_packages` 不靠这段话，自己就用这些镜像。镜像留空时，什么也不加，用 pip、R 自己的设置（`pip.conf`、`.Rprofile`）。页面打开时会检测两个解释器，在名字下面显示版本或找不到的原因。

装包会运行包自带的安装脚本（Python 包的构建、R 包的 `configure`），和运行代码一样没有沙箱。「安装依赖不需同意」只在你信任这些包的来源时打开。

## 新建一个插件

在「设置 › 自定义 › 插件」点「从模板新建插件」。插件文件夹里会多出一个 `my-plugin`，它是 `execute_code` 的一份副本，只留了第一个工具，工具名改成了 `my_plugin`（它和 `execute_code` 一样运行代码）：

```
plugins/
  execute_code/      自带的，由 Wisp Study 维护
  my-plugin/
    plugin.json      插件叫什么、给助手哪些工具
    run.py           工具的命令运行的程序
    README.md
    work/            工作文件夹，第一次运行时建立
```

插件文件夹在 `settings.json` 旁边：

| 系统 | 位置 |
|---|---|
| macOS | `~/Library/Application Support/WispStudy/plugins` |
| Windows | `%APPDATA%\WispStudy\plugins` |
| Linux | `~/.config/WispStudy/plugins` |
| 设了 `WISP_STUDY_HOME` | `$WISP_STUDY_HOME/plugins` |

改 `plugin.json` 和 `run.py`，回到 Wisp Study 的窗口，「插件」页会重新读取。也可以不从模板开始：任何带 `plugin.json` 的文件夹放进去都是一个插件。

## plugin.json

```json
{
  "name": "word-count",
  "description": "数一段文字有多少字。",
  "tools": [
    {
      "name": "count_words",
      "description": "数一段文字的字数和行数。用户问一段文字有多长时使用。",
      "inputSchema": {
        "type": "object",
        "properties": {
          "text": {"type": "string", "description": "要数的文字。"}
        },
        "required": ["text"]
      },
      "command": {"default": "python3 count.py", "windows": "python count.py"},
      "timeout": 30,
      "confirm": false,
      "example": {"text": "一二三\nfour five"}
    }
  ]
}
```

| 字段 | 含义 |
|---|---|
| `name` | 插件的名称，显示在「插件」页上。不写时用文件夹的名字。 |
| `description` | 一句话说它做什么。 |
| `tools` | 它给助手的工具，一个或多个。 |

每个工具：

| 字段 | 含义 |
|---|---|
| `name` | 助手调用它用的名字：小写字母、数字和下划线，以字母开头，最多 48 个字符。不能和 Wisp Study 自己的工具同名；两个插件有同名的工具时，排在前面的那个生效。 |
| `description` | 给模型看的说明：它做什么、什么时候该用。模型只凭这段话决定用不用它，写清楚。 |
| `inputSchema` | 参数的 JSON Schema。不写就是没有参数。 |
| `command` | 运行它的命令行。可以是一个字符串，也可以按系统分开写：`windows`、`macos`、`linux`，其余用 `default`。当前系统没有可用的命令时，这个工具不提供。`{python}` 和 `{rscript}` 会换成「Python 与 R」里指定的解释器（没指定时是 `python3` / `python` 和 `Rscript`），路径带空格时自动加引号：写 `{python} run.py`，插件就跟着用户选的 Python 走。 |
| `timeout` | 最长运行多少秒，默认 60，最多 3600。超时会被终止。 |
| `confirm` | 运行前是否询问，默认 `true`。写 `false` 时助手调用它不再询问，只适合那些参数是什么都无害的工具：凡是会运行参数里的代码或命令、会删改文件的，都应当保留询问。 |
| `example` | 一组示例参数。写了它，插件页面上这个工具旁边就有「试运行」。 |
| `installs` | 写 `true` 表示这个工具安装包，参数是 `language`（`python` 或 `r`）和 `packages`（包名的列表）。用户打开「安装依赖不需同意」后，只写了包名的调用不再询问；你的程序仍要自己检查包名。默认 `false`。 |

不认识的字段会被忽略。有问题的工具（名字不合规、重名、没有命令）不会提供给助手，原因写在插件的页面上。

## 一次调用

助手调用工具时，Wisp Study：

1. 在**插件自己的文件夹**里启动 `command`。命令经登录 shell 启动（Windows 上是 `cmd /C`），所以找得到你在终端里能用的 `python3`、`Rscript`、`node`。
2. 把这次调用的参数作为**一个 JSON 对象**写进它的标准输入（UTF-8），然后关闭标准输入。
3. 读它的标准输出和标准错误，直到它结束。

程序这样回答：

- **标准输出**就是交给助手的结果，是普通文字（想给结构化的数据就打印 JSON）。
- **退出码 0** 表示成功。标准错误里有内容时，也会附在结果后面（标着 `[stderr]`）。
- **其他退出码**表示失败：助手会读到退出码，和此前两路输出的内容，可以据此改正后重试。
- 输出按 UTF-8 读。很长的输出只把开头和结尾交给助手（标准输出两万字符，标准错误八千），中间省略了多少会注明。
- **图片**：运行期间新写进工作文件夹（`WISP_WORK_DIR`，含三层以内的子文件夹，以 `.` 开头的除外）或被改写的 PNG、JPEG、GIF、WebP，会显示在对话里这次调用的下面，结果末尾也会告诉助手显示了哪几张。不论成败都显示。

运行时的环境变量：

| 变量 | 含义 |
|---|---|
| `WISP_TOOL` | 被调用的工具名。一个程序服务几个工具时用它分辨。 |
| `WISP_PLUGIN_DIR` | 插件文件夹。 |
| `WISP_WORK_DIR` | 插件的工作文件夹（插件文件夹下的 `work`），运行前已建好。要留下的文件放这里。 |
| `WISP_LIBRARY` | 对话所在文献库的 ID；首页上还没建成文献库的对话里为空。 |
| `WISP_CLI` | `wisp` 命令的绝对路径；应用旁边没有 `wisp` 时为空。 |
| `WISP_PYTHON`、`WISP_RSCRIPT` | 「Python 与 R」里指定的解释器；没指定时是 `python3`（Windows 上是 `python`）和 `Rscript`。 |
| `WISP_PIP_INDEX`、`WISP_CRAN_MIRROR`、`WISP_BIOC_MIRROR` | 三个镜像，没设时为空。设了 pip 的镜像时 `PIP_INDEX_URL` 也已设好，pip 自己会用；R 的两个要由插件交给 R（`options(repos = …)`、`options(BioC_mirror = …)`，`execute_code` 的 `run.py` 是这样做的）。 |
| `WISP_R_LIBRARY` | R 包的位置，没设时为空；设了时 `R_LIBS_USER` 也是它。 |
| `PYTHONIOENCODING`、`PYTHONUTF8` | 设为 UTF-8，Python 写的插件在 Windows 上不用自己处理编码。 |

上面那个数字数的插件，`count.py` 只有几行：

```python
import json, sys

call = json.loads(sys.stdin.buffer.read().decode("utf-8"))
text = call.get("text", "")
print(json.dumps({"characters": len(text), "lines": len(text.splitlines())}))
```

用别的语言写也一样：读标准输入里的 JSON，把结果打印出来，用退出码说明成败。

## 读写文献库

插件里要用文献库的数据，调用 `wisp`（路径在 `WISP_CLI`），把 `WISP_LIBRARY` 传给它的 `--library`：

```python
import json, os, subprocess

papers = json.loads(subprocess.run(
    [os.environ["WISP_CLI"], "list_papers", "--library", os.environ["WISP_LIBRARY"]],
    capture_output=True, text=True, encoding="utf-8", check=True).stdout)
```

不要直接打开 `wisp-paper.sqlite`，原因和能依赖哪些工具见[写扩展](EXTENSIONS.md)。

## 移除

插件页面上的「移除插件」把它的文件夹移到 `plugins/removed` 里，不会删除，提示里可以撤销。自带的 `execute_code` 不能移除，可以关掉。

## 这份约定

`plugin.json` 的字段、一次调用的做法和环境变量只增不改：以后可能有新的字段和新的变量，现有的不会换含义。
