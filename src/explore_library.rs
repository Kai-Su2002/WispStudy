//! 探索 and the person's libraries: a canvas begun in a library (from a direction, or from papers of it), what of the
//! canvas's papers the libraries hold, 补全文 for those without a text, and 复核, the texts held against what was
//! judged from their abstracts (`wisp_core::explore_check`).
//!
//! The page has two things more than the canvas and what is pointed at. Where a canvas begins (`Start`) stands in the
//! canvas's place, with the canvases the library keeps. And the papers of the canvas as a list (`Pick::Papers`) stand
//! in the column beside it, by what can be done with each: its text is here and was not read, it has none yet, it was
//! read. Which library holds a paper and its text is read in the background (`explore_shelf_read`) and kept with the
//! exploration (`Exploring::shelf`); nothing is asked of a model or fetched until the person says so.

use crate::app::{Cmd, Page, Tab, Workspace};
use crate::explore::{Came, Do, Exploring, Pick, Setup, AT_ONCE, SEEDS};
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::theme::{text_px, Theme};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use wisp_core::explore::{self, Exploration, Plan, Role};
use wisp_core::explore_check::{self, Answer, Check, Correction};
use wisp_core::explore_shelf::{OnShelf, Shelf};
use wisp_core::model::Paper;
use wisp_core::settings::Task;

/// A step of `Held` that is a full text and not an idea: its place in the record, from here on.
pub(crate) const TEXTS: usize = 1 << 20;

/// How many papers a group's button takes at once: those most hangs on, which stand first. A canvas may have thirty
/// judged by their abstracts, and a full text each is neither a small thing to send nor to take in.
pub(crate) const ROUND: usize = 10;

/// Where a canvas begins in a library.
pub(crate) struct Start {
    pub setup: Setup,
    /// The papers it is to begin from, by their ids here. None: from the direction alone.
    pub papers: Vec<String>,
    /// The canvases the library keeps: id, keyword, the day it was begun, its ideas and papers.
    pub kept: Vec<(String, String, String, usize, usize)>,
}

/// The field of a new canvas's direction.
pub(crate) fn keyword_input(subscriptions: &mut Vec<Subscription>, window: &mut Window, cx: &mut Context<Workspace>) -> Entity<TextInput> {
    let input = cx.new(|cx| TextInput::new("关键词或方向，如：干旱下根尖各类细胞的响应", cx));
    subscriptions.push(cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| match event {
        InputEvent::Submit => this.run_explore(Do::Begin, window, cx),
        InputEvent::Cancel => this.run_explore(Do::StartOff, window, cx),
        _ => {}
    }));
    input
}

/// The papers of a canvas by what can be done with each (`Exploring::sorted`), as places in the record.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Sorted {
    /// An idea still standing rests on the abstract alone: the text is in a library, or is not. Each with those ideas.
    pub ready: Vec<(usize, Vec<usize>)>,
    pub lacking: Vec<(usize, Vec<usize>)>,
    /// Read in full.
    pub read: Vec<usize>,
}

/// `by_abstract` told apart by whether the text is at hand, and beside it what was read in full.
pub(crate) fn sort(run: &Exploration, shelf: &[Option<OnShelf>]) -> Sorted {
    let (ready, lacking): (Vec<_>, Vec<_>) = run.by_abstract().into_iter().partition(|(paper, _)| shelf.get(*paper).and_then(Option::as_ref).is_some_and(|held| held.text));
    let read = run.papers.iter().enumerate().filter(|(n, held)| held.fulltext && !ready.iter().chain(&lacking).any(|(paper, _)| paper == n)).map(|(n, _)| n).collect();
    Sorted { ready, lacking, read }
}

impl Exploring {
    pub fn sorted(&self) -> Sorted {
        sort(&self.run, &self.shelf)
    }

    /// Where a paper of the record is held.
    pub fn held_at(&self, paper: usize) -> Option<&OnShelf> {
        self.shelf.get(paper).and_then(Option::as_ref)
    }
}

impl Workspace {
    /// What is done of the page's beginning and of the canvas's papers. False when it is the canvas's own (`run_explore`).
    pub(crate) fn run_explore_library(&mut self, what: &Do, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match what {
            Do::Start(papers) => self.explore_start(papers.clone(), window, cx),
            Do::StartOff => {
                if let Some(lib) = self.lib.as_mut() { lib.explore_side.start = None }
                cx.notify();
            }
            Do::StartSeeds(seeds) => self.explore_setup(|setup| setup.seeds = *seeds, cx),
            Do::StartAtOnce(at_once) => self.explore_setup(|setup| setup.at_once = *at_once, cx),
            Do::StartWithout(paper) => {
                if let Some(start) = self.lib.as_mut().and_then(|lib| lib.explore_side.start.as_mut()) { start.papers.retain(|id| id != paper) }
                cx.notify();
            }
            Do::Begin => self.explore_begin_here(window, cx),
            Do::Take(id) => self.explore_take(id, window, cx),
            Do::Fill(paper) => self.explore_fill(*paper, window, cx),
            Do::Check(paper) => self.explore_check(*paper, cx),
            Do::Open(paper, page, quote) => self.explore_open(*paper, *page, quote.clone(), window, cx),
            _ => return false,
        }
        true
    }

