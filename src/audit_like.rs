//! The panels most like the one picked (`wisp_core::audit::pictures::Likest`): a row of small pictures, the likest first, each
//! with where it is. It stands under the tray where the panels are settled (`audit_pictures.rs`) and under the open lead's panels
//! where their figure is beside the leads (`audit_where.rs`). What the comparing found to be the same picture comes first and is
//! called that. The others are only the likest there are: every panel has some, so they have no number, no colour and no word
//! that makes more of them, and are no leads.
//!
//! One of the row clicked is set beside the panel picked, made larger together with it as an open lead's two are
//! (`Looking::pair`): among the leads in their place, where the panels are settled in the figure's. From there the person can
//! take the two down as a lead of their own (`Act::Note`, `Picturing::note`), which is in the list, in the record and in what is
//! handed on, marked as theirs.
//!
//! The comparing keeps what the row is made of beside the record (`Kept::like`); it is read in the background when a record is
//! opened and when a comparing ended, and told of every few seconds while one goes on (`picture_like`). A record compared by an
//! earlier build has none of it: the row's place says so, and that the comparing would have to be done again, which only a click
//! does (`Act::Relike`). The leads stay as they are through it.

use crate::app::{Cmd, Workspace};
use crate::audit::Do;
use crate::audit_pictures::{how_long, panel_name, panel_picture, panel_words, short, Act, Looking, SHORT};
use crate::i18n::t;
use crate::theme::{text_px, Theme};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::path::Path;
use wisp_core::audit::pictures::{Known, Lead, Likest, Picturing, Stage, LIKE_SHOWN};
use wisp_net::pictured;

/// A small picture of the row, the words under it and the gap to the next; the line over them.
const PICTURE: (f32, f32) = (96., 62.);
const WORDS: f32 = 16.;
const GAP: f32 = 10.;
const HEAD: f32 = 30.;
/// The number the two set beside one another go by while they are looked at: no lead has it.
const PAIR: usize = usize::MAX;

/// What the window has of it.
#[derive(Default)]
pub(crate) struct Alike {
    known: Option<Likest>,
    /// The panel picked and the one of its row it is held against, with how they agree where that is known.
    pair: Option<Lead>,
    strip: ScrollHandle,
}

impl Alike {
    pub fn take(&mut self, known: Likest) {
        self.known = Some(known);
    }

    pub fn unpair(&mut self) {
        self.pair = None;
    }
}

/// How high the row is, so wide, in at most so many lines, whatever is known. Where nothing over it has to stay as large,
/// it is as high as what it says (`Looking::like_tall`).
pub(crate) fn tall(run: &Picturing, width: f32, lines: usize) -> f32 {
    let line = PICTURE.1 + WORDS * if crate::audit_pictures::several(run) { 2. } else { 1. } + 4. + GAP;
    HEAD + across(width).map_or(1, |across| LIKE_SHOWN.div_ceil(across).clamp(1, lines)) as f32 * line
}

/// How many stand beside one another.
fn across(width: f32) -> Option<usize> {
    Some(((width + GAP) / (PICTURE.0 + GAP)).floor() as usize).filter(|across| *across > 0)
}

impl Looking {
    /// The panel the row is about: the one picked, or among the leads the one asked about, where its figure is on show.
    fn like_of(&self) -> Option<usize> {
        if self.on_leads() { self.lit.of.filter(|_| self.lit.beside.get()) } else { self.picked.filter(|id| self.run.panel(*id).is_some_and(|panel| panel.figure == self.figure)) }
    }

    pub(crate) fn like_tall(&self, width: f32, lines: usize) -> f32 {
        let of = self.like_of().zip(self.alike.known.as_ref()).is_some_and(|(panel, known)| matches!(known.of(&self.run, panel), Known::Of(of, _) if !of.is_empty()));
        if of { tall(&self.run, width, lines) } else { HEAD }
    }

    /// The two set beside one another: another panel picked, there are none.
    pub(crate) fn pair(&self) -> Option<&Lead> {
        self.alike.pair.as_ref().filter(|pair| self.like_of() == Some(pair.first))
    }

