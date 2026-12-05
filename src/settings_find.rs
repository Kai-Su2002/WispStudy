//! 设置's search: a box at the top of its sidebar that finds a setting by a few letters of its name, in either
//! language, or by a word it is known by (代理 finds the proxy, and so does proxy). While something is typed the
//! pages give way to what was found; taking one opens its page (and tab), brings its row into sight and marks it.
//!
//! What can be found is a table (`ROWS`, with the pages, the shortcuts and the tasks of AI added), not read off the
//! pages as they are drawn: a page is drawn only when it is on show. A row is marked by its name: `row`, `group`
//! and the cards of 任务 ask `marked` whether they are the one sought.

use crate::app::{Cmd, Workspace};
use crate::custom::Tab;
use crate::i18n::{t, tc, translate};
use crate::input::{InputEvent, TextInput};
use crate::settings::{AiTab, SettingsPage};
use crate::shortcuts::SHORTCUTS;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wisp_core::settings::{Language, Task};

/// The most found at once: more than the eye takes in, and one more letter narrows them.
const MOST: usize = 40;

/// Where on its page a setting is: the page itself, or one of its tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Within {
    Page,
    Ai(AiTab),
    Custom(Tab),
}

/// A setting that can be found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The name its row shows, as given to `t` (or to `tc` under `context`).
    pub label: &'static str,
    pub context: Option<&'static str>,
    pub page: SettingsPage,
    pub within: Within,
    /// Words it is known by besides its name, in both languages.
    pub words: &'static str,
}

impl Entry {
    /// Its name as the row shows it.
    pub fn shown(&self) -> &'static str {
        match self.context { Some(key) => tc(key, self.label), None => t(self.label) }
    }

    /// Its name in English, whatever the interface's language (as `tc` reads it).
    fn english(&self) -> &'static str {
        if let Some(key) = self.context && translate(Language::En, key) != key { return translate(Language::En, key) }
        translate(Language::En, self.label)
    }

    /// Where it is, as the list of what was found says under its name: the page, and the tab.
    fn place(&self) -> String {
        match self.within {
            Within::Page => self.page.title().to_string(),
            Within::Ai(tab) => format!("AI › {}", tab_title(tab)),
            Within::Custom(tab) => format!("{} › {}", self.page.title(), tab.title()),
        }
    }

    /// The page itself: what is found when its name is typed.
    fn of_page(page: SettingsPage) -> Entry {
        Entry { label: page.key(), context: None, page, within: Within::Page, words: "" }
    }
}

fn tab_title(tab: AiTab) -> &'static str {
    match tab {
        AiTab::Models => tc("ai.models", "模型"),
        AiTab::Tasks => t("任务"),
        AiTab::Commands => t("命令"),
    }
}

const fn on(label: &'static str, page: SettingsPage, words: &'static str) -> Entry {
    Entry { label, context: None, page, within: Within::Page, words }
}

const fn ai(label: &'static str, tab: AiTab, words: &'static str) -> Entry {
    Entry { label, context: None, page: SettingsPage::Ai, within: Within::Ai(tab), words }
}

use SettingsPage::{About, Appearance, Customize, General, Guide, Network, Storage, Writing};

