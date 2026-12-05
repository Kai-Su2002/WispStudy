# 命令行与 MCP

`wisp` 是不开窗口的入口，读写和应用同一个数据目录，应用开着时也能用。它提供的每个工具既是一个子命令，也是一个 MCP 工具，应用内的助手用的也是同一张工具表。

供外部智能体使用的完整操作说明见 [SKILL.md](../SKILL.md)，包括能力边界、PowerShell 示例、导入结果核对和 MCP 配置。给 Wisp Study 写扩展（浏览器入库工具等独立程序）时，可以依赖的约定和版本见 [写扩展](EXTENSIONS.md)。

## 建库与导入

当前 CLI / MCP 可以向**已有文献库**导入在线检索结果，流程是 `search_online` 试检索、`save_search` 保存检索式、`run_search` 执行导入；PDF 可再用 `find_pdf` 获取开放版本。

也可以完全通过 CLI 从零建库并导入本地资料：

```sh
wisp create_library --name "植物单细胞" --topic "细胞图谱与发育轨迹" --color green
# 用上一步返回的真实 id 替换 L-实际ID
wisp import_references -l L-实际ID --path references.bib
wisp import_references -l L-实际ID --path references.ris
wisp import_pdf -l L-实际ID --path paper.pdf
wisp import_pdf -l L-实际ID --path "PDF collection"
wisp import_zotero -l L-实际ID --path /path/to/Zotero/zotero.sqlite
wisp list_zotero_libraries --path /path/to/Zotero/zotero.sqlite
wisp import_zotero -l L-实际ID --path /path/to/Zotero/zotero.sqlite --zotero-library "Root Lab"
wisp import_zotero -l L-实际ID --path /path/to/Zotero/zotero.sqlite --zotero-collections "植物/根"
```

`import_pdf` 支持递归导入文件夹，子文件夹名称转为标签；`--paper-id` 可将单个 PDF 附到已有文献。离线提取 DOI 和全文，未补全的题目用文件名，不自动联网查询元数据。已有记录保留，回收站条目跳过，相同条目的相同附件内容只保存一次；内容完全相同的文件换了名字再导入，算作已持有它的那篇文献，不新建记录。

`import_references` 按内容识别题录文件的格式（BibTeX、RIS、EndNote 的文库 `.enl`、`.enw` 和 XML、PubMed 的 `.nbib`、Web of Science、RefWorks、NoteExpress、CSL JSON），不自动携带 PDF。`import_zotero` 复用桌面的只读迁移流程，复制可访问的本地 PDF；默认导入个人库和所有群组库，`--zotero-library` 只导入其中一个（「我的文库」、群组名称，或 `list_zotero_libraries` 列出的 `id`；名称对不上时报错并列出有哪些），`--zotero-collections` 只导入其中几个分类（分类路径如 `植物/根`、名称或分类 `id`，几个时写 JSON 数组；每个含其子分类）。建议先退出 Zotero，详见 [Zotero 导入](ZOTERO.md)。这些本地导入不联网、不移动源文件。

PDF / Zotero 的 JSON 含新增、跳过、附件数量和逐项 `results`。必须检查 `failed` 和 `results[].problems`：有些记录已入库，但附件可能缺失，部分失败仍可能退出 0。PDF 的 `textless` / `textError` 表示文件已保存但未提取出文字。Zotero 附件的文本在阅读时提取。本地导入不生成在线检索的批次号，不能用 `undo_import` 撤销。

`--data-dir` 只选择数据根目录，建库用 `create_library`；`save_search --name` 命名的是检索式。按 DOI / PMID 建一条文献用 `add_paper`，把本机文件挂到一篇文献上用 `add_files`（见[写扩展](EXTENSIONS.md)）。旧发布包缺少新命令时需更新或从源码构建。

## 命令行

### 笔记保存与导出

桌面「我的笔记」标题右侧的「保存 / 导出」打开保存窗口，选择 Notion 或本地文件后保存；已保存的页面通过同一标题栏上的 Notion 链接打开。问答页的同一入口可勾选历史问题，选后自动更新导出内容。窗口可修改本次保存的标题、展开内容预览；正文直接使用原笔记或所选问答。原文摘录、回答原有链接及提问图片会随笔记保留。

助手、CLI 和 MCP 共用这些工具：

| 工具 | 用途 |
|---|---|
| `list_note_sources` | 查询对话 ID、从 1 开始的问题序号、已保存及待确认记录 |
| `prepare_note` | 预览个人笔记与选定问答的 Markdown、图片文件名 |
| `export_note` | 写入用户指定的 `.md` 文件，并复制图片到相邻附件目录；不覆盖已有文件 |
| `save_note_to_notion` | 使用已启用并登录的官方 Notion MCP，保存到用户指定的父页面 |
| `resolve_note_save` | 用户已检查 Notion 后，确认上一次写入成功或完全未写入 |

省略 `paperId` 表示文献库问答；填写时默认包含「我的笔记」，只导出问答可设 `includeNotes: false`。`conversations` 为 `[{ "id": "实际对话ID", "questions": [1, 3] }]`，省略问题序号表示该对话全部问题。`title` 和 `markdown` 可传入编辑后的草稿；其中图片文件名沿用预览结果。

