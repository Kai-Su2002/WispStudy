//! 核查's figures in the window: the record of `wisp_core::audit::pictures` as a module of the column
//! (`audit_desk.rs`). The files handed in are read for their figures in the background (`picture_begin`:
//! `wisp_net::pictured::find` writes each figure's picture into the check's folder and proposes its panels). Then
//! the person has the figures one at a time with their panels framed on them: a frame is drawn by dragging over
//! the figure, picked by a click, moved by its edge and sized by its handles (`wisp_core::handles`, as a frame on a
//! PDF page is), removed, or left out of the comparing. Nothing is compared before the person says so
//! (`Act::Compare`); what comes of it is a list of leads, each with a picture of what it found.
//!
//! The record is kept after every change (`Store::save_picturing`). A comparison that the window was closed on
//! waits for the person again.

use crate::app::{Cmd, Talk, Workspace};
use crate::audit::Do;
use crate::audit_desk::steps_line;
use crate::i18n::t;
use crate::theme::{text_px, Theme};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use wisp_core::audit::pictures::{self, Picturing, Progress, Source, Stage};
use wisp_core::audit::{panels, DISCLAIMER};
use wisp_core::handles::{self, Grab};
use wisp_net::pictured;

/// How wide the list of figures is beside the figure on show, and the tallest a figure is shown.
const LIST_W: f32 = 190.;
const TALLEST: f32 = 620.;
/// How wide the leads are read at most.
const READ_W: f32 = 720.;
/// How near, in the window's pixels, a pointer is to an edge or a handle to hold it, and a handle's size.
const REACH: f32 = 5.;
const GRIP: f32 = 8.;
const HANDLE: f32 = 8.;
/// The least a frame drawn by hand is across, in the figure's pixels.
const LEAST: f32 = 12.;

/// Words of this file a label table would hold: said in English too (`audit::tests`).
#[cfg(test)]
pub(crate) const LABELS: [&str; 6] = ["找图", "定子图", "比对", "参与比对", "不参与", "正在找图…"];

/// What is done with the figures.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// The figure on show.
    Figure(usize),
    /// A panel left out of comparing, or taken in; every panel of the figure on show.
    Leave(usize, bool),
    LeaveAll(bool),
    Remove(usize),
    /// Compare the panels that are to be compared.
    Compare,
    /// Back to the panels from the leads.
    Back,
    /// Read the files again.
    Cut(usize, bool),
    /// Hand a lead, or the whole record, to the conversation.
    Hand(Option<usize>),
    Copy,
}

/// A frame being drawn or held.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    /// A new frame, from where the pointer went down to where it is.
    Draw((f32, f32), (f32, f32)),
    /// A panel held by its edge or a handle: where it was held, its box then and now.
    Hold(usize, Grab, (f32, f32), [f32; 4], [f32; 4]),
}

/// A library's check of figures as the window holds it.
pub(crate) struct Looking {
    pub run: Picturing,
    /// What is being done in the background, in words; nothing when nothing is.
    pub busy: Option<String>,
    /// The figure on show and the panel picked, by their ids.
    figure: usize,
    picked: Option<usize>,
    drag: Option<Drag>,
    /// Where the figure on show was last drawn, and how many of the window's pixels make one of its own.
    bounds: Rc<Cell<Bounds<Pixels>>>,
    scale: Cell<f32>,
    list: ScrollHandle,
    scroll: ScrollHandle,
}

impl Looking {
    pub(crate) fn new(run: Picturing) -> Looking {
        let figure = run.figures.first().map_or(0, |figure| figure.id);
        Looking { run, busy: None, figure, picked: None, drag: None, bounds: Rc::new(Cell::new(Bounds::default())), scale: Cell::new(0.), list: ScrollHandle::new(), scroll: ScrollHandle::new() }
    }
}

/// Why a panel was left out at first, in the window's language: one of the engine's few reasons.
fn why_words(why: &str) -> &'static str {
    [pictures::PLOT, pictures::EMPTY, pictures::SMALL].into_iter().find(|known| *known == why).map_or("", t)
}

fn boxed(rect: [usize; 4]) -> [f32; 4] {
    rect.map(|v| v as f32)
}