/// The settings that can be found, page by page, each by the name its row shows. A row that is added to a page is
/// added here, or it cannot be found (`every_entry_names_a_row`).
const ROWS: &[Entry] = &[
    on("界面语言", General, "language 语言 中文 英文 English Chinese"),
    on("数据目录", General, "data folder directory 文件夹 路径 位置 path"),
    on("回到上次的界面", General, "restore session 启动 上次 startup"),
    on("关闭窗口后在后台运行", General, "background tray dock 后台 托盘 程序坞"),
    on("本机 MCP 服务", General, "MCP server start 启动 服务 AI 客户端 Claude Code Cursor Codex 智能体 agent token 令牌"),
    on("随 Wisp Study 启动", General, "MCP autostart start with app 自动启动 开机"),
    on("端口", General, "MCP port 端口"),
    on("默认 PDF 阅读器", General, "default pdf reader viewer preview 预览 打开方式 双击 默认应用"),
    on("自动检查更新", General, "update version 更新 版本"),
    on("自动下载更新", General, "update download 更新 下载"),
    Entry { label: "主题", context: Some("appearance.theme"), page: Appearance, within: Within::Page, words: "theme dark light 深色 浅色 夜间 暗色 dark mode 跟随系统" },
    on("文献列表", Appearance, "density compact comfortable 紧凑 舒适 密度 行距"),
    on("期刊分区", Appearance, "journal zone partition 分区 中科院 JCR 新锐"),
    on("收起长摘要和笔记", Appearance, "fold abstract notes 摘要 折叠"),
    on("增强对比度", Appearance, "contrast accessibility 对比度"),
    on("工作动画", Appearance, "animation mascot 动画 像素 小人"),
    on("小人说话", Appearance, "mascot talk 小人 说话"),
    on("西文字体", Appearance, "font typeface 字体 英文"),
    on("中文字体", Appearance, "font typeface 字体 中文"),
    on("界面字号", Appearance, "font size text size 字号 字体大小 放大 缩小"),
    on("正文行距", Appearance, "line spacing reading 行距 阅读"),
    on("段落间距", Appearance, "paragraph spacing 段距 段落"),
    on("正文宽度", Appearance, "text width reading 宽度 版心"),
    on("恢复全部外观设置", Appearance, "reset default 恢复 默认"),
    ai("模型", AiTab::Models, "model provider API Key 密钥 服务 DeepSeek OpenAI Claude Anthropic Gemini Kimi GLM 智谱 添加模型 代理 proxy"),
    ai("默认思考强度", AiTab::Tasks, "thinking effort reasoning 思考 推理"),
    ai("同时阅读的篇数", AiTab::Tasks, "screening workers concurrency parallel 并发 筛选"),
    ai("同时翻译的篇数", AiTab::Tasks, "translation workers concurrency parallel 并发 翻译"),
    ai("提示词", AiTab::Tasks, "translation prompt instructions 翻译 要求 目标语言"),
    ai("网页搜索", AiTab::Tasks, "web search 搜索 Tavily Brave Exa Bing"),
    ai("文字识别", AiTab::Tasks, "OCR scan 扫描 识别"),
    ai("语音输入", AiTab::Tasks, "voice speech ASR microphone 麦克风 语音 听写"),
    ai("朗读的声音", AiTab::Tasks, "read aloud voice TTS 朗读 声音 播客"),
    ai("命令", AiTab::Commands, "slash command 斜杠 自定义命令 /search /cite"),
    on("署名", Writing, "author name 作者 名字 修订"),
    on("署名颜色", Writing, "author colour color 颜色"),
    on("默认写作语言", Writing, "writing language 写作 语言"),
    on("默认译稿语言", Writing, "translation language 译稿 翻译 语言"),
    on("引用样式", Writing, "citation style CSL APA Vancouver 参考文献 格式"),
    on("写作模板", Writing, "template outline 模板 大纲"),
    Entry { label: "MCP", context: None, page: Customize, within: Within::Custom(Tab::Connectors), words: "connector server 服务器 连接器 Notion OAuth" },
    Entry { label: "SKILL", context: None, page: Customize, within: Within::Custom(Tab::Skills), words: "skills 技能 SKILL.md" },
    Entry { label: "execute_code", context: None, page: Customize, within: Within::Custom(Tab::Plugins), words: "plugin 插件 运行代码 代码执行 执行代码 code interpreter python R shell 脚本 script 工具 tool 模板 template" },
    Entry { label: "Python 与 R", context: None, page: Customize, within: Within::Custom(Tab::Plugins), words: "python R Rscript pip CRAN Bioconductor BiocManager mirror 镜像 清华 中科大 阿里云 解释器 interpreter 路径 path conda venv 虚拟环境 install 安装 依赖 dependencies packages 包 library 库 R_LIBS" },
    Entry { label: "Wisp Bridge", context: None, page: Customize, within: Within::Custom(Tab::Plugins), words: "browser extension plugin 插件 扩展 浏览器 userscript Tampermonkey 油猴 机构 校园网 全文 下载" },
    on("代理地址", Network, "proxy VPN 代理 翻墙 network 网络"),
    on("连接测试", Network, "test connection reach 测试 连接"),
    on("联系邮箱", Network, "email contact PubMed Crossref 邮箱"),
    on("文献数据库", Network, "NCBI API key PubMed Europe PMC 数据库"),
    on("已移除的文献库", Storage, "removed restore delete 恢复 删除 回收 移除"),
    on("开始引导", Guide, "tour onboarding getting started 新手 引导 上手 入门"),
    on("图文教程", Guide, "tutorial guide 教程 帮助 help"),
    on("提示新手引导在哪里", Guide, "hint tip bubble 气泡 提示 不再提示"),
    on("项目主页", About, "GitHub project homepage star 主页 开源"),
    on("开源许可", About, "license MIT third party 许可 协议"),
    on("软件更新", About, "update version 更新 版本 升级"),
];

