# vendor 补丁

`vendor/gpui` 是 crates.io 的 gpui 0.2.2，`vendor/taffy` 是 taffy 0.9.0，`vendor/xattr` 是 xattr 0.2.3，`vendor/lopdf` 是 lopdf 0.36.0，`vendor/hayro-interpret` 是 hayro-interpret 0.9.0，都打了本地补丁。项目通过 `Cargo.toml` 的 `[patch.crates-io]` 使用这些目录。多数补丁处带 `quiet.md:` 注释，但不是每一处都有；完整列表以下表和 diff 为准。

和上游对比：

```sh
R=$(echo ~/.cargo/registry/src/index.crates.io-*)
diff -ru $R/gpui-0.2.2/src vendor/gpui/src
diff -ru $R/taffy-0.9.0/src vendor/taffy/src
diff -ru $R/xattr-0.2.3/src vendor/xattr/src
diff -ru $R/lopdf-0.36.0/src vendor/lopdf/src
diff -ru $R/hayro-interpret-0.9.0/src vendor/hayro-interpret/src
```

升级上游时，按下表逐条重新打补丁，并在补丁处保留注释。

## GPUI 0.2.2

- `platform/windows/events.rs`: `VK_PROCESSKEY` 始终交给 IME，不在组合结束后重新派发成编辑快捷键，避免小狼毫退格、回车被处理两次。