```sh
wisp list_note_sources -l L-实际ID --paper-id P-实际ID
wisp prepare_note -l L-实际ID --paper-id P-实际ID
wisp export_note -l L-实际ID --paper-id P-实际ID --path "/existing/folder/note.md"
wisp save_note_to_notion -l L-实际ID --paper-id P-实际ID --parent "用户指定的Notion父页面链接"
```

Notion 首次保存创建子页面，同一文献及父页面的后续保存只在末尾追加；文献库问答单独一页。完全相同的草稿会跳过，修改后的草稿作为新版本追加，重叠选择的不同批次目前不会逐题去重。结果不确定时不会自动重试；先核对远端内容，再通过窗口或 `resolve_note_save` 处理待确认记录。部分写入应在 Notion 整理后确认，不能标记为完全未写入。运行中的保存不能被其他进程清除记录。

这一阶段使用现有年份，不引入完整出版日期。自动建立文献库目录、可配置标题模板与元数据顺序、问题提炼不在本轮范围。保存按钮不调用模型；Agent 模式会遵循现有写入确认流程。`wisp mcp --read-only` 不提供导出、Notion 写入或保存记录核对工具。

```sh
cargo build --release -p wisp_cli       # 生成 target/release/wisp

wisp help                               # 命令一览
wisp version                            # 应用版本和对外约定的版本
wisp list_libraries
wisp list_papers -l 大语言模型 --query attention --limit 10
wisp get_paper <文献 ID>
wisp search_fulltext "10x Genomics Chromium"
wisp read_fulltext <文献 ID> --page 3
wisp read_fulltext_section <文献 ID> --section methods
wisp list_pdf_annotations --paper-id <文献 ID> --query "生长"
wisp search_fulltext --help             # 一个工具的参数
```

输出是 JSON；出错时信息写到 stderr，退出码为 1。只有一个文献库时可以省略 `-l`；`--data-dir 文件夹` 指定另一个数据目录。

## 工具