/// Everything that can be found: the pages, the rows of `ROWS`, every shortcut and every task of AI.
pub fn entries() -> Vec<Entry> {
    let pages = SettingsPage::ALL.into_iter().map(Entry::of_page);
    let shortcuts = SHORTCUTS.iter().map(|shortcut| Entry { label: shortcut.label, context: None, page: SettingsPage::Shortcuts, within: Within::Page, words: "shortcut key 快捷键 按键" });
    let tasks = Task::ALL.into_iter().map(|task| Entry { label: task.label(), context: None, page: SettingsPage::Ai, within: Within::Ai(AiTab::Tasks), words: "task model 任务 模型" });
    pages.chain(ROWS.iter().copied()).chain(tasks).chain(shortcuts).collect()
}

/// What holds every word typed, whatever the case and the language: those found by their name first, then those
/// found by a word they are known by or by their page.
pub fn found(query: &str) -> Vec<Entry> {
    let words: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_string).collect();
    if words.is_empty() { return vec![] }
    let holds = |text: &str| { let text = text.to_lowercase(); words.iter().all(|word| text.contains(word.as_str())) };
    let mut by_name = vec![];
    let mut by_word = vec![];
    for entry in entries() {
        let name = format!("{} {}", entry.label, entry.english());
        let page = Entry::of_page(entry.page);
        let around = format!("{name} {} {} {}", entry.words, page.label, page.english());
        if holds(&name) { by_name.push(entry) } else if holds(&around) { by_word.push(entry) }
    }
    by_name.into_iter().chain(by_word).take(MOST).collect()
}

/// The search as 设置 holds it.
pub struct Find {
    pub input: Entity<TextInput>,
    pub found: Vec<Entry>,
    /// The one the arrow keys are on; Enter takes it.
    pub active: usize,
    /// The one taken: its row is marked while its page is on show.
    pub sought: Option<Entry>,
    /// Its row is to be brought into sight, once, when next drawn.
    bring: Rc<Cell<bool>>,
    scroll: ScrollHandle,
}

impl Find {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Workspace>) -> (Find, Subscription) {
        let input = cx.new(|cx| {
            let mut input = TextInput::new(t("搜索设置"), cx);
            // The arrow keys go down the list found, and Esc empties the box before it closes anything.
            input.choosing = true;
            input
        });
        let heard = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| this.find_event(*event, window, cx));
        (Find { input, found: vec![], active: 0, sought: None, bring: Rc::default(), scroll: ScrollHandle::new() }, heard)
    }
}