| # | 文件 | 改动 | 用途 |
|---|---|---|---|
| 1 | `platform/mac/text_system.rs` | 光栅化时显式打开字体平滑（`set_allows_font_smoothing(true)`、`set_should_smooth_fonts(true)`） | 与原生 AppKit / Catalyst 文字一致（笔画墨量 5.73 vs 5.74 / 像素宽）；关闭时少约 15% |
| 2 | `platform/mac/text_system.rs` | 字形边界改用和光栅化相同字号的 CTFont 来量 | 系统字体会随字号切换光学尺寸（SF Text → SF Display），原来大标题字形左侧会被切掉一条 |
| 3 | `platform/mac/text_system.rs` | 名字以 `KaTeX_` 开头的字体，即使没有 `m` 字形也允许加载 | KaTeX 的符号字体（Size1–4、AMS、Caligraphic、Script）没有小写字母，原来会被拒绝加载 |
| 4 | `text_system/line_wrapper.rs`、`line_layout.rs` | 中文避头尾：`is_no_break_before`（闭合标点不在行首）、`is_no_break_after`（开标点不在行尾），两处换行算法都使用 | 正文、搜索摘要的中文换行符合中文避头尾规则 |
| 5 | `text_system/line.rs` | `paint_rows` / `paint_background_rows`：按显式给出的每行顶部位置绘制 | 行内含公式或按钮时各行高度不同 |
| 6 | `style.rs`、`styled.rs`、`taffy.rs` | `grid_col_widths(Vec<f32>)`：以像素给出网格列宽，覆盖 `grid_cols`；`repeat` 的字面量补上类型 | 表格列宽 |
| 7 | `elements/list.rs` | `ListState::estimated_scroll_metrics` / `scroll_to_estimated_offset`：未量过的行按平均行高估算 | 长文档的滚动条和拖动滚动条 |
| 8 | `platform.rs`、`platform/mac/platform.rs` | `PathPromptOptions.extensions`：限制 NSOpenPanel 可选的文件类型 | 导入对话框只列出 Markdown / 文本和 .xml 文件 |
| 9 | `platform/mac/window.rs` | `mouseDownCanMoveWindow` 返回 NO，新增 `start_window_move`（延后执行 `performWindowDragWithEvent`） | 透明标题栏不再自己拖动窗口，也不再盖住应用按钮；应用自己标出可拖动区域 |
| 10 | `platform/mac/metal_renderer.rs`、`window.rs`、`platform.rs` | `render_to_bgra` / `Window::render_offscreen`：把场景渲染到离屏纹理再读回，场景大到缓冲区放不下时加倍重画；`Window::needs_draw` | 脚本截图和录屏，窗口被遮挡或锁屏时也能用（devtools） |
| 11 | `window.rs` | `DispatchEventResult` 改为 `pub`（`Window::dispatch_event` 的返回类型） | devtools 回放事件时调用 `dispatch_event` |
| 12 | `platform/mac/text_system.rs` | 合成斜体：要斜体而字体没有斜体字面时（含 CoreText 回退到的字体），换成一个「倾斜孪生」FontId，光栅化时错切 14°（WebKit 的合成倾斜角），字形边界相应加宽 | 中文斜体像浏览器一样倾斜；原来苹方没有斜体，中文斜体显示为正体 |
| 13 | `text_system/line.rs` | 文字与背景装饰的场景排序边界包含居中、右对齐后的字形位置及超宽文字 | 图片描述不再穿透浮动工具栏，避免工具栏看起来透明 |
| 14 | `platform/mac/text_system.rs`、`platform/mac.rs`、`platform.rs` | `font_ids_by_postscript_name` 一个名字对应多个 FontId，CoreText 回退来的字体按字形数挑出同一份字体；新增 `check_fallback_glyphs` 供测试调用（`editor::text::tests`） | 系统回退用的苹方（PingFangUI.ttc）和下载的 PingFang.ttc 都叫 `PingFangSC-Regular`，字形表不同；原来按名字查到另一份，编辑器里的中文画成错字 |
| 15 | `platform/windows/directx_renderer.rs` | 调试构建编译着色器时，路径按宽字符串传给 `D3DCompileFromFile`（原来 `to_str().unwrap()`） | 仓库放在含中文等非 ASCII 字符的目录下也能跑调试构建 |
| 16 | `platform/windows/clipboard.rs` | 读剪贴板时文字、图片、复制的文件一起读（原来只取第一个认得的格式）；支持 `image/png` 等 MIME 格式、位图（`CF_DIBV5` 与 `CF_DIB`，修正 `BI_BITFIELDS` 偏移并转成 PNG），跳过空缓冲；复制的图片文件（含 TIFF）读成图片，其他文件的路径按行分开（原来连成一串） | 截图工具和浏览器放进剪贴板的图片能粘贴，不再贴出截图文件的路径；从资源管理器复制的图片能粘贴 |
| 17 | `elements/div.rs` | `paint_scroll_listener`：只在一个方向上可滚动的容器，只接收偏向这个方向的滚动（横向量大于竖向量才横滚，反之才竖滚）。原来竖向滚轮在只能横滚的容器上会被转成横滚，触控板竖滑带的少量横向分量也会照单全收；原有的方向锁只在两个方向都有量时才生效，单向容器另一方向恒为 0，所以从不触发 | 竖着滚动经过宽表格时，表格不再跟着左右滑动；在表格上横向滑动仍然能横滚 |
| 18 | `platform/linux/wayland/client.rs`、`platform/linux/x11/client.rs` | 外观变化时先复制窗口句柄，释放 client 的 RefCell 借用后再触发窗口回调 | 避免回调重新访问平台、更新菜单时触发重复借用 panic |
| 19 | `platform/mac/metal_renderer.rs`、`platform/windows/directx_renderer.rs` | 画路径用的两张整窗纹理（中间纹理和 4× MSAA 纹理）改为某一帧有路径时才创建，后续无路径帧距最后使用超过 1 秒时释放；窗口尺寸变化时丢掉，下次用到再按新尺寸建。Apple GPU 上 MSAA 纹理用 `Memoryless`（采样只在片上 tile 内存里，渲染过程里清空、只存 resolve 结果） | 原来每个窗口常驻这两张纹理，2560×1600 时约 80MB；路径只用于连续圆角、进度波浪和提示箭头，编辑器里平时一条都不画。抗锯齿不变 |
| 20 | `elements/img.rs`、`elements/image_cache.rs` | 图片缓存增加不触发加载的 `peek`；显式尺寸图片可选择延迟到可见区域绘制时才解码 | 卡片裁剪范围之外的图片不再预先解码；原始像素、尺寸和动图播放保持不变 |
| 21 | `platform/mac/metal_atlas.rs` | 删除图片时立即移除 tile 索引，再递减所属纹理的引用计数 | 避免共享纹理仍被使用时残留旧索引，导致重复删除或复用失效 tile |
| 22 | `platform/mac/platform.rs` | 读取剪贴板时同时保留文字和图片，优先直接位图格式（PNG 等），其次从 `public.file-url` 读取在访达或聊天工具里复制的图片文件（含多张），无文件时再回退到 SVG/TIFF，跳过空图片数据 | 截图工具同时提供文字和图片时正文可取图片，访达复制的图片文件直接按图片粘贴且不会误取文件图标，文本输入框仍可读取文字 |
| 23 | `elements/text.rs` | 量文字的缓存多记一项「截到多宽」，宽度变了就重新量；每次量都从完整的 runs 开始（截断会把 runs 改短）。原来不换行的文字第一次按不限宽量过后尺寸一直沿用 | `truncate()` 的文字原来从不出省略号，由外层裁掉半个字；现在截在整字上并带「…」，列宽拖动时跟着重截 |
| 24 | `platform/mac/events.rs`、`platform/mac/window.rs` | 视图接收 `magnifyWithEvent:`，触控板双指捏合（`NSEventTypeMagnify`）转成按住 Ctrl 的滚轮事件：每放大 e 倍滚 240 px，即 `dy = 240 · ln(1 + magnification)` | PDF 里双指捏合缩放。浏览器和 Windows（精确式触摸板）也是这样把捏合交给应用的，所以应用里只有「Ctrl + 滚轮」一条缩放路径 |
| 25 | `platform/mac/platform.rs` | 打开面板 `setCanResolveUbiquitousConflicts: NO`：不让面板处理所选文件的 iCloud 冲突版本 | 选中有未解决 iCloud 冲突的文件（如 iCloud 目录里的 `zotero.sqlite`）并确认时，面板进程 `openAndSavePanelService` 在 `_resolveUbiquitousConflictsForURLs:` 里无限递归、栈溢出崩溃，选择结果回不来（#177）。应用只读取文件的当前版本，不需要面板代为解决冲突 |
| 26 | `elements/div.rs`、`elements/text.rs` | 悬停说明：按下鼠标时，还在等待出现（500 ms 内）的说明一并取消，原来只收起已经显示的；到时间要显示时，按元素最近一次绘制的状态来（`TooltipSource`：当时的 hitbox 和生成说明的闭包），hitbox 已不在指针下（被新开的菜单盖住、元素不在了）就不显示。原来用的是开始等待那一帧的闭包和元素的矩形 | 右键一行文献、点「版面」后，说明晚半秒冒出来盖住菜单的头一两项；点「留在旁边」后冒出来的还是点之前那句「留住这篇…」 |
| 27 | `interactive.rs`、`elements/div.rs` | `MouseClickEvent` 增加 `bounds`（被点元素的矩形，键盘点击原来就有），`ClickEvent::bounds()` 两种点击都能取 | 按钮点开的菜单开在按钮下面（`Workspace::on_menu`、`app::menu_place`），不压在按钮和指针上 |
| 28 | `elements/text.rs`、`text_system/line_wrapper.rs` | 单行截断的文字排完版后如果仍比给的宽度宽，就在省略号前再去掉一个字重排，直到放得下（最多 24 次）；`update_runs_after_truncation` 改为 crate 内可见 | `truncate_line` 按逐字宽度相加来估算截断位置，中英混排的长行估得偏短（一行 600 px 少算约 30 px），文字连同省略号伸出列外，被外层裁掉半个字 |
| 29 | `text_system/line.rs` | `paint_line`：下划线或删除线正好在换行处结束时（下一行的第一个字已不带它），不再在新一行行首左边补画半个字宽的一小截 | 划线的字在行尾结束时，下一行行首左边多出一小截线，伸到文字块外面（润色、只带改动和「助手改了这一段」便签里划掉的原文） |
| 30 | `platform/windows/events.rs` | `handle_hit_test_msg`：应用标成拖动区（`WindowControlArea::Drag`）的地方不再立刻回 `HTCAPTION`，先让边框的判断过一遍（顶边 `SM_CYFRAME` 以内回 `HTTOP`），都不是才回 `HTCAPTION`；最小化、最大化、关闭三个按钮仍然立刻回 | Windows 上自绘标题栏的窗口顶边可以拖着改大小。原来标题条一直铺到窗口顶边，顶边那几像素也被当成标题栏，左、右、下三边能拉，唯独上边不行（#446） |
| 31 | `elements/div.rs` | `ScrollHandle::bottom_wanted`：`scroll_to_bottom` 设的标记还在等下一次布局时返回 true | 写作的长页面和对话只画视野里的行（`src/rows.rs`）：`scroll_to_bottom` 要到布局时才改偏移，建元素时据此按要去的底部决定画哪些行，不按要离开的位置 |
| 32 | `window.rs` | `Window::play_frame`：做一次显示器的一帧要做的事（等下一帧的回调先跑，有东西要画就画一帧），返回画了没有 | 脚本窗口不在屏幕上，显示器不向它要帧；调试步骤 `display:` 每秒六十次替它要，数出说明文字流出、转圈的标记各要了多少帧（`docs/dev/debugging.md`） |
| 33 | `platform.rs`、`platform/mac/platform.rs`、`platform/windows/platform.rs`、`platform/linux/platform.rs` | `PathPromptOptions.directory`：「打开」对话框从给定的文件夹开始（macOS `setDirectoryURL`，Windows `IFileOpenDialog::SetFolder`，Linux 门户的 `current_folder`）；不给或文件夹已不在时，仍由系统决定 | 每类选择（Zotero 数据库、导入、附件……）回到上次选的地方（`src/places.rs`，#459）；原来只有「保存」对话框能指定起始文件夹 |
| 34 | `elements/div.rs` | `Div::prepaint`：先把容器自己的矩形告诉 `ScrollHandle`，再执行 `scroll_to_item` / `scroll_to_top_of_item` 要去的那一项。原来这个矩形在随后的 `Interactivity::prepaint` 里才写入，句柄第一次参与布局时还是零，要去的项就按「容器在窗口左上角」来算，滚过了头（多滚出容器顶边到窗口顶的距离） | 搜索找到的对话打开时停在说到那句话的那一轮（`Chat::goto`，`src/chat_run.rs` 的 `chat_goto`，#480）：对话换了一个新的滚动句柄，第一帧就要把那一行放到顶上 |
| 35 | `platform.rs`、`app.rs`、`platform/mac/platform.rs`、`platform/windows/clipboard.rs`、`platform/windows/platform.rs` | 新增 `Platform::read_html_from_clipboard` / `App::read_html_from_clipboard`：读剪贴板里的 HTML（macOS 的 `public.html`，Windows 的 `HTML Format`，按它开头写明的字节位置取出复制的那一段）；别的平台返回 `None` | 从 Word 复制的文字带着格式（上标、斜体、颜色）粘贴进稿件，而不是只拿到纯文字 |
| 36 | `interactive.rs` | `ExternalPaths::new` | 脚本驱动的调试窗口能模拟从系统拖进文件（`src/dev.rs` 的 `filedrag:`） |
| 37 | `platform/windows/util.rs` | `load_cursor`：`OpenHand`、`ClosedHand` 用系统的四向箭头（`IDC_SIZEALL`），原来落到普通箭头 | Windows 没有张开和握住的手；能拖的地方、正在拖的时候指针要说出来（拖动换位、浮动的对话、放大后的图、手形工具） |