    /// Whether something was compared, so that there is a row to keep a place for: the figure over it does not change its size
    /// when a panel is picked.
    pub(crate) fn likens(&self) -> bool {
        self.run.stage == Stage::Comparing || self.run.stopped.is_some() || !self.run.checks.is_empty() || self.alike.known.as_ref().is_some_and(|known| !known.is_empty())
    }

    /// Set one of the row beside the panel it is of. Among the leads the lead of the two is gone to, when there is one.
    pub(crate) fn set_beside(&mut self, other: usize) {
        let Some(panel) = self.like_of().filter(|panel| *panel != other && self.run.panel(other).is_some()) else { return };
        let again = self.pair().is_some_and(|pair| pair.second == other);
        (self.alike.pair, self.compared) = (None, Default::default());
        if again { return }
        let lead = self.leads().iter().find(|lead| !lead.cut && lead.is_of(panel, other)).map(|lead| lead.id);
        if let Some(id) = lead { return self.go(Some(id)) }
        let found = self.alike.known.as_ref().and_then(|known| known.how(panel, other)).cloned();
        self.alike.pair = Some(Lead { id: PAIR, first: panel, second: other, found, ..Default::default() });
    }

    /// The two beside one another are a lead of the person's: among the leads it is gone to.
    pub(crate) fn note_pair(&mut self) {
        let Some(Lead { first, second, found, .. }) = self.pair().cloned() else { return };
        if self.run.note(first, second, found).is_none() { return }
        self.put_early();
        if !self.on_leads() { return }
        let id = self.leads().iter().find(|lead| lead.is_of(first, second)).map(|lead| lead.id);
        self.group = None;
        self.go(id);
    }
}

