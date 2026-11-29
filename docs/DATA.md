# 数据与隐私

## 数据在哪里

| 内容 | 位置 |
|---|---|
| 文献库 | `文档/WispStudy/<文献库 ID>/`，内含 `library.json`、`wisp-paper.sqlite`、`papers/`，用到时还有 `figures/`（图片库）和 `manuscripts/`（导入的 Word 稿件） |
| 文献的书目信息（题目、作者、期刊、卷、期、页码、年份、DOI、PMID、摘要）、标签、笔记和各项状态 | 文献库的 `wisp-paper.sqlite` 中 `papers` 表；卷、期、页码是后来加的列，旧版本打开这个库时不读也不改它们 |
| 历史对话（问题、回答、随问题发出的图片） | 各文献库的 `wisp-paper.sqlite` 里，随文献库文件夹一起走；在「历史」里删除一条对话是真的删除 |
| Notion 笔记保存记录 | 各文献库的 `wisp-paper.sqlite` 中 `note_saves` 表，保存父页面、笔记页面 ID、草稿指纹及写入状态；不保存另一份笔记正文或令牌 |
| PDF 标注（下划线、高亮、原文、页码、坐标、笔记） | 文献库的 `wisp-paper.sqlite` 中 `pdf_annotations` 表；原 PDF 不改写，备份时需连同数据库一起保存；删除标注或移除其附件会删除对应标注记录 |
| 自己添加的引用样式（CSL，Zotero 用的 `.csl` 文件） | `文档/WispStudy/styles/`；被同名文件替换掉的旧内容留在 `styles/removed/` |
| 被移除的文献库、附件、图片 | 同目录下的 `removed/`（只移动，不删除；「换成另一个文件…」换下来的附件也在这里）；已移除的文献库可以在「设置 › 存储空间」里恢复或彻底删除。会直接从磁盘删除文件的操作只有从回收站「彻底删除」/「清空回收站」，以及在存储空间里「彻底删除」已移除的文献库 |
| 筛选的每一轮（目标、开始时间、当时各状态的篇数） | 文献库的 `wisp-paper.sqlite` 中 `screening_rounds` 表 |
| 筛选记录（筛选页上的每次确认、每一轮逐篇、每次在队列里的手动判断：每篇判断前后的收录状态） | 文献库的 `wisp-paper.sqlite` 中 `screening_writes` 和 `screening_write_papers` 表；撤销一次只改记录和收录状态，彻底删除文献时它在记录里的行一起删除 |
| 归入别的文献的文件 | 文件本身不动，只是改记在所属的文章名下；数据库表 `filed_files` 记着它原来属于哪一条（那一条在回收站里），从回收站恢复时文件回去 |
| 压缩前的 PDF | 文献库文件夹里的 `removed/`，名字是附件 ID（压缩过不止一次时加 `-1`、`-2`）；数据库表 `former_files` 记着它的 SHA-256，再导入原文件时认得是哪篇文献 |
| 撤销一次导入时移出的文献记录 | 文献库文件夹里的 `removed/undone-import-<批次号>.bib`（BibTeX，可以再导入）；处理过的文献不移出 |
| 署名：谁改了稿件的什么（题目、大纲、每段文字、批注，改前和改后的内容、时间、哪台电脑、助手写的还写明模型） | 文献库的 `wisp-paper.sqlite` 中 `changes` 表（改动记录），`members` 表（在这个文献库里写过的人：编号、名字、颜色），`section_blocks` 表（每节现在的各段与记录里的段落编号），`change_queue` 表（刚写下、还没整理成按段记录的改动，读记录前整理）；旧版本打开时不认识这几张表，照常使用，只是它的改动不记 |
| 收回稿件往返包时对方的改动建议 | 文献库的 `wisp-paper.sqlite` 中 `manuscript_comments` 表，`origin` 为 `member`，`member`、`proposal`、`blocks` 三列记着是谁的、哪种改动、带来的段落编号；采纳的段落算谁写的，先记在 `change_credits` 表里，整理改动记录时用掉 |
| 共享文件夹的连接（它在这台电脑上的路径）、各设备的记录已同步到哪里、别处同一篇文献在这里对应的编号 | 文献库的 `wisp-paper.sqlite` 中 `share_link`、`share_sent`、`share_aliases` 表；每篇文献上次记录下的共享部分在 `paper_views` 表 |
| 设置 | 系统配置目录下的 `WispStudy/settings.json`；其中 `member`、`memberColor`、`device` 是你作为署名人的编号和颜色、这台电脑的编号，第一次启动时生成 |
| 上次的界面（打开的文献库、页面、选中的文献） | `settings.json` 旁边的 `session.json`；在「设置 › 通用 › 启动」关闭后即删除 |

数据目录可以在「设置 › 通用」里更改。环境变量 `WISP_STUDY_HOME` 可把数据和设置一起指到别处（测试用）。

本应用原名 Wisp Paper。从旧版升级时，如果只有旧的 `文档/WispPaper` 或配置目录下的 `WispPaper/settings.json`，新版直接在原处继续使用，不移动也不复制；数据库文件名 `wisp-paper.sqlite` 保持不变。旧版导出的 `.wisppaper` 文件照样可以导入。

附件在数据库里记的是相对于文献库文件夹的路径，所以整个文件夹可以拷到别处继续用。

