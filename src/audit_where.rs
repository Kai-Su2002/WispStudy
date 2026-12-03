//! Where a lead of the figures is: beside the list of leads (`audit_pictures.rs`), where the column is wide enough
//! (`parts`), the figure the open lead is on stands as a whole, its panels lit and framed, the places that agree outlined,
//! and the rest of it dimmed. Under it, or at its side where there is more width than height, the open lead's two panels
//! stand side by side (`audit_compare.rs`): these answer whether the two are alike, the figure where they are. Both have a
//! room that is the same for every lead, so that going through the leads moves nothing: the next lead on the same figure
//! moves the light alone, and the list is a list of lines. A column too narrow for both has the list alone, with the panels
//! in the open lead's card.
//!
//! A lead of two figures has both, each with its own, beside or over one another as both are larger (`rooms`). A group on
//! more figures than its surest pair is on can be turned through (`Picturing::places`). A figure is made larger and moved as
//! where the panels are settled (`audit_ground.rs`), and stays so while the leads stay on it; what is lit is then brought into
//! view, and made smaller when it would not all be (`Ground::bring`). As it fits, every figure is seen whole, and the light
//! is what finds a small panel on it.
//!
//! The other way round (`Lit::of`): a panel pointed at says how many leads are about it, and a click on it leaves those in
//! the list, goes to the first and shows the panels most like it (`audit_like.rs`); the chip over the list, the same panel again, the ground beside it and Esc bring the
//! others back. One without a lead says that, and the list stays.
//!
//! The figures of the leads before and after the open one are drawn at no size, so that they are read by the time they are
//! gone to: a figure would else be white for a moment.

use crate::app::{Cmd, Workspace};
use crate::audit::Do;
use crate::audit_ground::{Ground, Which};
use crate::audit_pictures::{boxed, covers, figure_words, nth_words, outlines_over, panel_name, panel_under, panel_words, several, short, shown_of, zoom_tools, Act, Looking, Zoom, SHORT};
use crate::i18n::t;
use crate::theme::{text_px, Theme};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::cell::Cell;
use std::collections::BTreeSet;
use std::path::Path;
use wisp_core::audit::pictures::{Lead, Picturing};

/// A column at least this wide has the figure beside the list.
const BESIDE_FROM: f32 = 840.;
/// How wide the list is: this share of the column, within these.
const LIST_SHARE: f32 = 0.34;
const LIST_W: (f32, f32) = (372., 540.);
/// The room around what stands beside the list, the line over a figure and the one over the two panels, and the gap between.
const PAD: f32 = 16.;
pub(crate) const HEAD: f32 = 34.;
const GAP: f32 = 12.;
/// What the two panels have of the height under the figure, within these; and of the width at its side, where there is so
/// much more width than height.
const PAIR_SHARE: f32 = 0.36;
const PAIR_H: (f32, f32) = (150., 420.);
const ASIDE_SHARE: f32 = 0.42;
const ASIDE_FROM: f32 = 1.15;
/// How far outside its panel a frame stands, so that what is outlined at the panel's edge is seen beside it; and the least
/// it is across.
const OUTSIDE: f32 = 3.;
const LEAST: f32 = 14.;
/// How much of a figure's colours is left where it is not lit.
const DIMMED: f32 = 0.7;
/// A panel's picture at least this wide has its file named over it.
const FILE_FROM: f32 = 340.;
/// A figure's name over a picture so wide has its first words only from this on.
const NAME_FROM: f32 = 320.;
/// How far a pointer goes before a press is no click.
const STILL: f32 = 3.;

type At = (f32, f32);

/// How the leads' page is parted: the list's width, the room of the figure and that of the two panels, each without the
/// line over it, and whether the panels are at the figure's side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Parts {
    pub list: f32,
    pub figure: At,
    pub pair: At,
    pub aside: bool,
}

/// How a column of this size is parted; none when it is too narrow for a figure beside the list.
pub(crate) fn parts(width: f32, height: f32) -> Option<Parts> {
    if width < BESIDE_FROM { return None }
    let list = (width * LIST_SHARE).clamp(LIST_W.0, LIST_W.1).round();
    let (across, down) = (width - list - 1. - 2. * PAD, height - 6. - GAP - HEAD);
    if across > ASIDE_FROM * down {
        let pair = (across * ASIDE_SHARE).round();
        return Some(Parts { list, figure: (across - pair - PAD, down.max(160.)), pair: (pair, down.max(160.)), aside: true });
    }
    let down = down - HEAD;
    let pair = (down * PAIR_SHARE).clamp(PAIR_H.0, PAIR_H.1).round();
    Some(Parts { list, figure: (across, (down - pair).max(160.)), pair: (across, pair), aside: false })
}

