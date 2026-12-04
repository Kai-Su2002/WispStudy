//! PDF 模式 (#514): files put together, their pages one sequence in a grid, which is taken out of, turned, put in
//! another order and saved as a new file; the sheets on the home page open it. There is one surface and no list of
//! functions: 合并 is several files put in, 删页 is taking pages out, 拆分 is saving the chosen ones or every few of them
//! as a file, 压缩 is a tick at the export. The files put in are only read; a result is always a new file
//! (`wisp_core::pdfpages`, which writes them).
//!
//! The sequence (`PdfMode::pages`) is the whole of what is on the page: a file is in it while a page of it is, so taking
//! a file out, or back with ⌘Z, is one change of the sequence like any other. Nothing here is kept on disk; leaving the
//! page with something in it that was not saved keeps it in memory for coming back.

use crate::app::{Cmd, MenuKind, Modal, Workspace};
use crate::context::Nav;
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::menus::MenuItem;
use crate::pdf::{Reply, Request, turn_pixels, worker};
use crate::places::{Choose, Pick as Panel};
use crate::theme::{ACCENTS, Accent, Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, SystemTime};
use wisp_core::pdfpages::{self, Packed, Pick, Sources};

/// A page's place in the grid: how wide it is, the room kept round the page in it, the line with its number, and the gap
/// between two places.
const CELL: f32 = 152.;
const CELL_PAD: f32 = 8.;
const SHEET: f32 = CELL - 2. * CELL_PAD;
const LABEL: f32 = 24.;
const GAP: f32 = 12.;
/// The room at the grid's edges, and how near its top or bottom a page held scrolls it.
const EDGE: f32 = 16.;
const PULL: f32 = 48.;
/// Pages' pictures kept once drawn; those looked at longest ago go first.
const KEEP: usize = 240;
/// Changes that can be taken back.
const STEPS: usize = 100;
/// The widest a file's name is written on its chip, and as much of a name as goes into a result's.
const NAME_W: f32 = 220.;
const STEM: usize = 60;

/// What the page can be told.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// The sheets on the home page.
    Open,
    /// ← 返回, or Esc with nothing left to put away.
    Close,
    /// 添加文件: the panel, then the files (as dropped on the page).
    Ask,
    /// 阅读, of a file put in or of one just saved.
    Read(PathBuf),
    /// A whole file taken out.
    Drop(usize),
    /// What the bar under the grid does with the chosen pages: 移出, 旋转.
    TakeOut,
    Turn,
    /// ⌘Z, and ⇧⌘Z.
    Undo,
    Redo,
    /// 导出时压缩图片.
    Pack,
    /// 每 N 页拆成一个文件…: the dialog with N.
    AskEvery,
    /// An export: the panel that says where to, then the files.
    Export(Way),
}

/// What is saved of the sequence, and as how many files.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    /// All of it as one PDF.
    One,
    /// The chosen pages as one.
    Chosen,
    /// Every so many pages a file.
    Every(usize),
    /// What is left of each file put in, a file each.
    Each,
}

/// A file put in, as it was when its pages were counted.
struct File {
    path: PathBuf,
    name: String,
    bytes: u64,
    changed: Option<SystemTime>,
    sizes: Vec<(f32, f32)>,
    /// The thread that draws its pages (`pdf::worker`); it ends when this does.
    requests: mpsc::Sender<Request>,
}

/// Pages on their way to another place: where the pointer is, and before which place they would land (at the end of its
/// row rather than at the head of the next: the same place, the line drawn where the pointer is).
struct Held {
    at: Point<Pixels>,
    to: Option<(usize, bool)>,
}

/// The page as the window holds it.
pub struct PdfMode {
    /// On show; put away with something in it not yet saved, it is kept.
    open: bool,
    /// Every file put in since the page was opened, those taken out again too: an undone step brings their pages back.
    files: Vec<File>,
    pages: Vec<Pick>,
    chosen: BTreeSet<usize>,
    /// Where a choice with Shift starts, and the place the arrow keys are at.
    anchor: usize,
    cursor: usize,
    undo: Vec<Vec<Pick>>,
    redo: Vec<Vec<Pick>>,
    /// The sequence as it was last saved whole: leaving with it loses nothing.
    saved: Vec<Pick>,
    /// Pages drawn small, by file, page and turn, the latest looked at last in `recent`; those asked for, and those that
    /// cannot be drawn.
    images: HashMap<(usize, usize, u8), Arc<RenderImage>>,
    recent: VecDeque<(usize, usize, u8)>,
    pending: HashSet<(usize, usize)>,
    broken: HashSet<(usize, usize)>,
    /// 选页, and whether what is typed there is no place.
    places: Entity<TextInput>,
    wrong: bool,
    _typed: Subscription,
    scroll: UniformListScrollHandle,
    /// Pages to a row, as last drawn.
    columns: usize,
    /// Where the pointer went down on a page, until it comes up.
    press: Option<(usize, Point<Pixels>)>,
    held: Option<Held>,
    /// Batches of files being read, and whether an export is under way.
    taking: usize,
    exporting: bool,
}

/// How many pages go into a row of a grid `width` wide.
fn columns(width: f32) -> usize {
    (((width - 2. * EDGE + GAP) / (CELL + GAP)).floor() as usize).max(1)
}

/// Before which place something let go of at (`x`, `y`) of the grid's contents lands, and whether that is the end of the
/// pointer's row.
fn landing(x: f32, y: f32, columns: usize, row: f32, count: usize) -> (usize, bool) {
    let rows = count.div_ceil(columns).max(1);
    let at = ((y / row).floor().max(0.) as usize).min(rows - 1);
    let across = (((x + GAP / 2.) / (CELL + GAP) + 0.5).floor().max(0.) as usize).min(columns);
    let to = (at * columns + across).min(count);
    (to, across > 0 && to > at * columns && (across == columns || to == count))
}

/// What a result is called when nobody says: the first file's name, and what was done.
fn result_name(files: &[(usize, &str)], whole: bool, chosen: bool, pack: bool) -> String {
    use crate::i18n::tc;
    let suffix = match files {
        _ if chosen => tc("pdfmode.pages", "选页"),
        [_, _, ..] => tc("pdfmode.merged", "合并"),
        _ if !whole => tc("pdfmode.edited", "整理"),
        _ if pack => tc("pdfmode.compressed", "压缩"),
        _ => tc("pdfmode.copy", "副本"),
    };
    format!("{}_{suffix}", files.first().map_or(String::new(), |(_, name)| stem(name)))
}

fn stem(name: &str) -> String {
    let stem = Path::new(name).file_stem().unwrap_or_default().to_string_lossy().to_string();
    stem.chars().take(STEM).collect::<String>().trim_end().to_string()
}

/// A file to be written: at this path, or under a name of its own in a folder.
enum Target {
    At(PathBuf),
    In(PathBuf, String),
}

/// What came of an export: the files, what they weighed before the pictures were made smaller and after, and why not.
struct Written {
    paths: Vec<PathBuf>,
    before: usize,
    after: usize,
    packed: Option<Packed>,
}

/// A file an export reads, as it was put in.
struct Reads {
    path: PathBuf,
    name: String,
    sizes: Vec<(f32, f32)>,
}