    /// Where a canvas begins, in the place of the one on show: from papers of the library, or from a direction.
    fn explore_start(&mut self, papers: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(missing) = self.settings.profile_for_or_default(Task::Chat).missing() {
            return self.fail(tf!("探索需要一个模型服务（{}）。在设置 › AI 里配置后再开始。", "Exploring needs a model service ({}). Set one up in Settings › AI first.", t(missing)), cx);
        }
        if self.lib.as_ref().is_some_and(|lib| !lib.info.draft && lib.page != Page::Ask) { self.run(Cmd::SetPage(Page::Ask), window, cx) }
        let Some(lib) = self.lib.as_mut() else { return };
        let kept = lib.store.explorations().unwrap_or_default().into_iter().map(|run| (run.id, run.keyword, run.created_at.chars().take(10).collect(), run.ideas.len(), run.papers.len())).collect();
        // The canvas has the page before the report of a review: begun here, it is what is looked at.
        if let Some(rv) = lib.refereeing.as_mut() { rv.away = true }
        lib.explore_side.start = Some(Start { setup: Setup::default(), papers: papers.into_iter().take(explore::MOST_FROM).collect(), kept });
        lib.explore_side.keyword.read(cx).focus(window);
        cx.notify();
    }

    fn explore_setup(&mut self, set: impl FnOnce(&mut Setup), cx: &mut Context<Self>) {
        if let Some(start) = self.lib.as_mut().and_then(|lib| lib.explore_side.start.as_mut()) { set(&mut start.setup) }
        cx.notify();
    }

    /// Whether the canvas on show may give way to another: not while it works, since what comes back would have nowhere to go.
    fn explore_gives_way(&mut self, cx: &mut Context<Self>) -> bool {
        let busy = self.lib.as_ref().and_then(|lib| lib.exploring.as_ref()).is_some_and(Exploring::busy);
        if busy { self.say(t("现在这张画布还在查：先停下它，等正在查的做完，再换一张。"), cx) }
        !busy
    }