/// The rooms of the figures on show, and whether they are beside one another: two of them share the room in the way both
/// are the larger.
fn rooms(sizes: &[At], room: At) -> (Vec<At>, bool) {
    if sizes.len() < 2 { return (sizes.iter().map(|_| room).collect(), false) }
    let n = sizes.len() as f32;
    let (beside, over) = (((room.0 - (n - 1.) * GAP) / n, room.1), (room.0, (room.1 - (n - 1.) * (GAP / 2. + HEAD)) / n));
    let least = |each: At| sizes.iter().map(|size| Ground::fit(*size, each)).fold(f32::MAX, f32::min);
    let side = least(beside) >= least(over);
    (sizes.iter().map(|_| if side { beside } else { over }).collect(), side)
}

/// A figure's name over a picture so wide.
fn named(name: String, wide: f32) -> String {
    if wide < NAME_FROM { short(name, SHORT) } else { name }
}

/// What of a figure is not lit, as boxes that do not overlap: bands across it, parted by what is lit in each.
fn around(size: At, lit: &[[f32; 4]]) -> Vec<[f32; 4]> {
    let mut edges: Vec<f32> = [0., size.1].into_iter().chain(lit.iter().flat_map(|rect| [rect[1], rect[3]])).map(|y| y.clamp(0., size.1)).collect();
    edges.sort_by(f32::total_cmp);
    edges.dedup();
    let mut dim = vec![];
    for band in edges.windows(2) {
        let mut across: Vec<(f32, f32)> = lit.iter().filter(|rect| rect[1] < band[1] && rect[3] > band[0]).map(|rect| (rect[0].max(0.), rect[2].min(size.0))).collect();
        across.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut from = 0.;
        for (left, right) in across {
            if left > from { dim.push([from, band[0], left, band[1]]) }
            from = right.max(from);
        }
        if from < size.0 { dim.push([from, band[0], size.0, band[1]]) }
    }
    dim
}

/// A figure on show beside the leads: its size, the panels of it that are lit, and the room it has.
pub(crate) struct Lighted {
    figure: usize,
    size: At,
    panels: Vec<usize>,
    ground: Ground,
}

/// What is lit: which panels of which figures, and the one asked about.
type Told = (Vec<(usize, Vec<usize>)>, Option<usize>);

/// What stands beside the leads.
#[derive(Default)]
pub(crate) struct Lit {
    /// Something does, as the page was last drawn.
    pub beside: Cell<bool>,
    /// The panel whose leads are asked for.
    pub of: Option<usize>,
    /// The panel pointed at.
    over: Option<usize>,
    /// Which of the looks of the open lead is on show (`Picturing::places`).
    turned: usize,
    /// The figure last worked in, which the keys make larger; the two panels when it is none.
    led: Option<usize>,
    told: Option<Told>,
    figures: Vec<Lighted>,
    side: bool,
}

impl Lit {
    /// The two panels were worked in.
    pub fn led_away(&mut self) {
        self.led = None;
    }
}

impl Looking {
    /// The panel the list is of, when there are leads about it.
    pub(crate) fn asked(&self) -> Option<usize> {
        self.lit.of.filter(|panel| self.leads().iter().any(|lead| !lead.cut && self.concerns(lead, *panel)))
    }

    /// Whether a lead is about a panel or one of its units.
    pub(crate) fn concerns(&self, lead: &Lead, panel: usize) -> bool {
        lead.is_about(panel) || lead.panels().any(|id| self.run.panel(id).is_some_and(|unit| unit.of == panel))
    }

    /// How many leads are about a panel.
    fn about(&self, panel: usize) -> usize {
        self.leads().iter().filter(|lead| !lead.cut && self.concerns(lead, panel)).count()
    }

    /// The panel whose units are pointed at by themselves: the one asked about, or the one of the unit asked about.
    fn lit_opened(&self) -> Option<usize> {
        self.lit.of.and_then(|id| self.run.panel(id)).map(|panel| if panel.of > 0 { panel.of } else { panel.id })
    }

    /// A lead is gone to, or the same one again: of one on several figures, the look with the panel asked about.
    pub(crate) fn turn_to(&mut self, same: bool) {
        let of = self.lit.of.and_then(|panel| self.run.panel(panel)).map(|panel| panel.figure);
        self.lit.turned = self.open_lead().zip(of).and_then(|(lead, of)| self.run.places(lead).iter().position(|look| look.iter().any(|(figure, _)| *figure == of))).unwrap_or(if same { self.lit.turned } else { 0 });
    }

    /// Ask for the leads about a panel, or no longer. Those of every kind are listed, and the first is gone to unless the
    /// one on show is of them.
    pub(crate) fn ask(&mut self, panel: Option<usize>) {
        self.lit.of = panel.filter(|panel| self.lit.of != Some(*panel));
        if self.asked().is_some() { self.group = None }
        let shown = self.shown();
        let stays = self.current.is_some_and(|id| shown.contains(&id));
        self.go(if stays { self.current } else { shown.first().copied() });
    }

