//! 归纳: the face of 筛选 that reads the decisions made so far (`wisp_core::learn`). Who writes the papers taken
//! in, which of them write together, what their titles and abstracts say and where they appear, each set against
//! the papers judged irrelevant: every line is one such difference with its evidence, and leads to the waiting
//! papers it fits, by their titles (过标题), where they are decided together. The assistant can be asked to put
//! the differences into words: the screening goal written anew, and groups of words, each measured the same way
//! before it is shown. Nothing here decides a paper.

use crate::app::{Cmd, Library, ScreenMode, Workspace};
use crate::i18n::t;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use wisp_core::ai;
use wisp_core::learn::{self, Learned, Pool, Proposal, Refined, Rule, Signal};
use wisp_core::settings::Task;

/// The signals of one kind and one direction listed at most: the strongest that fit a waiting paper.
const SHOWN: usize = 6;

/// What 归纳 holds.
#[derive(Default)]
pub struct Learning {
    /// What the decisions tell, as last counted; none before the first count.
    pub learned: Option<Learned>,
    pub counting: bool,
    /// What the assistant made of it: the goal written anew, and its groups of words, each measured.
    pub refined: Option<Refined>,
    pub proposed: Vec<(Proposal, Signal)>,
    pub asking: bool,
    pub error: String,
    /// Bumped with every count and every question, so an answer to an earlier one is dropped.
    counted: u64,
    asked: u64,
}

/// Everything 归纳 does, as one command (`Cmd::Learn`).
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// Count again.
    Count,
    /// The waiting papers a counted signal fits, by their titles: its kind (a key of `learn::KINDS`) and its place there.
    Open(String, usize),
    /// The same for a group of words the assistant proposed.
    OpenProposed(usize),
    /// Ask the assistant to put the differences into words.
    Ask,
    /// The goal the assistant wrote becomes the library's screening goal.
    UseCriteria,
}

impl Library {
    /// The library's papers as the decisions sort them: what `learn` counts.
    pub(crate) fn pool(&self) -> Pool {
        Pool::of(self.papers.iter().chain(&self.inbox).cloned(), self.trash.iter().map(|entry| entry.paper.clone()))
    }
}

/// A signal's name on the chip of 过标题: what kind of thing narrows the rows, and which.
fn named(kind: &str, label: &str) -> String {
    format!("{} {label}", t(crate::i18n::label(&learn::KINDS, kind)))
}

