//! 过标题: the papers waiting for a decision gone through by their titles, many at a time. It is the way through
//! what a search brought in (the inbox, `Library::inbox`), which nobody has looked at yet and which is not on the
//! list until it is decided. A row is a title with its journal and year; the keys decide the row they are on, the
//! ticked rows are decided together. A paper decided leaves the rows, and one of the inbox joins the library's list;
//! each step is a write of 筛选记录 and goes back with Z (`screen_record.rs`).

use crate::app::{Cmd, Library, ScreenMode, Step, Workspace};
use crate::context::Nav;
use crate::i18n::{label, t};
use crate::screen_confirm::breakdown;
use crate::theme::{Theme, text_px};
use crate::translate::Translated;
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::collections::HashSet;
use std::ops::Range;
use wisp_core::ai;
use wisp_core::model::{Paper, SCREENINGS};
use wisp_core::screening;
use wisp_core::settings::Task;
use wisp_core::store::translation_key;
use wisp_core::translation::Field;

/// What 过标题 holds while it is on show.
#[derive(Default)]
pub struct Titles {
    pub ticked: HashSet<String>,
    /// Where a Shift-click or a Shift-arrow stretches the ticks from.
    pub anchor: Option<String>,
    /// The row the keys are on.
    pub cursor: Option<String>,
    /// Only the papers this run of a search brought in (its import batch), as 检索 asked.
    pub batch: Option<String>,
    /// Only these papers: those a difference of 归纳 fits, or those a search set beside the decisions found.
    pub only: Option<Only>,
    /// The row in full under the list was put away (×), until a row is clicked.
    pub put_away: bool,
    /// The papers whose titles 翻译题目 was asked for while they were rows on show. Once every row on show is one of
    /// them, the button shows the source titles again; a row that came since (a search run, the rows widened) has it
    /// offer 翻译题目 anew. Kept when the face is entered again.
    pub asked: HashSet<String>,
}

/// A choice of papers 过标题 is kept to, and what it is called on the chip that says so.
pub struct Only {
    pub label: String,
    pub ids: HashSet<String>,
}

/// Everything 过标题 does, as one command (`Cmd::Titles`).
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// 过标题 opened from 检索: on the papers of this run of a search.
    Open(String),
    /// 过标题 opened on a choice of papers, under this name (归纳, a search set beside the decisions).
    Only(String, Vec<String>),
    /// Every paper waiting again, not only one run's or one choice.
    AllRuns,
    /// A row's box: ticked or not; with Shift, the stretch from the last one ticked.
    Tick(String, bool),
    /// A click on a row's title: the keys act on it, and it is shown in full under the list again.
    Cursor(String),
    /// Every row on show ticked, or none.
    TickAll(bool),
    /// The ticked rows get this status together.
    Decide(String),
    /// The × of the row in full under the list.
    Close,
    /// 翻译题目: translations on show, the rows' titles kept from earlier read in, the others asked as one batch.
    Translate,
}

/// How many words of a title the rows' filter matched: every word typed is in it.
fn has_words(title: &str, words: &[String]) -> bool {
    let title = title.to_lowercase();
    words.iter().all(|word| title.contains(word.as_str()))
}

impl Library {
    /// The rows of 过标题: the papers waiting for a decision, in the queue's order (those with a suggestion first),
    /// of one run of a search when 检索 asked for it, whose titles hold every word of `words`.
    pub fn title_rows(&self, words: &str) -> Vec<&Paper> {
        let words: Vec<String> = words.split_whitespace().map(str::to_lowercase).collect();
        let (batch, only) = (self.screen.titles.batch.as_ref(), self.screen.titles.only.as_ref());
        self.screen_queue().into_iter().filter(|p| p.screening == "pending" && batch.is_none_or(|batch| self.inbox_from.get(&p.id) == Some(batch)) && only.is_none_or(|only| only.ids.contains(&p.id)) && has_words(&p.title, &words)).collect()
    }