    /// Where the open lead is, with the rooms its figures have: a figure on show already stays as it is looked at, and what
    /// is lit anew is brought into view.
    pub(crate) fn light(&mut self, parts: Option<Parts>) {
        self.lit.beside.set(parts.is_some());
        let Some(parts) = parts else { return };
        // With no lead open the figures stay, and nothing is lit.
        let look = match self.open_lead() {
            Some(lead) => {
                let mut looks = self.run.places(lead);
                self.lit.turned = self.lit.turned.min(looks.len().saturating_sub(1));
                if looks.is_empty() { vec![] } else { looks.swap_remove(self.lit.turned) }
            }
            None => self.lit.figures.iter().map(|one| (one.figure, vec![])).collect(),
        };
        let told = Some((look, self.lit.of));
        let anew = self.lit.told != told;
        if anew {
            let mut before = std::mem::take(&mut self.lit.figures);
            for (id, panels) in told.iter().flat_map(|(look, _)| look.clone()) {
                let Some(figure) = self.run.figure(id) else { continue };
                let ground = before.iter().position(|one| one.figure == id).map(|at| before.swap_remove(at).ground).unwrap_or_default();
                self.lit.figures.push(Lighted { figure: id, size: (figure.w as f32, figure.h as f32), panels, ground });
            }
            (self.lit.told, self.lit.over) = (told, None);
            self.lit.led = self.lit.led.filter(|led| *led < self.lit.figures.len());
        }
        let (rooms, side) = rooms(&self.lit.figures.iter().map(|one| one.size).collect::<Vec<_>>(), parts.figure);
        self.lit.side = side;
        for (one, room) in self.lit.figures.iter_mut().zip(rooms) {
            one.ground.lay(one.size, room);
            let of = one.panels.iter().copied().chain(self.lit.of).filter_map(|id| self.run.panel(id)).filter(|panel| panel.figure == one.figure).map(|panel| boxed(panel.rect)).reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]);
            if let Some(of) = of.filter(|_| anew) { one.ground.bring(one.size, of) }
        }
    }

    /// The ground of a figure on show, with its size.
    pub(crate) fn ground_of(&mut self, which: Which) -> Option<(&mut Ground, At)> {
        match which {
            Which::Settled if self.zooms() => {
                let size = self.size();
                Some((&mut self.ground, size))
            }
            Which::Settled => None,
            Which::Lit(nth) if self.on_leads() && self.lit.beside.get() => self.lit.figures.get_mut(nth).map(|one| (&mut one.ground, one.size)),
            Which::Lit(_) => None,
        }
    }

    /// A button or a key makes a figure beside the leads larger, about what is lit on it. Whether one is.
    pub(crate) fn zoom_lit(&mut self, nth: usize, to: Zoom) -> bool {
        let lit = self.lit.figures.get(nth).and_then(|one| one.panels.first()).and_then(|id| self.run.panel(*id)).map(|panel| boxed(panel.rect));
        self.lit.led = Some(nth);
        match self.ground_of(Which::Lit(nth)) {
            Some((ground, size)) => ground.step(size, to, lit),
            None => return false,
        }
        true
    }

    /// The figure the keys make larger.
    pub(crate) fn led(&self) -> Option<usize> {
        self.lit.led.filter(|nth| self.on_leads() && self.lit.beside.get() && *nth < self.lit.figures.len())
    }

    /// The next look of a lead on several figures, or the one before.
    pub(crate) fn turn(&mut self, on: bool) {
        let looks = self.open_lead().map_or(0, |lead| self.run.places(lead).len());
        if looks > 0 { self.lit.turned = (self.lit.turned + if on { 1 } else { looks - 1 }) % looks }
    }
}

impl Workspace {
    fn looking(&mut self) -> Option<&mut Looking> {
        self.lib.as_mut()?.picturing.as_mut()
    }

    /// The panel of a figure beside the leads that a place of the window is on.
    fn lit_under(&mut self, nth: usize, at: Point<Pixels>) -> Option<usize> {
        let lk = self.looking()?;
        let one = lk.lit.figures.get(nth)?;
        panel_under(&lk.run, one.figure, one.ground.under(one.size, one.ground.about(at)), lk.lit_opened())
    }

    /// The pointer went down on a figure: it goes with the hand when it is larger than its room, and a click is told when it
    /// is let go. Twice, a panel fills the room, or the figure is as it fits again.
    fn lit_press(&mut self, nth: usize, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let under = self.lit_under(nth, event.position);
        let Some(lk) = self.looking() else { return };
        lk.lit.led = Some(nth);
        let of = under.and_then(|id| lk.run.panel(id)).map(|panel| boxed(panel.rect));
        let Some((ground, size)) = lk.ground_of(Which::Lit(nth)) else { return };
        if event.click_count == 2 {
            ground.hand = None;
            match of {
                _ if ground.zoom > 1.01 => ground.zoom_to(size, 1., ground.about(event.position)),
                Some(of) => ground.look_at(size, of, true),
                None => ground.zoom_to(size, crate::audit_ground::SPOT, ground.about(event.position)),
            }
        } else { ground.hand = Some((event.position, ground.corner(size))) }
        cx.notify();
    }

