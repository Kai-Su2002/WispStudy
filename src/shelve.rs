//! 收进文献库: a PDF read from outside (`open_file.rs`) taken into a library. While it is in none, its conversation says
//! so with one button that stays in sight: an icon on the title strip over the pages of reading mode and in the paper's
//! header, and with its name on it on the conversation, in place of 建成文献库 and 绑定. The button, Ctrl/⌘+S and the palette open the same menu: the
//! libraries, the one last taken into first, and 新建文献库…; choosing is the whole of it. A library that holds the paper
//! already asks what becomes of it in 移到文献库's dialog (`transfer.rs`).
//!
//! The conversation goes whole (`Store::shelve`: the paper, its marks, the place it is read at, what was asked), its
//! folder to `removed/`, and the window stands in the library as it stood here, so reading goes on at the same line.
//! 撤销 on the toast puts it back (`Store::unshelve`).
//!
//! A PDF left without it is offered once more, in a toast, when it was worked on: something asked, marked or noted
//! (`glance::worked`), or read for `READ_LONG`. One only looked at goes without a word.

use crate::app::{Cmd, Library, Modal, Page, Tab, Workspace};
use crate::i18n::t;
use crate::menus::{MenuItem, MenuKind, MenuSide};
use crate::pdf::Zoom;
use crate::theme::text_px;
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::time::{Duration, Instant};
use wisp_core::layouts::Layout;
use wisp_core::libraries::{self, LibraryInfo};
use wisp_core::store::Store;
use wisp_core::transfer::Held;

/// Read for this long, a PDF was read and not looked at.
const READ_LONG: Duration = Duration::from_secs(10 * 60);
/// Nothing in the window moved for longer than this: what is over it was not reading.
const LULL: Duration = Duration::from_secs(5 * 60);

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// The button's menu, from the keyboard or the palette.
    Ask,
    /// The same for a conversation left: from the toast that says it is in no library.
    Late(String),
    /// A library chosen: what the conversation holds goes into it.
    Into(String, String),
    /// 新建文献库…: the conversation is made one.
    New(String),
    Undo,
}

/// How long a paper was in front of the person: the time between two drawings of the window while it is the one in
/// front, a long lull counted as `LULL`.
#[derive(Default)]
pub struct Sat {
    spent: Duration,
    /// When it was last drawn, if the window was in front then.
    seen: Option<Instant>,
}

impl Sat {
    fn note(&mut self, now: Instant, in_front: bool) {
        if let Some(seen) = self.seen { self.spent += now.saturating_duration_since(seen).min(LULL) }
        self.seen = in_front.then_some(now);
    }

    /// Whether it was read for long, up to now.
    pub(crate) fn long(&self) -> bool {
        self.spent + self.seen.map_or(Duration::ZERO, |seen| seen.elapsed().min(LULL)) >= READ_LONG
    }

    #[cfg(debug_assertions)]
    pub(crate) fn add(&mut self, minutes: u64) {
        self.spent += Duration::from_secs(minutes * 60);
    }
}

/// The last conversation taken into a library: where it went, and what it takes to put it back.
pub struct Shelved {
    from: String,
    was: String,
    /// Its folder under `removed/`.
    folder: String,
    library: String,
    paper: String,
}

/// How a paper stands in the window, for it to stand so in another library.
struct Standing {
    tab: Tab,
    reading: bool,
    wide: bool,
    /// The zoom it is read at, and the fit papers open at.
    zoom: Option<Zoom>,
    fit: Zoom,
    layout: Option<Layout>,
}

/// The paper of a conversation that is one PDF being read: not yet a library, nothing else in it.
pub(crate) fn read_alone(lib: &Library) -> Option<&str> {
    if !lib.info.draft || lib.info.writing || !lib.writing.manuscripts.is_empty() { return None }
    if lib.exploring.is_some() || lib.refereeing.is_some() || lib.auditing.is_some() || lib.picturing.is_some() { return None }
    let [paper] = lib.papers.as_slice() else { return None };
    // Taken in as a file, not brought by a search of the conversation's.
    if !(paper.source.starts_with("PDF 导入") || paper.source.starts_with(t("PDF 导入"))) { return None }
    lib.pdf_file(&paper.id).map(|_| paper.id.as_str())
}

