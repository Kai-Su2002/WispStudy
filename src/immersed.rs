//! Reading mode at the PDF: the window holds the pages and nothing else. What goes with reading waits past the
//! edges and comes over the pages while the pointer is there: at the left the way through the paper (its headings,
//! or its pages small), at the right the paper's conversation, at the top the paper's header and the PDF's bar.
//! The pages never move for it. A question asked goes on being answered once the conversation is away again; a
//! mark at the right edge says how it stands, until the answer was looked at.
//!
//! Nothing is stored for it but which of the two ways was last chosen (`Settings::reading_nav`): it follows from
//! `Library::reading`, the PDF tab and no papers kept beside (`Workspace::immersed`). 提问 and 信息 in reading mode and
//! papers side by side keep their header and bars, and so does the PDF where 版面 has them stay (`Library::bars`). The headings are `wisp_core::pdfnav`.

use crate::app::{Cmd, Library, Tab, Talk, Workspace};
use crate::i18n::t;
use crate::theme::{self, Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use wisp_core::pdfnav::{self, Heading};

/// How near a side the pointer comes to what waits there, and how far past a panel it may go before it has left it.
const EDGE: f32 = 28.;
const SLACK: f32 = 16.;
/// At the top where there is no strip over the pages (a window that fills the screen, a system that draws the title bar).
const TOP: f32 = 10.;
/// The pointer stays at an edge this long before its panel comes, so one that passes on its way out of the window calls
/// nothing up; and away from a panel this long before it goes, so a slip does not take it away.
const SHOW: Duration = Duration::from_millis(120);
const HIDE: Duration = Duration::from_millis(380);
/// How long the header and the marks at the sides are shown when reading starts: where things are, said once each time.
const GREET: Duration = Duration::from_millis(2400);
/// The width of the way through the paper.
const NAV_W: f32 = 264.;
/// The pages of a file read for its headings.
const HEADING_PAGES: usize = 400;

/// What waits past an edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Nav,
    Talk,
    Tools,
}

const PANELS: [Panel; 3] = [Panel::Nav, Panel::Talk, Panel::Tools];

/// What a click or a key does here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    /// By key, or on a mark at an edge: the panel comes and stays until it is put away, or goes.
    Toggle(Panel),
    /// The way through the paper: its pages small, or its headings.
    Pages(bool),
    /// To the n-th heading.
    Heading(usize),
}

/// The paper's conversation as it was last seen: which, how much of it, and whether it was being answered.
type Seen = (u64, usize, bool, bool);

/// How reading mode stands, while it is the pages alone (`Library::immersed`).
#[derive(Default)]
pub struct Immersed {
    /// It was drawn so in the last frame.
    on: bool,
    /// Which panels are over the pages, as `PANELS` has them.
    open: [bool; 3],
    /// Which were called by something else than the pointer (a key, a passage sent to the conversation): they stay
    /// without it, until they are put away; the conversation until the question is asked.
    kept: [bool; 3],
    /// Where the pointer is, and the panel put away under it (Esc), which does not come again before it has left.
    over: Option<Panel>,
    shut: Option<Panel>,
    /// The change the pointer's place asks for is waited for; bumped when another one is.
    turn: u64,
    waiting: Option<Option<Panel>>,
    greeting: bool,
    /// The question box had this many messages over it when the conversation was kept.
    asked: usize,
    seen: Seen,
    /// The conversation was over the pages in the last frame.
    talked: bool,
    /// The headings of the files read so, none while a file is being read for them.
    headings: HashMap<String, Option<Arc<Vec<Heading>>>>,
    /// The heading last gone to, and the place that was: it is the one read, also where a page of two columns has others above it.
    went: Option<(usize, (usize, f32))>,
    nav_scroll: UniformListScrollHandle,
}

impl Immersed {
    pub(crate) fn is_open(&self, panel: Panel) -> bool {
        self.open[panel as usize]
    }