    fn lit_release(&mut self, nth: usize, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some((from, _)) = self.looking().and_then(|lk| lk.ground_of(Which::Lit(nth))).and_then(|(ground, _)| ground.hand.take()) else { return };
        let still = f32::from(event.position.x - from.x).abs().max(f32::from(event.position.y - from.y).abs()) < STILL;
        if still && event.button == MouseButton::Left {
            let under = self.lit_under(nth, from);
            self.run_picture(Act::Of(under), window, cx);
        }
        cx.notify();
    }

    /// Pointed at, a panel is framed and says how many leads are about it.
    fn lit_move(&mut self, nth: usize, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.looking().and_then(|lk| lk.ground_of(Which::Lit(nth))).is_some_and(|(ground, _)| ground.hand.is_some()) { return self.ground_carry(Which::Lit(nth), event, cx) }
        let over = self.lit_under(nth, event.position);
        if let Some(lk) = self.looking().filter(|lk| lk.lit.over != over) {
            lk.lit.over = over;
            cx.notify();
        }
    }

    /// What stands beside the list of leads: the figures of the open one, and its panels side by side.
    pub(crate) fn picture_where(&self, folder: &Path, parts: Parts, cx: &mut Context<Self>) -> Div {
        let Some(lk) = self.lib.as_ref().and_then(|lib| lib.picturing.as_ref()) else { return div() };
        let figures = if lk.lit.figures.is_empty() {
            div().flex().flex_col().flex_none().w(px(parts.figure.0)).pt(px(HEAD)).child(div().flex().items_center().justify_center().w_full().h(px(parts.figure.1)).rounded(px(8.)).border_1().border_color(Theme::line()).bg(Theme::bg_sunken()).text_size(text_px(12.5)).text_color(Theme::text_tertiary()).child(t("点一条线索，看它在图上的位置")))
        } else {
            let all: Vec<Div> = (0..lk.lit.figures.len()).map(|nth| self.lit_figure(lk, folder, nth, cx)).collect();
            div().flex().flex_none().w(px(parts.figure.0)).map(|d| if lk.lit.side { d.gap(px(GAP)) } else { d.flex_col().gap(px(GAP / 2.)) }).children(all)
        };
        // With a panel asked about, those most like it are under the two, which have so much less room.
        let lines = if parts.aside { 3 } else { 1 };
        let like = lk.lit.of.filter(|_| lk.likens()).map(|_| (lk.like_tall(parts.pair.0, lines), self.like_row(lk, folder, parts.pair.0, lines, cx)));
        let room = (parts.pair.0, (parts.pair.1 - like.as_ref().map_or(0., |(tall, _)| *tall)).max(80.));
        let pair = div().flex().flex_col().flex_none().w(px(parts.pair.0)).children(lk.open_lead().map(|lead| self.lead_pair(&lk.run, folder, lead, room, parts.aside, cx))).children(like.map(|(_, row)| row));
        // The figures of the leads to come, read before they are gone to.
        let shown = lk.shown();
        let at = lk.current.and_then(|id| shown.iter().position(|one| *one == id));
        let near = at.into_iter().flat_map(|at| [Some(at + 1), at.checked_sub(1)]).flatten().filter_map(|at| shown.get(at)).filter_map(|id| lk.leads().iter().find(|lead| lead.id == *id));
        let ahead: BTreeSet<&str> = near.flat_map(|lead| [lead.first, lead.second]).filter_map(|id| lk.run.panel(id)).filter(|panel| lk.lit.figures.iter().all(|one| one.figure != panel.figure)).filter_map(|panel| lk.run.figure(panel.figure)).map(|figure| figure.picture.as_str()).collect();
        div().relative().flex().flex_none().h_full().overflow_hidden().border_l_1().border_color(Theme::line()).px(px(PAD)).pt(px(6.)).map(|d| if parts.aside { d.gap(px(PAD)) } else { d.flex_col() })
            .child(figures).child(pair)
            .children(ahead.into_iter().map(|picture| img(folder.join(picture)).absolute().top_0().left_0().size(px(0.))))
    }