/// Read the files, write the results. The sentence of what went wrong names what is already written.
fn export(files: Vec<Reads>, jobs: Vec<(Target, Vec<Pick>)>, pack: bool) -> Result<Written, String> {
    let mut bytes = vec![];
    for file in &files { bytes.push(std::fs::read(&file.path).map_err(|err| tf!("读不到「{}」：{err}", "Cannot read “{}”: {err}", file.name))?) }
    let sources = Sources::read(bytes).map_err(|err| crate::i18n::phrase(&format!("{err:#}")))?;
    for (at, file) in files.iter().enumerate() {
        if sources.sizes(at) != file.sizes { return Err(tf!("「{}」在放进来之后变了，把它移出再添加一次。", "“{}” has changed since it was added. Take it out and add it again.", file.name)) }
    }
    let mut written = Written { paths: vec![], before: 0, after: 0, packed: None };
    for (target, picks) in jobs {
        let one = || -> anyhow::Result<(PathBuf, usize, usize, Option<Packed>)> {
            let bytes = sources.assemble(&picks)?;
            let before = bytes.len();
            let (bytes, packed) = if pack { let (bytes, packed) = pdfpages::packed(bytes); (bytes, Some(packed)) } else { (bytes, None) };
            let path = match target {
                Target::At(path) => { pdfpages::write(&path, &bytes)?; path }
                Target::In(folder, stem) => pdfpages::write_beside(&folder, &stem, &bytes)?,
            };
            Ok((path, before, bytes.len(), packed))
        };
        let (path, before, after, packed) = one().map_err(|err| {
            let why = crate::i18n::phrase(&format!("{err:#}"));
            if written.paths.is_empty() { why } else { tf!("{why}前面 {} 个文件已经写好，后面的没有写。", "{why} {} files before it are written, those after it are not.", written.paths.len()) }
        })?;
        written.paths.push(path);
        written.before += before;
        written.after += after;
        // One made smaller is worth saying; else why the last was not.
        if written.packed != Some(Packed::Smaller) { written.packed = packed }
    }
    Ok(written)
}

impl PdfMode {
    fn new(cx: &mut Context<Workspace>) -> PdfMode {
        let places = cx.new(|cx| TextInput::new("例如 3-5, 9", cx));
        let typed = cx.subscribe(&places, |this: &mut Workspace, input, event: &InputEvent, cx| {
            if *event != InputEvent::Changed { return }
            let text = input.read(cx).text().to_string();
            let Some(view) = this.pdf_mode.as_mut() else { return };
            match pdfpages::positions(&text, view.pages.len()) {
                Some(chosen) => {
                    (view.chosen, view.wrong) = (chosen, false);
                    if let Some(first) = view.chosen.first().copied() {
                        (view.anchor, view.cursor) = (first, first);
                        view.show(first);
                    }
                }
                // What is chosen stays while a number is half typed.
                None => view.wrong = true,
            }
            cx.notify();
        });
        PdfMode { open: true, files: vec![], pages: vec![], chosen: BTreeSet::new(), anchor: 0, cursor: 0, undo: vec![], redo: vec![], saved: vec![], images: HashMap::new(), recent: VecDeque::new(), pending: HashSet::new(), broken: HashSet::new(), places, wrong: false, _typed: typed, scroll: UniformListScrollHandle::new(), columns: 1, press: None, held: None, taking: 0, exporting: false }
    }

    /// The colour of a file: the libraries', one after another.
    fn colour(file: usize) -> Accent {
        ACCENTS[file % ACCENTS.len()]
    }

    /// The files with a page in the sequence, as they were put in, and how many.
    fn present(&self) -> Vec<(usize, usize)> {
        let mut counts = vec![0; self.files.len()];
        for pick in &self.pages { counts[pick.source] += 1 }
        counts.into_iter().enumerate().filter(|(_, count)| *count > 0).collect()
    }

    /// The sequence becomes another, which can be taken back.
    fn change(&mut self, pages: Vec<Pick>, chosen: BTreeSet<usize>) {
        if pages != self.pages {
            self.undo.push(std::mem::replace(&mut self.pages, pages));
            if self.undo.len() > STEPS { self.undo.remove(0); }
            self.redo.clear();
        }
        self.choose(chosen);
    }

    fn choose(&mut self, chosen: BTreeSet<usize>) {
        let last = self.pages.len().saturating_sub(1);
        self.cursor = chosen.first().copied().unwrap_or(self.cursor).min(last);
        self.anchor = self.cursor;
        self.chosen = chosen;
    }

    fn step(&mut self, back: bool) -> bool {
        let Some(pages) = (if back { self.undo.pop() } else { self.redo.pop() }) else { return false };
        let was = std::mem::replace(&mut self.pages, pages);
        if back { self.redo.push(was) } else { self.undo.push(was) }
        self.choose(BTreeSet::new());
        true
    }

    /// Scroll so that a place is in sight.
    fn show(&self, at: usize) {
        self.scroll.scroll_to_item(at / self.columns.max(1), ScrollStrategy::Center);
    }

    /// The height kept for a page: that of the tallest of the files put in, upright, within reason. A page turned stands
    /// in the same room, so no row moves when one is.
    fn room(&self) -> f32 {
        self.files.iter().flat_map(|file| &file.sizes).map(|(w, h)| SHEET * h / w.max(1.)).fold(0., f32::max).clamp(SHEET * 0.75, SHEET * 1.5)
    }

    /// The size a page is drawn at in its place, turned as it is.
    fn sheet(&self, pick: &Pick, room: f32) -> (f32, f32) {
        let (w, h) = self.files.get(pick.source).and_then(|file| file.sizes.get(pick.page)).copied().unwrap_or((1., 1.));
        let (w, h) = if pick.turn % 2 == 1 { (h, w) } else { (w, h) };
        let scale = (SHEET / w.max(1.)).min(room / h.max(1.));
        (w * scale, h * scale)
    }

    /// The picture of a page, asked for when it is not there. A turned one is made of the upright one at once, so a page
    /// is never blank for having been turned.
    fn image(&mut self, pick: &Pick, room: f32, device: f32) -> Option<Arc<RenderImage>> {
        let key = (pick.source, pick.page, pick.turn % 4);
        let found = self.images.get(&key).cloned().or_else(|| {
            let upright = self.images.get(&(pick.source, pick.page, 0))?;
            let size = upright.size(0);
            let (width, height, bytes) = turn_pixels(key.2, size.width.0 as u32, size.height.0 as u32, upright.as_bytes(0)?.to_vec());
            let image = Arc::new(RenderImage::new(vec![image::Frame::new(image::RgbaImage::from_raw(width, height, bytes)?)]));
            self.images.insert(key, image.clone());
            Some(image)
        });
        if found.is_some() {
            self.recent.retain(|known| *known != key);
            self.recent.push_back(key);
        } else if !self.broken.contains(&(pick.source, pick.page)) && let Some(file) = self.files.get(pick.source) && self.pending.insert((pick.source, pick.page)) {
            let (w, h) = file.sizes.get(pick.page).copied().unwrap_or((1., 1.));
            let _ = file.requests.send(Request::Thumb(pick.page, (SHEET / w.max(1.)).min(room / h.max(1.)) * device, 0));
        }
        found
    }