    /// A new canvas in the library that is open.
    fn explore_begin_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let Some(start) = lib.explore_side.start.as_ref() else { return };
        let (setup, papers) = (start.setup, start.papers.clone());
        let mut keyword = ui::one_line(lib.explore_side.keyword.read(cx).text());
        // Papers say a direction by themselves: the first of them names the canvas.
        if keyword.is_empty() && let Some(paper) = papers.first().and_then(|id| lib.paper(id)) {
            let title: String = paper.title.chars().take(60).collect();
            keyword = if papers.len() > 1 { tf!("从《{}》等 {} 篇出发", "From “{}” and others ({})", title, papers.len()) } else { tf!("从《{}》出发", "From “{}”", title) };
        }
        if keyword.is_empty() { return lib.explore_side.keyword.read(cx).focus(window) }
        if !self.explore_gives_way(cx) { return }
        let mut run = Exploration::new(&keyword, plan(setup));
        run.from = papers;
        let exploring = Exploring::new(run, window, cx);
        let Some(lib) = self.lib.as_mut() else { return };
        lib.exploring = Some(exploring);
        lib.explore_side.start = None;
        lib.explore_side.keyword.update(cx, |input, cx| input.set_text("", cx));
        self.explore_seed(cx);
    }

    /// A canvas the library keeps comes back in place of the one on show.
    fn explore_take(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        if lib.exploring.as_ref().is_some_and(|ex| ex.run.id == id) {
            lib.explore_side.start = None;
            if let Some(ex) = lib.exploring.as_mut() { ex.away = false }
            return cx.notify();
        }
        if !self.explore_gives_way(cx) { return }
        let Some(run) = self.lib.as_ref().and_then(|lib| lib.store.explorations().ok()).and_then(|runs| runs.into_iter().find(|run| run.id == id)) else { return };
        let exploring = Exploring::new(run, window, cx);
        let Some(lib) = self.lib.as_mut() else { return };
        lib.exploring = Some(exploring);
        lib.explore_side.start = None;
        // The one last kept is the one a library opens with.
        self.explore_keep(cx);
        self.explore_shelf_read(cx);
    }

    /// Read in the background which libraries hold the canvas's papers and their texts.
    pub(crate) fn explore_shelf_read(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let (library, here) = (lib.info.id.clone(), lib.info.clone());
        let Some(ex) = lib.exploring.as_mut() else { return };
        ex.shelf_asked += 1;
        let (turn, run) = (ex.shelf_asked, ex.run.id.clone());
        let papers: Vec<Paper> = ex.run.papers.iter().map(|held| held.paper.clone()).collect();
        if papers.is_empty() { return }
        let libraries = self.libraries.clone();
        let work = cx.background_executor().spawn(async move {
            let shelf = Shelf::new(&libraries, &here);
            papers.iter().map(|paper| shelf.find(paper)).collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| {
                let Some(ex) = this.lib.as_mut().and_then(|lib| lib.exploring.as_mut()).filter(|ex| ex.run.id == run && ex.shelf_asked == turn) else { return };
                if ex.shelf == found { return }
                ex.shelf = found;
                this.explore_show(cx);
            }));
        }).detach();
    }

    /// 补全文: the papers judged from their abstracts alone that no library has the text of (or the one named) are
    /// taken in and their open full texts looked for (查找全文).
    fn explore_fill(&mut self, only: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ex) = self.lib.as_ref().and_then(|lib| lib.exploring.as_ref()) else { return };
        let wanted: Vec<usize> = only.map_or_else(|| ex.sorted().lacking.into_iter().map(|(paper, _)| paper).filter(|paper| self.explore_fetch_state(*paper).is_none()).take(ROUND).collect(), |paper| vec![paper]);
        let records: Vec<Paper> = wanted.iter().filter_map(|paper| ex.run.papers.get(*paper)).map(|held| held.paper.clone()).filter(wisp_core::openaccess::lookable).collect();
        if records.is_empty() { return self.fail(t("没有 DOI、PMID 或 arXiv 编号，无从找它的全文。可以自己下载 PDF，在文献里添加给它。"), cx) }
        let mut ids = vec![];
        if !self.change(cx, |lib| {
            lib.store.import_records(records.clone())?;
            for mut record in records {
                record.normalize();
                if let Some(id) = lib.store.existing_paper(&record)? && !lib.store.in_trash(&id)? { ids.push(id) }
            }
            Ok(())
        }) { return }
        // Asked again, what was not found before is looked for once more.
        if let Some(run) = self.lib.as_mut().and_then(|lib| lib.fetching.as_mut()).filter(|run| !run.running()) { run.rows.retain(|row| !ids.contains(&row.paper_id)) }
        self.run(Cmd::FindPdfsOf(ids), window, cx);
        self.explore_show(cx);
        self.explore_shelf_read(cx);
    }

    /// 复核: the texts at hand (or the one named) are held against what was judged from their abstracts. It is the
    /// person's ask, so it runs whether the queue of ideas is stopped or not.
    fn explore_check(&mut self, only: Option<usize>, cx: &mut Context<Self>) {
        if let Some(missing) = self.settings.profile_for_or_default(Task::Chat).missing() {
            return self.fail(tf!("探索需要一个模型服务（{}）。在设置 › AI 里配置后再开始。", "Exploring needs a model service ({}). Set one up in Settings › AI first.", t(missing)), cx);
        }
        let Some(ex) = self.lib.as_mut().and_then(|lib| lib.exploring.as_mut()) else { return };
        let ready: Vec<usize> = ex.sorted().ready.into_iter().map(|(paper, _)| paper).filter(|paper| ex.run.papers[*paper].check == Check::Rest && only.is_none_or(|only| only == *paper)).take(ROUND).collect();
        if ex.run.checking() == 0 { ex.checks = (0, 0, 0) }
        let asked = ex.run.ask_check(&ready);
        if asked == 0 { return }
        ex.checks.1 += asked;
        ex.checks_off = false;
        self.explore_pump(cx);
    }

    /// The texts waiting to be held against the ideas, handed out while there is room (`explore_pump`).
    pub(crate) fn explore_hand_checks(&mut self, cx: &mut Context<Self>) {
        let profile = self.settings.profile_for_or_default(Task::Chat);
        let libraries = self.libraries.clone();
        let Some(lib) = self.lib.as_mut() else { return };
        let here = lib.info.clone();
        let Some(ex) = lib.exploring.as_mut() else { return };
        while ex.out < ex.run.plan.at_once.max(1) {
            let Some(job) = ex.run.next_check() else { break };
            (ex.out, ex.ran) = (ex.out + 1, true);
            let (at, of, paper) = (here.id.clone(), ex.run.id.clone(), job.at);
            let (profile, libraries, here) = (profile.clone(), libraries.clone(), here.clone());
            let work = cx.background_executor().spawn(async move {
                let Some(pages) = Shelf::new(&libraries, &here).text(&job.paper) else {
                    return explore_check::Outcome { said: Err("文献库里已经没有它的全文。".into()), spent: Default::default() };
                };
                let ask = |system: &str, prompt: &str| wisp_core::ai::talk_request(&profile, system, &[prompt]).and_then(|request| wisp_net::complete(request, profile.protocol));
                explore_check::check(&job, &pages, &ask)
            });
            cx.spawn(async move |this, cx| {
                let outcome = work.await;
                let _ = this.update(cx, |this, cx| this.in_library(&at, cx, |this, cx| this.explore_checked(&of, paper, outcome, cx)));
            }).detach();
        }
    }

    /// A text came back: what it said goes into the record, or it waits for the network.
    fn explore_checked(&mut self, run: &str, paper: usize, outcome: explore_check::Outcome, cx: &mut Context<Self>) {
        let Some(ex) = self.lib.as_mut().and_then(|lib| lib.exploring.as_mut()).filter(|ex| ex.run.id == run) else { return };
        ex.out = ex.out.saturating_sub(1);
        if outcome.unreached().is_some() && ex.checks_off {
            ex.run.put_check_back(paper, outcome);
            ex.run.unask_checks();
            return self.explore_pump(cx);
        }
        if let Some(why) = outcome.unreached().map(String::from) {
            match self.explore_hold(run, TEXTS + paper, &why, Came::Text(outcome), cx) {
                None => return self.explore_pump(cx),
                Some(Came::Text(outcome)) => return self.explore_text_in(run, paper, outcome, cx),
                Some(Came::Idea(_)) => return,
            }
        }
        self.explore_text_in(run, paper, outcome, cx)
    }

    fn explore_text_in(&mut self, run: &str, paper: usize, outcome: explore_check::Outcome, cx: &mut Context<Self>) {
        let Some(ex) = self.lib.as_mut().and_then(|lib| lib.exploring.as_mut()).filter(|ex| ex.run.id == run) else { return };
        ex.held.came(TEXTS + paper);
        ex.checks.0 += 1;
        ex.checks.2 += ex.run.checked(paper, outcome);
        self.explore_pump(cx);
    }

    /// A paper of the canvas opened: its PDF at the page a sentence stands on, where a library has it.
    fn explore_open(&mut self, paper: usize, page: Option<usize>, quote: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let Some(held) = lib.exploring.as_ref().and_then(|ex| ex.held_at(paper)).cloned() else { return };
        // Held in another library: that one is opened, and the canvas is found again where it is, still at work if it was.
        if held.library != lib.info.id {
            self.open_library(&held.library, window, cx);
            if self.lib.as_ref().is_none_or(|lib| lib.info.id != held.library || lib.paper(&held.paper).is_none()) { return self.fail(tf!("这篇文献已经不在文献库「{}」里了。", "This paper is no longer in the library “{}”.", held.library_name), cx) }
        }
        match page {
            Some(_) => self.run(Cmd::GotoFile(held.paper, None, page, quote), window, cx),
            None => self.run(Cmd::OpenPaper(held.paper, if held.text { Tab::Pdf } else { Tab::Info }), window, cx),
        }
    }

    /// Where a canvas begins, in the canvas's column: the direction, the papers it begins from, what is set before it
    /// starts, and the canvases the library keeps.
    pub(crate) fn render_explore_start(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let lib = self.lib.as_ref()?;
        let start = lib.explore_side.start.as_ref()?;
        let head = ui::column_head()
            .child(ui::icon("git-branch", 15., Theme::text_secondary()))
            .child(div().flex_1().min_w_0().pl(px(4.)).truncate().text_size(text_px(ui::HEAD_TITLE)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(t("探索一个方向")))
            .child(self.explore_fold_button(cx))
            .child(ui::icon_action("explore-start-off", "x", Theme::text_secondary(), t("不开始了")).on_click(self.on(Cmd::Explore(Do::StartOff), cx)));
        let counted = |id: &'static str, label: &'static str, tip: &'static str, counts: &[usize], chosen: usize, does: fn(usize) -> Do, cx: &mut Context<Self>| {
            let choices = counts.iter().map(|n| (crate::draft::number(*n), Cmd::Explore(does(*n)))).collect();
            let at = counts.iter().position(|n| *n == chosen).unwrap_or(usize::MAX);
            div().id(id).flex().flex_none().items_center().gap(px(6.)).text_size(text_px(12.)).text_color(Theme::text_secondary()).tooltip(ui::tip(t(tip))).child(t(label)).child(crate::draft::switch(id, choices, at, self, cx))
        };
        let from: Vec<AnyElement> = start.papers.iter().enumerate().filter_map(|(n, id)| lib.paper(id).map(|paper| (n, paper))).map(|(n, paper)| {
            div().flex().items_center().gap(px(6.)).pl(px(10.)).pr(px(4.)).py(px(3.)).rounded(px(6.)).bg(Theme::bg_sunken()).text_size(text_px(12.5))
                .child(ui::icon("file-text", 12., Theme::text_tertiary()))
                .child(div().flex_none().text_color(Theme::text_secondary()).child(SharedString::from(explore::paper_name(paper))))
                .child(div().flex_1().min_w_0().truncate().text_color(Theme::text()).child(SharedString::from(ui::one_line(&paper.title))))
                .child(ui::icon_action(("explore-start-without", n), "x", Theme::text_tertiary(), t("不从这篇出发")).on_click(self.on(Cmd::Explore(Do::StartWithout(paper.id.clone())), cx)))
                .into_any_element()
        }).collect();
        // What the library has to do with it, said before it starts.
        let line = if lib.info.draft {
            t("模型先提出几个思路，逐个查文献；你的文献库里有的文献和全文也会用上。随时可以停下、剪掉一支。").to_string()
        } else if !from.is_empty() {
            t("起始的思路由这几篇里的话引出。之后逐个去数据库和这个文献库里查，库里有全文的先读全文。").to_string()
        } else {
            t("模型先看这个文献库里有什么，再提出几个思路。之后逐个去数据库和这个文献库里查，库里有全文的先读全文。").to_string()
        };
        let kept: Vec<AnyElement> = start.kept.iter().enumerate().map(|(n, (id, keyword, day, ideas, papers))| {
            div().id(("explore-kept", n)).flex().items_center().gap(px(8.)).px(px(8.)).py(px(6.)).mx(px(-8.)).rounded(px(6.)).cursor_pointer().hover(|s| s.bg(Theme::hover()))
                .child(ui::icon("git-branch", 13., Theme::text_tertiary()))
                .child(div().flex_1().min_w_0().truncate().text_size(text_px(13.)).text_color(Theme::text()).child(SharedString::from(keyword.clone())))
                .child(div().flex_none().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(tf!("思路 {} · 文献 {} · {}", "{} ideas · {} papers · {}", ideas, papers, day)))
                .on_click(self.on(Cmd::Explore(Do::Take(id.clone())), cx))
                .into_any_element()
        }).collect();
        // A width in pixels: the field and the wrapping lines are measured at it.
        let side = &lib.explore_side;
        let width = (if side.page < crate::explore::STACK_UNDER { side.page } else { side.page - side.chat } - 60.).clamp(240., 560.);
        let body = div().flex().flex_col().flex_none().gap(px(12.)).w(px(width))
            .when(!from.is_empty(), |d| d.child(div().flex().flex_col().gap(px(4.)).child(ui::caption(tn!("从这 {n} 篇出发", "Beginning from {n}", from.len(), "paper"))).children(from)))
            .child(ui::field(&lib.explore_side.keyword, window, cx))
            .when(!start.papers.is_empty(), |d| d.child(div().text_size(text_px(11.5)).text_color(Theme::text_tertiary()).child(t("方向可以不写，由这几篇来定。"))))
            .child(div().flex().flex_wrap().items_center().gap(px(12.))
                .child(counted("explore-start-seeds", "起始思路", "模型先提出几个思路。之后每个思路查到的文献还会引出新的思路", &SEEDS, start.setup.seeds, Do::StartSeeds, cx))
                .child(counted("explore-start-at-once", "同时查", "同时查几个思路的文献。多了快一些，也同时向数据库和模型服务发更多请求，容易碰到限流", &AT_ONCE, start.setup.at_once, Do::StartAtOnce, cx)))
            .child(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(line))
            .child(div().flex().child(ui::primary_button("explore-begin", t("开始探索")).on_click(self.on(Cmd::Explore(Do::Begin), cx))))
            .when(!kept.is_empty(), |d| d.child(div().flex().flex_col().pt(px(14.)).child(ui::caption(t("这里的画布")).pb(px(4.))).children(kept)));
        Some(div().flex().flex_col().size_full().bg(Theme::bg_body()).child(head)
            .child(div().id("explore-start").flex_1().min_h_0().overflow_y_scroll().child(div().flex().justify_center().px(px(24.)).py(px(28.)).child(body))))
    }

    /// The papers of the canvas, in the column beside it: the head's words and icons, and the list.
    pub(crate) fn explore_papers_parts(&self, cx: &mut Context<Self>) -> Option<(Div, Vec<AnyElement>)> {
        let lib = self.lib.as_ref()?;
        let ex = lib.exploring.as_ref()?;
        let sorted = ex.sorted();
        let unkept = self.explore_unkept(cx);
        let head = div().flex_1().min_w_0().flex().items_center().gap(px(4.))
            .child(div().flex_1().min_w_0().flex().items_baseline().gap(px(6.)).child(div().text_size(text_px(ui::HEAD_TITLE)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(t("文献"))).child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(ex.run.papers.len().to_string())))
            .when(unkept > 0, |d| d.child(ui::icon_action("explore-keep", "library", Theme::text_secondary(), tn!("把连着思路的 {n} 篇文献收进来", "Take the {n} tied to an idea in", unkept, "paper")).on_click(self.on(Cmd::Explore(Do::Keep(None)), cx))))
            .child(ui::icon_action("explore-card-close", "x", Theme::text_tertiary(), t("收起")).on_click(self.on(Cmd::Explore(Do::Pick(None)), cx)));
        let mut rows: Vec<AnyElement> = vec![];
        let held = ex.shelf.iter().flatten().count();
        let read = ex.run.papers.iter().filter(|held| held.fulltext).count();
        rows.push(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(tf!("你的文献库里有其中 {} 篇；读过全文的 {} 篇，其余只读过摘要。", "Your libraries hold {} of them; {} were read in full, the rest by their abstracts.", held, read)).into_any_element());
        let (done, total, turned) = ex.checks;
        if ex.run.checking() > 0 {
            rows.push(div().flex().items_center().gap(px(6.)).text_size(text_px(12.)).text_color(Theme::text_secondary()).child(ui::spinner("explore-checking", 12., Theme::accent())).child(tf!("正在读全文复核：{} / {}", "Checking against the full texts: {} of {}", done, total)).into_any_element());
        } else if done > 0 {
            rows.push(div().text_size(text_px(12.)).text_color(Theme::text_secondary()).child(if turned > 0 { tf!("读了 {} 篇全文：有 {} 处说法要修正，写在各个思路里。", "{} full texts read: {} judgements to correct, written with their ideas.", done, turned) } else { tf!("读了 {} 篇全文：原来的说法都站得住。", "{} full texts read: what was said stands.", done) }).into_any_element());
        }
        let section = |words: String, act: Option<Stateful<Div>>| div().pt(px(10.)).flex().items_center().gap(px(8.)).min_h(text_px(28.)).child(div().flex_1().min_w_0().text_size(text_px(12.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text_secondary()).child(words)).children(act).into_any_element();
        let small = |id: &'static str, words: String| ui::secondary_button(id, words).h(text_px(26.)).px(px(9.)).text_size(text_px(12.));
        if !sorted.ready.is_empty() {
            let waiting = sorted.ready.iter().filter(|(paper, _)| ex.run.papers[*paper].check == Check::Rest).count();
            let words = if waiting > ROUND { tf!("读前 {} 篇复核", "Check the first {}", ROUND) } else { t("读全文复核").into() };
            let act = (waiting > 0).then(|| small("explore-check-all", words).tooltip(ui::tip(t("让模型读这些全文，逐个核对只凭摘要下的判断，需要时建议修正思路。每篇一次请求，全文都会发给模型服务"))).on_click(self.on(Cmd::Explore(Do::Check(None)), cx)));
            rows.push(section(tn!("有全文，还没用全文复核 · {n} 篇", "Text at hand, not yet checked · {n}", sorted.ready.len(), "paper"), act));
            for (paper, ideas) in &sorted.ready { rows.push(self.explore_paper_row(*paper, ideas, cx)) }
        }
        if !sorted.lacking.is_empty() {
            let idle = sorted.lacking.iter().filter(|(paper, _)| self.explore_fetch_state(*paper).is_none()).count();
            let words = if idle > ROUND { tf!("补前 {} 篇全文", "Find the first {}", ROUND) } else { t("补全文").into() };
            let act = (idle > 0).then(|| small("explore-fill-all", words).tooltip(ui::tip(t("把这些文献收进来，并去找它们的开放全文"))).on_click(self.on(Cmd::Explore(Do::Fill(None)), cx)));
            rows.push(section(tn!("没有全文，只读过摘要 · {n} 篇", "No text, abstract only · {n}", sorted.lacking.len(), "paper"), act));
            for (paper, ideas) in &sorted.lacking { rows.push(self.explore_paper_row(*paper, ideas, cx)) }
        }
        if !sorted.read.is_empty() {
            rows.push(section(tn!("读过全文 · {n} 篇", "Read in full · {n}", sorted.read.len(), "paper"), None));
            for paper in &sorted.read { rows.push(self.explore_paper_row(*paper, &[], cx)) }
        }
        Some((head, rows))
    }

    /// The papers tied to an idea still standing that the library does not hold.
    pub(crate) fn explore_unkept(&self, cx: &App) -> usize {
        let Some(ex) = self.lib.as_ref().and_then(|lib| lib.exploring.as_ref()) else { return 0 };
        let view = ex.view.read(cx);
        ex.tied().into_iter().filter(|paper| !view.keeps(*paper)).count()
    }

    /// What 查找全文 made of a paper of the canvas, in words; nothing when it was not asked about. The flag is whether it is at it.
    fn explore_fetch_state(&self, paper: usize) -> Option<(String, bool)> {
        let lib = self.lib.as_ref()?;
        let held = lib.exploring.as_ref()?.held_at(paper).filter(|held| held.library == lib.info.id)?;
        let run = lib.fetching.as_ref()?;
        if run.working.contains(&held.paper) { return Some((t("正在找开放全文…").into(), true)) }
        if run.todo.contains(&held.paper) { return Some((t("排队找全文").into(), true)) }
        let row = run.rows.iter().find(|row| row.paper_id == held.paper)?;
        match row.outcome.as_str() {
            "not_found" => Some((t("没有找到开放全文。可以自己下载 PDF，在文献里添加给它").into(), false)),
            "saved" if row.textless => Some((t("找到了 PDF，没读出文字").into(), false)),
            "saved" => None,
            _ => Some((tf!("没有找成：{}", "Not found: {}", crate::i18n::reasons(&row.detail)), false)),
        }
    }

    /// One paper of the list: a click points at it. Under its name, the ideas that rest on its abstract and as what.
    fn explore_paper_row(&self, paper: usize, ideas: &[usize], cx: &mut Context<Self>) -> AnyElement {
        let Some((lib, ex)) = self.lib.as_ref().and_then(|lib| lib.exploring.as_ref().map(|ex| (lib, ex))) else { return div().into_any_element() };
        let Some(held) = ex.run.papers.get(paper) else { return div().into_any_element() };
        let shelf = ex.held_at(paper);
        let mut words: Vec<String> = ideas.iter().filter_map(|id| ex.run.idea(*id)).map(|idea| {
            let role = idea.links.iter().find(|link| link.paper == paper).map_or(t("引出它"), |link| t(link.role.label()));
            format!("I{} {role}", idea.id)
        }).collect();
        if let Some(shelf) = shelf.filter(|shelf| shelf.library != lib.info.id) { words.push(tf!("在「{}」里", "in “{}”", shelf.library_name)) }
        let state = self.explore_fetch_state(paper);
        let under = if !held.trouble.is_empty() { Some((crate::i18n::reasons(&held.trouble), true)) } else { state.as_ref().map(|(words, _)| (words.clone(), false)) };
        let act = match held.check {
            Check::Working => Some(div().flex().flex_none().items_center().justify_center().size(px(24.)).child(ui::spinner(("explore-check-turn", paper), 12., Theme::accent())).into_any_element()),
            Check::Waiting => Some(div().flex_none().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(t("排队")).into_any_element()),
            Check::Rest if ideas.is_empty() => None,
            Check::Rest if shelf.is_some_and(|shelf| shelf.text) => Some(ui::icon_action(("explore-check", paper), "scan-text", Theme::text_secondary(), t("读它的全文复核")).on_click(self.on(Cmd::Explore(Do::Check(Some(paper))), cx)).into_any_element()),
            Check::Rest if state.as_ref().is_some_and(|(_, at_it)| *at_it) => Some(div().flex().flex_none().items_center().justify_center().size(px(24.)).child(ui::spinner(("explore-fetch-turn", paper), 12., Theme::accent())).into_any_element()),
            Check::Rest => Some(ui::icon_action(("explore-fill", paper), "search", Theme::text_secondary(), t("收进来并找它的开放全文")).on_click(self.on(Cmd::Explore(Do::Fill(Some(paper))), cx)).into_any_element()),
        };
        div().flex().items_start().gap(px(6.)).py(px(3.))
            .child(div().flex_1().min_w_0().flex().flex_col().gap(px(1.))
                .child(self.explore_named(div().id(("explore-row", paper)).text_size(text_px(12.5)).truncate().child(SharedString::from(format!("P{} {} · {}", paper + 1, explore::paper_name(&held.paper), ui::one_line(&held.paper.title)))), Pick::Paper(paper), cx))
                .when(!words.is_empty(), |d| d.child(div().truncate().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(words.join(" · "))))
                .children(under.map(|(words, bad)| div().text_size(text_px(11.)).line_height(text_px(16.)).text_color(if bad { Theme::warning() } else { Theme::text_tertiary() }).child(words))))
            .children(act)
            .into_any_element()
    }

    /// Where a paper pointed at is, and what can be done with its text: icons for the head of its column, and a line under its record.
    pub(crate) fn explore_paper_actions(&self, paper: usize, cx: &mut Context<Self>) -> (Vec<AnyElement>, Option<AnyElement>) {
        let Some((lib, ex)) = self.lib.as_ref().and_then(|lib| lib.exploring.as_ref().map(|ex| (lib, ex))) else { return (vec![], None) };
        let (Some(held), shelf) = (ex.run.papers.get(paper), ex.held_at(paper)) else { return (vec![], None) };
        let rests = ex.run.by_abstract().into_iter().any(|(at, _)| at == paper);
        let state = self.explore_fetch_state(paper);
        let text = shelf.is_some_and(|shelf| shelf.text);
        let mut acts = vec![];
        if let Some(shelf) = shelf {
            let (icon, tip) = if text { ("book-open", t("打开 PDF").to_string()) } else { ("file-text", t("在文献里看它").to_string()) };
            let tip = if shelf.library == lib.info.id { tip } else { tf!("去「{}」里看它", "Go to it in “{}”", shelf.library_name) };
            acts.push(ui::icon_action("explore-card-open", icon, Theme::text_secondary(), tip).on_click(self.on(Cmd::Explore(Do::Open(paper, None, String::new())), cx)).into_any_element());
        }
        if text && rests && held.check == Check::Rest { acts.push(ui::icon_action("explore-card-check", "scan-text", Theme::text_secondary(), t("读它的全文复核：只凭摘要下的判断站不站得住")).on_click(self.on(Cmd::Explore(Do::Check(Some(paper))), cx)).into_any_element()) }
        if !text && state.as_ref().is_none_or(|(_, at_it)| !at_it) { acts.push(ui::icon_action("explore-card-fill", "search", Theme::text_secondary(), t("收进来并找它的开放全文")).on_click(self.on(Cmd::Explore(Do::Fill(Some(paper))), cx)).into_any_element()) }
        let mut words: Vec<String> = vec![];
        match held.check {
            Check::Working => words.push(t("正在读它的全文复核…").into()),
            Check::Waiting => words.push(t("排队，等着读它的全文复核").into()),
            Check::Rest => {}
        }
        if held.fulltext { words.push(t("读过它的全文。").into()) } else if let Some((state, _)) = state { words.push(state) } else if text && rests { words.push(t("有全文，这里的判断还只凭摘要。").into()) } else if !text { words.push(t("只读过它的摘要。").into()) }
        if let Some(shelf) = shelf.filter(|shelf| shelf.library != lib.info.id) { words.push(tf!("文献库「{}」里有它。", "The library “{}” holds it.", shelf.library_name)) }
        let line = (!words.is_empty() || !held.trouble.is_empty()).then(|| {
            div().flex().flex_col().gap(px(2.)).text_size(text_px(11.5)).line_height(text_px(17.)).text_color(Theme::text_tertiary()).child(words.join(" "))
                .when(!held.trouble.is_empty(), |d| d.child(div().text_color(Theme::warning()).child(tf!("复核没有做成：{}", "The check did not come: {}", crate::i18n::reasons(&held.trouble)))))
                .into_any_element()
        });
        (acts, line)
    }

    /// What the full texts read afterwards said of an idea, for its column: for each whether what was said stands, the
    /// sentence, and a new wording for the person to take or leave. One of a paper, for the paper's own column.
    pub(crate) fn explore_corrections(&self, idea: usize, only: Option<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(ex) = self.lib.as_ref().and_then(|lib| lib.exploring.as_ref()) else { return vec![] };
        let Some(idea) = ex.run.idea(idea) else { return vec![] };
        let id = idea.id;
        idea.corrections.iter().enumerate().rev().filter(|(_, said)| only.is_none_or(|paper| said.paper == paper)).filter_map(|(n, said)| {
            let held = ex.run.papers.get(said.paper)?;
            let name = format!("P{} {}", said.paper + 1, explore::paper_name(&held.paper));
            let quote = (!said.quote.is_empty()).then(|| div().flex().flex_col().gap(px(3.))
                .child(div().pl(px(10.)).border_l_2().border_color(Theme::line_strong()).text_size(text_px(12.5)).line_height(text_px(19.)).text_color(Theme::text_secondary()).child(self.selectable(format!("explore-said-quote-{id}-{n}"), said.quote.clone(), cx)))
                .child(self.explore_found(format!("explore-said-found-{id}-{n}"), said.paper, said.found, said.page, &said.quote, cx)));
            let wording = said.proposes().then(|| {
                let (title, statement) = if said.answer == Answer::Taken { (&said.old_title, &said.old_statement) } else { (&said.title, &said.statement) };
                let label = match said.answer {
                    Answer::Open if said.past => t("当时还建议过另一种说法"),
                    Answer::Open => t("建议把思路改成"),
                    Answer::Taken => t("已改成现在的说法，原来是"),
                    Answer::Left => t("没有采用的说法"),
                };
                let quiet = !said.open();
                div().flex().flex_col().gap(px(4.)).mt(px(4.)).p(px(10.)).rounded(px(8.)).when(quiet, |d| d.bg(Theme::bg_sunken())).when(!quiet, |d| d.bg(Theme::accent_soft()))
                    .child(div().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(label))
                    .child(self.selectable(format!("explore-said-title-{id}-{n}"), title.clone(), cx).text_size(text_px(13.)).line_height(text_px(20.)).font_weight(FontWeight::MEDIUM).text_color(if quiet { Theme::text_secondary() } else { Theme::text() }))
                    .child(self.selectable(format!("explore-said-statement-{id}-{n}"), statement.clone(), cx).text_size(text_px(12.5)).line_height(text_px(19.)).text_color(if quiet { Theme::text_secondary() } else { Theme::text() }))
                    .when(said.open() && idea.state != explore::State::Working, |d| d.child(div().flex().items_center().gap(px(8.)).pt(px(4.))
                        .child(ui::secondary_button(SharedString::from(format!("explore-adopt-{id}-{n}")), t("采用并重新查")).h(text_px(26.)).px(px(10.)).text_size(text_px(12.)).tooltip(ui::tip(t("思路改成这样写，并按新的说法再查一遍文献"))).on_click(self.on(Cmd::Explore(Do::Adopt(id, n)), cx)))
                        .child(ui::ghost_button(SharedString::from(format!("explore-leave-{id}-{n}")), None, Some(t("不改").into())).h(text_px(26.)).text_size(text_px(12.)).on_click(self.on(Cmd::Explore(Do::Leave(id, n)), cx)))))
            });
            Some(div().flex().flex_col().gap(px(4.)).py(px(4.))
                .when(only.is_none(), |d| d.child(self.explore_named(div().id(SharedString::from(format!("explore-said-{id}-{n}"))).text_size(text_px(12.5)).truncate().child(SharedString::from(format!("{name} · {}", ui::one_line(&held.paper.title)))), Pick::Paper(said.paper), cx)))
                .child(turn(said))
                .when(!said.note.is_empty(), |d| d.child(self.selectable(format!("explore-said-note-{id}-{n}"), said.note.clone(), cx).text_size(text_px(12.5)).line_height(text_px(19.)).text_color(Theme::text())))
                .children(quote)
                .children(wording)
                .into_any_element())
        }).collect()
    }

    /// Whether a sentence was found, and on which page: with the text in a library, a click goes there.
    pub(crate) fn explore_found(&self, key: String, paper: usize, found: bool, page: Option<usize>, quote: &str, cx: &mut Context<Self>) -> AnyElement {
        let words = match (found, page) {
            (true, Some(page)) => tf!("原文第 {} 页有这句话", "found on page {}", page),
            (true, None) => t("摘要里有这句话").to_string(),
            (false, _) => t("这句话在原文里没有找到").to_string(),
        };
        let line = div().id(SharedString::from(key)).flex().items_center().gap(px(4.)).text_size(text_px(11.)).text_color(if found { Theme::text_tertiary() } else { Theme::warning() })
            .child(ui::icon(if found { "check" } else { "triangle-alert" }, 11., if found { Theme::success() } else { Theme::warning() })).child(words);
        let there = found && self.lib.as_ref().and_then(|lib| lib.exploring.as_ref()).and_then(|ex| ex.held_at(paper)).is_some_and(|held| held.text);
        match page.filter(|_| there) {
            Some(page) => line.cursor_pointer().hover(|s| s.text_color(Theme::accent())).tooltip(ui::tip(t("打开 PDF 到这一页"))).child(ui::icon("chevron-right", 11., Theme::text_tertiary())).on_click(self.on(Cmd::Explore(Do::Open(paper, Some(page), quote.to_string())), cx)).into_any_element(),
            None => line.into_any_element(),
        }
    }
}