    /// One figure: its name and what is done with it, and the figure in its room, lit at the open lead's panels.
    fn lit_figure(&self, lk: &Looking, folder: &Path, nth: usize, cx: &mut Context<Self>) -> Div {
        let (run, one) = (&lk.run, &lk.lit.figures[nth]);
        let Some(figure) = run.figure(one.figure) else { return div() };
        let act = |act: Act| Cmd::Audit(Do::Picture(act));
        let (room, scale, corner) = (one.ground.room.get(), one.ground.scale(), one.ground.corner(one.size));
        let file = run.sources.get(figure.source).filter(|_| several(run) && !run.is_file(figure)).map(|source| source.name.clone());
        let about = [(figure.page > 0 && !figure.label.is_empty()).then(|| tf!("第 {} 页", "Page {}", figure.page)), file].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        // A group on more figures than its surest pair is on: the others one after another.
        let looks = lk.open_lead().filter(|lead| nth == 0 && lead.kind == "alike").map_or(0, |lead| run.places(lead).len());
        let turner = (looks > 1).then(|| div().flex().flex_none().items_center().text_size(text_px(12.)).text_color(Theme::text_secondary())
            .child(ui::icon_action("lit-before", "chevron-left", Theme::text_secondary(), t("这一组的上一张图")).on_click(self.on(act(Act::Turn(false)), cx)))
            .child(div().id("lit-turned").px(px(2.)).tooltip(ui::tip(tf!("这一组在 {} 处图上，先是最像的一对", "The group is in {} places, its surest pair first", looks))).child(format!("{} / {looks}", lk.lit.turned + 1)))
            .child(ui::icon_action("lit-next", "chevron-right", Theme::text_secondary(), t("这一组的下一张图")).on_click(self.on(act(Act::Turn(true)), cx))));
        let more = tf!("双击一个子图，放大到它", "Double-click a panel to fill the view with it");
        let head = div().flex().flex_none().items_center().gap(px(8.)).h(px(HEAD))
            .child(div().min_w_0().truncate().text_size(text_px(13.5)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(SharedString::from(named(ui::one_line(&figure_words(run, figure.id)), room.0))))
            .child(div().flex_1().min_w_0().truncate().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(SharedString::from(ui::one_line(&about))))
            .children(turner)
            .child(zoom_tools(if nth == 0 { "lit" } else { "lit-other" }, one.ground.zoom, more, &self.settings.shortcuts, |zoom| Box::new(self.on(act(Act::ZoomLit(nth, zoom)), cx))));
        let place = one.ground.place.clone();
        let held = one.ground.hand.is_some() && one.ground.zoom > 1.;
        let cursor = if held { CursorStyle::ClosedHand } else if lk.lit.over.is_some() { CursorStyle::PointingHand } else if one.ground.zoom > 1. { CursorStyle::OpenHand } else { CursorStyle::Arrow };
        let ground = div().id(("lit-ground", nth)).relative().flex_none().w(px(room.0)).h(px(room.1)).overflow_hidden().rounded(px(8.)).border_1().border_color(Theme::line()).bg(Theme::bg_sunken()).cursor(cursor)
            .child(canvas(move |now, _, _| place.set(now), |_, _, _, _| {}).absolute().top_0().left_0().size_full())
            .child(self.lit_picture(lk, folder, nth, scale).absolute().left(px(corner.0)).top(px(corner.1)))
            .on_scroll_wheel(cx.listener(move |this, event: &ScrollWheelEvent, _, cx| {
                if let Some(lk) = this.looking().filter(|_| event.modifiers.secondary() || event.modifiers.control) { lk.lit.led = Some(nth) }
                this.ground_wheel(Which::Lit(nth), event, cx)
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                window.focus(&this.focus);
                this.lit_press(nth, event, cx)
            }))
            .on_mouse_down(MouseButton::Middle, cx.listener(move |this, event: &MouseDownEvent, _, cx| this.lit_press(nth, event, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(move |this, event: &MouseUpEvent, window, cx| this.lit_release(nth, event, window, cx)))
            .on_mouse_up(MouseButton::Middle, cx.listener(move |this, event: &MouseUpEvent, window, cx| this.lit_release(nth, event, window, cx)))
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| this.lit_move(nth, event, cx)))
            .on_hover(cx.listener(|this, on: &bool, _, cx| if let Some(lk) = this.looking().filter(|lk| !*on && lk.lit.over.is_some()) {
                lk.lit.over = None;
                cx.notify();
            }));
        div().flex().flex_col().flex_none().w(px(room.0)).child(head).child(ground)
    }

    /// The figure itself. Where it is not lit it is dimmed; a panel there that has leads has a thin frame, the one pointed at
    /// and the one asked about say how many.
    fn lit_picture(&self, lk: &Looking, folder: &Path, nth: usize, scale: f32) -> Div {
        let (run, one) = (&lk.run, &lk.lit.figures[nth]);
        let Some(figure) = run.figure(one.figure) else { return div() };
        let (lead, size) = (lk.open_lead(), (one.size.0 * scale, one.size.1 * scale));
        let own: Vec<_> = run.panels_of(figure.id).collect();
        let with: BTreeSet<usize> = lk.leads().iter().filter(|lead| !lead.cut).flat_map(Lead::panels).collect();
        let lit = |id: usize| one.panels.contains(&id) || lk.lit.of == Some(id);
        // To whole pixels, so that no line shows between one dimmed part and the next.
        let on_screen = |rect: [usize; 4]| boxed(rect).map(|v| (v * scale).round());
        let dim = if one.panels.is_empty() { vec![] } else { around((size.0.ceil(), size.1.ceil()), &own.iter().filter(|panel| lit(panel.id)).map(|panel| on_screen(panel.rect)).collect::<Vec<_>>()) };
        // Where a group's panels stand close, a number is left off rather than set on one of them.
        let of_group: Vec<(usize, [f32; 4])> = own.iter().filter(|panel| one.panels.contains(&panel.id)).map(|panel| (panel.id, on_screen(panel.rect))).collect();
        let places: Vec<[f32; 4]> = of_group.iter().map(|(_, rect)| *rect).collect();
        let bare = |id: usize| of_group.iter().position(|(one, _)| *one == id).is_some_and(|nth| covers(&places, nth));
        let frames = own.iter().filter_map(|panel| {
            let (of_lead, asked, over) = (one.panels.contains(&panel.id), lk.lit.of == Some(panel.id), lk.lit.over == Some(panel.id));
            if !of_lead && !asked && !over && !with.contains(&panel.id) { return None }
            let [x0, y0, x1, y1] = on_screen(panel.rect);
            let wide = if of_lead || asked || over { 2. } else { 1. };
            let colour = if of_lead || asked { Theme::accent() } else if over { Theme::text_secondary() } else { Theme::text_tertiary() };
            let grow = |from: f32, to: f32| { let out = OUTSIDE.max((LEAST - (to - from)) / 2.); (from - out, to - from + 2. * out) };
            let ((x, w), (y, h)) = (grow(x0, x1), grow(y0, y1));
            let words = if asked || over {
                let about = lk.about(panel.id);
                Some(format!("{} · {}", run.nth(panel.id), if about == 0 { t("没有线索").to_string() } else { tn!("{n} 条线索", "{n}", about, "lead") }))
            } else { (of_lead && !bare(panel.id)).then(|| run.nth(panel.id)) };
            Some(div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h)).border_color(colour).map(|d| if wide > 1. { d.border_2() } else { d.border_1() }).when(asked && !of_lead, |d| d.border_dashed())
                .children(words.map(|words| div().absolute().left(px(-wide)).top(px(-15. - wide)).h(px(15.)).px(px(4.)).rounded_t(px(4.)).bg(colour).whitespace_nowrap().text_size(px(10.)).line_height(px(15.)).text_color(Theme::on_accent()).child(words))))
        }).collect::<Vec<_>>();
        let outlines: Vec<Vec<[f32; 2]>> = lead.into_iter().flat_map(|lead| one.panels.iter().flat_map(move |id| lead.outlines(*id).into_iter().map(move |outline| (*id, outline)))).filter_map(|(id, outline)| {
            let [x, y, _, _] = boxed(run.panel(id)?.rect);
            Some(outline.iter().map(|corner| [corner[0] + x, corner[1] + y]).collect())
        }).collect();
        div().w(px(size.0)).h(px(size.1)).bg(gpui::white())
            .child(img(folder.join(&figure.picture)).absolute().top_0().left_0().w(px(size.0)).h(px(size.1)))
            .child(canvas(|_, _, _| {}, move |bounds, _, window, _| for [x0, y0, x1, y1] in &dim {
                window.paint_quad(fill(Bounds { origin: bounds.origin + point(px(*x0), px(*y0)), size: gpui::size(px(x1 - x0), px(y1 - y0)) }, Theme::bg_body().opacity(DIMMED)));
            }).absolute().top_0().left_0().size_full())
            .children(frames)
            .when(!outlines.is_empty(), |d| d.child(outlines_over(outlines, scale, size, 2.)))
    }

    /// The open lead's panels, each under its name, in so much room without the line over it: beside one another, or
    /// `aside` over one another.
    pub(crate) fn lead_pair(&self, run: &Picturing, folder: &Path, lead: &Lead, room: At, aside: bool, cx: &mut Context<Self>) -> Div {
        let Some(lk) = self.lib.as_ref().and_then(|lib| lib.picturing.as_ref()) else { return div() };
        let (ids, shown): (Vec<usize>, Vec<_>) = shown_of(run, lead).into_iter().unzip();
        let n = ids.len().max(1) as f32;
        // Over one another at the figure's side, beside one another under it; a frame is a pixel each way.
        let (wide, tall) = if aside { (room.0, (room.1 - (n - 1.) * HEAD) / n) } else { ((room.0 - (n - 1.) * GAP) / n, room.1) };
        let last = ids.len().saturating_sub(1);
        let mut tools = Some(self.lead_tools(&lk.compared, lead, cx));
        let each: Vec<Div> = self.lead_pictures(&lk.compared, folder, lead, shown, (wide - 2., tall - 2.), true, cx).into_iter().zip(ids).enumerate().map(|(nth, (picture, id))| {
            let (figure, number, file) = panel_name(run, id);
            let head = div().flex().flex_none().items_center().gap(px(8.)).w(px(wide)).h(px(HEAD)).text_size(text_px(12.))
                // The number is what is looked for: the names give way to it.
                .child(div().id(("lead-pair-name", nth)).flex().flex_1().min_w_0().text_color(Theme::text_secondary()).tooltip(ui::tip(panel_words(run, id)))
                    .child(div().min_w_0().truncate().child(SharedString::from(named(figure, wide)))).child(div().flex_none().whitespace_nowrap().child(format!("\u{a0}· {}", nth_words(&number))))
                    .when(!file.is_empty() && wide >= FILE_FROM, |d| d.child(div().flex_1().min_w_0().truncate().ml(px(8.)).text_color(Theme::text_tertiary()).child(SharedString::from(file)))))
                .children(if nth == if aside { 0 } else { last } { tools.take() } else { None });
            div().flex().flex_col().flex_none().w(px(wide)).child(head).child(div().flex_none().w(px(wide)).h(px(tall)).rounded(px(8.)).border_1().border_color(Theme::line()).overflow_hidden().child(picture))
        }).collect();
        div().flex().flex_none().w(px(room.0)).map(|d| if aside { d.flex_col() } else { d.gap(px(GAP)) }).children(each)
    }
}