/// How far the comparing is, in words.
fn progress_words(progress: Progress) -> String {
    match progress {
        Progress::Ready(done, of) => tf!("找特征点 {} / {}", "Finding points {} of {}", done, of),
        Progress::Compared(done, of) => tf!("两两比对 {} / {}", "Comparing {} of {}", done, of),
        Progress::Traced(done, of) => tf!("查单图痕迹 {} / {}", "Reading for traces {} of {}", done, of),
    }
}

impl Workspace {
    /// Files handed to the figures' module: a check is made of them, and they are read for their figures.
    pub(crate) fn picture_begin(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        if lib.picturing.as_ref().is_some_and(|lk| lk.busy.is_some()) { return self.fail(t("图片核查还在进行：等它做完，再换一批文件。"), cx) }
        let files: Vec<(PathBuf, Source)> = paths.into_iter().map(|path| {
            let name = path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
            (path, Source { name, ..Default::default() })
        }).collect();
        let title = files.first().and_then(|(path, _)| path.file_stem()).map(|stem| stem.to_string_lossy().to_string()).unwrap_or_default();
        let run = Picturing::new(&title, files.iter().map(|(_, source)| source.clone()).collect());
        let (library, id, folder) = (lib.info.id.clone(), run.id.clone(), lib.store.check_folder(&run.id));
        let mut looking = Looking::new(run);
        looking.busy = Some(t("正在找图…").into());
        lib.picturing = Some(looking);
        lib.audit_desk.module = Some(crate::audit_desk::Module::Pictures);
        let (said, heard) = async_channel::unbounded::<String>();
        let work = cx.background_executor().spawn(async move {
            pictured::find(&files, &folder, &mut |at, of, name| { let _ = said.try_send(tf!("读 {}（{} / {}）", "Reading {} ({} of {})", name, at + 1, of)); })
        });
        let (at, of) = (library.clone(), id.clone());
        cx.spawn(async move |this, cx| {
            while let Ok(words) = heard.recv().await {
                if this.update(cx, |this, cx| this.picture_heard(&at, &of, words, cx)).is_err() { break }
            }
        }).detach();
        cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| {
                let Some(lk) = this.lib.as_mut().and_then(|lib| lib.picturing.as_mut()).filter(|lk| lk.run.id == id) else { return };
                lk.busy = None;
                match found {
                    Ok((sources, figures)) => lk.run.found(sources, figures),
                    Err(error) => lk.run.failed(error),
                }
                (lk.figure, lk.picked) = (lk.run.figures.first().map_or(0, |figure| figure.id), None);
                this.picture_keep(cx);
            }));
        }).detach();
        self.picture_keep(cx);
    }

    /// What the background work says it is at, for the library on show or one left at work.
    fn picture_heard(&mut self, library: &str, run: &str, words: String, cx: &mut Context<Self>) {
        let lib = self.lib.as_mut().filter(|lib| lib.info.id == library).or_else(|| self.parked.iter_mut().find(|lib| lib.info.id == library));
        let Some(lk) = lib.and_then(|lib| lib.picturing.as_mut()).filter(|lk| lk.run.id == run && lk.busy.is_some()) else { return };
        lk.busy = Some(words);
        cx.notify();
    }

    /// Keep the record in the library as it stands.
    fn picture_keep(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(lk) = lib.picturing.as_ref().filter(|lk| !lk.run.id.is_empty()) else { return cx.notify() };
        if let Err(err) = lib.store.save_picturing(&lk.run) { self.fail(format!("{err:#}"), cx) }
        cx.notify();
    }

    /// Compare the panels in the background, and write a picture for each lead.
    fn picture_compare(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(lk) = lib.picturing.as_mut().filter(|lk| lk.busy.is_none() && lk.run.stage == Stage::Choosing) else { return };
        if lk.run.counts().1 == 0 { return }
        lk.run.stage = Stage::Comparing;
        (lk.busy, lk.drag) = (Some(t("正在比对…").into()), None);
        let (library, id, folder, run) = (lib.info.id.clone(), lk.run.id.clone(), lib.store.check_folder(&lk.run.id), lk.run.clone());
        // A lead's picture is named anew each time: a picture drawn before under the same name would be shown again.
        let tag = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_millis() % 100_000_000);
        let (said, heard) = async_channel::unbounded::<String>();
        let work = cx.background_executor().spawn(async move {
            let mut last = std::time::Instant::now();
            pictured::compare(&run, &folder, &tag.to_string(), &mut |progress| {
                // Said a few times a second at the most: the comparisons come in thousands.
                if last.elapsed().as_millis() >= 150 {
                    last = std::time::Instant::now();
                    let _ = said.try_send(progress_words(progress));
                }
            })
        });
        let (at, of) = (library.clone(), id.clone());
        cx.spawn(async move |this, cx| {
            while let Ok(words) = heard.recv().await {
                if this.update(cx, |this, cx| this.picture_heard(&at, &of, words, cx)).is_err() { break }
            }
        }).detach();
        cx.spawn(async move |this, cx| {
            let (leads, checks) = work.await;
            let _ = this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| {
                let Some(lk) = this.lib.as_mut().and_then(|lib| lib.picturing.as_mut()).filter(|lk| lk.run.id == id && lk.run.stage == Stage::Comparing) else { return };
                lk.busy = None;
                lk.run.finish(leads, checks);
                lk.scroll = ScrollHandle::new();
                this.picture_keep(cx);
            }));
        }).detach();
        self.picture_keep(cx);
    }

    pub(crate) fn run_picture(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let Some(lk) = lib.picturing.as_mut() else { return };
        match act {
            Act::Figure(id) => {
                (lk.figure, lk.picked, lk.drag) = (id, None, None);
                return cx.notify();
            }
            Act::Compare => return self.picture_compare(cx),
            Act::Hand(lead) => {
                let text = match lead {
                    Some(id) => lk.run.lead(id).map(|lead| format!("《{}》图片核查里的一条线索。{DISCLAIMER}\n{}", lk.run.title, lk.run.lead_in_words(lead))).unwrap_or_default(),
                    None => lk.run.record(),
                };
                if text.is_empty() { return }
                lib.library_chat.input.read(cx).focus(window);
                return self.attach_long_pastes(crate::mention::Place::Chat(Talk::Library), vec![text], cx);
            }
            Act::Copy => {
                cx.write_to_clipboard(ClipboardItem::new_string(lk.run.record()));
                return self.say(t("核查记录已复制。"), cx);
            }
            _ if lk.busy.is_some() => return,
            Act::Leave(id, left) => lk.run.leave(id, left),
            Act::LeaveAll(left) => lk.run.leave_figure(lk.figure, left),
            Act::Remove(id) => {
                lk.run.remove(id);
                if lk.picked == Some(id) { lk.picked = None }
            }
            Act::Back => lk.run.choose_again(),
            Act::Cut(id, cut) => lk.run.cut(id, cut),
        }
        self.picture_keep(cx);
    }

    /// Where the pointer is on the figure on show, in the figure's own pixels.
    fn picture_at(&self, position: Point<Pixels>) -> Option<((f32, f32), f32)> {
        let lk = self.lib.as_ref()?.picturing.as_ref()?;
        let (bounds, scale) = (lk.bounds.get(), lk.scale.get());
        if scale <= 0. || lk.busy.is_some() || lk.run.stage != Stage::Choosing { return None }
        Some(((f32::from(position.x - bounds.origin.x) / scale, f32::from(position.y - bounds.origin.y) / scale), scale))
    }

    /// The pointer went down on the figure: on a handle or the edge of the picked panel it holds that; on another
    /// panel's edge it picks and holds that one; anywhere else a new frame begins (a frame is hollow: inside a
    /// panel a smaller one can be drawn).
    fn picture_press(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let Some((at, scale)) = self.picture_at(event.position) else { return };
        let Some(lk) = self.lib.as_mut().and_then(|lib| lib.picturing.as_mut()) else { return };
        let (reach, grip) = (REACH / scale, GRIP / scale);
        let held = lk.picked.and_then(|id| lk.run.panel(id)).filter(|panel| panel.figure == lk.figure).and_then(|panel| handles::grab_at(boxed(panel.rect), at, grip, reach).map(|grab| (panel.id, grab, boxed(panel.rect))));
        let edge = || lk.run.panels_of(lk.figure).filter(|panel| handles::on_edge(boxed(panel.rect), at, reach)).min_by_key(|panel| (panel.rect[2] - panel.rect[0]) * (panel.rect[3] - panel.rect[1])).map(|panel| (panel.id, Grab::Body, boxed(panel.rect)));
        lk.drag = Some(match held.or_else(edge) {
            Some((id, grab, rect)) => {
                lk.picked = Some(id);
                Drag::Hold(id, grab, at, rect, rect)
            }
            None => Drag::Draw(at, at),
        });
        cx.notify();
    }

    fn picture_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.lib.as_ref().and_then(|lib| lib.picturing.as_ref()).is_none_or(|lk| lk.drag.is_none()) { return }
        // The button was let go where this could not hear it.
        if event.pressed_button != Some(MouseButton::Left) { return self.picture_release(cx) }
        let Some((at, _)) = self.picture_at(event.position) else { return };
        let Some(lk) = self.lib.as_mut().and_then(|lib| lib.picturing.as_mut()) else { return };
        let size = lk.run.figure(lk.figure).map_or((0., 0.), |figure| (figure.w as f32, figure.h as f32));
        lk.drag = match lk.drag {
            Some(Drag::Draw(from, _)) => Some(Drag::Draw(from, (at.0.clamp(0., size.0), at.1.clamp(0., size.1)))),
            Some(Drag::Hold(id, grab, from, rect, _)) => Some(Drag::Hold(id, grab, from, rect, handles::drag(rect, grab, from, at, size, LEAST))),
            None => None,
        };
        cx.notify();
    }

    /// The pointer was let go: a frame drawn large enough is a panel, picked; one that was only a click picks the
    /// smallest panel under it, or none; a panel held is where it was left.
    fn picture_release(&mut self, cx: &mut Context<Self>) {
        let Some(lk) = self.lib.as_mut().and_then(|lib| lib.picturing.as_mut()) else { return };
        let Some(drag) = lk.drag.take() else { return };
        let size = lk.run.figure(lk.figure).map_or((0, 0), |figure| (figure.w, figure.h));
        match drag {
            Drag::Draw(from, to) if (to.0 - from.0).abs() >= LEAST && (to.1 - from.1).abs() >= LEAST => {
                if let Some(rect) = panels::clamped([from.0, from.1, to.0, to.1], size.0, size.1) { lk.picked = lk.run.draw(lk.figure, rect, "") }
            }
            Drag::Draw(from, _) => {
                lk.picked = lk.run.panels_of(lk.figure).filter(|panel| from.0 >= panel.rect[0] as f32 && from.0 <= panel.rect[2] as f32 && from.1 >= panel.rect[1] as f32 && from.1 <= panel.rect[3] as f32).min_by_key(|panel| (panel.rect[2] - panel.rect[0]) * (panel.rect[3] - panel.rect[1])).map(|panel| panel.id);
                return cx.notify();
            }
            Drag::Hold(id, _, _, was, now) => {
                if was == now { return cx.notify() }
                if let Some(rect) = panels::clamped(now, size.0, size.1) { lk.run.reshape(id, rect) }
            }
        }
        self.picture_keep(cx);
    }

    /// What the figures' check is at, in a few words, for the column's head; and what its head offers.
    pub(crate) fn picture_head(&self, cx: &mut Context<Self>) -> (String, Vec<AnyElement>) {
        let Some(lk) = self.lib.as_ref().and_then(|lib| lib.picturing.as_ref()) else { return (t("还没有图片").into(), vec![]) };
        let run = &lk.run;
        let (all, compared) = run.counts();
        let state = match (&lk.busy, run.stage) {
            (Some(words), _) => words.clone(),
            (None, Stage::Finding) => t("没有读成").to_string(),
            (None, Stage::Done) => tn!("{n} 条线索待看", "{n} to look at", run.open(), "lead"),
            (None, _) => tf!("{} 张图 · {} / {} 个子图参与比对", "{} figures · {} of {} panels compared", run.figures.len(), compared, all),
        };
        let act = |id: &'static str, icon: &'static str, tip: &'static str, act: Act, this: &Self, cx: &mut Context<Self>| ui::icon_action(id, icon, Theme::text_secondary(), t(tip)).on_click(this.on(Cmd::Audit(Do::Picture(act)), cx)).into_any_element();
        let mut acts = vec![];
        if run.stage == Stage::Done && !run.leads.is_empty() {
            acts.push(act("picture-hand", "quote", "把整份核查记录交给对话", Act::Hand(None), self, cx));
            acts.push(act("picture-copy", "copy", "复制核查记录", Act::Copy, self, cx));
        }
        (state, acts)
    }

    /// The figures' module: what is being done, the figures with their panels to settle, or the leads.
    pub(crate) fn picture_body(&mut self, width: f32, cx: &mut Context<Self>) -> Div {
        let Some(lk) = self.lib.as_ref().and_then(|lib| lib.picturing.as_ref()) else { return div() };
        let body = div().flex().flex_col().flex_1().min_h_0();
        if lk.run.stage == Stage::Finding {
            let line = match &lk.busy {
                Some(words) => div().flex().items_center().gap(px(8.)).text_size(text_px(13.)).text_color(Theme::text_secondary()).child(ui::spinner("picture-finding", 14., Theme::accent())).child(words.clone()),
                None => div().flex().flex_col().gap(px(8.)).child(ui::error_line(&crate::i18n::reasons(&lk.run.error))).child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(t("换一批文件再试：栏头的文件夹按钮。"))),
            };
            return body.child(div().px(px(20.)).py(px(24.)).child(line));
        }
        if lk.run.stage == Stage::Done { return body.child(self.picture_leads(width, cx)) }
        body.child(self.picture_choosing(width, cx))
    }

    /// The figures and their panels, to settle: the figures as a list, the one on show with its panels framed,
    /// and the button that compares.
    fn picture_choosing(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let Some(lib) = self.lib.as_ref() else { return div() };
        let Some(lk) = lib.picturing.as_ref() else { return div() };
        let run = &lk.run;
        let comparing = lk.busy.is_some();
        let (all, compared) = run.counts();
        let act = |act: Act| Cmd::Audit(Do::Picture(act));
        let wide = width >= 560.;
        // The figures, each with how many of its panels are compared.
        let figures = run.figures.iter().enumerate().map(|(n, figure)| {
            let (of, on) = (run.panels_of(figure.id).count(), run.panels_of(figure.id).filter(|panel| !panel.left).count());
            let chosen = figure.id == lk.figure;
            div().id(("picture-figure", n)).flex().flex_none().items_center().gap(px(6.)).mx(px(4.)).px(px(8.)).py(px(5.)).rounded(px(6.)).cursor_pointer().when(chosen, |d| d.bg(Theme::accent_soft())).hover(|s| s.bg(Theme::hover()))
                .child(div().flex_1().min_w_0().truncate().text_size(text_px(12.5)).line_height(text_px(19.)).text_color(if on > 0 { Theme::text() } else { Theme::text_secondary() }).child(SharedString::from(ui::one_line(&run.figure_name(figure.id)))))
                .children((of > 0).then(|| div().flex_none().text_size(text_px(11.)).text_color(if on > 0 { Theme::text_secondary() } else { Theme::text_tertiary() }).child(format!("{on} / {of}"))))
                .on_click(self.on(act(Act::Figure(figure.id)), cx))
        });
        let list = div().id("picture-figures").flex().overflow_y_scroll().track_scroll(&lk.list).py(px(6.)).gap(px(1.)).children(figures);
        let list = if wide { list.flex_col().flex_none().w(px(LIST_W)).h_full().border_r_1().border_color(Theme::line()) } else { list.flex_col().flex_none().w_full().max_h(px(150.)).border_b_1().border_color(Theme::line()) };
        // The figure on show.
        let room = (if wide { width - LIST_W } else { width } - 40.).max(120.);
        let view = match run.figure(lk.figure) {
            None => div().flex_1().min_w_0().px(px(20.)).py(px(16.)).text_size(text_px(12.5)).text_color(Theme::text_tertiary()).child(t("没有找到图。")),
            Some(figure) => {
                let scale = (room / figure.w.max(1) as f32).min(TALLEST / figure.h.max(1) as f32).min(1.5);
                lk.scale.set(scale);
                let (w, h) = (figure.w as f32 * scale, figure.h as f32 * scale);
                let own: Vec<_> = run.panels_of(figure.id).collect();
                let frames = own.iter().enumerate().map(|(nth, panel)| {
                    let picked = lk.picked == Some(panel.id);
                    // A panel being held is drawn where it is held.
                    let rect = match lk.drag { Some(Drag::Hold(id, _, _, _, now)) if id == panel.id => now, _ => boxed(panel.rect) };
                    let colour = if picked { Theme::accent() } else if panel.left { Theme::text_tertiary() } else { Theme::success() };
                    let grips = picked.then(|| handles::handles(rect, GRIP / scale).map(|handle| {
                        let (hx, hy) = handles::handle_point(rect, handle);
                        div().absolute().left(px((hx - rect[0]) * scale - HANDLE / 2. - 2.)).top(px((hy - rect[1]) * scale - HANDLE / 2. - 2.)).size(px(HANDLE)).rounded(px(2.)).bg(Theme::handle_fill()).border_1().border_color(Theme::handle_ring())
                    }).collect::<Vec<_>>());
                    div().absolute().left(px(rect[0] * scale)).top(px(rect[1] * scale)).w(px((rect[2] - rect[0]) * scale)).h(px((rect[3] - rect[1]) * scale)).border_2().border_color(colour).when(panel.left && !picked, |d| d.border_dashed())
                        .child(div().absolute().left(px(0.)).top(px(0.)).px(px(4.)).rounded_br(px(4.)).bg(colour).text_size(px(10.)).line_height(px(14.)).text_color(Theme::on_accent()).child((nth + 1).to_string()))
                        .children(grips.into_iter().flatten())
                });
                let drawing = match lk.drag {
                    Some(Drag::Draw(from, to)) => Some(div().absolute().left(px(from.0.min(to.0) * scale)).top(px(from.1.min(to.1) * scale)).w(px((to.0 - from.0).abs() * scale)).h(px((to.1 - from.1).abs() * scale)).border_2().border_color(Theme::accent()).bg(Theme::selection())),
                    _ => None,
                };
                let bounds = lk.bounds.clone();
                let picture = div().id("picture-view").relative().flex_none().w(px(w)).h(px(h)).cursor(CursorStyle::Crosshair)
                    .child(img(lib.store.check_folder(&run.id).join(&figure.picture)).w(px(w)).h(px(h)))
                    // Where the picture is in the window, for the pointer: laid over the picture itself, not after it.
                    .child(canvas(move |now, _, _| bounds.set(now), |_, _, _, _| {}).absolute().top_0().left_0().size_full())
                    .children(frames)
                    .children(drawing)
                    .when(!comparing, |d| d
                        .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, _, cx| this.picture_press(event, cx)))
                        .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| this.picture_move(event, cx)))
                        .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, cx| this.picture_release(cx))));
                // The panel picked: what it is, whether it is compared, and the way to remove it.
                let at = lk.picked.and_then(|id| own.iter().position(|panel| panel.id == id));
                let picked: Option<(usize, &pictures::Panel)> = match at {
                    Some(nth) => Some((nth, own[nth])),
                    None => None,
                };
                let about = match picked {
                    Some((nth, panel)) => div().flex().flex_wrap().items_center().gap(px(8.)).min_h(text_px(28.))
                        .child(div().flex_none().text_size(text_px(13.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(tf!("子图 {}", "Panel {}", nth + 1)))
                        .child(crate::draft::switch("picture-leave", vec![(t("参与比对"), act(Act::Leave(panel.id, false))), (t("不参与"), act(Act::Leave(panel.id, true)))], usize::from(panel.left), self, cx))
                        .children((!panel.why.is_empty()).then(|| div().flex_1().min_w_0().truncate().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(why_words(&panel.why))))
                        .child(div().flex_1())
                        .child(ui::icon_action("picture-remove", "bin", Theme::text_secondary(), t("删掉这个框")).on_click(self.on(act(Act::Remove(panel.id)), cx))),
                    None => div().flex().flex_wrap().items_center().gap(px(8.)).min_h(text_px(28.))
                        .child(div().flex_1().min_w_0().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(if own.is_empty() { t("这张图没有找到照片：在图上拖一下，框出要比对的子图。") } else { t("绿框参与比对，虚线框不参与。点框选中；在图上拖一下，框出新的子图。") }))
                        .when(!own.is_empty(), |d| d
                            .child(ui::ghost_button("picture-all", None, Some(t("这张图都比").into())).on_click(self.on(act(Act::LeaveAll(false)), cx)))
                            .child(ui::ghost_button("picture-none", None, Some(t("都不比").into())).on_click(self.on(act(Act::LeaveAll(true)), cx)))),
                };
                div().flex().flex_col().flex_1().min_w_0().min_h_0().child(div().id("picture-pane").flex_1().min_w_0().min_h_0().overflow_y_scroll().px(px(20.)).py(px(12.)).flex().flex_col().gap(px(10.))
                    .child(about)
                    .child(picture))
            }
        };
        let panes = if wide { div().flex().flex_1().min_h_0().child(list).child(view) } else { div().flex().flex_col().flex_1().min_h_0().child(list).child(view) };
        div().flex().flex_col().flex_1().min_h_0()
            .child(div().flex().flex_none().flex_col().gap(px(8.)).px(px(20.)).pt(px(10.)).pb(px(9.)).border_b_1().border_color(Theme::line())
                .child(steps_line(&["找图", "定子图", "比对", "线索"], if comparing { 2 } else { 1 }))
                .children(run.sources.iter().filter(|source| !source.error.is_empty()).map(|source| ui::error_line(&format!("{}：{}", source.name, crate::i18n::reasons(&source.error))))))
            .child(panes)
            .child(div().flex().flex_none().flex_wrap().items_center().gap(px(10.)).px(px(20.)).py(px(10.)).border_t_1().border_color(Theme::line())
                .child(div().flex_1().min_w_0().truncate().text_size(text_px(12.)).text_color(Theme::text_secondary()).child(match &lk.busy {
                    Some(words) => words.clone(),
                    None => tf!("{} 张图 · {} / {} 个子图参与比对", "{} figures · {} of {} panels compared", run.figures.len(), compared, all),
                }))
                .child(if comparing { ui::spinner("picture-comparing", 14., Theme::accent()).into_any_element() } else if compared == 0 { div().flex_none().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(t("先定下要比对的子图")).into_any_element() } else { ui::primary_button("picture-compare", tn!("比对 {n} 个子图", "Compare {n}", compared, "panel")).on_click(self.on(act(Act::Compare), cx)).into_any_element() }))
    }

    /// What comparing found: that these are leads, what was compared, and each lead with its picture.
    fn picture_leads(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let Some(lib) = self.lib.as_ref() else { return div() };
        let Some(lk) = lib.picturing.as_ref() else { return div() };
        let run = &lk.run;
        let folder = lib.store.check_folder(&run.id);
        let read = (width - 40.).clamp(120., READ_W);
        let act = |act: Act| Cmd::Audit(Do::Picture(act));
        let quiet = |words: String| div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(words);
        let mut rows: Vec<AnyElement> = vec![];
        rows.push(div().flex().items_center().gap(px(10.))
            .child(steps_line(&["找图", "定子图", "比对", "线索"], 3).flex_1().min_w_0())
            .child(ui::secondary_button("picture-back", t("回到子图")).tooltip(ui::tip(t("回去改子图再比对：改了子图，这些线索会清掉"))).on_click(self.on(act(Act::Back), cx)))
            .into_any_element());
        rows.push(div().flex().items_start().gap(px(8.)).px(px(10.)).py(px(8.)).rounded(px(8.)).bg(Theme::bg_sunken())
            .child(div().flex_none().pt(px(2.)).child(ui::icon("info", 13., Theme::text_tertiary())))
            .child(div().flex_1().min_w_0().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).child(format!("{}{}", t(DISCLAIMER), t("放大的插图、同一样品有意重复展示、通道与合成图、已声明的拼接都会留下同样的痕迹。"))))
            .into_any_element());
        for (n, check) in run.checks.iter().enumerate() { rows.push(self.selectable(format!("picture-check-{n}"), check.clone(), cx).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).into_any_element()) }
        rows.push(quiet(t(pictures::NOT_DONE).into()).into_any_element());
        if run.leads.is_empty() { rows.push(div().py(px(14.)).text_size(text_px(13.)).line_height(text_px(21.)).text_color(Theme::text_secondary()).child(t("没有找到重复或单图痕迹。没有找到不等于图片没有问题。")).into_any_element()) }
        for lead in &run.leads {
            let id = lead.id;
            let names = if lead.first == lead.second { run.panel_name(lead.first) } else if lead.kind == "alike" { tf!("{} 等 {} 个子图", "{} and {} more panels", run.panel_name(lead.first), lead.also.len() + 1) } else { format!("{} ↔ {}", run.panel_name(lead.first), run.panel_name(lead.second)) };
            let head = div().flex().items_start().gap(px(8.))
                .child(div().flex_none().w(text_px(34.)).h(text_px(22.)).flex().items_center().justify_center().rounded(px(5.)).bg(Theme::bg_sunken()).text_size(text_px(11.5)).font_weight(FontWeight::MEDIUM).text_color(if lead.cut { Theme::text_tertiary() } else if lead.kind == "alike" { Theme::text_secondary() } else { Theme::warning() }).child(format!("I{id}")))
                .child(self.selectable(format!("picture-lead-title-{id}"), format!("{} · {names}", t(pictures::kind_label(&lead.kind))), cx).flex_1().min_w_0().text_size(text_px(14.)).line_height(text_px(22.)).font_weight(FontWeight::MEDIUM).text_color(if lead.cut { Theme::text_tertiary() } else { Theme::text() }).when(lead.cut, |d| d.line_through()))
                .child(ui::icon_action(SharedString::from(format!("picture-lead-hand-{id}")), "quote", Theme::text_tertiary(), t("把这条线索交给对话")).on_click(self.on(act(Act::Hand(Some(id))), cx)))
                .child(ui::icon_action(SharedString::from(format!("picture-lead-cut-{id}")), if lead.cut { "undo-2" } else { "x" }, Theme::text_tertiary(), if lead.cut { t("恢复这条线索").to_string() } else { t("划掉：核对过了，或者不必看；交给对话或复制时不带它").to_string() }).on_click(self.on(act(Act::Cut(id, !lead.cut)), cx)));
            let card = div().flex().flex_col().gap(px(6.)).py(px(10.)).border_b_1().border_color(Theme::line()).child(head);
            if lead.cut {
                rows.push(card.into_any_element());
                continue;
            }
            let numbers = lead.found.as_ref().map(|found| tf!("{} 对特征点一致 · 像素相关 {:.2} · 噪点相关 {:.2}", "{} pairs of points agree · pixels {:.2} · grain {:.2}", found.inliers, found.pixel, found.noise));
            rows.push(card.child(div().flex().flex_col().gap(px(6.)).pl(text_px(42.))
                .child(self.selectable(format!("picture-lead-detail-{id}"), lead.detail.clone(), cx).text_size(text_px(13.)).line_height(text_px(21.)).text_color(Theme::text()))
                .children(numbers.map(quiet))
                .children((!lead.evidence.is_empty()).then(|| div().flex_none().rounded(px(6.)).border_1().border_color(Theme::line()).overflow_hidden().child(img(folder.join(&lead.evidence)).w(px(read - 44.)).h(px(260.)).object_fit(ObjectFit::ScaleDown)))))
                .into_any_element());
        }
        div().flex().flex_col().flex_1().min_h_0().child(div().id("picture-leads").flex_1().min_h_0().overflow_y_scroll().track_scroll(&lk.scroll).px(px(20.)).py(px(12.)).flex().flex_col().gap(px(8.))
            .children(rows.into_iter().map(|row| div().flex().justify_center().child(div().flex().flex_col().flex_none().w(px(read)).child(row)))))
    }
}

#[cfg(test)]
mod tests {
    use super::{progress_words, Looking};
    use wisp_core::audit::pictures::{Figure, Picturing, Progress};

    #[test]
    fn a_check_read_back_shows_its_first_figure_and_progress_is_said_in_words() {
        let mut run = Picturing::new("paper", vec![]);
        run.found(vec![], vec![(Figure { page: 2, ..Default::default() }, vec![]), (Figure { page: 3, ..Default::default() }, vec![])]);
        let looking = Looking::new(run);
        assert_eq!((looking.figure, looking.picked, looking.busy.is_none()), (1, None, true));
        assert_eq!(Looking::new(Picturing::default()).figure, 0);
        assert_eq!((progress_words(Progress::Ready(2, 9)), progress_words(Progress::Compared(30, 36)), progress_words(Progress::Traced(1, 9))), ("找特征点 2 / 9".to_string(), "两两比对 30 / 36".to_string(), "查单图痕迹 1 / 9".to_string()));
    }
}
