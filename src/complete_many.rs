//! 批量补全: the records of the papers chosen in the list, looked up one after the other, and a table where the
//! person goes over them and writes the ones ticked. A paper with a DOI or PMID is asked for by its number
//! (`complete::by_identifier`), one without by its title, first author and year (`complete::find`). A row is
//! ticked before the person looks only when `complete::sure` is, the record is no other paper of the library
//! and no other row of the run found it; what a ticked row writes is what the paper leaves blank
//! (`complete::suggested`). Nothing is written but by the table's button, and 细看 opens a row in 按题目补全's
//! own dialog, which comes back to the table. One of the runs that go on when the library is left (`works.rs`).

use crate::app::{Cmd, Library, Modal, Workspace};
use crate::i18n::t;
use crate::theme::{self, Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;
use wisp_core::complete::{self, Candidate, Found};
use wisp_core::model::{PUBLICATION_STATUSES, Paper, label};

/// What the menu, the sidebar's entry and the table do.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// Look up these papers and show the table.
    Start(Vec<String>),
    /// The sidebar's entry: the table.
    Show,
    /// Tick a row, or leave it.
    Tick(String),
    /// 细看: the row in the dialog of one paper, which comes back to the table.
    Look(String),
    /// Write the ticked rows; take the last writing back.
    Write,
    Undo,
    Stop,
    /// Put a run that is over away.
    Clear,
}

/// The wait between two papers: Crossref and Europe PMC are asked by everyone at once, and a run is not in a hurry.
const GAP: Duration = Duration::from_secs(1);

/// A paper the run is for: one without an abstract, or without a DOI and a PMID.
pub(crate) fn wanting(paper: &Paper) -> bool {
    paper.abstract_text.trim().is_empty() || complete::identifier(paper).is_none()
}

/// What asking about a paper came to.
pub(crate) enum Outcome {
    /// What the sources answered: the records (none when nothing alike was found), for each the other paper of the
    /// library it is already, and the one `complete::sure` takes.
    Found { found: Found, held: Vec<Option<(String, String)>>, sure: Option<usize> },
    /// Every source failed, or the record of the paper's number could not be had: why.
    Failed(String),
    /// Not asked: the title is only the name of the paper's file, and it has no number.
    Untitled,
}

pub(crate) struct Row {
    pub paper_id: String,
    /// The paper as it was asked about: 原记录 in the table, and a change made since stops its writing.
    pub before: Paper,
    pub placeholder: bool,
    pub outcome: Outcome,
}

impl Row {
    /// The record the row shows and a tick writes from (the sure one, else the first), with the paper it is already.
    pub(crate) fn record(&self) -> Option<(&Candidate, Option<&(String, String)>)> {
        let Outcome::Found { found, held, sure } = &self.outcome else { return None };
        let at = sure.unwrap_or(0);
        Some((found.candidates.get(at)?, held.get(at).and_then(Option::as_ref)))
    }

    /// The fields a tick writes: those the paper leaves blank (`complete::suggested`), none from a record that is another paper.
    pub(crate) fn fields(&self) -> Vec<&'static str> {
        match self.record() {
            Some((candidate, None)) => complete::suggested(&self.before, &candidate.paper, self.placeholder),
            _ => vec![],
        }
    }

    fn doi(&self) -> Option<&str> {
        self.record().map(|(candidate, _)| candidate.paper.doi.as_str()).filter(|doi| !doi.is_empty())
    }
}

/// The three parts of the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    /// Sure, and something to write: ticked as it comes.
    Sure,
    /// A record found that the person is to look at.
    Check,
    /// Nothing found, nothing had, nothing asked, or nothing to add.
    Missed,
}

/// A round of 批量补全: the papers still to ask about, the one being asked about, and what came of the rest, until it is put away.
#[derive(Default)]
pub(crate) struct Run {
    pub total: usize,
    pub(crate) todo: Vec<String>,
    pub working: Option<String>,
    pub rows: Vec<Row>,
    /// The rows to write, by paper; and those written, with the fields that were.
    pub ticked: BTreeSet<String>,
    pub written: BTreeMap<String, Vec<&'static str>>,
    /// What the last writing changed, to take it back: (paper, as it was, as it was written, the fields).
    last: Vec<(String, Paper, Paper, Vec<&'static str>)>,
    /// Papers asked about so far: from the second on, each waits `GAP` first.
    asked: usize,
    /// Stop asking; the paper being asked about is still answered.
    pub stopped: bool,
    /// Bumped by a new round, so answers to an earlier one are dropped.
    pub(crate) run: u64,
}

impl Run {
    pub(crate) fn running(&self) -> bool {
        !self.todo.is_empty() || self.working.is_some()
    }

    pub(crate) fn remaining(&self) -> usize {
        self.total.saturating_sub(self.rows.len() + usize::from(self.working.is_some()))
    }

    /// Rows ticked and not written: a decision the table waits for, which keeps the library when it is left (`Library::at_work`).
    pub(crate) fn pending(&self) -> bool {
        self.rows.iter().any(|row| self.ticked.contains(&row.paper_id) && self.tickable(row))
    }