| 工具 | 用途 |
|---|---|
| `list_libraries` | 所有文献库的 ID、名称、主题和文献数量；首页上还没有建成文献库的对话不列出，也不算在「只有一个文献库时可以省略 `-l`」之内，用 ID 指定时可以访问。`openLibrary` 是窗口打开着的文献库的 ID（在首页时为 null），`openPaper` 和 `openConversation` 是在其中打开着的文献和正显示着的对话（没有时为 null） |
| `read_conversation` | 按 ID 读一次保存下来的对话（只读），见[接着窗口里的讨论](#接着窗口里的讨论)；可用 `--questions '[3,4]'` 只读几个问题，`--max-chars` 定篇幅（默认 20000 字，最大 100000） |
| `find_paper` | 按 `--doi`、`--pmid` 或 `--title` 找一篇文献，文献列表、「筛选」里等待判断的（`inInbox`）和回收站里的（`inTrash`）都算，附带它已有的附件；没有时 `paper` 为 null（只读） |
| `add_paper` | 按 DOI / PMID 建一条文献，可带页面上的题录（`--title`、`--authors`、`--journal`、`--year`、`--abstract`、`--url`）：联网查到的优先，页面题录只填空白，离线时用页面题录；已有时原样返回，回收站里的只报告；新条目直接进文献列表（会改动文献库） |
| `add_files` | 把本机的一个或多个文件挂到一篇文献上：`--paper-id`，`--files` 是 JSON 数组（`path`、`kind`，可选 `name`、`note`、`url`、`source`），一次写完；同内容的文件跳过，所有 PDF 抽逐页文字，不改变筛选状态（会改动文献库） |
| `list_pdf_annotations` | 只读查询 PDF 下划线、高亮、方框、便签、截图标记（`cut`）及笔记；可按 `--paper-id`、`--resource-id`、`--page`、`--kind`、`--query` 筛选，用 `--limit`、`--offset` 分页。返回 `quote`（原文）、`note`（用户笔记）、1-based 页码、页面左上角起的点坐标 `boxes`、附件 ID 和时间；`get_paper` 的 `pdfAnnotationCount` 给出总数。内置助手与只读 MCP 也可使用 |
| `create_library` | 新建文献库；`--name` 必填，`--topic`、`--color` 可选（`blue`、`green` 等自带的颜色，或 `#RRGGBB`），返回新库 ID（会创建文件和数据库） |
| `export_library` | 把整个文献库导出为 `.wispstudy` 文件，`--path` 必填，已有文件不覆盖；`--attachments false` 不带 PDF 等附件 |
| `import_library` | 把另一个 Wisp Study 导出的 `.wispstudy` 文件（或改名前的 `.wisppaper` 文件）导入为新文献库，`--path` 必填（会创建文件和数据库） |
| `import_pdf` | 复制本地 PDF 或递归导入文件夹，`--path` 必填；单文件可用 `--paper-id` 附到已有条目（会改动文献库） |
| `import_references` | 导入本地的题录文件（BibTeX、RIS、EndNote、PubMed 等），`--path` 必填，按内容识别格式（会改动文献库） |
| `import_zotero` | 从本机 `zotero.sqlite` 迁移文献、笔记、标签和 PDF，`--path` 必填；`--zotero-library` 只导入其中一个文献库，`--zotero-collections` 只导入其中几个分类（会改动目标文献库） |
| `list_zotero_libraries` | 列出本机 `zotero.sqlite` 里的个人库和群组库，各有 `id`、名称和会导入的条目数；以及各文献库的分类（`collections`：`id`、`path`、所属文献库 `library` 和含子分类的条目数），`--path` 必填（只读） |
| `library_status` | 一个库的概况：各状态的数量、自定义词条、状态值的显示名称 |
| `list_papers` | 搜索、筛选、翻页；规则与界面上的列表相同。年份可以是区间（`--year-from 2020 --year-to 2026`，只给一头也可以），期刊可以按影响因子（`--min-impact 10`）和分区（`--zone cas:2` 是中科院 1–2 区，`xr:1` 新锐 1 区，`jcr:1` JCR Q1）筛 |
| `mind_map` | 一篇文献的思维导图：大纲（Markdown 嵌套列表），节点后面方括号里是出处的页码和原句；没有导图时 `nodes` 为 0 |
| `get_paper` | 一篇文献的完整记录、词条和附件；`journalMetrics` 是它的期刊的影响因子与分区（查不到为 null） |
| `journal_metrics` | 查一种期刊的影响因子与分区（JCR 2025、中科院分区表升级版 2025、新锐期刊分区表 2026、国际期刊预警名单 2025）：`--journal` 给刊名（全称或缩写）或 ISSN，或 `--paper-id` 用一篇文献的期刊；数据随应用附带，不联网 |
| `list_figures` | 图片库：从 PDF 里截下来收藏的图片、自己上传的图片（`uploaded`）和模型生成的图片（`drawn`），各自的图号、图注、标签、备注、出处（文献和页码）、图片文件的路径，以及它在稿件里的地址（`address`：稿件里单独一行写 `![图注](address)` 就放进这张图）；可按 `--query`、`--tag`、`--paper` 筛选 |
| `list_methods` | 方法库：从文献里收藏的实验方法，各自的名称、原文（文献的原话）、备注、标签、出处（文献和页码）和关联的图片（图号和图注）；可按 `--query`、`--tag`、`--paper-id` 筛选 |
| `list_introductions` | 导言库：从文献的引言里收藏的段落（别人怎样开篇、引入问题），各自的名称（引入方式）、原文、备注、标签和出处；可按 `--query`、`--tag`、`--paper-id` 筛选 |
| `search_fulltext` | 在已保存的全文里找短语或关键词，返回页码和逐字片段。整个短语不分大小写，跨行和行末连字符断开的词也算。`--in all` 还查附件的正文、PDF 上的标注（标出的原文和写在标注上的话）、笔记、题目和摘要，每处多一个 `kind`（`fulltext`、`mark`、`notes`、`title`、`abstract`），标注的还有 `mark`（种类）和 `written`（是否在写上去的话里），附件的有 `file`（`S1`…）；题目、摘要和笔记没有 `page`。不给 `--in` 时和以前一样只查全文 |
| `read_fulltext` | 按页读取全文，一次最多 8 页。参考文献表默认略去，原处写着略去几条；要连同它一起读，加 `--references true` |
| `read_fulltext_section` | 按部分读全文：`--section` 是 `introduction`、`methods`、`results`、`discussion`、`other`（综述的主题章节等）或 `legends`（图注和表注）。一段一段给出，每段带页码；页眉页脚、参考文献、致谢和作者信息不在其中。一次给出的段落有上限，没读完时结果里有 `next`，填进 `--from` 接着读。一篇全文认出了哪些部分、各在哪几页、多少字，见 `get_paper` 的 `sections`（这个工具的结果里也有）。分节是按版面和标题认出来的，认不出时按页读 |
| `read_table` | 读一个表格文件里的行：文献的表格附件（副表、补充表格，`--resourceId`，ID 见 `get_paper` 的 `files`）或本机文件（`--path`）；`.xlsx`（`--sheet` 按名称或序号选表）、`.csv`、`.tsv`。`--find FLC` 只取含这个词的行，`--columns '["Gene","padj"]'` 只取这几列（列名或字母），`--from` / `--rows` 翻页（默认 50 行，最多 500）。返回 `sheets`、`rowCount`、猜出的表头 `header`、`rows`，没读完时有 `next`。只读 |
| `find_citations` | 为一段文字逐句找出库里可能支持它的文献和它自己最贴近的一句原文（按词语找出的候选；文字和文献语言不同时用 `queries` 给各句配检索词） |
| `list_references` | 查一篇文献引用了多少篇、引用了哪些（`--paperId`）：`total` 是条数，`inLibrary` 是其中文献库里已有的。`--numbers` 只取这几个编号（正文里的 [12] 是哪一篇），`--query` 只取含这些词的（作者、期刊、年份），`--limit 0` 只给数量；都不给时按它自己的顺序列，`--from` 和 `--limit` 分批，一次默认 50 条、最多 200 条。先从已保存的全文里逐条切分（`source` 是 `pdf`，每条带原文、编号和所在页），没有全文或认不出时改用出版商登记在 Crossref 的那一份（`crossref`，会发送这篇文献的 DOI）。文献库里已有的带 `paperId`，`notRead` 是没能切分出来的编号 |
| `find_passages` | 在一篇文献里找出最贴近给定句子的原文：稿件里引用它的那句话依据的是哪一句（摘要和全文里的句子，全文里的带页码；语言不同时用 `queries` 给出检索词） |
| `find_sentences` | 写作参考：库里各篇文献在同一部分（摘要、导言、方法、结果、讨论）的句子；给 `--query` 时按相近程度排，不给时返回各篇这一部分的开头 |
| `search_online` | 在 PubMed、Europe PMC、Crossref 或 arXiv 试运行一个检索式，不写入；标出每条结果是否已在库中 |
| `web_search` | 用网页搜索引擎搜索互联网（DeepSeek、Jina 或 You.com，按桌面「设置 › AI › 任务 › 网页搜索」；`--engine` 指定一个），返回标题、网址、摘要、站点和发布时间；`--content` 附上网页正文，`--count` 默认 8。不需要文献库，不写入。DeepSeek 的 Key 与它的模型共用，Jina、You.com 的 Key 也可以放在环境变量 `JINA_API_KEY`、`YDC_API_KEY` |
| `find_metadata` | 为缺 DOI 或题目的文献按题目到 Crossref、Europe PMC 和 arXiv 查找可能对应的记录，不写入；返回各来源的情况和候选（相似度、一致与不一致之处、是否已是库里的另一篇）。`--paper-id` 必填，`--title`、`--author`、`--year` 可选。写入由人在窗口里核对后确认 |
| `check_search` | 拿一个检索式的命中结果和已经做出的收录判断对照，不写入：已纳入的文献检出多少（`included`）、排除的带进多少（`irrelevant`）、待判断的命中多少（`waiting`）、文献库里没有的有多少（`new`），每项是 `found` / `of`；`missed` 是它没检出的已纳入文献（最多 20 篇，`missedCount` 是总数）。`--source`、`--query` 必填。PubMed 按 PMID 对照全部命中；Europe PMC 只看最新的 1000 条，arXiv 600 条，Crossref 相关度最高的 200 条，这时 `whole` 为 `false`，数字是下限 |
| `screening_signals` | 从已经做出的收录判断里统计能把待判断文献分开的特征：作者（`authors`）、总在一起发表的合作者（`teams`）、题目和摘要里的主题词（`terms`）、期刊（`journals`），每条有它在已纳入、排除、待判断文献中各出现在几篇和偏向（`leans`：`include` / `exclude`）。不确定的文献不当作依据；已纳入或排除不足 3 篇时各项为空，`note` 说明原因 |
| `check_retractions` | 按 DOI 到 Crossref 核对文献有没有被撤稿、有没有关注声明或更正（其中有 Retraction Watch 的记录），只发送 DOI；结果记在文献库里，不改题录（会改动文献库）。`--paper-ids` 只核对这几篇，省略时核对整个文献库。返回核对了几篇（`checked`）、Crossref 里没有的（`unknown`）、没有 DOI 的（`noDoi`）、有更正的（`corrected`），以及已撤稿（`notice` 为 `retracted`）和有关注声明（`concern`）的每一篇和它的声明（`papers`，`new` 是这次才发现的）；中途断网时 `stopped` 写明原因，已经核对的留着。没有记录不等于没有问题：Crossref 收到的撤稿并不完整。此后 `list_papers` 里这两种文献带着 `notice` |
| `list_searches` / `save_search` / `remove_search` | 查看、保存、删除检索式（后两个会改动文献库） |
| `run_search` | 运行一个保存的检索式并导入，已有的文献跳过，返回批次号（会改动文献库）。新文献先放在「筛选」里等用户判断（结果里的 `inbox` 是篇数），判断之前不在文献列表里：`list_papers` 只在 `--screening pending`（或 `uncertain`：判为不确定、留到下一轮的）时列出它们（带 `inbox: true`），`library_status` 的 `inbox` 是这样的篇数。还没建成文献库的首页对话里，收进来的文献直接是对话的文献 |
| `list_imports` / `undo_import` | 导入记录；整批撤销一次导入：处理过的文献保留，没动过的移出文献库（不进回收站，以后的检索还能再导入），它们的记录另存为文献库文件夹里的 `removed/undone-import-<批次号>.bib`，路径在结果的 `setAside` 里（撤销会改动文献库） |
| `sync_searches` | 运行到期的检索式（所有开启了自动更新的文献库，或指定的一个），新文献同样先进入「筛选」。「自动更新」关着的文献库不会运行，用 `-l` 指定它也一样，结果里 `runs` 为空；`--force` 不看间隔，也不看这个开关，运行所有已启用的检索式（会改动文献库）。开启了自动更新的文献库还会到 Crossref 核对撤稿，每篇文献一个月一次，新发现的列在 `retractions` 里（没有就没有这一项） |
| `suggest_screening` | 为一篇文献提出收录建议（结论、理由、逐字引文、把握）；结论只有三种：`included`（确定该纳入）、`irrelevant`（确定不该纳入）、`uncertain`（现在定不了，留给用户下一轮）。不改变收录判断，由用户在筛选页确认 |
| `suggest_field` | 为一篇文献的一个自定义词条提出取值（附逐字引文）；不改动词条，由用户在提取页确认。单选词条只接受它的选项 |
| `organise_papers` | 整理已有的文献：`changes` 是一个 JSON 数组，每项给出文献 `id` 和要改的方面（`addTags`、`removeTags`、`starred`、`reading`、`note`）；全部写入或全部不写。标签按文献库已有的写法写入：开头的 `#` 不算名字，和已有标签只差大小写或全角半角的写成已有的那一个。不能改收录判断和自定义词条 |
| `list_cite_styles` | 列出导出 Word 时可用的引用样式（CSL）：常用的内置样式（先是顺序编码的，再是著者-出版年的，带界面上显示的短名 `short`）、自己添加的和 Zotero 里装的、全部内置样式 |
| `read_cite_style` | 读取一个引用样式的 CSL 定义（`--style csl:nature`）；只读 |
| `try_cite_style` | 用文献库里的文献试排一个样式（`--style` 已有样式，或 `--csl` 一份 CSL 定义），不保存：正文引用和参考文献条目各是什么样子 |
| `read_docx_citations` | 读一个在别处写好的 Word 文件引用了什么（`--path a.docx`），不改文件：正文里的引用、参考文献表的每一条和它是怎样识别的（Zotero 域、文献库里的文献、条目自己的文字…），以及重排时会保持原样的引用和原因；`--lookup` 联网查 Crossref |
| `import_docx_references` | 把一个 Word 文件参考文献表里的文献收进文献库（`--path a.docx`），不改文件：识别方式同 `read_docx_citations`；默认联网查 Crossref（`--lookup=false` 不查），没有 DOI 的条目按文字查、题目和年份相符才补上 DOI。按 DOI、PMID、题目去重，可以重复运行；没能识别的条目列在 `unresolved`，不收进来，`--entries` 给出它们的 CSL-JSON 后只收这几条 |
| `restyle_docx` | 把 Word 文件的引用和参考文献表按一个 CSL 样式重排，写成新文件（`--path a.docx --style csl:nature`，或 `--csl` 一份 CSL 定义；`--output b.docx`，省略时写在原文件旁边、文件名加 `-restyled`；`--track` 把改动写成修订）。引用是能跳到条目的域；原文件不改，已有文件不覆盖 |
| `save_cite_style` | 把一份 CSL 定义存为自己的引用样式（`--name my-journal.csl --csl …`），写在数据文件夹的 `styles/` 下，之后可在 设置 › 写作 里设为默认，或在写作页「导出」里的「引用样式」给一份稿件选用 |
| `import_manuscript` | 把一个在别处写好的稿件文件导入写作页，成为一份新稿件（`--path a.docx`，也可以是 `.md`、`.txt`，或一个文件夹：里面或它的下一层只有一个 .docx / .md 时导入它，有几个时报错并列出），等同于写作页的「导入」：原文件不改，正文按标题分节（Word 文件没有用标题样式时按看起来像标题的段落分，结果的 `guessedHeadings` 列出它们），Word 里的批注一起带进来，表格和图片留在文件的副本里；Markdown 文件里单独成行的图片（`![图注](figures/fig1.png)`，地址相对于这个文件；PNG、JPEG、WebP）收进图片库并在稿件里显示，结果的 `figures` 给出新收进几张（`added`）、原来就有几张（`known`）和没带进来的（`left`，各带原因）。正文里的引用保持文件里的写法。同一个文件已经是稿件时不再导入一份（`already`） |
| `make_slides` | 把内容做成一份 PowerPoint 幻灯片，写成新文件（`wisp make_slides '<slides 的 JSON>' --paper-id P-… --output talk.pptx`）。`slides` 是一个 JSON 数组，每页给 `title`、`bullets`（字符串数组，以两个空格开头的是上一条下面的小点）、`figure`（图片库里一张图的 ID，图注和出处自动带上）或 `image`（本机 PNG / JPEG 的路径）、`caption`、`source`（页脚的出处）、`notes`（讲稿备注）；只有 `title` 的一页是分节页。`--title`、`--subtitle` 是标题页，省略时取 `--paper-id` 那篇文献的题目和作者、年份、期刊。版面由程序排：字号按内容选，要点放不下时接着排到下一页。`--reference lab.pptx` 让新文件建在一份已有幻灯片的母版和版式上（背景、配色、字体、标志都跟它一样，它自己的幻灯片不带过来）。已有文件不覆盖；`--output` 省略时写在「文档」文件夹，文件名是标题 |
| `read_slides` | 读一个 PowerPoint 文件（`--path lab.pptx`）作为做幻灯片的参考，不改文件：每页的标题、要点（下一级以两个空格开头）、备注和图片数，用到的版式，主题的字体和颜色，以及用它作 `--reference` 时新幻灯片会用的三个版式（`asReference`）。页多时用 `--from`、`--count` 分段读 |
| `search_text_file` | 在本地文本文件（例如对话中粘贴超长内容生成的 `pasted/...txt`，或 `.txt`、`.md`、`.log` 等纯文本文件）中按关键词或正则表达式检索（类似 grep：`--path`、`--query`、`--regex`、`--case-sensitive`、`--context`、`--limit`、`--from`），返回命中行号和合并后的上下文片段；只读 |
| `read_text_file` | 按行分段读取本地文本文件（`--path`、`--from`、`--lines`），单行超长时支持 `--char-offset`、`--max-chars` 按字符切片；只读 |
| `list_manuscripts` | 列出写作页的稿件：题目、语言、各节的名称和字数 |
| `read_manuscript` | 读取一份稿件的正文，可以只读一节；从 Word 导入的稿件，每节附着原文件在这一节里还有什么（`inWord`），加 `--word` 返回这一节在原文件里的 XML；只读 |
| `share_folder` | 让文献库和一个共享文件夹保持同步，`--folder` 必填：空文件夹新建共享（`--name` 是它的名字），已有的共享则加入；随后同步一次（会改动文献库，并写入那个文件夹） |
| `sync_shared_folder` | 和共享文件夹同步一次：发出这里的新改动，收进别人的；返回发出、收到、等待中（别的文件还没同步到）的记录数和修改建议数。这两个工具不给窗口里的助手 |
| `export_manuscript_package` | 把一份稿件导出为稿件往返包（`.wispms`），`--path` 必填，已有文件不覆盖；`--pdfs true` 带上所引文献的 PDF；`--manuscript` 只有一份稿件时可省略 |
| `take_manuscript_package` | 收回稿件往返包，`--path` 必填：没有这份稿件就照原样建成，已有就把对方新做的改动变成署名的修改建议（不改用户的文字），返回新记录、建议（`both` 是两边都改过的段落）和直接并入的数目（会改动文献库）。这两个工具不给窗口里的助手：往外发稿件由人自己做 |
| `manuscript_contributions` | 一份稿件的署名：每位成员（和应其请求写作的助手）在现稿里最后写成的文字、起草和改过别人的段数、批注数，以及作者贡献声明（CRediT）和 AI 使用声明；`--manuscript` 只有一份稿件时可省略；只读。命令行写下的改动记为设置里的署名人，`wisp mcp` 里 AI 客户端写下的记为这个客户端（`MCP · 客户端名`）应署名人之请写的 |
| `edit_section` | 逐处修改稿件的一节：`--edits` 是一个 JSON 数组，每项是 `old`（从这一节逐字摘出的原文，留空表示加在末尾）和 `new`（改成的文字，留空表示删去）；没有提到的文字不动。引用写作 `[@Key]` 或 `[@文献ID]`。改动前的文字留作这一节的一个历史版本（会改动稿件） |
| `write_section` | 写出稿件一节的全文：`--text` 是这一节完整的新正文，现有的文字整节换成它，用于空的一节或整节重写（只改几处用 `edit_section`）。不会把写了内容的一节清空；这一节原来有文字时，结果里的 `replaced` 是替换前后的字数。改动前的文字留作这一节的一个历史版本（会改动稿件） |
| `read_translation` | 读取稿件的译稿：主稿和译稿逐段对照，可以只读一节（`--section`）；`--language` 是译稿的语言，稿件只有一种译稿时可以省略。每段有编号（`paragraph`）、原文（`source`）、译文（`translation`）和状态（`state`：未译、模型译的、改过的、原文已改），还有这些段落用到的术语表条目和稿件的翻译要求；只读。稿件要先在写作页打开过译稿 |
| `edit_translation` | 逐处修改译稿里一节的译文，主稿不动：`--edits` 是一个 JSON 数组，每项是 `old`（从这一节某一段的译文里逐字摘出）和 `new`（改成的文字，留空表示删去）；一项只改一段里的一处，没有提到的译文不动。改过的段落算用户改过的，翻译模型不再覆盖；原来是用户亲手改的译文，会先搁置一份。返回改了几段，以及改后和原文对不上的引用、术语和数字 |
| `write_translation` | 写出译稿里一段的完整译文：`--section`、`--paragraph`（`read_translation` 里的编号，0 是这一节的名称）、`--text`。用于还没译的一段或整段重译；只改几处用 `edit_translation` |
| `set_outline` | 设定一份稿件的大纲：`--sections` 是一个 JSON 数组，按顺序列出各节（保留的节带 `id`，可以改名、改类型、换位置；不带的是新加的），可同时给 `--title`、`--language`。没列出的节，没写过内容的去掉，写过的保留在最后（会改动稿件） |
| `find_pdf` | 为没有 PDF 的文献查找开放获取的全文（arXiv、OpenAlex 和 Europe PMC 列出的开放获取文件、部分出版商的开放获取文章），下载后附到原条目并读出文字；取回的文件是论文的补充材料（开头几页只有附图、附表）时不保存，接着试下一个地址；`--paper-id` 只处理一篇，`--limit` 一次最多几篇，`--look-only` 只列出候选地址不下载。不绕过付费墙或登录；会把 DOI 或 PMID 发给这些服务（会改动文献库） |
| `compress_pdf` | 压缩文献库里过大的 PDF：长边超过 2400 像素的图片缩到 2400 像素，照片存为 JPEG，线条图保持无损，文字、页面和标注不变，并核对每页文字与原来一致；至少小一成才替换，附件 ID 不变。`--resource-id` 只压缩一个附件，`--paper-id` 压缩一篇文献的所有 PDF。结果里 `outcome` 是 `compressed`、`not_worth` 或 `failed`，`original` 是移到 `removed/` 的原文件。带密码或权限保护的 PDF 不处理（会改动文献库） |
| `ocr_pdf` | 文字识别（OCR）：为读不出文字的 PDF（扫描件、字体没有文字编码的文件，`list_papers --fulltext textless`）读出页面上的文字，按页保存，之后 `read_fulltext`、`search_fulltext`、`find_sentences` 都用得上。引擎按桌面「设置 › AI › 任务 › 文字识别」（`--engine` 指定一个）：DeepSeek OCR 把整个文件上传到 DeepSeek，每个文件最多 1000 页、100 MB，按页计费，Key 取「设置」里的或环境变量 `DEEPSEEK_API_KEY`；系统文字识别（`system`，macOS 和 Windows 自带）在本机读，不上传、不计费，没有 DeepSeek 的 Key 时用的就是它；看图模型（`model`）只能在桌面应用里用。`--resource-id` 只读一个附件，`--paper-id` 读一篇文献的 PDF，都不给时处理文献库里所有读不出文字的 PDF，一次最多 `--limit` 个（默认 10，最多 50），`remaining` 是还剩几个。每个文件的 `outcome` 是 `read`（`pages`、`pagesWithText`，`cutPages` 是内容太多没读完的页）、`no_text`、`failed`（`error` 是原因），按名指定时还有 `has_text` 和 `unreadable`（设了密码等）；连续 3 个失败就停下。已有文字的文件不动；例外是按名指定的文件识别过、却有页面没读出文字时，只把这些页再送去读一次（只上传、只计这几页），读出的放回原处，结果多 `retriedPages`（送去几页）和 `filledPages`（读出几页）。 |
| `import_url` | 按网址添加一篇文献（`--url https://…`）：文献在出版商网站上的页面，或 PDF 本身的地址。网址只用本机的网络请求一次（校园网能下载的就能取到）；网页上的 `citation_doi`、`citation_pmid` 等标签给出编号，按编号查询信息后添加（已有的不重复），再下载网页标出的 PDF（`citation_pdf_url`），拿不到时找开放获取的版本（同 `find_pdf`）。网页打不开但网址里写着 DOI 时按这个 DOI 添加；PDF 地址按拖入的 PDF 处理。结果里 `outcome` 是 `added`、`attached`、`held`、`in_trash`、`not_recognised` 或 `failed`，`pdf` 是 `saved`、`had` 或 `none`（`pdfReason` 说明原因）。一个网址最多花两分钟（查询信息和找开放获取的版本都算在内），到时已经添加的文献保留，原因里会说「花的时间太长」；缺的 PDF 可以再用 `find_pdf` 找。不登录、不带 cookie、不冒充浏览器，除 PDF 地址外不跟随网页上的链接（会改动文献库） |

全文检索第一次用到某个 PDF 时会提取它的文字并缓存到库里，同时按标题把它分成导言、方法、结果、讨论并切成句子，之后即时返回。

代理用的是应用「设置 › 网络」里的同一个设置。「文献数据库」里的联系邮箱和 NCBI API Key 也一样：`wisp` 的检索和元数据查询带着它们去问 PubMed、Crossref 和 Europe PMC；没有窗口的机器上可以把 Key 放在环境变量 `NCBI_API_KEY`，或者在 `settings.json` 里写 `"contactEmail"` 和 `"ncbiApiKey"`。

## 小组的服务器

| 命令 | 用途 |
|---|---|
| `wisp serve` | 把一个文献库作为小组的服务器：`--library` 指定文献库（只有一个时可省略），`--bind` 监听的地址，默认 `127.0.0.1:4877`，给组里其他电脑用时写 `0.0.0.0:4877`。每个请求在标准错误里记一行（方法、路径、状态），不记令牌。Ctrl+C 停止 |
| `wisp serve-token` | 发令牌：`--name` 给谁，`--role` 是 `owner`、`writer`（默认）或 `reader`；令牌只打印这一次。`--revoke 名字` 收回 |
| `wisp connect` | 把这里的一个文献库连到服务器：`--url`、`--token`（或环境变量 `WISP_SERVER_TOKEN`），`--library` 可省略；令牌存进 `settings.json` |
| `wisp sync-server` | 和服务器同步一次，返回发出、收到、等待的记录数和正在写的人；`theirs` 是收到的里面不是你的改动（别人的，以及文献库开始记录之前就有的内容；你自己的字被别人采纳后回来的不算），`role` 是你在服务器上的角色，只读时 `kept` 是留在本机没发出的改动数，`note` 说明它们不会发给小组 |

服务器先读请求头、凭令牌认人，再决定读不读请求体：没有令牌或令牌不对的请求，请求体一个字节也不读；只读成员只能发很小的请求（说自己在写哪一节），能写的成员一次推送、一个文件各最多 512 MB。还没认出令牌的连接最多 64 个，满了就让最早的那个让位；认出令牌的请求最多同时答 32 个，多出来的会收到「服务器正忙」，没有令牌的连接再多也挤不掉成员。请求头要在 5 秒内到齐，每次读写最多等 30 秒，太慢的请求不再等。「谁在写哪一节」以各人的令牌为准：一个令牌只能说自己的位置，显示的名字和颜色是服务器记着的那位成员的，从没写过东西的令牌（只读成员）显示发令牌时 `--name` 给的名字。经反向代理（如 nginx）对外时，这些只管到代理为止：nginx 默认先收下整个请求体再转交（没有令牌的请求体也照收），默认请求体上限只有 1 MB（推送和上传文件会被它先拒掉），所以要设 `client_max_body_size 512m`，最好再设 `proxy_request_buffering off`，让它边收边转交、不先攒下整个请求体；「不读没有令牌的请求体」只对直接连到 `wisp serve` 的请求成立。

## MCP

把 `wisp mcp` 配置给 AI 客户端，它就能通过 MCP（标准输入输出）使用同一组工具；`wisp mcp --read-only` 不提供会改动文献库的工具。提建议的两个工具 `suggest_screening` 和 `suggest_field` 也在其中：建议虽然不改变收录判断和词条，却要写进文献库，只读时同样不提供。配置如下：

```json
{
  "mcpServers": {
    "wisp-study": { "command": "/path/to/wisp", "args": ["mcp"] }
  }
}
```

### 由窗口启动的 MCP 服务

`wisp mcp` 由客户端自己拉起，不需要开着窗口。也可以让 Wisp Study 来提供：在「设置 › 通用 › MCP 服务」点「启动」，再点「复制配置」，粘贴到客户端的 MCP 配置里；打开「随 Wisp Study 启动」，以后打开应用时自动启动。客户端只需要一个地址和一个令牌，不用填 `wisp` 的路径：

```json
{
  "mcpServers": {
    "wisp-study": {
      "type": "http",
      "url": "http://127.0.0.1:4878/mcp",
      "headers": { "Authorization": "Bearer 复制配置里的令牌" }
    }
  }
}
```

Claude Code 也可以用一条命令加上：

```sh
claude mcp add --transport http wisp-study http://127.0.0.1:4878/mcp --header "Authorization: Bearer 复制配置里的令牌"
```

- 工具和 `wisp mcp` 相同，包括会改动文献库的；要只读的，用 `wisp mcp --read-only`。写入同样记在客户端的名下（「MCP · 客户端名」），你在窗口里写的仍是你的。
- 只在本机的 127.0.0.1 上监听，别的电脑连不上；没有令牌的请求和网页发来的请求都不回答。令牌第一次启动时生成，和 API Key 一样明文存在 `settings.json`（`mcpToken`），以后不变；想换一个，退出应用，删掉这一项再启动，然后重新复制配置。
- 默认端口 4878，被占用时在同一处换一个，停止后再启动生效，客户端里的配置也要跟着换。
- 应用退出，服务就停止；关闭窗口后留在后台时照常提供。停止时正在执行的调用会执行完。
- 传输方式是 Streamable HTTP：一次请求一个 JSON 应答，没有事件流（GET 返回 405），不收分块传送的请求体。

### 接着窗口里的讨论

在 Wisp Study 里和助手谈到一半，想换到另一个程序里接着做（跑一段分析、看配套代码），把 `wisp mcp`（或者窗口启动的 MCP 服务）配置给那个程序，然后直接对它说「接着 Study 里刚才那段讨论」就行，不用在 Wisp Study 里导出什么。它自己取：

1. `list_libraries`：`openLibrary`、`openPaper`、`openConversation` 是窗口正开着的文献库、文献和对话。
2. `read_conversation`：用这两个 ID 读那次对话。`openConversation` 为 null（已经从对话切到了 PDF 或别的页面），或者要的不是正开着的那次时，先用 `list_note_sources` 列出一篇文献（`--paper-id` 填 `openPaper`）或文献库的对话和问题，最近的在最前。
3. 按对话里的出处（文献 ID、页码、原句）用 `get_paper`、`read_fulltext`、`list_figures` 去读原文。

```sh
wisp list_libraries
wisp read_conversation -l L-实际ID C-实际ID
wisp read_conversation -l L-实际ID C-实际ID --questions '[1,2]'
```

`messages` 按说的先后给出问题（`user`）、回答（`assistant`）和助手当时的工具调用（`tool`，只是一行记录，不会重新执行），`question` 是第几个问题，和 `list_note_sources` 的序号相同。回答里的出处逐条列在 `citations`：`paperId`、`page`（没写页码时没有这一项）、原句 `quote`、附件 `file`（`S1`）和它的 `resourceId`；`sources` 是标签（`P3`）对应的文献。对话太长时给出最近的几个问题，其余的序号列在 `omitted`，填进 `--questions` 就能接着读。

- 图片存在数据库里，没有文件路径：`images` 只给出 ID、类型和大小，要图片本身用 `export_note`（它会写文件）。随问题附上的文件在 `files` 里，`inLibrary` 为 true 时 `path` 相对文献库文件夹，别的是原来的路径；都不复制。
- 不返回发给模型的提示词，也没有工具结果的全文：对话里只保存了每次调用的一行说明和一句结果。
- 首页上还没有建成文献库的对话不在 `openConversation` 里。「设置 › 通用 › 启动」的「回到上次的界面」关着时，三个 `open…` 都是 null。
- `wisp mcp --read-only` 里也有这个工具。窗口里的助手没有它。

## 定时同步

不开窗口时，可以让系统的计划任务（cron、launchd、Windows 任务计划程序）定期执行 `wisp sync_searches`，它只运行已经到期的检索式，并且只处理「自动更新」开着的文献库；开关关着时这条命令什么都不做，要用 `--force`。