共享文件夹里是：`wisp-share.json`（共享的编号、名字、格式版本），`devices/<设备编号>/device.json`（这台设备是谁在用：署名编号、名字、颜色），`devices/<设备编号>/*.jsonl`（这台设备写出的改动记录，一行一条，写完就不再改），`files/<SHA-256>.<扩展名>`（PDF 等附件和图片库的图片，各存一份）。没有数据库、设置、API Key、对话、阅读位置、筛选结论和 PDF 上的标注。

稿件往返包（`.wispms`）也是 gzip 压缩的 tar 包：最前面是 `wispms.json`（格式版本、导出它的版本、稿件 ID 和题目、谁导出的、导出时间、文献、文件和改动记录的数量），其后的 `package.json` 是稿件现在的样子（各节的文字和每段的编号）、批注（不含别人发来、还在等你决定的建议）、所引文献的书目信息和引用键、成员（编号、名字、颜色）和这份稿件的全部改动记录（谁、哪台电脑、何时、改前改后）；选了带 PDF 时，`files/<SHA-256>.pdf` 是所引文献的全文。包里没有设置、API Key、对话、阅读位置、笔记和 PDF 上的标注，也没有文献库里其他的文献。

导出的 `.wispstudy` 文件是 gzip 压缩的 tar 包：最前面的 `wispstudy.json` 说明来自哪个版本、文献库名称、文献和文件数量，其后的 `library/` 就是文献库文件夹（数据库是导出那一刻的完整副本，`removed/` 不带）。用 `tar xzf` 解开后，`library/` 可以直接放进数据目录。不含 PDF 导出时，`papers/` 不带，数据库副本里也去掉这些附件的记录，以及挂在附件上的全文文字、句子和 PDF 标注；原文献库不受影响。导入不联网，总是新建文献库。

从 Zotero 导入时，只读打开用户选择的本地 `zotero.sqlite`，把文献信息和本地 PDF 复制到当前 Wisp Study 文献库；不会改动 Zotero 记录或移动原附件。这一步不访问网络，也不调用 AI。导入范围和附件限制见 [Zotero 导入教程](ZOTERO.md)。

## 会离开本机的数据

署名的改动记录和成员名单只存在文献库里，和稿件一样不会自己离开本机。共享到文件夹之后，上面所说的共享内容（文献的书目信息、标签、笔记、附件、图片、术语、稿件、批注，以及每一处改动是谁在何时做的）写进那个文件夹，由你选的同步服务（坚果云、OneDrive、iCloud 等）传给能打开那个文件夹的人。导出稿件往返包时，上面说的内容写进你选的文件，由你发给别人：里面有你在设置里的署名名字和颜色、这台电脑的编号，和你对这份稿件每一处改动的时间。

| 操作 | 发出的内容 | 发给谁 |
|---|---|---|
| DOI / PMID 查询 | 编号 | Crossref 和 Europe PMC |
| 试检索、运行检索式（包括自动更新） | 检索式 | 所选的数据库：PubMed、Europe PMC、Crossref 或 arXiv |
| 向导拟检索式 | 文献库的名称、主题和你写的关键词 | 你为提问指定的模型服务 |
| 助手筛选 | 筛选目标和每篇文献的记录、摘要、全文 | 你为批量筛选指定的模型服务 |
| 翻译 | 文献的题目和摘要，以及翻译的要求 | 你为翻译指定的模型服务 |
| 提问 | 问题和随它粘贴的图片、相关文献的记录、笔记、全文页面，以及助手通过工具读取的 PDF 标注和标注笔记 | 你为提问指定的模型服务 |
| 保存到 Notion | 本次草稿的标题、文献元数据、选定笔记／问答和仍在草稿中的提问图片 | 已登录的官方 Notion MCP 及其官方图片上传端点 |
| 检查更新 | 对本项目 `releases/latest` 的一次请求；开着「自动下载更新」时再取这个版本的安装包和 `SHA256SUMS` | GitHub |

检查更新只读取 `releases/latest` 跳转到的版本号，不上传任何内容；可在「设置 › 通用」关闭。开着「自动下载更新」时（macOS 和 Windows，默认开），新版本的安装包在后台下载，与发布页的 SHA-256 校验值核对（macOS 还要求签名与当前应用同属一个开发者），解开后暂存在应用旁边的 `.wisp-study-update` 文件夹里，等你点「重启并更新」才替换当前应用；被替换下来的旧应用在下次启动时清掉。Windows 的安装版和便携版都这样更新。关掉它，新版本只提示，需要自己到发布页下载安装。

## API Key

API Key 以明文保存在 `settings.json`。留空则读取环境变量：预设的服务读它自己的那个（`DEEPSEEK_API_KEY`、`MOONSHOT_API_KEY`、`ZHIPUAI_API_KEY`、`ANTHROPIC_API_KEY`、`OPENAI_API_KEY`、`GEMINI_API_KEY`、`ARK_API_KEY`、`TYPESAFE_API_KEY`），自己填地址的服务按接口读 `ANTHROPIC_API_KEY` 或 `OPENAI_API_KEY`。「设置 › 网络」的代理地址（`proxy`，暂时停用时 `proxyOff` 为 true）、「文献数据库」的联系邮箱和 NCBI API Key 同样以明文保存在这里（`contactEmail`、`ncbiApiKey`）；邮箱只随请求发给 PubMed（NCBI）、Crossref 和 Europe PMC，Key 只发给 NCBI，留空时读 `NCBI_API_KEY`。