    /// A picture came from the thread of a file.
    fn receive(&mut self, file: usize, reply: Reply, cx: &mut App) {
        match reply {
            Reply::Thumb(page, _, width, height, bytes) => {
                self.pending.remove(&(file, page));
                match image::RgbaImage::from_raw(width, height, bytes).filter(|_| width > 0 && height > 0) {
                    Some(buffer) => {
                        if let Some(old) = self.images.insert((file, page, 0), Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]))) { cx.drop_image(old, None) }
                        self.recent.retain(|known| *known != (file, page, 0));
                        self.recent.push_back((file, page, 0));
                        while self.recent.len() > KEEP {
                            if let Some(old) = self.recent.pop_front() && let Some(image) = self.images.remove(&old) { cx.drop_image(image, None) }
                        }
                    }
                    None => { self.broken.insert((file, page)); }
                }
            }
            Reply::ThumbSkipped(page) => { self.pending.remove(&(file, page)); }
            // The file went away since it was put in: its pages are blank, and the export says so.
            Reply::Gone(_) | Reply::Failed(_) => {
                let pages = self.files.get(file).map_or(0, |file| file.sizes.len());
                self.broken.extend((0..pages).map(|page| (file, page)));
            }
            _ => {}
        }
    }

    /// Where the pointer is in the grid's contents; none outside of it.
    fn spot(&self, at: Point<Pixels>) -> Option<(f32, f32)> {
        let base = self.scroll.0.borrow().base_handle.clone();
        let bounds = base.bounds();
        if !bounds.contains(&at) { return None }
        let block = self.columns as f32 * (CELL + GAP) - GAP;
        let left = (f32::from(bounds.size.width) - block) / 2.;
        Some((f32::from(at.x - bounds.left()) - left, f32::from(at.y - bounds.top() - base.offset().y) - EDGE))
    }

    fn row_height(&self) -> f32 {
        self.room() + 2. * CELL_PAD + LABEL + GAP
    }

    fn let_go(&mut self, cx: &mut App) {
        for (_, image) in self.images.drain() { cx.drop_image(image, None) }
        self.recent.clear();
    }
}

impl Workspace {
    /// Whether PDF 模式 is what the window shows.
    pub(crate) fn pdf_mode_shown(&self) -> bool {
        self.pdf_mode.as_ref().is_some_and(|view| view.open) && self.lib.is_none() && self.settings_view.is_none() && self.tutorials.is_none() && !self.home.open
    }

    /// Whether it is open over the home page, if under something gone to from it.
    pub(crate) fn pdf_mode_open(&self) -> bool {
        self.pdf_mode.as_ref().is_some_and(|view| view.open)
    }