#[cfg(test)]
mod tests {
    use super::{around, parts, rooms};
    use crate::audit_ground::{Ground, Which, GROUND};
    use crate::audit_pictures::{Looking, Zoom};
    use wisp_core::audit::pictures::{Compared, Figure, Lead, Picturing, Proposed, Source};

    /// Three figures with two panels each, and what was found of them.
    fn looking(leads: Vec<(&str, [usize; 2], Vec<usize>)>) -> Looking {
        let mut run = Picturing::new("paper", vec![]);
        let panel = |x: usize| Proposed { rect: [x, 100, x + 100, 200], left: false, why: "", units: vec![] };
        let figure = |page: usize| (Figure { page, label: format!("Figure {page}"), w: 1000, h: 800, ..Default::default() }, vec![panel(50), panel(850)]);
        run.found(vec![Source { name: "paper.pdf".into(), ..Default::default() }], vec![figure(1), figure(2), figure(3)]);
        let id = |nth: usize| run.panels[nth].id;
        let leads = leads.into_iter().enumerate().map(|(n, (kind, two, also))| Lead { id: n + 1, kind: kind.into(), first: id(two[0]), second: id(two[1]), also: also.into_iter().map(id).collect(), ..Default::default() }).collect();
        run.finish(Compared { leads, checks: vec!["one".into()], ..Default::default() });
        Looking::new(run)
    }

