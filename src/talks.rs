//! 最近对话 across the shelf: the list on the assistant's page of the home side, and 历史 inside a conversation not
//! yet made a library. It holds the home side's own conversations and, read from their folders, the latest of
//! every library on the shelf, in one order of time; the search over it looks through all of them for what was
//! said (`wisp_core::talks`) and shows the line it found under each row. It is a catalogue (design rule 62): a row
//! is looked at, found and gone to. A library's conversation opens in its library, at the thing said when a search
//! led to it; renaming and removing it stay there, in its own 历史.
//!
//! The assistant's page lists the latest `FIRST` and, when there are more, a row that opens 所有对话 (`Every`): a
//! page of its own, the way 写作's list is, with the libraries down the left, the same search over the right and the
//! rows in either order of time. What is gone to from it comes back to it.

use crate::app::{Cmd, Page, Tab, Talk, Workspace};
use crate::draft::Do as Draft;
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;
use wisp_core::libraries::{self, LibraryInfo};
use wisp_core::talks;
use wisp_core::time;

/// How many rows 最近对话 lists before the row that opens 所有对话, and how many a search shows at most.
const FIRST: usize = 10;
const FOUND: usize = 200;
/// How wide the list down the left of 所有对话 is: 写作's, 收藏's and the settings'.
const SIDEBAR_W: f32 = 256.;
/// The height of a row of 所有对话.
const ROW_H: f32 = 56.;
/// How long a search waits after a key before it looks: a word still being typed is not looked for.
const PAUSE: Duration = Duration::from_millis(160);

/// What the window holds of 最近对话 (`Home::talks`).
pub struct Talks {
    /// The search over the list.
    pub find: Entity<TextInput>,
    /// The conversations of the libraries on the shelf, the latest first, as last read (`talks_read`).
    latest: Vec<talks::Talk>,
    /// The conversations that say what is typed, of the libraries and of the home side's own; None while nothing is
    /// typed, and until the first search of what is typed is in.
    found: Option<Vec<talks::Talk>>,
    /// The readings and the searches begun: one that comes back after a later one began is dropped.
    reading: u64,
    finding: u64,
    /// 所有对话, while it is open and under whatever was gone to from it.
    pub every: Option<Every>,
    _heard: Subscription,
}

/// 所有对话 as the window holds it: which conversations it lists, in which order, and where its lists are scrolled.
pub struct Every {
    place: Place,
    oldest: bool,
    scroll: UniformListScrollHandle,
    side: ScrollHandle,
}

/// Whose conversations 所有对话 lists: all of them, the home side's own, or one library's.
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    All,
    Home,
    Library(String),
}

/// What 所有对话 can be told.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// The row under 最近对话 that says how many there are, or the palette.
    Open,
    /// ← 返回, or Esc: the assistant's page again.
    Close,
    Show(Place),
    /// The latest first, or the earliest.
    Oldest(bool),
}