    /// Everything is away, what is under the pointer too.
    fn put_away(&mut self) {
        (self.open, self.kept, self.greeting) = ([false; 3], [false; 3], false);
        (self.shut, self.waiting) = (self.over, None);
        self.turn += 1;
    }
}

/// How big the window is and how much of it each panel takes.
#[derive(Clone, Copy, Debug)]
struct Room {
    size: (f32, f32),
    /// The strip over the pages, which is a place of the pointer's too.
    strip: f32,
    /// Width, width and height of the panels, as `PANELS` has them.
    takes: [f32; 3],
}

/// The panel the pointer is at: one that is open and under it (or nearly), else the one past the edge it is near.
fn panel_at((x, y): (f32, f32), open: [bool; 3], room: Room) -> Option<Panel> {
    let reach = |panel: Panel| if open[panel as usize] { Some(room.takes[panel as usize] + SLACK) } else { None };
    let within = |panel: Panel, reach: f32| match panel {
        Panel::Nav => x < reach,
        Panel::Talk => x >= room.size.0 - reach,
        Panel::Tools => y < reach,
    };
    if let Some(panel) = PANELS.into_iter().find(|panel| reach(*panel).is_some_and(|reach| within(*panel, reach))) { return Some(panel) }
    // The top before the sides: the window's own buttons are in its corners.
    if within(Panel::Tools, room.strip.max(TOP)) { return Some(Panel::Tools) }
    [Panel::Nav, Panel::Talk].into_iter().find(|panel| within(*panel, EDGE))
}

/// Which panels stand once the pointer's place has been waited for: the one it is at, and those that stay without it.
fn settled(open: [bool; 3], over: Option<Panel>, held: [bool; 3]) -> [bool; 3] {
    PANELS.map(|panel| over == Some(panel) || (open[panel as usize] && held[panel as usize]))
}

/// What the mark at the right edge says of a conversation that is away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    Answering,
    /// It waits for the person's yes to a tool.
    Asks,
    Failed,
    Ready,
}

fn mark_of(now: Seen, seen: Seen, asks: bool) -> Option<Mark> {
    if asks { return Some(Mark::Asks) }
    if now.2 { return Some(Mark::Answering) }
    (now != seen).then_some(if now.3 { Mark::Failed } else { Mark::Ready })
}

impl Library {
    fn talk_now(&self) -> Seen {
        let chat = &self.paper_chat;
        (chat.key, chat.messages.len(), chat.busy, !chat.error.is_empty())
    }

    /// Something stands in the question box or goes with the next question: it is not taken away from under the hands.
    fn talk_begun(&self, cx: &App) -> bool {
        let chat = &self.paper_chat;
        !chat.input.read(cx).text().trim().is_empty() || !chat.quotes.is_empty() || !chat.passages.is_empty() || !chat.attachments.is_empty() || chat.attaching > 0 || !chat.documents.is_empty() || !chat.pastes.is_empty()
    }
}

impl Workspace {
    /// Reading mode holds the pages alone: the PDF of one paper, its conversation not asked to stand beside it.
    pub fn immersed(&self) -> bool {
        self.lib.as_ref().is_some_and(|lib| lib.reading && !lib.bars && lib.tab == Tab::Pdf && lib.selected.is_some() && lib.pins.is_empty() && lib.pdf.is_some())
    }

    /// The paper is the one read a moment ago, in another library now (shelve.rs): reading goes on, it does not start.
    pub(crate) fn immersed_goes_on(&mut self) {
        if !self.immersed() { return }
        let Some(lib) = self.lib.as_mut() else { return };
        let now = lib.talk_now();
        (lib.immersed.on, lib.immersed.seen) = (true, now);
    }

    /// The strip over the pages: the window is held by it, and the system's own buttons stand there.
    pub(crate) fn immersed_strip(window: &Window) -> f32 {
        if window.is_fullscreen() { 0. } else { ui::strip_h() }
    }

    /// The height of the header and the bar when they come.
    fn immersed_head(window: &Window) -> f32 {
        Self::immersed_strip(window).max(f32::from(text_px(ui::TITLE_H))) + f32::from(text_px(crate::detail::BAR_H))
    }

