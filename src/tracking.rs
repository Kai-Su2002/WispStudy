//! 修订模式 in 写作: a manuscript put into it shows what changed since then
//! in the section on show. Words that came lie on a tint, words that went
//! are drawn struck through where they stood (the editor draws them and
//! never holds them: `input::Ghost`), and a paragraph that went is a struck
//! line of its own. Under the manuscript one line goes from change to
//! change: each is accepted (the baseline moves) or rejected (the
//! baseline's words come back, one step of the editor's Undo), or all of
//! the section's at once. The comparison is the engine's
//! (`wisp_core::tracking`), made anew only when the text or its baseline
//! changed, not every frame.

use crate::app::{Cmd, Modal, Workspace};
use crate::i18n::t;
use crate::input::{Ghost, Place};
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use wisp_core::tracking::{self, Change, Kind};

/// What 修订模式 knows of the library open, read from the store before a frame (`track_tend`).
#[derive(Default)]
pub struct Tracking {
    /// Read since the library was opened, or since something changed what is in the store (`stale`).
    loaded: bool,
    pub stale: bool,
    /// The manuscripts in 修订模式.
    on: HashSet<String>,
    /// The manuscript whose baselines are held, and those baselines by section.
    manuscript: String,
    baselines: HashMap<String, String>,
    /// The comparison of the section on show, as it was made last.
    seen: Option<Seen>,
    /// The change being looked at: its place among those of the section on show.
    pub at: Option<usize>,
    /// How citations that went read: made from the baselines, as the manuscript read before (a fingerprint of what it
    /// was made from, and the formatter), only while some citation went.
    before: Option<(u64, wisp_core::cite::Formatter)>,
    /// How many changes stand in each section of the manuscript on show, with a fingerprint of the text and baseline
    /// they were counted for: counted again only when either changed.
    counts: HashMap<String, (u64, usize)>,
}

/// Where a bar in the margin stands: beside these bytes of the text, or beside the n-th of the words drawn that are
/// not written (a paragraph that went).
pub enum Bar {
    Text(Range<usize>),
    Ghost(usize),
}

/// The section on show compared with its baseline.
struct Seen {
    section: String,
    text: String,
    base: String,
    /// Those that show (`Change::shows`): what is drawn, counted and gone through.
    changes: Vec<Change>,
}

/// What the line of changes and the manuscript's button can be told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Do {
    /// 修订模式 on (true) or off for the manuscript on show; off with changes standing asks first.
    Turn(bool),
    /// Off, what stands kept as it is (the dialog's answer).
    Stop,
    /// Look at a change: its place among the section's.
    Go(usize),
    /// The next change (true) or the one before.
    Step(bool),
    Accept(usize),
    Reject(usize),
    AcceptAll,
    RejectAll,
    /// 全部接受 taken back: the section's baseline as it was.
    Restore(String, String),
}

/// One line, at most `most` characters.
fn clipped(text: &str, most: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= most { line } else { format!("{}…", line.chars().take(most).collect::<String>()) }
}