/// What a canvas is begun with, in the interface's language.
pub(crate) fn plan(setup: Setup) -> Plan {
    Plan { seeds: setup.seeds, at_once: setup.at_once, language: if crate::i18n::is_english() { "en" } else { "zh" }.into(), ..Default::default() }
}

/// Whether what was said from the abstract stands, or what it is by the full text.
fn turn(said: &Correction) -> Div {
    let role = |role: Option<Role>| role.map_or(t("其实无关"), |role| t(role.label()));
    let chip = |words: &str, ink: Hsla, ground: Hsla| div().flex_none().px(px(6.)).py(px(1.)).rounded(px(5.)).bg(ground).text_size(text_px(11.)).text_color(ink).child(words.to_string());
    let line = div().flex().flex_wrap().items_center().gap(px(5.));
    match said.was {
        Some(was) if Some(was) != said.now => line.child(chip(t(was.label()), Theme::text_tertiary(), Theme::bg_sunken()).line_through()).child(div().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child("→")).child(chip(role(said.now), Theme::accent(), Theme::accent_soft())),
        Some(was) => line.child(chip(t(was.label()), Theme::text_secondary(), Theme::bg_sunken())).child(div().flex().items_center().gap(px(3.)).text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(ui::icon("check", 11., Theme::success())).child(t("读全文后仍然站得住"))),
        None => line.child(chip(role(said.now), Theme::text_secondary(), Theme::bg_sunken())),
    }
}