    fn immersed_room(&self, window: &Window) -> Room {
        let size = window.viewport_size();
        let width = f32::from(size.width);
        Room { size: (width, f32::from(size.height)), strip: Self::immersed_strip(window), takes: [NAV_W.min(width), self.chat_width(width, window), Self::immersed_head(window)] }
    }

    /// Once a frame, before the library is drawn: reading starts or is over.
    pub(crate) fn immersed_tend(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let immersed = self.immersed();
        let Some(lib) = self.lib.as_mut() else { return };
        if !immersed {
            if lib.immersed.on { lib.immersed.put_away() }
            (lib.immersed.on, lib.immersed.talked, lib.immersed.over, lib.immersed.shut) = (false, false, None, None);
            return;
        }
        let now = lib.talk_now();
        if !lib.immersed.on {
            lib.immersed.put_away();
            (lib.immersed.on, lib.immersed.greeting, lib.immersed.seen, lib.immersed.over, lib.immersed.shut) = (true, true, now, None, None);
            lib.immersed.open[Panel::Tools as usize] = true;
            let turn = lib.immersed.turn;
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(GREET).await;
                this.update(cx, |this, cx| {
                    let Some(lib) = this.lib.as_mut() else { return };
                    // Put away meanwhile, or another reading begun since.
                    if lib.immersed.turn >= turn && lib.immersed.greeting { lib.immersed.greeting = false; cx.notify() }
                }).ok();
            }).detach();
        }
        // Opened again with the answer made meanwhile: it is read from the question on, not from its end.
        let opened = lib.immersed.is_open(Panel::Talk) && !lib.immersed.talked;
        lib.immersed.talked = lib.immersed.is_open(Panel::Talk);
        let answered = opened && lib.immersed.seen.0 == now.0 && mark_of(now, lib.immersed.seen, lib.paper_chat.pending.is_some()) == Some(Mark::Ready);
        let answered = answered.then(|| (lib.paper_chat.id.clone(), lib.paper_chat.messages.len().saturating_sub(1)));
        // Another conversation in its place (another paper, 新对话): nothing of it waits to be looked at.
        if lib.immersed.is_open(Panel::Talk) || lib.immersed.seen.0 != now.0 { lib.immersed.seen = now }
        // The question is asked: the conversation goes as the pointer has it.
        if now.1 > lib.immersed.asked { lib.immersed.kept[Panel::Talk as usize] = false }
        if let Some((id, last)) = answered { self.chat_goto(&id, last, cx) }
        self.immersed_headings(cx);
        self.immersed_follow(window, cx);
    }

    /// What stays without the pointer. A menu, a dialog or the palette over the window holds everything as it is.
    fn immersed_held(&self, cx: &App) -> [bool; 3] {
        let Some(lib) = self.lib.as_ref() else { return [false; 3] };
        let over_all = self.menu.is_some() || self.modal.is_some() || self.palette.is_some() || self.resizing.is_some() || self.picked.as_ref().is_some_and(|picked| picked.held);
        let mut held = lib.immersed.kept.map(|kept| kept || over_all);
        held[Panel::Talk as usize] |= lib.talk_begun(cx);
        held[Panel::Tools as usize] |= lib.immersed.greeting;
        held
    }

    /// The panels follow the pointer, each change after a moment: called when the pointer came to another place, and
    /// once a frame, since what held a panel may have gone with the pointer still (a question was sent).
    fn immersed_follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let held = self.immersed_held(cx);
        let Some(lib) = self.lib.as_mut() else { return };
        let state = &mut lib.immersed;
        let over = state.over.filter(|over| state.shut != Some(*over));
        if settled(state.open, over, held) == state.open {
            if state.waiting.take().is_some() { state.turn += 1 }
            return;
        }
        if state.waiting == Some(over) { return }
        state.turn += 1;
        state.waiting = Some(over);
        let (turn, wait) = (state.turn, if over.is_some_and(|over| !state.is_open(over)) { SHOW } else { HIDE });
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update_in(cx, |this, window, cx| this.immersed_settle(turn, window, cx)).ok();
        }).detach();
    }

    fn immersed_settle(&mut self, turn: u64, window: &mut Window, cx: &mut Context<Self>) {
        if !self.immersed() { return }
        let held = self.immersed_held(cx);
        let Some(lib) = self.lib.as_mut().filter(|lib| lib.immersed.turn == turn) else { return };
        let state = &mut lib.immersed;
        state.waiting = None;
        let over = state.over.filter(|over| state.shut != Some(*over));
        let was = state.open;
        state.open = settled(was, over, held);
        if state.open[Panel::Nav as usize] && !was[Panel::Nav as usize] { self.immersed_nav_shown(cx) }
        self.immersed_keyboard(was, window, cx);
        cx.notify();
    }

    /// The keyboard goes with the conversation: to its box when it comes, back to the pages when it goes. Not out of
    /// something being written on the page, nor out of the PDF's search.
    fn immersed_keyboard(&mut self, was: [bool; 3], window: &mut Window, cx: &mut Context<Self>) {
        let configured = !self.chat_profile(crate::mention::Place::Chat(Talk::Paper)).key().is_empty();
        let Some(lib) = self.lib.as_ref() else { return };
        let (was, is) = (was[Panel::Talk as usize], lib.immersed.is_open(Panel::Talk));
        if is && !was && configured && !lib.pdf.as_ref().is_some_and(|pdf| pdf.read(cx).writing(window, cx)) {
            lib.paper_chat.input.read(cx).focus(window);
        } else if was && !is && lib.paper_chat.input.focus_handle(cx).is_focused(window) {
            window.focus(&self.focus);
        }
    }

    /// The pointer moved, anywhere in the window.
    fn immersed_pointer(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if !self.immersed() || self.modal.is_some() || self.menu.is_some() || self.palette.is_some() { return }
        let room = self.immersed_room(window);
        let Some(lib) = self.lib.as_mut() else { return };
        let over = panel_at((f32::from(at.x), f32::from(at.y)), lib.immersed.open, room);
        if over == lib.immersed.over { return }
        lib.immersed.over = over;
        if over != lib.immersed.shut { lib.immersed.shut = None }
        self.immersed_follow(window, cx);
    }

    /// A press on the pages: back to reading. What was typed stays in the box.
    fn immersed_press(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if !self.immersed() || self.modal.is_some() || self.menu.is_some() || self.palette.is_some() { return }
        let room = self.immersed_room(window);
        let Some(lib) = self.lib.as_ref() else { return };
        if panel_at((f32::from(at.x), f32::from(at.y)), lib.immersed.open, room).is_none() { self.immersed_away(window, cx); }
    }

    /// Every panel away at once; says whether there was one.
    pub(crate) fn immersed_away(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.immersed() { return false }
        let Some(lib) = self.lib.as_mut() else { return false };
        let was = lib.immersed.open;
        // The header shown as reading starts is nothing the person called: Esc then leaves reading mode.
        let called = PANELS.into_iter().any(|panel| was[panel as usize] && !(panel == Panel::Tools && lib.immersed.greeting));
        if !called { return false }
        lib.immersed.put_away();
        self.immersed_keyboard(was, window, cx);
        cx.notify();
        true
    }

    /// A panel comes without the pointer and stays until it is put away.
    pub(crate) fn immersed_keep(&mut self, panel: Panel, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        lib.immersed.asked = lib.paper_chat.messages.len();
        (lib.immersed.open[panel as usize], lib.immersed.kept[panel as usize], lib.immersed.shut) = (true, true, None);
        if panel == Panel::Nav { self.immersed_nav_shown(cx) }
        cx.notify();
    }

    pub(crate) fn immersed_do(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        if !self.immersed() { return }
        match what {
            Do::Toggle(panel) => {
                let Some(lib) = self.lib.as_mut() else { return };
                let was = lib.immersed.open;
                if lib.immersed.is_open(panel) {
                    (lib.immersed.open[panel as usize], lib.immersed.kept[panel as usize]) = (false, false);
                    lib.immersed.shut = lib.immersed.over.filter(|over| *over == panel);
                } else {
                    self.immersed_keep(panel, cx);
                }
                self.immersed_keyboard(was, window, cx);
            }
            Do::Pages(pages) => {
                self.settings.reading_nav = if pages { "pages" } else { "headings" }.into();
                self.save_settings(cx);
                self.immersed_nav_shown(cx);
            }
            Do::Heading(n) => {
                let Some((pdf, heading)) = self.lib.as_ref().and_then(|lib| Some((lib.pdf.clone()?, self.headings_shown(cx)?.get(n)?.clone()))) else { return };
                pdf.update(cx, |pdf, cx| pdf.go_to_place(heading.page, heading.top, cx));
                let place = pdf.read(cx).place();
                if let Some(lib) = self.lib.as_mut() { lib.immersed.went = Some((n, place)) }
            }
        }
        cx.notify();
    }

    /// The headings of the file on show, once it was read for them; none when it has none.
    fn headings_shown(&self, cx: &App) -> Option<Arc<Vec<Heading>>> {
        let lib = self.lib.as_ref()?;
        lib.immersed.headings.get(lib.pdf.as_ref()?.read(cx).resource_id())?.clone().filter(|headings| !headings.is_empty())
    }

    /// The file on show is read for its headings in the background, once while the library is open.
    fn immersed_headings(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some((file, path)) = lib.pdf.as_ref().map(|pdf| { let pdf = pdf.read(cx); (pdf.resource_id().to_string(), pdf.path().to_path_buf()) }) else { return };
        if lib.immersed.headings.contains_key(&file) { return }
        lib.immersed.headings.insert(file.clone(), None);
        let library = lib.info.id.clone();
        let read = cx.background_executor().spawn(async move { std::fs::read(path).map(|data| pdfnav::of_file(data, HEADING_PAGES)).unwrap_or_default() });
        cx.spawn(async move |this, cx| {
            let headings = read.await;
            this.update(cx, |this, cx| {
                let Some(lib) = this.lib.as_mut().filter(|lib| lib.info.id == library) else { return };
                lib.immersed.headings.insert(file, Some(Arc::new(headings)));
                this.immersed_nav_shown(cx);
                cx.notify();
            }).ok();
        }).detach();
    }

    /// Whether the pages are on show at the left: as last chosen, and where a paper has no headings to go by.
    fn nav_pages(&self, cx: &App) -> bool {
        self.settings.reading_nav == "pages" || self.headings_shown(cx).is_none()
    }

    /// The heading read under: the one gone to while the page is still there, else the one over the upper part of the view.
    fn heading_read(&self, headings: &[Heading], cx: &App) -> Option<usize> {
        let lib = self.lib.as_ref()?;
        let place = lib.pdf.as_ref()?.read(cx).place();
        if let Some((n, at)) = lib.immersed.went && at == place && n < headings.len() { return Some(n) }
        pdfnav::at(headings, place.0 + 1, place.1 + 90.)
    }

    /// The way through the paper comes: at where the paper is read.
    fn immersed_nav_shown(&mut self, cx: &mut Context<Self>) {
        let pages = self.nav_pages(cx);
        let Some(lib) = self.lib.as_ref() else { return };
        if pages {
            if let Some(pdf) = lib.pdf.clone() { pdf.update(cx, |pdf, _| pdf.show_page_column()) }
        } else if let Some(headings) = self.headings_shown(cx) && let Some(n) = self.heading_read(&headings, cx) {
            lib.immersed.nav_scroll.scroll_to_item(n, ScrollStrategy::Center);
        }
    }

    /// The pages alone, and over them what the pointer called. `header` is the paper's own, a title strip with its tabs.
    pub(crate) fn render_immersed(&mut self, header: AnyElement, shelve: Option<Div>, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some((open, greeting)) = self.lib.as_ref().map(|lib| (lib.immersed.open, lib.immersed.greeting)) else { return div().into_any_element() };
        let (strip, head) = (Self::immersed_strip(window), Self::immersed_head(window));
        let is_open = |panel: Panel| open[panel as usize];
        // What the viewer lays over the pages itself stands clear of the header, and is away with it.
        let clear = if is_open(Panel::Tools) { head - strip + 1. } else { 0. };
        let (bar, pages) = self.render_pdf_parts(width, &[], Some(clear), window, cx);
        let tools = is_open(Panel::Tools).then(|| {
            let shell = div().absolute().top_0().left_0().w_full().flex().flex_col().bg(Theme::bg_body()).shadow(theme::shadow_panel()).occlude().child(header).children(bar);
            ui::fade_in("immersed-tools", shell)
        });
        let nav = is_open(Panel::Nav).then(|| self.render_immersed_nav(strip, window, cx));
        let talk = is_open(Panel::Talk).then(|| self.render_immersed_talk(width, strip, window, cx));
        let mark = if is_open(Panel::Talk) { None } else { self.render_immersed_mark(greeting, cx) };
        // As reading starts, the left edge says what it holds as well.
        let hint = (greeting && !is_open(Panel::Nav)).then(|| ui::fade_in("immersed-hint-nav", div().absolute().left_0().top(relative(0.5)).child(edge_tab("immersed-hint", true, ui::icon("list", 15., Theme::text_secondary()).into_any_element()).on_click(self.on(Cmd::Immersed(Do::Toggle(Panel::Nav)), cx)))));
        let (moved, pressed) = (cx.entity(), cx.entity());
        let listen = canvas(|_, _, _| (), move |_, _, window, _| {
            // Wherever the pointer is, over a panel or the pages: an element only hears the moves over itself.
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                // Held, it selects or drags something, and may come to an edge with it.
                if phase == DispatchPhase::Capture && event.pressed_button.is_none() { moved.update(cx, |this, cx| this.immersed_pointer(event.position, window, cx)) }
            });
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Left { pressed.update(cx, |this, cx| this.immersed_press(event.position, window, cx)) }
            });
        }).absolute().size_full();
        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            // The strip is of the ground the pages lie on: nothing of it is seen but the system's own buttons.
            .bg(Theme::bg_sunken())
            .when(strip > 0., |d| d.child(ui::title_strip()))
            .child(div().flex_1().min_h_0().relative().child(pages))
            .child(listen)
            .children(mark)
            .children(hint)
            .children(tools)
            .children(nav)
            .children(talk)
            // On the strip, over the header's own too: one that went and came back with the header would blink under the pointer, and lose a click.
            .children(shelve)
            .into_any_element()
    }

    /// A panel at a side, from the window's top to its foot; the strip's place at its top is left to the system's buttons.
    fn side_panel(strip: f32, width: f32) -> Div {
        div().absolute().top_0().h_full().w(px(width)).flex().flex_col().bg(Theme::bg_body()).border_color(Theme::line()).shadow(theme::shadow_panel()).occlude().when(strip > 0., |d| d.child(ui::title_strip()))
    }

    fn render_immersed_nav(&mut self, strip: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let width = NAV_W.min(f32::from(window.viewport_size().width));
        let headings = self.headings_shown(cx);
        let pages = self.nav_pages(cx);
        let reading = self.lib.as_ref().is_some_and(|lib| lib.pdf.as_ref().is_some_and(|pdf| matches!(lib.immersed.headings.get(pdf.read(cx).resource_id()), Some(None))));
        let (page, count) = self.lib.as_ref().and_then(|lib| lib.pdf.as_ref()).map_or((0, 0), |pdf| { let pdf = pdf.read(cx); (pdf.current_page(), pdf.page_count()) });
        // With no headings there is one way only, and nothing to choose.
        let choice = if headings.is_some() {
            crate::settings::segmented("immersed-nav", vec![(t("标题"), Cmd::Immersed(Do::Pages(false))), (t("页面"), Cmd::Immersed(Do::Pages(true)))], usize::from(pages), self, cx).into_any_element()
        } else {
            div().text_color(Theme::text_secondary()).child(if reading { t("正在读标题…") } else { t("页面") }).into_any_element()
        };
        let head = div().flex().flex_none().items_center().justify_between().h(text_px(crate::detail::BAR_H)).px(px(12.)).border_b_1().border_color(Theme::line()).text_size(text_px(12.)).child(choice)
            .when(count > 0, |d| d.child(div().text_color(Theme::text_tertiary()).child(format!("{page} / {count}"))));
        let list = match headings.filter(|_| !pages) {
            Some(headings) => {
                let here = self.heading_read(&headings, cx);
                let scroll = self.lib.as_ref().map(|lib| lib.immersed.nav_scroll.clone()).unwrap_or_default();
                let rows = uniform_list("immersed-headings", headings.len(), cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                    range.map(|n| {
                        let heading = &headings[n];
                        let here = here == Some(n);
                        let inset = 12. + 14. * (heading.level.clamp(1, 4) - 1) as f32;
                        let title = ui::one_line(&heading.title);
                        let room = width - inset - 8. - 12. - 30.;
                        let cut = ui::text_width(&title, text_px(13.), window) > room;
                        div().id(("immersed-heading", n)).w_full().h(text_px(30.)).flex().items_center().gap(px(8.)).pl(px(inset)).pr(px(12.)).cursor_pointer().text_size(text_px(13.))
                            .text_color(if here { Theme::accent() } else if heading.level <= 1 { Theme::text() } else { Theme::text_secondary() })
                            .when(heading.level <= 1 || here, |d| d.font_weight(FontWeight::MEDIUM))
                            .hover(|s| s.bg(Theme::hover()))
                            .when(cut, |d| d.tooltip(ui::tip(title.clone())))
                            .on_click(this.on(Cmd::Immersed(Do::Heading(n)), cx))
                            .child(div().flex_1().min_w_0().truncate().child(title))
                            .child(div().flex_none().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(heading.page.to_string()))
                            .into_any_element()
                    }).collect::<Vec<_>>()
                })).track_scroll(scroll.clone()).size_full().py(px(6.));
                div().size_full().relative().child(rows).child(crate::scrollbar::scrollbar("immersed-headings-bar", scroll)).into_any_element()
            }
            None => match self.lib.as_ref().and_then(|lib| lib.pdf.clone()) {
                Some(pdf) => pdf.update(cx, |pdf, cx| pdf.page_column(cx)),
                None => div().into_any_element(),
            },
        };
        let panel = Self::side_panel(strip, width).left_0().border_r_1().child(head).child(div().flex_1().min_h_0().child(list));
        ui::fade_in("immersed-nav-in", panel).into_any_element()
    }

    fn render_immersed_talk(&mut self, width: f32, strip: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let own = self.chat_width(width, window);
        let chat = self.render_chat(Talk::Paper, window, cx);
        let edge = self.render_split_edge(0., cx);
        let panel = Self::side_panel(strip, own).right_0().border_l_1().child(div().flex().flex_col().flex_1().min_h_0().child(chat)).child(edge);
        ui::fade_in("immersed-talk-in", panel).into_any_element()
    }

    /// The mark at the right edge while the conversation is away: how the question asked stands. With none asked there
    /// is nothing, but for the moment reading starts in.
    fn render_immersed_mark(&self, greeting: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let lib = self.lib.as_ref()?;
        let mark = mark_of(lib.talk_now(), lib.immersed.seen, lib.paper_chat.pending.is_some());
        if mark.is_none() && !greeting { return None }
        let picture = match mark {
            Some(Mark::Answering) => ui::spinner("immersed-answering", 15., Theme::text_tertiary()).into_any_element(),
            Some(Mark::Asks) => ui::icon("hand", 15., Theme::accent()).into_any_element(),
            Some(Mark::Failed) => ui::icon("triangle-alert", 15., Theme::danger()).into_any_element(),
            Some(Mark::Ready) => ui::icon("check", 15., Theme::on_accent()).into_any_element(),
            None => ui::icon("sparkle", 15., Theme::text_secondary()).into_any_element(),
        };
        // An id of each: a mark that says something new comes in anew.
        let id = match mark { Some(Mark::Answering) => "immersed-mark-answering", Some(Mark::Asks) => "immersed-mark-asks", Some(Mark::Failed) => "immersed-mark-failed", Some(Mark::Ready) => "immersed-mark-ready", None => "immersed-mark-hint" };
        let tab = edge_tab("immersed-mark", false, picture).when(mark == Some(Mark::Ready), |d| d.bg(Theme::accent()).border_color(Theme::accent())).on_click(self.on(Cmd::Immersed(Do::Toggle(Panel::Talk)), cx));
        Some(ui::fade_in(id, div().absolute().right_0().top(relative(0.5)).child(tab)).into_any_element())
    }
}