impl Workspace {
    /// Read how like the panels are to one another, as far as that was written down, in the background.
    pub(crate) fn picture_like(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let Some(lk) = lib.picturing.as_ref().filter(|lk| !lk.run.id.is_empty()) else { return };
        let (library, id, folder, run) = (lib.info.id.clone(), lk.run.id.clone(), lib.store.check_folder(&lk.run.id), lk.run.clone());
        let work = cx.background_executor().spawn(async move { pictured::likest(&run, &folder) });
        cx.spawn(async move |this, cx| {
            let known = work.await;
            let _ = this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| {
                // One that began meanwhile says it itself, and knows more.
                let Some(lk) = this.lib.as_mut().and_then(|lib| lib.picturing.as_mut()).filter(|lk| lk.run.id == id && lk.run.stage != Stage::Comparing) else { return };
                lk.alike.take(known);
                cx.notify();
            }));
        }).detach();
    }

    /// The row: what it is of, and the panels most like that, or why there is nothing to say of it. `lines`, as many as it may
    /// take; with one, it goes sideways.
    pub(crate) fn like_row(&self, lk: &Looking, folder: &Path, width: f32, lines: usize, cx: &mut Context<Self>) -> Div {
        let act = |act: Act| Cmd::Audit(Do::Picture(act));
        let run = &lk.run;
        let room = div().flex().flex_col().flex_none().w(px(width)).h(px(tall(run, width, lines)));
        let head = || div().flex().flex_none().items_center().gap(px(8.)).w(px(width)).h(px(HEAD)).text_size(text_px(12.)).text_color(Theme::text_secondary());
        let quiet = |words: String| room_with(head(), words);
        let Some(panel) = lk.like_of() else { return room.child(quiet(t("点一个子图，这里列出和它最像的").into())) };
        let nth = crate::audit_pictures::nth_words(&panel_name(run, panel).1);
        let again = |this: &Self, cx: &mut Context<Self>| {
            let (panels, pairs) = run.pairs();
            ui::secondary_button("like-again", t("重比一遍")).h(text_px(26.)).text_size(text_px(12.)).tooltip(ui::tip(tf!("{}。线索不会变，比的时候可以接着看，也可以停下", "It takes {}. The leads stay as they are; go on looking at them meanwhile, or stop it", how_long(panels, pairs)))).on_click(this.on(act(Act::Relike), cx))
        };
        let (of, partly) = match lk.alike.known.as_ref().map(|known| known.of(run, panel)) {
            None => return room,
            Some(Known::Left) => return room.child(quiet(tf!("{nth} 没有参与比对，没有和别的比过", "{nth} is not compared, so nothing is known of those like it"))),
            // Compared, and what was kept of it is gone: as good as an earlier build's.
            Some(Known::Not) if !(run.stage == Stage::Done || run.settled()) || run.stopped.is_some() => return room.child(quiet(tf!("{nth} 还没有比过，比对后这里列出和它最像的", "{nth} was not compared yet. Those most like it are listed here once it is"))),
            Some(Known::Old | Known::Not) => return room.child(room_with(head(), t("这是旧版本比的，没有记下哪些子图彼此最像").into()).when(!lk.working(), |d| d.child(again(self, cx)))),
            Some(Known::Of(of, _)) if of.is_empty() => return room.child(quiet(tf!("没有别的子图可以和{nth} 比", "There is no other panel to hold {nth} against"))),
            Some(Known::Of(of, partly)) => (of, partly),
        };
        let pair = lk.pair();
        // The two on show: their lead, or the way to make them one.
        let lead = pair.and_then(|pair| lk.run.leads.iter().find(|lead| !lead.cut && lead.is_of(pair.first, pair.second)));
        let done = pair.map(|_| match lead {
            Some(lead) if lk.run.settled() && !lk.working() => ui::secondary_button("like-lead", tf!("看线索 I{}", "Go to lead I{}", lead.id)).h(text_px(26.)).text_size(text_px(12.)).on_click(self.on(act(Act::ToLead(lead.id)), cx)).into_any_element(),
            Some(_) => div().flex_none().text_color(Theme::text_tertiary()).child(t("已经是线索")).into_any_element(),
            None => ui::secondary_button("like-note", t("记为线索")).h(text_px(26.)).text_size(text_px(12.)).tooltip(ui::tip(t("把这两个子图记成一条你自己的线索：和别的线索一样可以交给对话、复制、划掉"))).on_click(self.on(act(Act::Note), cx)).into_any_element(),
        });
        let going = lk.run.stage == Stage::Comparing || lk.run.stopped.is_some();
        let head = head()
            .child(div().flex_none().child(tf!("和{nth} 最像的", "Most like {nth}")))
            .child(div().flex_1().min_w_0().truncate().text_color(Theme::text_tertiary()).child(if partly { t("不含旧版本比过的") } else if going { t("目前比过的里") } else { "" }))
            .when(partly && pair.is_none() && !lk.working(), |d| d.child(again(self, cx)))
            .children(done)
            .children(pair.map(|_| ui::icon_action("like-close", "x", Theme::text_tertiary(), format!("{} {}", if lk.on_leads() { t("回到线索") } else { t("回到图") }, crate::shortcuts::pretty("escape"))).on_click(self.on(act(Act::Unpair), cx))));
        let several = crate::audit_pictures::several(run);
        let pictures = of.into_iter().filter_map(|(id, how)| {
            let one = run.panel(id)?;
            let (figure, number, file) = panel_name(run, id);
            let shown = lk.open_lead().is_some_and(|lead| lead.is_of(panel, id) || pair.is_some_and(|pair| pair.second == id)) && (pair.is_some() || lk.on_leads());
            let same = how.is_some();
            let picture = panel_picture(folder, run.figure(one.figure)?, one.rect, (PICTURE.0 - 4., PICTURE.1 - 4.), 4., vec![]);
            Some(div().id(("like", id)).flex().flex_col().flex_none().gap(px(4.)).w(px(PICTURE.0)).cursor_pointer().tooltip(ui::tip(if same { format!("{}\n{}", panel_words(run, id), t("比对认定是同一张图")) } else { panel_words(run, id) }))
                .child(div().relative().flex().items_center().justify_center().w(px(PICTURE.0)).h(px(PICTURE.1)).rounded(px(6.)).overflow_hidden().border_1().border_color(if shown { Theme::accent() } else { Theme::line_strong() }).when(shown, |d| d.border_2().bg(Theme::accent_soft())).hover(|s| s.border_color(Theme::accent()))
                    .child(picture)
                    .when(same, |d| d.child(div().absolute().top(px(3.)).left(px(3.)).px(px(4.)).rounded(px(4.)).bg(Theme::danger_soft()).text_size(px(10.)).line_height(px(15.)).text_color(Theme::danger()).child(tf!("重复", "Same picture")))))
                .child(div().flex().w(px(PICTURE.0)).h(px(WORDS)).text_size(px(11.)).line_height(px(WORDS)).text_color(Theme::text_secondary()).child(div().min_w_0().truncate().child(SharedString::from(short(figure, SHORT)))).child(div().flex_none().whitespace_nowrap().child(format!("\u{a0}· {number}"))))
                .when(several, |d| d.child(div().w(px(PICTURE.0)).h(px(WORDS)).mt(px(-4.)).truncate().text_size(px(10.5)).line_height(px(WORDS)).text_color(Theme::text_tertiary()).child(SharedString::from(file))))
                .on_click(self.on(act(Act::Pair(id)), cx)))
        }).collect::<Vec<_>>();
        let strip = div().id("like-strip").flex().flex_1().min_h_0().w(px(width)).gap(px(GAP)).track_scroll(&lk.alike.strip).map(|d| if lines > 1 { d.flex_wrap().content_start().overflow_y_scroll() } else { d.overflow_x_scroll() }).children(pictures);
        room.child(head).child(strip)
    }
}