## taffy 0.9.0

| 文件 | 改动 | 用途 |
|---|---|---|
| `compute/grid/track_sizing.rs` | 「超出限制」阶段只对受影响的轨道分配空间，增长上限只看 `fit-content()` 参数。这是从 taffy 0.13 移植的修复 | 跨多个 auto 行的合并单元格在 min-content 约束下原来不会撑高这些行 |

## xattr 0.2.3

| 文件 | 改动 | 用途 |
|---|---|---|
| `src/sys/mod.rs` | Linux/Android 下 `ENOATTR` 映射为 `::libc::ENODATA` | 解决现代 libc crate 在 Linux GNU 下没有 `ENOATTR` 常量导致的编译错误 |

## lopdf 0.36.0

| 文件 | 改动 | 用途 |
|---|---|---|
| `src/parser/mod.rs` | `indirect_object`：从对象所在的位置新建一个 `ParserInput`，不再从整个文件的那一个 `take_from(offset)` | `nom_locate` 每取一段都要数这一段之前有多少行，于是每读一个对象就从文件开头数一遍，而这里没有地方用到行号。带标签的 49 MB 论文（10.7 万个对象）读一遍要四十多秒，「压缩 PDF」读两遍，共 94 秒；改后约 2 秒，写出的字节不变 |
| `Cargo.toml` | 去掉示例、测试、基准和它们的依赖（文件没有放进仓库）；`[lints.rust]` 关掉上游代码自己的三种警告 | 仓库里的 crate 会显示警告，从 crates.io 来的不会 |