/// What a paragraph that went says, as the editor draws it struck: its words without their Markdown, on one line.
fn struck_line(words: &str) -> String {
    let plain = wisp_core::markdown::plain(words);
    let plain = if plain.trim().is_empty() { words.to_string() } else { plain };
    plain.split('\n').map(str::trim).filter(|line| !line.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Words that went from inside a paragraph, as drawn struck: without the marks of emphasis they had (`**`), unless
/// those marks are all that went; on one line.
fn struck_words(words: &str) -> String {
    let bare: String = words.chars().filter(|c| !matches!(c, '*' | '_')).collect();
    let shown = if bare.trim().is_empty() { words } else { bare.as_str() };
    shown.replace('\n', " ")
}

impl Tracking {
    /// Whether this manuscript is in 修订模式.
    pub fn is_on(&self, manuscript: &str) -> bool {
        self.on.contains(manuscript)
    }

    /// The baseline of a section of the manuscript on show; a section added since has an empty one.
    fn base_of(&self, section: &str) -> &str {
        self.baselines.get(section).map_or("", String::as_str)
    }
}

impl Workspace {
    /// Whether the manuscript on show is in 修订模式.
    pub(crate) fn tracking_on(&self) -> bool {
        self.lib.as_ref().is_some_and(|lib| lib.writing.tracking.is_on(&lib.writing.manuscript))
    }

    /// Before the frame: what is in 修订模式 read when not known, and the section on show compared with its baseline
    /// when either changed since the last comparison.
    pub(crate) fn track_tend(&mut self, cx: &App) {
        let Some(lib) = self.lib.as_mut() else { return };
        let writing = &mut lib.writing;
        let tracking = &mut writing.tracking;
        if !tracking.loaded || tracking.stale || tracking.manuscript != writing.manuscript {
            tracking.on = lib.store.tracked_manuscripts().unwrap_or_default().into_iter().collect();
            tracking.manuscript = writing.manuscript.clone();
            tracking.baselines = if tracking.on.contains(&writing.manuscript) { lib.store.baselines(&writing.manuscript).unwrap_or_default() } else { HashMap::new() };
            (tracking.loaded, tracking.stale, tracking.seen) = (true, false, None);
            tracking.counts.clear();
        }
        if !tracking.on.contains(&writing.manuscript) {
            tracking.seen = None;
            return;
        }
        // Every section's count, for the outline and the foot: the one on show as it is being written.
        if let Some(manuscript) = writing.manuscripts.iter().find(|m| m.id == writing.manuscript) {
            use std::hash::{Hash, Hasher};
            let current = writing.editor.read(cx).text();
            for section in &manuscript.sections {
                let body = if section.id == writing.section_id && !writing.reading { current } else { section.body.as_str() };
                let base = tracking.base_of(&section.id);
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                (body, base).hash(&mut hasher);
                let print = hasher.finish();
                if tracking.counts.get(&section.id).is_some_and(|(made, _)| *made == print) { continue }
                let count = if body == base { 0 } else { tracking::compare(base, body).iter().filter(|change| change.shows(base, body)).count() };
                tracking.counts.insert(section.id.clone(), (print, count));
            }
        }
        if writing.reading {
            tracking.seen = None;
            return;
        }
        let text = writing.editor.read(cx).text();
        let base = tracking.base_of(&writing.section_id).to_string();
        let fresh = tracking.seen.as_ref().is_some_and(|seen| seen.section == writing.section_id && seen.text == text && seen.base == base);
        if fresh { return }
        let changes: Vec<Change> = tracking::compare(&base, text).into_iter().filter(|change| change.shows(&base, text)).collect();
        // Another section, or a change that was not ours: the one looked at may be another now.
        if tracking.seen.as_ref().is_none_or(|seen| seen.section != writing.section_id) { tracking.at = None }
        tracking.at = tracking.at.filter(|at| *at < changes.len());
        let cites = changes.iter().any(|change| change.removed(&base).contains("[@") || change.removed(&base).contains("[-@"));
        tracking.seen = Some(Seen { section: writing.section_id.clone(), text: text.to_string(), base, changes });
        // A citation that went is read as the manuscript read before: by a formatter made from the baselines.
        if !cites { return }
        use std::hash::{Hash, Hasher};
        let Some(manuscript) = lib.writing.current() else { return };
        let tracking = &lib.writing.tracking;
        let texts: Vec<&str> = manuscript.sections.iter().map(|section| tracking.base_of(&section.id)).collect();
        let Some((key, style)) = lib.citing.read.style() else { return };
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (&texts, lib.papers.len(), lib.citing.kept.len(), key).hash(&mut hasher);
        let made_from = hasher.finish();
        if tracking.before.as_ref().is_some_and(|(made, _)| *made == made_from) { return }
        let formatter = wisp_core::cite::Formatter::new(&texts, &crate::cite::index(lib), style, lib.writing.language());
        lib.writing.tracking.before = Some((made_from, formatter));
    }

    /// Words that went as drawn struck: their citations as the manuscript read them before, the marks of emphasis left out.
    fn track_read(&self, words: &str) -> String {
        let Some(lib) = self.lib.as_ref() else { return words.to_string() };
        match lib.writing.tracking.before.as_ref().filter(|_| words.contains('[')) {
            Some((_, formatter)) => wisp_core::cite::read_as(words, &formatter.labels(words, &crate::cite::index(lib)), 0..words.len()),
            None => words.to_string(),
        }
    }

    /// The changes of the section on show, with its text and baseline, while 修订模式 shows them.
    fn track_seen(&self) -> Option<(&[Change], &str, &str, Option<usize>)> {
        let lib = self.lib.as_ref()?;
        let tracking = &lib.writing.tracking;
        let seen = tracking.seen.as_ref().filter(|seen| seen.section == lib.writing.section_id && !lib.writing.reading)?;
        Some((&seen.changes, &seen.text, &seen.base, tracking.at))
    }

    /// What the editor draws for the changes of the section on show: the words that came on a tint, those that went
    /// where they stood, and a bar in the left margin beside each change (bytes of the text).
    pub(crate) fn track_marks(&self) -> (Vec<(Range<usize>, Hsla)>, Vec<Ghost>, Vec<Bar>) {
        let Some((changes, text, base, at)) = self.track_seen() else { return (vec![], vec![], vec![]) };
        let (mut tints, mut ghosts, mut bars) = (vec![], vec![], vec![]);
        for (n, change) in changes.iter().enumerate() {
            let pointed = at == Some(n);
            let added = change.added(text);
            if !added.trim().is_empty() {
                // The words, not the space around them.
                let lead = added.len() - added.trim_start().len();
                let range = change.now.start + lead..change.now.start + lead + added.trim().len();
                tints.push((range, if pointed { Theme::inserted_strong() } else { Theme::inserted() }));
            }
            let removed = change.removed(base);
            if !removed.trim().is_empty() {
                let ground = pointed.then(Theme::removed_ground);
                let read = self.track_read(removed);
                let ghost = match change.kind {
                    Kind::ParagraphRemoved => Ghost { at: change.now.start, text: struck_line(&read), place: if tracking::stands_before(text, change.now.start) { Place::Before } else { Place::End }, color: Theme::removed(), ground },
                    _ => Ghost { at: change.now.start, text: struck_words(&read), place: Place::Inline, color: Theme::removed(), ground },
                };
                // A paragraph that went has its bar beside its own line.
                if change.kind == Kind::ParagraphRemoved { bars.push(Bar::Ghost(ghosts.len())) }
                ghosts.push(ghost);
            }
            if change.kind != Kind::ParagraphRemoved { bars.push(Bar::Text(change.now.clone())) }
        }
        (tints, ghosts, bars)
    }

    /// The bars in the manuscript's left margin beside the changes, by where the editor last drew those bytes.
    pub(crate) fn render_track_bars(&self, bars: &[Bar], cx: &App) -> Vec<AnyElement> {
        let Some(lib) = self.lib.as_ref() else { return vec![] };
        let editor = lib.writing.editor.read(cx);
        let at = lib.writing.tracking.at;
        bars.iter()
            .enumerate()
            .filter_map(|(n, bar)| {
                let (top, bottom) = match bar {
                    Bar::Text(range) => (editor.top_of(range.start)?, editor.top_of(range.end)?),
                    Bar::Ghost(ghost) => editor.ghost_top(*ghost).map(|top| (top, top))?,
                };
                let color = if at == Some(n) { Theme::text_secondary() } else { Theme::text_tertiary().opacity(0.6) };
                Some(div().absolute().left(px(7.)).top(px(14.) + top + px(4.)).w(px(2.)).h((bottom - top).max(px(0.)) + px(18.)).rounded(px(1.)).bg(color).into_any_element())
            })
            .collect()
    }

    /// The foot's word on 修订模式: how many changes stand in the section, and in the manuscript when others have some.
    pub(crate) fn track_status(&self) -> Option<String> {
        let (changes, _, _, _) = self.track_seen()?;
        let here = changes.len();
        let all = self.track_count();
        Some(match (here, all) {
            (0, 0) => t("修订模式 · 还没有改动").to_string(),
            (here, all) if all > here => tf!("修订模式 · 这一节 {here} 处 · 全稿 {all} 处", "Track changes · {here} here · {all} in the manuscript"),
            (here, _) => tn!("修订模式 · {n} 处改动", "Track changes · {n}", here, "change"),
        })
    }

    /// How many changes stand in the whole manuscript on show, as counted before the frame.
    fn track_count(&self) -> usize {
        let Some(lib) = self.lib.as_ref() else { return 0 };
        let writing = &lib.writing;
        let Some(manuscript) = writing.current() else { return 0 };
        manuscript.sections.iter().map(|section| self.track_changes_in(&section.id)).sum()
    }

    /// How many changes stand in a section of the manuscript on show (the outline says it), as counted before the frame.
    pub(crate) fn track_changes_in(&self, section: &str) -> usize {
        let Some(lib) = self.lib.as_ref().filter(|lib| lib.writing.tracking.is_on(&lib.writing.manuscript)) else { return 0 };
        lib.writing.tracking.counts.get(section).map_or(0, |(_, count)| *count)
    }

    /// The manuscript's button: 修订模式, lit while on.
    pub(crate) fn render_track_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let on = self.tracking_on();
        let tip = if on { t("修订模式：开。从打开时起的改动都标在稿件里：新写的字带底色，删掉的字划线留在原处，一处一处接受或拒绝。点一下关闭。") } else { t("修订模式：关。打开后，从这时起的改动都会标出来：新写的字带底色，删掉的字划线留在原处，可以一处一处接受或拒绝。") };
        div()
            .id("write-track")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(text_px(26.))
            .rounded(px(6.))
            .cursor_pointer()
            .when(on, |d| d.bg(Theme::accent_soft()))
            .when(!on, |d| d.hover(|s| s.bg(Theme::hover())))
            .on_click(self.on(Cmd::Track(Do::Turn(!on)), cx))
            .tooltip(ui::tip(tip))
            .child(ui::icon("file-diff", 14., if on { Theme::accent() } else { Theme::text_secondary() }))
    }

    /// Under the manuscript, while the section on show has changes: which one is looked at, the way to the next and
    /// the one before, and to accept or reject it or all of them.
    pub(crate) fn render_track_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (changes, text, base, at) = self.track_seen()?;
        if changes.is_empty() { return None }
        let count = changes.len();
        let small = |id: &'static str, name: &'static str| ui::ghost_button(id, None, Some(t(name).into())).h(text_px(22.)).px(px(6.)).text_size(text_px(12.));
        let pointed = at.and_then(|at| Some((at, changes.get(at)?)));
        let (said, marks) = match pointed {
            Some((_, change)) => self.track_line(change, text, base),
            None => (t("点稿件里的一处改动，或用 ↓ 一处一处看").to_string(), vec![(0..0, HighlightStyle::default())]),
        };
        let quiet = pointed.is_none();
        let place = pointed.map_or(tn!("{n} 处改动", "{n}", count, "change"), |(at, _)| format!("{}/{count}", at + 1));
        Some(
            div()
                .flex()
                .flex_none()
                .flex_wrap()
                .items_center()
                .gap(px(4.))
                .mx(px(16.))
                .mb(px(8.))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(10.))
                .border_1()
                .border_color(Theme::line())
                .bg(Theme::bg_body())
                .child(div().flex_none().text_size(text_px(12.)).text_color(Theme::text_secondary()).child(place))
                .child(
                    div()
                        .id("track-line")
                        .flex_1()
                        .min_w(px(120.))
                        .px(px(6.))
                        .truncate()
                        .text_size(text_px(12.))
                        .text_color(if quiet { Theme::text_tertiary() } else { Theme::text() })
                        .when_some(pointed, |d, (at, _)| d.cursor_pointer().on_click(self.on(Cmd::Track(Do::Go(at)), cx)))
                        .child(StyledText::new(said).with_highlights(marks.into_iter().filter(|(range, _)| !range.is_empty()))),
                )
                .child(ui::ghost_button("track-prev", Some("chevron-up"), None).size(px(22.)).min_w(px(22.)).tooltip(ui::tip(t("上一处"))).on_click(self.on(Cmd::Track(Do::Step(false)), cx)))
                .child(ui::ghost_button("track-next", Some("chevron-down"), None).size(px(22.)).min_w(px(22.)).tooltip(ui::tip(t("下一处"))).on_click(self.on(Cmd::Track(Do::Step(true)), cx)))
                .when_some(pointed, |d, (at, _)| {
                    d.child(ui::primary_button("track-accept", t("接受")).h(text_px(22.)).px(px(9.)).text_size(text_px(12.)).tooltip(ui::tip(t("接受这一处：文字保持现在的样子，不再标出"))).on_click(self.on(Cmd::Track(Do::Accept(at)), cx)))
                        .child(small("track-reject", "拒绝").tooltip(ui::tip(t("拒绝这一处：换回原来的文字（可以撤销）"))).on_click(self.on(Cmd::Track(Do::Reject(at)), cx)))
                })
                .child(div().flex_none().w(px(1.)).h(px(14.)).mx(px(2.)).bg(Theme::line()))
                .child(small("track-accept-all", "全部接受").tooltip(ui::tip(t("接受这一节的全部改动"))).on_click(self.on(Cmd::Track(Do::AcceptAll), cx)))
                .child(small("track-reject-all", "全部拒绝").tooltip(ui::tip(t("拒绝这一节的全部改动，换回原来的文字（可以撤销）"))).on_click(self.on(Cmd::Track(Do::RejectAll), cx))),
        )
    }

    /// A change in one line: what went struck, then what came; words put in after a plus, with who last wrote the
    /// paragraph once two people write the manuscript.
    fn track_line(&self, change: &Change, text: &str, base: &str) -> (String, Vec<(Range<usize>, HighlightStyle)>) {
        let struck = HighlightStyle { color: Some(Theme::removed()), strikethrough: Some(StrikethroughStyle { thickness: px(1.), color: None }), ..Default::default() };
        let quiet = HighlightStyle { color: Some(Theme::text_tertiary()), ..Default::default() };
        // Citations as the manuscript reads them: those that went as it read before, those that came as it reads now.
        let came = self.lib.as_ref().map_or_else(|| change.added(text).to_string(), |lib| wisp_core::cite::read_as(text, &lib.citing.read.here, change.now.clone()));
        let (went, came) = (struck_line(&self.track_read(change.removed(base))), struck_line(&came));
        let (mut said, mut marks) = (String::new(), vec![]);
        match (went.is_empty(), came.is_empty()) {
            (false, true) => {
                let went = clipped(&went, 90);
                marks.push((0..went.len(), struck));
                said.push_str(&went);
            }
            (true, _) => {
                let plus = "＋ ";
                marks.push((0..plus.len(), quiet));
                said = format!("{plus}{}", clipped(&came, 90));
            }
            (false, false) => {
                let (went, arrow, came) = (clipped(&went, 36), "  →  ", clipped(&came, 70));
                marks.push((0..went.len(), struck));
                marks.push((went.len()..went.len() + arrow.len(), quiet));
                said = format!("{went}{arrow}{came}");
            }
        }
        if let Some(who) = self.signed_at(text, change.now.start) {
            let from = said.len();
            said.push_str(&format!("  · {who}"));
            marks.push((from..said.len(), quiet));
        }
        (said, marks)
    }

    pub(crate) fn run_track(&mut self, what: Do, cx: &mut Context<Self>) {
        match what {
            Do::Turn(true) => self.track_start(cx),
            Do::Turn(false) => self.track_ask_stop(cx),
            Do::Stop => self.track_stop(cx),
            Do::Go(n) => self.track_go(n, cx),
            Do::Step(on) => {
                let Some((changes, _, _, at)) = self.track_seen() else { return };
                let count = changes.len();
                if count == 0 { return }
                let next = match at {
                    None if on => 0,
                    None => count - 1,
                    Some(at) => if on { (at + 1) % count } else { (at + count - 1) % count },
                };
                self.track_go(next, cx);
            }
            Do::Accept(n) => self.track_accept(Some(n), cx),
            Do::AcceptAll => self.track_accept(None, cx),
            Do::Reject(n) => self.track_reject(Some(n), cx),
            Do::RejectAll => self.track_reject(None, cx),
            Do::Restore(section, body) => {
                let Some(lib) = self.lib.as_mut() else { return };
                if let Err(err) = lib.store.set_baseline(&section, &body) { return self.fail(format!("{err:#}"), cx) }
                lib.writing.tracking.baselines.insert(section, body);
                lib.writing.tracking.seen = None;
            }
        }
        cx.notify();
    }

    fn track_start(&mut self, cx: &mut Context<Self>) {
        // What is being typed is the text it starts from: kept as the editor has it, put together with whatever came
        // in from another meanwhile (`write_keep`), never written over it.
        let text = self.lib.as_ref().filter(|lib| lib.writing.section().is_some()).map(|lib| lib.writing.editor.read(cx).text().to_string());
        if let Some(text) = text { self.write_keep(&text, cx); }
        let Some(lib) = self.lib.as_mut() else { return };
        let id = lib.writing.manuscript.clone();
        if let Err(err) = lib.store.start_tracking(&id) { return self.fail(format!("{err:#}"), cx) }
        lib.writing.tracking.stale = true;
        self.say(t("修订模式已打开：从现在起的改动都会标出来"), cx);
    }

    /// Off: at once when nothing stands, else after saying that what stands is kept.
    fn track_ask_stop(&mut self, cx: &mut Context<Self>) {
        let standing = self.track_count();
        if standing == 0 { return self.track_stop(cx) }
        self.modal = Some(Modal::Confirm {
            title: t("关闭修订模式？").into(),
            message: tn!("还有 {n} 处改动没有接受或拒绝。关闭后文字保持现在的样子，这些改动都算接受，不再标出。", "{n} are neither accepted nor rejected. Turned off, the text stays as it is now: they are all accepted and no longer marked.", standing, "change"),
            action: t("全部接受并关闭").into(),
            cmd: Cmd::Track(Do::Stop),
        });
        cx.notify();
    }

    fn track_stop(&mut self, cx: &mut Context<Self>) {
        self.modal = None;
        let Some(lib) = self.lib.as_mut() else { return };
        let id = lib.writing.manuscript.clone();
        if let Err(err) = lib.store.stop_tracking(&id) { return self.fail(format!("{err:#}"), cx) }
        lib.writing.tracking.stale = true;
        lib.writing.tracking.at = None;
        self.say(t("修订模式已关闭"), cx);
    }

    /// Look at a change: lit more than the others, and in view.
    fn track_go(&mut self, n: usize, cx: &mut Context<Self>) {
        let Some(at) = self.track_seen().and_then(|(changes, _, _, _)| changes.get(n)).map(|change| change.now.start) else { return };
        let Some(lib) = self.lib.as_mut() else { return };
        lib.writing.tracking.at = Some(n);
        let writing = &lib.writing;
        let Some(top) = writing.editor.read(cx).top_of(at) else { return };
        let (seen, height) = (-writing.editor_scroll.offset().y, writing.editor_scroll.bounds().size.height);
        // A few lines above it stay in view, and room under it.
        if top < seen || top + px(120.) > seen + height { writing.editor_scroll.set_offset(point(px(0.), -(top - px(70.)).max(px(0.)))) }
    }

    /// Accept one change, or all of the section's: the baseline moves, the text stays. All of them can be taken back from the toast.
    fn track_accept(&mut self, which: Option<usize>, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let writing = &mut lib.writing;
        let Some(seen) = writing.tracking.seen.as_ref().filter(|seen| seen.section == writing.section_id) else { return };
        let (section, was) = (seen.section.clone(), seen.base.clone());
        let base = match which {
            Some(n) => {
                let Some(change) = seen.changes.get(n) else { return };
                tracking::accept(&seen.base, &seen.text, change)
            }
            None => seen.text.clone(),
        };
        let count = seen.changes.len();
        if let Err(err) = lib.store.set_baseline(&section, &base) { return self.fail(format!("{err:#}"), cx) }
        let tracking = &mut lib.writing.tracking;
        tracking.baselines.insert(section.clone(), base);
        tracking.seen = None;
        // The next change slides into its place.
        tracking.at = which.filter(|n| *n + 1 < count);
        if which.is_none() { self.say_undoable(tn!("已接受这一节的 {n} 处改动", "Accepted the {n} in this section", count, "change"), Cmd::Track(Do::Restore(section, was)), cx) }
    }

    /// Reject one change, or all of the section's: the baseline's words come back into the text, one step of its Undo.
    fn track_reject(&mut self, which: Option<usize>, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let writing = &mut lib.writing;
        let Some(seen) = writing.tracking.seen.as_ref().filter(|seen| seen.section == writing.section_id) else { return };
        // The text compared must be the editor's: a frame drawn since a key was typed has made it so.
        if seen.text != writing.editor.read(cx).text() { return }
        let (range, words) = match which {
            Some(n) => {
                let Some(change) = seen.changes.get(n) else { return };
                tracking::rejecting(&seen.base, &seen.text, change)
            }
            None => tracking::between(&seen.text, &seen.base),
        };
        let count = seen.changes.len();
        writing.tracking.at = which.filter(|n| *n + 1 < count);
        writing.editor.update(cx, |input, cx| input.replace_apart(range, &words, cx));
        if which.is_none() { self.say(tn!("已拒绝这一节的 {n} 处改动，可以用 ⌘Z 撤销", "Rejected the {n} in this section; ⌘Z takes it back", count, "change"), cx) }
    }

    /// A click on words that came, which no comment is about: that change is looked at.
    pub(crate) fn track_clicked(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let caret = lib.writing.editor.read(cx).caret();
        let Some(n) = self.track_seen().and_then(|(changes, _, _, _)| changes.iter().position(|change| change.now.start <= caret && caret <= change.now.end && !change.now.is_empty())) else { return };
        if let Some(lib) = self.lib.as_mut() { lib.writing.tracking.at = Some(n) }
        cx.notify();
    }

    /// A click on words that went, drawn struck: their change is looked at. `n` is their place among the words the
    /// editor was given, which are the changes that have words that went, in order.
    pub(crate) fn track_ghost_clicked(&mut self, n: usize, cx: &mut Context<Self>) {
        let Some((changes, _, base, _)) = self.track_seen() else { return };
        let Some(at) = changes.iter().enumerate().filter(|(_, change)| !change.removed(base).trim().is_empty()).nth(n).map(|(at, _)| at) else { return };
        if let Some(lib) = self.lib.as_mut() { lib.writing.tracking.at = Some(at) }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring in gpui's own `test` attribute.
    use super::{clipped, struck_line, struck_words};

    #[test]
    fn what_went_is_drawn_without_its_marks() {
        assert_eq!(struck_words("**very** "), "very ");
        assert_eq!(struck_words("**"), "**");
        assert_eq!(struck_words("a\nb"), "a b");
        assert_eq!(struck_line("- an item with **bold**"), "• an item with bold");
        assert_eq!(struck_line("# 方法"), "方法");
        assert_eq!(clipped("根系生长很快", 3), "根系生…");
    }
}