    pub(crate) fn failed(&self) -> usize {
        self.rows.iter().filter(|row| matches!(row.outcome, Outcome::Failed(_))).count()
    }

    pub(crate) fn status(&self) -> &'static str {
        match (self.stopped, self.running()) {
            (true, true) => t("正在停止"),
            (true, false) => t("已停止"),
            (false, true) => t("正在查找"),
            (false, false) => t("查找完成"),
        }
    }

    /// Another row of the run that found the same record: two papers of one batch that are one paper, most likely.
    pub(crate) fn twin(&self, row: &Row) -> Option<&Row> {
        let doi = row.doi()?;
        self.rows.iter().find(|other| other.paper_id != row.paper_id && other.doi().is_some_and(|other| other.eq_ignore_ascii_case(doi)))
    }

    pub(crate) fn part(&self, row: &Row) -> Part {
        let Some((candidate, held)) = row.record() else { return Part::Missed };
        let sure = matches!(row.outcome, Outcome::Found { sure: Some(_), .. });
        if held.is_none() && candidate.similarity >= complete::ALIKE_ENOUGH && row.fields().is_empty() { return Part::Missed }
        if sure && held.is_none() && self.twin(row).is_none() { Part::Sure } else { Part::Check }
    }

    /// Whether the person can tick the row: a record as like the paper as `ALIKE_ENOUGH`, no other paper's, with
    /// something to add, not yet written. One less like it is looked at field by field in 细看.
    pub(crate) fn tickable(&self, row: &Row) -> bool {
        !self.written.contains_key(&row.paper_id) && row.record().is_some_and(|(candidate, held)| held.is_none() && candidate.similarity >= complete::ALIKE_ENOUGH) && !row.fields().is_empty()
    }

    /// The colours and counts of the sidebar's bar and the table's head.
    pub(crate) fn segments(&self) -> [ui::ProgressSegment; 5] {
        let count = |part: Part| self.rows.iter().filter(|row| self.part(row) == part).count();
        [
            (count(Part::Sure), t("可以写入"), Theme::success()),
            (count(Part::Check), t("要你看一眼"), Theme::warning()),
            (count(Part::Missed), t("没有补上"), Theme::text_tertiary()),
            (usize::from(self.working.is_some()), t("正在查找"), theme::accent_of("blue").strong()),
            (self.remaining(), if self.stopped { t("未处理") } else { t("等待中") }, Theme::text_placeholder()),
        ]
    }
}

impl Library {
    /// The other paper of the library (or its trash) that a record found for `paper_id` already is: its id and title.
    pub(crate) fn held_as(&self, record: &Paper, paper_id: &str) -> Option<(String, String)> {
        let id = self.store.existing_paper(record).ok().flatten().filter(|id| id != paper_id)?;
        let title = self.paper(&id).or_else(|| self.trash.iter().map(|entry| &entry.paper).find(|paper| paper.id == id)).map(|paper| paper.title.clone()).unwrap_or_default();
        Some((id, title))
    }

    /// The row's paper has been changed since it was asked about (or is gone): the row is not written.
    pub(crate) fn changed_since(&self, row: &Row) -> bool {
        self.paper(&row.paper_id).is_none_or(|paper| paper.updated_at != row.before.updated_at)
    }
}