## hayro-interpret 0.9.0

| 文件 | 改动 | 用途 |
|---|---|---|
| `src/interpret/mod.rs` | `interpret_annotation`：`/Subtype /Highlight` 的批注外观放进一个 `Multiply` 透明组里画，不管外观流自己怎么写 | Zotero 等程序写的高亮外观是一块不透明的颜色，混合交给阅读器去做（Acrobat、Zotero 都按正片叠底画）；照原样画会盖住下面的字（#521）。别的批注照旧 |
| `Cargo.toml` | 去掉两个示例和 `image` 开发依赖 | 示例的文件没有放进仓库，留着会找不到 |

## 删掉的上游文件

`lopdf` 只留 `src`、`Cargo.toml`、`LICENSE` 和 `README.md`（`src/lib.rs` 把它当文档收进去）；`assets`（7 MB）、示例、测试和基准没有放进来。

`hayro-interpret` 只留 `src`、`assets`（`include_bytes!` 用到的 ICC 文件）、`Cargo.toml`、两份许可证和 `README.md`；`examples`、`CHANGELOG.md` 和 `Cargo.lock` 没有放进来。

`gpui/examples/image/black-cat-typing.gif`（4.3 MB）只在 `examples/gif_viewer.rs` 和 `examples/opacity.rs` 里用到，这两个示例不参与本项目的构建；为了减小仓库体积删掉了。