    pub(crate) fn pdf_mode_do(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Do::Open => {
                self.bell.open = false;
                // One page over the home page at a time.
                if self.collected.is_some() { self.run(Cmd::Collected(crate::collected::Do::Close), window, cx) }
                if self.written.is_some() { self.run(Cmd::Written(crate::written::Do::Close), window, cx) }
                self.home.talks.every = None;
                // From the palette on the assistant's page, which would be drawn over it.
                self.home.open = false;
                match self.pdf_mode.as_mut() {
                    Some(view) => view.open = true,
                    None => self.pdf_mode = Some(PdfMode::new(cx)),
                }
                window.focus(&self.focus);
            }
            Do::Close => {
                window.focus(&self.focus);
                let Some(view) = self.pdf_mode.as_mut() else { return };
                // What was put together and not saved is there when the page is opened again.
                (view.open, view.held, view.press) = (false, None, None);
                view.let_go(cx);
                if view.taking == 0 && !view.exporting && (view.pages.is_empty() || view.pages == view.saved) { self.pdf_mode = None }
            }
            Do::Ask => {
                let picked = self.pick_paths(Panel::PdfPages, Choose::Files, t("添加"), Some(vec!["pdf".into()]), cx);
                cx.spawn_in(window, async move |this, cx| {
                    let Ok(Ok(Some(paths))) = picked.await else { return };
                    this.update(cx, |this, cx| this.pdf_mode_add(paths, cx)).ok();
                })
                .detach();
            }
            Do::Read(path) => self.read_pdf(path, window, cx),
            Do::Drop(file) => {
                let Some(view) = self.pdf_mode.as_mut() else { return };
                let pages = view.pages.iter().filter(|pick| pick.source != file).copied().collect();
                view.change(pages, BTreeSet::new());
            }
            Do::TakeOut => {
                let Some(view) = self.pdf_mode.as_mut().filter(|view| !view.chosen.is_empty()) else { return };
                let pages: Vec<Pick> = view.pages.iter().enumerate().filter(|(at, _)| !view.chosen.contains(at)).map(|(_, pick)| *pick).collect();
                view.change(pages, BTreeSet::new());
                self.pdf_places_clear(cx);
            }
            Do::Turn => {
                let Some(view) = self.pdf_mode.as_mut().filter(|view| !view.chosen.is_empty()) else { return };
                let mut pages = view.pages.clone();
                for at in &view.chosen {
                    if let Some(pick) = pages.get_mut(*at) { pick.turn = (pick.turn + 1) % 4 }
                }
                let chosen = view.chosen.clone();
                view.change(pages, chosen);
            }
            Do::Undo | Do::Redo => {
                let Some(view) = self.pdf_mode.as_mut() else { return };
                if view.step(what == Do::Undo) { self.pdf_places_clear(cx) }
            }
            Do::Pack => {
                self.settings.pdf_pack = !self.settings.pdf_pack;
                self.save_settings(cx);
            }
            Do::AskEvery => {
                if self.pdf_mode.as_ref().is_none_or(|view| view.pages.is_empty() || view.exporting) { return }
                self.modal_subscriptions.clear();
                self.modal_error.clear();
                let every = self.modal_input("1", "1", false, window, cx);
                every.read(cx).focus(window);
                every.update(cx, |input, cx| input.select_range(0..1, cx));
                // How many files that makes is said as the number is typed.
                self.modal_subscriptions.push(cx.subscribe(&every, |_, _, _: &InputEvent, cx| cx.notify()));
                self.modal = Some(Modal::PdfEvery(every));
            }
            Do::Export(way) => self.pdf_mode_ask_where(way, window, cx),
        }
        cx.notify();
    }

    fn pdf_places_clear(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.pdf_mode.as_mut() else { return };
        view.wrong = false;
        view.places.clone().update(cx, |input, cx| input.set_text("", cx));
    }

    /// Files put in, from the panel or dropped on the page: read off the main thread, their pages after those there are.
    /// What is no PDF, cannot be parsed or is protected is not put in, and said by name.
    pub(crate) fn pdf_mode_add(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some(view) = self.pdf_mode.as_mut() else { return };
        // A folder stands for the PDFs in it.
        let paths: Vec<PathBuf> = paths.into_iter().flat_map(|path| if path.is_dir() { wisp_core::import::folder_pdfs(&path).into_iter().map(|(path, _)| path).collect() } else { vec![path] }).collect();
        if paths.is_empty() { return self.fail(t("没有可以放进来的 PDF。"), cx) }
        view.taking += 1;
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            paths.into_iter().map(|path| {
                let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
                let read = || -> Result<(u64, Option<SystemTime>, Vec<(f32, f32)>), String> {
                    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) { return Err(t("不是 PDF 文件。").into()) }
                    let data = std::fs::read(&path).map_err(|err| tf!("读不到文件：{err}", "The file cannot be read: {err}"))?;
                    let changed = std::fs::metadata(&path).and_then(|meta| meta.modified()).ok();
                    let sizes = pdfpages::look(&data).map_err(|err| crate::i18n::phrase(&format!("{err:#}")))?.sizes;
                    Ok((data.len() as u64, changed, sizes))
                };
                let read = read();
                (path, name, read)
            }).collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let read = work.await;
            this.update(cx, |this, cx| {
                let Some(view) = this.pdf_mode.as_mut() else { return };
                view.taking -= 1;
                let (mut pages, mut refused) = (view.pages.clone(), vec![]);
                for (path, name, read) in read {
                    let (bytes, changed, sizes) = match read {
                        Ok(read) => read,
                        Err(why) => { refused.push((name, why)); continue }
                    };
                    let count = sizes.len();
                    // A file put in before, as it still is: its pages once more.
                    let known = view.files.iter().position(|file| file.path == path && file.bytes == bytes && file.changed == changed);
                    let file = known.unwrap_or_else(|| {
                        let at = view.files.len();
                        let (requests, request_rx) = mpsc::channel();
                        let (reply_tx, replies) = async_channel::unbounded();
                        let drawn = path.clone();
                        std::thread::Builder::new().name("pdf-mode".into()).spawn(move || worker(drawn, request_rx, reply_tx)).ok();
                        cx.spawn(async move |this, cx| {
                            while let Ok(reply) = replies.recv().await {
                                let heard = this.update(cx, |this, cx| {
                                    let Some(view) = this.pdf_mode.as_mut() else { return false };
                                    view.receive(at, reply, cx);
                                    cx.notify();
                                    true
                                });
                                if !heard.unwrap_or(false) { break }
                            }
                        })
                        .detach();
                        view.files.push(File { path, name, bytes, changed, sizes, requests });
                        at
                    });
                    pages.extend((0..count).map(|page| Pick { source: file, page, turn: 0 }));
                }
                let chosen = view.chosen.clone();
                view.change(pages, chosen);
                match refused.as_slice() {
                    [] => {}
                    [(name, why)] => this.fail(tf!("「{name}」没有放进来：{why}", "“{name}” was not added: {why}"), cx),
                    [(_, why), ..] => {
                        let names: Vec<String> = refused.iter().take(4).map(|(name, _)| tf!("「{name}」", "“{name}”")).collect();
                        let names = names.join(if crate::i18n::is_english() { ", " } else { "" });
                        this.fail(tf!("{} 个文件没有放进来：{names}。第一个的原因：{why}", "{} files were not added: {names}. The first: {why}", refused.len()), cx)
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The panel of an export: a name for one file, a folder for several.
    fn pdf_mode_ask_where(&mut self, way: Way, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.pdf_mode.as_ref().filter(|view| !view.pages.is_empty() && !view.exporting) else { return };
        if way == Way::Chosen && view.chosen.is_empty() { return }
        let first = view.files[view.pages[0].source].path.parent().map(Path::to_path_buf).unwrap_or_default();
        match way {
            Way::One | Way::Chosen => {
                let name = format!("{}.pdf", self.pdf_mode_name(way));
                let picked = self.pick_new_path(Panel::PdfPagesOut, &first, &name, cx);
                cx.spawn_in(window, async move |this, cx| {
                    let Ok(Ok(Some(path))) = picked.await else { return };
                    this.update(cx, |this, cx| this.pdf_mode_export(way, path, cx)).ok();
                })
                .detach();
            }
            Way::Every(_) | Way::Each => {
                self.modal = None;
                let picked = self.pick_paths(Panel::PdfPagesOut, Choose::Folder, t("存到这里"), None, cx);
                cx.spawn_in(window, async move |this, cx| {
                    let Ok(Ok(Some(paths))) = picked.await else { return };
                    let Some(folder) = paths.into_iter().next() else { return };
                    this.update(cx, |this, cx| this.pdf_mode_export(way, folder, cx)).ok();
                })
                .detach();
            }
        }
    }

    /// The name a result of these pages is offered under, without `.pdf`.
    fn pdf_mode_name(&self, way: Way) -> String {
        let Some(view) = self.pdf_mode.as_ref() else { return String::new() };
        let picks: Vec<Pick> = if way == Way::Chosen { view.chosen.iter().filter_map(|at| view.pages.get(*at).copied()).collect() } else { view.pages.clone() };
        self.pdf_name_of(&picks, way == Way::Chosen)
    }

    fn pdf_name_of(&self, picks: &[Pick], chosen: bool) -> String {
        let Some(view) = self.pdf_mode.as_ref() else { return String::new() };
        let mut files: Vec<(usize, &str)> = vec![];
        for pick in picks {
            if !files.iter().any(|(file, _)| *file == pick.source) { files.push((pick.source, &view.files[pick.source].name)) }
        }
        let whole = files.first().is_some_and(|(file, _)| picks.iter().copied().eq((0..view.files[*file].sizes.len()).map(|page| Pick { source: *file, page, turn: 0 })));
        result_name(&files, whole, chosen, self.settings.pdf_pack)
    }

    /// Write what `way` says to `to`, a file's path or a folder, off the main thread; what came of it is said with the ways on from it.
    pub(crate) fn pdf_mode_export(&mut self, way: Way, to: PathBuf, cx: &mut Context<Self>) {
        let Some(view) = self.pdf_mode.as_ref().filter(|view| !view.pages.is_empty() && !view.exporting) else { return };
        let chosen: Vec<Pick> = view.chosen.iter().filter_map(|at| view.pages.get(*at).copied()).collect();
        let jobs: Vec<(Target, Vec<Pick>)> = match way {
            Way::One | Way::Chosen => {
                let to = if to.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) { to } else { PathBuf::from(format!("{}.pdf", to.display())) };
                let sources: Vec<PathBuf> = view.files.iter().map(|file| file.path.clone()).collect();
                if pdfpages::is_source(&to, &sources) { return self.fail(t("不能存在放进来的文件上：原文件不改动，请换一个名字或位置。"), cx) }
                vec![(Target::At(to), if way == Way::One { view.pages.clone() } else { chosen })]
            }
            Way::Every(every) => {
                let parts = pdfpages::split(&view.pages, every);
                let (stem, digits) = (stem(&view.files[view.pages[0].source].name), parts.len().to_string().len());
                parts.into_iter().enumerate().map(|(n, picks)| (Target::In(to.clone(), format!("{stem}_{:0digits$}", n + 1)), picks)).collect()
            }
            Way::Each => pdfpages::by_source(&view.pages).into_iter().map(|(_, picks)| (Target::In(to.clone(), self.pdf_name_of(&picks, false)), picks)).collect(),
        };
        if jobs.iter().all(|(_, picks)| picks.is_empty()) { return }
        // Only the files a page is taken from are read again, and the picks name them by their place among those.
        let used: BTreeSet<usize> = jobs.iter().flat_map(|(_, picks)| picks.iter().map(|pick| pick.source)).collect();
        let place: HashMap<usize, usize> = used.iter().enumerate().map(|(at, file)| (*file, at)).collect();
        let files: Vec<Reads> = used.iter().map(|file| &view.files[*file]).map(|file| Reads { path: file.path.clone(), name: file.name.clone(), sizes: file.sizes.clone() }).collect();
        let jobs = jobs.into_iter().map(|(target, picks)| (target, picks.into_iter().map(|pick| Pick { source: place[&pick.source], ..pick }).collect())).collect();
        let (pages, pack) = (view.pages.clone(), self.settings.pdf_pack);
        if let Some(view) = self.pdf_mode.as_mut() { view.exporting = true }
        cx.notify();
        let work = cx.background_executor().spawn(async move { std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| export(files, jobs, pack))).unwrap_or_else(|_| Err(t("导出时出了错，没有存下来。").into())) });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            this.update(cx, |this, cx| {
                if let Some(view) = this.pdf_mode.as_mut() {
                    view.exporting = false;
                    if done.is_ok() && way != Way::Chosen { view.saved = pages }
                    // Left while it was written, with nothing more to keep.
                    if !view.open && view.pages == view.saved { this.pdf_mode = None }
                }
                match done {
                    Ok(written) => this.pdf_mode_said(written, cx),
                    Err(why) => this.fail(why, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn pdf_mode_said(&mut self, written: Written, cx: &mut Context<Self>) {
        let Some(first) = written.paths.first().cloned() else { return };
        let mb = |bytes: usize| wisp_core::model::file_size(bytes as u64);
        let sizes = match &written.packed {
            Some(Packed::Smaller) => tf!("：{} → {}", ": {} → {}", mb(written.before), mb(written.after)),
            Some(Packed::Same) => t("。图片没有什么可压缩的，保持原样").into(),
            Some(Packed::Failed(why)) => tf!("，但没有压缩：{}", ", but not compressed: {}", crate::i18n::phrase(why)),
            None => String::new(),
        };
        let name = |path: &Path| path.file_name().unwrap_or_default().to_string_lossy().to_string();
        let reveal = (ui::reveal_label().into(), Cmd::RevealPath(first.clone()));
        if written.paths.len() == 1 {
            let said = tf!("已存为「{}」{sizes}", "Saved as “{}”{sizes}", name(&first));
            self.say_with_two(said, (t("打开阅读").into(), Cmd::PdfMode(Do::Read(first))), reveal, cx)
        } else {
            let folder = first.parent().map(name).unwrap_or_default();
            let said = tf!("已在「{folder}」里存为 {} 个文件{sizes}", "Saved as {} files in “{folder}”{sizes}", written.paths.len());
            self.say_with(said, reveal.0, reveal.1, cx)
        }
    }

    /// The menus of the page: 导出…, a file's chip, the chosen pages.
    pub(crate) fn pdf_mode_menu(&self, kind: &MenuKind) -> (Vec<MenuItem>, Vec<usize>) {
        let item = |label: SharedString, cmd: Cmd| MenuItem { label, checked: false, note: None, cmd };
        let Some(view) = self.pdf_mode.as_ref() else { return (vec![], vec![]) };
        match kind {
            MenuKind::PdfExport => {
                let mut items = vec![item(t("存成一个 PDF…").into(), Cmd::PdfMode(Do::Export(Way::One))), item(t("每 N 页拆成一个文件…").into(), Cmd::PdfMode(Do::AskEvery))];
                if view.present().len() > 1 { items.push(item(t("每份来源文件各存一份…").into(), Cmd::PdfMode(Do::Export(Way::Each)))) }
                (items, vec![])
            }
            MenuKind::PdfFile(file) => {
                let Some(path) = view.files.get(*file).map(|file| file.path.clone()) else { return (vec![], vec![]) };
                (vec![item(crate::i18n::tc("pdfmode.read", "阅读").to_string().into(), Cmd::PdfMode(Do::Read(path.clone()))), item(ui::reveal_label().into(), Cmd::RevealPath(path)), item(t("移出").into(), Cmd::PdfMode(Do::Drop(*file)))], vec![2])
            }
            _ => (vec![item(t("旋转").into(), Cmd::PdfMode(Do::Turn)), item(t("只导出这几页…").into(), Cmd::PdfMode(Do::Export(Way::Chosen))), item(t("移出").into(), Cmd::PdfMode(Do::TakeOut))], vec![2]),
        }
    }

    /// A click on a page. Alone it chooses that page only; with ⌘ / Ctrl the page joins the chosen ones or leaves them;
    /// with Shift every page from where the choosing started to this one.
    fn pdf_page_click(&mut self, at: usize, keys: Modifiers, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.pdf_mode.as_mut().filter(|view| at < view.pages.len()) else { return };
        if keys.shift {
            let from = view.anchor.min(view.pages.len() - 1);
            view.chosen = (from.min(at)..=from.max(at)).collect();
            view.cursor = at;
        } else if keys.secondary() {
            if !view.chosen.remove(&at) { view.chosen.insert(at); }
            (view.anchor, view.cursor) = (at, at);
        } else {
            view.choose(BTreeSet::from([at]));
        }
        self.pdf_places_clear(cx);
        // The keyboard is the grid's, for ⌘A, Delete and Esc.
        window.focus(&self.focus);
        cx.notify();
    }

    /// The keys of a grid: the arrows go from page to page as a click does, Shift with ↑ ↓ reaches a row further, ⌘A
    /// chooses all and Delete takes the chosen ones out.
    pub(crate) fn pdf_mode_nav(&mut self, nav: Nav, cx: &mut Context<Self>) {
        let Some(view) = self.pdf_mode.as_mut().filter(|view| !view.pages.is_empty()) else { return };
        let (last, columns) = (view.pages.len() - 1, view.columns.max(1));
        let page = columns * ((f32::from(view.scroll.0.borrow().base_handle.bounds().size.height) / view.row_height()).floor() as usize).max(1);
        let from = view.cursor.min(last);
        let to = match nav {
            Nav::MarkAll => {
                view.chosen = (0..=last).collect();
                self.pdf_places_clear(cx);
                return cx.notify();
            }
            Nav::Trash | Nav::Open => {
                if nav == Nav::Trash && !view.chosen.is_empty() {
                    let pages: Vec<Pick> = view.pages.iter().enumerate().filter(|(at, _)| !view.chosen.contains(at)).map(|(_, pick)| *pick).collect();
                    view.change(pages, BTreeSet::new());
                    self.pdf_places_clear(cx);
                }
                return cx.notify();
            }
            // Not heard here (`Workspace::picture_moves`).
            Nav::MarkLeft | Nav::MarkRight => return,
            // The first key lands on the page the keyboard was last at.
            _ if view.chosen.is_empty() => from,
            Nav::Left => from.saturating_sub(1),
            Nav::Right => from + 1,
            Nav::Up | Nav::MarkUp => from.checked_sub(columns).unwrap_or(from),
            Nav::Down | Nav::MarkDown => if from + columns <= last { from + columns } else { from },
            Nav::PageUp => from.checked_sub(page).unwrap_or(from % columns),
            Nav::PageDown => from + page,
            Nav::First => 0,
            Nav::Last => last,
        }
        .min(last);
        if matches!(nav, Nav::MarkUp | Nav::MarkDown) {
            let anchor = view.anchor.min(last);
            view.chosen = (anchor.min(to)..=anchor.max(to)).collect();
            view.cursor = to;
        } else {
            view.choose(BTreeSet::from([to]));
        }
        view.scroll.scroll_to_item(to / columns, ScrollStrategy::Top);
        self.pdf_places_clear(cx);
        cx.notify();
    }

    /// Esc on the page, one layer at a time (design.md rule 53): pages held are put down where they were, the field gives
    /// the keyboard back, what is chosen is let go, then the page is left.
    pub(crate) fn pdf_mode_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.pdf_mode.as_mut() else { return };
        if view.held.take().is_some() {
            view.press = None;
        } else if view.places.focus_handle(cx).is_focused(window) {
            window.focus(&self.focus);
        } else if !view.chosen.is_empty() {
            view.chosen.clear();
            self.pdf_places_clear(cx);
        } else {
            self.run(Cmd::PdfMode(Do::Close), window, cx);
        }
        cx.notify();
    }

    /// The pointer moved over the grid with the button down on a page: past a few pixels the chosen pages are held, or
    /// that page alone when it is none of them.
    fn pdf_page_drag(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(view) = self.pdf_mode.as_mut() else { return };
        let Some((at, from)) = view.press else { return };
        if event.pressed_button != Some(MouseButton::Left) { return view.press = None }
        let moved = event.position - from;
        if view.held.is_some() || f32::from(moved.x).abs().max(f32::from(moved.y).abs()) < 4. || view.exporting { return }
        if !view.chosen.contains(&at) { view.choose(BTreeSet::from([at])) }
        view.held = Some(Held { at: event.position, to: None });
        self.pdf_places_clear(cx);
        self.pdf_page_move(event.position, cx);
        // Held near the grid's top or bottom, it scrolls, also while the pointer is still.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(16)).await;
                let on = this.update(cx, |this, cx| {
                    let Some(view) = this.pdf_mode.as_ref() else { return false };
                    let Some(held) = view.held.as_ref() else { return false };
                    let base = view.scroll.0.borrow().base_handle.clone();
                    let (bounds, at) = (base.bounds(), held.at);
                    let (over, under) = (f32::from(bounds.top()) + PULL - f32::from(at.y), f32::from(at.y) - f32::from(bounds.bottom()) + PULL);
                    let by = if over > 0. { over.min(PULL) / 4. } else if under > 0. { -under.min(PULL) / 4. } else { return true };
                    let offset = base.offset();
                    let y = (f32::from(offset.y) + by).clamp(-f32::from(base.max_offset().height), 0.);
                    if (y - f32::from(offset.y)).abs() > 0.1 {
                        base.set_offset(point(offset.x, px(y)));
                        this.pdf_page_move(at, cx);
                    }
                    true
                });
                if !on.unwrap_or(false) { break }
            }
        })
        .detach();
    }

    /// The pages held follow the pointer, and the line shows where they would land.
    fn pdf_page_move(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(view) = self.pdf_mode.as_mut() else { return };
        let to = view.spot(at).map(|(x, y)| landing(x, y, view.columns, view.row_height(), view.pages.len()));
        if let Some(held) = view.held.as_mut() { (held.at, held.to) = (at, to) }
        cx.notify();
    }

    fn pdf_page_drop(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.pdf_mode.as_mut() else { return };
        view.press = None;
        if let Some((to, _)) = view.held.take().and_then(|held| held.to) {
            let (pages, chosen) = pdfpages::moved(&view.pages, &view.chosen, to);
            view.change(pages, chosen.collect());
        }
        cx.notify();
    }

    /// While pages are held, a layer over the whole window hears the pointer; the first of them is drawn beside it, with
    /// how many there are.
    pub(crate) fn render_page_layer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.pdf_mode_shown() { return None }
        let view = self.pdf_mode.as_mut()?;
        let at = view.held.as_ref()?.at;
        let (count, room, device) = (view.chosen.len(), view.room(), window.scale_factor());
        let pick = *view.pages.get(*view.chosen.first()?)?;
        let (w, h) = view.sheet(&pick, room);
        let image = view.image(&pick, room, device);
        let (w, h) = (w * 0.6, h * 0.6);
        let sheet = div().absolute().left(at.x + px(10.)).top(at.y + px(12.)).w(px(w)).h(px(h)).opacity(0.9).bg(gpui::white()).border_1().border_color(Theme::accent()).shadow(crate::theme::shadow_panel()).children(image.map(|image| img(image).w(px(w - 2.)).h(px(h - 2.))));
        let badge = div().absolute().left(at.x + px(10. + w - 12.)).top(at.y + px(2.)).flex().items_center().justify_center().h(text_px(20.)).min_w(text_px(20.)).px(px(6.)).rounded_full().bg(Theme::accent()).text_color(Theme::on_accent()).text_size(text_px(12.)).font_weight(FontWeight::MEDIUM).child(count.to_string());
        Some(
            div().id("pdf-page-layer").absolute().top_0().left_0().size_full().occlude().cursor(CursorStyle::ClosedHand)
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                    // Let go outside of the window: put down where it was last seen to land.
                    if event.pressed_button == Some(MouseButton::Left) { this.pdf_page_move(event.position, cx) } else { this.pdf_page_drop(cx) }
                }))
                .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.pdf_page_drop(cx)))
                .child(sheet)
                .when(count > 1, |d| d.child(badge))
                .into_any_element(),
        )
    }

    pub(crate) fn render_pdf_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(view) = self.pdf_mode.as_mut() else { return div().into_any_element() };
        let width = f32::from(window.viewport_size().width);
        view.columns = columns(width);
        let empty = view.pages.is_empty();
        let back = ui::title_strip().when(!ui::custom_titlebar(), |d| d.h(text_px(28.))).pl(px(10. + ui::traffic_lights_width())).child(ui::ghost_button("pdf-mode-back", Some("arrow-left"), Some(t("返回").into())).occlude().on_click(self.on(Cmd::PdfMode(Do::Close), cx)));
        let view = self.pdf_mode.as_ref().expect("looked at just now");
        let exporting = view.exporting;
        let head = ui::column_head()
            .gap(px(8.))
            .child(div().flex_1().min_w_0().text_size(text_px(ui::HEAD_TITLE)).font_weight(FontWeight::SEMIBOLD).child("PDF"))
            .child(ui::ghost_button("pdf-mode-add", Some("plus"), Some(t("添加文件").into())).on_click(self.on(Cmd::PdfMode(Do::Ask), cx)))
            .child(ui::primary_button("pdf-mode-export", t("导出…")).when(empty || exporting, |d| d.opacity(0.4).cursor_default()).when(!empty && !exporting, |d| d.on_click(self.on_menu(MenuKind::PdfExport, cx))));
        let body = if empty { self.pdf_mode_empty(cx) } else { self.pdf_mode_pages(window, cx) };
        div()
            .id("pdf-mode")
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .bg(Theme::bg_body())
            .child(back.mt(px(Self::corner_top())))
            .child(head)
            .child(body)
            .when(!empty, |d| d.child(self.pdf_mode_foot(cx)))
            .into_any_element()
    }

    /// Nothing put in yet: the whole page is the place to put files, and says what can be done with them.
    fn pdf_mode_empty(&self, cx: &mut Context<Self>) -> AnyElement {
        let entry = |name: &'static str, words: &'static str| div().flex().gap(px(12.)).child(div().flex_none().w(text_px(76.)).font_weight(FontWeight::MEDIUM).child(t(name))).child(div().min_w_0().text_color(Theme::text_secondary()).child(t(words)));
        let reading = self.pdf_mode.as_ref().is_some_and(|view| view.taking > 0);
        div()
            .id("pdf-mode-empty")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .items_center()
            .justify_center()
            .gap(px(28.))
            .p(px(24.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10.))
                    .child(ui::icon("files", 34., Theme::text_placeholder()))
                    .child(div().text_size(text_px(16.)).child(if reading { t("正在读取文件…") } else { t("把 PDF 拖到这里") }))
                    .child(div().id("pdf-mode-pick").px(px(6.)).py(px(2.)).rounded(px(6.)).cursor_pointer().text_color(Theme::accent()).hover(|s| s.bg(Theme::hover())).child(t("或选择文件…")).on_click(self.on(Cmd::PdfMode(Do::Ask), cx))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .max_w(px(520.))
                    .gap(px(10.))
                    .child(entry("合并", "放进几个文件，排好顺序再导出。"))
                    .child(entry("拆分", "选中几页单独导出，或每几页一份。"))
                    .child(entry("删页、旋转", "选中页面移出或转正。"))
                    .child(entry("压缩", "导出时把过大的图片缩小。")),
            )
            .child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(t("原文件不会被改动，结果总是另存为新文件。")))
            .into_any_element()
    }

    /// The files, the grid, and the bar of what is done with the chosen pages.
    fn pdf_mode_pages(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(view) = self.pdf_mode.as_ref() else { return div().into_any_element() };
        let chips: Vec<AnyElement> = view.present().into_iter().map(|(file, count)| {
            let (one, total) = (&view.files[file], view.files[file].sizes.len());
            let pages = if count == total { tn!("{n} 页", "{n}", count, "page") } else { tf!("{count} / {total} 页", "{count} of {total} pages") };
            div()
                .id(("pdf-file", file))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .h(text_px(28.))
                .pl(px(10.))
                .pr(px(3.))
                .rounded_full()
                .bg(Theme::bg_sunken())
                .text_size(text_px(12.))
                .cursor_pointer()
                .hover(|s| s.bg(Theme::pressed()))
                .tooltip(ui::tip(one.path.display().to_string()))
                .on_click(self.on_menu(MenuKind::PdfFile(file), cx))
                .on_mouse_down(MouseButton::Right, self.on_context(MenuKind::PdfFile(file), cx))
                .child(div().flex_none().size(px(8.)).rounded_full().bg(PdfMode::colour(file).strong()))
                .child(div().max_w(text_px(NAME_W)).truncate().child(ui::one_line(&one.name)))
                .child(div().flex_none().text_color(Theme::text_tertiary()).child(pages))
                .child(div().flex_none().text_color(Theme::text_tertiary()).child(wisp_core::model::file_size(one.bytes)))
                .child(div().id(("pdf-file-out", file)).flex().flex_none().items_center().justify_center().size(text_px(22.)).rounded_full().hover(|s| s.bg(Theme::hover())).child(ui::icon("x", 12., Theme::text_tertiary())).tooltip(ui::tip(t("移出"))).on_click(self.on_alone(Cmd::PdfMode(Do::Drop(file)), cx)))
                .into_any_element()
        }).collect();
        let focused = view.places.focus_handle(cx).is_focused(window);
        let edge = if view.wrong { Theme::danger() } else if focused { Theme::accent() } else { Theme::line_strong() };
        let field = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .text_size(text_px(12.))
            .child(div().text_color(Theme::text_secondary()).child(t("选页")))
            .child(div().flex().items_center().w(px(120.)).h(text_px(28.)).px(px(8.)).rounded(px(7.)).border_1().border_color(edge).bg(Theme::bg_body()).child(view.places.clone()));
        let files = div().flex().flex_none().items_start().gap(px(16.)).px(px(16.)).py(px(10.)).border_b_1().border_color(Theme::line())
            .child(div().id("pdf-files").flex().flex_1().flex_wrap().min_w_0().max_h(text_px(98.)).overflow_y_scroll().gap(px(6.)).children(chips))
            .child(field);

        let rows = view.pages.len().div_ceil(view.columns);
        // The list counts its padding at the top twice: the first row stands `EDGE` down, as `spot` has it.
        let list = uniform_list("pdf-pages", rows, cx.processor(|this, range: Range<usize>, window, cx| this.pdf_page_rows(range, window, cx))).track_scroll(view.scroll.clone()).size_full().pt(px(EDGE / 2.));
        let grid = div()
            .id("pdf-grid")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(Theme::bg_sunken())
            // A press beside the pages lets go of those chosen; one on a page was heard by the page first.
            .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, window, cx| {
                window.focus(&this.focus);
                let Some(view) = this.pdf_mode.as_mut() else { return };
                if view.press.is_some_and(|(_, at)| at == event.position) || event.modifiers.modified() { return }
                (view.press, view.chosen) = (None, BTreeSet::new());
                this.pdf_places_clear(cx);
                cx.notify();
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| this.pdf_page_drag(event, cx)))
            .child(list)
            .child(crate::scrollbar::scrollbar("pdf-pages-bar", view.scroll.clone()));

        let chosen = view.chosen.len();
        // The room is there with nothing chosen too, so the grid does not move when something is.
        let bar = div().flex().flex_none().items_center().gap(px(4.)).h(text_px(46.)).px(px(16.)).border_t_1().border_color(Theme::line()).when(chosen > 0, |d| {
            d.child(div().mr(px(10.)).font_weight(FontWeight::MEDIUM).child(tn!("已选 {n} 页", "{n} chosen", chosen, "page")))
                .child(ui::ghost_button("pdf-turn", Some("rotate-cw-square"), Some(t("旋转").into())).tooltip(ui::tip(t("顺时针转 90°"))).on_click(self.on(Cmd::PdfMode(Do::Turn), cx)))
                .child(ui::ghost_button("pdf-export-chosen", Some("export"), Some(t("只导出这几页…").into())).on_click(self.on(Cmd::PdfMode(Do::Export(Way::Chosen)), cx)))
                .child(ui::ghost_button("pdf-take-out", None, Some(t("移出").into())).text_color(Theme::danger()).on_click(self.on(Cmd::PdfMode(Do::TakeOut), cx)))
                .child(div().flex_1())
                .child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(tf!("{} 撤销", "{} undoes", crate::shortcuts::pretty("secondary-z"))))
        });
        div().flex().flex_col().flex_1().min_h_0().w_full().child(files).child(grid).child(bar).into_any_element()
    }

    /// The rows of the grid in view: each page small, under it the dot of its file and its place.
    fn pdf_page_rows(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let device = window.scale_factor();
        let Some(view) = self.pdf_mode.as_mut() else { return vec![] };
        let (room, columns) = (view.room(), view.columns);
        let landing = view.held.as_ref().and_then(|held| held.to);
        let mut rows = vec![];
        for row in range {
            let mut cells = vec![];
            for at in row * columns..((row + 1) * columns).min(view.pages.len()) {
                let pick = view.pages[at];
                let (w, h) = view.sheet(&pick, room);
                let image = view.image(&pick, room, device);
                let broken = view.broken.contains(&(pick.source, pick.page));
                let chosen = view.chosen.contains(&at);
                let name = view.files[pick.source].name.clone();
                let line = |right: bool| div().absolute().top(px(0.)).when(right, |d| d.right(px(-GAP / 2. - 1.5))).when(!right, |d| d.left(px(-GAP / 2. - 1.5))).w(px(3.)).h(px(room + 2. * CELL_PAD)).rounded_full().bg(Theme::accent());
                let sheet = div().flex().items_center().justify_center().w(px(w)).h(px(h)).bg(gpui::white()).border_1().border_color(if chosen { Theme::accent() } else { Theme::line_strong() }).overflow_hidden()
                    .children(image.map(|image| img(image).w(px(w - 2.)).h(px(h - 2.))))
                    .when(broken, |d| d.child(ui::icon("image-broken", 18., Theme::text_tertiary())));
                cells.push(
                    div()
                        .id(("pdf-page", at))
                        .relative()
                        .flex()
                        .flex_none()
                        .flex_col()
                        .items_center()
                        .w(px(CELL))
                        .rounded(px(8.))
                        .when(chosen, |d| d.bg(Theme::selection()))
                        .when(!chosen && view.held.is_none(), |d| d.hover(|s| s.bg(Theme::hover())))
                        // Those on their way stay where they are, faded, until they are put down.
                        .when(chosen && view.held.is_some(), |d| d.opacity(0.4))
                        .tooltip(ui::tip(tf!("{name} · 第 {} 页", "{name} · page {}", pick.page + 1)))
                        .on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &MouseDownEvent, _, _| {
                            if let Some(view) = this.pdf_mode.as_mut() { view.press = Some((at, event.position)) }
                        }))
                        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| this.pdf_page_click(at, event.modifiers(), window, cx)))
                        .on_mouse_down(MouseButton::Right, cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            if this.pdf_mode.as_ref().is_some_and(|view| !view.chosen.contains(&at)) { this.pdf_page_click(at, Modifiers::default(), window, cx) }
                            this.open_menu(MenuKind::PdfPages, event.position, cx);
                        }))
                        .child(div().flex().items_center().justify_center().w(px(CELL)).h(px(room + 2. * CELL_PAD)).child(sheet))
                        .child(div().flex().items_center().gap(px(5.)).h(px(LABEL - 4.)).mb(px(4.)).text_size(text_px(12.)).text_color(if chosen { Theme::text() } else { Theme::text_tertiary() }).child(div().size(px(6.)).rounded_full().bg(PdfMode::colour(pick.source).strong())).child((at + 1).to_string()))
                        .when(landing == Some((at, false)), |d| d.child(line(false)))
                        .when(landing == Some((at + 1, true)), |d| d.child(line(true))),
                );
            }
            // The rows are one block in the middle of the grid; a last one that is short starts at the block's left.
            let block = columns as f32 * (CELL + GAP) - GAP;
            rows.push(div().w_full().h(px(room + 2. * CELL_PAD + LABEL + GAP)).flex().items_start().justify_center().child(div().flex().flex_none().items_start().gap(px(GAP)).w(px(block)).children(cells)).into_any_element());
        }
        rows
    }

    /// The line at the page's foot: how much there is, or what is under way, and the tick that packs an export.
    fn pdf_mode_foot(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(view) = self.pdf_mode.as_ref() else { return div().into_any_element() };
        let under_way = if view.exporting { Some(t("正在导出…")) } else if view.taking > 0 { Some(t("正在读取文件…")) } else { None };
        let status = match under_way {
            Some(words) => div().flex().items_center().gap(px(6.)).child(ui::spinner("pdf-mode-working", 12., Theme::accent())).child(words),
            None if view.pages.is_empty() => div(),
            None => {
                let bytes = view.present().iter().map(|(file, _)| view.files[*file].bytes).sum();
                div().child(tn!("共 {n} 页 · 原文件 {}", "{n} · originals {}", view.pages.len(), "page", wisp_core::model::file_size(bytes)))
            }
        };
        let pack = self.settings.pdf_pack;
        div()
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
            .child(status)
            .child(
                div()
                    .id("pdf-mode-pack")
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.))
                    .cursor_pointer()
                    .text_color(Theme::text_secondary())
                    .tooltip(ui::tip(t("长边超过 2400 像素的图片缩小，照片存为 JPEG，文字和版面不变。")))
                    .on_click(self.on(Cmd::PdfMode(Do::Pack), cx))
                    .child(crate::extract::tick_box(pack, true))
                    .child(t("导出时压缩图片")),
            )
            .into_any_element()
    }

    /// 每 N 页拆成一个文件…: the number, and what comes of it before a folder is asked for.
    pub(crate) fn pdf_every_words(&self, every: &str) -> Result<(usize, String), String> {
        let Some(view) = self.pdf_mode.as_ref() else { return Err(String::new()) };
        let count = view.pages.len();
        let Some(every) = every.trim().parse::<usize>().ok().filter(|n| *n > 0) else { return Err(t("写一个数字，从 1 起。").into()) };
        let files = count.div_ceil(every);
        let first = format!("{}_{:0width$}.pdf", stem(&view.files[view.pages[0].source].name), 1, width = files.to_string().len());
        Ok((every, if files == 1 { tf!("一共 {count} 页：只有一个文件。", "{count} pages in all: that is one file.") } else { tf!("{count} 页存成 {files} 个文件：「{first}」…", "{count} pages as {files} files: “{first}”…") }))
    }

    /// The debug step `pdfmode` (`dev.rs`).
    #[cfg(debug_assertions)]
    pub(crate) fn pdf_mode_step(&mut self, arg: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (what, rest) = arg.split_once('=').unwrap_or((arg, ""));
        match what {
            "" => self.run(Cmd::PdfMode(Do::Open), window, cx),
            "close" => self.run(Cmd::PdfMode(Do::Close), window, cx),
            "add" => self.pdf_mode_add(rest.split('|').map(PathBuf::from).collect(), cx),
            "pick" => {
                let Some(view) = self.pdf_mode.as_mut() else { return };
                if let Some(chosen) = pdfpages::positions(rest, view.pages.len()) { view.choose(chosen) }
            }
            "out" => self.run(Cmd::PdfMode(Do::TakeOut), window, cx),
            "drop" => self.run(Cmd::PdfMode(Do::Drop(rest.parse().unwrap_or(0))), window, cx),
            "turn" => self.run(Cmd::PdfMode(Do::Turn), window, cx),
            "undo" => self.run(Cmd::PdfMode(Do::Undo), window, cx),
            "redo" => self.run(Cmd::PdfMode(Do::Redo), window, cx),
            "pack" => self.run(Cmd::PdfMode(Do::Pack), window, cx),
            "ask-every" => self.run(Cmd::PdfMode(Do::AskEvery), window, cx),
            // Before the place (from 1) named, as a drag that ends there.
            "move" => {
                let Some(view) = self.pdf_mode.as_mut() else { return };
                let (pages, chosen) = pdfpages::moved(&view.pages, &view.chosen, rest.parse::<usize>().unwrap_or(1).saturating_sub(1));
                view.change(pages, chosen.collect());
            }
            "save" => self.pdf_mode_export(Way::One, rest.into(), cx),
            "save-chosen" => self.pdf_mode_export(Way::Chosen, rest.into(), cx),
            "each" => self.pdf_mode_export(Way::Each, rest.into(), cx),
            "every" => if let Some((every, folder)) = rest.split_once(';') { self.pdf_mode_export(Way::Every(every.parse().unwrap_or(1)), folder.into(), cx) },
            _ => eprintln!("pdfmode: {arg}"),
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring in gpui's own `test` attribute.
    use super::{CELL, GAP, columns, landing, result_name};

    #[test]
    fn pages_land_before_the_place_the_pointer_is_at() {
        let step = CELL + GAP;
        assert_eq!((columns(1360.), columns(100.)), (8, 1));
        // Ten pages, four to a row: before the first, between the second and the third, after the last of a row (the line
        // is there, not at the head of the next), and after the last of all.
        let at = |x: f32, y: f32| landing(x, y, 4, 200., 10);
        assert_eq!(at(10., 10.), (0, false));
        assert_eq!(at(2. * step - 4., 10.), (2, false));
        assert_eq!(at(4. * step - 10., 10.), (4, true));
        assert_eq!(at(10., 210.), (4, false));
        assert_eq!(at(2. * step - 10., 450.), (10, true));
        assert_eq!(at(900., 5000.), (10, true));
        assert_eq!(at(-50., -50.), (0, false));
    }

    #[test]
    fn a_result_is_named_after_what_was_done() {
        let (one, two) = ([(0, "综述.pdf")], [(0, "综述.pdf"), (1, "附录.pdf")]);
        assert_eq!(result_name(&two, false, false, true), "综述_合并");
        assert_eq!(result_name(&two, false, true, false), "综述_选页");
        assert_eq!(result_name(&one, false, false, true), "综述_整理");
        assert_eq!(result_name(&one, true, false, true), "综述_压缩");
        assert_eq!(result_name(&one, true, false, false), "综述_副本");
        assert!(result_name(&[(0, &format!("{}.pdf", "长".repeat(200)))], false, false, false).chars().count() < 70);
    }
}