impl Workspace {
    pub(crate) fn run_learn(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Do::Count => self.learn_count(cx),
            Do::Open(kind, at) => {
                let Some(signal) = self.lib.as_ref().and_then(|lib| lib.screen.learn.learned.as_ref()).and_then(|learned| learned.kind(&kind).get(at)) else { return };
                let only = crate::screen_titles::Do::Only(named(&kind, &signal.label), signal.waiting.clone());
                self.run(Cmd::Titles(only), window, cx);
            }
            Do::OpenProposed(at) => {
                let Some((_, signal)) = self.lib.as_ref().and_then(|lib| lib.screen.learn.proposed.get(at)) else { return };
                let only = crate::screen_titles::Do::Only(format!("{} {}", t("筛选词"), signal.label), signal.waiting.clone());
                self.run(Cmd::Titles(only), window, cx);
            }
            Do::Ask => self.learn_ask(cx),
            Do::UseCriteria => {
                let Some(goal) = self.lib.as_ref().and_then(|lib| lib.screen.learn.refined.as_ref()).map(|refined| refined.criteria.clone()).filter(|goal| !goal.is_empty()) else { return };
                let Some(lib) = self.lib.as_mut() else { return };
                // One step of the field's Undo; the goal is the library's, kept as the field's own typing is.
                lib.screen.criteria.update(cx, |input, cx| input.replace_range(0..input.text().len(), &goal, cx));
                lib.info.criteria = goal;
                if let Err(err) = wisp_core::libraries::save(&lib.info) { return self.fail(tf!("筛选目标没有保存：{err:#}", "Screening criteria not saved: {err:#}"), cx) }
                // The goal is new: what comes next is the assistant's run under it, on the queue.
                self.run(Cmd::ScreenMode(ScreenMode::Batch), window, cx);
                self.say(t("筛选目标已换成助手写的这一段。已有的建议标为「按旧目标」，可以让助手按新目标判断剩下的文献。"), cx);
            }
        }
        cx.notify();
    }

    /// Count what the decisions tell, off the main thread: a library's inbox can hold tens of thousands of abstracts.
    pub(crate) fn learn_count(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let pool = lib.pool();
        let learning = &mut lib.screen.learn;
        learning.counted += 1;
        learning.counting = true;
        let (round, library) = (learning.counted, lib.info.id.clone());
        let work = cx.background_executor().spawn(async move { learn::learn(&pool) });
        cx.spawn(async move |this, cx| {
            let learned = work.await;
            this.update(cx, |this, cx| {
                let Some(lib) = this.lib.as_mut().filter(|lib| lib.info.id == library && lib.screen.learn.counted == round) else { return };
                lib.screen.learn.counting = false;
                lib.screen.learn.learned = Some(learned);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Ask the assistant to put what was counted into words, and measure the groups of words it proposes.
    fn learn_ask(&mut self, cx: &mut Context<Self>) {
        let profile = self.settings.profile_for_or_default(Task::Chat);
        let Some(lib) = self.lib.as_mut() else { return };
        if lib.screen.learn.asking { return }
        lib.screen.learn.error.clear();
        // The key and the address are checked before anything is counted for the question.
        if let Err(err) = ai::plain_request(&profile, "s", "p") {
            lib.screen.learn.error = err;
            return cx.notify();
        }
        let (pool, topic, criteria, library) = (lib.pool(), lib.info.topic.clone(), lib.info.criteria.clone(), lib.info.id.clone());
        lib.screen.learn.asked += 1;
        lib.screen.learn.asking = true;
        let round = lib.screen.learn.asked;
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            let learned = learn::learn(&pool);
            let (system, prompt) = learn::refine_prompt(&topic, &criteria, &learn::digest(&learned, &pool));
            let reply = wisp_net::complete(ai::plain_request(&profile, &system, &prompt)?, profile.protocol)?;
            let refined = learn::parse_refined(&reply)?;
            // A group whose words are all of the commonest is no rule, and is left out.
            let kept: Vec<(Proposal, Rule)> = refined.rules.iter().filter_map(|proposal| Rule::words(&proposal.words).map(|rule| (proposal.clone(), rule))).collect();
            let measured = learn::measure(&kept.iter().map(|(proposal, rule)| (rule.clone(), proposal.words.join(" / "))).collect::<Vec<_>>(), &pool);
            Ok::<_, String>((refined, kept.into_iter().map(|(proposal, _)| proposal).zip(measured).collect::<Vec<_>>()))
        });
        cx.spawn(async move |this, cx| {
            let answer = work.await;
            this.update(cx, |this, cx| {
                let Some(lib) = this.lib.as_mut().filter(|lib| lib.info.id == library && lib.screen.learn.asked == round) else { return };
                let learning = &mut lib.screen.learn;
                learning.asking = false;
                match answer {
                    Ok((refined, proposed)) => (learning.refined, learning.proposed) = (Some(refined), proposed),
                    Err(err) => learning.error = err,
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// One difference between the papers taken in and the others: what it is, on how many papers of each side it
    /// was found, and the way to the waiting papers it fits.
    fn render_signal(&self, id: (&'static str, usize), signal: &Signal, why: &str, open: Cmd, cx: &mut Context<Self>) -> Div {
        let waiting = signal.waiting.len();
        let evidence = div().flex().flex_none().items_center().gap(px(6.)).child(ui::status_chip("included", &tf!("已纳入 {}", "Included {}", signal.included))).child(ui::status_chip("irrelevant", &tf!("不相关 {}", "Irrelevant {}", signal.rejected)));
        let label = div().flex().flex_col().flex_1().min_w_0().child(div().truncate().font_weight(FontWeight::MEDIUM).child(ui::one_line(&signal.label))).when(!why.is_empty(), |d| d.child(div().truncate().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(ui::one_line(why))));
        let go = if waiting == 0 {
            div().flex_none().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(t("待判断的文献里没有")).into_any_element()
        } else {
            ui::ghost_button(id, Some("list-todo"), Some(tf!("看待判断的 {waiting} 篇", "See {waiting} pending").into())).h(text_px(26.)).text_size(text_px(12.)).on_click(self.on(open, cx)).into_any_element()
        };
        div().flex().items_center().gap(px(12.)).min_h(text_px(40.)).py(px(6.)).border_b_1().border_color(Theme::line()).child(label).child(evidence).child(go)
    }

    pub fn render_screen_learn(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let lib = self.lib.as_ref().unwrap();
        let learning = &lib.screen.learn;
        let top = ui::column_head()
            .gap(px(12.))
            .child(div().flex_none().text_size(text_px(ui::HEAD_TITLE)).font_weight(FontWeight::SEMIBOLD).child(t("筛选")))
            .child(ui::hint("learn-hint", t("判断过一批之后，不必把剩下的一篇篇看完。这里把已纳入和不相关的文献放在一起比：谁写的、谁和谁一起写、题目和摘要里说什么、发在哪里。每一行是它们之间的一处差别和它的依据；点右边只看待判断里符合它的文献，一起纳入或标为不相关。不确定的文献不当作依据。")))
            .child(self.render_screen_modes(cx));
        let page = div().id("learn-page").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().px(px(16.)).pt(px(12.)).pb(px(24.)).gap(px(6.));
        let Some(learned) = learning.learned.as_ref() else {
            return div().flex().flex_col().size_full().child(top).child(page.child(div().flex().items_center().gap(px(8.)).text_size(text_px(12.)).text_color(Theme::text_secondary()).child(ui::spinner("learn-counting", 13., Theme::accent())).child(t("正在统计已判断的文献…")))).into_any_element();
        };
        if learned.included < learn::LEAST || learned.rejected < learn::LEAST {
            let hint = tf!("已纳入和不相关的文献各有 {} 篇以上，才看得出你是按什么在取舍。现在：已纳入 {} 篇，不相关 {} 篇。", "It takes at least {} included and as many irrelevant papers to see what you go by. Now: {} included, {} irrelevant.", learn::LEAST, learned.included, learned.rejected);
            let to_titles = ui::primary_button("learn-to-titles", t("过标题")).on_click(self.on(Cmd::ScreenMode(ScreenMode::Titles), cx));
            return div().flex().flex_col().size_full().child(top).child(div().flex().flex_col().flex_1().items_center().justify_center().gap(px(8.)).child(ui::empty_state("list-todo", t("先判断一些"), &hint).flex_none()).child(to_titles)).into_any_element();
        }

        // The line of what it rests on, with the two things to do: count again, and have the assistant read it.
        let again = if learning.counting { div().flex().flex_none().items_center().gap(px(6.)).text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(ui::spinner("learn-recount", 12., Theme::accent())).child(t("正在统计…")).into_any_element() } else { ui::ghost_button("learn-count", None, Some(t("重新统计").into())).on_click(self.on(Cmd::Learn(Do::Count), cx)).into_any_element() };
        let configured = !self.settings.profile_for_or_default(Task::Chat).key().is_empty();
        let ask = if learning.asking {
            div().flex().flex_none().items_center().gap(px(6.)).text_size(text_px(12.)).text_color(Theme::accent()).child(ui::spinner("learn-asking", 12., Theme::accent())).child(t("助手正在读统计结果…")).into_any_element()
        } else if !configured {
            self.screen_setup_button(cx).into_any_element()
        } else {
            ui::secondary_button("learn-ask", if learning.refined.is_some() { t("让助手重新归纳") } else { t("让助手归纳") }).tooltip(ui::tip(t("把下面的统计和两边的题目交给模型：重写筛选目标，并给出几组筛选词。给出的每组词都先按你的判断量过再显示。"))).on_click(self.on(Cmd::Learn(Do::Ask), cx)).into_any_element()
        };
        let tally = tf!("依据：已纳入 {} 篇，不相关 {} 篇。还有 {} 篇待判断。", "From {} included and {} irrelevant papers. {} still pending.", learned.included, learned.rejected, learned.waiting);
        let mut page = page.child(div().flex().items_center().flex_wrap().gap(px(8.)).min_h(px(28.)).child(div().flex_1().min_w(px(200.)).text_size(text_px(12.)).text_color(Theme::text_secondary()).child(tally)).child(again).child(ask));
        if !learning.error.is_empty() { page = page.child(ui::error_line(&learning.error)) }

        // What the assistant made of it comes first: the goal written anew, then its groups of words.
        if let Some(refined) = learning.refined.as_ref() {
            if !refined.criteria.is_empty() {
                let current = refined.criteria.trim() == lib.info.criteria.trim();
                let take = if current { div().flex_none().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(t("已是当前的筛选目标")).into_any_element() } else { ui::primary_button("learn-use-criteria", t("用作筛选目标")).on_click(self.on(Cmd::Learn(Do::UseCriteria), cx)).into_any_element() };
                page = page.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .mt(px(6.))
                        .px(px(12.))
                        .py(px(10.))
                        .rounded(px(10.))
                        .border_1()
                        .border_color(Theme::line())
                        .bg(Theme::bg_sunken())
                        .child(div().flex().items_center().gap(px(8.)).child(ui::icon("sparkle", 14., Theme::accent())).child(div().flex_1().text_size(text_px(12.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text_secondary()).child(t("筛选目标可以这样写"))).child(take))
                        .child(self.selectable("learn-criteria", refined.criteria.clone(), cx).text_size(text_px(13.)).line_height(text_px(21.)))
                        .when(!refined.why.is_empty(), |d| d.child(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(refined.why.clone()))),
                );
            }
            if !learning.proposed.is_empty() { page = page.child(ui::caption(t("助手给的筛选词")).pt(px(12.))) }
            for (at, (proposal, signal)) in learning.proposed.iter().enumerate() {
                page = page.child(self.render_signal(("learn-proposed", at), signal, &proposal.why, Cmd::Learn(Do::OpenProposed(at)), cx));
            }
        }

        // What was counted: by kind, the differences that fit a waiting paper, those for taking in first.
        let mut any = false;
        for (kind, name) in learn::KINDS {
            let rows: Vec<(usize, &Signal)> = [true, false].into_iter().flat_map(|keeps| learned.kind(kind).iter().enumerate().filter(move |(_, signal)| signal.keeps() == keeps && !signal.waiting.is_empty()).take(SHOWN)).collect();
            if rows.is_empty() { continue }
            any = true;
            page = page.child(ui::caption(t(name)).pt(px(12.)));
            for (at, signal) in rows {
                page = page.child(self.render_signal((kind, at), signal, "", Cmd::Learn(Do::Open(kind.to_string(), at)), cx));
            }
        }
        if !any { page = page.child(div().py(px(10.)).text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(t("统计出的差别，在待判断的文献里都没有对应的。可以让助手归纳，或者换一条检索式。"))) }
        div().flex().flex_col().size_full().child(top).child(page).into_any_element()
    }
}