thread_local! {
    /// The row sought on the page being drawn, with the page's scroll: set by `render_settings` around its pages.
    static MARK: RefCell<Option<(&'static str, ScrollHandle, Rc<Cell<bool>>)>> = const { RefCell::new(None) };
}

/// Said by `render_settings` before it draws a page, and with `None` after: the row it is to mark.
pub(crate) fn marking(mark: Option<(&'static str, ScrollHandle, Rc<Cell<bool>>)>) {
    MARK.with(|cell| *cell.borrow_mut() = mark);
}

/// A row, a card or a caption named `title`, marked when it is the one sought: tinted, and brought into sight on
/// the first frame it is drawn in.
pub(crate) fn marked(element: Div, title: &str) -> Div {
    let Some((scroll, bring)) = MARK.with(|cell| cell.borrow().as_ref().filter(|(sought, ..)| *sought == title).map(|(_, scroll, bring)| (scroll.clone(), bring.clone()))) else { return element };
    let spot = canvas(
        move |bounds, window, _| {
            if !bring.replace(false) { return }
            let frame = scroll.bounds();
            if bounds.top() >= frame.top() && bounds.bottom() <= frame.bottom() { return }
            // Where the row stands in the page, from its top, and the page scrolled so that it stands a little under the frame's top.
            let offset = scroll.offset();
            let top = bounds.top() - frame.top() - offset.y;
            let y = (top - px(48.)).max(px(0.)).min(scroll.max_offset().height);
            scroll.set_offset(point(offset.x, -y));
            window.request_animation_frame();
        },
        |_, _, _, _| {},
    );
    element.relative().bg(Theme::accent_soft()).child(spot.absolute().top_0().left_0().size_full())
}

impl Workspace {
    pub(crate) fn find_event(&mut self, event: InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.settings_view.as_mut() else { return };
        let find = &mut view.find;
        match event {
            InputEvent::Changed => {
                find.found = found(find.input.read(cx).text());
                find.active = 0;
                find.scroll.scroll_to_item(0);
            }
            InputEvent::Up | InputEvent::Down if !find.found.is_empty() => {
                let count = find.found.len();
                find.active = (find.active + if event == InputEvent::Up { count - 1 } else { 1 }) % count;
                find.scroll.scroll_to_item(find.active);
            }
            InputEvent::Submit => {
                if let Some(entry) = find.found.get(find.active).copied() { self.seek_setting(entry, window, cx) }
                return;
            }
            InputEvent::Cancel => {
                if find.input.read(cx).text().is_empty() { window.focus(&self.focus) } else { self.clear_find(cx) }
            }
            _ => {}
        }
        cx.notify();
    }

    /// The box emptied: the pages come back.
    pub(crate) fn clear_find(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.settings_view.as_mut() else { return };
        view.find.input.update(cx, |input, cx| input.set_text("", cx));
        (view.find.found, view.find.active, view.find.sought) = (vec![], 0, None);
        cx.notify();
    }

    /// ⌘F in 设置: to the search box.
    pub(crate) fn focus_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = self.settings_view.as_ref() { view.find.input.read(cx).focus(window) }
        cx.notify();
    }

    /// A setting taken from what was found: its page and tab open, and its row is brought into sight and marked.
    pub(crate) fn seek_setting(&mut self, entry: Entry, window: &mut Window, cx: &mut Context<Self>) {
        match entry.within {
            Within::Page => self.open_settings(entry.page, window, cx),
            Within::Ai(tab) => self.open_ai_tab(tab, window, cx),
            Within::Custom(tab) => self.open_custom_tab(tab, window, cx),
        }
        let Some(view) = self.settings_view.as_mut() else { return };
        if let Some(at) = view.find.found.iter().position(|one| *one == entry) { view.find.active = at }
        // The page itself is the whole of what it is: nothing on it is marked.
        view.find.sought = (entry.within != Within::Page || entry.label != entry.page.key()).then_some(entry);
        view.find.bring.set(true);
        cx.notify();
    }

    /// What `render_settings` gives `marking` for the page on show.
    pub(crate) fn mark_of(&self) -> Option<(&'static str, ScrollHandle, Rc<Cell<bool>>)> {
        let view = self.settings_view.as_ref()?;
        let sought = view.find.sought.filter(|sought| sought.page == view.page && match sought.within { Within::Ai(tab) => view.ai_tab == tab, Within::Custom(tab) => view.custom_tab == tab, Within::Page => true })?;
        Some((sought.shown(), view.scroll.clone(), view.find.bring.clone()))
    }

    /// The top of 设置's sidebar: the search box.
    pub(crate) fn find_box(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(view) = self.settings_view.as_ref() else { return div().into_any_element() };
        let input = &view.find.input;
        let focused = input.focus_handle(cx).is_focused(window);
        let typed = !input.read(cx).text().is_empty();
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .h(text_px(30.))
            .mx(px(2.))
            .mb(px(6.))
            .px(px(8.))
            .rounded(px(7.))
            .bg(Theme::bg_sunken())
            .border_1()
            .border_color(if focused { Theme::accent() } else { Theme::bg_sunken() })
            .child(ui::icon("search", 14., Theme::text_tertiary()))
            .child(div().flex().flex_1().min_w_0().child(input.clone()))
            .when(typed, |d| d.child(ui::ghost_button("settings-find-clear", Some("x"), None).h(text_px(20.)).min_w(px(20.)).on_click(self.on(Cmd::ClearSettingsFind, cx))))
            .into_any_element()
    }

    /// What was found, in place of the pages while something is typed: each under its name, with its page and tab.
    pub(crate) fn find_list(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let view = self.settings_view.as_ref()?;
        if view.find.input.read(cx).text().trim().is_empty() { return None }
        let find = &view.find;
        if find.found.is_empty() { return Some(div().px(px(8.)).py(px(6.)).text_color(Theme::text_tertiary()).child(t("没有找到这项设置")).into_any_element()) }
        let rows = find.found.iter().enumerate().map(|(i, entry)| {
            let (active, taken) = (i == find.active, find.sought == Some(*entry));
            div()
                .id(("settings-found", i))
                .flex()
                .flex_col()
                .w_full()
                .px(px(8.))
                .py(px(5.))
                .rounded(px(7.))
                .cursor_pointer()
                .when(taken, |d| d.bg(Theme::pressed()))
                .when(active && !taken, |d| d.bg(Theme::hover()))
                .hover(|s| s.bg(Theme::hover()))
                .on_click(self.on(Cmd::SeekSetting(*entry), cx))
                .child(div().when(taken, |d| d.font_weight(FontWeight::MEDIUM)).child(ui::one_line(entry.shown())))
                .child(div().text_size(text_px(12.)).line_height(text_px(16.)).text_color(Theme::text_tertiary()).child(entry.place()))
                .into_any_element()
        });
        Some(div().id("settings-found-list").flex().flex_col().gap(px(1.)).flex_1().min_h_0().overflow_y_scroll().track_scroll(&find.scroll).children(rows).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::{ROWS, Within, entries, found};
    use crate::i18n::translate;
    use crate::settings::SettingsPage;
    use wisp_core::settings::Language;

    /// The files the pages of 设置 are drawn by.
    /// And the manifest of the plugin the app brings: its row in 插件 is named by it.
    const PAGES: [&str; 10] = [include_str!("../crates/core/plugins/execute_code/plugin.json"), include_str!("settings.rs"), include_str!("mcp_server.rs"), include_str!("plugins.rs"), include_str!("plugin_runtime.rs"), include_str!("default_reader.rs"), include_str!("cite_styles.rs"), include_str!("custom.rs"), include_str!("templates.rs"), include_str!("tour.rs")];

    #[test]
    fn every_entry_names_a_row() {
        for entry in ROWS {
            let quoted = format!("\"{}\"", entry.label);
            assert!(PAGES.iter().any(|page| page.contains(&quoted)), "no page of 设置 has a row named {}", entry.label);
        }
    }

    #[test]
    fn every_entry_reads_in_english() {
        for entry in entries() {
            let english = match entry.context { Some(key) => translate(Language::En, key), None => translate(Language::En, entry.label) };
            assert!(english != entry.label || entry.label.is_ascii(), "{} has no English", entry.label);
        }
    }

    #[test]
    fn a_setting_is_found_by_its_name_or_a_word_it_is_known_by() {
        let first = |query: &str| found(query).first().map(|entry| entry.label);
        assert_eq!(first("代理"), Some("代理地址"));
        assert_eq!(first("proxy"), Some("代理地址"));
        assert_eq!(first("Proxy URL"), Some("代理地址"));
        assert_eq!(first("深色"), Some("主题"));
        assert_eq!(first("字号"), Some("界面字号"));
        // A page found by its name comes first, and its rows after it.
        let guide = found("新手引导");
        assert_eq!((guide[0].page, guide[0].within), (SettingsPage::Guide, Within::Page));
        assert!(found("zzzz-nothing").is_empty());
        assert!(found("   ").is_empty());
    }
}