/// A small tab standing out from an edge of the window.
fn edge_tab(id: &'static str, left: bool, picture: AnyElement) -> Stateful<Div> {
    div().id(id).flex().items_center().justify_center().w(px(26.)).h(px(44.)).mt(px(-22.)).bg(Theme::bg_body()).border_1().border_color(Theme::line_strong()).cursor_pointer().occlude()
        .map(|d| if left { d.rounded_r(px(12.)).border_l_0() } else { d.rounded_l(px(12.)).border_r_0() })
        .child(picture)
}

#[cfg(test)]
mod tests {
    use super::{Mark, Panel, Room, mark_of, panel_at, settled};

    const ROOM: Room = Room { size: (1400., 900.), strip: 36., takes: [264., 500., 76.] };

    #[test]
    fn a_panel_comes_at_its_edge_and_stays_while_the_pointer_is_over_it() {
        let shut = [false; 3];
        assert_eq!([(700., 400.), (10., 400.), (1390., 400.), (700., 10.)].map(|at| panel_at(at, shut, ROOM)), [None, Some(Panel::Nav), Some(Panel::Talk), Some(Panel::Tools)]);
        // The corners are the window's own buttons': the header, not a side.
        assert_eq!(panel_at((10., 10.), shut, ROOM), Some(Panel::Tools));
        // Away, a panel's place is the page's; open, it is the panel's, its corner too.
        assert_eq!((panel_at((1000., 400.), shut, ROOM), panel_at((1000., 400.), [false, true, false], ROOM)), (None, Some(Panel::Talk)));
        assert_eq!(panel_at((1300., 10.), [false, true, false], ROOM), Some(Panel::Talk));
        // A little past it is not gone from it.
        assert_eq!([270., 290.].map(|x| panel_at((x, 400.), [true, false, false], ROOM)), [Some(Panel::Nav), None]);
        // Without a strip the top's own edge is enough.
        assert_eq!([5., 30.].map(|y| panel_at((700., y), shut, Room { strip: 0., ..ROOM })), [Some(Panel::Tools), None]);
    }

    #[test]
    fn what_is_begun_stays_and_the_rest_goes_with_the_pointer() {
        assert_eq!(settled([true, false, true], None, [false; 3]), [false; 3]);
        assert_eq!(settled([false; 3], Some(Panel::Nav), [false; 3]), [true, false, false]);
        // A question half typed stays while the pointer is at the headings; what is away is not called up by being held.
        assert_eq!(settled([false, true, false], Some(Panel::Nav), [false, true, true]), [true, true, false]);
    }

    #[test]
    fn the_mark_says_how_the_question_stands_until_the_answer_was_seen() {
        let asked = (1, 3, true, false);
        assert_eq!(mark_of(asked, asked, false), Some(Mark::Answering));
        assert_eq!(mark_of(asked, asked, true), Some(Mark::Asks));
        // Answered with the conversation away: as long as before, but no longer under way.
        assert_eq!(mark_of((1, 3, false, false), asked, false), Some(Mark::Ready));
        assert_eq!(mark_of((1, 3, false, true), asked, false), Some(Mark::Failed));
        assert_eq!(mark_of((1, 3, false, false), (1, 3, false, false), false), None);
    }
}