    /// A paper's title translated, while translations are on show and this one has come back (`prompt` is
    /// `ai::translation_prompt` of the settings, which the translation is kept under).
    pub fn title_translation(&self, paper: &Paper, prompt: &str) -> Option<&str> {
        if !self.show_translation { return None }
        match self.translations.get(&translation_key(&paper.title, prompt)) {
            Some(Translated::Done(text)) => Some(text),
            _ => None,
        }
    }

    /// What 过标题 is kept to: a choice of papers by its name, or the run of a search as its card names it
    /// (「PubMed：root[Title]」 and when it ran).
    fn titles_run(&self) -> Option<String> {
        if let Some(only) = self.screen.titles.only.as_ref() { return Some(only.label.clone()) }
        let batch = self.screen.titles.batch.as_ref()?;
        Some(self.batches.iter().find(|run| run.id == *batch).map_or(t("一次检索").to_string(), |run| format!("{} · {}", crate::i18n::import_label(&run.label), wisp_core::time::short_time(&run.started_at))))
    }
}

impl Workspace {
    /// What is typed in 过标题's field.
    fn title_words(&self, cx: &App) -> String {
        self.lib.as_ref().map(|lib| lib.screen.titles_find.read(cx).text().to_string()).unwrap_or_default()
    }

    /// The ids of the rows on show, in their order.
    fn title_ids(&self, cx: &App) -> Vec<String> {
        let words = self.title_words(cx);
        self.lib.as_ref().map(|lib| lib.title_rows(&words).iter().map(|p| p.id.clone()).collect()).unwrap_or_default()
    }