#[cfg(test)]
mod tests {
    use super::{sort, OnShelf, Sorted};
    use wisp_core::explore::{Exploration, Held, Idea, Link, Plan, Role, State};

    #[test]
    fn the_papers_are_told_apart_by_what_can_be_done_with_them() {
        let mut run = Exploration::new("roots", Plan::default());
        run.papers = (0..4).map(|n| Held { fulltext: n == 2, ..Default::default() }).collect();
        let link = |paper: usize, role: Role| Link { paper, role, ..Default::default() };
        run.ideas = vec![Idea { id: 1, state: State::Checked, links: vec![link(0, Role::Partial), link(1, Role::Done), link(2, Role::Open)], ..Default::default() }];
        let held = |text: bool| Some(OnShelf { text, ..Default::default() });
        // The last paper was only named: there is nothing to do with it.
        assert_eq!(sort(&run, &[held(true), held(false), held(true), None]), Sorted { ready: vec![(0, vec![1])], lacking: vec![(1, vec![1])], read: vec![2] });
        // Not yet read where they are held: none is said to have its text.
        assert_eq!(sort(&run, &[]).lacking.len(), 2);
        run.cut(1, true);
        assert_eq!(sort(&run, &[]), Sorted { read: vec![2], ..Default::default() });
    }
}