impl Workspace {
    pub(crate) fn run_complete_many(&mut self, action: Do, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            Do::Start(ids) => self.complete_many_start(ids, cx),
            Do::Show => {
                self.modal_subscriptions.clear();
                self.modal_error.clear();
                if self.lib.as_ref().is_some_and(|lib| lib.completing.is_some()) { self.modal = Some(Modal::CompleteMany) }
            }
            Do::Tick(id) => {
                let Some(run) = self.lib.as_mut().and_then(|lib| lib.completing.as_mut()) else { return };
                if !run.ticked.remove(&id) && run.rows.iter().find(|row| row.paper_id == id).is_some_and(|row| run.tickable(row)) { run.ticked.insert(id); }
            }
            Do::Look(id) => {
                let Some(row) = self.lib.as_ref().and_then(|lib| lib.completing.as_ref()).and_then(|run| run.rows.iter().find(|row| row.paper_id == id)) else { return };
                let found = match &row.outcome {
                    Outcome::Found { found, held, .. } => Some((found.clone(), held.clone())),
                    _ => None,
                };
                self.complete_looked(id, found, window, cx);
            }
            Do::Write => self.complete_many_write(cx),
            Do::Undo => self.complete_many_undo(cx),
            Do::Stop => {
                if let Some(run) = self.lib.as_mut().and_then(|lib| lib.completing.as_mut()) {
                    run.stopped = true;
                    run.todo.clear();
                }
            }
            Do::Clear => {
                if let Some(lib) = self.lib.as_mut() && lib.completing.as_ref().is_some_and(|run| !run.running()) { lib.completing = None }
                if matches!(self.modal, Some(Modal::CompleteMany)) { self.run(Cmd::CloseModal, window, cx) }
            }
        }
        cx.notify();
    }

    /// Start a round for these papers, those of them the run is for; a round under way takes them in. The table opens.
    fn complete_many_start(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        if lib.completing.as_ref().is_some_and(|run| run.stopped && run.running()) { return self.say(t("正在结束当前请求，请稍后再开始新的查找。"), cx) }
        let wanted: Vec<String> = ids.into_iter().filter(|id| lib.paper(id).is_some_and(wanting)).collect();
        if wanted.is_empty() { return self.say(t("选中的文献都有摘要和 DOI 或 PMID，没有要补全的。"), cx) }
        if lib.completing.as_ref().is_none_or(|run| !run.running()) { lib.completing = Some(Run { run: lib.completing.as_ref().map_or(0, |run| run.run) + 1, ..Default::default() }) }
        let run = lib.completing.as_mut().unwrap();
        for id in wanted {
            if run.todo.contains(&id) || run.working.as_ref() == Some(&id) || run.rows.iter().any(|row| row.paper_id == id) { continue }
            run.todo.push(id);
            run.total += 1;
        }
        let round = run.run;
        self.modal_subscriptions.clear();
        self.modal_error.clear();
        self.modal = Some(Modal::CompleteMany);
        self.complete_many_next(round, cx);
    }

    /// Ask about the next paper of the round, and about the one after it once this one is answered.
    fn complete_many_next(&mut self, round: u64, cx: &mut Context<Self>) {
        loop {
            let Some(lib) = self.lib.as_mut() else { return };
            let files: Vec<wisp_core::model::PaperFile> = lib.completing.as_ref().and_then(|run| run.todo.first()).map(|id| lib.paper_files(id).into_iter().cloned().collect()).unwrap_or_default();
            let paper = lib.completing.as_ref().and_then(|run| run.todo.first()).and_then(|id| lib.paper(id)).cloned();
            let library = lib.info.id.clone();
            let Some(run) = lib.completing.as_mut().filter(|run| run.run == round && run.working.is_none() && !run.todo.is_empty()) else { return };
            let id = run.todo.remove(0);
            // Gone from the library meanwhile: not asked about, and not counted.
            let Some(paper) = paper else {
                run.total = run.total.saturating_sub(1);
                continue;
            };
            let placeholder = complete::placeholder_title(&paper, &files);
            let by_number = complete::identifier(&paper).is_some();
            if !by_number && (placeholder || paper.title.trim().is_empty()) {
                run.rows.push(Row { paper_id: id, before: paper, placeholder, outcome: Outcome::Untitled });
                continue;
            }
            let wait = run.asked > 0;
            run.asked += 1;
            run.working = Some(id);
            cx.notify();
            cx.spawn(async move |this, cx| {
                if wait { cx.background_executor().timer(GAP).await }
                let asked = paper.clone();
                let answer = cx.background_executor().spawn(async move {
                    if by_number { return complete::by_identifier(&asked, placeholder, &wisp_net::get_text).map(|candidate| Found { candidates: vec![candidate], asked: vec![] }) }
                    let found = complete::find(&complete::query(&asked), &wisp_net::get_text);
                    if found.asked.iter().all(|asked| !asked.error.is_empty()) { return Err(found.asked.iter().map(|asked| format!("{}：{}", asked.source, asked.error)).collect::<Vec<_>>().join("；")) }
                    Ok(found)
                }).await;
                // The library on show, or one left while the round went on (`in_library`).
                this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| this.complete_many_answered(round, paper, placeholder, answer, cx))).ok();
            })
            .detach();
            return;
        }
    }

    fn complete_many_answered(&mut self, round: u64, paper: Paper, placeholder: bool, answer: Result<Found, String>, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let outcome = match answer {
            Ok(found) => {
                let held = found.candidates.iter().map(|candidate| lib.held_as(&candidate.paper, &paper.id)).collect();
                let sure = complete::sure(&found.candidates);
                Outcome::Found { found, held, sure }
            }
            Err(error) => Outcome::Failed(error),
        };
        let Some(run) = lib.completing.as_mut().filter(|run| run.run == round) else { return };
        run.working = None;
        let id = paper.id.clone();
        run.rows.push(Row { paper_id: id.clone(), before: paper, placeholder, outcome });
        let row = run.rows.last().unwrap();
        // Two papers of the run that found one record: neither is ticked, and the person looks.
        match run.twin(row).map(|twin| twin.paper_id.clone()) {
            Some(twin) => { run.ticked.remove(&twin); }
            None if run.part(row) == Part::Sure => { run.ticked.insert(id); }
            None => {}
        }
        cx.notify();
        self.complete_many_next(round, cx);
    }

    /// The ticked rows written: each into a paper that has not changed since it was asked about, from a record that is
    /// still no other paper's (one written a moment ago included), and the fields it leaves blank only.
    fn complete_many_write(&mut self, cx: &mut Context<Self>) {
        let Some(run) = self.lib.as_ref().and_then(|lib| lib.completing.as_ref()) else { return };
        let plan: Vec<(String, String, Candidate, Vec<&'static str>)> = run.rows.iter().filter(|row| run.ticked.contains(&row.paper_id) && run.tickable(row)).filter_map(|row| Some((row.paper_id.clone(), row.before.updated_at.clone(), row.record()?.0.clone(), row.fields()))).collect();
        if plan.is_empty() { return self.say(t("没有勾选要写入的文献。"), cx) }
        let (mut wrote, mut changed, mut held) = (vec![], 0, 0);
        let done = self.change(cx, |lib| {
            for (id, seen, candidate, fields) in &plan {
                let mut paper = lib.store.get_paper(id)?;
                if paper.updated_at != *seen {
                    changed += 1;
                    continue;
                }
                if lib.store.existing_paper(&candidate.paper)?.is_some_and(|other| other != *id) {
                    held += 1;
                    continue;
                }
                let before = paper.clone();
                complete::apply(&mut paper, candidate, fields);
                let after = paper.clone();
                lib.store.save_paper(&mut paper)?;
                wrote.push((id.clone(), before, after, fields.clone()));
            }
            Ok(())
        });
        let Some(run) = self.lib.as_mut().and_then(|lib| lib.completing.as_mut()) else { return };
        for (id, _, _, fields) in &wrote {
            run.ticked.remove(id);
            run.written.insert(id.clone(), fields.clone());
        }
        let count = wrote.len();
        if !wrote.is_empty() { run.last = wrote }
        if !done { return }
        let mut said = tf!("已补全 {count} 篇文献。", "Completed {count} papers.");
        if changed > 0 { said.push_str(&tf!("{changed} 篇在查找之后被改过，没有写入。", " {changed} changed since the lookup and were not saved.")) }
        if held > 0 { said.push_str(&tf!("{held} 篇的记录在文献库里已是另一篇，没有写入。", " {held} records are already another paper in the library and were not saved.")) }
        self.say(said, cx);
    }

    /// Take the last writing back, field by field where nothing has been changed since (`complete::undo`).
    fn complete_many_undo(&mut self, cx: &mut Context<Self>) {
        let Some(last) = self.lib.as_mut().and_then(|lib| lib.completing.as_mut()).map(|run| std::mem::take(&mut run.last)) else { return };
        if last.is_empty() { return }
        let done = self.change(cx, |lib| {
            for (id, before, after, fields) in &last {
                let Ok(mut paper) = lib.store.get_paper(id) else { continue };
                complete::undo(&mut paper, before, after, fields);
                lib.store.save_paper(&mut paper)?;
            }
            Ok(())
        });
        // The rows are as they were before the button, ticked, and take their papers as undoing left them: what they
        // show as 原记录, and the time a later change is told by.
        let Some(lib) = self.lib.as_mut() else { return };
        let papers: Vec<Paper> = last.iter().filter_map(|(id, ..)| lib.paper(id).cloned()).collect();
        if let Some(run) = lib.completing.as_mut() {
            for paper in papers {
                run.written.remove(&paper.id);
                run.ticked.insert(paper.id.clone());
                if let Some(row) = run.rows.iter_mut().find(|row| row.paper_id == paper.id) { row.before = paper }
            }
        }
        if done { self.say(tf!("已撤销：{} 篇文献回到补全之前。", "Undone: {} papers are back as they were.", last.len()), cx) }
    }

    /// 细看 came back with these fields of the paper written: its row says so and is not written again.
    pub(crate) fn complete_many_looked(&mut self, id: &str, fields: &[&'static str]) {
        let Some(run) = self.lib.as_mut().and_then(|lib| lib.completing.as_mut()) else { return };
        if run.rows.iter().any(|row| row.paper_id == id) {
            run.ticked.remove(id);
            run.written.insert(id.to_string(), fields.to_vec());
        }
    }

    /// The round's line in the sidebar, under the library's other runs.
    pub(crate) fn render_completing(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let run = self.lib.as_ref()?.completing.as_ref()?;
        // Named by what it is whatever its state, beside 查找全文's entry, which says 查找完成 when it is done.
        Some(ui::progress_entry("complete-progress", t("补全题录"), run.rows.len(), run.total, run.running(), &run.segments())
            .on_click(self.on(Cmd::CompleteMany(Do::Show), cx)).into_any_element())
    }

    /// The table: what was asked about and what came of it, a row a paper, in three parts.
    pub(crate) fn render_complete_many_dialog(&self, cx: &mut Context<Self>) -> Option<Div> {
        let lib = self.lib.as_ref()?;
        let run = lib.completing.as_ref()?;
        let small = |text: String, color: Hsla| div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(color).child(text);
        let list = |names: &[&str]| names.iter().map(|name| t(name)).collect::<Vec<_>>().join(if crate::i18n::is_english() { ", " } else { "、" });
        let field_names = |keys: &[&'static str]| list(&keys.iter().map(|key| complete::FIELDS.iter().find(|(field, _)| field == key).map_or(*key, |(_, name)| *name)).collect::<Vec<_>>());
        // A record in three lines: its title, who, when and where, its numbers (and where it came from).
        let summary = |record: &Paper, from: Option<String>| {
            let mut line = vec![];
            if !record.authors.is_empty() { line.push(crate::i18n::short_authors(record)) }
            if let Some(year) = record.year { line.push(year.to_string()) }
            if !record.journal.is_empty() { line.push(record.journal.clone()) }
            if record.publication_status != "unknown" && !record.publication_status.is_empty() { line.push(t(label(&PUBLICATION_STATUSES, &record.publication_status)).to_string()) }
            let numbers = [("DOI", &record.doi), ("PMID", &record.pmid)].into_iter().filter(|(_, value)| !value.is_empty()).map(|(name, value)| format!("{name} {value}")).chain(from).collect::<Vec<_>>().join(" · ");
            div().flex().flex_col().gap(px(2.)).min_w_0()
                .child(div().font_weight(FontWeight::MEDIUM).line_height(text_px(19.)).child(record.title.clone()))
                .when(!line.is_empty(), |d| d.child(small(line.join(" · "), Theme::text_secondary())))
                .when(!numbers.is_empty(), |d| d.child(small(numbers, Theme::text_tertiary())))
        };
        let (ok, ok_fill) = theme::status_colors("included");
        let (warn, warn_fill) = theme::status_colors("uncertain");
        let mut row_view = |row: &Row| -> AnyElement {
            let id = row.paper_id.clone();
            let written = run.written.get(&id);
            let changed = written.is_none() && lib.changed_since(row);
            let able = run.tickable(row) && !changed;
            let ticked = written.is_some() || (able && run.ticked.contains(&id));
            let fields = row.fields();
            let record = row.record();
            // Records of other DOIs as sure as the one shown: why a row that agrees in everything is not ticked.
            let rivals = match &row.outcome {
                Outcome::Found { found, sure: None, .. } if record.is_some_and(|(candidate, _)| complete::alike(candidate)) => {
                    let shown = record.map(|(candidate, _)| candidate.paper.doi.clone()).unwrap_or_default();
                    Some(found.candidates.iter().filter(|other| complete::alike(other) && other.paper.doi != shown).count())
                }
                _ => None,
            };
            let found = match (&row.outcome, record) {
                (_, Some((candidate, _))) => summary(&candidate.paper, Some(tf!("来自 {}", "from {}", candidate.sources.join(if crate::i18n::is_english() { ", " } else { "、" })))),
                (Outcome::Found { found, .. }, None) => {
                    let failed: Vec<&str> = found.asked.iter().filter(|asked| !asked.error.is_empty()).map(|asked| asked.source).collect();
                    let mut text = t("没有查到相近的记录").to_string();
                    if !failed.is_empty() { text.push_str(&tf!("（{} 没有查成）", " ({} failed)", failed.join(if crate::i18n::is_english() { ", " } else { "、" }))) }
                    div().child(small(text, Theme::text_tertiary()))
                }
                (Outcome::Failed(error), None) => div().child(small(tf!("没有查成：{}", "Lookup failed: {}", crate::i18n::reasons(error)), Theme::danger())),
                (Outcome::Untitled, None) => div().child(small(t("题目只是文件名，没有拿去查").into(), Theme::text_tertiary())),
            };
            // What agrees and what does not, as core notes it, in the interface's language; 细看 at the end of the line.
            let look = written.is_none().then(|| ui::secondary_button(SharedString::from(format!("complete-many-look-{id}")), t("细看")).h(text_px(24.)).px(px(10.)).text_size(text_px(12.)).on_click(self.on(Cmd::CompleteMany(Do::Look(id.clone())), cx)));
            let notes = div().flex().items_start().gap(px(8.))
                .child(div().flex().flex_wrap().flex_1().min_w_0().items_center().gap(px(4.)).children(record.into_iter().flat_map(|(candidate, _)| {
                    candidate.same.iter().map(|note| ui::chip(crate::i18n::phrase(note), ok, ok_fill)).chain(candidate.differs.iter().map(|note| ui::chip(crate::i18n::phrase(note), warn, warn_fill))).collect::<Vec<_>>()
                })))
                .children(look);
            // What a tick does to the paper, or why it cannot.
            let (state, color) = if let Some(fields) = written {
                (tf!("已写入：{}", "Saved: {}", field_names(fields)), ok)
            } else if changed {
                (t("这篇在查找之后被改过，不会写入；点「细看」按它现在的内容再查。").to_string(), Theme::warning())
            } else if let Some((_, Some((_, title)))) = record {
                (tf!("文献库里已经有这条记录：「{title}」。多半是同一篇导入了两次。", "The library already holds this record: “{title}”. Probably the same paper imported twice."), Theme::danger())
            } else if let Some(twin) = run.twin(row) {
                let title = &twin.before.title;
                (tf!("这一批里「{title}」也查到了这条记录：两篇可能是同一篇。", "“{title}” in this batch found the same record: they may be one paper."), Theme::warning())
            } else if record.is_some_and(|(candidate, _)| candidate.similarity < complete::ALIKE_ENOUGH) {
                (t("题目不够像，不能在这里直接写入：点「细看」逐个字段核对。").to_string(), Theme::warning())
            } else if record.is_some() && fields.is_empty() {
                (t("这条记录没有比现有内容多出什么。").to_string(), Theme::text_tertiary())
            } else if let Some(others) = rivals.filter(|others| *others > 0) {
                (tn!("还有 {n} 条记录同样对得上（常是预印本和正式发表的版本）：点「细看」选是哪一条。", "Also matching: {n} (often a preprint and the published version). Use Look closer to pick one.", others, "other record"), Theme::warning())
            } else if record.is_some_and(|(candidate, _)| candidate.partial_authors) {
                (tf!("补上：{}。这个来源只给了部分作者，写入后请对照原文补齐。", "Adds: {}. This source gave only some of the authors: check them against the paper.", field_names(&fields)), Theme::warning())
            } else if record.is_some() && !ticked {
                (tf!("勾选后补上：{}", "Ticked, it adds: {}", field_names(&fields)), Theme::text_secondary())
            } else if record.is_some() {
                (tf!("补上：{}", "Adds: {}", field_names(&fields)), Theme::text_secondary())
            } else {
                (String::new(), Theme::text_tertiary())
            };
            let tick = div().id(SharedString::from(format!("complete-many-tick-{id}"))).flex_none().pt(px(2.)).child(crate::extract::tick_box(ticked, able || written.is_some()))
                .when(able, |d| d.cursor_pointer().on_click(self.on(Cmd::CompleteMany(Do::Tick(id.clone())), cx)));
            // The paper as it is with what a tick does to it under it, beside the record found with what agrees.
            div().id(SharedString::from(format!("complete-many-{id}"))).flex().flex_none().items_start().gap(px(12.)).px(px(10.)).py(px(10.)).border_b_1().border_color(Theme::line())
                .child(tick)
                .child(div().flex().flex_1().min_w_0().items_start().gap(px(20.))
                    .child(div().flex().flex_col().flex_1().min_w_0().gap(px(6.)).child(summary(&row.before, None)).when(!state.is_empty(), |d| d.child(small(state, color))))
                    .child(div().flex().flex_col().flex_1().min_w_0().gap(px(6.)).child(found).child(notes)))
                .into_any_element()
        };
        let parts = [(Part::Sure, t("可以写入")), (Part::Check, t("要你看一眼")), (Part::Missed, t("没有补上"))];
        let mut listed: Vec<AnyElement> = vec![];
        for (part, name) in parts {
            let rows: Vec<&Row> = run.rows.iter().filter(|row| run.part(row) == part).collect();
            if rows.is_empty() { continue }
            listed.push(div().flex_none().pt(px(14.)).pb(px(4.)).px(px(10.)).child(ui::caption(format!("{name} · {}", rows.len()))).into_any_element());
            listed.extend(rows.into_iter().map(&mut row_view));
        }
        let ticked = run.rows.iter().filter(|row| run.ticked.contains(&row.paper_id) && run.tickable(row) && !lib.changed_since(row)).count();
        let working = run.working.as_ref().and_then(|id| lib.paper(id)).map(|paper| paper.title.clone());
        let activity = crate::mascot::Activity::from_run(run.running(), run.rows.len(), run.total, crate::mascot::Activity::Searching);
        let undo = !run.last.is_empty();
        Some(ui::dialog(900.).max_w(relative(0.94)).h(px(780.)).max_h(relative(0.94))
            .child(div().flex().flex_none().items_center()
                .child(ui::dialog_title(t("补全题录")).flex_1())
                .child(ui::ghost_button("complete-many-dismiss", Some("x"), None).mt(px(10.)).mr(px(16.)).on_click(self.on(Cmd::CloseModal, cx))))
            .child(ui::progress_overview(run.rows.len(), run.total, run.status(), run.running(), activity, &run.segments()))
            .child(div().flex().flex_none().flex_col().gap(px(6.)).px(px(20.)).pb(px(10.))
                .when_some(working, |d, title| d.child(small(tf!("正在查：{title}", "Looking up: {title}"), theme::accent_of("blue").strong())))
                .child(div().id("complete-many-about").flex_none().tooltip(ui::tip(t("有 DOI 或 PMID 的按编号查，没有的按题目、第一作者和年份到 Crossref、Europe PMC 和 arXiv 查；不上传 PDF，不经过模型。"))).child(small(t("预先勾选的：题目一致，年份或作者也对得上，没有别的说法。只写空着的字段；发出去的只有题目、第一作者和年份，或编号。").into(), Theme::text_tertiary()))))
            // The heads of the two columns, over where the rows' columns start (past the box and its gap).
            .child(div().flex().flex_none().gap(px(20.)).mx(px(20.)).pl(px(38.)).pr(px(10.)).pb(px(6.)).border_b_1().border_color(Theme::line())
                .child(div().flex_1().min_w_0().child(ui::caption(t("原记录"))))
                .child(div().flex_1().min_w_0().child(ui::caption(t("查到的记录")))))
            .child(div().id("complete-many-body").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().px(px(20.)).pb(px(8.))
                .when(listed.is_empty(), |d| d.child(div().py(px(24.)).px(px(10.)).text_color(Theme::text_tertiary()).child(if run.running() { t("正在查第一篇，结果会一篇篇出现在这里。") } else { t("本次没有已处理的文献。") })))
                .children(listed))
            .child(div().flex().flex_none().items_center().gap(px(8.)).px(px(20.)).py(px(14.)).border_t_1().border_color(Theme::line())
                .when(undo, |d| d.child(ui::ghost_button("complete-many-undo", Some("undo-2"), Some(t("撤销写入").into())).on_click(self.on(Cmd::CompleteMany(Do::Undo), cx))))
                .child(div().flex_1().min_w_0().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(if run.running() && !run.stopped { t("收起后继续在后台查找") } else { t("没有勾选的不会写入") }))
                .when(run.running() && !run.stopped, |d| d.child(ui::secondary_button("complete-many-stop", t("停止查找")).text_color(Theme::danger()).on_click(self.on(Cmd::CompleteMany(Do::Stop), cx))))
                .when(!run.running(), |d| d.child(ui::ghost_button("complete-many-clear", None, Some(t("清除记录").into())).on_click(self.on(Cmd::CompleteMany(Do::Clear), cx))))
                .child(ui::secondary_button("modal-cancel", if run.running() { t("收起") } else { crate::i18n::tc("dialog.close", "关闭") }).on_click(self.on(Cmd::CloseModal, cx)))
                .child(ui::primary_button("complete-many-write", if ticked == 0 { t("写入").to_string() } else { tf!("写入勾选的 {ticked} 篇", "Save {ticked} ticked") }).when(ticked == 0, |d| d.opacity(0.5)).on_click(self.on(Cmd::CompleteMany(Do::Write), cx)))))
    }

    /// The rows in the order the table lists them: by part, then as they came.
    #[cfg(debug_assertions)]
    fn complete_many_listed(&self) -> Vec<String> {
        let Some(run) = self.lib.as_ref().and_then(|lib| lib.completing.as_ref()) else { return vec![] };
        [Part::Sure, Part::Check, Part::Missed].into_iter().flat_map(|part| run.rows.iter().filter(move |row| run.part(row) == part).map(|row| row.paper_id.clone())).collect()
    }

    /// The `completemany:` debug steps (`dev.rs`).
    #[cfg(debug_assertions)]
    pub(crate) fn dev_complete_many(&mut self, arg: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (name, rest) = arg.split_once(';').unwrap_or((arg, ""));
        let nth = |this: &Self| this.complete_many_listed().get(rest.parse::<usize>().unwrap_or(0)).cloned();
        let action = match name {
            // What the menu of the marked rows emits, or for the list on show when none is marked.
            "" => {
                let Some(lib) = self.lib.as_ref() else { return };
                let ids: Vec<String> = lib.shown.iter().map(|&i| &lib.papers[i]).filter(|paper| (lib.marked.is_empty() || lib.marked.contains(&paper.id)) && wanting(paper)).map(|paper| paper.id.clone()).collect();
                Do::Start(ids)
            }
            "show" => Do::Show,
            "write" => Do::Write,
            "undo" => Do::Undo,
            "stop" => Do::Stop,
            "clear" => Do::Clear,
            "tick" => match nth(self) { Some(id) => Do::Tick(id), None => return },
            "look" => match nth(self) { Some(id) => Do::Look(id), None => return },
            "dump" => {
                let Some(lib) = self.lib.as_ref() else { return };
                let Some(run) = lib.completing.as_ref() else { return };
                let rows: Vec<serde_json::Value> = self.complete_many_listed().iter().filter_map(|id| run.rows.iter().find(|row| row.paper_id == *id)).map(|row| {
                    let record = row.record().map(|(candidate, held)| serde_json::json!({ "title": candidate.paper.title, "doi": candidate.paper.doi, "similarity": candidate.similarity, "same": candidate.same, "differs": candidate.differs, "held": held.map(|(_, title)| title.clone()) }));
                    let now = lib.paper(&row.paper_id);
                    serde_json::json!({ "title": row.before.title, "part": format!("{:?}", run.part(row)), "ticked": run.ticked.contains(&row.paper_id), "tickable": run.tickable(row), "written": run.written.get(&row.paper_id), "fields": row.fields(), "record": record, "failed": match &row.outcome { Outcome::Failed(error) => Some(error.clone()), _ => None }, "now": now.map(|paper| serde_json::json!({ "doi": paper.doi, "pmid": paper.pmid, "volume": paper.volume, "issue": paper.issue, "pages": paper.pages, "abstract": paper.abstract_text.chars().take(60).collect::<String>(), "source": paper.source })) })
                }).collect();
                let _ = std::fs::write(rest, serde_json::to_string_pretty(&serde_json::json!({ "total": run.total, "done": run.rows.len(), "running": run.running(), "rows": rows })).unwrap_or_default());
                return;
            }
            _ => return,
        };
        self.run(Cmd::CompleteMany(action), window, cx);
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring in gpui's own `test` attribute.
    use super::{Outcome, Part, Row, Run, wanting};
    use wisp_core::complete::{Candidate, Found};
    use wisp_core::model::Paper;

    fn record(doi: &str, similarity: f32) -> Candidate {
        let paper = Paper { title: "Trimmomatic".into(), year: Some(2014), doi: doi.into(), abstract_text: "Reads.".into(), publication_status: "published".into(), ..Default::default() };
        Candidate { paper, sources: vec!["Crossref"], similarity, same: vec!["题目一致".into(), "年份 2014".into()], differs: vec![], partial_authors: false, by: "题目" }
    }

    fn row(id: &str, candidates: Vec<Candidate>, held: Option<&str>) -> Row {
        let before = Paper { id: id.into(), title: "Trimmomatic".into(), year: Some(2014), publication_status: "unknown".into(), ..Default::default() };
        let sure = wisp_core::complete::sure(&candidates);
        let held = candidates.iter().map(|_| held.map(|title| ("P-other".to_string(), title.to_string()))).collect();
        Row { paper_id: id.into(), before, placeholder: false, outcome: Outcome::Found { found: Found { candidates, asked: vec![] }, held, sure } }
    }

    #[test]
    fn rows_fall_into_their_parts() {
        let mut run = Run { rows: vec![row("P-1", vec![record("10.1/a", 1.)], None)], ..Default::default() };
        let sure = &run.rows[0];
        assert_eq!((run.part(sure), run.tickable(sure), sure.fields()), (Part::Sure, true, vec!["status", "doi", "abstract"]));
        // Another paper of the library already: looked at, not written.
        run.rows.push(row("P-2", vec![record("10.1/b", 1.)], Some("Trimmomatic (2014)")));
        assert_eq!((run.part(&run.rows[1]), run.tickable(&run.rows[1])), (Part::Check, false));
        // Two rows of one record are neither sure.
        run.rows.push(row("P-3", vec![record("10.1/A", 1.)], None));
        assert_eq!((run.part(&run.rows[0]), run.part(&run.rows[2]), run.twin(&run.rows[2]).map(|twin| twin.paper_id.as_str())), (Part::Check, Part::Check, Some("P-1")));
        assert!(run.tickable(&run.rows[2]));
        // A record only alike is for 细看; one that differs can be ticked by the person.
        let mut differs = record("10.1/d", 1.);
        differs.differs.push("年份是 2015，不是 2014".into());
        run.rows.extend([row("P-4", vec![record("10.1/c", 0.8)], None), row("P-5", vec![differs], None)]);
        assert_eq!((run.part(&run.rows[3]), run.tickable(&run.rows[3])), (Part::Check, false));
        assert_eq!((run.part(&run.rows[4]), run.tickable(&run.rows[4])), (Part::Check, true));
        // Nothing found, nothing had, nothing asked, nothing to add.
        let mut full = row("P-6", vec![record("10.1/e", 1.)], None);
        full.before = Paper { doi: "10.1/e".into(), abstract_text: "Reads.".into(), publication_status: "published".into(), ..full.before };
        let failed = Row { outcome: Outcome::Failed("Crossref：连接超时".into()), ..row("P-7", vec![], None) };
        let untitled = Row { outcome: Outcome::Untitled, ..row("P-8", vec![], None) };
        run.rows.extend([row("P-9", vec![], None), full, failed, untitled]);
        assert!(run.rows[5..].iter().all(|row| run.part(row) == Part::Missed && !run.tickable(row)));
        assert_eq!(run.failed(), 1);
        // Written once, not again.
        run.written.insert("P-5".into(), vec!["doi"]);
        assert!(!run.tickable(&run.rows[4]));
        // Rows ticked and not written keep the table waiting; none ticked, or all written, do not.
        assert!(!run.pending());
        run.ticked.insert("P-3".into());
        assert!(run.pending());
        run.written.insert("P-3".into(), vec!["doi"]);
        assert!(!run.pending());
    }

    #[test]
    fn the_papers_the_run_is_for() {
        let bare = Paper { title: "Trimmomatic".into(), ..Default::default() };
        assert!(wanting(&bare));
        assert!(wanting(&Paper { doi: "10.1/a".into(), ..bare.clone() }));
        assert!(wanting(&Paper { abstract_text: "Reads.".into(), ..bare.clone() }));
        assert!(!wanting(&Paper { pmid: "1".into(), abstract_text: "Reads.".into(), ..bare }));
    }
}
