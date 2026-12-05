<p align="center">
  <img src="assets/branding/app-icon.png" width="96" alt="Wisp Study 的应用图标">
</p>

<h1 align="center">Wisp Study</h1>

<p align="center">
  <a href="README.md">English</a> · <b>简体中文</b>
</p>

<p align="center">
  <b>本地优先的文献库：收集、筛选、阅读，向你的文献提问。</b><br>
  用 Rust + GPUI 原生绘制。文献和 PDF 留在你的电脑上，每个文献库就是一个文件夹。
</p>

<p align="center">
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS-lightgrey" alt="Windows 和 macOS">
  <img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20GPUI-dea584?logo=rust" alt="用 Rust 和 GPUI 构建">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/xuzhougeng/WispStudy?color=green" alt="MIT 许可"></a>
  <img src="https://img.shields.io/badge/status-alpha-orange" alt="Alpha">
</p>

<p align="center">
  <a href="https://xuzhougeng.github.io/WispStudy/"><b>主页</b></a> ·
  <a href="#安装"><b>安装</b></a> ·
  <a href="#功能">功能</a> ·
  <a href="#常见问题">常见问题</a> ·
  <a href="https://xuzhougeng.github.io/WispStudy/tutorials/">教程</a> ·
  <a href="docs/ZOTERO.md">Zotero 导入</a> ·
  <a href="docs/CLI.md">命令行与 MCP</a> ·
  <a href="docs/DATA.md">数据与隐私</a> ·
  <a href="docs/DEVELOPMENT.md">开发</a>
</p>

<p align="center">
  <img src="docs/images/library.png" width="100%" alt="Wisp Study 的文献库页面：左侧是视图和标签，中间是文献列表，右侧是所选文献的详情和笔记。">
</p>