    /// The figures on show with the panels lit on each, by their places.
    fn lit(lk: &Looking) -> Vec<(usize, Vec<usize>)> {
        lk.lit.figures.iter().map(|one| (lk.run.figures.iter().position(|figure| figure.id == one.figure).unwrap(), one.panels.iter().map(|id| lk.run.panels.iter().position(|panel| panel.id == *id).unwrap()).collect())).collect()
    }

    #[test]
    fn the_next_lead_of_a_figure_moves_the_light_alone() {
        let mut lk = looking(vec![("within", [0, 0], vec![]), ("reuse", [0, 1], vec![]), ("reuse", [1, 2], vec![]), ("alike", [0, 1], vec![2, 4, 5])]);
        let parts = parts(1400., 800.);
        lk.light(parts);
        assert_eq!(lit(&lk), vec![(0, vec![0])]);
        // Made larger at its panel, it stays so with the next lead, and is as much smaller as that takes to be seen whole.
        let id = lk.run.panels[0].id;
        let (ground, size) = lk.ground_of(Which::Lit(0)).unwrap();
        ground.look_at(size, [50., 100., 150., 200.], true);
        let (large, place) = (ground.zoom, ground.place.clone());
        assert!(large > 3.);
        lk.light(parts);
        assert_eq!(lk.lit.figures[0].ground.zoom, large);
        lk.go(Some(2));
        lk.light(parts);
        let one = &lk.lit.figures[0];
        let (corner, scale, room) = (one.ground.corner(one.size), one.ground.scale(), one.ground.room.get());
        assert!(one.ground.zoom > 1. && one.ground.zoom < large && corner.0 + 50. * scale >= 0. && corner.0 + 950. * scale <= room.0, "{corner:?} {scale} {room:?}");
        assert!(std::rc::Rc::ptr_eq(&place, &one.ground.place) && lit(&lk) == vec![(0, vec![0, 1])]);
        // On another figure as well: that one as it fits, the first as it was left.
        let zoom = one.ground.zoom;
        lk.go(Some(3));
        lk.light(parts);
        assert_eq!((lit(&lk), lk.lit.figures[0].ground.zoom, lk.lit.figures[1].ground.zoom), (vec![(0, vec![1]), (1, vec![2])], zoom, 1.));
        // A group on three figures: the surest pair's with all of it there, then the others, round and round.
        lk.go(Some(4));
        lk.light(parts);
        assert_eq!(lit(&lk), vec![(0, vec![0, 1])]);
        for at in [vec![(1, vec![2])], vec![(2, vec![4, 5])], vec![(0, vec![0, 1])]] {
            lk.turn(true);
            lk.light(parts);
            assert_eq!(lit(&lk), at);
        }
        lk.turn(false);
        lk.light(parts);
        assert_eq!(lit(&lk), vec![(2, vec![4, 5])]);
        // With no lead open the figures stay, and nothing is lit. The keys are for the figure last worked in.
        assert_eq!((lk.led(), lk.zoom_lit(0, Zoom::In), lk.led(), lk.zoom_lit(7, Zoom::In)), (None, true, Some(0), false));
        lk.go(None);
        lk.light(parts);
        assert_eq!(lit(&lk), vec![(2, vec![])]);
        // Too narrow for a figure, nothing is there to be worked in.
        lk.light(None);
        assert!(lk.ground_of(Which::Lit(0)).is_none() && lk.led().is_none() && lk.run.panel(id).is_some());
    }