impl Workspace {
    /// The paper of the conversation on show, when 收进文献库 is what to do with it.
    pub(crate) fn shelvable(&self) -> Option<String> {
        self.lib.as_ref().and_then(read_alone).map(String::from)
    }

    /// Whether `papers`, about to be moved, are that one.
    pub(crate) fn shelving(&self, papers: &[String], copy: bool) -> bool {
        !copy && self.shelvable().is_some_and(|paper| papers == [paper])
    }

    /// The button with its name on it, in the conversation. `id` tells the places it stands in apart; None where there
    /// is nothing to take in.
    pub(crate) fn shelve_button(&self, id: &'static str, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let button = ui::secondary_button(id, t("收进文献库")).h(text_px(28.)).px(px(10.)).text_size(text_px(12.));
        self.shelves_on_click(button, tf!("这篇还不在文献库里。收进去：标注、读到的位置和提问都带着，接着读 {}", "This paper is in no library yet. Add it with its annotations, your place and your questions, and read on {}", self.shelve_key()), cx)
    }

    /// The same over a paper being read: an icon like the two it stands beside, its name on hover.
    pub(crate) fn shelve_icon(&self, id: &'static str, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        self.shelves_on_click(ui::ghost_button(id, Some("book-plus"), None), tf!("收进文献库：标注、读到的位置和提问都带着，接着读 {}", "Add to library, with its annotations, your place and your questions, and read on {}", self.shelve_key()), cx)
    }

    fn shelve_key(&self) -> String {
        crate::shortcuts::pretty(&crate::shortcuts::key_of("shelve", &self.settings.shortcuts))
    }

    fn shelves_on_click(&self, button: Stateful<Div>, tip: String, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        self.shelvable()?;
        let from = self.lib.as_ref()?.info.id.clone();
        let at = self.shelve_at.clone();
        let button = button.relative().occlude().tooltip(ui::tip(tip.trim_end().to_string()))
            // Where it stands, for the menu opened from the keyboard.
            .child(canvas(move |bounds, _, _| at.set(Some(bounds)), |_, _, _, _| {}).absolute().top_0().left_0().size_full());
        Some(if self.shelves().is_empty() { button.on_click(self.on(Cmd::Shelve(Do::New(from)), cx)) } else { button.on_click(self.on_menu(MenuKind::Shelve(from), cx)) })
    }

    fn shelves(&self) -> Vec<LibraryInfo> {
        libraries::shelf(&self.libraries, &self.settings.library_order).into_iter().cloned().collect()
    }

    /// The libraries, the one last taken into first, and a new one.
    pub(crate) fn shelve_menu(&self, from: &str) -> (Vec<MenuItem>, Vec<usize>) {
        let mut shelf = self.shelves();
        // The others keep the home page's order.
        shelf.sort_by_key(|info| info.id != self.settings.shelved_to);
        let mut items: Vec<MenuItem> = shelf.into_iter().map(|info| MenuItem {
            label: ui::one_line(&info.name).into(),
            checked: false,
            note: Some(tn!("{n} 篇", "{n}", info.paper_count, "paper").into()),
            cmd: Cmd::Shelve(Do::Into(from.to_string(), info.id)),
        }).collect();
        let breaks = if items.is_empty() { vec![] } else { vec![items.len()] };
        items.push(MenuItem { label: t("新建文献库…").into(), checked: false, note: None, cmd: Cmd::Shelve(Do::New(from.to_string())) });
        (items, breaks)
    }