/// The line over the row with nothing under it.
fn room_with(head: Div, words: String) -> Div {
    head.child(div().min_w_0().truncate().text_color(Theme::text_tertiary()).child(words))
}

#[cfg(test)]
mod tests {
    use crate::audit_pictures::Looking;
    use crate::audit_where::parts;
    use wisp_core::audit::pictures::{Compared, Figure, Kept, Lead, Like, Likest, Picturing, Proposed, Source, Stage};
    use wisp_core::audit::reuse::Match;

    /// A figure with four panels, of which the first two agree, and what is kept of how like they are.
    fn looking() -> (Looking, Vec<usize>, Likest) {
        let mut run = Picturing::new("paper", vec![]);
        let panel = |x: usize| Proposed { rect: [x, 100, x + 100, 200], left: false, why: "", units: vec![] };
        run.found(vec![Source { name: "paper.pdf".into(), ..Default::default() }], vec![(Figure { page: 1, w: 1000, h: 800, ..Default::default() }, vec![panel(0), panel(200), panel(400), panel(600)])]);
        let ids: Vec<usize> = run.panels.iter().map(|panel| panel.id).collect();
        let how = Match { inliers: 40, outline_1: vec![[0., 0.], [9., 0.], [0., 9.]], outline_2: vec![[1., 1.], [9., 1.], [1., 9.]], ..Default::default() };
        let mut kept = Kept::default();
        kept.fit(&run);
        kept.like.insert(ids[0], vec![Like { panel: ids[1], points: 40, gist: 9000 }, Like { panel: ids[3], points: 9, gist: 8000 }, Like { panel: ids[2], points: 8, gist: 9900 }]);
        kept.found.push((ids[0], ids[1], how.clone()));
        run.finish(Compared { leads: vec![Lead { id: 1, kind: "reuse".into(), first: ids[0], second: ids[1], found: Some(how), ..Default::default() }], checks: vec!["one".into()], ..Default::default() });
        let mut lk = Looking::new(run);
        lk.alike.take(kept.likest());
        (lk, ids, kept.likest())
    }

    #[test]
    fn one_of_the_row_is_set_beside_the_panel_and_taken_down() {
        let (mut lk, ids, _) = looking();
        lk.light(parts(1400., 800.));
        // Nothing is picked: there is nothing to set it beside.
        lk.set_beside(ids[3]);
        assert!(lk.pair().is_none());
        lk.ask(Some(ids[0]));
        // The two the comparing found are that lead.
        lk.set_beside(ids[1]);
        assert_eq!((lk.pair(), lk.current), (None, Some(1)));
        // The others stand in its place, and are gone with the next click, another lead or another panel.
        for away in 0..4 {
            lk.set_beside(ids[3]);
            assert_eq!(lk.open_lead().map(|lead| (lead.first, lead.second, lead.found.is_some())), Some((ids[0], ids[3], false)));
            match away {
                0 => lk.set_beside(ids[3]),
                1 => lk.go(Some(1)),
                2 => lk.alike.unpair(),
                _ => lk.ask(Some(ids[2])),
            }
            assert_eq!((lk.pair(), lk.open_lead().map(|lead| lead.id)), (None, Some(1)));
        }
        // Taken down, it is a lead and gone to; struck out and taken down again, it counts again.
        lk.ask(Some(ids[0]));
        lk.set_beside(ids[3]);
        lk.note_pair();
        assert_eq!((lk.pair(), lk.current, lk.shown(), lk.run.leads[1].is_own()), (None, Some(2), vec![1, 2], true));
        lk.run.cut(2, true);
        lk.set_beside(ids[3]);
        assert!(lk.pair().is_some());
        lk.note_pair();
        assert_eq!((lk.run.open(), lk.run.leads.len()), (2, 2));
    }