impl Talks {
    pub fn new(cx: &mut Context<Workspace>) -> Talks {
        let find = cx.new(|cx| TextInput::new("找对话：标题、文献、说过的话", cx));
        // The libraries are asked here, as the field is typed into, never while drawing.
        let heard = cx.subscribe(&find, |this, input, event: &InputEvent, cx| if *event == InputEvent::Changed { this.talks_typed(input.read(cx).text().to_string(), cx) });
        Talks { find, latest: vec![], found: None, reading: 0, finding: 0, every: None, _heard: heard }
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

/// A row of the list by where what it shows is held: one of the home side's own (its place in
/// `Workspace::libraries`, and what a search found in it, by its place in `Talks::found`), or a library's
/// conversation (its place in `Talks::found` while words are searched for, else in `Talks::latest`).
#[derive(Clone, Copy, Debug, PartialEq)]
enum At {
    Own(usize, Option<usize>),
    Of(usize),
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
        self.home.talks.every = None;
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

    /// Read the conversations of the libraries on the shelf, off the main thread: all of them, which 所有对话 lists
    /// and the first of which 最近对话 does. What was read before stays on show until the new reading is in; a
    /// library that cannot be read is left out.
    pub(crate) fn talks_read(&mut self, cx: &mut Context<Self>) {
        self.home.talks.reading += 1;
        let run = self.home.talks.reading;
        let shelf: Vec<LibraryInfo> = libraries::shelf(&self.libraries, &self.settings.library_order).into_iter().cloned().collect();
        let work = cx.background_executor().spawn(async move { talks::merged(shelf.iter().filter_map(|info| talks::latest(info, usize::MAX).ok()).collect(), usize::MAX) });
        cx.spawn(async move |this, cx| {
            let latest = work.await;
            this.update(cx, |this, cx| {
                if this.home.talks.reading != run { return }
                this.home.talks.latest = latest;
                // The library looked at alone holds none any more: all of them.
                let talks = &mut this.home.talks;
                if let Some(every) = talks.every.as_mut() && let Place::Library(id) = &every.place && !talks.latest.iter().any(|talk| talk.library == *id) { every.place = Place::All }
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
        // Another set of rows: from its top.
        if let Some(every) = self.home.talks.every.as_mut() { every.scroll = UniformListScrollHandle::new() }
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
    /// opens as it does from the list (`Draft::Open`).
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

    /// What the debug step `recent` stands for (`dev.rs`): `find=<words>` typed into the search, `clear`, the n-th
    /// row on show clicked, and on 所有对话 `all` (opened), `close`, `home`, `everything`, `library:<n>` (the n-th
    /// library down its left), `oldest` and `newest`.
    #[cfg(debug_assertions)]
    pub(crate) fn talks_step(&mut self, arg: &str, cx: &mut Context<Self>) -> Option<Cmd> {
        if let Some(words) = arg.strip_prefix("find=") {
            self.home.talks.find.update(cx, |input, cx| input.set_text(words, cx));
            self.talks_typed(words.to_string(), cx);
            return None;
        }
        match arg {
            "clear" => return Some(Cmd::Draft(Draft::ClearFind)),
            "all" => return Some(Cmd::Talks(Do::Open)),
            "close" => return Some(Cmd::Talks(Do::Close)),
            "home" => return Some(Cmd::Talks(Do::Show(Place::Home))),
            "everything" => return Some(Cmd::Talks(Do::Show(Place::All))),
            "oldest" | "newest" => return Some(Cmd::Talks(Do::Oldest(arg == "oldest"))),
            _ => {}
        }
        if let Some(n) = arg.strip_prefix("library:") { return self.talks_holders().into_iter().nth(n.parse().unwrap_or(0)).map(|(info, _)| Cmd::Talks(Do::Show(Place::Library(info.id.clone())))) }
        let n = arg.parse().unwrap_or(0);
        let at = if self.home.talks.every.is_some() { self.every_rows(cx).get(n).copied() } else { self.talk_rows(cx).get(n).copied() };
        let searching = self.talks_searching(cx);
        at.and_then(|at| self.talk_row(at, searching)).map(|row| Cmd::Draft(Self::row_does(&row)))
    }

    /// Every row, in its order: what the search found while one is typed, else the home side's own and the
    /// libraries' conversations by when each was last opened or spoken in, the latest first.
    fn talk_rows(&self, cx: &App) -> Vec<At> {
        let view = &self.home.talks;
        let held = |library: &str| self.libraries.iter().position(|info| info.id == library);
        if self.talks_searching(cx) {
            let Some(found) = view.found.as_ref() else { return vec![] };
            return found.iter().enumerate().filter_map(|(n, talk)| held(&talk.library).map(|at| if self.libraries[at].draft { At::Own(at, Some(n)) } else { At::Of(n) })).collect();
        }
        let shelved = |talk: &talks::Talk| self.libraries.iter().any(|info| info.id == talk.library && !info.draft);
        let own = self.libraries.iter().enumerate().filter(|(_, info)| info.draft).map(|(at, info)| (info.opened_at.as_str(), At::Own(at, None)));
        let of = view.latest.iter().enumerate().filter(|(_, talk)| shelved(talk)).map(|(n, talk)| (talk.info.updated_at.as_str(), At::Of(n)));
        let mut rows: Vec<(&str, At)> = own.chain(of).collect();
        rows.sort_by(|a, b| b.0.cmp(a.0));
        rows.into_iter().map(|(_, at)| at).collect()
    }

    /// What a row shows, read where it is held; `searching` says whether a library's row is among those found.
    fn talk_row(&self, at: At, searching: bool) -> Option<Row<'_>> {
        let view = &self.home.talks;
        let talk = |n: usize| if searching { view.found.as_ref().and_then(|found| found.get(n)) } else { view.latest.get(n) };
        match at {
            At::Own(at, found) => Some(Row::Own(self.libraries.get(at)?, found.and_then(talk))),
            At::Of(n) => talk(n).map(Row::Of),
        }
    }

    /// The rows 最近对话 shows: what a search found, or the latest `FIRST`.
    fn first_rows(&self, cx: &App) -> Vec<At> {
        let mut rows = self.talk_rows(cx);
        if !self.talks_searching(cx) { rows.truncate(FIRST) }
        rows
    }

    /// How many conversations 最近对话 does not list, unsearched: 所有对话 lists them.
    fn talks_beyond(&self, cx: &App) -> usize {
        if self.talks_searching(cx) { return 0 }
        self.talk_rows(cx).len().saturating_sub(FIRST)
    }

    /// The rows of 所有对话: those of the place looked at, in the order chosen.
    fn every_rows(&self, cx: &App) -> Vec<At> {
        let Some(every) = self.home.talks.every.as_ref() else { return vec![] };
        let searching = self.talks_searching(cx);
        let mut rows: Vec<At> = self.talk_rows(cx).into_iter().filter(|at| match (&every.place, self.talk_row(*at, searching)) {
            (Place::All, _) => true,
            (Place::Home, Some(Row::Own(..))) => true,
            (Place::Library(id), Some(Row::Of(talk))) => talk.library == *id,
            _ => false,
        }).collect();
        if every.oldest { rows.reverse() }
        rows
    }

    /// The libraries on the shelf that hold a conversation, in the shelf's order, with how many.
    fn talks_holders(&self) -> Vec<(&LibraryInfo, usize)> {
        libraries::shelf(&self.libraries, &self.settings.library_order).into_iter().map(|info| (info, self.home.talks.latest.iter().filter(|talk| talk.library == info.id).count())).filter(|(_, count)| *count > 0).collect()
    }

    /// What a click on a row does.
    fn row_does(row: &Row) -> Draft {
        match row {
            Row::Own(info, None) => Draft::Open(info.id.clone()),
            Row::Own(info, Some(talk)) => Draft::Go(Goto { library: info.id.clone(), conversation: talk.info.id.clone(), paper: String::new(), at: talk.said.as_ref().map(|said| said.item) }),
            Row::Of(talk) => Draft::Go(Goto { library: talk.library.clone(), conversation: talk.info.id.clone(), paper: talk.info.paper_id.clone(), at: talk.said.as_ref().map(|said| said.item) }),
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
            .when(self.talks_searching(cx), |d| d.child(ui::ghost_button("talks-find-clear", Some("x"), None).h(text_px(22.)).min_w(px(22.)).on_click(self.on(Cmd::Draft(Draft::ClearFind), cx))))
    }

    /// The rows of 最近对话, latest first, as plain rows: an icon that says what the conversation is with, its title,
    /// at the right where it is (a library's: the library, and the paper it is with) and the date; under a row a
    /// search found by what was said, that line. One of the home side's own says how many papers it kept, and a right
    /// click renames it, makes it a library or removes it. A search that found nothing says so.
    pub(crate) fn render_talks(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let open = self.lib.as_ref().map(|lib| lib.info.id.clone());
        let searching = self.talks_searching(cx);
        let rows: Vec<Row> = self.first_rows(cx).into_iter().filter_map(|at| self.talk_row(at, searching)).collect();
        if rows.is_empty() && self.talks_searching(cx) && self.home.talks.found.is_some() {
            let words = self.home.talks.find.read(cx).text().trim().to_string();
            return vec![div().px(px(8.)).py(px(10.)).text_color(Theme::text_tertiary()).child(tf!("没有说到「{}」的对话。换个词，或清空搜索。", "No conversation mentions “{}”. Try other words, or clear the search.", words)).into_any_element()];
        }
        let beyond = self.talks_beyond(cx);
        // The rest are on a page of their own: this row says how many there are and opens it.
        let more = (beyond > 0).then(|| {
            div()
                .id("talks-more")
                .flex()
                .items_center()
                .gap(px(6.))
                .h(text_px(32.))
                .px(px(8.))
                .rounded(px(6.))
                .cursor_pointer()
                .text_size(text_px(12.))
                .text_color(Theme::text_secondary())
                .hover(|s| s.bg(Theme::hover()).text_color(Theme::text()))
                .on_click(self.on(Cmd::Talks(Do::Open), cx))
                .child(tf!("查看全部 {} 个对话", "See all {} conversations", beyond + FIRST))
                .child(ui::icon("chevron-right", 13., Theme::text_tertiary()))
                .into_any_element()
        });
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
            .chain(more)
            .collect()
    }
}


// ---- 所有对话

impl Workspace {
    pub(crate) fn talks_do(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Do::Open => {
                self.bell.open = false;
                // From 历史 in a conversation not yet a library: out of it first, as 新对话 goes.
                if self.lib.is_some() { self.run(Cmd::GoHome, window, cx) }
                // One page over the home page at a time.
                if self.collected.is_some() { self.run(Cmd::Collected(crate::collected::Do::Close), window, cx) }
                if self.written.is_some() { self.run(Cmd::Written(crate::written::Do::Close), window, cx) }
                if self.pdf_mode_open() { self.run(Cmd::PdfMode(crate::pdf_mode::Do::Close), window, cx) }
                (self.home.open, self.home.listing) = (false, false);
                if self.home.talks.every.is_none() { self.home.talks.every = Some(Every { place: Place::All, oldest: false, scroll: UniformListScrollHandle::new(), side: ScrollHandle::new() }) }
                self.talks_read(cx);
                window.focus(&self.focus);
            }
            Do::Close => {
                self.show_assistant(cx);
                self.home.input.read(cx).focus(window);
            }
            Do::Show(place) => {
                let Some(every) = self.home.talks.every.as_mut() else { return };
                if every.place != place { (every.place, every.scroll) = (place, UniformListScrollHandle::new()) }
            }
            Do::Oldest(oldest) => {
                let Some(every) = self.home.talks.every.as_mut() else { return };
                if every.oldest != oldest { (every.oldest, every.scroll) = (oldest, UniformListScrollHandle::new()) }
            }
        }
        cx.notify();
    }

    /// Esc on 所有对话, one layer at a time (design.md rule 53): the search field gives the keyboard back, then what
    /// is typed in it goes, then the page.
    pub(crate) fn talks_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.home.talks.find.focus_handle(cx).is_focused(window) {
            window.focus(&self.focus);
        } else if self.talks_searching(cx) {
            self.home.talks.find.update(cx, |input, cx| input.set_text("", cx));
            self.talks_typed(String::new(), cx);
        } else {
            self.run(Cmd::Talks(Do::Close), window, cx);
        }
        cx.notify();
    }

    pub(crate) fn render_every_talk(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(every) = self.home.talks.every.as_ref() else { return div().into_any_element() };
        let searching = self.talks_searching(cx);
        let rows = Rc::new(self.every_rows(cx));
        let count = rows.len();
        // Where a row's conversation is is written only while several holders are listed together.
        let across = every.place == Place::All;
        let total = match &every.place {
            Place::All => self.talk_rows_unsearched(),
            Place::Home => self.conversations().count(),
            Place::Library(id) => self.home.talks.latest.iter().filter(|talk| talk.library == *id).count(),
        };
        let sidebar = self.every_sidebar(every, cx);
        let find = self.render_talks_find(window, cx).flex_1().h(text_px(34.)).px(px(10.));
        let order = crate::settings::segmented("talks-order", vec![(t("最新在前"), Cmd::Talks(Do::Oldest(false))), (t("最早在前"), Cmd::Talks(Do::Oldest(true)))], usize::from(every.oldest), self, cx).text_size(text_px(12.));
        let scroll = every.scroll.clone();
        let body = if searching && self.home.talks.found.is_none() {
            // The search is still looking: what it finds comes in a moment.
            div().flex_1().into_any_element()
        } else if count == 0 && !searching {
            ui::empty_state("message-square", t("还没有对话"), t("在首页的助手或文献库里提过的问题会列在这里，点一行就回到那次对话。")).into_any_element()
        } else if count == 0 {
            ui::empty_state("search", t("没有匹配的对话"), if across { t("换一个搜索词试试。") } else { t("换一个搜索词，或者在左边选「全部」。") }).into_any_element()
        } else {
            uniform_list("every-talk-rows", count, cx.processor(move |this, range: Range<usize>, _window, cx| range.filter_map(|n| rows.get(n).copied()).map(|at| this.every_row(at, searching, across, cx)).collect::<Vec<_>>())).track_scroll(scroll).flex_1().into_any_element()
        };
        let status = if total == 0 {
            String::new()
        } else if searching {
            tf!("找到 {count} 个", "{count} found")
        } else {
            tf!("共 {total} 个对话", "{total} conversations")
        };
        let foot = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .h(text_px(30.))
            .px(px(16.))
            .border_t_1()
            .border_color(Theme::line())
            .text_size(text_px(12.))
            .text_color(Theme::text_tertiary())
            .child(div().flex_none().child(status))
            .child(div().min_w_0().truncate().child(t("点一行回到那次对话 · 文献库里的对话在那个文献库的「历史」里重命名和删除")));
        let content = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .min_h_0()
            .overflow_hidden()
            .bg(Theme::bg_body())
            .border_l_1()
            .border_color(Theme::line())
            .child(ui::title_strip())
            .child(ui::column_head().gap(px(8.)).child(find).child(order))
            .child(div().flex().flex_col().flex_1().min_h_0().child(body))
            .child(foot);
        div().flex().size_full().min_h_0().overflow_hidden().child(sidebar).child(content).into_any_element()
    }

    /// How many conversations there are, unsearched: the home side's own and the libraries'.
    fn talk_rows_unsearched(&self) -> usize {
        let shelved = |talk: &&talks::Talk| self.libraries.iter().any(|info| info.id == talk.library && !info.draft);
        self.conversations().count() + self.home.talks.latest.iter().filter(shelved).count()
    }

    /// The list down the left: back, all of them, the home side's own, then each library that holds one.
    fn every_sidebar(&self, every: &Every, cx: &mut Context<Self>) -> AnyElement {
        let row = |id: ElementId, icon: &'static str, label: String, count: usize, place: Place, this: &Self, cx: &mut Context<Self>| {
            let active = every.place == place;
            div()
                .id(id)
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .h(text_px(30.))
                .px(px(8.))
                .rounded(px(7.))
                .cursor_pointer()
                .when(active, |d| d.bg(Theme::pressed()).font_weight(FontWeight::MEDIUM))
                .when(!active, |d| d.text_color(Theme::text_secondary()).hover(|s| s.bg(Theme::hover())))
                .on_click(this.on(Cmd::Talks(Do::Show(place)), cx))
                .child(ui::icon(icon, 14., Theme::text_tertiary()))
                .child(div().flex_1().min_w_0().truncate().child(label))
                // A number says there is something: none is written for none.
                .when(count > 0, |d| d.child(div().flex_none().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(count.to_string())))
                .into_any_element()
        };
        let mut rows = vec![row("every-talk-all".into(), "list", t("全部").to_string(), self.talk_rows_unsearched(), Place::All, self, cx)];
        let own = self.conversations().count();
        if own > 0 { rows.push(row("every-talk-home".into(), "message-square", t("首页的对话").to_string(), own, Place::Home, self, cx)) }
        for (info, count) in self.talks_holders() {
            rows.push(row(ElementId::Name(format!("every-talk-of-{}", info.id).into()), "library", info.name.clone(), count, Place::Library(info.id.clone()), self, cx));
        }
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(SIDEBAR_W))
            .h_full()
            .min_h_0()
            .pt(px(Self::corner_top()))
            // The way back stands where 写作's and the settings' does: in the window's top-left corner.
            .child(
                div().px(px(10.)).child(
                    ui::title_strip()
                        .when(!ui::custom_titlebar(), |d| d.h(text_px(28.)))
                        .pl(px(ui::traffic_lights_width()))
                        .child(ui::ghost_button("every-talk-back", Some("arrow-left"), Some(t("返回").into())).occlude().on_click(self.on(Cmd::Talks(Do::Close), cx))),
                ),
            )
            .child(div().flex_none().px(px(18.)).pt(px(10.)).pb(px(8.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text_secondary()).child(t("所有对话")))
            .child(div().id("every-talk-holders").flex().flex_col().flex_1().min_h_0().px(px(10.)).pb(px(16.)).gap(px(1.)).overflow_y_scroll().track_scroll(&every.side).children(rows))
            .into_any_element()
    }

    /// A conversation of 所有对话: its title over where it is (the library and the paper, or the home side and how
    /// many papers it kept), or over the line a search found in it; at the right when it was last spoken in.
    fn every_row(&self, at: At, searching: bool, across: bool, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.talk_row(at, searching) else { return div().h(text_px(ROW_H)).into_any_element() };
        let (id, icon, title, when, said) = match &row {
            Row::Own(info, found) => (info.id.clone(), if info.writing { "pen-line" } else { "message-square" }, ui::one_line(&info.name), info.opened_at.as_str(), found.and_then(|talk| talk.said.as_ref())),
            Row::Of(talk) => (format!("{}-{}", talk.library, talk.info.id), if talk.info.paper_id.is_empty() { "library" } else { "file-text" }, ui::one_line(&talk.info.title), talk.info.updated_at.as_str(), talk.said.as_ref()),
        };
        let whose = match &row {
            Row::Own(info, _) if info.paper_count > 0 => tn!("首页 · {n} 篇文献", "Home · {n}", info.paper_count, "paper"),
            Row::Own(..) => t("首页").to_string(),
            Row::Of(talk) => {
                let with = if talk.info.paper_id.is_empty() { t("助手").to_string() } else { ui::one_line(&talk.info.about) };
                let asked = tn!("{n} 个问题", "{n}", talk.info.questions, "question");
                if across { format!("{} · {with} · {asked}", talk.library_name) } else { format!("{with} · {asked}") }
            }
        };
        let under = match said {
            Some(said) => crate::chat::said_line(said),
            None => div().min_w_0().truncate().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(whose),
        };
        let mark = match &row {
            Row::Own(info, _) => self.off_screen_mark(&info.id),
            Row::Of(_) => None,
        };
        let element = div()
            .id(SharedString::from(format!("every-talk-{id}")))
            .flex()
            .items_center()
            .gap(px(12.))
            .w_full()
            .h(text_px(ROW_H))
            .px(px(16.))
            .border_b_1()
            .border_color(Theme::line())
            .cursor_pointer()
            .hover(|s| s.bg(Theme::hover()))
            .on_click(self.on(Cmd::Draft(Self::row_does(&row)), cx))
            .child(div().flex().flex_none().items_center().justify_center().size(px(26.)).child(ui::icon(icon, 15., Theme::text_tertiary())))
            .child(div().flex().flex_col().flex_1().min_w_0().gap(px(1.)).child(div().truncate().font_weight(FontWeight::MEDIUM).child(title)).child(under))
            .children(mark)
            .child(div().flex_none().w(px(128.)).text_right().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(format!("{} {}", time::date_text(when), time::clock_time(when))));
        match &row {
            Row::Own(info, _) => element.on_mouse_down(MouseButton::Right, self.on_context(crate::app::MenuKind::Draft(info.id.clone()), cx)).into_any_element(),
            Row::Of(_) => element.into_any_element(),
        }
    }
}