> [!NOTE]
> Wisp Study 还在早期，变化很快。支持中文和英文界面，在「设置 › 通用 › 界面语言」中切换（Settings › General › Interface language），立即生效并自动保存。第一次用，可以跟着[教程](https://xuzhougeng.github.io/WispStudy/tutorials/)（应用里也有：首页右上角的书本）从零建一个文献库；之后的几篇各讲一个科研场景：精读、提问、提取、写综述、写论文、改稿。遇到问题或有想法，欢迎[提 issue](https://github.com/xuzhougeng/WispStudy/issues)，更欢迎直接发 pull request。

## 为什么是 Wisp Study

**🔒 本地优先，文献是你自己的。** 不需要账号，没有云端。每个文献库是数据目录下的一个独立文件夹，数据库、PDF、自定义词条都在里面，可以单独备份或整个拷走。删除只是移动到 `removed/`，什么都不会真的丢。哪些数据会离开本机，逐条写在[数据与隐私](docs/DATA.md)里。

**🐋 先广泛导入，再让助手帮你筛。** 为 PubMed、Europe PMC、Crossref、arXiv 保存检索式，成批导入；助手逐篇阅读，给出建议、理由和一句逐字引自原文的依据。建议只是建议：每一篇收不收，由你确认。

**💬 回答带出处，出处能点开。** 向整个文献库或单篇文献提问，材料不够时助手自己去检索全文、按页翻阅。回答里的 `[P3 p.5]` 可以点击，打开 PDF 跳到那一页，所引的原句在页面上高亮。

**⚡ 原生界面，不是网页。** 整个界面由 Rust 和 [GPUI](https://www.gpui.rs/) 在 GPU 上绘制，没有 WebView，没有 Electron。PDF 用纯 Rust 的 [hayro](https://github.com/LaurenzV/hayro) 渲染，不依赖系统 PDF 库。

## 安装

从[发布页](https://github.com/xuzhougeng/WispStudy/releases/latest)下载：

| 平台 | 文件 | 说明 |
|---|---|---|
| **macOS**，Apple 芯片 | `WispStudy-v<版本>-macos-arm64.dmg` | Developer ID 签名并经 Apple 公证。打开后把 Wisp Study 拖进「应用程序」 |
| **macOS**，Intel | `WispStudy-v<版本>-macos-x64.dmg` | 同上 |
| **Windows** 10 / 11（x64），安装版 | `WispStudy-v<版本>-windows-x64-setup.exe` | 装在当前用户名下（`%LOCALAPPDATA%\Programs\Wisp Study`），不需要管理员权限，带 Authenticode 签名 |
| **Windows** 10 / 11（x64），便携版 | `WispStudy-v<版本>-windows-x64.zip` | 解压后运行 `WispStudy.exe`，不写注册表，带 Authenticode 签名 |
| **Linux**（x64） | `WispStudy-v<版本>-linux-x64.tar.gz` | 解压后运行 `wisp-study`；没有签名，也没有在真机上测试过 |

Wisp Study 原名 Wisp Paper。旧版的自动更新找不到改名后的版本，请从发布页下载新版安装：Windows 安装版会原地替换旧版；macOS 装好 `Wisp Study.app` 后可删去旧的 `Wisp Paper.app`。文献库和设置原地保留，不用迁移。

命令行工具 `wisp` 随包附带：Windows 和 Linux 在主程序旁边，macOS 在 `Wisp Study.app/Contents/MacOS/wisp`。

从源码构建需要 Rust（版本见 `rust-toolchain.toml`，rustup 会自动安装）；Windows 上还需要 MSVC 构建工具。

```sh
git clone https://github.com/xuzhougeng/WispStudy
cd WispStudy
cargo run --release
```

想先看看效果，可以生成一个带示例数据的目录，不碰你真正的文献库：

```sh
cargo run -p wisp_core --example seed -- /tmp/wisp-demo some.pdf
WISP_STUDY_HOME=/tmp/wisp-demo cargo run
```

### 在 Windows 上编译 exe

exe 要在 Windows 上编译，macOS 和 Linux 上交叉编译不出来。先装好两样（只需一次）：

```powershell
winget install Microsoft.VisualStudio.2022.BuildTools --override "--add Microsoft.VisualStudio.Workload.VCTools --includeRecommended --passive"
winget install Rustlang.Rustup
```

第一条装的是 MSVC 构建工具（「使用 C++ 的桌面开发」，含 Windows SDK）。在仓库里第一次运行 `cargo` 时，rustup 会装上 `rust-toolchain.toml` 指定的版本。

只要 exe，在仓库根目录运行：

```powershell
cargo build --release -p wisp_study -p wisp_cli
```

产物是 `target\release\wisp_study.exe`（应用，不带控制台窗口）和 `target\release\wisp.exe`（命令行，`wisp mcp` 是 MCP 服务）。图标和 `assets/` 已编进 exe，不用另外带文件。

要打成和发布页一样的包，运行 `scripts/package-windows.ps1`：

```powershell
pwsh -File scripts/package-windows.ps1 -NoInstaller   # 只出便携版 dist\WispStudy-v<版本>-windows-x64.zip
winget install JRSoftware.InnoSetup                   # 要安装版时先装 Inno Setup 6
pwsh -File scripts/package-windows.ps1                # 便携版加 dist\WispStudy-v<版本>-windows-x64-setup.exe
```

`-Sign` 用 SSL.com eSigner 签名，要先设好 `ESIGNER_*` 变量，平时用在发布流程里，本地试用不需要。手动试运行前可以先设 `$env:WISP_STUDY_HOME="C:\tmp\wisp-test"`，这样不会碰到 `Documents\WispStudy` 里的文献库。

提问、建库向导、筛选、翻译和写作页的模型分节需要模型服务，在「设置 › AI」里配置：Claude API、OpenAI 兼容的 chat/completions，或 OpenAI 的 Responses 接口。可以放进多个模型，提问、批量筛选、翻译、整理全文各用哪一个、各自思考到什么程度分别指定。

## 功能

- **文献库**：多个独立的文献库，各有名称、主题描述和标识色。
- **收集**：粘贴 DOI 或 PMID，拖入 PDF，导入题录文件（BibTeX、RIS、EndNote、PubMed 的 .nbib 等，按内容识别），或手动录入；也可以[从 Zotero 本地数据库导入](docs/ZOTERO.md)文献信息、标签、笔记及已下载的 PDF。按 DOI、PMID、题目去重。成批导入有进度和结果汇总。缺 DOI、摘要和页码的题录（谷歌学术导出的就是这样）可以一批补全：到 Crossref、Europe PMC 和 arXiv 查，在一张核对表里勾选写入哪些。
- **整理**：搜索、筛选、排序；阅读状态、收录判断、收藏、标签、笔记；每个库自己定义的词条；回收站；导出 BibTeX、EndNote 和 CSV。
- **引文图**：把列表里的文献按年份画成谁引用了谁的图；多篇引用而文献库里没有的一眼看得到，点一下就收进来；点一条线，看一篇引用另一篇的原句。
- **笔记保存**：「我的笔记」可保存到已登录的 Notion MCP，或导出为 Markdown 和图片附件。问答页可选择历史问题，预览后保存；原笔记和对话保留。助手也能调用相同工具，见 [笔记导出](docs/CLI.md#笔记保存与导出)。
- **检索**：保存检索式，先试检索再运行，每次运行可以整批撤销；可以定时自动更新，并核对库里的文献有没有被撤稿。新文献先在「筛选」里等你判断，纳入之后才进入文献列表，宽泛的检索不会把文献库撑满。试检索和助手拟出的每条检索式都会和你已经做的判断对照：已纳入的文献检出多少，排除的带进多少。
- **建库向导**：写下主题，助手为各个数据库拟几条检索式并逐条试检索，你挑靠谱的。
- **筛选**：助手几篇同时读，给出收录建议和原文依据，你来确认；也可以按建议整组采纳。「过标题」只看题目，一次过很多篇，勾选几篇一起判断。判断只有三种：已纳入（进入文献列表）、排除（只用来挡住重复导入）、不确定（留到下一轮）。判断过一批之后，「归纳」把已纳入和排除的文献放在一起比（作者、合作、主题词、期刊），每一处差别都能只看待判断里符合它的文献；助手还可以据此重写筛选目标。
- **翻译**：题目和摘要一键译成中文，译过的保存在文献库里。
- **写作**：分部分写稿（摘要、导言、方法、结果、讨论），旁边列出库里文献在同一部分的句子：还没动笔时是各篇的开头，写起来之后是与正在写的这一段最相近的句子，中文也能找。句子可以插入引用、复制，或在 PDF 里定位到原句。入库的 PDF 按版面读出文字、按标题分节；没有标题可依的（如 Nature 的导言）可以让模型判断，扫描件可以让模型读页面。稿件可以从零写，也可以导入已有的 Word / Markdown 文件，或接着改助手写的综述；助手像 Word 的审阅那样留批注、提修改，由你采纳；导出的 Word 写回原文件，带批注，改动可以记为修订。写作有两种方式，在大纲上方切换：「自己写」是你动笔、助手在旁边帮；「助手写」是左边大纲、中间和助手对话、右边稿件，由助手查文献、动笔，你看着它写、随时亲手改，每一节都能翻回早先的版本。和别人合写时，每段文字记着是谁写的（助手写的也记明），页边按人着色，能据此写出作者贡献声明（CRediT）和 AI 使用声明。稿件可以存成「稿件往返包」发给合写的人：对方用 Wisp Study 接着写再发回来，对方的改动署着对方的名字，变成批注里的修改建议，由你逐条采纳，两人改了同一段时两份文字都留着。几个人还可以通过坚果云、OneDrive、iCloud 等同步的共享文件夹合用一个文献库：文献、PDF、图片库、术语表和稿件共享，筛选结论和阅读状态各人自己的。组里也可以用一台电脑运行 `wisp serve` 当服务器，每人一个令牌，各自离线写，连上就同步，大纲里看得到谁正在写哪一节。从 EndNote 或 Zotero 过来的 Word 稿件，里面的引用导入时直接关联到文献库；写完导出的 Word 里引用仍是 EndNote 或 Zotero 的域（给 EndNote 的还附一个 `.enl` 文库），可以在 Word 里接着用它们。
- **提问**：对文献库或单篇文献提问，回答按 Markdown 排版；助手引的原句会和原文逐字比对，结果标在出处上，点击出处在 PDF 里高亮。单篇提问时对话和 PDF 并排，PDF 上选中的原文或框出的截图可以直接带进问题；回答里的文字可以选中、复制、引用。输入 `/` 选择命令（检索全文、配引用、分阶段写综述、比较文献、逐条核对），可以粘贴图片，对话保存为历史、可以接着问，回答可以存为这篇文献的笔记。
- **PDF**：在详情面板里直接看，面板宽度可以拖动；缩放、适应宽度或整页；选字、复制、截图；下划线、高亮和附加笔记。标注作为独立 metadata 保存并叠加显示，助手也能读取原文、笔记和位置。读不出文字的 PDF 会说明原因，可以让能看图的模型读页面。
- **PDF 工具**：首页的「PDF」把几个 PDF 的页面排在一起，合并、拆分、删页、旋转、换顺序，导出时可以压缩；不用先放进文献库，原文件不改动。
- **图片库**：在 PDF 上框出一张图或一个表，收藏进「收藏」下的图片库；图号和图注从页面上读出来，也可以让模型看图写图注、标签和解读。按标签和关键词找图，一键回到原文的那一页。
- **查找开放全文**：为没有 PDF 的文献批量查找开放获取的全文，下载后附到原条目；不绕过付费墙。
- **命令行与 MCP**：`wisp` 不开窗口就能新建文献库，导入本地 PDF / 文件夹、题录文件和 Zotero，并读写同一个数据目录；`wisp mcp` 把同一组工具交给外部的 AI 客户端，应用自己也能提供这个 MCP 服务（「设置 › 通用」）。见 [docs/CLI.md](docs/CLI.md) 和 [SKILL.md](SKILL.md)。
- **插件**：给助手添加自己的工具，一个带 `plugin.json` 的文件夹加一个脚本。自带的 `execute_code` 让助手写代码在本机运行（计算、统计、画图，图直接显示在对话里），缺包时给 Python 或 R 安装（pip、CRAN、Bioconductor），用哪个 Python、哪个 R、R 包装在哪、用哪个镜像由你设；默认关闭，每次运行前给你看代码、等你允许；它也是写新插件的模板。
- **设置**：浅色 / 深色，可改键的快捷键，全局代理和每个模型服务单独的代理。改动即时保存。

每一项的细节在 [docs/FEATURES.md](docs/FEATURES.md)。

## 常见问题

### 一篇文献可以放在多个文献库里吗？在 A 库记的笔记，B 库里看得到吗？

可以放，但笔记看不到。每个文献库是一个独立的文件夹，去重只在库内做，所以同一篇可以分别导入 A 库和 B 库；两边是各自的一条记录，笔记、标注、标签、阅读状态和收录判断都只属于所在的库，不会同步。

这是有意的。一个文献库对应一个主题，同一篇文献在不同的主题下读法不一样：在 A 库为它记的笔记，到了 B 库未必用得上；B 库里可能连全文都不需要，有摘要就够了。所以多数时候，一篇文献放在一个库里就好。

拿不准怎么分，就从一个库开始。比如建一个专门读文献、学东西的「学习」库，里面的主题可以很杂，用标签区分。以后哪个方向长成了独立的课题，再建新库，用文献右键菜单里的「移到文献库…」把相关的文献搬过去，PDF、标注和关于它的对话一起走。两个库都用得上的文献，用「复制到文献库…」复制一份过去，原库里的不动。

### 一个文献库里为什么不能再分组（文件夹、分类）？

文献库本身就是分组，库里面用标签。

文件夹要求一篇文献只待在一个地方，而文献很难被这样干净地分开：一篇用单细胞测序研究根毛发育的论文，该放进「单细胞」还是「根毛」？丑小鸭定理（渡边慧，1969）说的就是这件事：没有先验假设时，任何两个对象在理论上一样相似，怎么分类完全取决于主观上看重哪些特征。

标签不要求唯一的归属。一篇文献可以带几个标签；侧栏里勾选几个标签（或按住 `⌘` / `Ctrl` 点），只留同时带着它们的文献，按住 `⌥` / `Alt` 点一个标签则是排除它。从 Zotero 导入时，分类路径也转成标签。

### 两个文献库之间能关联起来吗？

不能，这也是有意的。从设计之初，一个文献库就是一个独立的个体，有自己的主题、收录标准、标签和自定义词条。两个库的目标不同，最好互不相干，避免交叉污染。

需要横跨几个库时，交给首页的助手：它读得到书架上所有的文献库。直接说「比较一下『A』和『B』两个库里关于……的研究」，它会到各个库里列文献、检索全文、读原文，回答的每条出处写明来自哪个库，点一下就打开那个库里的那一篇。别的库在这里只读，它不会改动其中任何一个。

收藏过的东西也可以放在一起看：首页右上角的星标列出所有文献库里星标的文献、收藏的图片、方法和导言，每一项写着它在哪个文献库。它只是一张用来翻看和跳转的目录：点一项就打开那个文献库里的这一项，每个文献库自己的「收藏」仍然只列自己的。

写作也不必等文献库整理好：星标旁边的笔列出所有稿件，「新稿件」直接开始写，不用先选文献库。边写边让助手查文献，之后把稿件绑定到已有的文献库（稿件、对话和收进的文献都放进去，库里的文献就都可以引用），或者把攒下的文献建成一个新的文献库；一篇不引文献的文章也可以一直不绑定。

### 文献库太大，提问会不会很费 token、答得不准？库该怎么建？

一次提问的消耗看的是当前列表，不是整个库，而且有上限。向文献库提问时，范围是列表里显示的那些文献（受视图、标签、搜索和筛选影响）：与问题最相关的给完整记录（题目、摘要、笔记），放不下的只给题目，全文只取与问题最相关的几十页。所以消耗不会随着库无限增长，不过长列表确实比短列表贵。材料不够时，助手再自己到库里检索全文、按页去读。

这个上限跟着模型的上下文长度走：材料最多占到它的四分之一左右，剩下的留给对话。把上下文手动设成 1M 的模型，上限大约是两百篇的完整记录、八百篇的题目和四十页全文（一千篇英文文献的库实测，首问约 19 万到 30 万 token，看模型怎么数）；留在「自动」时，大上下文的模型约为它的不到一半，二十万的约为四分之一，十二万八的约为七分之一，排在后面的文献连题目也不给，由助手用工具去查。「自动」按软件自带的模型表认出常见模型的实际长度，认不出的按 128K（Claude 按 200K，Gemini 按 1M）；想让模型读得更多，点对话框下面的小圆环，把上下文改大。

省 token 和答得准是同一件事：先缩小范围，再问。

- 点一个标签、换一个视图或搜一个词，然后提问，模型拿到的就只是这一部分文献。
- 只关心一篇，就在这篇文献的「提问」里问，模型读的是它的全文。
- 列表很长时，问题里带上文献里会出现的词（英文文献就带英文术语）：哪些文献给完整记录，是按这些词在题目、摘要、标签和笔记里出现得多不多来排的。
- 想核对，展开对话顶部的「文献」：每篇交给模型的是完整记录还是只有题目、给了几页全文，都写在那里。回答里的出处可以点开，助手引的原句会和原文逐字比对。用 DeepSeek 的模型时，回答下面还有这次用了多少 token、约合多少钱。

建库的几条建议：

- **一个库一个目标**：一个课题、一篇综述、一个要学的方向。分不分库，看目标和收录标准是不是不同，不看篇数。
- **写好主题描述**。助手拟检索式、筛选和回答时都会读到它。
- **先广泛导入，再筛选**。同一个筛选目标下每篇只读一次，排除的移进回收站，留下的才是以后每次提问的范围。库干净比库小要紧。
- **批量的活交给便宜的模型**。筛选、翻译、整理全文各用哪个模型，在「设置 › AI」里分别指定，提问再用强的。

### 浏览器里正在看的文献，能直接加进文献库吗？

可以，有两种办法。

**粘贴网址。** 复制地址栏里文章页的网址（或页面上的 DOI），回到 Wisp Study，在文献列表上按 `Ctrl` / `⌘` + `V`，它就进了「通过 DOI / PMID / 网址添加」的对话框。Wisp Study 用本机的网络把这个网址打开一次，按页面上的 DOI 查到题目、作者等信息，再下载页面标出的 PDF：在校园网里、出版商按 IP 开放下载的，PDF 也取得到。它不登录，也不带浏览器的 cookie，所以要靠你在浏览器里登录的机构账号、或者要先通过网站验证才能下载的 PDF，它拿不到。这时记录照样留下，在浏览器里下载 PDF，再拖进窗口，会附到这一条上。

**Wisp Bridge。** [jarxunlai](https://github.com/jarxunlai) 写的 [Wisp Bridge](https://github.com/jarxunlai/wisp-bridge) 补的正是这一块。它是一个 Tampermonkey（油猴）脚本，加一个只在本机 `127.0.0.1:19421` 上接收文件的小程序。在期刊页面点右下角的 `W`，勾选要的文件，它借用浏览器里已经登录的会话下载正文 PDF、补充表格和同行评议文件，写进你选的文献库：库里已有这篇（按 DOI、PMID 或题目认）就附到这一条上，没有就新建一条。

- 安装：「设置 › 自定义 › 插件」里有一步一步的做法，并检测它是否在运行。Windows 从它的[发布页](https://github.com/jarxunlai/wisp-bridge/releases)下载 zip，解压后运行 `install-autostart.ps1`（开机自动在后台启动）；macOS 和 Linux 从源码 `cargo build --release`。再在浏览器里装上 Tampermonkey（Edge / Chrome 要在扩展详情里打开「允许用户脚本」），打开 `http://127.0.0.1:19421/wisp-study-bridge.user.js` 安装脚本。详细步骤和排错见它的 README。
- 它写进文献库后，Wisp Study 窗口回到前台时会自己发现并重新读一遍，新加的文献和文件随即出现；0.25 及更早的版本不会，要回首页（`⌘` / `Ctrl` + `Shift` + `H`）再打开这个库。
- 它是用户写的工具，不是 Wisp Study 的一部分，用法和问题请到它的仓库里看、去那里提。想自己写这样的扩展，可以依赖的约定见[写扩展](docs/EXTENSIONS.md)。

### 把文献复制到另一个文献库，PDF 会多占一份磁盘空间吗？

不会。「复制到文献库…」和「移到文献库…」带过去的 PDF、附件和图片，与原来的共用磁盘上的同一份数据：两个文献库的文件夹里各有一个文件，数据只存一份（macOS 上是克隆，Windows 上是硬链接）。前提是两个库在同一块磁盘上，默认就是；磁盘做不到时（跨磁盘、exFAT 的移动硬盘、一些网络盘）才照旧整份复制。

删掉哪一边都不影响另一边。把一篇文献从 A 库复制到 B 库之后，把 A 库整个删掉，或者把这一篇从 A 库的回收站彻底删除，B 库里的 PDF 都还在；要等最后一个用到它的库也不要它了，这份数据才从磁盘上释放。

- 「设置 › 存储空间」里各库各算各的，共用的文件在两个库里都算一次。所以各库相加可能比磁盘上实际占的多，删掉其中一个库腾出的空间也会比它显示的少。
- 把文献库文件夹拷到别的磁盘、导出成 `.wispstudy` 文件或用网盘同步时，带走的是完整的文件，不会缺东西。
- Windows 上硬链接的两个文件是同一个文件：用别的程序直接改写并保存文献库文件夹里的 PDF，两个库里的都会变。Wisp Study 自己从不改写已存的文件，标注记在数据库里。
- 早先的版本复制的是完整的一份，那时留下的两份不会自动合并。

## 文档

| | |
|---|---|
| [教程](https://xuzhougeng.github.io/WispStudy/tutorials/) | 二十七篇按科研场景写的教程，带截图：建库、检索太多时用归纳筛、先聊后建库、探索一个方向、迁移、只读一个 PDF、合并和拆分 PDF、精读、思维导图、对照着读、顺着参考文献读、听论文、组会幻灯片、提问、按影响因子和分区挑文献、提取、写综述、写论文、直接写与在 Wisp Study 里写、改稿、和合作者合写、把中文稿译成英文稿、审稿、跟进新文献、在别的 AI 客户端里接着谈、几个课题一起推进、几个人合用一个文献库 |
| [建库案例](docs/TUTORIAL.md) | 从零建一个「植物单细胞转录组」文献库的原始记录（v0.2.0） |
| [功能详解](docs/FEATURES.md) | 每个页面能做什么 |
| [数据与隐私](docs/DATA.md) | 文件放在哪里，哪些数据会离开本机 |
| [命令行与 MCP](docs/CLI.md) | `wisp` 的用法、工具一览、MCP 配置 |
| [写插件](docs/PLUGINS.md) | 给助手添加自己的工具：`plugin.json`、一次调用的约定、自带的 `execute_code` |
| [智能体技能说明](SKILL.md) | 供外部智能体使用的 `SKILL.md`：支持范围、建库与导入流程、命令示例 |
| [开发](docs/DEVELOPMENT.md) | 构建、测试、代码结构 |

## 致谢

文献部分移植自 [BiblioCell](https://github.com/xuzhougeng/BiblioCell)（它的数据集和网页版没有移植），应用结构和回答里的 Markdown 读法参考 [quiet-md](https://github.com/s1dashu/quiet-md)。

## 许可

代码以 [MIT](LICENSE) 许可发布。随附的第三方代码和素材见 [THIRD_PARTY.md](THIRD_PARTY.md)。
