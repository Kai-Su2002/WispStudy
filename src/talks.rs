//! 最近对话 across the shelf: the list on the assistant's page of the home side, and 历史 inside a conversation not
//! yet made a library. It holds the home side's own conversations and, read from their folders, the latest of
//! every library on the shelf, in one order of time; the search over it looks through all of them for what was
//! said (`wisp_core::talks`) and shows the line it found under each row. It is a catalogue (design rule 62): a row
//! is looked at, found and gone to. A library's conversation opens in its library, at the thing said when a search
//! led to it; renaming and removing it stay there, in its own 历史.

use crate::app::{Cmd, Page, Tab, Talk, Workspace};
use crate::draft::Do;
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::time::Duration;
use wisp_core::libraries::{self, LibraryInfo};
use wisp_core::talks;
use wisp_core::time;

/// How many of the libraries' conversations 最近对话 lists, and how many a search shows at most.
const LATEST: usize = 20;
const FOUND: usize = 200;
/// How long a search waits after a key before it looks: a word still being typed is not looked for.
const PAUSE: Duration = Duration::from_millis(160);

/// What the window holds of 最近对话 (`Home::talks`).
pub struct Talks {
    /// The search over the list.
    pub find: Entity<TextInput>,
    /// The latest conversations of the libraries on the shelf, as last read (`talks_read`).
    latest: Vec<talks::Talk>,
    /// The conversations that say what is typed, of the libraries and of the home side's own; None while nothing is
    /// typed, and until the first search of what is typed is in.
    found: Option<Vec<talks::Talk>>,
    /// The readings and the searches begun: one that comes back after a later one began is dropped.
    reading: u64,
    finding: u64,
    _heard: Subscription,
}

impl Talks {
    pub fn new(cx: &mut Context<Workspace>) -> Talks {
        let find = cx.new(|cx| TextInput::new("找对话：标题、文献、说过的话", cx));
        // The libraries are asked here, as the field is typed into, never while drawing.
        let heard = cx.subscribe(&find, |this, input, event: &InputEvent, cx| if *event == InputEvent::Changed { this.talks_typed(input.read(cx).text().to_string(), cx) });
        Talks { find, latest: vec![], found: None, reading: 0, finding: 0, _heard: heard }
    }
}

/// A row of 最近对话 gone to: the library (or the conversation not yet one), the conversation in it, the paper it is
/// with (empty: the library's own), and the thing said to stand at when a search found the words there.
#[derive(Clone, Debug, PartialEq)]
pub struct Goto {
    pub library: String,
    pub conversation: String,
    pub paper: String,
    pub at: Option<usize>,
}

/// A row of the list, before it is drawn.
enum Row<'a> {
    /// One of the home side's own, with what a search found in it.
    Own(&'a LibraryInfo, Option<&'a talks::Talk>),
    /// A conversation of a library on the shelf.
    Of(&'a talks::Talk),
}

impl Workspace {
    /// The assistant's page comes on show: another line over its box and, when it was not on show already, 最近对话
    /// read anew with its search empty.
    pub(crate) fn show_assistant(&mut self, cx: &mut Context<Self>) {
        let anew = !self.home.open;
        self.home.show();
        if anew { self.talks_fresh(cx) }
    }

    /// The list as it is when it comes on show: nothing searched for, the libraries read again.
    pub(crate) fn talks_fresh(&mut self, cx: &mut Context<Self>) {
        self.home.talks.find.update(cx, |input, cx| input.set_text("", cx));
        self.home.talks.finding += 1;
        self.home.talks.found = None;
        self.talks_read(cx);
    }