    #[test]
    fn a_panel_leads_to_the_leads_about_it() {
        let mut lk = looking(vec![("within", [0, 0], vec![]), ("seam", [1, 1], vec![]), ("reuse", [1, 2], vec![]), ("alike", [0, 4], vec![2, 1])]);
        let ids: Vec<usize> = lk.run.panels.iter().map(|panel| panel.id).collect();
        let parts = parts(1400., 800.);
        lk.ask(Some(ids[1]));
        assert_eq!((lk.asked(), lk.shown(), lk.current), (Some(ids[1]), vec![2, 3, 4], Some(2)));
        // One on show already stays; of the group the look with that panel is on show.
        lk.go(Some(4));
        lk.ask(Some(ids[2]));
        lk.light(parts);
        assert_eq!((lk.shown(), lk.current, lit(&lk)), (vec![3, 4], Some(4), vec![(1, vec![2])]));
        // The same one again, and every lead is listed; the figures stay, and another time the surest pair's come first.
        lk.ask(Some(ids[2]));
        lk.light(parts);
        assert_eq!((lk.asked(), lk.shown().len(), lk.current, lit(&lk)), (None, 4, Some(4), vec![(1, vec![2])]));
        lk.go(Some(3));
        lk.go(Some(4));
        lk.light(parts);
        assert_eq!(lit(&lk), vec![(0, vec![0, 1]), (2, vec![4])]);
        // One without a lead: said of it on the figure, and the list stays as it is.
        lk.ask(Some(ids[5]));
        assert_eq!((lk.lit.of, lk.asked(), lk.about(ids[5]), lk.shown().len(), lk.current), (Some(ids[5]), None, 0, 4, Some(4)));
        // Struck out, a lead is about nothing.
        lk.run.cut(1, true);
        lk.run.cut(4, true);
        lk.ask(Some(ids[0]));
        assert_eq!((lk.asked(), lk.shown()), (None, vec![2, 3]));
    }

    #[test]
    fn what_is_not_lit_is_dimmed_once() {
        let area = |boxes: &[[f32; 4]]| boxes.iter().map(|[x0, y0, x1, y1]| (x1 - x0) * (y1 - y0)).sum::<f32>();
        assert_eq!(around((100., 50.), &[]), vec![[0., 0., 100., 50.]]);
        assert_eq!(around((100., 50.), &[[10., 10., 30., 20.]]), vec![[0., 0., 100., 10.], [0., 10., 10., 20.], [30., 10., 100., 20.], [0., 20., 100., 50.]]);
        // Two beside one another at other heights, one in another, and one past the figure's edge.
        let lit = [[10., 10., 30., 30.], [40., 20., 60., 40.], [12., 12., 20., 20.], [90., 45., 120., 70.]];
        let dim = around((100., 50.), &lit);
        assert_eq!(area(&dim), 5000. - 400. - 400. - 50.);
        for (n, a) in dim.iter().enumerate() {
            let apart = |b: &[f32; 4]| a[2] <= b[0] || b[2] <= a[0] || a[3] <= b[1] || b[3] <= a[1];
            assert!(dim[n + 1..].iter().all(apart) && lit.iter().all(apart), "{a:?}");
        }
        assert!(around((100., 50.), &[[0., 0., 100., 50.]]).is_empty());
    }

    #[test]
    fn the_page_is_parted_where_there_is_room() {
        assert_eq!(parts(800., 700.), None);
        for (width, height) in [(850., 700.), (1356., 780.), (1476., 1150.), (1956., 1150.), (2600., 600.)] {
            let parts = parts(width, height).unwrap();
            let across = if parts.aside { parts.figure.0 + parts.pair.0 } else { assert_eq!(parts.figure.0, parts.pair.0); parts.figure.0 };
            let down = if parts.aside { parts.figure.1 } else { parts.figure.1 + parts.pair.1 };
            assert!(parts.list + across <= width && down <= height && parts.figure.0 >= 400. && parts.figure.1 > parts.pair.1 * 0.99, "{width} {height} {parts:?}");
        }
        assert!(!parts(1476., 1150.).unwrap().aside && parts(1956., 1150.).unwrap().aside);
    }

    #[test]
    fn two_figures_share_the_room_as_both_are_larger() {
        let room = (900., 700.);
        assert_eq!(rooms(&[(500., 500.)], room), (vec![room], false));
        // Upright ones beside one another, wide ones over one another.
        let (beside, side) = rooms(&[(1000., 1600.), (1200., 1500.)], room);
        assert!(side && beside.len() == 2 && beside[0] == (444., 700.));
        let (over, side) = rooms(&[(2000., 500.), (1800., 600.)], room);
        assert!(!side && over[0].0 == 900. && over[0].1 < 350.);
        assert!((Ground::fit((1000., 500.), (436., 700.)) - (436. - 2. * GROUND) / 1000.).abs() < 1e-5);
    }
}