    pub(crate) fn run_titles(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Do::Open(batch) => {
                self.run(Cmd::ScreenMode(ScreenMode::Titles), window, cx);
                if let Some(lib) = self.lib.as_mut() { lib.screen.titles.batch = Some(batch) }
            }
            Do::Only(label, ids) => {
                self.run(Cmd::ScreenMode(ScreenMode::Titles), window, cx);
                if let Some(lib) = self.lib.as_mut() { lib.screen.titles.only = Some(Only { label, ids: ids.into_iter().collect() }) }
            }
            Do::AllRuns => {
                if let Some(lib) = self.lib.as_mut() { (lib.screen.titles.batch, lib.screen.titles.only) = (None, None) }
            }
            Do::Tick(id, stretch) => {
                let ids = self.title_ids(cx);
                let Some(lib) = self.lib.as_mut() else { return };
                let titles = &mut lib.screen.titles;
                let from = titles.anchor.as_ref().filter(|_| stretch).and_then(|anchor| ids.iter().position(|other| other == anchor));
                match (from, ids.iter().position(|other| *other == id)) {
                    (Some(from), Some(to)) => titles.ticked.extend(ids[from.min(to)..=from.max(to)].iter().cloned()),
                    _ => if !titles.ticked.remove(&id) { titles.ticked.insert(id.clone()); },
                }
                titles.anchor = Some(id.clone());
                titles.cursor = Some(id);
            }
            Do::Cursor(id) => {
                if let Some(lib) = self.lib.as_mut() { lib.screen.titles.put_away = false }
                self.titles_cursor(id, window, cx);
            }
            Do::TickAll(on) => {
                let ids = self.title_ids(cx);
                let Some(lib) = self.lib.as_mut() else { return };
                if on { lib.screen.titles.ticked.extend(ids) } else { lib.screen.titles.ticked.clear() }
            }
            Do::Decide(status) => self.titles_decide(&status, window, cx),
            Do::Close => {
                if let Some(lib) = self.lib.as_mut() { lib.screen.titles.put_away = true }
            }
            Do::Translate => self.titles_translate(cx),
        }
        cx.notify();
    }

    /// 翻译题目: the titles of the rows on show in the language of 翻译 (设置 › AI › 任务), so a reader decides by
    /// them. What is kept from earlier is shown at once; the rest is one batch of translations (`translate_batch`),
    /// its card over the page with how far it is and 停止. A title is asked once: what comes back is kept in the library.
    fn titles_translate(&mut self, cx: &mut Context<Self>) {
        let ids = self.title_ids(cx);
        let Some(lib) = self.lib.as_mut() else { return };
        lib.show_translation = true;
        self.load_title_translations();
        let prompt = ai::translation_prompt(&self.settings.translation_prompt);
        let Some(lib) = self.lib.as_ref() else { return };
        let wanted: Vec<String> = ids.iter().filter(|id| lib.paper(id).is_some_and(|paper| !paper.title.trim().is_empty() && lib.title_translation(paper, prompt).is_none())).cloned().collect();
        if !wanted.is_empty() {
            if let Some(missing) = self.settings.profile_for_or_default(Task::Translate).missing() {
                return self.fail(tf!("翻译题目需要一个模型服务（{}）。在设置 › AI 里配置后再试。", "Translating titles needs a model service ({}). Set one up in Settings › AI first.", t(missing)), cx);
            }
            if lib.translation_run.as_ref().is_some_and(|run| run.batch.running()) { return self.say(t("已有批量翻译正在进行，请等这一轮结束。"), cx) }
        }
        // The rows count as asked only once their batch is under way: else the button stays 翻译题目.
        if let Some(lib) = self.lib.as_mut() { lib.screen.titles.asked.extend(ids) }
        if !wanted.is_empty() { self.translate_batch(wanted, Field::Title, cx) }
    }

    /// Put the keys on a row; a paper open beside the list follows it.
    fn titles_cursor(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        lib.screen.titles.cursor = Some(id.clone());
        if lib.selected.is_some() { self.select(Some(id), window, cx) }
        cx.notify();
    }

    /// The ticked rows on show get `status` together, as one write of 筛选记录 that Z takes back whole.
    fn titles_decide(&mut self, status: &str, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.title_ids(cx);
        let Some(lib) = self.lib.as_ref() else { return };
        let ticked: Vec<&Paper> = ids.iter().filter(|id| lib.screen.titles.ticked.contains(*id)).filter_map(|id| lib.paper(id)).collect();
        if ticked.is_empty() { return }
        let decisions: Vec<_> = ticked.iter().map(|paper| crate::screen_record::decision(paper, status, &screening::reason_for(paper, lib.current_suggestion(&paper.id), status))).collect();
        let counts = screening::tally(decisions.iter().map(|d| d.status.as_str()));
        // The keys go on from the first row left after the ticked ones.
        let gone: HashSet<&str> = ticked.iter().map(|p| p.id.as_str()).collect();
        let at = lib.screen.titles.cursor.as_ref().and_then(|id| ids.iter().position(|other| other == id)).unwrap_or(0);
        let next = ids.iter().skip(at).chain(ids.iter().take(at).rev()).find(|id| !gone.contains(id.as_str())).cloned();
        let criteria = lib.info.criteria.clone();
        let mut written = None;
        if !self.change(cx, |lib| {
            written = Some(lib.store.record_screenings(None, "titles", &criteria, &decisions)?);
            Ok(())
        }) { return }
        let Some(lib) = self.lib.as_mut() else { return };
        if let Some(id) = written { lib.screen.steps.push(Step::Confirmation(id)) }
        let titles = &mut lib.screen.titles;
        titles.ticked.clear();
        titles.anchor = None;
        titles.cursor = next.clone();
        if lib.selected.is_some() { self.select(next, window, cx) }
        self.say(tn!("已写入 {n} 篇：{}。按 Z 撤销。", "Saved {n}: {}. Press Z to undo.", decisions.len(), "paper", breakdown(&counts)), cx);
    }

    /// The row to go on from once the paper `id` has been decided by a key: the one after it, else the one before.
    pub(crate) fn titles_after(&self, id: &str, cx: &App) -> Option<String> {
        let ids = self.title_ids(cx);
        let at = ids.iter().position(|other| other == id)?;
        ids.get(at + 1).or(at.checked_sub(1).and_then(|before| ids.get(before))).cloned()
    }

    /// A paper decided by a key on 过标题 leaves the rows: the keys go on to `next`.
    pub(crate) fn titles_moved(&mut self, gone: &str, next: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        lib.screen.titles.ticked.remove(gone);
        lib.screen.titles.cursor = next.clone();
        if lib.selected.is_some() { self.select(next, window, cx) }
    }

    /// A key of 筛选 on 过标题: about the row the keys are on.
    pub(crate) fn titles_key(&mut self, key: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.title_ids(cx);
        let Some(lib) = self.lib.as_ref() else { return };
        let Some(id) = lib.screen.titles.cursor.as_ref().filter(|id| ids.contains(id)).or(ids.first()).cloned() else { return };
        // The first key only shows which row the keys are on.
        if lib.screen.titles.cursor.as_deref() != Some(id.as_str()) { return self.titles_cursor(id, window, cx) }
        let cmd = match key {
            "space" | "x" => Cmd::Titles(Do::Tick(id, false)),
            "a" => match lib.current_suggestion(&id) {
                Some(suggestion) => Cmd::ScreenDecide(id, suggestion.verdict.clone()),
                None => return self.say(t("这一篇还没有按当前目标的建议。"), cx),
            },
            "s" => Cmd::ToggleStar(id),
            "g" => Cmd::ScreenAskOne(id),
            key => match screening::status_of(key).filter(|status| *status != "pending") {
                Some(status) => Cmd::ScreenDecide(id, status.to_string()),
                None => return,
            },
        };
        self.run(cmd, window, cx);
    }

    /// The arrow keys on 过标题: the row the keys are on; with Shift the ticks stretch along; ⌘A ticks every row.
    pub(crate) fn titles_nav(&mut self, nav: Nav, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.title_ids(cx);
        if ids.is_empty() { return }
        if nav == Nav::MarkAll { return self.run(Cmd::Titles(Do::TickAll(true)), window, cx) }
        let Some(lib) = self.lib.as_mut() else { return };
        let (at, last) = (lib.screen.titles.cursor.as_ref().and_then(|id| ids.iter().position(|other| other == id)), ids.len() - 1);
        let to = match (nav, at) {
            (Nav::First, _) => 0,
            (Nav::Last, _) => last,
            (Nav::Up | Nav::MarkUp, None) => last,
            (_, None) => 0,
            (Nav::Up | Nav::MarkUp, Some(at)) => at.saturating_sub(1),
            (Nav::Down | Nav::MarkDown, Some(at)) => (at + 1).min(last),
            (Nav::PageUp | Nav::Left, Some(at)) => at.saturating_sub(10),
            (Nav::PageDown | Nav::Right, Some(at)) => (at + 10).min(last),
            _ => return,
        };
        lib.screen.titles_scroll.scroll_to_item(to, if at.is_some_and(|at| to > at) { ScrollStrategy::Bottom } else { ScrollStrategy::Top });
        let titles = &mut lib.screen.titles;
        if matches!(nav, Nav::MarkUp | Nav::MarkDown) {
            // The stretch starts at the row the keys were on.
            let from = titles.anchor.as_ref().and_then(|anchor| ids.iter().position(|other| other == anchor)).or(at).unwrap_or(to);
            if titles.anchor.is_none() { titles.anchor = Some(ids[from].clone()) }
            titles.ticked.extend(ids[from.min(to)..=from.max(to)].iter().cloned());
        } else {
            titles.anchor = Some(ids[to].clone());
        }
        self.titles_cursor(ids[to].clone(), window, cx);
    }

    pub fn render_screen_titles(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let words = self.title_words(cx);
        let lib = self.lib.as_ref().unwrap();
        let titles = &lib.screen.titles;
        let rows = lib.title_rows(&words);
        let waiting = lib.screen_queue().iter().filter(|p| p.screening == "pending").count();
        let ticked = rows.iter().filter(|p| titles.ticked.contains(&p.id)).count();
        let narrow = width < 620.;

        let top = ui::column_head()
            .gap(px(12.))
            .child(div().flex_none().text_size(text_px(ui::HEAD_TITLE)).font_weight(FontWeight::SEMIBOLD).child(t("筛选")))
            .child(ui::hint("titles-hint", t("只看题目，一次过很多篇：勾选几篇一起纳入或排除，也可以用按键一篇篇判断。判断过的文献离开这张表；检索或共享带来的文献判断之后才进入文献列表。每一步都记在筛选记录里，按 Z 撤销。")))
            .child(self.render_screen_modes(cx));

        // Where the rows come from, and the words they are narrowed to.
        let run = lib.titles_run().map(|run| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(4.))
                .h(text_px(26.))
                .pl(px(10.))
                .pr(px(4.))
                .rounded(px(13.))
                .bg(Theme::accent_soft())
                .text_size(text_px(12.))
                .text_color(Theme::accent())
                .child(div().min_w_0().max_w(px(320.)).truncate().child(tf!("只看：{run}", "Only: {run}")))
                .child(ui::icon_action("titles-all-runs", "x", Theme::accent(), t("看全部待判断的文献")).on_click(self.on(Cmd::Titles(Do::AllRuns), cx)))
        });
        let small = |id: &'static str, text: &'static str| ui::ghost_button(id, None, Some(text.into())).h(text_px(26.)).text_size(text_px(12.));
        // 翻译题目 until every row on show was asked for (those that came since are asked with the next click); then it
        // shows the source titles again, as 显示原文 does everywhere.
        let translated = lib.show_translation && rows.iter().all(|p| titles.asked.contains(&p.id));
        let translate = ui::ghost_button("titles-translate", Some("languages"), Some(if translated { t("显示原文").into() } else { t("翻译题目").into() }))
            .h(text_px(26.))
            .text_size(text_px(12.))
            .when(lib.show_translation, |d| d.text_color(Theme::accent()))
            .on_click(self.on(if translated { Cmd::ToggleTranslation } else { Cmd::Titles(Do::Translate) }, cx));
        let narrowed = titles.batch.is_some() || titles.only.is_some();
        let count = if words.trim().is_empty() && !narrowed { tf!("待判断 {waiting} 篇", "{waiting} pending") } else { tf!("{} 篇，共 {waiting} 篇待判断", "{} of {waiting} pending", rows.len()) };
        let tools = div()
            .flex()
            .flex_none()
            .items_center()
            .flex_wrap()
            .gap(px(8.))
            .px(px(16.))
            .py(px(10.))
            .child(div().w(px(if narrow { 180. } else { 260. })).flex_none().child(ui::field(&lib.screen.titles_find, window, cx)))
            .children(run)
            .child(div().flex_none().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(count))
            .child(div().flex_1())
            .when(!rows.is_empty(), |d| d.child(self.render_screen_order(cx)).child(translate).child(small("titles-all", t("全选")).on_click(self.on(Cmd::Titles(Do::TickAll(true)), cx))).child(small("titles-none", t("全不选")).on_click(self.on(Cmd::Titles(Do::TickAll(false)), cx))));

        if rows.is_empty() {
            let (title, hint) = match (words.trim().is_empty(), narrowed) {
                (false, _) => (t("没有题目里有这些词的文献"), t("换几个词，或清空上面的输入框。")),
                (true, true) if titles.only.is_some() => (t("这一条里的都判断过了"), t("判断过的文献已经离开这张表。回到「归纳」看下一条，或者看全部待判断的文献。")),
                (true, true) => (t("这次检索带来的都判断过了"), t("判断过的文献已经离开这张表；已纳入的在文献列表里，不确定的留到下一轮。")),
                (true, false) => (t("没有待判断的文献"), t("检索或共享带来的新文献会先出现在这里，判断之后才进入文献列表。")),
            };
            let all = narrowed.then(|| ui::secondary_button("titles-empty-all", t("看全部待判断的文献")).on_click(self.on(Cmd::Titles(Do::AllRuns), cx)));
            return div().flex().flex_col().size_full().child(top).child(tools).child(div().flex().flex_col().flex_1().items_center().justify_center().gap(px(4.)).border_t_1().border_color(Theme::line()).child(ui::empty_state("check", title, hint).flex_none()).children(all)).into_any_element();
        }

        let list = uniform_list("title-rows", rows.len(), cx.processor(move |this, range: Range<usize>, _, cx| this.render_title_rows(range, narrow, cx))).track_scroll(lib.screen.titles_scroll.clone()).flex_1();
        // The row the keys are on, in full: its authors and abstract, and what the assistant said of it.
        let prompt = ai::translation_prompt(&self.settings.translation_prompt);
        let cursor = titles.cursor.as_ref().filter(|_| !titles.put_away).and_then(|id| rows.iter().find(|p| p.id == *id)).map(|paper| {
            let beside = lib.selected.as_deref() == Some(paper.id.as_str());
            let close = ui::ghost_button("titles-cursor-close", Some("x"), None).h(text_px(24.)).min_w(px(24.)).tooltip(ui::tip(t("收起详情"))).on_click(self.on(Cmd::Titles(Do::Close), cx));
            let open = ui::ghost_button("titles-beside", Some("file-text"), Some(if beside { t("收起").into() } else if lib.pdf_file(&paper.id).is_some() { t("对照 PDF").into() } else { t("完整记录").into() })).h(text_px(24.)).text_size(text_px(12.)).on_click(self.on(Cmd::ScreenBeside, cx));
            let mut about: Vec<String> = vec![crate::i18n::short_authors(paper), paper.journal.clone(), paper.year.map(|y| y.to_string()).unwrap_or_default()];
            about.retain(|part| !part.is_empty());
            let summary = if paper.abstract_text.trim().is_empty() { div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(t("没有摘要。")) } else { self.selectable(format!("titles-abstract-{}", paper.id), paper.abstract_text.clone(), cx).text_size(text_px(13.)).line_height(text_px(21.)).text_color(Theme::text_secondary()) };
            div()
                .id("titles-cursor")
                .flex()
                .flex_col()
                .flex_none()
                .gap(px(6.))
                .max_h(px(240.))
                .overflow_y_scroll()
                .px(px(16.))
                .py(px(10.))
                .border_t_1()
                .border_color(Theme::line())
                .child(div().flex().items_center().gap(px(8.)).child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(paper.title.clone())).child(open).child(close))
                // The translated title under its source, which is what a search or a citation needs.
                .children(lib.title_translation(paper, prompt).map(|text| div().text_size(text_px(13.)).line_height(text_px(20.)).text_color(Theme::text_secondary()).child(text.to_string())))
                .when(!about.is_empty(), |d| d.child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(ui::one_line(&about.join(" · ")))))
                .child(summary)
                .when(lib.suggestions.contains_key(&paper.id), |d| d.child(self.render_advice(paper, false, cx)))
        });

        let hint = |key: &'static str, what: &'static str| div().flex().flex_none().items_center().gap(px(5.)).child(ui::keycap(key)).child(what);
        let summary = if ticked == 0 { t("勾选几篇一起判断，或用按键判断光标所在的一篇。").to_string() } else { tf!("已勾选 {ticked} 篇。", "{ticked} checked.") };
        let foot = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(8.))
            .px(px(16.))
            .py(px(12.))
            .border_t_1()
            .border_color(Theme::line())
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.))
                    .child(div().flex_1().min_w(px(160.)).text_size(text_px(12.)).text_color(Theme::text_secondary()).child(summary))
                    .when(ticked > 0, |d| {
                        d.child(ui::secondary_button("titles-irrelevant", tf!("排除所选 {ticked} 篇", "Exclude {ticked}")).on_click(self.on(Cmd::Titles(Do::Decide("irrelevant".into())), cx)))
                            .child(ui::primary_button("titles-include", tf!("纳入所选 {ticked} 篇", "Include {ticked}")).on_click(self.on(Cmd::Titles(Do::Decide("included".into())), cx)))
                    }),
            )
            .child(div().flex().flex_wrap().items_center().gap_x(px(14.)).gap_y(px(6.)).text_size(text_px(11.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(hint("↑↓", t("移动"))).child(hint("Space", t("勾选 / 不勾选"))).child(hint("Shift ↑↓", t("连续勾选"))).child(hint("Y", t("纳入"))).child(hint("U", t("不确定"))).child(hint("N", t("排除"))).child(hint("Enter", t("完整记录"))).child(hint("Z", t("撤销"))).child(hint("Esc", t("回到队列"))));

        div().flex().flex_col().size_full().child(top).child(tools).child(div().flex().flex_col().flex_1().min_h(px(200.)).border_t_1().border_color(Theme::line()).child(list)).children(cursor).child(foot).into_any_element()
    }

    fn render_title_rows(&mut self, range: Range<usize>, narrow: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let words = self.title_words(cx);
        let Some(lib) = self.lib.as_ref() else { return vec![] };
        let titles = &lib.screen.titles;
        let rows = lib.title_rows(&words);
        let prompt = ai::translation_prompt(&self.settings.translation_prompt);
        range
            .filter_map(|i| {
                let paper = rows.get(i)?;
                let id = |part: &str| SharedString::from(format!("titles-{part}-{}", paper.id));
                let (ticked, on_cursor) = (titles.ticked.contains(&paper.id), titles.cursor.as_deref() == Some(paper.id.as_str()));
                let tick = div()
                    .id(id("tick"))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(28.))
                    .cursor_pointer()
                    .on_click(cx.listener({
                        let id = paper.id.clone();
                        move |this, ev: &ClickEvent, window, cx| this.run(Cmd::Titles(Do::Tick(id.clone(), ev.modifiers().shift)), window, cx)
                    }))
                    .child(crate::extract::tick_box(ticked, true));
                let mut about: Vec<String> = vec![paper.journal.clone(), paper.year.map(|y| y.to_string()).unwrap_or_default()];
                about.retain(|part| !part.is_empty());
                // What the assistant suggested, where it has: the title pass may follow it or not.
                let advice = lib.current_suggestion(&paper.id).map(|s| ui::status_chip(&s.verdict, &tf!("建议{}", "Suggests {}", label(&SCREENINGS, &s.verdict))));
                let text = div()
                    .id(id("text"))
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .items_center()
                    .gap(px(10.))
                    .cursor_pointer()
                    .on_click(self.on(Cmd::Titles(Do::Cursor(paper.id.clone())), cx))
                    .child(div().flex_1().min_w_0().truncate().when(on_cursor, |d| d.font_weight(FontWeight::MEDIUM)).child(ui::one_line(lib.title_translation(paper, prompt).unwrap_or(&paper.title))))
                    .when(!narrow && !about.is_empty(), |d| d.child(div().flex_none().max_w(px(220.)).truncate().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(ui::one_line(&about.join(" · ")))));
                Some(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .w_full()
                        .h(text_px(36.))
                        .pl(px(10.))
                        .pr(px(16.))
                        .border_b_1()
                        .border_color(Theme::line())
                        .when(on_cursor, |d| d.bg(Theme::accent_soft()))
                        .when(!on_cursor, |d| d.hover(|s| s.bg(Theme::hover())))
                        .child(tick)
                        .child(text)
                        .children(advice)
                        .into_any_element(),
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::has_words;

    #[test]
    fn every_word_typed_is_in_the_title() {
        let words = |text: &str| text.split_whitespace().map(str::to_lowercase).collect::<Vec<_>>();
        assert!(has_words("Single-cell atlas of the Arabidopsis root", &words("ROOT atlas")));
        assert!(!has_words("Single-cell atlas of the Arabidopsis root", &words("root leaf")));
        assert!(has_words("单细胞图谱", &words("")));
    }
}