    /// Read the latest conversations of the libraries on the shelf, off the main thread. What was read before stays
    /// on show until the new reading is in; a library that cannot be read is left out.
    fn talks_read(&mut self, cx: &mut Context<Self>) {
        self.home.talks.reading += 1;
        let run = self.home.talks.reading;
        let shelf: Vec<LibraryInfo> = libraries::shelf(&self.libraries, &self.settings.library_order).into_iter().cloned().collect();
        let work = cx.background_executor().spawn(async move { talks::merged(shelf.iter().filter_map(|info| talks::latest(info, LATEST).ok()).collect(), LATEST) });
        cx.spawn(async move |this, cx| {
            let latest = work.await;
            this.update(cx, |this, cx| {
                if this.home.talks.reading != run { return }
                this.home.talks.latest = latest;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The search over 最近对话 was typed into: every library on the shelf and every conversation of the home side is
    /// looked through off the main thread, once the typing pauses. What the words before found stays on show meanwhile.
    pub(crate) fn talks_typed(&mut self, typed: String, cx: &mut Context<Self>) {
        self.home.talks.finding += 1;
        let run = self.home.talks.finding;
        if typed.trim().is_empty() {
            self.home.talks.found = None;
            return cx.notify();
        }
        let mut all: Vec<LibraryInfo> = libraries::shelf(&self.libraries, &self.settings.library_order).into_iter().cloned().collect();
        all.extend(self.conversations().cloned());
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            if this.update(cx, |this, _| this.home.talks.finding != run).unwrap_or(true) { return }
            let found = cx.background_executor().spawn(async move { talks::merged(all.iter().filter_map(|info| talks::saying(info, &typed).ok()).collect(), FOUND) }).await;
            this.update(cx, |this, cx| {
                if this.home.talks.finding != run { return }
                this.home.talks.found = Some(found);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Whether the search over 最近对话 holds words: Esc empties it before it leaves the page.
    pub(crate) fn talks_searching(&self, cx: &App) -> bool {
        !self.home.talks.find.read(cx).text().trim().is_empty()
    }

    /// A row of 最近对话 was clicked: its library opened with the conversation in its place (the library's on 助手, a
    /// paper's beside that paper), standing at the thing said when a search led there. One of the home side's own
    /// opens as it does from the list (`Do::Open`).
    pub(crate) fn talks_go(&mut self, go: Goto, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.libraries.iter().find(|info| info.id == go.library).map(|info| info.draft) else { return self.say(t("这个文献库已经不在首页上了。"), cx) };
        self.home.listing = false;
        if self.lib.as_ref().is_none_or(|lib| lib.info.id != go.library) { self.open_library(&go.library, window, cx) }
        let Some(lib) = self.lib.as_ref().filter(|lib| lib.info.id == go.library) else { return };
        if !draft {
            if go.paper.is_empty() {
                if self.asking(window) { self.run(Cmd::LeaveAsk, window, cx) }
                self.run(Cmd::SetPage(Page::Ask), window, cx);
                if self.lib.as_ref().is_some_and(|lib| lib.library_chat.id != go.conversation) { self.run(Cmd::OpenChat(Talk::Library, go.conversation.clone()), window, cx) }
            } else {
                // Moved to the trash since the list was read: the library is open, and says why nothing more is.
                if !lib.papers.iter().any(|paper| paper.id == go.paper) { return self.say(t("这次对话的文献已经不在这个文献库里了。"), cx) }
                if lib.page != Page::Papers { self.run(Cmd::SetPage(Page::Papers), window, cx) }
                self.run(Cmd::Select(go.paper.clone()), window, cx);
                self.run(Cmd::SetTab(Tab::Ask), window, cx);
                if self.lib.as_ref().is_some_and(|lib| lib.paper_chat.id != go.conversation) { self.run(Cmd::OpenChat(Talk::Paper, go.conversation.clone()), window, cx) }
            }
        }
        if let Some(at) = go.at { self.chat_goto(&go.conversation, at, cx) }
        // One of the home side's own is taken up with the keyboard in its box, as from the list unsearched.
        if draft && let Some(lib) = self.lib.as_ref() { lib.library_chat.input.read(cx).focus(window) }
        cx.notify();
    }

    /// What the debug step `recent` stands for (`dev.rs`): `find=<words>` typed into the search, `clear`, or the n-th
    /// row on show clicked.
    #[cfg(debug_assertions)]
    pub(crate) fn talks_step(&mut self, arg: &str, cx: &mut Context<Self>) -> Option<Cmd> {
        if let Some(words) = arg.strip_prefix("find=") {
            self.home.talks.find.update(cx, |input, cx| input.set_text(words, cx));
            self.talks_typed(words.to_string(), cx);
            return None;
        }
        if arg == "clear" { return Some(Cmd::Draft(Do::ClearFind)) }
        self.talk_rows(cx).into_iter().nth(arg.parse().unwrap_or(0)).map(|row| Cmd::Draft(Self::row_does(&row)))
    }

    /// The rows on show, in their order: what the search found while one is typed, else the home side's own and the
    /// libraries' latest by when each was last opened or spoken in.
    fn talk_rows(&self, cx: &App) -> Vec<Row<'_>> {
        let view = &self.home.talks;
        if self.talks_searching(cx) {
            let Some(found) = view.found.as_ref() else { return vec![] };
            return found.iter().filter_map(|talk| self.libraries.iter().find(|info| info.id == talk.library).map(|info| if info.draft { Row::Own(info, Some(talk)) } else { Row::Of(talk) })).collect();
        }
        let shelved = |talk: &&talks::Talk| self.libraries.iter().any(|info| info.id == talk.library && !info.draft);
        let mut rows: Vec<(&str, Row)> = self.conversations().map(|info| (info.opened_at.as_str(), Row::Own(info, None))).chain(view.latest.iter().filter(shelved).map(|talk| (talk.info.updated_at.as_str(), Row::Of(talk)))).collect();
        rows.sort_by(|a, b| b.0.cmp(a.0));
        rows.into_iter().map(|(_, row)| row).collect()
    }

    /// What a click on a row does.
    fn row_does(row: &Row) -> Do {
        match row {
            Row::Own(info, None) => Do::Open(info.id.clone()),
            Row::Own(info, Some(talk)) => Do::Go(Goto { library: info.id.clone(), conversation: talk.info.id.clone(), paper: String::new(), at: talk.said.as_ref().map(|said| said.item) }),
            Row::Of(talk) => Do::Go(Goto { library: talk.library.clone(), conversation: talk.info.id.clone(), paper: talk.info.paper_id.clone(), at: talk.said.as_ref().map(|said| said.item) }),
        }
    }

    /// Whether 最近对话 has anything to show or to look through: the home side's own conversations, or a library's.
    pub(crate) fn talks_any(&self) -> bool {
        self.conversations().next().is_some() || !self.home.talks.latest.is_empty()
    }

    /// The search field of 最近对话, drawn as 历史's.
    pub(crate) fn render_talks_find(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let find = &self.home.talks.find;
        let focused = find.focus_handle(cx).is_focused(window);
        div()
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(8.))
            .h(text_px(30.))
            .px(px(7.))
            .rounded(px(8.))
            .bg(Theme::bg_sunken())
            .border_1()
            .border_color(if focused { Theme::accent() } else { Theme::bg_sunken() })
            .child(ui::icon("search", 15., Theme::text_tertiary()))
            .child(div().flex().flex_1().min_w_0().child(find.clone()))
            .when(self.talks_searching(cx), |d| d.child(ui::ghost_button("talks-find-clear", Some("x"), None).h(text_px(22.)).min_w(px(22.)).on_click(self.on(Cmd::Draft(Do::ClearFind), cx))))
    }

    /// The rows of 最近对话, latest first, as plain rows: an icon that says what the conversation is with, its title,
    /// at the right where it is (a library's: the library, and the paper it is with) and the date; under a row a
    /// search found by what was said, that line. One of the home side's own says how many papers it kept, and a right
    /// click renames it, makes it a library or removes it. A search that found nothing says so.
    pub(crate) fn render_talks(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let open = self.lib.as_ref().map(|lib| lib.info.id.clone());
        let rows = self.talk_rows(cx);
        if rows.is_empty() && self.talks_searching(cx) && self.home.talks.found.is_some() {
            let words = self.home.talks.find.read(cx).text().trim().to_string();
            return vec![div().px(px(8.)).py(px(10.)).text_color(Theme::text_tertiary()).child(tf!("没有说到「{}」的对话。换个词，或清空搜索。", "No conversation mentions “{}”. Try other words, or clear the search.", words)).into_any_element()];
        }
        rows.iter()
            .map(|row| {
                let (id, icon, title, said, when) = match row {
                    Row::Own(info, found) => (info.id.clone(), if info.writing { "pen-line" } else { "message-square" }, ui::one_line(&info.name), found.and_then(|talk| talk.said.as_ref()), info.opened_at.as_str()),
                    Row::Of(talk) => (format!("{}-{}", talk.library, talk.info.id), if talk.info.paper_id.is_empty() { "library" } else { "file-text" }, ui::one_line(&talk.info.title), talk.said.as_ref(), talk.info.updated_at.as_str()),
                };
                let here = matches!(row, Row::Own(info, _) if open.as_deref() == Some(info.id.as_str()));
                let line = div().flex().items_center().gap(px(12.)).h(text_px(32.)).child(ui::icon(icon, 14., Theme::text_tertiary())).child(div().flex_1().min_w(px(96.)).truncate().child(title));
                let line = match row {
                    // Left while it was answering, it goes on: said here until the answer is in.
                    Row::Own(info, _) => line.children(self.off_screen_mark(&info.id)).when(info.paper_count > 0, |d| d.child(div().flex_none().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(tn!("{n} 篇", "{n}", info.paper_count, "paper")))),
                    // Whose it is: the library, then the paper, which gives way first when the line is short.
                    Row::Of(talk) => {
                        let whose = if talk.info.about.is_empty() { talk.library_name.clone() } else { format!("{} · {}", talk.library_name, ui::one_line(&talk.info.about)) };
                        line.child(div().flex_shrink().min_w_0().max_w(px(280.)).truncate().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(whose))
                    }
                };
                let row_element = div()
                    .id(SharedString::from(format!("conversation-{id}")))
                    .flex()
                    .flex_col()
                    .w_full()
                    .px(px(8.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .when(here, |d| d.bg(Theme::accent_soft()))
                    .when(!here, |d| d.hover(|s| s.bg(Theme::hover())))
                    .on_click(self.on(Cmd::Draft(Self::row_does(row)), cx))
                    .child(line.child(div().flex_none().w(px(84.)).text_right().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(time::date_text(when))))
                    // Under the title, where the icon and the gap leave it.
                    .children(said.map(|said| div().pl(px(26.)).pb(px(8.)).mt(px(-2.)).child(crate::chat::said_line(said))));
                match row {
                    Row::Own(info, _) => row_element.on_mouse_down(MouseButton::Right, self.on_context(crate::app::MenuKind::Draft(info.id.clone()), cx)).into_any_element(),
                    Row::Of(_) => row_element.into_any_element(),
                }
            })
            .collect()
    }
}