    #[test]
    fn it_is_taken_down_among_the_panels_and_while_the_comparing_goes_on() {
        let (mut lk, ids, _) = looking();
        lk.run.choose_again();
        lk.picked = Some(ids[0]);
        // Among the panels also the two that are a lead are set beside one another, with what agrees.
        lk.set_beside(ids[1]);
        assert!(lk.pair().is_some_and(|pair| pair.found.is_some()) && lk.movable().is_none());
        lk.set_beside(ids[2]);
        lk.note_pair();
        assert!(lk.pair().is_some() && lk.run.leads.len() == 2 && lk.run.settled());
        // Compared on: it is in the list meanwhile, after what is found, and at the end.
        lk.run.stopped = Some((3, 6));
        lk.begin(false);
        let found = |id: usize, first: usize, second: usize| Lead { id, kind: "reuse".into(), first, second, ..Default::default() };
        lk.bring(vec![found(1, ids[0], ids[1])]);
        lk.early_open = true;
        let own = lk.shown()[1];
        assert!(own > 1 && lk.leads()[1].is_own());
        // Another one taken down while it goes on.
        lk.light(parts(1400., 800.));
        lk.ask(Some(ids[0]));
        lk.set_beside(ids[3]);
        lk.note_pair();
        assert_eq!((lk.shown().len(), lk.leads()[2].second, lk.current), (3, ids[3], Some(lk.leads()[2].id)));
        // The first is struck out, and found by the comparing after all: both are so at the end.
        lk.strike(own, true);
        lk.bring(vec![found(1, ids[0], ids[1]), found(2, ids[1], ids[2])]);
        assert_eq!(lk.leads().iter().map(|lead| (lead.is_own(), lead.cut)).collect::<Vec<_>>(), vec![(false, false), (false, false), (true, true), (true, false)]);
        lk.finish(Compared { leads: vec![found(1, ids[1], ids[2]), found(2, ids[0], ids[1])], checks: vec!["all".into()], ..Default::default() });
        assert_eq!(lk.run.leads.iter().map(|lead| (lead.id, lead.is_own(), lead.cut)).collect::<Vec<_>>(), vec![(1, false, false), (2, false, false), (3, true, true), (4, true, false)]);
        assert_eq!((lk.current, lk.run.stage), (Some(4), Stage::Done));
    }

    #[test]
    fn compared_again_for_the_row_the_leads_stay_as_they_are() {
        let (mut lk, ids, _) = looking();
        let leads = lk.run.leads.clone();
        lk.light(parts(1400., 800.));
        lk.begin(true);
        // They keep their numbers and their page, whatever is told meanwhile; one struck out and one taken down are so at the end.
        lk.bring(vec![]);
        assert!(lk.on_leads() && lk.numbered() && lk.leads() == &leads[..] && lk.current == Some(1));
        lk.ask(Some(ids[0]));
        lk.set_beside(ids[2]);
        lk.note_pair();
        assert_eq!((lk.shown(), lk.current), (vec![1, 2], Some(2)));
        lk.strike(1, true);
        lk.finish(Compared { leads: leads.clone(), checks: vec!["one".into()], ..Default::default() });
        assert_eq!((lk.run.stage, lk.current, lk.run.leads.iter().map(|lead| (lead.id, lead.is_own(), lead.cut)).collect::<Vec<_>>()), (Stage::Done, Some(2), vec![(1, false, true), (2, true, false)]));
        // Begun among the panels, the person stays there.
        lk.run.choose_again();
        lk.begin(true);
        assert!(!lk.on_leads());
        lk.finish(Compared { leads, checks: vec!["one".into()], ..Default::default() });
        assert!(lk.run.settled() && !lk.on_leads());
    }
}