    pub(crate) fn shelve_do(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Do::Ask => {
                if self.shelvable().is_none() { return }
                let Some(from) = self.lib.as_ref().map(|lib| lib.info.id.clone()) else { return };
                if self.shelves().is_empty() { return self.shelve_new(from, window, cx) }
                // By the button where one is drawn; with none in sight (the whole screen's pages), at the top right, where it would be.
                let corner = || Bounds::new(point(window.viewport_size().width - px(240.), px(8.)), size(px(1.), px(28.)));
                let by = self.shelve_at.get().unwrap_or_else(corner);
                self.open_menu(MenuKind::Shelve(from), by.origin, cx);
                // The first is the library last taken into: Enter takes it.
                if let Some(menu) = self.menu.as_mut() { (menu.from, menu.active) = (Some((by, MenuSide::Below)), Some(0)) }
            }
            Do::Late(from) => {
                if !self.libraries.iter().any(|info| info.id == from && info.draft) { return }
                if self.shelves().is_empty() { return self.shelve_new(from, window, cx) }
                self.open_menu(MenuKind::Shelve(from), window.mouse_position(), cx);
            }
            Do::Into(from, to) => self.shelve_into(from, to, window, cx),
            Do::New(from) => self.shelve_new(from, window, cx),
            Do::Undo => self.unshelve(window, cx),
        }
    }

    fn shelve_new(&mut self, from: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_on(&from, window, cx) { self.run(Cmd::EditLibrary(from), window, cx) }
    }

    /// The conversation on show with its paper, where it is not already.
    fn read_on(&mut self, from: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.lib.as_ref().is_some_and(|lib| lib.info.id == from) { return true }
        self.open_library(from, window, cx);
        if self.lib.as_ref().is_none_or(|lib| lib.info.id != from) { return false }
        if let Some(paper) = self.shelvable() { self.show_reading(&paper, window, cx) }
        true
    }

    /// A library chosen in the menu: straight in, unless it holds the paper already or has it in its trash, which the dialog says.
    fn shelve_into(&mut self, from: String, to: String, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(source), Some(target)) = (self.libraries.iter().find(|info| info.id == from && info.draft).cloned(), self.libraries.iter().find(|info| info.id == to && !info.draft).cloned()) else { return };
        let held = |theirs: &Store| -> anyhow::Result<bool> {
            let papers: Vec<String> = theirs.list_papers()?.into_iter().map(|paper| paper.id).collect();
            Ok(!Store::open(&target.dir)?.held_papers(theirs, &papers, false)?.is_empty())
        };
        let free = match self.lib.as_ref().filter(|lib| lib.info.id == from) {
            Some(lib) => held(&lib.store),
            None => Store::open(&source.dir).and_then(|theirs| held(&theirs)),
        };
        if matches!(free, Ok(false)) {
            if let Err(why) = self.shelve(&from, &to, Held::Append, window, cx) { self.fail(why, cx) }
            return;
        }
        if !self.read_on(&from, window, cx) { return }
        let Some(paper) = self.shelvable() else { return };
        self.modal_error.clear();
        self.modal = Some(Modal::MoveTo { papers: vec![paper], to: None, copy: false, held: vec![] });
        self.choose_move_target(to);
        cx.notify();
    }

    /// What the conversation `from` holds goes into the library `to`. On show, it is read on there; else the window stays where it is.
    pub(crate) fn shelve(&mut self, from: &str, to: &str, held: Held, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let (Some(source), Some(target)) = (self.libraries.iter().find(|info| info.id == from && info.draft).cloned(), self.libraries.iter().find(|info| info.id == to && !info.draft).cloned()) else { return Ok(()) };
        let on_show = self.lib.as_ref().is_some_and(|lib| lib.info.id == from);
        // What it writes next would be written into a folder put away.
        if self.parked.iter().any(|lib| lib.info.id == from) || (on_show && self.lib.as_ref().is_some_and(|lib| lib.at_work())) { return Err(t("它还在回答或处理，结束后再收进文献库。").into()) }
        let standing = on_show.then(|| self.standing(cx)).flatten();
        // Where it is read at is written first, so that it goes along.
        if let Some(lib) = self.lib.as_mut().filter(|_| on_show) { lib.keep_places(cx) }
        let take = |theirs: &mut Store| -> anyhow::Result<_> {
            let was = theirs.list_papers()?.first().map(|paper| paper.id.clone()).unwrap_or_default();
            Ok((was, Store::open(&target.dir)?.shelve(theirs, held)?))
        };
        let taken = match self.lib.as_mut().filter(|_| on_show) {
            Some(lib) => take(&mut lib.store),
            None => Store::open(&source.dir).and_then(|mut theirs| take(&mut theirs)),
        };
        let (was, taken) = taken.map_err(|err| crate::i18n::phrase(&format!("{err:#}")))?;
        let naming = self.lib.as_ref().is_some_and(|lib| on_show && lib.naming);
        self.modal = None;
        if on_show {
            // Taken in, it is not left without it.
            if let Some(lib) = self.lib.as_mut() { lib.handed = false }
            self.close_library(cx);
        }
        // With no folder to put back there is no way back to offer.
        let folder = match libraries::remove(&self.root, &source) {
            Ok(put) => put.file_name().map(|name| name.to_string_lossy().to_string()),
            Err(err) => { self.fail(format!("{err:#}"), cx); None }
        };
        self.libraries = libraries::list(&self.root);
        self.settings.shelved_to = to.to_string();
        self.save_settings(cx);
        let undo = folder.is_some() && !taken.joined;
        self.shelved = Some(Shelved { from: from.into(), was, folder: folder.unwrap_or_default(), library: to.into(), paper: taken.paper.clone() });
        if let Some(parked) = self.parked.iter_mut().find(|lib| lib.info.id == to) { let _ = parked.reload(); }
        match standing {
            Some(standing) => {
                self.open_library(to, window, cx);
                if self.lib.as_ref().is_some_and(|lib| lib.info.id == to) { self.stand(&taken.paper, standing, window, cx) }
            }
            None if self.lib.as_ref().is_some_and(|lib| lib.info.id == to) => { self.change(cx, |_| Ok(())); }
            None => {}
        }
        let said = if taken.joined { crate::transfer::joined_one(&target.name, held) } else { tf!("已收进「{}」。", "Added to “{}”.", target.name) };
        let back = undo.then(|| (SharedString::from(t("撤销")), Cmd::Shelve(Do::Undo)));
        let next = if on_show { self.to_complete(&taken.paper, naming) } else { Some((t("打开").into(), Cmd::OpenMoved(to.into(), taken.paper, Tab::Pdf, true))) };
        self.say_next(said, back, next, cx);
        Ok(())
    }

    /// 按题目补全, as the paper's own page has it, where nothing is known of the paper but its file and nothing is being looked up.
    fn to_complete(&self, paper: &str, naming: bool) -> Option<(SharedString, Cmd)> {
        let bare = self.lib.as_ref().and_then(|lib| lib.paper(paper)).is_some_and(|p| p.doi.is_empty() && p.pmid.is_empty());
        (bare && !naming).then(|| (t("按题目补全").into(), Cmd::CompletePaper(paper.to_string())))
    }

    fn say_next(&mut self, said: String, first: Option<(SharedString, Cmd)>, second: Option<(SharedString, Cmd)>, cx: &mut Context<Self>) {
        match (first, second) {
            (Some(first), Some(second)) => self.say_with_two(said, first, second, cx),
            (Some((label, cmd)), None) | (None, Some((label, cmd))) => self.say_with(said, label, cmd, cx),
            (None, None) => self.say(said, cx),
        }
    }

    /// 新建文献库… is done: the conversation is the library now. Out of reading, its list of papers is there.
    pub(crate) fn shelved_new(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        (lib.page, lib.handed) = (Page::Papers, false);
        let (id, name, naming, paper) = (lib.info.id.clone(), lib.info.name.clone(), lib.naming, lib.papers.first().map(|p| p.id.clone()).unwrap_or_default());
        self.settings.shelved_to = id;
        self.save_settings(cx);
        let next = self.to_complete(&paper, naming);
        self.say_next(tf!("已收进「{}」。", "Added to “{}”.", name), None, next, cx);
    }

    /// Where the paper of a conversation is now: what was looked up for it meanwhile finds it there.
    pub(crate) fn shelved_as(&self, library: String, paper: String) -> (String, String) {
        match &self.shelved {
            Some(shelved) if shelved.from == library && shelved.was == paper => (shelved.library.clone(), shelved.paper.clone()),
            _ => (library, paper),
        }
    }

    fn unshelve(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Shelved { was, folder, library, paper, .. }) = self.shelved.take() else { return };
        let Some(target) = self.libraries.iter().find(|info| info.id == library).cloned() else { return };
        let on_show = self.lib.as_ref().is_some_and(|lib| lib.info.id == library);
        if self.parked.iter().any(|lib| lib.info.id == library) || (on_show && self.lib.as_ref().is_some_and(|lib| lib.at_work())) { return self.fail(t("文献库还在回答或处理，没有撤销。可以在文献库里把这篇移到回收站。"), cx) }
        // Read there since, it is read on in its conversation; a window gone elsewhere stays where it is.
        let reading = on_show && self.lib.as_ref().is_some_and(|lib| lib.selected.as_deref() == Some(paper.as_str()));
        let standing = reading.then(|| self.standing(cx)).flatten();
        if on_show { self.close_library(cx) }
        let back = libraries::restore(&self.root, &folder).and_then(|info| {
            let done = Store::open(&info.dir).and_then(|mut theirs| Store::open(&target.dir)?.unshelve(&paper, &mut theirs, &was));
            // Not put back whole: the conversation stays away, and the library has the paper.
            if let Err(err) = done { libraries::remove(&self.root, &info)?; return Err(err) }
            Ok(info)
        });
        self.libraries = libraries::list(&self.root);
        match back {
            Ok(info) => {
                match standing {
                    Some(standing) => {
                        self.open_library(&info.id, window, cx);
                        if self.lib.as_ref().is_some_and(|lib| lib.info.id == info.id) { self.stand(&was, standing, window, cx) }
                    }
                    None if on_show => self.open_library(&library, window, cx),
                    None => {}
                }
                self.say(tf!("已撤销：「{}」里没有这篇了，它回到了原来的对话里。", "Undone: it is out of “{}” and back in its own conversation.", target.name), cx);
            }
            Err(err) => {
                if on_show { self.open_library(&library, window, cx) }
                self.fail(format!("{err:#}"), cx)
            }
        }
    }

    fn standing(&self, cx: &App) -> Option<Standing> {
        let lib = self.lib.as_ref()?;
        Some(Standing { tab: lib.tab, reading: lib.reading, wide: lib.wide, zoom: lib.pdf.as_ref().map(|pdf| pdf.read(cx).zoom()), fit: lib.zoom, layout: self.layout_now(cx) })
    }

    /// The paper in the library just opened, as it stood in the one left.
    fn stand(&mut self, paper: &str, standing: Standing, window: &mut Window, cx: &mut Context<Self>) {
        // The viewer opens at the zoom it was left at; the papers after it at the fit.
        if let Some(lib) = self.lib.as_mut() { lib.zoom = standing.zoom.unwrap_or(standing.fit) }
        self.select(Some(paper.to_string()), window, cx);
        self.run(Cmd::SetTab(standing.tab), window, cx);
        if let Some(lib) = self.lib.as_mut() { (lib.reading, lib.wide) = (standing.reading, standing.wide) }
        if let Some(layout) = standing.layout { self.set_layout(layout, window, cx) }
        if let Some(lib) = self.lib.as_mut() { lib.zoom = standing.fit }
        self.immersed_goes_on();
        window.focus(&self.focus);
    }

    /// Once a frame, with a library on show: the time a PDF read from outside is in front of the person.
    pub(crate) fn sat_tend(&mut self, window: &Window) {
        let Some(lib) = self.lib.as_mut().filter(|lib| lib.handed) else { return };
        let in_front = window.is_window_active() && lib.selected.is_some();
        lib.sat.note(Instant::now(), in_front);
    }

    /// A PDF read from outside is being left: worked on and in no library, that is said once (`unshelved_tend`).
    pub(crate) fn left_unshelved(&mut self, lib: &Library) {
        if lib.handed && read_alone(lib).is_some() && (lib.sat.long() || wisp_core::glance::worked(&lib.store)) { self.unshelved = Some(lib.info.id.clone()) }
    }

    /// Once a frame: the offer for a PDF left, when nothing else is being said and its conversation is at rest.
    pub(crate) fn unshelved_tend(&mut self, cx: &mut Context<Self>) {
        if self.unshelved.is_none() || self.toast.is_some() || self.modal.is_some() || self.menu.is_some() { return }
        if self.parked.iter().any(|lib| Some(&lib.info.id) == self.unshelved.as_ref()) { return }
        let Some(id) = self.unshelved.take() else { return };
        // Gone back to, its button is there; removed or made a library meanwhile, there is nothing to offer.
        if self.lib.as_ref().is_some_and(|lib| lib.info.id == id) { return }
        let Some(name) = self.libraries.iter().find(|info| info.id == id && info.draft).map(|info| info.name.clone()) else { return };
        self.say_with(tf!("「{}」还没有收进文献库。", "“{}” is in no library yet.", name), t("收进文献库"), Cmd::Shelve(Do::Late(id)), cx);
        if let Some(toast) = self.toast.as_mut() { toast.asks = true }
    }

    /// The button over the pages of reading mode, on the strip the header comes down over: at the very place the
    /// header has it, so it does not move away under the pointer that goes for it.
    pub(crate) fn render_shelve_strip(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        if window.is_fullscreen() || !ui::custom_titlebar() { return None }
        let button = self.shelve_icon("shelve-strip", cx)?;
        // The header's last two, which hold their places here.
        let space = |id: &'static str, icon| ui::ghost_button(id, Some(icon), None).invisible();
        Some(div().absolute().top_0().right_0().h(px(ui::strip_h())).flex().items_center().gap(px(6.)).pr(px(16.))
            .when(cfg!(target_os = "windows"), |d| d.pr(px(3. * ui::CONTROL_W + 8.)))
            .child(button)
            .child(space("shelve-space-1", "shrink"))
            .child(space("shelve-space-2", "x")))
    }
}

#[cfg(test)]
mod tests {
    use super::{LULL, READ_LONG, Sat};
    use std::time::{Duration, Instant};

    const MINUTE: Duration = Duration::from_secs(60);

    #[test]
    fn time_in_front_is_added_up_and_a_lull_is_not_reading() {
        let start = Instant::now();
        let mut sat = Sat::default();
        for n in 0..=4 { sat.note(start + MINUTE * n, true) }
        assert_eq!(sat.spent, MINUTE * 4);
        // Behind another window for an hour.
        sat.note(start + MINUTE * 5, false);
        sat.note(start + MINUTE * 65, true);
        assert_eq!(sat.spent, MINUTE * 5);
        // Left open in front, and gone for lunch.
        sat.note(start + MINUTE * 125, true);
        assert_eq!(sat.spent, MINUTE * 5 + LULL);
        assert!(sat.spent >= READ_LONG);
    }

    #[test]
    fn a_look_is_not_long() {
        let mut sat = Sat::default();
        assert!(!sat.long());
        sat.spent = READ_LONG - MINUTE;
        assert!(!sat.long());
        sat.spent = READ_LONG;
        assert!(sat.long());
    }
}
