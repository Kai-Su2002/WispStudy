//! 确认: once the assistant has been through the waiting papers, its
//! suggestions are looked over as one list and written together. Each row
//! is a paper, what the assistant made of it and the status it will get;
//! the person changes a status, leaves a paper out, and confirms what is
//! on show. Nothing is written before that, and what was written is kept in
//! 筛选记录, which is how it is taken back (`wisp_core::screening::Confirming`,
//! `screen_record.rs`).

use crate::i18n::{label, t};
use crate::app::{Cmd, Confirmed, Library, ScreenMode, Workspace};
use crate::context::Nav;
use crate::theme::{self, Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::ops::Range;
use wisp_core::model::{Paper, SCREENINGS};
use wisp_core::screening::{self, Before, DECISIONS};
use wisp_core::screening_record::Decision;
use wisp_core::store::Suggestion;
use wisp_core::time;

/// What the assistant read and how sure it was, before its reason.
fn basis(suggestion: &Suggestion) -> String {
    let read = match suggestion.basis.as_str() {
        "fulltext" => t("读了全文"),
        "abstract" => t("只读了摘要"),
        _ => t("没有可读的内容"),
    };
    match suggestion.confidence {
        Some(sure) => tf!("把握 {:.0}% · {read}", "Confidence {:.0}% · {read}", sure * 100.),
        None => read.to_string(),
    }
}

/// How many papers get each status, as words: 「已纳入 3 · 排除 12」.
pub(crate) fn breakdown(counts: &[usize; 4]) -> String {
    SCREENINGS.iter().enumerate().filter(|(n, _)| counts[*n] > 0).map(|(n, (_, name))| format!("{} {}", t(name), counts[n])).collect::<Vec<_>>().join(" · ")
}

impl Library {
    /// The suggestions that can be confirmed: those for the papers of the
    /// queue (the waiting ones and the decided ones back for another look,
    /// so a round of 继续筛 is confirmed in one go), made against the goal
    /// as it is now, in the queue's order.
    pub fn confirmable(&self) -> Vec<(&Paper, &Suggestion)> {
        self.screen_queue().into_iter().filter_map(|p| self.current_suggestion(&p.id).map(|s| (p, s))).collect()
    }

    /// Those of them on show, in the order they are shown.
    pub fn confirm_rows(&self) -> Vec<(&Paper, &Suggestion)> {
        self.screen.confirm.order(self.confirmable())
    }
}

impl Workspace {
    pub(crate) fn run_confirm(&mut self, cmd: Cmd, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        match cmd {
            Cmd::ConfirmTick(id) => {
                if let Some(suggestion) = lib.suggestions.get(&id) { lib.screen.confirm.toggle(suggestion) }
                lib.screen.confirm.cursor = Some(id);
            }
            Cmd::ConfirmChoose(id, status) => {
                if let Some(suggestion) = lib.suggestions.get(&id) { lib.screen.confirm.choose(suggestion, &status) }
                lib.screen.confirm.cursor = Some(id);
            }
            Cmd::ConfirmPart(part) => {
                lib.screen.confirm.part = part;
                lib.screen.confirm_scroll = UniformListScrollHandle::new();
            }
            Cmd::ConfirmTickAll(on) => {
                let shown: Vec<Suggestion> = lib.confirm_rows().iter().map(|(_, suggestion)| (*suggestion).clone()).collect();
                lib.screen.confirm.tick_all(shown.iter(), on);
            }
            Cmd::ConfirmSort => {
                lib.screen.confirm.doubtful_first = !lib.screen.confirm.doubtful_first;
                lib.screen.confirm_scroll = UniformListScrollHandle::new();
            }
            Cmd::ConfirmCursor(id) => {
                lib.screen.confirm.put_away = false;
                self.confirm_cursor(id, window, cx);
            }
            Cmd::ConfirmClose => lib.screen.confirm.put_away = true,
            Cmd::ConfirmApply => self.confirm_apply(window, cx),
            Cmd::ConfirmUndo => {
                let Some(write) = lib.screen.confirmed.as_ref().map(|confirmed| confirmed.write) else { return };
                self.undo_screening(write, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    /// Put the keys on a row; a paper open beside the list follows it. The row in full stays away if it was put away.
    fn confirm_cursor(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        lib.screen.confirm.cursor = Some(id.clone());
        if lib.selected.is_some() { self.select(Some(id), window, cx) }
        cx.notify();
    }

    /// Write the ticked rows on show: each paper gets its status, with the
    /// assistant's reason where the person agreed. What they were is kept in 筛选记录, to take it back.
    fn confirm_apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        if lib.screen.running() { return self.say(t("助手还在判断，等这一轮结束再确认。"), cx) }
        let plan = lib.screen.confirm.plan(&lib.confirm_rows());
        if plan.is_empty() { return }
        let now = time::now_iso();
        let decisions: Vec<Decision> = plan.iter().filter_map(|line| lib.paper(&line.paper_id).map(|paper| Decision { before: Before::of(paper), status: line.status.clone(), reason: line.reason.clone(), reviewed_at: now.clone() })).collect();
        let papers = decisions.len();
        let Some(write) = self.record_confirmation(decisions, cx) else { return };
        self.select(None, window, cx);
        let Some(lib) = self.lib.as_mut() else { return };
        let counts = screening::tally(plan.iter().map(|line| line.status.as_str()));
        lib.screen.confirmed = Some(Confirmed { write, papers, counts });
        lib.screen.confirm.cursor = None;
        lib.screen.confirm_scroll = UniformListScrollHandle::new();
    }

    /// A key of 筛选 while the suggestions are being confirmed: it is about the row the keys are on.
    pub(crate) fn confirm_key(&mut self, key: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let rows = lib.confirm_rows();
        let Some((paper, suggestion)) = lib.screen.confirm.cursor.as_ref().and_then(|id| rows.iter().find(|(p, _)| p.id == *id)).or(rows.first()) else { return };
        let id = paper.id.clone();
        // The first key only shows which row the keys are on.
        if lib.screen.confirm.cursor.as_deref() != Some(id.as_str()) { return self.confirm_cursor(id, window, cx) }
        let cmd = match key {
            "space" | "x" => Cmd::ConfirmTick(id),
            "a" => Cmd::ConfirmChoose(id, suggestion.verdict.clone()),
            "s" => Cmd::ToggleStar(id),
            // Left waiting: not written.
            "p" | "0" if lib.screen.confirm.ticked(suggestion) => Cmd::ConfirmTick(id),
            key => match screening::status_of(key).filter(|status| *status != "pending") {
                Some(status) => Cmd::ConfirmChoose(id, status.to_string()),
                None => return,
            },
        };
        self.run(cmd, window, cx);
    }

    pub(crate) fn confirm_nav(&mut self, nav: Nav, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let ids: Vec<String> = lib.confirm_rows().iter().map(|(p, _)| p.id.clone()).collect();
        if ids.is_empty() { return }
        let (at, last) = (lib.screen.confirm.cursor.as_ref().and_then(|id| ids.iter().position(|other| other == id)), ids.len() - 1);
        let to = match (nav, at) {
            (Nav::First, _) => 0,
            (Nav::Last, _) => last,
            (Nav::Up, None) => last,
            (_, None) => 0,
            (Nav::Up, Some(at)) => at.saturating_sub(1),
            (Nav::Down, Some(at)) => (at + 1).min(last),
            (Nav::PageUp | Nav::Left, Some(at)) => at.saturating_sub(8),
            (Nav::PageDown | Nav::Right, Some(at)) => (at + 8).min(last),
            _ => return,
        };
        lib.screen.confirm_scroll.scroll_to_item(to, if at.is_some_and(|at| to > at) { ScrollStrategy::Bottom } else { ScrollStrategy::Top });
        // Walking the list leaves the row in full away if it was put away: each row already shows the suggestion.
        self.confirm_cursor(ids[to].clone(), window, cx);
    }

    pub fn render_screen_confirm(&mut self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let lib = self.lib.as_ref().unwrap();
        let confirm = &lib.screen.confirm;
        let all = lib.confirmable();
        let rows = confirm.order(all.clone());
        let on_show = if rows.len() == all.len() { "" } else { confirm.part.as_str() };
        let plan = confirm.plan(&rows);
        let counts = screening::tally(plan.iter().map(|line| line.status.as_str()));
        let changed = plan.iter().filter(|line| confirm.changed(&line.paper_id)).count();
        let skipped = rows.len() - plan.len();

        let back = ui::ghost_button("confirm-back", Some("arrow-left"), Some(t("回到队列").into())).on_click(self.on(Cmd::ScreenMode(ScreenMode::Batch), cx));
        let top = ui::column_head().gap(px(10.)).child(div().flex_none().text_size(text_px(ui::HEAD_TITLE)).font_weight(FontWeight::SEMIBOLD).child(t("确认建议"))).child(div().flex_1()).child(back);
        let head = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(8.))
            .px(px(16.))
            .pt(px(12.))
            .pb(px(12.))
            .child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(t("助手的建议在这里一起过目：不同意的改掉，拿不准的不勾选，再把勾选的一次写成收录判断。写入之前什么都不会改动，写入之后也能撤销。")));

        // What the last confirmation wrote, with the way back.
        let done = lib.screen.confirmed.as_ref().map(|confirmed| {
            let (color, fill) = theme::status_colors("included");
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .mx(px(16.))
                .mb(px(10.))
                .px(px(12.))
                .py(px(8.))
                .rounded(px(8.))
                .bg(fill)
                .child(ui::icon("check", 14., color))
                .child(div().flex_1().min_w_0().text_color(color).child(tf!("已确认 {} 篇：{}。", "Confirmed {} papers: {}.", confirmed.papers, breakdown(&confirmed.counts))))
                .child(ui::ghost_button("confirm-undo", None, Some(t("撤销").into())).h(text_px(24.)).text_size(text_px(12.)).on_click(self.on(Cmd::ConfirmUndo, cx)))
        });
        if all.is_empty() {
            // The page keeps its title and the way back when nothing is left to confirm: after the last suggestions were written, too.
            return div().flex().flex_col().size_full().child(top).child(head).children(done).child(self.render_confirm_empty(cx)).into_any_element();
        }

        // One part per suggested verdict, as in the queue.
        let part = |n: usize, key: &str, text: String, this: &Self, cx: &mut Context<Self>| {
            let on = on_show == key;
            let (color, fill) = if key.is_empty() { (Theme::text_secondary(), Theme::groove()) } else { theme::status_colors(key) };
            div().id(("confirm-part", n)).flex().flex_none().items_center().h(text_px(26.)).px(px(10.)).rounded(px(13.)).text_size(text_px(12.)).cursor_pointer().border_1().when(on, |d| d.bg(fill).text_color(color).border_color(color.opacity(0.35)).font_weight(FontWeight::MEDIUM)).when(!on, |d| d.border_color(Theme::line()).text_color(Theme::text_secondary()).hover(|s| s.bg(Theme::hover()))).on_click(this.on(Cmd::ConfirmPart(key.to_string()), cx)).child(text)
        };
        let mut bar: Vec<AnyElement> = vec![part(0, "", tf!("全部 {}", "All {}", all.len()), self, cx).into_any_element()];
        for (n, (key, name)) in SCREENINGS.iter().enumerate().skip(1) {
            let name = t(name);
            let count = all.iter().filter(|(_, s)| s.verdict == *key).count();
            if count > 0 { bar.push(part(n, key, tf!("建议{name} {count}", "Suggest {name} {count}"), self, cx).into_any_element()) }
        }
        let small = |id: &'static str, text: &'static str| ui::ghost_button(id, None, Some(text.into())).h(text_px(26.)).text_size(text_px(12.));
        let tools = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(6.))
            .px(px(16.))
            .pb(px(10.))
            .children(bar)
            .child(div().flex_1())
            .child(small("confirm-sort", if confirm.doubtful_first { t("把握低的在前 ✓") } else { t("把握低的在前") }).when(confirm.doubtful_first, |d| d.text_color(Theme::accent())).on_click(self.on(Cmd::ConfirmSort, cx)))
            .child(small("confirm-all", t("全选")).on_click(self.on(Cmd::ConfirmTickAll(true), cx)))
            .child(small("confirm-none", t("全不选")).on_click(self.on(Cmd::ConfirmTickAll(false), cx)));

        let list = uniform_list("confirm-rows", rows.len(), cx.processor(move |this, range: Range<usize>, _, cx| this.render_confirm_rows(range, width < 620., cx))).track_scroll(lib.screen.confirm_scroll.clone()).flex_1();
        // The row the keys are on, in full: a row of the list has one line for the reason.
        let cursor = confirm.cursor.as_ref().filter(|_| !confirm.put_away).and_then(|id| rows.iter().find(|(p, _)| p.id == *id)).map(|(paper, _)| {
            let beside = lib.selected.as_deref() == Some(paper.id.as_str());
            let close = ui::ghost_button("confirm-cursor-close", Some("x"), None).h(text_px(24.)).min_w(px(24.)).tooltip(ui::tip(t("收起详情"))).on_click(self.on(Cmd::ConfirmClose, cx));
            let open = ui::ghost_button("confirm-beside", Some("file-text"), Some(if beside { t("收起").into() } else if lib.pdf_file(&paper.id).is_some() { t("对照 PDF").into() } else { t("完整记录").into() })).h(text_px(24.)).text_size(text_px(12.)).on_click(self.on(Cmd::ScreenBeside, cx));
            div()
                .id("confirm-cursor")
                .flex()
                .flex_col()
                .flex_none()
                .gap(px(8.))
                .max_h(px(230.))
                .overflow_y_scroll()
                .px(px(16.))
                .py(px(10.))
                .border_t_1()
                .border_color(Theme::line())
                .child(div().flex().items_center().gap(px(8.)).child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(paper.title.clone())).child(open).child(close))
                .child(self.render_advice(paper, false, cx))
        });

        let summary = if plan.is_empty() {
            t("没有勾选的文献：勾选要写入的，或回到队列。").to_string()
        } else {
            let mut text = tf!("将写入 {} 篇：{}。", "Will save {} papers: {}.", plan.len(), breakdown(&counts));
            if changed > 0 { text.push_str(&tf!("其中 {changed} 篇改了助手的建议。", " {changed} suggestions were changed.")) }
            if skipped > 0 { text.push_str(&tf!("{skipped} 篇没有勾选，保持原样。", " {skipped} unchecked papers stay as they are.")) }
            text
        };
        let hint = |key: &'static str, what: &'static str| div().flex().flex_none().items_center().gap(px(5.)).child(ui::keycap(key)).child(what);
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
                    .child(ui::primary_button("confirm-apply", if plan.is_empty() { t("确认").to_string() } else { tf!("确认这 {} 篇", "Confirm {} papers", plan.len()) }).when(plan.is_empty(), |d| d.opacity(0.5)).on_click(self.on(Cmd::ConfirmApply, cx))),
            )
            .child(div().flex().flex_wrap().items_center().gap_x(px(14.)).gap_y(px(6.)).text_size(text_px(11.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(hint("↑↓", t("移动"))).child(hint("Space", t("勾选 / 不勾选"))).child(hint("Y", t("已纳入"))).child(hint("U", t("不确定"))).child(hint("N", t("排除"))).child(hint("A", t("按建议"))).child(hint("Enter", t("对照 PDF"))).child(hint("Esc", t("回到队列"))));

        div().flex().flex_col().size_full().child(top).child(div().id("confirm-page").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().child(head).children(done).child(tools).child(div().flex().flex_col().flex_1().min_h(px(240.)).border_t_1().border_color(Theme::line()).child(list)).children(cursor).child(foot)).into_any_element()
    }

    /// Nothing left to confirm: what was just written, or that there never was anything.
    fn render_confirm_empty(&self, cx: &mut Context<Self>) -> Div {
        let lib = self.lib.as_ref().unwrap();
        let waiting = lib.screen_queue().len();
        let leave = ui::secondary_button("confirm-leave", t("回到队列")).on_click(self.on(Cmd::ScreenMode(ScreenMode::Batch), cx));
        let single = (waiting > 0).then(|| ui::primary_button("confirm-single", tf!("逐篇看剩下的 {waiting} 篇", "Screen remaining {waiting} one by one")).on_click(self.on(Cmd::ScreenMode(ScreenMode::Single), cx)));
        let (title, hint) = match &lib.screen.confirmed {
            Some(_) if waiting == 0 => (t("都确认了"), t("队列里没有待判断的文献了。新导入的文献会再出现在筛选里。").to_string()),
            Some(_) => (t("建议都确认了"), tf!("队列里还有 {waiting} 篇：助手没有建议的，或需要你再看一眼的。", "{waiting} papers remain without suggestions or needing another look.")),
            None => (t("没有可以确认的建议"), t("先回到队列，让助手判断待判断的文献；它给出建议后再来这里确认。").to_string()),
        };
        div().flex().flex_col().flex_1().items_center().justify_center().gap(px(4.)).child(ui::empty_state("check", title, &hint).flex_none()).child(div().flex().flex_wrap().justify_center().gap(px(8.)).children(single).child(leave))
    }

    fn render_confirm_rows(&mut self, range: Range<usize>, narrow: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(lib) = self.lib.as_ref() else { return vec![] };
        let confirm = &lib.screen.confirm;
        let rows = lib.confirm_rows();
        range
            .filter_map(|i| {
                let (paper, suggestion) = rows.get(i)?;
                let id = |part: &str| SharedString::from(format!("confirm-{part}-{}", paper.id));
                let (ticked, on_cursor) = (confirm.ticked(suggestion), confirm.cursor.as_deref() == Some(paper.id.as_str()));
                let status = confirm.status(suggestion);
                let tick = div()
                    .id(id("tick"))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(28.))
                    .cursor_pointer()
                    .on_click(self.on(Cmd::ConfirmTick(paper.id.clone()), cx))
                    .child(div().flex().items_center().justify_center().size(px(16.)).rounded(px(4.)).border_1().when(ticked, |d| d.bg(Theme::accent()).border_color(Theme::accent()).child(ui::icon("check", 11., Theme::on_accent()))).when(!ticked, |d| d.border_color(Theme::line_strong()).bg(Theme::bg_body())));
                // A decided paper back for another look says what it was: confirming it is a change.
                let was = if paper.screening == "pending" { String::new() } else { tf!("原判断：{}", "Was: {}", label(&SCREENINGS, &paper.screening)) };
                let mut about: Vec<String> = vec![was, crate::i18n::short_authors(paper), paper.year.map(|y| y.to_string()).unwrap_or_default(), basis(suggestion), suggestion.reason.clone()];
                about.retain(|part| !part.is_empty());
                let text = div()
                    .id(id("text"))
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .justify_center()
                    .cursor_pointer()
                    .on_click(self.on(Cmd::ConfirmCursor(paper.id.clone()), cx))
                    .child(div().truncate().when(on_cursor, |d| d.font_weight(FontWeight::MEDIUM)).child(paper.title.clone()))
                    .child(div().truncate().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(ui::one_line(&about.join(" · "))));
                // The status the paper will get: the suggested one unless the person picks another.
                let choices = DECISIONS.iter().enumerate().map(|(n, (key, _, _))| {
                    let (color, fill) = theme::status_colors(key);
                    let (chosen, advised) = (status == *key, suggestion.verdict == *key);
                    div()
                        .id(SharedString::from(format!("confirm-choice-{n}-{}", paper.id)))
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(4.))
                        .h(text_px(24.))
                        .px(px(8.))
                        .rounded(px(6.))
                        .text_size(text_px(12.))
                        .cursor_pointer()
                        .when(chosen, |d| d.bg(fill).text_color(color).font_weight(FontWeight::MEDIUM))
                        .when(!chosen, |d| d.text_color(Theme::text_tertiary()).hover(|s| s.bg(Theme::hover()).text_color(Theme::text())))
                        // Where the person chose otherwise, a dot keeps what the assistant said in sight.
                        .when(advised && !chosen, |d| d.child(div().flex_none().size(px(5.)).rounded_full().bg(color)))
                        .on_click(self.on(Cmd::ConfirmChoose(paper.id.clone(), key.to_string()), cx))
                        .child(label(&SCREENINGS, key))
                });
                Some(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .w_full()
                        .h(text_px(if narrow { 112. } else { 58. }))
                        .when(narrow, |d| d.flex_col().items_start().justify_center())
                        .pl(px(10.))
                        .pr(px(16.))
                        .border_b_1()
                        .border_color(Theme::line())
                        .when(on_cursor, |d| d.bg(Theme::accent_soft()))
                        .when(!on_cursor, |d| d.hover(|s| s.bg(Theme::hover())))
                        .child(div().flex().flex_1().min_w_0().h_full().items_center().gap(px(8.)).when(narrow, |d| d.flex_none().w_full().h(text_px(46.))).child(tick).child(text.when(!ticked, |d| d.opacity(0.5))))
                        .child(div().flex().flex_wrap().flex_none().max_w_full().items_center().gap(px(2.)).when(!ticked, |d| d.opacity(0.5)).children(choices))
                        .into_any_element(),
                )
            })
            .collect()
    }
}
