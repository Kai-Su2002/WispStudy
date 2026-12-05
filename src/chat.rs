//! 提问: the conversation with the library (the current list) or with the
//! selected paper. The answer cites labels like [P3 p.5]; what it cites
//! is one line under it that unfolds into a row for each, which opens the
//! paper, or its PDF at that page. Between the pieces of an
//! answer stand the tools the assistant called to find it, folded into one
//! line once they are done. Under the conversation is the box the next
//! question is written in, with its pictures; over it, while a slash
//! command is being typed, the commands that match. The history lists the
//! library's past conversations in place of the one in hand.

use crate::i18n::t;
use crate::app::{Chat, ChatImage, ChatItem, Cmd, Consent, MenuKind, Place, ScopeDo, Talk, Workspace};
use crate::input::TextInput;
use crate::mascot::Activity;
use crate::offer::{choice_row, choices};
use crate::reflect::Then;
use crate::settings::SettingsPage;
use crate::theme::{self, Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::rc::Rc;
use wisp_core::{ai, time};

/// The papers the first question is kept to that are named over the question box; the rest are counted.
const PINNED_SHOWN: usize = 8;

/// Where the selection in an answer was drawn, in terms that scrolling
/// leaves alone: its ends from the answer's top left (`start` the top left
/// of its first character, `end` the top left of where it ends, on a line
/// `line` high), the answer's top left in the scrolled content, and the
/// size of the visible conversation. The bar beside the selection is placed
/// from it with the scroll offset of the moment it is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub(crate) start: Point<Pixels>,
    pub(crate) end: Point<Pixels>,
    pub(crate) line: Pixels,
    pub(crate) answer: Point<Pixels>,
    pub(crate) view: Size<Pixels>,
}

impl Spot {
    /// Where the bar goes from the answer's top left, scrolled by `offset`;
    /// none while none of the selection is in view.
    pub(crate) fn bar_at(&self, offset: Point<Pixels>, bar: Size<Pixels>) -> Option<Point<Pixels>> {
        let shift = self.answer + offset;
        let (start, end) = (self.start + shift, self.end + shift);
        let (x, y) = beside_selection((self.view.width.into(), self.view.height.into()), (start.x.into(), start.y.into()), (end.x.into(), end.y.into()), self.line.into(), (bar.width.into(), bar.height.into()))?;
        Some(point(px(x), px(y)) - shift)
    }
}

/// Where the bar of actions on a selection goes in the visible part of a
/// conversation (`view` wide and high, its top left at 0, 0), for a
/// selection whose first character has its top left at `start` and which
/// ends at `end` on a line `line` high, and a bar `bar` in size. Under the
/// line it ends on, where the eye is when the pointer is let go; else, when
/// that is too near the bottom, over its first line; and where the selection
/// fills the view, at the view's foot. Never outside the view; none while
/// none of the selection is in it.
pub fn beside_selection(view: (f32, f32), start: (f32, f32), end: (f32, f32), line: f32, bar: (f32, f32)) -> Option<(f32, f32)> {
    const GAP: f32 = 6.;
    const EDGE: f32 = 6.;
    let ((width, height), (bar_width, bar_height)) = (view, bar);
    let bottom = end.1 + line;
    if bottom <= 0. || start.1 >= height { return None }
    let left = |x: f32| (x - 4.).min(width - bar_width - EDGE).max(EDGE);
    if bottom + GAP + bar_height <= height - EDGE { return Some((left(end.0), bottom + GAP)) }
    if start.1 - GAP - bar_height >= EDGE { return Some((left(start.0), start.1 - GAP - bar_height)) }
    Some((left(end.0.min(start.0)), (height - EDGE - bar_height).max(EDGE)))
}

/// A paper's row of the scope panel on its way into the conversation: what
/// is held, and the card drawn under the pointer meanwhile.
#[derive(Clone)]
pub struct PaperDrag {
    pub id: String,
    title: String,
    /// Where in its row the pointer took hold of it.
    held: Point<Pixels>,
}

impl Render for PaperDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // What is dragged is drawn from the row's corner, and the row is as wide as the panel: the card is moved to the pointer.
        div().pl((self.held.x - px(16.)).max(px(0.))).pt((self.held.y - px(12.)).max(px(0.))).child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .w(px(280.))
                .h(text_px(30.))
                .px(px(10.))
                .rounded(px(8.))
                .border_1()
                .border_color(Theme::accent())
                .bg(Theme::bg_body())
                .shadow(theme::shadow_panel())
                .font(theme::ui_font())
                .text_size(text_px(12.))
                .text_color(Theme::text())
                .child(ui::icon("file-text", 13., Theme::accent()))
                .child(div().w(px(238.)).truncate().child(self.title.clone())),
        )
    }
}

/// The dialog for a claim and its source; nothing is written until it is saved.
pub struct EvidenceForm {
    /// The row being changed; empty for a new one.
    pub id: String,
    /// The section the claim stands in, by name; empty for a claim on its own.
    pub section: String,
    pub claim: Entity<TextInput>,
    pub paper_query: Entity<TextInput>,
    pub paper_id: String,
    pub page: Entity<TextInput>,
    pub quote: Entity<TextInput>,
    pub note: Entity<TextInput>,
    pub source: String,
}

fn evidence_source_name(source: &wisp_core::review::EvidenceSource) -> &'static str {
    use wisp_core::review::EvidenceSource::*;
    match source { Unknown => "未说明", Record => "题录", Abstract => "摘要", FullText => "全文" }
}

/// The person's judgments of a source, in the order their buttons stand.
const JUDGMENTS: [(wisp_core::review::EvidenceJudgment, &str); 4] = {
    use wisp_core::review::EvidenceJudgment::*;
    [(Supports, "支持"), (Partial, "部分支持"), (Contradicts, "不支持"), (Insufficient, "无法判断")]
};

/// What looking a quotation up in its paper came to: the icon, the words and the colour that say so.
pub(crate) fn quote_verdict(check: Option<&ai::Quoted>) -> Option<(&'static str, String, Hsla)> {
    Some(match check? {
        ai::Quoted::Found => ("check", t("原文一致").to_string(), Theme::success()),
        ai::Quoted::Elsewhere(at) => ("info", tf!("原文在 p.{at}", "Quote found on p.{at}"), Theme::warning()),
        ai::Quoted::Begins(_, share) => ("info", tf!("只对上开头的 {:.0}%", "Only the first {:.0}% matches", share * 100.), Theme::warning()),
        ai::Quoted::Missing => ("x", t("原文里没有这句").to_string(), Theme::danger()),
        ai::Quoted::NoText => ("info", t("没有全文可核对").to_string(), Theme::text_tertiary()),
    })
}

/// The steps of a review in order, as the line over its conversation names them.
const REVIEW_STEPS: [&str; 4] = ["写作要求", "初步框架", "大纲", "分节写作"];

/// The button that takes an answer for the step in hand: the same words under the conversation, under an earlier answer, and in what the model is told.
fn review_take(step: usize) -> &'static str {
    match step {
        1 => "采用为写作要求",
        2 => "采用为初步框架",
        3 => "采用为大纲",
        _ => "保存正文",
    }
}

/// The answer the conversation ends with, whole (the pieces between its tool calls included, as its copy button gives it),
/// when the step in hand could take it: it came after the review's last step (`mark`, the messages there were then)
/// and the record does not hold it already. A conversation opened again has no mark, and is told by what the record holds.
pub(crate) fn review_offer(messages: &[ChatItem], mark: usize, review: &wisp_core::review::Review) -> Option<String> {
    let Some(ChatItem::Answer(last)) = messages.last() else { return None };
    // A text of the record that waits to be confirmed comes first; a review marked complete takes nothing more by itself.
    if match review.step() { 1 => !review.requirements.is_empty(), 2 => !review.framework.is_empty(), 3 => !review.outline.is_empty(), _ => review.completed } { return None }
    // Nothing said since the last step. (A mark past the end is not this conversation's.)
    if last.trim().is_empty() || mark == messages.len() { return None }
    let from = messages.iter().rposition(|item| matches!(item, ChatItem::User { .. })).map_or(0, |at| at + 1);
    let whole = messages[from..].iter().filter_map(|item| if let ChatItem::Answer(text) = item { Some(text.as_str()) } else { None }).collect::<Vec<_>>().join("\n\n");
    (!review_holds(review, &whole)).then_some(whole)
}

/// The record holds this answer already: taken whole for a step, or saved as a section (whose text is the answer under its heading).
fn review_holds(review: &wisp_core::review::Review, whole: &str) -> bool {
    let same = |kept: &str| !kept.trim().is_empty() && kept.trim() == whole.trim();
    same(&review.requirements) || same(&review.framework) || same(&review.outline) || same(&review.checks) || review.sections.iter().any(|section| !section.body.trim().is_empty() && whole.contains(section.body.trim()))
}

/// What a question of a review's conversation tells the model about the record: where it stands and what was agreed.
pub(crate) fn review_note(review: &wisp_core::review::Review) -> String {
    let step = review.step();
    // What the person's click keeps is the model's last answer as it stands, so the answer has to be the whole text each time, and the model has to know which button it is.
    let take = format!("每次回答（用户要调整时也一样）都给出完整的一份，不要只答改动的那一处，前后不加与它无关的话：用户点对话末尾的「{}」时，记下并确认的是你最近这条回答的全文。只有那个按钮算确认；用户在对话里说同意时，把还标着建议或待定的内容定下来，给出定稿，并请用户点它。", t(review_take(step)));
    let stage = match step {
        1 => format!("写作要求尚未确认。先整理要求：用户已定的照记，没有给出的提出建议并标明是建议。{take}不要写大纲或正文。"),
        2 => format!("写作要求已确认，初步框架尚未确认。这一步先读已有综述：找出这个主题已发表的综述（文献库里的，和 search_online 能查到的），逐篇比较它们问的核心问题、实际的章节结构、长处和盲点，标明各读到全文、摘要还是仅有题录；再综合出初步框架，写明每章要回答的问题和暂定答案。不要照搬某一篇的目录，也不要凭记忆补一份；找不到相关综述时照实说明，用户可以在界面跳过这一步。{take}用户要改已确认的写作要求时，请他在「查看记录」里修改并重新确认。等待用户在界面确认，不要定大纲或写正文。"),
        3 if !review.framework.is_empty() => format!("初步框架已由用户确认，大纲尚未确认。初步框架来自已有综述，还没有被证据检验：按它的每一章去读文献库里的原始研究，对照着重建大纲，逐章说明是保留、改写、合并、拆分、删去还是新增，以及是哪些文献让你这样改；文献库的证据撑不住的地方和已有综述没讲到的地方各单独列出。可检索、提出和调整大纲。{take}等待用户在界面确认，不要写正文。"),
        3 => format!("用户选择不参照已有综述，大纲尚未确认。可检索、提出和调整大纲。{take}等待用户在界面确认，不要写正文。"),
        _ => format!("要求和大纲已由用户确认。围绕大纲补充证据、按节写作或检查；每次只写用户要的那一节，以「## 节名」开头，不加寒暄：用户点「{}」时，保存的是你最近这条回答的全文。如用户要改变要求或大纲，请提示在「查看记录」里修改并重新确认。", t(review_take(step))),
    };
    let mut note = format!("[当前综述记录]\n{stage}");
    if !review.requirements.is_empty() { note.push_str(&format!("\n写作要求：\n{}", review.requirements)) }
    // The framework is what the outline is built against; once the outline stands, it is the outline that steers.
    if !review.framework.is_empty() && review.step() <= 3 { note.push_str(&format!("\n\n初步框架（来自已有综述）：\n{}", review.framework)) }
    if !review.outline.is_empty() { note.push_str(&format!("\n\n大纲：\n{}", review.outline)) }
    if !review.evidence.is_empty() { note.push_str(&format!("\n\n证据笔记：\n{}", review.evidence)) }
    if !review.sections.is_empty() { note.push_str(&format!("\n\n已保存的章节：{}", review.sections.iter().map(|section| section.name.as_str()).collect::<Vec<_>>().join("、"))) }
    note
}

/// What 核对全文 on the review's card asks: the saved sections, checked claim by claim.
pub(crate) const VERIFY_SECTIONS: &str = "/verify 已保存的各节正文";

/// Whether a question is that request, in either language of the window.
pub(crate) fn verifies_sections(question: &str) -> bool {
    let question = question.trim();
    question == VERIFY_SECTIONS || question == t(VERIFY_SECTIONS)
}

/// The saved sections in full, for the one question that checks them. What is saved is the record's, and need not be
/// what the conversation last said: a section may have been changed in the record, kept from a selection, or written
/// in a conversation taken up again; and without it the model looks for a manuscript on the writing page.
pub(crate) fn review_sections(review: &wisp_core::review::Review) -> String {
    let sections: Vec<String> = review.sections.iter().filter(|section| !section.body.trim().is_empty()).map(|section| format!("## {}\n{}", section.name, section.body.trim())).collect();
    format!("[已保存的各节正文]\n要核对的就是下面这 {} 节，原样取自综述记录。它们不在写作页的稿件里，不用去找稿件，也不要改成核对上一个回答。按节核对，每节先写节名。\n\n{}", sections.len(), sections.join("\n\n"))
}

/// A text to keep as a section: its name from a heading on its first line, else numbered, and the text under it.
fn section_of(text: &str, review: &wisp_core::review::Review) -> (String, String) {
    let trimmed = text.trim();
    let (heading, body) = match trimmed.split_once('\n') {
        Some((line, rest)) if line.starts_with('#') && !rest.trim().is_empty() => (line.trim_start_matches('#').trim().chars().take(60).collect::<String>(), rest.trim().to_string()),
        _ => (String::new(), trimmed.to_string()),
    };
    // Kept again under a name already there, it is another section: nothing is overwritten by a click.
    let base = if heading.is_empty() { tf!("正文 {}", "Section {}", review.sections.len() + 1) } else { heading };
    let mut name = base.clone();
    let mut number = 2;
    while review.sections.iter().any(|section| section.name == name) {
        name = format!("{base} ({number})");
        number += 1;
    }
    (name, body)
}

/// How much wider than the reading width a conversation's column grows in a wide place, at most, and what share of the
/// place it then takes. Between the two a wider window gives longer lines, up to where a line is still read in one go.
const COLUMN_GROWTH: f32 = 1.5;
const COLUMN_SHARE: f32 = 0.75;

/// The reading width of 设置 › 外观 (the manuscript's) at the interface's text size: a larger text keeps as many
/// characters to a line instead of fewer.
fn reading_width() -> f32 {
    f32::from(theme::manuscript_width()) * f32::from(text_px(1.))
}

/// How wide what was said is drawn in a conversation `place` wide, for a reading width of `base`: the reading width,
/// growing with a wider place to `COLUMN_SHARE` of it, at most `COLUMN_GROWTH` times the reading width. 铺满 is a reading
/// width wider than any place, so its column is the place.
fn column_width(place: f32, base: f32) -> f32 {
    (place * COLUMN_SHARE).clamp(base, base * COLUMN_GROWTH)
}

/// What the assistant's page shows before anything is said (the box of the first question, 最近对话, 历史) keeps to one
/// column of the reading width (`reading_width`), centred in a page wider than that. A maximum, not a width: in a
/// narrow place the column is the place.
/// The column is a row's child with the reading width as its basis, shrinking where there is less room, never a
/// percentage: a wrapping text field under widths that are all percentages is measured too narrow.
/// `inset` is the content's own padding at each side, outside the column: the box's card and the answers then share their edges.
pub(crate) fn reading_column(content: Div, inset: f32) -> Div {
    // A basis of the column's width that shrinks in a narrow place: one of 0 (`flex_1`) would have its text measured at no width, and the row as tall as that.
    let width = px(reading_width() + 2. * inset);
    div().flex().flex_none().justify_center().child(content.flex_shrink().flex_basis(width).min_w_0().max_w(width))
}

/// The padding at each side of a conversation's scroll and of its box that keeps what was said to its column
/// (`column_width`), centred in a wider place; 16px in a narrower one, so the column is a maximum, not a width. It is
/// worked out from the conversation's width as last drawn (`Chat::drawn_width`, `chat_measured`): a column grown from a
/// row of its own would have the text of the answers measured at another width than it is drawn at, and the scroll
/// would run past the end. Before the first frame there is no width yet, and the padding is the narrow one.
pub(crate) fn reading_pad(width: f32) -> f32 {
    ((width - column_width(width, reading_width())) / 2.).max(16.)
}

// The conversation's scrollbar stands in its padding, beside what was said and never over it.
const _: () = assert!(crate::scrollbar::STRIP <= 16.);

/// A file that goes, or went, with a question (a Word file, or a PowerPoint file as the reference for slides): its name, quiet.
/// The line a search found in a conversation, under its row in a list of conversations: the words about the ones
/// looked for on one line, those lit as a search's are (`library_find`).
pub(crate) fn said_line(said: &wisp_core::talks::SaidAt) -> Div {
    let lit = HighlightStyle { background_color: Some(Theme::found()), color: Some(Theme::text()), ..Default::default() };
    div().min_w_0().truncate().text_size(text_px(12.)).text_color(Theme::text_secondary()).child(StyledText::new(said.excerpt.clone()).with_highlights(said.marks.iter().map(|mark| (mark.clone(), lit))))
}

pub(crate) fn document_chip(path: &str) -> Div {
    let name = std::path::Path::new(path).file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_else(|| path.to_string());
    let icon = if crate::comments::is_deck(std::path::Path::new(path)) { "presentation" } else { "file-text" };
    div().flex().flex_none().items_center().gap(px(6.)).max_w(px(280.)).h(text_px(26.)).pl(px(8.)).pr(px(8.)).rounded(px(8.)).border_1().border_color(Theme::line()).bg(Theme::bg_body()).text_size(text_px(12.)).text_color(Theme::text_secondary()).child(ui::icon(icon, 13., Theme::text_tertiary())).child(div().min_w_0().truncate().child(ui::one_line(&name)))
}

/// A picture of a conversation, cropped to a square and clickable to view full size.
fn thumbnail(id: SharedString, picture: &ChatImage, size: f32, this: &Workspace, cx: &mut Context<Workspace>) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(size))
        .flex_none()
        .rounded(px(10.))
        .border_1()
        .border_color(Theme::line())
        .overflow_hidden()
        .cursor_pointer()
        .hover(|s| s.opacity(0.9))
        .tooltip(ui::tip(t("点击查看大图")))
        .on_click(this.on(Cmd::PreviewImage(picture.image.clone()), cx))
        .child(img(picture.image.clone()).size_full().object_fit(ObjectFit::Cover))
}

/// A picture a tool's run drew, shown whole in a box of its own under the call, and clickable to view full size.
fn figure(id: SharedString, picture: &ChatImage, this: &Workspace, cx: &mut Context<Workspace>) -> Stateful<Div> {
    div()
        .id(id)
        .w(px(360.))
        .h(px(240.))
        .flex_none()
        .p(px(6.))
        .rounded(px(10.))
        .border_1()
        .border_color(Theme::line())
        .bg(Theme::bg_body())
        .overflow_hidden()
        .cursor_pointer()
        .hover(|s| s.border_color(Theme::text_tertiary()))
        .tooltip(ui::tip(t("点击查看大图")))
        .on_click(this.on(Cmd::PreviewImage(picture.image.clone()), cx))
        .child(img(picture.image.clone()).size_full().object_fit(ObjectFit::Contain))
}

/// How long an answer has been awaited: `8s`, `1m 05s`.
/// What the assistant of a conversation is doing, in words where the conversation does not say so itself, and for how
/// long: what the face on the box shows (`face_on_box`). One answer for the whole conversation, however many calls are
/// running in it.
fn working(chat: &Chat) -> (Activity, Option<&'static str>, Option<String>) {
    if chat.compacting { return (Activity::Compacting, Some(t("对话太长，正在把较早的部分压缩成摘要…")), None) }
    // It asked and waits: the card in the conversation says for what.
    if chat.pending.is_some() { return (Activity::WaitingUser, None, None) }
    if !chat.busy { return (Activity::Idle, None, None) }
    let time = Some(elapsed(chat));
    // The calls still running at the end of the conversation; the first of them is what the face is seen doing.
    let running = chat.messages.iter().rev().map_while(|item| match item { ChatItem::Tool { call, result, .. } => Some((call, result)), _ => None }).filter(|(_, result)| result.is_none()).last();
    match (chat.messages.last(), running) {
        (_, Some((call, _))) => (Activity::from_tool_call(call), None, time),
        // The last piece, still without text: the model is reading or thinking.
        (Some(ChatItem::Answer(text)), _) if text.is_empty() => if chat.steps > 1 { (Activity::Reading, Some(t("正在整理查到的内容…")), time) } else { (Activity::Thinking, Some(t("正在阅读文献并思考…")), time) },
        // Text has arrived and more is on its way (a tool call being written, the next piece).
        _ => (Activity::Writing, None, time),
    }
}

impl Workspace {
    /// The researcher's face, standing on the box the person writes in: the strip over the box is where it lives.
    /// While the assistant works it says beside itself what it is doing and for how long. Before the first question
    /// and between two the strip is its own (`mascot::idler`): it rolls along the box and back, jumps, walks, sleeps,
    /// and says a line that looks back and names what could come next (`reflect.rs`), unless the person is writing
    /// (`writing`). On the box and not at the end of the conversation, because the end of the conversation moves: with
    /// every run of calls that folds into a line and every piece of text, a face there went down the page and came
    /// back. The strip is always as tall, so nothing moves when work begins or ends.
    fn face_on_box(&self, talk: Talk, chat: &Chat, writing: bool, cx: &mut Context<Self>) -> Div {
        let side = talk.side();
        let (activity, words, time) = working(chat);
        // The strip is the face's height less the gap that follows it, and the face hangs from its lower edge by that gap:
        // its feet are on the box's border. Past the box's round corner at the left.
        let strip = div().absolute().left(px(14.)).right_0().bottom(px(-5.)).h(px(27.)).flex().items_center().gap(px(8.)).text_color(Theme::text_tertiary());
        if activity != Activity::Idle {
            // At work too a double click has a game to pass the time with (`play.rs`).
            let home = div().id(SharedString::from(format!("pet-working-{side}"))).absolute().left_0().top_0().w(px(36.)).h(px(27.)).on_click(self.face_clicks(None, cx)).tooltip(ui::tip(t("双击，玩个小游戏")));
            return div().relative().flex_none().h(px(22.)).child(
                strip
                    .child(crate::mascot::inline_large(format!("working-{side}"), activity))
                    .children(words.map(|words| div().min_w_0().truncate().child(words)))
                    .children(time.map(|time| div().flex_none().text_size(text_px(12.)).child(time)))
                    .child(home),
            );
        }
        let lines = if writing { vec![] } else { self.pet_lines(talk, chat) };
        // What a click on each line does, made here: the line itself is built when its tick is drawn.
        let clicks: Vec<Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>> = lines
            .iter()
            .map(|line| line.then.clone().map(|then| Rc::new(self.on(match then { Then::Ask(question) => Cmd::Suggest(talk, question), Then::Go(page) => Cmd::SetPage(page) }, cx)) as Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>))
            .collect();
        let (count, speaks, turn) = (lines.len(), chat.pet.speaks(), chat.pet.turn);
        let says = move |on: bool| {
            let n = speaks(on, count)?;
            let line = &lines[n];
            // In the library's soft colour, beside the face that is filled with the strong one: the line is its own.
            let said = div().id(SharedString::from(format!("pet-line-{side}"))).flex().items_center().min_w_0().h(px(22.)).px(px(9.)).rounded(px(8.)).bg(Theme::accent_soft()).text_size(text_px(12.)).text_color(Theme::text_secondary()).child(div().min_w_0().truncate().child(line.text.clone()));
            // Resting on a line that asks shows what a click will ask; on any other, the line whole, which a narrow column cuts short.
            let about = match &line.then { Some(Then::Ask(question)) => tf!("点一下，问助手：{question}", "Click to ask: {question}"), _ => line.text.clone() };
            let said = said.tooltip(ui::tip(about));
            let said = match &clicks[n] {
                Some(click) => {
                    let click = click.clone();
                    said.cursor_pointer().hover(|s| s.text_color(Theme::text())).on_click(move |event, window, cx| click(event, window, cx))
                }
                None => said,
            };
            Some(ui::fade_in(SharedString::from(format!("pet-said-{side}-{turn}-{n}")), div().flex().min_w_0().child(said)).into_any_element())
        };
        // The face's own place answers a click, wherever on the box it is just then: its next line; and a double click, a game.
        let home = div().id(SharedString::from(format!("pet-{side}"))).absolute().left_0().top_0().w(px(36.)).h(px(27.)).cursor_pointer();
        let home = if count > 0 { home.on_click(self.face_clicks(Some(talk), cx)).tooltip(ui::tip(t("点一下，听它说下一句；双击，玩个小游戏"))) } else { home.on_click(self.face_clicks(None, cx)).tooltip(ui::tip(t("双击，玩个小游戏"))) };
        div().relative().flex_none().h(px(22.)).child(strip.child(crate::mascot::idler(format!("working-{side}-{turn}"), 3., chat.pet.calls(count), says)).child(home))
    }

    /// A click on the researcher: its next line, where it has one to say (`talk`); a double click, the menu of games (`play.rs`).
    fn face_clicks(&self, talk: Option<Talk>, cx: &mut Context<Self>) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, event: &ClickEvent, window, cx| {
            if event.click_count() >= 2 {
                this.open_menu(MenuKind::Games, event.position(), cx);
            } else if let Some(talk) = talk {
                this.run(Cmd::Pet(talk), window, cx);
            }
        })
    }

    /// What the researcher on a conversation's box has to say while nothing is asked of it (`reflect.rs`); nothing with
    /// 设置 › 外观 › 小人说话 off.
    fn pet_lines(&self, talk: Talk, chat: &Chat) -> Vec<crate::reflect::Line> {
        use crate::reflect;
        let Some(lib) = self.lib.as_ref().filter(|_| self.settings.pet_talk) else { return vec![] };
        let just = chat.pet.just;
        match talk {
            Talk::Library => reflect::of_library(&lib.facts, just, lib.info.draft),
            Talk::Paper => {
                let papers = lib.talk_papers();
                papers.first().and_then(|id| lib.paper(id)).map_or(vec![], |paper| reflect::of_paper(paper, papers.len(), just))
            }
            Talk::Write => lib.writing.current().map_or(vec![], |manuscript| reflect::of_manuscript(crate::i18n::manuscript_title(manuscript), manuscript.sections.len(), manuscript.sections.iter().filter(|section| section.body.trim().is_empty()).count(), just)),
        }
    }

    /// A click on the researcher: it says its next line now.
    pub(crate) fn poke_pet(&mut self, talk: Talk) {
        let lines = self.lib.as_ref().map_or(0, |lib| self.pet_lines(talk, lib.chat(talk)).len());
        if let Some(lib) = self.lib.as_mut() { chat_of!(lib, talk).pet.poke(lines) }
    }
}

/// Whether a text's key (`Workspace::selectable`) is of the message `at` of a conversation on `side`: `<name>-<side>-<at>`,
/// with or without more after it (`asked-quote-text-write-3-0`).
fn keyed_by(key: &str, side: &str, at: usize) -> bool {
    let needle = format!("-{side}-{at}");
    key.match_indices(&needle).any(|(found, _)| key[found + needle.len()..].is_empty() || key[found + needle.len()..].starts_with('-'))
}

/// A line of the conversation that says the assistant is at work, for the window without the animation: a turning
/// mark, in words what it is doing, and for how long.
fn working_line(side: &str, activity: Activity, words: Option<&'static str>, time: Option<String>) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .min_h(text_px(22.))
        .text_color(Theme::text_tertiary())
        .child(crate::mascot::inline_large(format!("working-{side}"), activity))
        .children(words)
        .children(time.map(|time| div().text_size(text_px(12.)).child(time)))
        .into_any_element()
}

fn elapsed(chat: &Chat) -> String {
    let seconds = chat.started.map_or(0, |at| at.elapsed().as_secs());
    if seconds < 60 { format!("{seconds}s") } else { format!("{}m {:02}s", seconds / 60, seconds % 60) }
}

/// The tools of a run of calls in a few words: 「检索全文 ×2 · 阅读全文」.
/// What a question used at DeepSeek, as one line: the tokens of its requests (how many were read from the cache and
/// how many were not), those of the answer, about what that cost, and what the account still holds once that is known.
fn render_spent(side: &str, spent: &crate::app::Spent) -> AnyElement {
    use wisp_core::usage::{count, money};
    let used = &spent.usage;
    let (input, hit, miss, output, requests) = (count(used.input), count(used.cached.unwrap_or(0)), count(used.missed()), count(used.output), spent.requests);
    let mut line = if used.cached.is_some() { tf!("输入 {input}（缓存命中 {hit} · 未命中 {miss}）· 输出 {output}", "Input {input} (cache hit {hit} · miss {miss}) · Output {output}") } else { tf!("输入 {input} · 输出 {output}", "Input {input} · Output {output}") };
    if requests > 1 { line = tf!("{requests} 次请求 · {line}", "{requests} requests · {line}") }
    if let Some(cost) = spent.cost.map(money) { line.push_str(&tf!(" · 约 {cost}", " · about {cost}")) }
    if let Some(balance) = &spent.balance {
        let held = balance.text();
        line.push_str(&if balance.available { tf!(" · 余额 {held}", " · Balance {held}") } else { tf!(" · 余额 {held}（不足）", " · Balance {held} (insufficient)") });
    }
    div()
        .id(SharedString::from(format!("spent-{side}")))
        .text_size(text_px(12.))
        .text_color(Theme::text_tertiary())
        .child(format!("DeepSeek · {line}"))
        .tooltip(ui::tip(t("这次提问的 token 用量，由 DeepSeek 返回。费用按它公布的价格估算（高峰时段全价，其余半价，未计节假日），以账单为准；余额来自它的余额接口。")))
        .into_any_element()
}

/// How many tokens the model of a conversation takes in, and from how many on the conversation is compacted (`wisp_core::compact`).
#[derive(Clone, Copy)]
pub(crate) struct Room {
    pub window: usize,
    pub limit: usize,
    /// Where the window is from: the service's own word, the person's, or neither (by the model's name).
    pub told: bool,
    pub set: bool,
}

/// The parts of what a request holds as the ring's card names them, each with its shade of the accent.
fn held_parts(held: &wisp_core::usage::Held) -> [(&'static str, usize, Hsla); 4] {
    let accent = Theme::accent();
    [("说明与文献", held.given, accent), ("工具", held.tools, accent.opacity(0.6)), ("对话", held.conversation, accent.opacity(0.35)), ("回答", held.answer, Theme::text_tertiary())]
}

/// The colour of how full the window is: quiet until the conversation nears the point it is compacted at.
fn held_colour(total: usize, room: Room) -> Hsla {
    if total >= room.limit { Theme::danger() } else if total * 4 >= room.limit * 3 { Theme::warning() } else { Theme::text_tertiary() }
}

/// A ring of `size` filled to `share` of its round from the top, clockwise, on a ring of the line's colour.
fn ring(size: f32, share: f32, colour: Hsla) -> impl IntoElement {
    let ground = Theme::line_strong();
    canvas(|_, _, _| (), move |bounds, _, window, _| {
        let width = 2.;
        let r = (size - width) / 2.;
        let c = bounds.center();
        let at = |turn: f32| {
            let angle = turn * std::f32::consts::TAU;
            point(c.x + px(r * angle.sin()), c.y - px(r * angle.cos()))
        };
        let arc = |from: f32, to: f32, colour: Hsla, window: &mut Window| {
            let mut path = PathBuilder::stroke(px(width));
            path.move_to(at(from));
            path.arc_to(point(px(r), px(r)), px(0.), to - from > 0.5, true, at(to));
            if let Ok(path) = path.build() { window.paint_path(path, colour) }
        };
        // A whole round is two halves: an arc to where it began is no arc.
        arc(0., 0.5, ground, window);
        arc(0.5, 1., ground, window);
        let share = share.clamp(0., 1.);
        if share >= 0.999 {
            arc(0., 0.5, colour, window);
            arc(0.5, 1., colour, window);
        } else if share > 0.005 {
            arc(0., share.max(0.02), colour, window);
        }
    })
    .size(px(size))
}

/// The ring beside the model under a conversation's box: how near the conversation is to being compacted, as its last
/// request held it with the answer it got (`Chat::held`): full, it is. Its card says it by part, how much the model takes
/// in and what the conversation's requests have used; a click opens the choice of the window (`MenuKind::ChatContext`).
fn render_held(side: &str, chat: &Chat, room: Room, open: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> AnyElement {
    let total = chat.held.as_ref().map_or(0, |held| held.total());
    let share = total as f32 / room.limit.max(1) as f32;
    let colour = held_colour(total, room);
    let card = HeldCard { held: chat.held, used: chat.used, requests: chat.requests, room };
    div()
        .id(SharedString::from(format!("chat-held-{side}")))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(text_px(18.))
        .rounded(px(4.))
        .cursor_pointer()
        .hover(|s| s.bg(Theme::hover()))
        .on_click(open)
        .child(ring(12., share, colour))
        .tooltip(move |_, cx| cx.new(|_| card).into())
        .into_any_element()
}

/// The card of the ring beside the model: how near it is to being compacted, the parts of the last request, and the conversation's use.
#[derive(Clone, Copy)]
struct HeldCard {
    held: Option<wisp_core::usage::Held>,
    used: wisp_core::usage::Usage,
    requests: usize,
    room: Room,
}

impl HeldCard {
    fn draw(&self) -> Div {
        use wisp_core::usage::count;
        let room = self.room;
        let (window, limit) = (count(room.window), count(room.limit));
        let card = div().w(px(260.)).flex().flex_col().gap(px(6.)).px(px(10.)).py(px(8.)).rounded(px(6.)).border_1().border_color(Theme::line()).bg(Theme::bg_body()).text_size(text_px(12.)).text_color(Theme::text_secondary());
        let Some(held) = self.held else {
            return card.child(div().text_color(Theme::text()).child(tf!("上下文窗口 {window}", "Context window {window}"))).child(div().text_color(Theme::text_tertiary()).child(t("发出下一个问题后，这里显示它占用了多少。"))).child(div().text_color(Theme::text_tertiary()).child(t("点击圆环可以改上下文长度。")));
        };
        let total = held.total();
        let percent = (total as f32 * 100. / room.limit.max(1) as f32).round() as usize;
        let shown = count(total);
        let parts = held_parts(&held);
        // The bar: each part its share of what the conversation may hold before it is compacted (past that, of what it holds).
        let whole = room.limit.max(total).max(1) as f32;
        let bar = div()
            .flex()
            .w_full()
            .h(px(6.))
            .rounded(px(3.))
            .overflow_hidden()
            .bg(Theme::bg_sunken())
            .children(parts.iter().filter(|(_, tokens, _)| *tokens > 0).map(|(_, tokens, colour)| div().h_full().w(relative(*tokens as f32 / whole)).bg(*colour)));
        let mut card = card
            .child(div().flex().items_center().gap(px(6.)).text_color(Theme::text()).child(div().flex_1().child(t("上下文"))).child(format!("{shown} / {limit} · {percent}%")))
            .child(bar)
            .children(parts.into_iter().map(|(label, tokens, colour)| div().flex().items_center().gap(px(6.)).child(div().flex_none().size(px(7.)).rounded(px(2.)).bg(colour)).child(div().flex_1().min_w_0().child(t(label))).child(div().flex_none().text_color(Theme::text()).child(count(tokens)))))
            .child(div().text_color(Theme::text_tertiary()).child(tf!("到 {limit} 时，较早的对话自动压缩；也可以输入 /compact。", "At {limit}, the earlier conversation is compacted; /compact does it now.")))
            .child(div().text_color(Theme::text_tertiary()).child(if room.told {
                tf!("模型上下文 {window}（按模型服务报错里的说明）。点击圆环可以改。", "The model takes in {window} (as its service said when it refused a request). Click the ring to change it.")
            } else if room.set {
                tf!("模型上下文 {window}（手动设置）。点击圆环可以改。", "The model takes in {window} (set by hand). Click the ring to change it.")
            } else {
                tf!("模型上下文 {window}（自动）。点击圆环可以改。", "The model takes in {window} (automatic). Click the ring to change it.")
            }))
            .child(div().text_color(Theme::text_tertiary()).child(if held.counted { t("按模型服务返回的计数；各部分按估算的比例分。") } else { t("估算；模型服务返回计数后校正。") }));
        if self.requests > 0 {
            let used = &self.used;
            let (requests, input, output) = (self.requests, count(used.input), count(used.output));
            let line = match used.cached {
                Some(cached) => { let cached = count(cached); tf!("这次对话 {requests} 次请求：输入 {input}（缓存 {cached}）· 输出 {output}", "This conversation, {requests} requests: input {input} (cached {cached}) · output {output}") }
                None => tf!("这次对话 {requests} 次请求：输入 {input} · 输出 {output}", "This conversation, {requests} requests: input {input} · output {output}"),
            };
            card = card.child(div().pt(px(6.)).border_t_1().border_color(Theme::line()).child(line));
        }
        card
    }
}

impl Render for HeldCard {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.draw()
    }
}

fn tools_summary(calls: &[&str]) -> String {
    let mut counted: Vec<(&str, usize)> = vec![];
    for call in calls {
        // A call is worded 「检索全文：chromium」; what stands before the colon is the tool.
        let title = crate::i18n::tool_title(call);
        match counted.iter_mut().find(|(known, _)| *known == title) {
            Some((_, count)) => *count += 1,
            None => counted.push((title, 1)),
        }
    }
    counted.into_iter().map(|(title, count)| if count > 1 { format!("{title} ×{count}") } else { title.to_string() }).collect::<Vec<_>>().join(" · ")
}

impl Workspace {
    /// A conversation was drawn this wide: the next frame keeps its column to the reading width within it (`reading_pad`).
    pub(crate) fn chat_measured(&mut self, talk: Talk, width: f32, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let chat = lib.chat_mut(talk);
        if (chat.drawn_width - width).abs() < 0.5 {
            // Drawn at its settled width, it stood at the thing said it was opened at: the scroll is the person's again.
            // The row was put at the page's very top: it is given the margin the page's first row has (the scroll's
            // padding), unless the page ends before the row can stand that high.
            if chat.goto.take().is_some() {
                let mut offset = chat.scroll.offset();
                if offset.y > -chat.scroll.max_offset().height {
                    offset.y = (offset.y + px(14.)).min(px(0.));
                    chat.scroll.set_offset(offset);
                    cx.notify();
                }
            }
            return;
        }
        // A conversation read at its end stays there while its lines settle to the new width; one opened at a thing said stays at that.
        let at_bottom = chat.goto.is_none() && chat.scroll.offset().y <= -chat.scroll.max_offset().height + px(40.);
        chat.drawn_width = width;
        if at_bottom { chat.scroll.scroll_to_bottom() }
        cx.notify();
    }

    /// Carry out a change to the review of the conversation with the library, and read the record again.
    pub(crate) fn review_apply(&mut self, action: wisp_core::review::ReviewAction, done: &str, cx: &mut Context<Self>) -> bool {
        let Some(lib) = self.lib.as_mut() else { return false };
        let Some((id, revision)) = lib.library_chat.review.as_ref().map(|review| (review.id.clone(), review.revision)) else {
            self.fail(t("这次对话还没有综述记录。"), cx);
            return false
        };
        let result = lib.store.apply_review(&id, revision, action).and_then(|_| lib.load_review());
        match result {
            Ok(()) => {
                if !done.is_empty() { self.say(done.to_string(), cx) }
                cx.notify();
                true
            }
            Err(err) => {
                // Changed elsewhere (the command line, another window): show what is there now.
                let _ = lib.load_review();
                self.fail(tf!("综述记录没有保存：{err:#}", "Review record not saved: {err:#}"), cx);
                false
            }
        }
    }

    /// A claim and its source in a dialog: a row of the record, or a new one for a claim selected in an answer.
    pub(crate) fn edit_review_evidence(&mut self, id: Option<String>, claim: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(review) = self.lib.as_ref().and_then(|lib| lib.library_chat.review.as_ref()) else { return self.fail(t("请先开始综述流程。"), cx) };
        let row = match id.as_ref() {
            Some(id) => match review.evidence_rows.iter().find(|row| &row.id == id) {
                Some(row) => row.clone(),
                None => return self.fail(t("证据记录不存在，请重新载入。"), cx),
            },
            // A claim selected in a text that was kept as a section belongs to that section.
            None => wisp_core::review::EvidenceRow { section: review.sections.iter().find(|section| !claim.trim().is_empty() && section.body.contains(claim.trim())).map(|section| section.name.clone()).unwrap_or_default(), claim, ..Default::default() },
        };
        let section = if row.section_detached { String::new() } else { row.section.clone() };
        self.modal_subscriptions.clear();
        self.modal_error.clear();
        let claim = self.modal_input("写明这条论断", &row.claim, true, window, cx);
        let query = self.modal_input("搜索文献题目、作者或 DOI", "", false, window, cx);
        let subscription = cx.observe(&query, |_, _, cx| cx.notify());
        self.modal_subscriptions.push(subscription);
        let page = self.modal_input("PDF 页码，例如 5；可留空", &row.page.map(|n| n.to_string()).unwrap_or_default(), false, window, cx);
        let quote = self.modal_input("依据的原文一句，可留空；会和文献的文字比对", &row.quote, true, window, cx);
        let note = self.modal_input("对象、方法、限制等，可留空", &row.note, true, window, cx);
        let source = evidence_source_name(&row.source).to_string();
        self.modal = Some(crate::app::Modal::ReviewEvidence(Box::new(EvidenceForm { id: row.id, section, claim: claim.clone(), paper_query: query, paper_id: row.paper_id, page, quote, note, source })));
        claim.read(cx).focus(window);
        cx.notify();
    }

    pub(crate) fn submit_review_evidence(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use wisp_core::review::{EvidenceRow, EvidenceSource, ReviewAction};
        let Some(crate::app::Modal::ReviewEvidence(form)) = self.modal.as_ref() else { return };
        let value = |field: &Entity<TextInput>| field.read(cx).text().trim().to_string();
        let page = value(&form.page);
        let page = if page.is_empty() { None } else { match page.parse::<usize>() {
            Ok(n) if n > 0 => Some(n),
            _ => { self.modal_error = t("页码必须是大于零的整数。").into(); return cx.notify() }
        }};
        let source = match form.source.as_str() { "题录" => EvidenceSource::Record, "摘要" => EvidenceSource::Abstract, "全文" => EvidenceSource::FullText, _ => EvidenceSource::Unknown };
        let row = EvidenceRow { id: form.id.clone(), section: form.section.clone(), claim: value(&form.claim), paper_id: form.paper_id.clone(), page, quote: value(&form.quote), note: value(&form.note), source, ..Default::default() };
        let Some(lib) = self.lib.as_mut() else { return };
        let Some((id, revision)) = lib.library_chat.review.as_ref().map(|review| (review.id.clone(), review.revision)) else { return };
        match lib.store.apply_review(&id, revision, ReviewAction::SaveEvidence(row)).and_then(|_| lib.load_review()) {
            Ok(()) => { lib.library_chat.review_open = true; self.run(Cmd::CloseModal, window, cx); self.say(t("证据已记下。它是否支持论断，由你判断。"), cx) }
            Err(err) => { self.modal_error = format!("{err:#}"); cx.notify(); }
        }
    }

    /// A text of the record in a dialog, to change by hand.
    pub(crate) fn edit_review_text(&mut self, what: crate::app::ReviewText, window: &mut Window, cx: &mut Context<Self>) {
        use crate::app::ReviewText;
        let Some(review) = self.lib.as_ref().and_then(|lib| lib.library_chat.review.as_ref()) else { return };
        let text = match &what {
            ReviewText::Requirements => review.requirements.clone(),
            ReviewText::Framework => review.framework.clone(),
            ReviewText::Outline => review.outline.clone(),
            ReviewText::Notes => review.evidence.clone(),
            ReviewText::Checks => review.checks.clone(),
            ReviewText::Section(name) => review.sections.iter().find(|section| &section.name == name).map(|section| section.body.clone()).unwrap_or_default(),
        };
        self.modal_subscriptions.clear();
        self.modal_error.clear();
        let input = self.modal_input("", &text, true, window, cx);
        input.update(cx, |input, _| input.min_lines = 12);
        input.read(cx).focus(window);
        self.modal = Some(crate::app::Modal::ReviewText { what, input });
        cx.notify();
    }

    pub(crate) fn submit_review_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::app::ReviewText;
        use wisp_core::review::ReviewAction;
        let Some(crate::app::Modal::ReviewText { what, input }) = self.modal.as_ref() else { return };
        let text = input.read(cx).text().trim().to_string();
        let sources = self.lib.as_ref().map(|lib| lib.library_chat.sources().to_vec()).unwrap_or_default();
        let action = match what {
            ReviewText::Requirements => ReviewAction::SetRequirements(text),
            ReviewText::Framework => ReviewAction::SetFramework(text),
            ReviewText::Outline => ReviewAction::SetOutline(text),
            ReviewText::Notes => ReviewAction::SetEvidence(text),
            ReviewText::Checks => ReviewAction::SetChecks(text),
            ReviewText::Section(name) => ReviewAction::SaveSection { name: name.clone(), cited: wisp_core::review::cited_evidence(name, &text, &sources), body: text },
        };
        let Some(lib) = self.lib.as_mut() else { return };
        let Some((id, revision)) = lib.library_chat.review.as_ref().map(|review| (review.id.clone(), review.revision)) else { return };
        match lib.store.apply_review(&id, revision, action).and_then(|_| lib.load_review()) {
            Ok(()) => { self.run(Cmd::CloseModal, window, cx); self.say(t("已保存"), cx) }
            Err(err) => { self.modal_error = format!("{err:#}"); cx.notify(); }
        }
    }

    pub(crate) fn render_review_text_dialog(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        use crate::app::ReviewText;
        let Some(crate::app::Modal::ReviewText { what, input }) = self.modal.as_ref() else { return None };
        let (title, hint) = match what {
            ReviewText::Requirements => (t("写作要求").to_string(), t("改动后要重新确认要求和大纲；已保存的正文和证据都留着。")),
            ReviewText::Framework => (t("初步框架").to_string(), t("从已有综述得来的框架。改动后要重新确认它和大纲；已保存的正文和证据都留着。")),
            ReviewText::Outline => (t("大纲").to_string(), t("改动后要重新确认大纲；已保存的正文和证据都留着。")),
            ReviewText::Notes => (t("证据笔记").to_string(), t("自由记下的证据情况，例如哪些文献只读到摘要、哪里还缺证据。")),
            ReviewText::Checks => (t("检查记录").to_string(), t("核对过什么、还有什么没能核对。保存后算作对当前内容的检查。")),
            ReviewText::Section(name) => (tf!("正文 · {name}", "Section · {name}"), t("引用保持 [P3 p.5 \"原句\"] 的写法：存为稿件时会转成稿件的引用，句子变了的论断要重新判断。")),
        };
        Some(ui::dialog(720.).max_w(relative(0.92)).max_h(relative(0.9))
            .child(ui::dialog_title(title))
            .child(div().id("review-text-form").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().gap(px(8.)).px(px(20.)).py(px(8.))
                .child(ui::field(input, window, cx))
                .child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(hint))
                .child(ui::error_line(&self.modal_error)))
            .child(div().flex().justify_end().gap(px(8.)).px(px(20.)).py(px(14.))
                .child(ui::secondary_button("review-text-cancel", t("取消")).on_click(self.on(Cmd::CloseModal, cx)))
                .child(ui::primary_button("review-text-save", t("保存")).on_click(self.on(Cmd::SubmitModal, cx)))))
    }

    /// Start the record of a review for the conversation with the library.
    pub(crate) fn start_review(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let chat = &lib.library_chat;
        if chat.id.is_empty() || chat.review.is_some() { return }
        let conversation = chat.id.clone();
        // The review is called what it was asked for: the first question, without the command.
        let title = chat.messages.iter().find_map(|item| match item {
            ChatItem::User { text, .. } if !text.trim().is_empty() => Some(text.trim().strip_prefix("/review").unwrap_or(text.trim()).trim().chars().take(80).collect::<String>()),
            _ => None,
        }).filter(|title| !title.is_empty()).unwrap_or_else(|| t("综述").into());
        match lib.store.create_review_for_conversation(&title, &conversation).and_then(|_| lib.load_review()) {
            Ok(()) => cx.notify(),
            Err(err) => self.fail(tf!("无法开始综述流程：{err:#}", "Cannot start review: {err:#}"), cx),
        }
    }

    /// A step of the review taken from the conversation: an answer (or what is selected in one) taken for the step in hand, a text of the record confirmed, a section kept.
    pub(crate) fn review_do(&mut self, what: crate::app::ReviewDo, text: String, cx: &mut Context<Self>) {
        use crate::app::ReviewDo;
        use wisp_core::review::ReviewAction;
        let Some(lib) = self.lib.as_ref() else { return };
        if lib.library_chat.busy { return self.fail(t("请先等回答结束。"), cx) }
        let Some(review) = lib.library_chat.review.as_ref() else { return self.fail(t("这次对话还没有综述记录。"), cx) };
        // Taking an answer is the person's decision already: it is recorded, then confirmed, in one click. A text changed in the record afterwards asks for its confirmation again.
        let (first, action, done) = match what {
            ReviewDo::Requirements => (Some(ReviewAction::SetRequirements(text.trim().to_string())), ReviewAction::ConfirmRequirements, t("已采用为写作要求").to_string()),
            ReviewDo::ConfirmRequirements => (None, ReviewAction::ConfirmRequirements, t("写作要求已确认").to_string()),
            ReviewDo::Framework => (Some(ReviewAction::SetFramework(text.trim().to_string())), ReviewAction::ConfirmFramework, t("已采用为初步框架").to_string()),
            ReviewDo::ConfirmFramework => (None, ReviewAction::ConfirmFramework, t("初步框架已确认").to_string()),
            ReviewDo::SkipFramework => (None, ReviewAction::SkipFramework, t("不参照已有综述").to_string()),
            ReviewDo::Outline => (Some(ReviewAction::SetOutline(text.trim().to_string())), ReviewAction::ConfirmOutline, t("已采用为大纲").to_string()),
            ReviewDo::ConfirmOutline => (None, ReviewAction::ConfirmOutline, t("大纲已确认").to_string()),
            ReviewDo::Section => {
                let (name, body) = section_of(&text, review);
                let cited = wisp_core::review::cited_evidence(&name, &body, lib.library_chat.sources());
                let found = cited.len();
                (None, ReviewAction::SaveSection { name: name.clone(), body, cited }, if found > 0 { tf!("「{name}」已保存，它的引用带来 {found} 条证据，等你判断", "“{name}” saved with {found} citation evidence records awaiting your judgment") } else { tf!("「{name}」已保存", "“{name}” saved") })
            }
            ReviewDo::Checks => (None, ReviewAction::SetChecks(text.trim().to_string()), t("已记为检查记录").to_string()),
            ReviewDo::Complete => (None, ReviewAction::Complete, t("综述已标为完成").to_string()),
        };
        if first.is_some_and(|set| !self.review_apply(set, "", cx)) { return }
        // What the conversation ends with has been dealt with: it is not offered to the step that follows.
        if self.review_apply(action, &done, cx) && let Some(lib) = self.lib.as_mut() { lib.library_chat.review_mark = lib.library_chat.messages.len() }
    }

    pub(crate) fn render_review_evidence_dialog(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let Some(crate::app::Modal::ReviewEvidence(form)) = self.modal.as_ref() else { return None };
        let lib = self.lib.as_ref()?;
        let review = lib.library_chat.review.as_ref()?;
        let pill = |id: ElementId, label: String, on: bool, cmd: Cmd, cx: &mut Context<Self>| div().id(id).flex().flex_none().items_center().h(text_px(26.)).px(px(10.)).rounded(px(13.)).text_size(text_px(12.)).cursor_pointer().border_1()
            .when(on, |d| d.bg(Theme::accent_soft()).text_color(Theme::accent()).border_color(Theme::accent().opacity(0.35)))
            .when(!on, |d| d.border_color(Theme::line()).text_color(Theme::text_secondary()).hover(|s| s.bg(Theme::hover())))
            .on_click(self.on(cmd, cx)).child(label);
        let mut sections = vec![pill("evidence-section-none".into(), t("不关联").into(), form.section.is_empty(), Cmd::PickEvidenceSection(String::new()), cx)];
        for (n, section) in review.sections.iter().enumerate() {
            sections.push(pill(("evidence-section", n).into(), section.name.clone(), form.section == section.name, Cmd::PickEvidenceSection(section.name.clone()), cx));
        }
        let mut kinds = vec![];
        for (n, label) in ["未说明", "题录", "摘要", "全文"].into_iter().enumerate() {
            kinds.push(pill(("evidence-kind", n).into(), t(label).to_string(), form.source == label, Cmd::PickEvidenceSource(label.to_string()), cx));
        }
        let query = form.paper_query.read(cx).text().trim().to_lowercase();
        // The paper chosen stands first, so it is seen whatever is typed.
        let chosen = lib.paper(&form.paper_id);
        let found = lib.papers.iter().filter(|paper| paper.id != form.paper_id && (query.is_empty() || format!("{} {} {}", paper.title, paper.authors, paper.doi).to_lowercase().contains(&query))).take(40);
        let mut papers = vec![];
        for (n, paper) in chosen.into_iter().chain(found).enumerate() {
            let active = form.paper_id == paper.id;
            let by = [paper.authors.split([';', ',']).next().unwrap_or_default().trim().to_string(), paper.year.map(|year| year.to_string()).unwrap_or_default()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ");
            papers.push(div().id(("evidence-paper", n)).flex().flex_none().items_center().gap(px(8.)).px(px(8.)).py(px(5.)).rounded(px(6.)).cursor_pointer().text_size(text_px(13.))
                .when(active, |d| d.bg(Theme::accent_soft()).text_color(Theme::accent()))
                .when(!active, |d| d.hover(|s| s.bg(Theme::hover())))
                .on_click(self.on(Cmd::PickEvidencePaper(paper.id.clone()), cx))
                .child(div().flex_1().min_w_0().truncate().child(paper.title.clone()))
                .child(div().flex_none().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(by)));
        }
        let gone = !form.paper_id.is_empty() && chosen.is_none();
        Some(ui::dialog(620.).max_w(relative(0.92)).max_h(relative(0.9))
            .child(ui::dialog_title(if form.id.is_empty() { t("记下一条论断和它的依据") } else { t("论断和它的依据") }))
            .child(div().id("review-evidence-form").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().gap(px(12.)).px(px(20.)).py(px(8.))
                .child(ui::form_row(t("论断"), ui::field(&form.claim, window, cx)))
                .when(!review.sections.is_empty(), |d| d.child(ui::form_row(t("所在章节"), div().flex().flex_wrap().gap(px(6.)).children(sections))))
                .child(ui::form_row(t("来源文献"), div().flex().flex_col().gap(px(6.))
                    .child(ui::field(&form.paper_query, window, cx))
                    .when(gone, |d| d.child(div().text_size(text_px(12.)).text_color(Theme::warning()).child(t("原来的来源已不在文献库里，请另选一篇。"))))
                    .child(div().id("evidence-paper-list").flex().flex_col().h(px(132.)).overflow_y_scroll().rounded(px(8.)).border_1().border_color(Theme::line()).p(px(4.))
                        .when(papers.is_empty(), |d| d.child(div().p(px(8.)).text_size(text_px(13.)).text_color(Theme::text_tertiary()).child(t("没有匹配的文献。"))))
                        .children(papers))))
                .child(ui::form_row(t("页码"), ui::field(&form.page, window, cx)))
                .child(ui::form_row(t("原文摘录"), ui::field(&form.quote, window, cx)))
                .child(ui::form_row(t("依据"), div().flex().flex_wrap().gap(px(6.)).children(kinds)))
                .child(ui::form_row(t("备注"), ui::field(&form.note, window, cx)))
                .child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(t("页码是 PDF 里从 1 数起的第几页。摘录会和文献保存的文字比对，结果写在这条证据上；它是否支持论断，仍由你判断。改了论断、来源、页码或摘录，原来的判断就不算数了。")))
                .child(ui::error_line(&self.modal_error)))
            .child(div().flex().justify_end().gap(px(8.)).px(px(20.)).py(px(14.))
                .child(ui::secondary_button("evidence-cancel", t("取消")).on_click(self.on(Cmd::CloseModal, cx)))
                .child(ui::primary_button("evidence-save", t("保存")).on_click(self.on(Cmd::SubmitModal, cx)))))
    }

    /// A row of a review's evidence: the claim, where it rests, what looking the quotation up came to, and the person's judgment.
    fn render_evidence(&self, review: &wisp_core::review::Review, row: &wisp_core::review::EvidenceRow, checks: &std::collections::HashMap<String, ai::Quoted>, cx: &mut Context<Self>) -> AnyElement {
        use wisp_core::review::EvidenceJudgment;
        let linked = review.linked(row);
        let judged = row.judgment != EvidenceJudgment::Unreviewed;
        // A judgment stands while the claim is where it was and the source says what it said.
        let stands = judged && linked && row.source_current;
        let check = checks.get(&row.id);
        // The click leads to where the sentence really is.
        let page = match check {
            Some(ai::Quoted::Elsewhere(at) | ai::Quoted::Begins(at, _)) => Some(*at),
            _ => row.page,
        };
        let has_pdf = self.lib.as_ref().is_some_and(|lib| lib.pdf_file(&row.paper_id).is_some());
        let basis = match row.source { wisp_core::review::EvidenceSource::Unknown | wisp_core::review::EvidenceSource::FullText => String::new(), other => tf!(" · 依据{}", " · Based on {}", t(evidence_source_name(&other))) };
        let source = format!("{}{}{basis}", row.paper_title, row.page.map(|page| format!(" · p.{page}")).unwrap_or_default());
        let warning = if !row.source_available { Some(t("来源已不在文献库里（或在回收站），恢复后才能判断。").to_string()) }
            else if !linked { Some(t("这句话已不在正文里。编辑这条证据，把它对上现在的句子，或者删除。").to_string()) }
            else if judged && !row.source_current { Some(tf!("来源的内容变了，之前判断为「{}」，请对照原文重新判断。", "The source changed. Previously judged “{}”; compare with the original again.", JUDGMENTS.iter().find(|(key, _)| *key == row.judgment).map_or("", |(_, label)| t(label)))) }
            else { None };
        let judgments = JUDGMENTS.iter().enumerate().map(|(n, (key, label))| {
            let on = stands && row.judgment == *key;
            div().id(SharedString::from(format!("evidence-judge-{}-{n}", row.id))).flex().flex_none().items_center().h(text_px(24.)).px(px(9.)).rounded(px(12.)).text_size(text_px(12.)).cursor_pointer().border_1()
                .when(on, |d| d.bg(Theme::accent_soft()).text_color(Theme::accent()).border_color(Theme::accent().opacity(0.35)))
                .when(!on, |d| d.border_color(Theme::line()).text_color(Theme::text_secondary()).hover(|s| s.bg(Theme::hover())))
                .on_click(self.on(Cmd::JudgeReviewEvidence(row.id.clone(), *key), cx)).child(t(label))
        }).collect::<Vec<_>>();
        div().flex().flex_col().gap(px(6.)).p(px(12.)).rounded(px(10.)).border_1().border_color(Theme::line()).bg(Theme::bg_body())
            .child(self.selectable(format!("evidence-claim-{}", row.id), row.claim.clone(), cx).line_height(theme::body_line(21.)))
            .child(div().flex().items_center().gap(px(6.)).text_size(text_px(12.)).text_color(Theme::text_secondary())
                .child(ui::icon("file-text", 12., Theme::text_tertiary()))
                .child(div().min_w_0().truncate().child(source)))
            .when(!row.quote.is_empty(), |d| d.child(div().flex().flex_col().gap(px(3.)).pl(px(10.)).border_l_2().border_color(Theme::line_strong())
                .child(self.selectable(format!("evidence-quote-{}", row.id), row.quote.clone(), cx).text_size(text_px(12.)).line_height(text_px(19.)).text_color(Theme::text_secondary()))
                .when_some(quote_verdict(check), |d, (mark, verdict, color)| d.child(div().flex().items_center().gap(px(4.)).text_size(text_px(12.)).text_color(color).child(ui::icon(mark, 12., color)).child(verdict)))))
            .when(!row.note.is_empty(), |d| d.child(div().text_size(text_px(12.)).line_height(text_px(19.)).text_color(Theme::text_secondary()).child(tf!("备注：{}", "Note: {}", row.note))))
            .when_some(warning, |d, warning| d.child(div().text_size(text_px(12.)).line_height(text_px(19.)).text_color(Theme::warning()).child(warning)))
            .child(div().flex().flex_wrap().items_center().gap(px(5.))
                .when(row.source_available && linked, |d| d.children(judgments))
                .child(div().flex_1())
                .when(row.source_available, |d| d.child(ui::ghost_button(SharedString::from(format!("evidence-goto-{}", row.id)), None, Some(if has_pdf { t("看原文").into() } else { t("看文献").into() })).h(text_px(24.)).text_size(text_px(12.)).on_click(self.on(Cmd::GotoSource(row.paper_id.clone(), page.filter(|_| has_pdf), row.quote.clone()), cx))))
                .child(ui::ghost_button(SharedString::from(format!("evidence-edit-{}", row.id)), None, Some(t("编辑").into())).h(text_px(24.)).text_size(text_px(12.)).on_click(self.on(Cmd::EditReviewEvidence(Some(row.id.clone()), String::new()), cx)))
                .child(ui::ghost_button(SharedString::from(format!("evidence-delete-{}", row.id)), None, Some(t("删除").into())).h(text_px(24.)).text_size(text_px(12.)).on_click(self.on(Cmd::AskRemoveReviewEvidence(row.id.clone()), cx))))
            .into_any_element()
    }

    /// The review's record in place of the conversation: what was agreed, each section with the evidence its citations gave, and the checks.
    fn render_review_record(&self, chat: &Chat, review: &wisp_core::review::Review, cx: &mut Context<Self>) -> AnyElement {
        use crate::app::{ReviewDo, ReviewText};
        let step = review.step();
        // A text that waits to be confirmed is confirmed where it stands: the record is on show in place of the conversation and its card.
        let heading = |title: String, state: Option<(&'static str, Hsla)>, what: ReviewText, has: bool, confirm: Option<ReviewDo>, cx: &mut Context<Self>| div().flex().items_center().gap(px(8.))
            .child(div().text_size(text_px(14.)).font_weight(FontWeight::SEMIBOLD).child(title.clone()))
            .when_some(state, |d, (label, color)| d.child(div().text_size(text_px(12.)).text_color(color).child(label)))
            .when_some(confirm.filter(|_| !chat.busy), |d, confirm| d.child(ui::primary_button(SharedString::from(format!("review-confirm-{title}")), t("确认")).h(text_px(24.)).text_size(text_px(12.)).on_click(self.on(Cmd::Review(confirm, String::new()), cx))))
            .child(div().flex_1())
            .child(ui::ghost_button(SharedString::from(format!("review-edit-{title}")), Some("pen-line"), Some(if has { t("编辑").into() } else { t("填写").into() })).h(text_px(24.)).text_size(text_px(12.)).on_click(self.on(Cmd::EditReviewText(what), cx)));
        let text = |id: &str, text: &str, empty: &'static str| if text.is_empty() { div().text_size(text_px(13.)).text_color(Theme::text_tertiary()).child(empty) } else { crate::markdown::render(id, text, None, None) };
        let confirmed = |on: bool, has: bool| if !has { None } else if on { Some((t("已确认"), Theme::success())) } else { Some((t("待确认"), Theme::warning())) };
        let judged = review.evidence_rows.iter().filter(|row| row.judgment != wisp_core::review::EvidenceJudgment::Unreviewed && row.source_current && review.linked(row)).count();
        let block = || div().flex().flex_col().gap(px(8.));
        // Evidence stands under the section its claim is in; what belongs to none comes after them.
        let loose: Vec<_> = review.evidence_rows.iter().filter(|row| row.section_detached || !review.sections.iter().any(|section| section.name == row.section)).collect();
        div().id("review-record").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().px(px(16.)).py(px(14.)).gap(px(22.))
            .child(block()
                .child(heading(t("写作要求").into(), confirmed(review.requirements_confirmed, !review.requirements.is_empty()), ReviewText::Requirements, !review.requirements.is_empty(), (step == 1 && !review.requirements.is_empty()).then_some(ReviewDo::ConfirmRequirements), cx))
                .child(text("review-requirements", &review.requirements, t("还没有记下。让助手整理出要求后，点对话末尾的「采用为写作要求」，或者自己填写。"))))
            // The framework is shown once it is its turn, and stays out of the way where the review went on without one.
            .when(review.requirements_confirmed && (!review.framework.is_empty() || review.step() == 2), |d| d.child(block()
                .child(heading(t("初步框架").into(), confirmed(review.framework_confirmed, !review.framework.is_empty()), ReviewText::Framework, !review.framework.is_empty(), (step == 2 && !review.framework.is_empty()).then_some(ReviewDo::ConfirmFramework), cx))
                .child(div().text_size(text_px(12.)).line_height(text_px(19.)).text_color(Theme::text_tertiary()).child(t("从已有综述得来：它们各问什么、怎么组织、哪里没讲到。它只是起点，大纲要对照它、按文献库里的研究重建。")))
                .child(text("review-framework", &review.framework, t("还没有记下。让助手读已有综述、提出初步框架后，点对话末尾的「采用为初步框架」；没有可参照的综述，就在那里点「跳过」。")))))
            .when(review.requirements_confirmed && review.framework_settled(), |d| d.child(block()
                .child(heading(t("大纲").into(), confirmed(review.outline_confirmed, !review.outline.is_empty()), ReviewText::Outline, !review.outline.is_empty(), (step == 3 && !review.outline.is_empty()).then_some(ReviewDo::ConfirmOutline), cx))
                .when(review.framework.is_empty(), |d| d.child(div().flex().items_center().gap(px(4.)).text_size(text_px(12.)).text_color(Theme::text_tertiary())
                    .child(t("没有参照已有综述。"))
                    .child(ui::ghost_button("review-add-framework", None, Some(t("补上初步框架").into())).h(text_px(22.)).text_size(text_px(12.)).on_click(self.on(Cmd::EditReviewText(ReviewText::Framework), cx)))))
                .child(text("review-outline", &review.outline, if review.framework.is_empty() { t("还没有记下。让助手提出大纲后，点对话末尾的「采用为大纲」。") } else { t("还没有记下。让助手对照初步框架重建大纲后，点对话末尾的「采用为大纲」。") }))))
            .when(review.outline_confirmed, |d| d
                .child(block()
                    .child(div().flex().items_center().gap(px(8.))
                        .child(div().text_size(text_px(14.)).font_weight(FontWeight::SEMIBOLD).child(t("正文与证据")))
                        .child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(tf!("{} 节 · {} 条证据，已判断 {judged}", "{} sections · {} evidence records, {judged} judged", review.sections.len(), review.evidence_rows.len())))
                        .child(div().flex_1())
                        .child(ui::ghost_button("evidence-add", Some("plus"), Some(t("添加证据").into())).h(text_px(24.)).text_size(text_px(12.)).on_click(self.on(Cmd::EditReviewEvidence(None, String::new()), cx))))
                    .child(div().text_size(text_px(12.)).line_height(text_px(19.)).text_color(Theme::text_tertiary()).child(t("保存一节正文时，它的每处引用成为一条证据：论断是引用所在的那句话，摘录已和文献的文字比对。来源是否支持论断，由你对照原文判断。")))
                    .when(review.sections.is_empty(), |d| d.child(div().text_size(text_px(13.)).text_color(Theme::text_tertiary()).child(t("还没有保存正文。让助手按大纲写一节，点对话末尾的「保存正文」。")))))
                .children(review.sections.iter().enumerate().map(|(n, section)| {
                    let rows: Vec<_> = review.evidence_rows.iter().filter(|row| !row.section_detached && row.section == section.name).collect();
                    block()
                        .child(div().flex().items_center().gap(px(8.))
                            .child(div().font_weight(FontWeight::MEDIUM).child(format!("{} · {}", n + 1, section.name)))
                            .child(div().flex_1())
                            .child(ui::ghost_button(SharedString::from(format!("review-edit-section-{n}")), Some("pen-line"), Some(t("编辑").into())).h(text_px(24.)).text_size(text_px(12.)).on_click(self.on(Cmd::EditReviewText(ReviewText::Section(section.name.clone())), cx)))
                            .child(ui::ghost_button(SharedString::from(format!("review-remove-section-{n}")), Some("bin"), Some(t("删除").into())).h(text_px(24.)).text_size(text_px(12.)).on_click(self.on(Cmd::AskRemoveReviewSection(section.name.clone()), cx))))
                        .child(crate::markdown::render(&format!("review-section-{n}"), &section.body, None, None))
                        .children(rows.into_iter().map(|row| self.render_evidence(review, row, &chat.review_checks, cx)))
                }))
                .when(!loose.is_empty(), |d| d.child(block()
                    .child(div().font_weight(FontWeight::MEDIUM).child(t("不在任何一节里的证据")))
                    .children(loose.iter().map(|row| self.render_evidence(review, row, &chat.review_checks, cx)))))
                .child(block()
                    .child(heading(t("证据笔记").into(), None, ReviewText::Notes, !review.evidence.is_empty(), None, cx))
                    .child(text("review-notes", &review.evidence, t("自由记下证据的情况：哪些文献只读到摘要，哪里还缺证据。"))))
                .when(!review.sections.is_empty(), |d| d.child(block()
                    .child(heading(t("检查记录").into(), (!review.checks.is_empty()).then_some(if review.checks_current { (t("对当前内容"), Theme::success()) } else { (t("之后内容又变了"), Theme::warning()) }), ReviewText::Checks, !review.checks.is_empty(), None, cx))
                    .child(text("review-checks", &review.checks, t("写完后让助手逐条核对（对话末尾的「核对全文」，或 /verify），再点「记录检查」；检查是否属实仍要你过目。"))))))
            .into_any_element()
    }

    pub fn render_chat(&mut self, talk: Talk, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if let Some(lib) = self.lib.as_mut() { lib.check_quotes(talk) }
        // The box draws its mentions folded: given anew when its text changed.
        self.fold_mentions(Place::Chat(talk), cx);
        // A drag that ended anywhere but in the conversation says nothing: the flag is put right here.
        if !cx.has_active_drag() { self.pinning = false }
        let profile = self.chat_profile(Place::Chat(talk));
        let configured = !profile.key().is_empty();
        // Something from a PDF went to this conversation (#205): its box, drawn below when there is a model, takes the keyboard.
        if let Some(lib) = self.lib.as_mut() && configured && lib.focus_box == Some(talk) {
            lib.focus_box = None;
            lib.chat(talk).input.read(cx).focus(window);
        }
        let lib = self.lib.as_ref().unwrap();
        let chat = lib.chat(talk);
        // The paper's box says how many papers a question is about, as the empty conversation over it does.
        if talk == Talk::Paper { chat.input.update(cx, |input, _| input.set_placeholder(paper_placeholder(lib.talk_papers().len()))) }
        // How much the model takes in, and from how much on the conversation is compacted: the ring beside the model measures by them.
        let window_room = Room { window: wisp_core::compact::window(&profile), limit: wisp_core::compact::limit(&profile), told: profile.told > 0 && (profile.context == 0 || profile.told < profile.context), set: profile.context > 0 };
        let (model, effort) = (profile.title(), profile.effort);
        // Ids of the two conversations' elements must differ: both can be on screen.
        let side = talk.side();
        // A conversation of the home page not yet made a library: its title, what it has kept, and the way to make it one (`draft.rs`).
        let draft = talk == Talk::Library && lib.info.draft;

        // The papers in scope that have a PDF no text came of: said, so that nobody takes them for read.
        let in_scope = if talk == Talk::Write { lib.papers.iter().collect() } else { lib.scope_papers() };
        let textless = in_scope.iter().filter(|p| p.fulltext == "textless").count();
        let textless_note = if textless > 0 && talk != Talk::Paper { tf!("；其中 {textless} 篇的 PDF 没读出文字，只有记录和摘要", "; {textless} PDFs have no readable text, so only records and abstracts are used") } else { String::new() };
        // What the model has been given, or will be given with the first question.
        // Several papers side by side: the paper's conversation is about all of them (`Library::talk_papers`).
        let several = if talk == Talk::Paper { lib.talk_papers().len() } else { 0 };
        let scope = match &chat.ctx {
            Some(ctx) if talk == Talk::Paper && ctx.full > 1 => {
                let mut line = tf!("已提供这 {} 篇文献的记录和 {} 页全文", "Provided the records of these {} papers and {} full-text pages", ctx.full, ctx.pages);
                if ctx.pages_omitted > 0 { line.push_str(&tn!("（另有 {n} 页超出长度未提供）", " ({n} more over the length limit)", ctx.pages_omitted, "page")) }
                line
            }
            Some(ctx) if talk == Talk::Paper => {
                let mut line = if ctx.pages > 0 { tn!("已提供这篇文献的记录和 {n} 页全文", "Provided this paper's record and {n} of full text", ctx.pages, "page") } else { t("这篇文献没有可读取的全文，只提供了记录和摘要").to_string() };
                if ctx.pages_omitted > 0 { line.push_str(&tn!("（另有 {n} 页超出长度未提供）", " ({n} more over the length limit)", ctx.pages_omitted, "page")) }
                // The files read, by name: the main text and each attachment with its number, as the answers cite them.
                let files: Vec<String> = ctx.files.iter().map(|file| match file.attachment {
                    Some(n) => tf!("附件 S{n} {} {} 页", "Attachment S{n} {} {} pp.", file.title, file.pages),
                    None => tf!("正文 {} 页", "Main text {} pp.", file.pages),
                }).collect();
                if ctx.files.iter().any(|file| file.attachment.is_some()) { line.push_str(&tf!("：{}", ": {}", files.join(" · "))) }
                line
            }
            Some(ctx) => {
                let mut line = if ctx.full == 1 { t("已提供 1 篇文献的记录").to_string() } else { tf!("已提供 {} 篇文献的记录", "Provided records for {} papers", ctx.full) };
                if ctx.titles_only > 0 { line.push_str(&tf!("，{} 篇仅题目", ", {} titles only", ctx.titles_only)) }
                if ctx.omitted > 0 { line.push_str(&tf!("，{} 篇未提供", ", {} omitted", ctx.omitted)) }
                if ctx.pages > 0 { line.push_str(&tn!("，{n} 页相关全文", ", {n} of relevant full text", ctx.pages, "page")) }
                line + &textless_note
            }
            // Beside the manuscript the line is kept to one: the conversation taken up again is the manuscript's last.
            None if !chat.messages.is_empty() && talk == Talk::Write => t("接着这份稿件上次的对话").to_string(),
            None if !chat.messages.is_empty() => t("历史对话：接着提问时，会按文献库现在的内容重新提供材料").to_string(),
            None if several > 1 => tf!("将提供并排的这 {several} 篇文献的记录和全文", "Will provide the records and full texts of the {several} papers side by side"),
            None if talk == Talk::Paper => {
                let id = lib.selected.clone().unwrap_or_default();
                let line = match lib.main_pdf(&id).map(|f| lib.store.fulltext_pages(&f.id)) {
                    Some(Ok(Some(Ok(pages)))) => tf!("将提供这篇文献的记录和 {} 页全文", "Will provide this paper's record and {} full-text pages", pages.len()),
                    Some(Ok(Some(Err(error)))) => tf!("全文无法读取（{error}），将只提供记录和摘要", "Cannot read full text ({error}); only record and abstract will be provided"),
                    Some(_) => t("全文的文字还在提取，现在提问只会用到记录和摘要").to_string(),
                    None => t("这篇文献没有 PDF，将只提供记录和摘要").to_string(),
                };
                // Its attachments go along too, each said by name.
                let attachments: Vec<String> = lib.attachments(&id).iter().enumerate().map(|(i, f)| tf!("S{} {}", "S{} {}", i + 1, f.title)).collect();
                if attachments.is_empty() { line } else { line + &tf!("，以及 {} 个附件：{}", ", plus {} attachments: {}", attachments.len(), attachments.join(" · ")) }
            }
            // The assistant that writes draws on the whole library and writes into the manuscript beside it.
            None if talk == Talk::Write => tf!("读文献库的 {} 篇文献{textless_note}，写进右边的稿件", "Reads the library's {} papers{textless_note} and writes into the manuscript at the right", lib.papers.len()),
            None if talk == Talk::Library && !lib.asked.is_empty() => tf!("范围：只读你选定的 {} 篇文献，以及其中已存 PDF 的相关页面{textless_note}。「新对话」回到当前列表", "Scope: only the {} papers you picked, with relevant saved PDF pages{textless_note}. “New chat” returns to the current list", in_scope.len()),
            None if talk == Talk::Library && lib.scope_hits.is_some() => tf!("范围：当前列表里符合「{}」的 {} 篇文献，以及其中已存 PDF 的相关页面{textless_note}", "Scope: the {1} papers in the current list matching “{0}”, with relevant saved PDF pages{textless_note}", lib.scope_words.trim(), in_scope.len()),
            None => tf!("范围：当前列表的 {} 篇文献（受左侧视图、搜索和筛选影响），以及其中已存 PDF 的相关页面{textless_note}", "Scope: {} papers in the current list (affected by views, search and filters), with relevant saved PDF pages{textless_note}", lib.shown.len()),
        };

        // The header says the scope in a few words; the whole sentence is its tooltip.
        let brief = match &chat.ctx {
            None if talk == Talk::Library && chat.messages.is_empty() && !lib.asked.is_empty() => tf!("范围：选定的 {} 篇", "Scope: {} picked papers", in_scope.len()),
            None if talk == Talk::Library && chat.messages.is_empty() && lib.scope_hits.is_some() => tf!("范围：符合「{}」的 {} 篇", "Scope: {1} papers matching “{0}”", lib.scope_words.trim(), in_scope.len()),
            None if talk == Talk::Library && chat.messages.is_empty() => tf!("范围：当前列表的 {} 篇", "Scope: {} papers in the current list", lib.shown.len()),
            _ => scope.clone(),
        };
        let read = draft && self.shelvable().is_some();
        let (scope, brief) = if read {
            let line = t("这篇文献还没有收进文献库").to_string();
            (line.clone(), line)
        } else if draft {
            let kept = lib.papers.len();
            let line = if kept == 0 { t("还没有文献库：需要文献时，助手到文献数据库里检索").to_string() } else { tn!("这次对话收进了 {n} 篇文献", "{n} kept in this conversation", kept, "paper") };
            (line.clone(), line)
        } else {
            (scope, brief)
        };
        let listing = chat.history.is_some();
        // 历史 lists every conversation of the library (全部对话).
        let every = listing && lib.history_all && lib.history_spans(talk);
        // What was said and the box under it keep to the reading column, centred: the room a wide page has is left at the sides.
        let side_pad = reading_pad(chat.drawn_width);
        // The conversation's width, learned as it is drawn: the padding of the next frame is worked out from it.
        let entity = cx.entity();
        let measure = canvas(|_, _, _| (), move |bounds, _, window, cx| {
            let width = f32::from(bounds.size.width);
            window.defer(cx, move |_, cx| entity.update(cx, |this, cx| this.chat_measured(talk, width, cx)));
        })
        .absolute()
        .size_full();
        // The review this conversation writes, as last read: drawing asks the library nothing.
        let review = chat.review.as_ref().filter(|_| talk == Talk::Library && !listing);

        // What was asked before can be read without a model; only asking needs one.
        let body = if draft && self.home.listing {
            self.render_draft_history(window, cx)
        } else if let Some(history) = &chat.history {
            self.render_history(talk, chat, history, window, cx)
        } else if let Some(review) = review.filter(|_| chat.review_open) {
            self.render_review_record(chat, review, cx)
        } else if !configured && chat.messages.is_empty() {
            ui::empty_state("sparkle", t("还没有配置模型"), t("提问需要一个模型服务：Claude API，或任何 OpenAI 兼容的服务。API Key 只保存在本机。以前的对话在右上角的「历史」里，不配置也能看。")).child(ui::primary_button(SharedString::from(format!("chat-settings-{side}")), t("打开设置")).on_click(self.on(Cmd::OpenSettings(SettingsPage::Ai), cx))).into_any_element()
        } else if chat.messages.is_empty() && chat.error.is_empty() && chat.retracted.is_none() && talk == Talk::Write {
            self.render_agent_start(chat.drawn_width, cx)
        } else if chat.messages.is_empty() && chat.error.is_empty() && chat.retracted.is_none() && draft {
            self.render_draft_start()
        } else if chat.messages.is_empty() && chat.error.is_empty() && chat.retracted.is_none() && talk == Talk::Library {
            self.render_start(window, cx)
        } else if chat.messages.is_empty() && chat.error.is_empty() && chat.retracted.is_none() {
            // Beside several papers the questions are how they compare.
            let suggestions: &[&str] = if several > 1 {
                &[t("这几篇的研究问题和方法有什么不同？"), t("它们的结论一致吗？哪里互相支持，哪里有出入？"), t("用一张表对比这几篇的对象、方法、数据和主要发现。")]
            } else {
                &[t("这篇文献的研究问题、方法和主要结论是什么？"), t("作者的结论有哪些证据支持？有什么局限？"), t("用三句话向同行介绍这篇文章。")]
            };
            ui::empty_state("sparkle", if several > 1 { t("就这几篇文献提问") } else { t("就这篇文献提问") }, if several > 1 { t("回答依据这几篇的记录和全文，逐篇标出出处；在哪一栏读都是同一段对话。需要时助手会自己检索和翻阅文献库里的其他文献。") } else { t("回答依据文献库里的记录、笔记和已存 PDF 的全文，并标出出处。需要时助手会自己检索和翻阅全文。") })
                .id(SharedString::from(format!("chat-empty-{side}"))).w_full().min_h_0().overflow_y_scroll().justify_start()
                .children(suggestions.iter().enumerate().map(|(i, text)| ui::secondary_button(SharedString::from(format!("suggest-{side}-{i}")), "").w_full().h_auto().min_h(px(30.)).py(px(6.)).child(div().flex_1().min_w_0().child(*text)).on_click(self.on(Cmd::Suggest(talk, text.to_string()), cx))))
                .into_any_element()
        } else {
            // The scroll is the page's (the wheel works anywhere over it, the bar is at its edge); what was said keeps to the reading column in it.
            let said = div().id(SharedString::from(format!("chat-{side}"))).flex().flex_col().flex_1().min_h_0().overflow_y_scroll().track_scroll(&chat.scroll).px(px(side_pad)).py(px(14.)).gap(px(14.)).children(self.render_messages(talk, chat, review, cx));
            // A long conversation is gone through by its bar (#567), in the margin: the padding at its sides is never less than the bar's strip.
            div().relative().flex().flex_col().flex_1().min_h_0().child(said).child(crate::scrollbar::scrollbar(SharedString::from(format!("chat-bar-{side}")), chat.scroll.clone())).into_any_element()
        };

        // The papers behind the scope line can be looked through: in a conversation whose material was built, or before the first question.
        // In a conversation not yet made a library the panel lists what it has kept, whenever there is any.
        let listable = talk == Talk::Library && !listing && if draft { !lib.papers.is_empty() } else { chat.ctx.is_some() || chat.messages.is_empty() };
        let materials = (listable && chat.materials_open).then(|| self.render_materials(chat, window, cx));
        // The first question can still be kept to a few papers: dragged from the panel into the conversation.
        let pinnable = listable && chat.ctx.is_none() && !draft;
        // Once it was asked, a paper dragged in is named in the next question instead (`mention_paper`).
        let mentionable = listable && !pinnable;
        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .child(measure)
            .child(
                ui::column_head()
                    // The paper's conversation sits under the paper's own header: one line is enough there.
                    .when(talk == Talk::Paper && !listing, |d| d.h(text_px(40.)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            // Beside the papers, the line over the conversation is what it is held by, to carry it to their other side (carry.rs).
                            .map(|d| if talk == Talk::Paper && lib.row.chat.is_some() { self.held_by(d.h_full().justify_center(), crate::carry::Held::Chat, true, cx) } else { d })
                            .when(talk == Talk::Library, |d| d.child(div().truncate().text_size(text_px(ui::HEAD_TITLE)).font_weight(FontWeight::SEMIBOLD).child(if draft { ui::one_line(&lib.info.name) } else if every { t("全部历史对话").to_string() } else if listing { t("助手的历史对话").to_string() } else { t("助手").to_string() })))
                            .when(talk == Talk::Write, |d| d.child(div().truncate().text_size(text_px(ui::HEAD_TITLE)).font_weight(FontWeight::SEMIBOLD).child(if listing { t("这份稿件的历史对话") } else { t("助手写") })))
                            // The paper's panel has its title above; its history says whose it is.
                            .when(talk == Talk::Paper && listing, |d| d.child(div().truncate().font_weight(FontWeight::MEDIUM).child(if every { t("全部历史对话") } else if several > 1 { t("这几篇文献的历史对话") } else { t("这篇文献的历史对话") })))
                            .child(div().id(SharedString::from(format!("chat-scope-{side}"))).truncate().text_size(text_px(12.)).line_height(text_px(17.)).text_color(Theme::text_tertiary())
                                .when(!listing && brief != scope, |d| { let whole = scope.clone(); d.tooltip(move |_, cx| cx.new(|_| crate::write_assist::Tip(whole.clone())).into()) })
                                .child(match (listing, talk) {
                                _ if every => t("助手和各篇文献的对话，最近的在前").to_string(),
                                (true, Talk::Library) => t("和助手就整个文献库有过的对话；点开一次可以接着说").to_string(),
                                (true, Talk::Paper) if several > 1 => t("并排读这几篇时提过的问题和回答；点开一次对话可以接着问").to_string(),
                                (true, Talk::Paper) => t("就这篇文献提过的问题和回答；点开一次对话可以接着问").to_string(),
                                (true, Talk::Write) => t("和助手就这份稿件有过的对话；点开一次可以接着说").to_string(),
                                (false, _) => brief,
                            })),
                    )
                    .children(self.render_float_switch(talk, window, cx))
                    .when(talk != Talk::Write && !draft, |d| d.child(ui::ghost_button(SharedString::from(format!("chat-export-{side}")), Some("file-text"), Some(t("保存 / 导出").into())).on_click(self.on(Cmd::NoteOpen(Some(talk), true), cx))))
                    .when(listable, |d| d.child(ui::ghost_button("chat-materials", Some(if chat.materials_open { "chevron-up" } else { "list" }), Some(if chat.materials_open { t("收起").into() } else if draft { tf!("文献 {}", "Papers {}", lib.papers.len()).into() } else { t("文献").into() })).on_click(self.on(Cmd::ToggleMaterials, cx))))
                    // In a conversation not yet made a library, 历史 lists the other conversations and 新对话 is the assistant's empty page (`draft.rs`).
                    .when(!draft, |d| d.child(ui::ghost_button(SharedString::from(format!("chat-history-{side}")), Some(if listing { "arrow-left" } else { "history" }), Some(if listing { t("返回").into() } else { t("历史").into() })).on_click(self.on(Cmd::ToggleHistory(talk), cx))))
                    .when(draft, |d| d.child(ui::ghost_button(SharedString::from(format!("chat-history-{side}")), Some(if self.home.listing { "arrow-left" } else { "history" }), Some(if self.home.listing { t("返回").into() } else { t("历史").into() })).on_click(self.on(Cmd::Draft(crate::draft::Do::History), cx))))
                    .when(!chat.messages.is_empty() && !listing && !draft, |d| d.child(ui::ghost_button(SharedString::from(format!("chat-new-{side}")), Some("plus"), Some(t("新对话").into())).on_click(self.on(Cmd::NewChat(talk), cx))))
                    .when(draft && !self.home.listing, |d| d.child(ui::ghost_button(SharedString::from(format!("chat-new-{side}")), Some("plus"), Some(t("新对话").into())).on_click(self.on(Cmd::Draft(crate::draft::Do::New), cx))))
                    // So is a canvas closed beside it (`explore.rs`), in a conversation or in a library's 助手.
                    .when(talk == Talk::Library && !self.home.listing && lib.exploring.as_ref().is_some_and(|ex| ex.away), |d| d.child(ui::ghost_button("explore-show", Some("git-branch"), None).tooltip(ui::tip(t("把探索的画布放回对话右边"))).on_click(self.on(Cmd::Explore(crate::explore::Do::Show(true)), cx))))
                    // With none, where one begins (`explore_library.rs`): a library has its own way into 探索.
                    .when(talk == Talk::Library && !listing && !draft && lib.exploring.is_none() && lib.explore_side.start.is_none(), |d| d.child(ui::ghost_button("explore-start", Some("git-branch"), None).tooltip(ui::tip(t("探索一个方向：从这个文献库出发"))).on_click(self.on(Cmd::Explore(crate::explore::Do::Start(vec![])), cx))))
                    // And the report of a review (`referee.rs`).
                    .when(talk == Talk::Library && !self.home.listing && lib.refereeing.as_ref().is_some_and(|rv| rv.away), |d| d.child(ui::ghost_button("referee-show", Some("scan-text"), None).tooltip(ui::tip(t("把审稿报告放回对话右边"))).on_click(self.on(Cmd::Referee(crate::referee::Do::Beside(true)), cx))))
                    // And the record of a check of its data (`audit.rs`).
                    .when(talk == Talk::Library && !self.home.listing && (lib.auditing.is_some() || lib.picturing.is_some()) && !lib.audit_desk.open, |d| d.child(ui::ghost_button("audit-show", Some("search-check"), None).tooltip(ui::tip(t("把核查记录放回对话右边"))).on_click(self.on(Cmd::Audit(crate::audit::Do::Beside(true)), cx))))
                    // A manuscript closed beside the conversation is a click away.
                    .when(draft && !self.home.listing && self.draft_manuscript() && lib.writing.away, |d| d.child(ui::ghost_button("draft-manuscript-show", Some("file-text"), Some(t("稿件").into())).tooltip(ui::tip(t("把稿件放回对话右边"))).on_click(self.on(Cmd::Draft(crate::draft::Do::Manuscript(true)), cx))))
                    // One PDF being read goes into a library, whichever (shelve.rs); over the pages alone the paper's header says so.
                    .when(read && talk == Talk::Library, |d| d.children(self.shelve_button("shelve-chat", cx).map(|button| button.ml(px(4.)))))
                    // What it holds can go into a library there already (绑定到文献库, `written.rs`), or become a new one.
                    .when(draft && !read && self.libraries.iter().any(|info| !info.draft), |d| d.child(ui::ghost_button("draft-bind", Some("link-2"), None).tooltip(ui::tip(t("绑定到已有的文献库"))).on_click(self.on(Cmd::Written(crate::written::Do::AskBind(lib.info.id.clone())), cx))))
                    .when(draft && !read, |d| d.child(ui::secondary_button("draft-promote", t("建成文献库")).h(text_px(28.)).px(px(10.)).ml(px(4.)).text_size(text_px(12.)).on_click(self.on(Cmd::Draft(crate::draft::Do::Promote(lib.info.id.clone())), cx)))),
            )
            // Under the header, everything the panel of papers floats over: it pushes nothing down.
            .child(div().relative().flex().flex_col().flex_1().min_h_0()
            // A paper dragged out of the panel is let go anywhere in the conversation.
            .when(pinnable, |d| d.on_drop(cx.listener(|this, drag: &PaperDrag, window, cx| this.run(Cmd::Scope(ScopeDo::Pin(drag.id.clone())), window, cx))))
            .when(mentionable, |d| d.on_drop(cx.listener(move |this, drag: &PaperDrag, window, cx| this.run(Cmd::MentionPaper(talk, drag.id.clone()), window, cx))))
            // A press beside the panel puts it away, as with any floating thing; what it searched for stays.
            .when(materials.is_some(), |d| d.on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                if let Some(lib) = this.lib.as_mut() { lib.library_chat.materials_open = false }
                cx.notify();
            })))
            // A review's conversation says where the review stands among its steps. The step that is the person's to take is under the conversation (`render_review_next`), where the answer it is about ends.
            .when_some(review, |d, review| {
                let sections = if review.sections.is_empty() { String::new() } else { tf!("正文 {} 节", "{} sections", review.sections.len()) };
                let open = review.evidence_rows.iter().filter(|row| row.judgment == wisp_core::review::EvidenceJudgment::Unreviewed || !row.source_current || !review.linked(row)).count();
                let evidence = if open > 0 { tn!("{n} 条证据待判断", "{n} awaiting judgment", open, "evidence record") } else { String::new() };
                let counts = [sections, evidence].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
                let at = if review.completed { 5 } else { review.step() };
                let steps = REVIEW_STEPS.iter().enumerate().flat_map(|(n, name)| {
                    let n = n + 1;
                    // The framework a review went on without is neither done nor to come.
                    let skipped = n == 2 && at > 2 && review.framework.is_empty();
                    let color = if n == at { Theme::text() } else if n < at && !skipped { Theme::text_secondary() } else { Theme::text_tertiary() };
                    let step = div().flex().flex_none().items_center().gap(px(4.)).text_color(color)
                        .when(n == at, |d| d.font_weight(FontWeight::MEDIUM))
                        .child(if skipped { ui::icon("minus", 12., color).into_any_element() } else if n < at { ui::icon("check", 12., Theme::success()).into_any_element() } else { div().child(format!("{n}")).into_any_element() })
                        .child(t(name));
                    [(n > 1).then(|| ui::icon("chevron-right", 11., Theme::text_placeholder()).into_any_element()), Some(step.into_any_element())].into_iter().flatten()
                }).collect::<Vec<_>>();
                d.child(div().flex().flex_none().flex_wrap().items_center().gap(px(6.)).px(px(16.)).py(px(6.)).border_b_1().border_color(Theme::line()).bg(Theme::bg_sunken()).text_size(text_px(12.))
                    .children(steps)
                    .child(div().flex_1().min_w_0().pl(px(8.)).truncate().text_color(Theme::text_tertiary()).child(counts))
                    .child(ui::secondary_button("review-toggle", if chat.review_open { t("返回对话") } else { t("查看记录") }).h(text_px(26.)).on_click(self.on(Cmd::ToggleReview, cx))))
            })
            .child(body)
            // The sentences waiting for what they cite, over the box (引文核查).
            .when(talk == Talk::Library && !listing, |d| d.children(self.render_cite_checks(cx).map(|card| div().flex_none().px(px(side_pad + 16.)).pt(px(6.)).child(card))))
            .when(configured, |d| d.child(self.render_composer(talk, chat, &model, &effort, window_room, window, cx).px(px(side_pad))))
            // An old conversation on show without a model: it can be read, and says what asking on needs.
            .when(!configured && !listing && !chat.messages.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(8.))
                        .px(px(16.))
                        .py(px(10.))
                        .border_t_1()
                        .border_color(Theme::line())
                        .text_size(text_px(12.))
                        .text_color(Theme::text_tertiary())
                        .child(div().flex_1().min_w_0().child(t("接着问需要一个模型服务。")))
                        .child(ui::secondary_button(SharedString::from(format!("chat-settings-{side}")), t("打开设置")).h(text_px(28.)).on_click(self.on(Cmd::OpenSettings(SettingsPage::Ai), cx))),
                )
            })
            .children(materials))
            .into_any_element()
    }

    /// The assistant's page before anything is said: what it can be asked
    /// to do, by kind. A line is a request sent as it stands, or a command
    /// left in the box for its words to follow.
    fn render_start(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        enum Start {
            Say(&'static str),
            Command(&'static str),
            /// A file is picked to go with the next question: a Word file, or a PowerPoint file as the reference for slides.
            /// Its line ends in "…", as a line that opens a file dialog does; that the file can be dropped instead is its tooltip.
            Pick(&'static str, &'static str),
            /// 探索 begun from this library, in a column beside the conversation (`explore_library.rs`).
            Explore(&'static str, &'static str),
        }
        use Start::*;
        // In the order a library is worked through (find, sort, read, write), which a row of two reads left to right and one column top to bottom.
        // Inside a card the sentences come first and the commands last, so every card ends the same way.
        // `/search` looks inside the library (its full texts and records), so it is reading, not finding.
        let groups: [(&str, &str, &[Start]); 4] = [
            ("search", "找文献", &[Say("按这个文献库的主题在 PubMed 和 Europe PMC 试检索，看看还有哪些文献没有收进来。"), Say("给还没有 PDF 的文献查找开放全文。"), Explore("从这个文献库出发，探索一个方向…", "模型提出研究思路，逐个去数据库和这个文献库里查，思路和文献画在一张画布上")]),
            ("list-todo", "整理", &[Say("给这些文献按主题打上标签，优先用已有的标签。"), Say("把我还没读的文献里最值得先读的几篇加上星标。"), Say("读一遍这些文献，为自定义词条提出取值。")]),
            ("file-text", "读文献", &[Say("这些文献主要在研究哪些问题？按主题归类。"), Say("哪些文献的结论相互支持或矛盾？"), Say("我还没读的文献里，哪几篇最值得先读？为什么？"), Command("search"), Command("compare")]),
            ("pen-line", "写", &[Pick("给写好的 Word 文件换引用格式…", "选一个 .docx 文件，或把它拖进来"), Pick("照自己的一份幻灯片做汇报…", "选一个 .pptx 文件，或把它拖进来"), Command("review"), Command("write"), Command("cite")]),
        ];
        // A width of its own: a card that shares the row's width is measured before its lines wrap, and is then too short for them.
        // So the page's width is worked out here (less its padding, edge lines and a scroll bar): two cards to a row while each keeps a readable width, else one, as wide as reads well.
        const GAP: f32 = 12.;
        let page = f32::from(window.viewport_size().width) - self.sidebar_width(window) - self.detail_width(window);
        // Beside a canvas or a report the conversation is a column of the page.
        let column = self.lib.as_ref().map_or(0., |lib| if self.referee_on_show() || self.audit_on_show() { lib.library_chat.drawn_width } else if self.explore_on_show() { lib.explore_side.chat } else { 0. });
        let room = if column > 0. { column.min(page) } else { page } - 60.;
        let paired = room >= 2. * 270. + GAP;
        let width = if paired { ((room - GAP) / 2.).min(348.) } else { room.clamp(240., 520.) };
        let mut cards: Vec<Div> = groups.into_iter().map(|(icon, title, starts)| {
            let lines = starts.iter().enumerate().map(|(n, start)| {
                // Every line is the same block: one size, one leading, one inset, so a wrapped line goes back to the same left edge as the others.
                let line = div().id(SharedString::from(format!("start-{icon}-{n}"))).w_full().px(px(8.)).py(px(6.)).rounded(px(6.)).text_size(text_px(13.)).line_height(text_px(19.)).cursor_pointer().hover(|s| s.bg(Theme::hover())).active(|s| s.bg(Theme::pressed()));
                match start {
                    Say(text) => line.child(t(text)).on_click(self.on(Cmd::Suggest(Talk::Library, t(text).to_string()), cx)),
                    // One run of text, not two boxes: the command in the accent, what it does after it in the secondary colour.
                    Command(name) => {
                        let about = ai::SLASH.iter().find(|slash| slash.name == *name).map_or("", |slash| slash.about);
                        let command = format!("/{name}");
                        let lit = HighlightStyle { color: Some(Theme::accent()), font_weight: Some(FontWeight::MEDIUM), ..Default::default() };
                        line.text_color(Theme::text_secondary()).child(StyledText::new(format!("{command} {}", t(about))).with_highlights([(0..command.len(), lit)])).on_click(self.on(Cmd::StartCommand(name), cx))
                    }
                    Explore(text, tip) => line.child(t(text)).tooltip(ui::tip(t(tip))).on_click(self.on(Cmd::Explore(crate::explore::Do::Start(vec![])), cx)),
                    Pick(text, tip) => line.child(t(text)).tooltip(ui::tip(t(tip))).on_click(self.on(Cmd::AttachImages(Talk::Library), cx)),
                }
            });
            div()
                .flex()
                .flex_col()
                .flex_none()
                .w(px(width))
                .max_w_full()
                .p(px(6.))
                .rounded(px(10.))
                .border_1()
                .border_color(Theme::line())
                .bg(Theme::bg_body())
                // The kind is a quiet label on the lines' left edge; the card's edge already bounds it, so no line under it.
                .child(div().flex().items_center().gap(px(6.)).px(px(8.)).pt(px(6.)).pb(px(4.)).child(ui::icon(icon, 13., Theme::text_tertiary())).child(div().text_size(text_px(12.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text_tertiary()).child(t(title))))
                .children(lines)
        }).collect();
        // Nothing on the page gives way to the others when it is taller than the window: the page scrolls instead (a shrunk card would be squashed, the icon too).
        // Two to a row, both as tall as the taller (a row stretches its cards), so their edges line up across and down; one column below that.
        let mut rows = vec![];
        while !cards.is_empty() {
            let row: Vec<Div> = cards.drain(..if paired { 2.min(cards.len()) } else { 1 }).collect();
            rows.push(div().flex().flex_none().gap(px(GAP)).children(row));
        }
        div()
            .id("chat-start")
            .flex()
            .flex_col()
            .flex_1()
            .items_center()
            .w_full()
            .min_h_0()
            .overflow_y_scroll()
            .gap(px(6.))
            .px(px(24.))
            .pt(px(32.))
            .pb(px(24.))
            .child(div().flex().flex_none().items_center().justify_center().size(px(44.)).mb(px(4.)).rounded(px(12.)).bg(Theme::accent_soft()).child(ui::icon("sparkle", 22., Theme::accent())))
            .child(div().flex_none().text_size(text_px(16.)).font_weight(FontWeight::SEMIBOLD).child(t("交给助手")))
            .child(div().flex_none().max_w(px(if paired { 2. * width + GAP } else { width })).text_size(text_px(12.)).line_height(text_px(18.)).text_center().text_color(Theme::text_tertiary()).child(t("交代一件事，或者提一个问题。助手会自己检索和翻阅文献库，回答标出出处；要改动文献库时先问你。")))
            .child(div().flex().flex_col().flex_none().gap(px(GAP)).max_w_full().pt(px(18.)).children(rows))
            .into_any_element()
    }

    /// The papers the library's questions are put to, in a panel that
    /// floats over the conversation: with the labels of this conversation
    /// and what each was handed over as once the material is built; before
    /// that the papers of the current list, which its search box narrows
    /// (and the scope with them). A row opens the paper beside the
    /// conversation; dragged into the conversation, or by its plus, the
    /// paper is one of the few the first question is kept to.
    fn render_materials(&self, chat: &Chat, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        /// The rows drawn; a library of thousands is not a list to scroll through here.
        const LISTED: usize = 300;
        let lib = self.lib.as_ref().unwrap();
        // (paper, its label in this conversation, how its record was given, pages of its text given)
        // A conversation not yet made a library lists what it has kept, under the labels its answers use.
        let draft = lib.info.draft;
        let rows: Vec<(&wisp_core::model::Paper, String, &str, usize)> = match &chat.ctx {
            _ if draft => lib.papers.iter().map(|paper| (paper, chat.sources().iter().find(|source| source.paper_id == paper.id && source.library.is_empty()).map(|source| source.label.clone()).unwrap_or_default(), "", 0)).collect(),
            Some(ctx) => ctx.given.iter().filter(|given| lib.scope_has(&given.paper_id)).filter_map(|given| Some((lib.paper(&given.paper_id)?, ctx.sources.iter().find(|source| source.paper_id == given.paper_id).map(|source| source.label.clone()).unwrap_or_default(), given.record, given.pages))).collect(),
            None => lib.scope_listed().into_iter().map(|paper| (paper, String::new(), "", 0)).collect(),
        };
        let total = rows.len();
        let all = if draft { lib.papers.len() } else { chat.ctx.as_ref().map_or(lib.shown.len(), |ctx| ctx.given.len()) };
        let searching = lib.scope_hits.is_some();
        // Before the material is built a paper can be picked for the first question.
        let pinnable = chat.ctx.is_none() && !draft;
        // After it a paper can be named in the next question: dragged in, or taken with its plus.
        let mentionable = !pinnable;
        let note = if draft {
            t("这次对话收进的文献。把对话建成文献库时，它们就是文献库的文献；点一篇在右边打开。").to_string()
        } else if chat.ctx.is_some() {
            t("这次对话开始时交给模型的材料。助手还能用工具查到库里的其他文献；在这里点开一篇不会改变范围。把一篇拖进对话或点它的 +，就在问题里提到它。").to_string()
        } else if !lib.asked.is_empty() {
            tf!("第一个问题只读选定的 {} 篇。再拖进对话可以添加，在输入框上方可以移除。", "The first question reads only the {} picked papers. Drag more into the conversation to add them; remove them above the question box.", lib.asked.len())
        } else if searching {
            t("第一个问题默认带上找到的这些文献。把其中几篇拖进下面的对话，就只读那几篇。").to_string()
        } else {
            t("第一个问题默认带上当前列表的这些文献。在上面输入可以缩小范围；把其中几篇拖进下面的对话，就只读那几篇。").to_string()
        };
        let workspace = cx.entity().downgrade();
        let listed: Vec<Stateful<Div>> = rows.into_iter().take(LISTED).map(|(paper, label, record, pages)| {
            let by = [paper.authors.split([';', ',']).next().unwrap_or("").trim().to_string(), paper.year.map(|year| year.to_string()).unwrap_or_default()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
            // What the model has of it: the record, and how much of the text.
            let mut state = vec![];
            match record {
                "full" => state.push(t("完整记录").to_string()),
                "title" => state.push(t("仅题目").to_string()),
                "omitted" => state.push(t("未提供").to_string()),
                _ => {}
            }
            if pages > 0 { state.push(tf!("{pages} 页全文", "{pages} full-text pages")) }
            let (text, color) = match paper.fulltext.as_str() {
                "textless" => (t("PDF 无文字"), Theme::warning()),
                "stored" => (t("有全文"), Theme::text_tertiary()),
                _ => (t("无全文"), Theme::text_placeholder()),
            };
            let selected = lib.selected.as_deref() == Some(paper.id.as_str());
            let pinned = pinnable && lib.asked.contains(&paper.id);
            div()
                // By the paper, not the row's place: the list changes under a held row as the search is typed.
                .id(SharedString::from(format!("material-{}", paper.id)))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .h(text_px(30.))
                .px(px(8.))
                .rounded(px(6.))
                .cursor_pointer()
                .when(selected, |d| d.bg(Theme::accent_soft()))
                .when(!selected, |d| d.hover(|s| s.bg(Theme::hover())))
                .on_click(self.on(Cmd::Select(paper.id.clone()), cx))
                // Before the first question a row keeps it to the papers dragged in; after it, a row dragged in is named in the next question.
                .when(pinnable || mentionable, |d| {
                    let workspace = workspace.clone();
                    d.on_drag(PaperDrag { id: paper.id.clone(), title: paper.title.clone(), held: Point::default() }, move |drag, held, _, cx| {
                        workspace.update(cx, |this, cx| {
                            this.pinning = true;
                            cx.notify();
                        }).ok();
                        cx.new(|_| PaperDrag { held, ..drag.clone() })
                    })
                })
                .when(!label.is_empty(), |d| d.child(div().flex_none().w(px(34.)).text_size(text_px(12.)).font_weight(FontWeight::MEDIUM).text_color(Theme::accent()).child(label)))
                .child(div().flex_1().min_w_0().truncate().child(paper.title.clone()))
                .when(!by.is_empty(), |d| d.child(div().flex_none().max_w(px(150.)).truncate().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(by)))
                .when(!state.is_empty(), |d| d.child(div().flex_none().text_size(text_px(12.)).text_color(if record == "full" { Theme::text_secondary() } else { Theme::warning() }).child(state.join(" · "))))
                .child(div().flex_none().w(px(68.)).text_right().text_size(text_px(12.)).text_color(color).child(text))
                // The same as dragging the row into the conversation, for a hand that would rather click.
                .when(pinnable, |d| {
                    let (id, tip) = (paper.id.clone(), if pinned { t("不再限定这一篇") } else { t("只读这一篇（也可以把这一行拖进对话）") });
                    d.child(
                        div()
                            .id(SharedString::from(format!("material-pin-{}", paper.id)))
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .size(px(22.))
                            .rounded(px(6.))
                            .when(pinned, |d| d.bg(Theme::accent_soft()))
                            .hover(|s| s.bg(Theme::pressed()))
                            .tooltip(move |_, cx| cx.new(|_| crate::write_assist::Tip(tip.to_string())).into())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                // Not the row's click as well, which would open the paper.
                                cx.stop_propagation();
                                this.run(Cmd::Scope(if pinned { ScopeDo::Unpin(id.clone()) } else { ScopeDo::Pin(id.clone()) }), window, cx)
                            }))
                            .child(ui::icon(if pinned { "check" } else { "plus" }, 13., if pinned { Theme::accent() } else { Theme::text_tertiary() })),
                    )
                })
                // After it the plus names the paper in the question being written, as dragging the row in does.
                .when(mentionable, |d| {
                    let id = paper.id.clone();
                    d.child(
                        div()
                            .id(SharedString::from(format!("material-mention-{}", paper.id)))
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .size(px(22.))
                            .rounded(px(6.))
                            .hover(|s| s.bg(Theme::pressed()))
                            .tooltip(|_, cx| cx.new(|_| crate::write_assist::Tip(t("在问题里提到这一篇（也可以把这一行拖进对话）").to_string())).into())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.run(Cmd::MentionPaper(Talk::Library, id.clone()), window, cx)
                            }))
                            .child(ui::icon("plus", 13., Theme::text_tertiary())),
                    )
                })
        }).collect();
        let panel = div()
            .absolute()
            .top(px(6.))
            .left(px(12.))
            .right(px(12.))
            .max_h(relative(0.62))
            // The conversation under it hears nothing through it.
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .flex()
            .flex_col()
            .rounded(px(12.))
            .border_1()
            .border_color(Theme::line_strong())
            .bg(Theme::bg_body())
            .shadow(theme::shadow_panel())
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.))
                    .h(text_px(34.))
                    .mx(px(8.))
                    .mt(px(8.))
                    .px(px(10.))
                    .rounded(px(8.))
                    .bg(Theme::bg_sunken())
                    .border_1()
                    .border_color(if lib.scope_find.focus_handle(cx).is_focused(window) { Theme::accent() } else { Theme::bg_sunken() })
                    .child(ui::icon("search", 15., Theme::text_tertiary()))
                    .child(div().flex().flex_1().min_w_0().child(lib.scope_find.clone()))
                    .when(searching, |d| d.child(div().flex_none().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(format!("{total} / {all}"))).child(ui::ghost_button("materials-find-clear", Some("x"), None).h(text_px(22.)).min_w(px(22.)).on_click(self.on(Cmd::Scope(ScopeDo::ClearFind), cx)))),
            )
            .child(div().flex_none().px(px(16.)).pt(px(8.)).pb(px(4.)).text_size(text_px(12.)).line_height(text_px(17.)).text_color(Theme::text_tertiary()).child(note))
            .child(
                div()
                    .id("materials")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(8.))
                    .pb(px(8.))
                    .children(listed)
                    .when(total == 0, |d| d.child(div().px(px(8.)).py(px(10.)).text_color(Theme::text_tertiary()).child(if searching { t("没有符合的文献。换个词，或清空搜索。") } else { t("当前列表里没有文献。") })))
                    .when(total > LISTED, |d| d.child(div().px(px(8.)).py(px(6.)).text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(tf!("另有 {} 篇没有列出；再输入几个词可以找到。", "{} more papers not listed here; type a few more words to find them.", total - LISTED)))),
            );
        ui::fade_in("materials-in", panel).into_any_element()
    }

    /// What was said, in order: questions, the assistant's tool calls
    /// folded by run, the pieces of its answers with their sources.
    fn render_messages(&self, talk: Talk, chat: &Chat, review: Option<&wisp_core::review::Review>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let side = talk.side();
        // Without the animation the conversation says in its own lines that the assistant is at work; with it the face on the box does.
        let quiet = !theme::work_animation();
        let mut items: Vec<AnyElement> = vec![];
        // A conversation not yet made a library is one conversation: it is not branched.
        let draft = talk == Talk::Library && self.in_draft();
        // An answer can be added to a manuscript once there is one.
        let has_manuscript = self.lib.as_ref().is_some_and(|lib| !lib.writing.manuscripts.is_empty());
        // A citation clicked where it stands in the text; the one the pointer rests on has a card under it (`cite_card`).
        let workspace = cx.entity().downgrade();
        let hovering = workspace.clone();
        let cite = crate::markdown::Citing {
            click: std::rc::Rc::new(move |citation, window, cx| {
                workspace.update(cx, |this, cx| this.run(Cmd::GotoCited(talk, citation.label.clone(), citation.file, citation.page, citation.quote.clone()), window, cx)).ok();
            }),
            hover: Some(std::rc::Rc::new(move |answer, hover, _, cx| {
                hovering.update(cx, |this, cx| this.hover_cited(talk, answer, hover, cx)).ok();
            })),
        };
        let picker = cx.entity().downgrade();
        // The bar by a selection is drawn over everything after it: it gives way to what floats over the conversation, the right-click menu (which holds the same actions) among them.
        let covered = self.menu.is_some() || self.modal.is_some() || self.palette.is_some() || (talk == Talk::Library && chat.materials_open);
        // The review's card under the conversation offers to take the last answer.
        let offered = review.is_some_and(|review| !chat.busy && chat.pending.is_none() && review_offer(&chat.messages, chat.review_mark, review).is_some());
        // Only what is in or near the view is drawn whole (rows.rs): an item out of it, as it was when last drawn, stands
        // as an empty block of its height. The last two, a selection, a citation's card are always drawn whole.
        let (rows, band) = (&chat.rows, crate::rows::band(&chat.scroll));
        rows.frame();
        let papers = self.lib.as_ref().map_or(0, |lib| lib.papers.len());
        let common = crate::memo::key(((crate::rows::look(), chat.drawn_width.to_bits(), chat.busy, chat.pending.is_some(), chat.running.len(), chat.steps), (quiet, has_manuscript, draft, offered, covered), (review.map(|review| review.step()), chat.review_mark, chat.sources().len(), chat.checks.len(), papers)));
        let item_print = |from: usize, to: usize| -> u64 {
            let said: Vec<u64> = (from..to).map(|k| match &chat.messages[k] {
                ChatItem::User { text, images, files, .. } => {
                    let pasted: Vec<Option<(usize, usize, bool)>> = files.iter().map(|file| chat.pasted_cache.get(file).map(|c| (c.chars, c.lines, c.missing))).collect();
                    let open: Vec<usize> = (0..files.len()).filter(|f| chat.pasted_open.contains(&(k, *f))).collect();
                    crate::memo::key((0, text, images.iter().map(|image| &image.id).collect::<Vec<_>>(), files, pasted, open, chat.expanded_messages.contains(&k)))
                }
                ChatItem::Answer(text) => crate::memo::key((1, text, chat.sources_open.contains(&k), k + 1 == chat.messages.len(), matches!(chat.messages.get(k + 1), Some(ChatItem::User { .. }))))
                ,
                ChatItem::Tool { call, result, images } => crate::memo::key((2, call, result, images.iter().map(|image| &image.id).collect::<Vec<_>>(), chat.tools_open.contains(&k))),
            }).collect();
            crate::memo::key((common, said))
        };
        let picked_in = |from: usize, to: usize| self.picked.as_ref().is_some_and(|picked| (from..to).any(|k| keyed_by(&picked.key, side, k)));
        let mut i = 0;
        // The row of the thing said the conversation was opened at (`Chat::goto`), by its place among the page's rows.
        let mut stand = None;
        while i < chat.messages.len() {
            // Where a compacted conversation goes on from its summary: above the first thing the model still has as it was said.
            if chat.compacted.as_ref().is_some_and(|compacted| compacted.at == i) { items.push(self.render_compacted(talk, chat, cx)) }
            let next = if matches!(chat.messages[i], ChatItem::Tool { .. }) { (i..chat.messages.len()).find(|k| !matches!(chat.messages[*k], ChatItem::Tool { .. })).unwrap_or(chat.messages.len()) } else { i + 1 };
            if chat.goto.is_some_and(|at| (i..next).contains(&at)) { stand = Some(items.len()) }
            let (row, print) = (crate::memo::key((side, i)), item_print(i, next));
            let live = next + 2 > chat.messages.len() || picked_in(i, next) || chat.picked.is_some_and(|(at, ..)| (i..next).contains(&at)) || chat.cite_hover.as_ref().is_some_and(|hover| hover.at.answer == format!("answer-{side}-{i}"));
            if rows.stands_empty(row, print, live, &band) {
                items.push(rows.row(&chat.scroll, row, print, live, None, || div().into_any_element()));
                i = next;
                continue;
            }
            let kept = |item: AnyElement| rows.row(&chat.scroll, row, print, live, None, || item);
            let content = match &chat.messages[i] {
                ChatItem::User { text, images, files, .. } => {
                    // The things named with @ read as their short names, in the accent; 复制 copies the question so.
                    let (shown, marks) = self.mention_shown(talk, text);
                    // The passages it begins with (what was selected in the manuscript, words of an answer quoted: `quoting`) are
                    // drawn apart from the person's words, each a quotation over them: a long one does not push the question out of sight.
                    let quoted = wisp_core::quoting::read(&shown);
                    let marks: Vec<(std::ops::Range<usize>, Option<Cmd>)> = marks.into_iter().filter(|(range, _)| range.start >= quoted.rest).map(|(range, cmd)| (range.start - quoted.rest..range.end - quoted.rest, cmd)).collect();
                    let said = shown[quoted.rest..].to_string();
                    let text = &said;
                    // Three lines of each, all of it once the question is unfolded (a click on it), where its words can be selected.
                    let unfolded = chat.expanded_messages.contains(&i);
                    let passages: Vec<AnyElement> = quoted.passages.iter().enumerate().map(|(q, passage)| {
                        let words = if unfolded { self.selectable_marked_or_click(format!("asked-quote-text-{side}-{i}-{q}"), passage.text.clone(), vec![], Cmd::ToggleMessage(talk, i), cx).into_any_element() } else { div().line_clamp(3).text_ellipsis().child(ui::one_line(&passage.text)).into_any_element() };
                        div()
                            .id(SharedString::from(format!("asked-quote-{side}-{i}-{q}")))
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .max_w(relative(0.85))
                            .pl(px(10.))
                            .pr(px(12.))
                            .py(px(6.))
                            .rounded(px(8.))
                            .border_l_2()
                            .border_color(Theme::line_strong())
                            .bg(Theme::bg_sunken())
                            .cursor_pointer()
                            .on_click(self.on(Cmd::ToggleMessage(talk, i), cx))
                            .child(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).child(words))
                            .when(!passage.from.is_empty(), |d| d.child(div().truncate().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(passage.from.clone())))
                            .into_any_element()
                    }).collect();
                    let lib_dir = self.lib.as_ref().map(|lib| lib.info.dir.clone());
                    let reveal_tip = if cfg!(target_os = "macos") { t("在访达中显示") } else if cfg!(target_os = "windows") { t("在资源管理器中显示") } else { t("在文件管理器中显示") };
                    let mut file_chips: Vec<AnyElement> = vec![];
                    let mut expanded_files: Vec<AnyElement> = vec![];
                    for (f_idx, file) in files.iter().enumerate() {
                        if wisp_core::pasted::is_pasted_file(file) {
                            let cached = chat.pasted_cache.get(file);
                            let open = chat.pasted_open.contains(&(i, f_idx));
                            let abs = lib_dir.as_deref().map(|dir| wisp_core::pasted::resolve(dir, file));
                            let file_name = std::path::Path::new(file).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| file.clone());
                            let chip_label = match cached {
                                Some(c) if !c.missing => tf!("粘贴文本 · {} 字 · {} 行", "Pasted text · {} chars · {} lines", c.chars, c.lines),
                                _ => ui::one_line(&file_name),
                            };
                            let tip = match abs.as_ref() {
                                Some(path) => tf!("点击查看或收起全文 · {}", "Click to show or hide full text · {}", path.display()),
                                None => t("点击查看或收起全文").to_string(),
                            };
                            file_chips.push(
                                div()
                                    .id(SharedString::from(format!("pasted-chip-{side}-{i}-{f_idx}")))
                                    .flex()
                                    .flex_none()
                                    .items_center()
                                    .gap(px(6.))
                                    .max_w(px(320.))
                                    .h(text_px(26.))
                                    .px(px(8.))
                                    .rounded(px(8.))
                                    .border_1()
                                    .border_color(if open { Theme::accent() } else { Theme::line() })
                                    .bg(if open { Theme::accent_soft() } else { Theme::bg_body() })
                                    .text_size(text_px(12.))
                                    .text_color(if open { Theme::text() } else { Theme::text_secondary() })
                                    .cursor_pointer()
                                    .hover(|s| s.bg(Theme::hover()).border_color(Theme::accent()))
                                    .tooltip(ui::tip(tip))
                                    .on_click(self.on(Cmd::TogglePastedFile(talk, i, f_idx), cx))
                                    .child(ui::icon("file-text", 13., if open { Theme::accent() } else { Theme::text_tertiary() }))
                                    .child(div().min_w_0().truncate().child(chip_label))
                                    .child(ui::icon(if open { "chevron-up" } else { "chevron-down" }, 11., Theme::text_tertiary()))
                                    .into_any_element(),
                            );
                            if open {
                                let (head_meta, body_el, copy_text) = match cached {
                                    Some(c) if !c.missing => {
                                        let (slice, clipped) = wisp_core::pasted::clip_for_display(&c.text);
                                        let body = div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(8.))
                                            .child(self.selectable(format!("pasted-text-{side}-{i}-{f_idx}"), slice.to_string(), cx).text_size(text_px(12.)).line_height(text_px(19.)).text_color(Theme::text()))
                                            .when(clipped, |d| d.child(div().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(t("内容非常长，这里只显示开头部分；点右上角「复制」或打开本地文件可看完整内容。"))))
                                            .into_any_element();
                                        (tf!("{file_name} · {} 字 · {} 行", "{file_name} · {} chars · {} lines", c.chars, c.lines), body, Some(c.text.clone()))
                                    }
                                    _ => (
                                        file_name.clone(),
                                        div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(t("本地文本文件已不存在或无法读取。")).into_any_element(),
                                        None,
                                    ),
                                };
                                let reveal_path = abs.filter(|p| p.exists());
                                expanded_files.push(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .w_full()
                                        .max_w(relative(0.85))
                                        .rounded(px(12.))
                                        .border_1()
                                        .border_color(Theme::line())
                                        .bg(Theme::bg_sunken())
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.))
                                                .px(px(10.))
                                                .py(px(6.))
                                                .border_b_1()
                                                .border_color(Theme::line())
                                                .text_size(text_px(12.))
                                                .text_color(Theme::text_tertiary())
                                                .child(ui::icon("file-text", 12., Theme::accent()))
                                                .child(div().flex_1().min_w_0().truncate().child(head_meta))
                                                .when_some(copy_text, |d, full| d.child(ui::icon_action(SharedString::from(format!("pasted-copy-{side}-{i}-{f_idx}")), "copy", Theme::text_tertiary(), t("复制全部内容")).on_click(self.on(Cmd::CopyText(full), cx))))
                                                .when_some(reveal_path, |d, path| d.child(ui::icon_action(SharedString::from(format!("pasted-reveal-{side}-{i}-{f_idx}")), "folder-open", Theme::text_tertiary(), reveal_tip).on_click(self.on(Cmd::RevealPath(path), cx))))
                                                .child(ui::icon_action(SharedString::from(format!("pasted-close-{side}-{i}-{f_idx}")), "chevron-up", Theme::text_tertiary(), t("收起")).on_click(self.on(Cmd::TogglePastedFile(talk, i, f_idx), cx))),
                                        )
                                        .child(div().id(SharedString::from(format!("pasted-body-{side}-{i}-{f_idx}"))).max_h(px(360.)).overflow_y_scroll().px(px(12.)).py(px(8.)).child(body_el))
                                        .into_any_element(),
                                );
                            }
                        } else {
                            file_chips.push(document_chip(file).into_any_element());
                        }
                    }
                    // Moderately long user messages collapse by default and expand on click.
                    let mark_ranges: Vec<std::ops::Range<usize>> = marks.iter().map(|(r, _)| r.clone()).collect();
                    let cut = wisp_core::pasted::collapse_cut(text, &mark_ranges);
                    let collapsed = cut.is_some() && !chat.expanded_messages.contains(&i);
                    let bubble = (!text.is_empty()).then(|| {
                        let shell = div().flex().flex_col().gap(px(6.)).max_w(relative(0.85)).px(px(14.)).py(px(9.)).rounded(px(16.)).bg(Theme::groove());
                        if let Some(at) = cut.filter(|_| collapsed) {
                            let preview = format!("{}…", &text[..at]);
                            let preview_marks: Vec<_> = marks.iter().filter(|(r, _)| r.end <= at).cloned().collect();
                            let stats = wisp_core::pasted::stats(text);
                            shell
                                .child(self.selectable_marked_or_click(format!("asked-{side}-{i}"), preview, preview_marks, Cmd::ToggleMessage(talk, i), cx).line_height(theme::body_line(21.)))
                                .child(
                                    div()
                                        .id(SharedString::from(format!("asked-toggle-{side}-{i}")))
                                        .flex()
                                        .items_center()
                                        .gap(px(4.))
                                        .pt(px(5.))
                                        .border_t_1()
                                        .border_color(Theme::line())
                                        .text_size(text_px(12.))
                                        .text_color(Theme::accent())
                                        .cursor_pointer()
                                        .hover(|s| s.opacity(0.8))
                                        .on_click(self.on(Cmd::ToggleMessage(talk, i), cx))
                                        .child(ui::icon("chevron-down", 12., Theme::accent()))
                                        .child(tf!("展开全文（{} 字 · {} 行）", "Show full text ({} chars · {} lines)", stats.chars, stats.lines)),
                                )
                        } else if cut.is_some() {
                            shell
                                .child(self.selectable_marked(format!("asked-{side}-{i}"), text.clone(), marks.clone(), cx).line_height(theme::body_line(21.)))
                                .child(
                                    div()
                                        .id(SharedString::from(format!("asked-toggle-{side}-{i}")))
                                        .flex()
                                        .items_center()
                                        .gap(px(4.))
                                        .pt(px(5.))
                                        .border_t_1()
                                        .border_color(Theme::line())
                                        .text_size(text_px(12.))
                                        .text_color(Theme::text_tertiary())
                                        .cursor_pointer()
                                        .hover(|s| s.text_color(Theme::text_secondary()))
                                        .on_click(self.on(Cmd::ToggleMessage(talk, i), cx))
                                        .child(ui::icon("chevron-up", 12., Theme::text_tertiary()))
                                        .child(t("收起")),
                                )
                        } else {
                            self.selectable_marked(format!("asked-{side}-{i}"), text.clone(), marks.clone(), cx).max_w(relative(0.85)).px(px(14.)).py(px(9.)).rounded(px(16.)).bg(Theme::groove()).line_height(theme::body_line(21.))
                        }
                    });
                    // What can be done with a question shows under it while the pointer is over it: quiet otherwise, and nothing while an answer is on its way.
                    let group = SharedString::from(format!("asked-row-{side}-{i}"));
                    items.push(kept(
                        div()
                            .group(group.clone())
                            .flex()
                            .flex_col()
                            .items_end()
                            .gap(px(6.))
                            .when(!images.is_empty(), |d| d.child(div().flex().flex_wrap().justify_end().gap(px(6.)).max_w(relative(0.85)).children(images.iter().enumerate().map(|(img_idx, picture)| thumbnail(SharedString::from(format!("asked-img-{side}-{i}-{img_idx}")), picture, 96., self, cx)))))
                            .when(!file_chips.is_empty(), |d| d.child(div().flex().flex_wrap().justify_end().gap(px(6.)).max_w(relative(0.85)).children(file_chips)))
                            .children(expanded_files)
                            .children(passages)
                            .children(bubble)
                            .when(!chat.busy, |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(2.))
                                        .mt(px(-4.))
                                        .invisible()
                                        .group_hover(group, |s| s.visible())
                                        .when(!shown.is_empty(), |d| d.child(ui::icon_action(SharedString::from(format!("asked-copy-{side}-{i}")), "copy", Theme::text_tertiary(), t("复制")).on_click(self.on(Cmd::CopyText(shown.clone()), cx))))
                                        .child(ui::icon_action(SharedString::from(format!("asked-retract-{side}-{i}")), "undo-2", Theme::text_tertiary(), t("撤回：这个问题和之后的对话撤下，原话回到输入框，改了可以再发")).on_click(self.on(Cmd::Retract(talk, i), cx))),
                                )
                            })
                            .into_any_element(),
                    ));
                    i += 1;
                    continue;
                }
                // What the assistant did between two pieces of its answer: one line for the run of calls, the calls themselves on request.
                ChatItem::Tool { .. } => {
                    let first = i;
                    let mut run: Vec<(&str, &Option<(String, bool)>)> = vec![];
                    let mut drawn: Vec<&ChatImage> = vec![];
                    while let Some(ChatItem::Tool { call, result, images }) = chat.messages.get(i) {
                        run.push((call.as_str(), result));
                        drawn.extend(images);
                        i += 1;
                    }
                    let figures = (!drawn.is_empty()).then(|| div().flex().flex_wrap().gap(px(8.)).children(drawn.iter().enumerate().map(|(n, picture)| figure(SharedString::from(format!("drawn-{side}-{first}-{n}")), picture, self, cx))));
                    if let Some(figures) = figures {
                        items.push(kept(div().flex().flex_col().gap(px(8.)).child(self.render_tools(talk, chat, first, &run, cx)).child(figures).into_any_element()));
                        continue;
                    }
                    items.push(kept(self.render_tools(talk, chat, first, &run, cx)));
                    continue;
                }
                ChatItem::Answer(text) => text,
            };
            // The last piece, still without text: the model is reading or thinking. The face on the box says so
            // (`face_on_box`); without the animation a line here does.
            if content.is_empty() {
                let (activity, words) = if chat.steps > 1 { (Activity::Reading, t("正在整理查到的内容…")) } else { (Activity::Thinking, t("正在阅读文献并思考…")) };
                if quiet { items.push(working_line(side, activity, Some(words), Some(elapsed(chat)))) }
                i += 1;
                continue;
            }
            // What is selected in this answer, and the pointer's way of saying where it is.
            let picked = chat.picked_range().filter(|(at, ..)| *at == i).map(|(_, from, to)| (from, to));
            let holding = chat.picked.is_some_and(|(.., held)| held);
            let pick = picker.clone();
            let answer = format!("answer-{side}-{i}");
            let selecting = crate::markdown::Selecting {
                selected: picked,
                marks: vec![],
                spot: None,
                pointer: std::rc::Rc::new(move |pointer, place, window, cx| {
                    pick.update(cx, |this, cx| {
                        this.run(Cmd::PickText(talk, i, pointer, place), window, cx);
                        cx.notify();
                    })
                    .ok();
                }),
                drawn: {
                    let (scroll, measured) = (chat.scroll.clone(), picker.clone());
                    std::rc::Rc::new(move |drawn, window, cx| {
                        // In terms scrolling leaves alone: from the answer, and the answer in the scrolled content.
                        let (view, offset) = (scroll.bounds(), scroll.offset());
                        let spot = Spot { start: drawn.start - drawn.origin, end: drawn.end - drawn.origin, line: drawn.line, answer: drawn.origin - view.origin - offset, view: view.size };
                        let measured = measured.clone();
                        window.defer(cx, move |_, cx| {
                            measured.update(cx, |this, cx| {
                                let Some(chat) = this.lib.as_mut().map(|lib| lib.chat_mut(talk)) else { return };
                                if chat.spot != Some(spot) {
                                    chat.spot = Some(spot);
                                    cx.notify();
                                }
                            })
                            .ok();
                        });
                    })
                },
            };
            // Where the bar of what can be done with the selection goes, once it is made and drawn, and how wide it may be.
            // Its size is known from the frame before; the first time, that of the bar with its two buttons.
            let bar = chat.spot.filter(|_| picked.is_some() && !holding && !covered).and_then(|spot| Some((spot.bar_at(chat.scroll.offset(), chat.bar_size.unwrap_or(size(px(156.), px(30.))))?, spot.view.width - px(12.))));
            let sources = self.render_sources(talk, chat, i, content, cx);
            // Under the last piece of a finished answer: a button that copies the whole of it, pieces between tool calls included.
            let last = i + 1 == chat.messages.len();
            let whole = ((last && !chat.busy) || matches!(chat.messages.get(i + 1), Some(ChatItem::User { .. }))).then(|| {
                let from = chat.messages[..i].iter().rposition(|item| matches!(item, ChatItem::User { .. })).map_or(0, |at| at + 1);
                let question = match from.checked_sub(1).and_then(|at| chat.messages.get(at)) {
                    Some(ChatItem::User { text, .. }) => text.clone(),
                    _ => String::new(),
                };
                (question, chat.messages[from..=i].iter().filter_map(|item| if let ChatItem::Answer(text) = item { Some(text.as_str()) } else { None }).collect::<Vec<_>>().join("\n\n"))
            });
            items.push(kept(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(crate::markdown::render(&answer, content, Some(cite.clone()), Some(selecting)).on_mouse_down(MouseButton::Right, self.on_context(MenuKind::Answer(talk, content.to_string()), cx)))
                    .children(self.render_cite_card(chat, &answer, content))
                    // What is selected in this answer, in a bar by the selection: taken into the box to ask on, copied, or kept.
                    .when_some(bar, |d, (at, widest)| {
                        let measured = picker.clone();
                        d.relative().child(deferred(
                            div()
                                .id(SharedString::from(format!("picked-bar-{side}")))
                                .absolute()
                                .left(at.x)
                                .top(at.y)
                                .max_w(widest)
                                .flex_wrap()
                                .p(px(3.))
                                .rounded(px(8.))
                                .bg(Theme::bg_body())
                                .border_1()
                                .border_color(Theme::line_strong())
                                .shadow(crate::theme::shadow_card())
                                .block_mouse_except_scroll()
                                // A press on the bar is not a press elsewhere, which would end the selection.
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                // How big the bar came out: where it goes next frame, near an edge, goes by it.
                                .child(canvas(move |bounds, window, cx| {
                                    let size = bounds.size;
                                    window.defer(cx, move |_, cx| {
                                        measured.update(cx, |this, cx| {
                                            let Some(chat) = this.lib.as_mut().map(|lib| lib.chat_mut(talk)) else { return };
                                            if chat.bar_size != Some(size) {
                                                chat.bar_size = Some(size);
                                                cx.notify();
                                            }
                                        })
                                        .ok();
                                    });
                                }, |_, _, _, _| {}).absolute().top_0().left_0().size_full())
                                .flex()
                                .items_center()
                                .gap(px(2.))
                                .child(ui::ghost_button(SharedString::from(format!("picked-quote-{side}-{i}")), Some("message-square"), Some(t("引用追问").into())).h(text_px(24.)).text_size(text_px(12.)).text_color(Theme::accent()).on_click(self.on(Cmd::QuotePicked(talk), cx)))
                                .child(ui::ghost_button(SharedString::from(format!("picked-copy-{side}-{i}")), Some("copy"), Some(t("复制").into())).h(text_px(24.)).text_size(text_px(12.)).on_click(self.on(Cmd::CopyPicked(talk), cx)))
                                .when(talk == Talk::Library && review.is_none() && has_manuscript, |d| d.child(ui::ghost_button(SharedString::from(format!("picked-insert-{side}-{i}")), Some("plus"), Some(t("所选插入稿件").into())).h(text_px(24.)).text_size(text_px(12.)).text_color(Theme::accent()).on_click(self.on_menu(MenuKind::InsertInto(None), cx))))
                                // In a review's conversation, the part selected can be kept in place of the whole answer.
                                .when_some(review, |d, review| {
                                    let text = chat.picked_text().unwrap_or_default();
                                    let (label, what) = match review.step() { 1 => (t("所选采用为写作要求"), crate::app::ReviewDo::Requirements), 2 => (t("所选采用为初步框架"), crate::app::ReviewDo::Framework), 3 => (t("所选采用为大纲"), crate::app::ReviewDo::Outline), _ => (t("所选存为正文"), crate::app::ReviewDo::Section) };
                                    d.child(ui::ghost_button(SharedString::from(format!("picked-review-{side}-{i}")), Some("check"), Some(label.into())).h(text_px(24.)).text_size(text_px(12.)).text_color(Theme::accent()).on_click(self.on(Cmd::Review(what, text.clone()), cx)))
                                        .when(review.step() == 4, |d| d.child(ui::ghost_button(SharedString::from(format!("picked-evidence-{side}-{i}")), Some("plus"), Some(t("记为论断").into())).h(text_px(24.)).text_size(text_px(12.)).text_color(Theme::accent()).on_click(self.on(Cmd::EditReviewEvidence(None, text), cx))))
                                }),
                        ).with_priority(1))
                    })
                    .children(sources)
                    .when_some(whole, |d, (question, whole)| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .flex_wrap()
                                .gap(px(2.))
                                .child(ui::ghost_button(SharedString::from(format!("copy-{side}-{i}")), Some("copy"), None).h(text_px(24.)).min_w(px(24.)).opacity(0.7).tooltip(ui::tip(t("复制"))).on_click(self.on(Cmd::CopyText(whole.clone()), cx)))
                                // The last answer can be asked for again; any answer can start a conversation of its own that goes on from it. A review's conversation is the review's record, and stays one.
                                .when(last, |d| d.child(ui::ghost_button(SharedString::from(format!("regenerate-{side}-{i}")), Some("refresh-cw"), None).h(text_px(24.)).min_w(px(24.)).opacity(0.7).tooltip(ui::tip(t("重新回答"))).on_click(self.on(Cmd::Regenerate(talk, i), cx))))
                                .when(!chat.busy && review.is_none() && !draft, |d| d.child(ui::ghost_button(SharedString::from(format!("fork-{side}-{i}")), Some("git-branch"), None).h(text_px(24.)).min_w(px(24.)).opacity(0.7).tooltip(ui::tip(t("从这里分支：到这条回答为止另开一个对话，原对话留在历史里"))).on_click(self.on(Cmd::Fork(talk, i), cx))))
                                // A review's answers go to its record, step by step; any other answer about the library can become a manuscript as it is.
                                .when(talk == Talk::Library && review.is_none() && !whole.trim().is_empty(), |d| d.child(ui::ghost_button(SharedString::from(format!("manuscript-{side}-{i}")), Some("pen-line"), Some(t("保存为新稿件").into())).h(text_px(24.)).text_size(text_px(12.)).opacity(0.7).on_click(self.on(Cmd::AnswerToManuscript(question.clone(), whole.clone()), cx))))
                                .when(talk == Talk::Library && review.is_none() && has_manuscript && !whole.trim().is_empty(), |d| d.child(ui::ghost_button(SharedString::from(format!("insert-{side}-{i}")), Some("plus"), Some(t("插入到稿件").into())).h(text_px(24.)).text_size(text_px(12.)).opacity(0.7).on_click(self.on_menu(MenuKind::InsertInto(Some(whole.clone())), cx))))
                                // The answer the conversation ends with has its button in the review's card just under it, said once; an answer the record holds already is not offered to another step.
                                .when_some(review.filter(|review| !(last && offered) && !review_holds(review, &whole)), |d, review| {
                                    use crate::app::ReviewDo;
                                    let mut button = |key: &'static str, label: &'static str, what: ReviewDo| ui::ghost_button(SharedString::from(format!("review-{key}-{side}-{i}")), Some("check"), Some(label.into())).h(text_px(24.)).text_size(text_px(12.)).opacity(0.7).on_click(self.on(Cmd::Review(what, whole.clone()), cx));
                                    // Only what the step in hand takes: the rest is changed in the record.
                                    match review.step() {
                                        1 => d.child(button("requirements", t(review_take(1)), ReviewDo::Requirements)),
                                        2 => d.child(button("framework", t(review_take(2)), ReviewDo::Framework)),
                                        3 => d.child(button("outline", t(review_take(3)), ReviewDo::Outline)),
                                        _ => d.child(button("section", t(review_take(4)), ReviewDo::Section)).when(!review.sections.is_empty(), |d| d.child(button("checks", t("记录检查"), ReviewDo::Checks))),
                                    }
                                })
                                // An answer about one paper can join that paper's notes; one about the library names many.
                                .when(talk == Talk::Paper, |d| d.child(ui::ghost_button(SharedString::from(format!("note-{side}-{i}")), Some("pen-line"), Some(t("存为笔记").into())).h(text_px(24.)).text_size(text_px(12.)).opacity(0.7).on_click(self.on(Cmd::AnswerToNote(question, whole), cx)))),
                        )
                    })
                    .into_any_element(),
            ));
            i += 1;
        }
        // That row at the top of the view, once this frame is laid out.
        if let Some(row) = stand { chat.scroll.scroll_to_top_of_item(row) }
        // All that was said is summarised: the line stands under it.
        if chat.compacted.as_ref().is_some_and(|compacted| compacted.at >= chat.messages.len()) { items.push(self.render_compacted(talk, chat, cx)) }
        // The summary is being written: the answer waits for it.
        if quiet && chat.compacting {
            items.push(working_line(side, Activity::Compacting, Some(t("对话太长，正在把较早的部分压缩成摘要…")), None));
        }
        // Text has arrived and more is on its way (a tool call being written, the next piece): the mark keeps turning under it.
        if quiet && chat.busy && !chat.compacting && chat.pending.is_none() && matches!(chat.messages.last(), Some(ChatItem::Answer(text)) if !text.is_empty()) {
            items.push(working_line(side, Activity::Writing, None, Some(elapsed(chat))));
        }
        // A section about to be written anew is asked about where its text is (`render_proposal`): while that is on show the
        // conversation only says so, in a line, and does not ask the same thing a second time.
        let in_place = chat.pending.as_ref().filter(|pending| talk == Talk::Write && pending.calls.iter().filter(|call| call.confirm).count() == 1).and_then(|_| {
            let writing = &self.lib.as_ref()?.writing;
            let proposal = writing.agent.proposal.as_ref().filter(|proposal| !writing.reading && proposal.section == writing.section_id)?;
            Some(writing.section().map(|section| section.name.clone()).unwrap_or_default()).zip(Some(proposal.replacing))
        });
        if let Some((section, replacing)) = &in_place {
            let count = |n: usize| crate::write::count_label(n, replacing.letters);
            let (before, after) = (count(replacing.before), count(replacing.after));
            items.push(div().flex().items_center().gap(px(6.)).text_size(text_px(13.)).text_color(Theme::text_secondary()).child(ui::icon("info", 14., Theme::accent())).child(tf!("助手想整节重写「{section}」（{before} → {after}），等你在稿件上允许或不允许", "The assistant wants to rewrite the whole of “{section}” ({before} → {after}); allow it or not on the manuscript")).into_any_element());
        }
        if let Some(pending) = chat.pending.as_ref().filter(|_| in_place.is_none()) {
            let button = |name: &str, label: &'static str, consent: Consent, this: &Self, cx: &mut Context<Self>| {
                let id = SharedString::from(format!("consent-{name}-{side}"));
                let shell = if consent == Consent::Once { ui::primary_button(id, label) } else { ui::secondary_button(id, label) };
                shell.h(text_px(28.)).on_click(this.on(Cmd::AnswerTools(talk, consent), cx))
            };
            items.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .p(px(12.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(Theme::line_strong())
                    .bg(Theme::bg_sunken())
                    .child(div().flex().items_center().gap(px(6.)).font_weight(FontWeight::MEDIUM).child(ui::icon("info", 14., Theme::accent())).child(if pending.calls.iter().any(|call| call.confirm && call.every_time()) { t("助手想在这台电脑上运行下面的程序，等你同意") } else if pending.calls.iter().any(|call| call.confirm && call.outside.is_some()) { t("助手想执行下面的操作，等你同意") } else if pending.calls.iter().filter(|call| call.confirm).all(|call| wisp_core::facing::WRITES.contains(&call.name.as_str())) { t("助手想改动译稿，等你同意") } else if pending.calls.iter().filter(|call| call.confirm).all(|call| wisp_core::tools::MANUSCRIPT.contains(&call.name.as_str()) || wisp_core::facing::WRITES.contains(&call.name.as_str())) { t("助手想改动稿件，等你同意") } else if draft { t("助手想收进或改动这次对话里的文献，等你同意") } else { t("助手想改动文献库，等你同意") }))
                    .children(pending.calls.iter().enumerate().filter(|(_, call)| call.confirm).map(|(n, call)| {
                        let line = div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).child(crate::i18n::tool_call(&call.line));
                        if call.details.is_empty() { return div().pl(px(20.)).child(line) }
                        // What a plugin would run, as it was written: every line of the code, in the letters of code, none cut at the edge.
                        if call.every_time() {
                            let rows = call.details.iter().map(|detail| div().flex_none().w_full().min_h(text_px(18.)).child(detail.clone()));
                            return div().pl(px(20.)).flex().flex_col().gap(px(4.)).child(line).child(div().id(SharedString::from(format!("consent-code-{side}-{n}"))).flex().flex_col().max_h(px(320.)).overflow_y_scroll().px(px(10.)).py(px(6.)).rounded(px(8.)).bg(Theme::bg_body()).border_1().border_color(Theme::line()).font_family(theme::MONO_FONT).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text()).children(rows));
                        }
                        // What it would change, paper by paper: all of it, in a box that scrolls when it is long.
                        let rows = call.details.iter().map(|detail| {
                            // A title may hold a colon of its own: the line is cut where the title's bracket closes.
                            let (title, change) = detail.split_once("》：").map(|(title, change)| (format!("{title}》"), change)).unwrap_or((detail.clone(), ""));
                            div().flex().flex_col().py(px(3.)).text_size(text_px(12.)).line_height(text_px(18.)).child(div().truncate().text_color(Theme::text_tertiary()).child(crate::i18n::phrase(&title))).child(div().text_color(Theme::text()).child(crate::i18n::phrase(change)))
                        });
                        div().pl(px(20.)).flex().flex_col().gap(px(4.)).child(line).child(div().id(SharedString::from(format!("consent-details-{side}-{n}"))).flex().flex_col().max_h(px(240.)).overflow_y_scroll().px(px(10.)).py(px(4.)).rounded(px(8.)).bg(Theme::bg_body()).border_1().border_color(Theme::line()).children(rows))
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(8.))
                            .pl(px(20.))
                            .child(button("once", t("允许"), Consent::Once, self, cx))
                            // A program is read before each yes: no yes for the ones to come.
                            .when(!pending.calls.iter().any(|call| call.confirm && call.every_time()), |d| d.child(button("always", t("这次对话里都允许"), Consent::Always, self, cx)))
                            .child(button("deny", t("不允许"), Consent::Deny, self, cx)),
                    )
                    .into_any_element(),
            );
        }
        // What the question used, where the service says what it read from its cache (DeepSeek): one quiet line under the answer.
        if let Some(spent) = chat.spent.as_ref().filter(|_| !chat.busy) { items.push(render_spent(side, spent)) }
        if !chat.note.is_empty() {
            items.push(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(chat.note.clone()).into_any_element());
        }
        // What 撤回 took away can be put back until the next question.
        if let Some(retracted) = chat.retracted.as_ref().filter(|_| !chat.busy) {
            let asked = retracted.questions();
            items.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(text_px(12.))
                    .text_color(Theme::text_tertiary())
                    .child(tf!("已撤回 {asked} 个问题及其回答，原话在输入框里。", "{asked} question(s) and their answers taken back; the words are in the box."))
                    .child(div().id(SharedString::from(format!("unretract-{side}"))).text_color(Theme::accent()).cursor_pointer().hover(|s| s.underline()).child(t("恢复")).on_click(self.on(Cmd::Unretract(talk), cx)))
                    .into_any_element(),
            );
        }
        if !chat.error.is_empty() {
            if !chat.busy && matches!(chat.messages.last(), Some(ChatItem::User { .. })) {
                let last = chat.messages.len() - 1;
                items.push(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(8.))
                        .child(div().flex_1().min_w_0().child(ui::error_line(&chat.error)))
                        .child(ui::secondary_button(SharedString::from(format!("chat-retry-{side}")), t("重试")).h(text_px(28.)).px(px(10.)).flex_none().on_click(self.on(Cmd::Regenerate(talk, last), cx)))
                        .into_any_element(),
                );
            } else {
                items.push(ui::error_line(&chat.error).into_any_element());
            }
        }
        // A review's next move comes last: it is about the answer just read. Not while an answer is arriving or a tool waits for a yes.
        if let Some(review) = review.filter(|_| !chat.busy && chat.pending.is_none()) { items.push(self.render_review_next(chat, review, cx)) }
        // A conversation not yet made a library that has taken papers in offers to become one once the answer is in: until then the home page has none of it.
        let idle = !chat.busy && chat.pending.is_none();
        // The assistant's own card stands for the window's: one card under an answer.
        let offered = idle.then(|| self.render_offer(talk, chat, cx)).flatten();
        let had_offer = offered.is_some();
        items.extend(offered);
        if draft && idle && !had_offer && matches!(chat.messages.last(), Some(ChatItem::Answer(_))) { items.extend(self.render_promote_offer(cx)) }
        if idle && matches!(chat.messages.last(), Some(ChatItem::Answer(_))) {
            // 关于 says the same for as long as the app runs: its page is gone through once.
            static ABOUT: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
            items.extend(crate::reflect::of_itself(ABOUT.get_or_init(|| self.about_lines(cx))).map(|line| div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(line).into_any_element()));
        }
        items
    }

    /// The line where a compacted conversation goes on from its summary (`Chat::compacted`): what is above it the model no longer
    /// has word for word. Quiet, like a run of tool calls; the summary itself on request.
    fn render_compacted(&self, talk: Talk, chat: &Chat, cx: &mut Context<Self>) -> AnyElement {
        let side = talk.side();
        let Some(compacted) = &chat.compacted else { return div().into_any_element() };
        let open = chat.compacted_open && !compacted.summary.is_empty();
        let (before, after, dropped) = (compacted.before, compacted.after, compacted.dropped);
        let label = if compacted.summary.is_empty() {
            tf!("以上 {dropped} 轮对话不再发给模型", "The {dropped} turn(s) above are no longer sent to the model")
        } else if dropped > 0 {
            tf!("以上对话已压缩成摘要，其中 {dropped} 轮没有计入", "The conversation above is now a summary; {dropped} turn(s) are not in it")
        } else {
            t("以上对话已压缩成摘要").to_string()
        };
        let rule = || div().flex_1().h(px(1.)).bg(Theme::line());
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div().flex().items_center().gap(px(10.)).child(rule()).child(
                    div()
                        .id(SharedString::from(format!("compacted-{side}")))
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(4.))
                        .h(text_px(22.))
                        .text_size(text_px(12.))
                        .text_color(Theme::text_tertiary())
                        .child(label)
                        .when(!compacted.summary.is_empty(), |d| d.cursor_pointer().hover(|s| s.text_color(Theme::text_secondary())).on_click(self.on(Cmd::ToggleCompacted(talk), cx)).child(ui::icon(if open { "chevron-down" } else { "chevron-right" }, 12., Theme::text_tertiary()))),
                )
                .child(rule()),
            )
            .when(open, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .px(px(14.))
                        .py(px(10.))
                        .rounded(px(12.))
                        .bg(Theme::bg_sunken())
                        .text_size(text_px(12.))
                        .line_height(text_px(19.))
                        .text_color(Theme::text_secondary())
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .gap(px(8.))
                                .child(div().flex_1().min_w_0().text_color(Theme::text_tertiary()).child(tf!("模型从这份摘要接着对话（约 {before} → {after} token）；上面的原话仍在这里，但它不再逐字读到。", "The model goes on from this summary (about {before} → {after} tokens). What was said above is still here, but it no longer reads it word for word.")))
                                .child(ui::icon_action(SharedString::from(format!("compacted-copy-{side}")), "copy", Theme::text_tertiary(), t("复制摘要")).on_click(self.on(Cmd::CopyText(compacted.summary.clone()), cx))),
                        )
                        // A long summary scrolls in its box: the conversation under it stays in reach.
                        .child(div().id(SharedString::from(format!("compacted-box-{side}"))).max_h(px(280.)).overflow_y_scroll().child(crate::markdown::render(&format!("compacted-summary-{side}"), &compacted.summary, None, None))),
                )
            })
            .into_any_element()
    }

    /// The card the assistant put under its answer (`offer_action`): its sentence, the buttons that can be pressed here, and a × that puts it away.
    /// Drawn until a question comes after it; a button the window cannot run here (建成文献库 in a library) is left out, and so is a card left with none.
    fn render_offer(&self, talk: Talk, chat: &Chat, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (at, offer) = chat.offer.as_ref()?;
        if *at > chat.messages.len() || chat.messages[*at..].iter().any(|item| matches!(item, ChatItem::User { .. })) { return None }
        let side = talk.side();
        // A reply without words of its own is labelled by the whole sentence it says (`offer::parse`): such a button has a
        // row of its own and its words wrap. A row that wraps measures wrapping words at another width than it draws them,
        // so a card with one is a column: the sentence, the short buttons on a line, each long one under them.
        let mut short: Vec<AnyElement> = vec![];
        let mut long: Vec<AnyElement> = vec![];
        for (shown, (n, action)) in offer.actions.iter().enumerate().filter(|(_, action)| self.offer_fits(action)).enumerate() {
            let label: SharedString = if action.label.is_empty() { offer_label(action).into() } else { action.label.clone().into() };
            let id = SharedString::from(format!("offer-{side}-{n}"));
            let cmd = self.on(Cmd::Offer(talk, Some(n)), cx);
            // The first is what the assistant recommends.
            let primary = shown == 0;
            if label.chars().count() > OFFER_SHORT { long.push(ui::wrapping_button(id, label, primary).on_click(cmd).into_any_element()) }
            else if primary { short.push(ui::primary_button(id, label).h(text_px(28.)).on_click(cmd).into_any_element()) }
            else { short.push(ui::secondary_button(id, label).h(text_px(28.)).on_click(cmd).into_any_element()) }
        }
        if short.is_empty() && long.is_empty() { return None }
        let away = ui::ghost_button(SharedString::from(format!("offer-{side}-away")), Some("x"), None).h(text_px(28.)).min_w(px(28.)).tooltip(ui::tip(t("收起"))).on_click(self.on(Cmd::Offer(talk, None), cx));
        let text = div().line_height(theme::body_line(21.)).child(offer.text.clone());
        let card = div().flex().gap(px(10.)).px(px(14.)).py(px(10.)).rounded(px(12.)).border_1().border_color(Theme::line_strong()).bg(Theme::bg_sunken());
        if long.is_empty() {
            // The sentence and the buttons share a line while they fit.
            return Some(card.flex_wrap().items_center().child(text.flex_1().min_w(px(240.))).child(div().flex().flex_none().flex_wrap().items_center().gap(px(8.)).children(short).child(away)).into_any_element())
        }
        Some(card.items_start()
            .child(div().flex_1().min_w_0().flex().flex_col().items_start().gap(px(8.))
                .child(text.pt(px(4.)))
                .when(!short.is_empty(), |d| d.child(div().flex().flex_wrap().items_center().gap(px(8.)).children(short)))
                .children(long))
            .child(away)
            .into_any_element())
    }

    /// The card under a draft's conversation: what it took in is no library on the home page until 建成文献库, the same dialog as the button in its header.
    /// 稍后 puts it away until more papers come in.
    fn render_promote_offer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let lib = self.lib.as_ref()?;
        let count = lib.papers.len();
        if count == 0 || self.home.later.as_ref().is_some_and(|(id, at)| *id == lib.info.id && *at >= count) { return None }
        let shelve = self.shelve_button("shelve-offer", cx);
        if let Some(shelve) = shelve {
            return Some(div().flex().flex_wrap().items_center().gap(px(10.)).px(px(14.)).py(px(10.)).rounded(px(12.)).border_1().border_color(Theme::line_strong()).bg(Theme::bg_sunken())
                .child(div().flex_1().min_w(px(240.)).line_height(theme::body_line(21.)).child(t("这篇文献还没有收进文献库。")))
                .child(div().flex().flex_none().items_center().gap(px(8.)).child(shelve).child(ui::secondary_button("draft-offer-later", t("稍后")).h(text_px(28.)).on_click(self.on(Cmd::Draft(crate::draft::Do::Later), cx))))
                .into_any_element());
        }
        let words = tn!("这次对话收进了 {n} 篇文献。建成文献库后，它会出现在首页。", "This conversation has taken in {n}. Make it a library to see it on the home page.", count, "paper");
        Some(div().flex().flex_wrap().items_center().gap(px(10.)).px(px(14.)).py(px(10.)).rounded(px(12.)).border_1().border_color(Theme::line_strong()).bg(Theme::bg_sunken())
            .child(div().flex_1().min_w(px(240.)).line_height(theme::body_line(21.)).child(words))
            .child(div().flex().flex_none().items_center().gap(px(8.))
                .child(ui::primary_button("draft-offer-promote", t("建成文献库")).h(text_px(28.)).on_click(self.on(Cmd::Draft(crate::draft::Do::Promote(lib.info.id.clone())), cx)))
                .child(ui::secondary_button("draft-offer-later", t("稍后")).h(text_px(28.)).on_click(self.on(Cmd::Draft(crate::draft::Do::Later), cx))))
            .into_any_element())
    }

    /// The review's next move, under the conversation, where the answer it is about ends: taking that answer for the step in hand,
    /// confirming a text written in the record, or the request that asks for the step's text. Every step's move is in this one place.
    fn render_review_next(&self, chat: &Chat, review: &wisp_core::review::Review, cx: &mut Context<Self>) -> AnyElement {
        use crate::app::ReviewDo;
        let offer = review_offer(&chat.messages, chat.review_mark, review);
        let step = review.step();
        let primary = |id: &'static str, label: &'static str, cmd: Cmd, cx: &mut Context<Self>| ui::primary_button(id, label).h(text_px(28.)).on_click(self.on(cmd, cx)).into_any_element();
        let secondary = |id: &'static str, label: &'static str, cmd: Cmd, cx: &mut Context<Self>| ui::secondary_button(id, label).h(text_px(28.)).on_click(self.on(cmd, cx)).into_any_element();
        let take = |what: ReviewDo| Cmd::Review(what, offer.clone().unwrap_or_default());
        let ask = |request: &str| Cmd::Suggest(Talk::Library, request.to_string());
        let skip = |cx: &mut Context<Self>| ui::secondary_button("review-next-skip", t("跳过")).h(text_px(28.)).tooltip(ui::tip(t("没有可参照的综述时，直接按文献库拟大纲"))).on_click(self.on(Cmd::Review(ReviewDo::SkipFramework, String::new()), cx)).into_any_element();
        let record = |cx: &mut Context<Self>| secondary("review-next-record", t("查看记录"), Cmd::ToggleReview, cx);
        // An answer to /verify is a check of what was written, not a section.
        let checking = chat.messages.iter().rev().find_map(|item| if let ChatItem::User { text, .. } = item { Some(text.trim_start().starts_with("/verify")) } else { None }).unwrap_or(false);
        let (words, buttons): (String, Vec<AnyElement>) = match step {
            1 if !review.requirements.is_empty() => (t("写作要求已记下，还没有确认。").into(), vec![primary("review-next-confirm", t("确认要求"), Cmd::Review(ReviewDo::ConfirmRequirements, String::new()), cx), record(cx)]),
            1 if offer.is_some() => (t("这条回答可以作为写作要求吗？还要调整就接着说，助手会给出新的一份。").into(), vec![primary("review-next-take", t(review_take(1)), take(ReviewDo::Requirements), cx)]),
            1 => (t("先定写作要求：让助手整理，或在记录里自己填写。").into(), vec![primary("review-next-ask", t("整理写作要求"), ask(t("请整理这篇综述的写作要求。")), cx), record(cx)]),
            2 if !review.framework.is_empty() => (t("初步框架已记下，还没有确认。").into(), vec![primary("review-next-confirm", t("确认框架"), Cmd::Review(ReviewDo::ConfirmFramework, String::new()), cx), record(cx)]),
            2 if offer.is_some() => (t("这条回答可以作为初步框架吗？它只是从已有综述得来的起点；还要调整就接着说。").into(), vec![primary("review-next-take", t(review_take(2)), take(ReviewDo::Framework), cx), skip(cx)]),
            2 => (t("写作要求已确认。下一步读已有综述，得出初步框架；没有可参照的综述就跳过。").into(), vec![primary("review-next-ask", t("提出初步框架"), ask(t("请找出这个主题已发表的综述，逐篇比较，再提出初步框架。")), cx), skip(cx)]),
            3 if !review.outline.is_empty() => (t("大纲已记下，还没有确认。").into(), vec![primary("review-next-confirm", t("确认大纲"), Cmd::Review(ReviewDo::ConfirmOutline, String::new()), cx), record(cx)]),
            3 if offer.is_some() => (t("这条回答可以作为大纲吗？采用后按它一节一节地写；还要调整就接着说。").into(), vec![primary("review-next-take", t(review_take(3)), take(ReviewDo::Outline), cx)]),
            3 if review.framework.is_empty() => (t("不参照已有综述。下一步按文献库里的文献提出大纲。").into(), vec![primary("review-next-ask", t("提出大纲"), ask(t("请按文献库里的文献提出大纲。")), cx)]),
            3 => (t("初步框架已确认。下一步对照它，按文献库里的研究重建大纲。").into(), vec![primary("review-next-ask", t("重建大纲"), ask(t("请对照初步框架，按文献库里的研究重建大纲。")), cx)]),
            _ if review.completed => (t("综述已标为完成。").into(), vec![secondary("review-next-manuscript", t("存为新稿件"), Cmd::ReviewToManuscript, cx)]),
            _ if offer.is_some() && checking && !review.sections.is_empty() => (t("核对的结果可以记为检查记录；它是否属实仍要你过目。").into(), vec![primary("review-next-checks", t("记录检查"), take(ReviewDo::Checks), cx)]),
            _ if offer.is_some() => {
                let mut buttons = vec![primary("review-next-take", t(review_take(4)), take(ReviewDo::Section), cx)];
                if !review.sections.is_empty() { buttons.push(secondary("review-next-checks", t("记录检查"), take(ReviewDo::Checks), cx)) }
                (t("这一节写好了就保存；还要改就接着说。").into(), buttons)
            }
            _ if review.sections.is_empty() => (t("大纲已确认。让助手按大纲一节一节地写，写好一节保存一节。").into(), vec![primary("review-next-ask", t("写第一节"), ask(t("请按大纲写第一节。")), cx)]),
            _ => {
                let mut buttons = vec![primary("review-next-ask", t("写下一节"), ask(t("请按大纲写下一节：接着已保存的章节往下写；各节都已保存时照实说明。")), cx)];
                if review.checks_current { buttons.push(secondary("review-next-complete", t("标为完成"), Cmd::Review(ReviewDo::Complete, String::new()), cx)) } else { buttons.push(secondary("review-next-verify", t("核对全文"), ask(t(VERIFY_SECTIONS)), cx)) }
                buttons.push(secondary("review-next-manuscript", t("存为新稿件"), Cmd::ReviewToManuscript, cx));
                (if review.checks_current { tf!("已保存 {} 节，检查已记录。", "{} sections saved, checks recorded.", review.sections.len()) } else { tf!("已保存 {} 节。全部写完后让助手逐条核对，再存为稿件。", "{} sections saved. When all are written, have the assistant verify them, then save as a manuscript.", review.sections.len()) }, buttons)
            }
        };
        let label = if review.completed { t("综述").to_string() } else { tf!("第 {step} 步 · {}", "Step {step} · {}", t(REVIEW_STEPS[step - 1])) };
        div().flex().flex_wrap().items_center().gap(px(10.)).px(px(14.)).py(px(10.)).rounded(px(12.)).border_1().border_color(Theme::line_strong()).bg(Theme::bg_sunken())
            .child(div().flex().flex_col().flex_1().min_w(px(240.)).gap(px(2.))
                .child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(label))
                .child(div().line_height(theme::body_line(21.)).child(words)))
            .child(div().flex().flex_none().flex_wrap().items_center().gap(px(8.)).children(buttons))
            .into_any_element()
    }

    /// What an answer cites, under it: one quiet line that says how many, as the tools of a run are one line, and on a click a row
    /// for each, which opens the paper, or its PDF at the page cited. A single source is its row: one line is nothing to fold.
    /// What looking a quoted sentence up came to is said on its row, and the folded line counts the ones that did not hold:
    /// folding hides what is in order, never what went wrong.
    fn render_sources(&self, talk: Talk, chat: &Chat, i: usize, content: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let side = talk.side();
        // Each cited label, once, in the order the answer uses it.
        let cited: Vec<(&ai::Source, Option<usize>, Option<usize>, String)> = ai::citations(content).into_iter().filter_map(|cited| chat.sources().iter().find(|s| s.label == cited.label).map(|s| (s, cited.file, cited.page, cited.quote))).collect();
        if cited.is_empty() { return None }
        let total = cited.len();
        let open = total == 1 || chat.sources_open.contains(&i);
        let (mut missing, mut differ) = (0, 0);
        let mut rows: Vec<AnyElement> = vec![];
        for (n, (source, file, page, quote)) in cited.into_iter().enumerate() {
            // What looking the quotation up in the paper's text came to: said on the row, not left to trust.
            let check = chat.checks.get(&(source.label.clone(), file, page, quote.clone()));
            match check {
                Some(ai::Quoted::Missing) => missing += 1,
                Some(ai::Quoted::Elsewhere(_) | ai::Quoted::Begins(..)) => differ += 1,
                _ => {}
            }
            if !open { continue }
            // An attachment is named on the row, by its number and its file's name; the main text is not.
            let attachment = file.and_then(|n| { let found = self.lib.as_ref()?.attachments(&source.paper_id).get(n - 1).map(|f| (f.id.clone(), f.title.clone()))?; Some((n, found.0, found.1)) });
            let label = match &attachment {
                Some((n, _, title)) => tf!("{} 附件 S{n} {title}", "{} Attachment S{n} {title}", source.label),
                // A paper read in another library says which, right after its label: the click opens that library.
                None if !source.library_name.is_empty() => format!("{}（{}）", source.label, source.library_name),
                None => source.label.clone(),
            };
            let label = match page { Some(page) => format!("{label} p.{page}"), None => label };
            // A quoted sentence is what the click will look for in the PDF.
            let words = if quote.is_empty() { ui::one_line(&source.title) } else { format!("“{}”", ui::one_line(&quote)) };
            // The click leads to where the sentence really is.
            let page = match check {
                Some(ai::Quoted::Elsewhere(at) | ai::Quoted::Begins(at, _)) => Some(*at),
                _ => page,
            };
            rows.push(
                div()
                    .id(SharedString::from(format!("cite-{side}-{i}-{n}")))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(text_px(20.))
                    .min_w_0()
                    .cursor_pointer()
                    .text_color(Theme::text_secondary())
                    .hover(|s| s.text_color(Theme::text()))
                    // A paper of another library is followed by its label, which says the library to open (`Cmd::GotoCited`).
                    .on_click(self.on(if source.library.is_empty() { Cmd::GotoFile(source.paper_id.clone(), attachment.map(|(_, id, _)| id), page, quote) } else { Cmd::GotoCited(talk, source.label.clone(), None, page, quote) }, cx))
                    // The label in the accent, as the answer writes it: the row is found from the text by it.
                    .child(div().flex_none().max_w(relative(0.5)).truncate().text_color(Theme::accent()).child(label))
                    .child(div().min_w_0().truncate().child(words))
                    .when_some(quote_verdict(check), |d, (mark, verdict, color)| d.child(div().flex().flex_none().items_center().gap(px(4.)).text_color(color).child(ui::icon(mark, 11., color)).child(verdict)))
                    .into_any_element(),
            );
        }
        let toggle = self.on(Cmd::ToggleSources(talk, i), cx);
        Some(div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .text_size(text_px(12.))
            .when(total > 1, |d| {
                d.child(
                    div()
                        .id(SharedString::from(format!("cites-{side}-{i}")))
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .h(text_px(22.))
                        .cursor_pointer()
                        .text_color(Theme::text_tertiary())
                        .hover(|s| s.text_color(Theme::text_secondary()))
                        .on_click(toggle)
                        .child(div().flex_none().child(tn!("{n} 个出处", "{n}", total, "source")))
                        .when(missing > 0, |d| d.child(div().flex_none().text_color(Theme::danger()).child(tf!("· {missing} 句原文里没有", "· {missing} not in the paper"))))
                        .when(differ > 0, |d| d.child(div().min_w_0().truncate().text_color(Theme::warning()).child(tf!("· {differ} 句和原文有出入", "· {differ} differ from the paper"))))
                        .child(ui::icon(if open { "chevron-down" } else { "chevron-right" }, 12., Theme::text_tertiary())),
                )
            })
            // Under the line the rows stand off it by a rule, as a run's tools do; a single row stands by itself.
            .when(open, |d| d.child(div().flex().flex_col().gap(px(3.)).when(total > 1, |d| d.pl(px(10.)).ml(px(3.)).border_l_1().border_color(Theme::line())).children(rows)))
            .into_any_element())
    }

    /// A run of tool calls: those done as one line that unfolds, those
    /// still running each with a turning mark.
    fn render_tools(&self, talk: Talk, chat: &Chat, first: usize, run: &[(&str, &Option<(String, bool)>)], cx: &mut Context<Self>) -> AnyElement {
        let side = talk.side();
        let done: Vec<(&str, &(String, bool))> = run.iter().filter_map(|(call, result)| result.as_ref().map(|result| (*call, result))).collect();
        let failed = done.iter().filter(|(_, (_, failed))| *failed).count();
        let open = chat.tools_open.contains(&first);
        let waiting = chat.pending.is_some();
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .text_size(text_px(12.))
            .when(!done.is_empty(), |d| {
                d.child(
                    div()
                        .id(SharedString::from(format!("tools-{side}-{first}")))
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .h(text_px(22.))
                        .cursor_pointer()
                        .text_color(Theme::text_tertiary())
                        .hover(|s| s.text_color(Theme::text_secondary()))
                        .on_click(self.on(Cmd::ToggleTools(talk, first), cx))
                        .child(div().min_w_0().truncate().child(tools_summary(&done.iter().map(|(call, _)| *call).collect::<Vec<_>>())))
                        .when(failed > 0, |d| d.child(div().flex_none().text_color(Theme::danger()).child(tn!("· {n} 项没有成功", "· {n} failed", failed, "item"))))
                        .child(ui::icon(if open { "chevron-down" } else { "chevron-right" }, 12., Theme::text_tertiary())),
                )
                .when(open, |d| {
                    d.child(div().flex().flex_col().gap(px(3.)).pl(px(10.)).ml(px(3.)).border_l_1().border_color(Theme::line()).children(done.iter().map(|(call, (outcome, failed))| {
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .h(text_px(20.))
                            .child(div().flex_none().max_w(relative(0.62)).truncate().text_color(Theme::text_secondary()).child(crate::i18n::tool_call(call)))
                            .child(div().min_w_0().truncate().text_color(if *failed { Theme::danger() } else { Theme::text_tertiary() }).child(crate::i18n::phrase(outcome)))
                    })))
                })
            })
            // The calls still running; those waiting for consent are named on the card that asks for it. A turning mark each
            // and no face: the conversation has one, on its box (`face_on_box`), which also says for how long.
            .children(run.iter().enumerate().filter(|(_, (_, result))| result.is_none() && !waiting).map(|(n, (call, _))| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(text_px(22.))
                    .text_color(Theme::text_secondary())
                    .child(ui::spinner(SharedString::from(format!("tool-{side}-{}", first + n)), 13., Theme::accent()))
                    .child(div().min_w_0().truncate().child(crate::i18n::tool_call(call)))
                    .when(!theme::work_animation(), |d| d.child(div().flex_none().text_color(Theme::text_tertiary()).child(elapsed(chat))))
            }))
            .into_any_element()
    }

    /// The library's past conversations (or the paper's), the latest first.
    fn render_history(&self, talk: Talk, chat: &Chat, history: &[wisp_core::store::ConversationInfo], window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let side = talk.side();
        let lib = self.lib.as_ref().unwrap();
        let spans = lib.history_spans(talk);
        let all = spans && lib.history_all;
        let words = chat.history_find.read(cx).text().trim().to_string();
        // The list keeps to the reading column as the conversation does: its titles start where what was said starts, the rows' hover a little outside.
        let edge = reading_pad(chat.drawn_width) - 8.;
        let shown: Vec<&wisp_core::store::ConversationInfo> = history.iter().filter(|c| chat.history_hits.as_ref().is_none_or(|hits| hits.contains_key(&c.id))).collect();
        // Over the list, on one line while there is room for both, the search under the switch when not: this place's conversations or all of them, and words to find one by.
        let focused = chat.history_find.focus_handle(cx).is_focused(window);
        let find = div()
            .flex()
            .flex_grow()
            .flex_basis(px(200.))
            .min_w_0()
            .items_center()
            .gap(px(8.))
            .h(text_px(30.))
            .px(px(7.))
            .rounded(px(8.))
            .bg(Theme::bg_sunken())
            .border_1()
            .border_color(if focused { Theme::accent() } else { Theme::bg_sunken() })
            .child(ui::icon("search", 15., Theme::text_tertiary()))
            .child(div().flex().flex_1().min_w_0().child(chat.history_find.clone()))
            .when(!words.is_empty(), |d| d.child(ui::ghost_button(SharedString::from(format!("history-find-clear-{side}")), Some("x"), None).h(text_px(22.)).min_w(px(22.)).on_click(self.on(Cmd::ClearHistoryFind(talk), cx))));
        let switch = spans.then(|| {
            let (id, own) = if talk != Talk::Paper { ("history-scope-library", t("助手")) } else if lib.talk_papers().len() > 1 { ("history-scope-paper", t("这几篇文献")) } else { ("history-scope-paper", t("这篇文献")) };
            crate::settings::segmented(id, vec![(own, Cmd::HistoryAll(talk, false)), (t("全部对话"), Cmd::HistoryAll(talk, true))], usize::from(all), self, cx).text_size(text_px(12.))
        });
        let bar = div().flex().flex_none().flex_wrap().items_center().gap(px(8.)).px(px(edge)).pt(px(10.)).pb(px(2.)).children(switch).child(find);
        let body = if history.is_empty() {
            ui::empty_state("history", t("还没有历史对话"), if all { t("提过的问题和回答会留在这个文献库里，之后可以在这里找到，接着问下去。") } else if talk == Talk::Paper { t("就这篇文献提过的问题会留在这里。别的文献和助手的对话在「全部对话」里。") } else { t("提过的问题和回答会留在这个文献库里，之后可以在这里找到，接着问下去。") }).flex_1().into_any_element()
        } else {
            // Under quiet headings by the day they were last spoken in; a day with none has no heading.
            let mut day = None;
            let mut rows: Vec<AnyElement> = vec![];
            for conversation in &shown {
                let ago = time::ago_today(&conversation.updated_at);
                if day != Some(ago) {
                    rows.push(ui::caption(t(ago.label())).px(px(8.)).pt(px(if day.is_none() { 6. } else { 14. })).pb(px(4.)).into_any_element());
                    day = Some(ago);
                }
                rows.push(self.render_history_row(talk, chat, conversation, all, cx));
            }
            div()
                .id(SharedString::from(format!("history-{side}")))
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px(px(edge))
                .pt(px(4.))
                .pb(px(8.))
                .gap(px(2.))
                .children(rows)
                .when(shown.is_empty(), |d| d.child(div().px(px(8.)).py(px(10.)).text_color(Theme::text_tertiary()).child(tf!("没有说到「{}」的对话。换个词，或清空搜索。", "No conversation mentions “{}”. Try other words, or clear the search.", words))))
                .into_any_element()
        };
        div().flex().flex_col().flex_1().min_h_0().child(bar).child(body).into_any_element()
    }

    /// One conversation of 历史: its title, whose it is when every conversation is listed, when it was last spoken in, and how it stands.
    fn render_history_row(&self, talk: Talk, chat: &Chat, conversation: &wisp_core::store::ConversationInfo, all: bool, cx: &mut Context<Self>) -> AnyElement {
        let side = talk.side();
        let current = conversation.id == chat.id;
        // Set aside by 新对话 (or another paper chosen) while it answered, it goes on: said until the answer is in, and a click takes it up as it stands.
        let aside = self.lib.as_ref().and_then(|lib| lib.aside.iter().find(|(_, aside)| aside.id == conversation.id)).map(|(_, aside)| Self::at_work_mark(SharedString::from(format!("aside-{}", conversation.id)), aside.pending.is_some()));
        let group = SharedString::from(format!("history-row-{}", conversation.id));
        // Among every conversation, whose each is goes first and gives way when the line is short; the time and the count stay whole.
        let owner = all.then(|| div().min_w_0().truncate().child(if conversation.paper_id.is_empty() { t("助手").to_string() } else { ui::one_line(&conversation.about) }));
        // Under 今天 and 昨天 the heading has said the day.
        let at = if matches!(time::ago_today(&conversation.updated_at), time::Ago::Today | time::Ago::Yesterday) { time::clock_time(&conversation.updated_at) } else { time::short_time(&conversation.updated_at) };
        let when = tn!("{} · {n} 个问题", "{} · {n}", conversation.questions, "question", at);
        // Found by what was said in it: that line under the row's own, and a click opens the conversation there.
        let said = chat.history_hits.as_ref().and_then(|hits| hits.get(&conversation.id)).and_then(|said| said.as_ref());
        let open = said.map_or_else(|| Cmd::OpenChat(talk, conversation.id.clone()), |said| Cmd::OpenChatAt(talk, conversation.id.clone(), said.item));
        div()
                    .group(group.clone())
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .pr(px(4.))
                    .rounded(px(8.))
                    .hover(|s| s.bg(Theme::hover()))
                    .on_mouse_down(MouseButton::Right, self.on_context(MenuKind::Conversation(talk, conversation.id.clone()), cx))
                    .child(
                        div()
                            .id(SharedString::from(format!("history-{side}-{}", conversation.id)))
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(1.))
                            .px(px(8.))
                            .py(px(7.))
                            .cursor_pointer()
                            .on_click(self.on(open, cx))
                            .child(div().truncate().child(ui::one_line(&self.mention_plain(Place::Chat(talk), &conversation.title))))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .text_size(text_px(12.))
                                    .text_color(Theme::text_tertiary())
                                    .child(div().flex().min_w_0().gap(px(4.)).children(owner).when(all, |d| d.child(div().flex_none().child("·"))).child(div().flex_none().child(when)))
                                    .when(current, |d| d.child(div().flex_none().text_color(Theme::accent()).child(t("正在进行"))))
                                    .children(aside),
                            )
                            .children(said.map(said_line)),
                    )
                    .child(ui::ghost_button(SharedString::from(format!("history-remove-{side}-{}", conversation.id)), Some("bin"), None).invisible().group_hover(group, |s| s.visible()).on_click(self.on(Cmd::AskRemoveChat(talk, conversation.id.clone()), cx)))
                    .into_any_element()
    }

    /// The slash commands on offer at a question box, a conversation's or the home page's: `picked` is the one Enter takes;
    /// `left`, `gap` and `room` are where the list stands by its box (`offer::choices`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_slash(&self, place: Place, commands: &[ai::Offer], picked: usize, left: f32, gap: f32, room: f32, cx: &mut Context<Self>) -> AnyElement {
        let side = match place {
            Place::Chat(talk) => talk.side(),
            Place::Home => "home",
        };
        let picked = picked.min(commands.len().saturating_sub(1));
        let rows: Vec<AnyElement> = commands.iter().enumerate().map(|(n, command)| {
            let about = if command.custom { ui::one_line(&command.about) } else { t(&command.about).to_string() };
            let hint = t(&command.hint).to_string();
            choice_row(SharedString::from(format!("slash-{side}-{}", command.name)), n == picked)
                .on_click(self.on(Cmd::PickSlash(place, n), cx))
                .child(div().flex_none().font_weight(FontWeight::MEDIUM).text_color(Theme::accent()).child(format!("/{}", command.name)))
                // What the command does is said whole (up to a cap, for one a person wrote at length); the example of what to write after it gives way.
                .child(div().id(SharedString::from(format!("slash-hint-{side}-{}", command.name))).flex_1().min_w_0().truncate().text_color(Theme::text_placeholder()).when(!hint.is_empty(), |d| d.tooltip(ui::tip(hint.clone()))).child(hint))
                .child(div().id(SharedString::from(format!("slash-about-{side}-{}", command.name))).min_w_0().max_w(px(320.)).truncate().text_right().text_color(Theme::text_secondary()).when(command.custom, |d| d.tooltip(ui::tip(about.clone()))).child(about))
                // One the person wrote, or a skill of theirs, says so: what it asks is theirs, not the app's.
                .when(command.custom, |d| d.child(div().flex_none().px(px(6.)).rounded(px(5.)).bg(Theme::groove()).text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(if command.skill { t("技能") } else { t("自定义") })))
                .into_any_element()
        }).collect();
        choices(&self.offer, left, gap, room, picked, rows)
    }

    /// The box the next question is written in: its pictures, a button to
    /// add more, the text, and the button that sends it or stops the answer.
    /// Over it, the slash commands that match what is being typed.
    fn render_composer(&self, talk: Talk, chat: &Chat, model: &str, effort: &str, window_room: Room, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let side = talk.side();
        let focused = chat.input.focus_handle(cx).is_focused(window);
        let commands = if focused { chat.slash_list(&self.settings.commands, &self.skills_on(), cx) } else { vec![] };
        // The lists over the box keep to the conversation's column.
        // A list over the box stands where the box's text begins and stays inside the conversation's column, however narrow (beside a paper, 助手写).
        let pad = reading_pad(chat.drawn_width);
        let room = if chat.drawn_width > 0. { chat.drawn_width - 2. * pad } else { 0. };
        let mentioning = self.render_mentions(Place::Chat(talk), pad, 0., room, window, cx);
        let mentioning_none = mentioning.is_none();
        // With no list at the box being written in, the next one opens at its top.
        if focused && mentioning_none && commands.is_empty() { self.offer.rest() }
        // Something to send: what the box holds, or, with no answer on its way, the first question that still waits (`Workspace::ask`).
        let ready = !chat.input.read(cx).text().trim().is_empty() || !chat.attachments.is_empty() || !chat.quotes.is_empty() || !chat.documents.is_empty() || !chat.pastes.is_empty() || (!chat.busy && !chat.queued.is_empty());
        let lib = self.lib.as_ref().unwrap();
        // The papers the first question is kept to, while it is still to come; and a paper on its way in.
        let open = talk == Talk::Library && chat.ctx.is_none() && chat.messages.is_empty() && chat.history.is_none();
        let kept: Vec<&wisp_core::model::Paper> = if open { lib.asked.iter().take(PINNED_SHOWN).filter_map(|id| lib.paper(id)).collect() } else { vec![] };
        let dropping = open && self.pinning && cx.has_active_drag();
        // Once the first question was asked a paper held over the conversation is named in the question instead.
        let naming = talk == Talk::Library && !open && chat.history.is_none() && self.pinning && cx.has_active_drag();
        let round = |id: String, icon_name: &'static str, lit: bool| {
            div().id(SharedString::from(id)).flex().flex_none().items_center().justify_center().size(px(30.)).rounded(px(15.)).bg(if lit { Theme::accent() } else { Theme::groove() }).cursor_pointer().hover(|s| s.opacity(0.88)).child(ui::icon(icon_name, 15., if lit { Theme::on_accent() } else { Theme::text_tertiary() }))
        };
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(5.))
            .px(px(16.))
            .pb(px(10.))
            .pt(px(6.))
            // It keeps its lines to itself while a question is being written under it.
            .when(theme::work_animation(), |d| d.child(self.face_on_box(talk, chat, ready, cx)))
            // What the `@` being typed can name, in the place of the commands: one list over the box at a time.
            .when_some(mentioning, |d, popup| d.child(popup))
            .when(mentioning_none && !commands.is_empty(), |d| {
                d.child(self.render_slash(Place::Chat(talk), &commands, chat.slash, pad, 0., room, cx))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .p(px(8.))
                    .rounded(px(16.))
                    .border_1()
                    .border_color(if focused || dropping || naming { Theme::accent() } else { Theme::line_strong() })
                    .bg(if dropping || naming { Theme::accent_soft() } else { Theme::bg_body() })
                    .shadow(theme::shadow_card())
                    // The questions sent while an answer was on its way, at the head of the box they were written in: each on one line, in the order they are asked.
                    .when(!chat.queued.is_empty(), |d| d.child(self.render_queued(talk, chat, cx)))
                    // A paper held over the conversation: what letting go of it does.
                    .when(dropping, |d| d.child(div().flex().items_center().gap(px(6.)).px(px(4.)).pt(px(2.)).text_size(text_px(12.)).text_color(Theme::accent()).child(ui::icon("plus", 13., Theme::accent())).child(t("松开，第一个问题只读拖进来的文献"))))
                    .when(naming, |d| d.child(div().flex().items_center().gap(px(6.)).px(px(4.)).pt(px(2.)).text_size(text_px(12.)).text_color(Theme::accent()).child(ui::icon("plus", 13., Theme::accent())).child(t("松开，在问题里提到这篇"))))
                    // The papers the first question is kept to: each can be let go again, and without any the list on show is back.
                    .when(!kept.is_empty(), |d| {
                        let more = lib.asked.len().saturating_sub(kept.len());
                        // What the chips are and the way to let go of them all on one line, the chips under it: the label never wraps away from its chips.
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.))
                                .pl(px(6.))
                                .pr(px(2.))
                                .child(div().flex().items_center().gap(px(6.)).text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(ui::icon("file-text", 13., Theme::text_tertiary())).child(tf!("第一个问题只读这 {} 篇", "The first question reads only these {}", lib.asked.len())))
                                .child(ui::ghost_button("scope-unpin-all", None, Some(t("清除").into())).h(text_px(22.)).px(px(6.)).text_size(text_px(12.)).text_color(Theme::text_tertiary()).on_click(self.on(Cmd::Scope(ScopeDo::UnpinAll), cx))),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(6.))
                                .px(px(2.))
                                .children(kept.iter().map(|paper| {
                                    div()
                                        .flex()
                                        .flex_none()
                                        .items_center()
                                        .gap(px(4.))
                                        .h(text_px(24.))
                                        .pl(px(8.))
                                        .pr(px(3.))
                                        .rounded(px(6.))
                                        .bg(Theme::accent_soft())
                                        .text_size(text_px(12.))
                                        .child(div().max_w(px(226.)).truncate().child(paper.title.clone()))
                                        .child(div().id(SharedString::from(format!("scope-unpin-{}", paper.id))).flex().flex_none().items_center().justify_center().size(px(18.)).rounded(px(4.)).cursor_pointer().hover(|s| s.bg(Theme::pressed())).child(ui::icon("x", 12., Theme::text_tertiary())).on_click(self.on(Cmd::Scope(ScopeDo::Unpin(paper.id.clone())), cx)))
                                }))
                                .when(more > 0, |d| d.child(div().flex_none().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(tf!("另外 {more} 篇", "{more} more")))),
                        )
                    })
                    // The passages selected in a PDF that go with the question: where each is from, its opening, and a way to take it back.
                    .when(!chat.quotes.is_empty(), |d| {
                        d.child(div().flex().flex_col().gap(px(4.)).px(px(2.)).pt(px(2.)).children(chat.quotes.iter().enumerate().map(|(n, quote)| {
                            let title = lib.paper(&quote.paper_id).map(|paper| paper.title.clone()).unwrap_or_default();
                            div()
                                .flex()
                                .items_start()
                                .gap(px(8.))
                                .pl(px(10.))
                                .pr(px(4.))
                                .py(px(6.))
                                .rounded(px(8.))
                                .border_l_2()
                                .border_color(Theme::accent())
                                .bg(Theme::bg_sunken())
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .flex_1()
                                        .min_w_0()
                                        .gap(px(1.))
                                        .child(div().line_clamp(2).text_ellipsis().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).child(ui::one_line(&quote.text)))
                                        .child(div().truncate().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(if quote.last > quote.page { tf!("原文 · 第 {}–{} 页 · {title}", "Original · Pages {}–{} · {title}", quote.page, quote.last) } else { tf!("原文 · 第 {} 页 · {title}", "Original · Page {} · {title}", quote.page) })),
                                )
                                .child(ui::ghost_button(SharedString::from(format!("quote-remove-{side}-{n}")), Some("x"), None).h(text_px(20.)).min_w(px(20.)).on_click(self.on(Cmd::RemoveQuote(talk, n), cx)))
                        })))
                    })
                    // The passages of the manuscript quoted for the question, the same way: its opening, where it is from, and a way to take it back.
                    .when(!chat.passages.is_empty(), |d| {
                        d.child(div().flex().flex_col().gap(px(4.)).px(px(2.)).pt(px(2.)).children(chat.passages.iter().enumerate().map(|(n, passage)| {
                            div()
                                .flex()
                                .items_start()
                                .gap(px(8.))
                                .pl(px(10.))
                                .pr(px(4.))
                                .py(px(6.))
                                .rounded(px(8.))
                                .border_l_2()
                                .border_color(Theme::accent())
                                .bg(Theme::bg_sunken())
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .flex_1()
                                        .min_w_0()
                                        .gap(px(1.))
                                        .child(div().line_clamp(2).text_ellipsis().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).child(ui::one_line(&passage.text)))
                                        .child(div().truncate().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(format!("{} · {}", passage.from, crate::write::length_label(&passage.text)))),
                                )
                                .child(ui::ghost_button(SharedString::from(format!("passage-remove-{side}-{n}")), Some("x"), None).h(text_px(20.)).min_w(px(20.)).tooltip(ui::tip(t("这次不带上它"))).on_click(self.on(Cmd::RemovePassage(talk, n), cx)))
                        })))
                    })
                    .children(self.render_pending_pastes(Place::Chat(talk), &chat.pastes, cx))
                    .when(!chat.documents.is_empty(), |d| {
                        d.child(div().flex().flex_wrap().gap(px(6.)).px(px(2.)).pt(px(2.)).children(chat.documents.iter().enumerate().map(|(n, path)| {
                            document_chip(&path.display().to_string()).pr(px(2.)).child(ui::ghost_button(SharedString::from(format!("document-remove-{side}-{n}")), Some("x"), None).h(text_px(20.)).min_w(px(20.)).on_click(self.on(Cmd::RemoveDocument(talk, n), cx)))
                        })))
                    })
                    .children(self.render_pending_images(Place::Chat(talk), &chat.attachments, chat.attaching, cx))
                    .child({
                        let attach_tip = if talk == Talk::Library && self.in_draft() {
                            t("添加图片、Word、PowerPoint 文件或 PDF")
                        } else if talk == Talk::Library {
                            t("添加图片、Word 或 PowerPoint 文件")
                        } else {
                            t("添加图片")
                        };
                        div()
                            .flex()
                            .items_end()
                            .gap(px(6.))
                            .child(ui::ghost_button(SharedString::from(format!("chat-attach-{side}")), Some("plus"), None).h(text_px(30.)).min_w(px(30.)).rounded(px(15.)).tooltip(ui::tip(attach_tip)).on_click(self.on(Cmd::AttachImages(talk), cx)))
                            .child(div().id(SharedString::from(format!("chat-input-{side}"))).flex().items_start().flex_1().min_w_0().my(px(5.)).max_h(px(170.)).overflow_y_scroll().track_scroll(&chat.input_scroll).text_size(text_px(13.)).line_height(text_px(20.)).text_color(Theme::text()).child(chat.input.clone()))
                            .children(self.voice_control(SharedString::from(format!("chat-voice-{side}")), Place::Chat(talk), cx))
                            // While an answer is on its way the button stops it; with something written, sending is where it always is
                            // (the question waits its turn, `Chat::queued`) and stopping stands before it, unlit.
                            .when(chat.busy, |d| d.child(round(format!("chat-stop-{side}"), "square", !ready).tooltip(ui::tip(t("停止回答"))).on_click(self.on(Cmd::StopChat(talk), cx))))
                            .when(!chat.busy || ready, |d| d.child(round(format!("chat-send-{side}"), "send", ready).on_click(self.on(Cmd::Ask(talk), cx))))
                    }),
            )
            .child(div().flex().items_center().gap(px(6.)).px(px(4.)).text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(div().flex_1().min_w_0().truncate().child(if chat.busy { t("Enter 排队，助手做完这一步就读到 · 回答可能有误，请对照原文") } else if talk == Talk::Paper { t("Enter 发送 · 回答可能有误，请对照原文") } else { t("Enter 发送，Shift+Enter 换行 · 回答可能有误，请对照原文") })).child(render_held(side, chat, window_room, self.on_menu(MenuKind::ChatContext(Place::Chat(talk)), cx))).child(self.model_button(SharedString::from(format!("chat-model-{side}")), model, cx)).child(self.effort_button(SharedString::from(format!("chat-effort-{side}")), Place::Chat(talk), effort, cx)))
    }

    /// The questions that wait their turn (`Chat::queued`), at the head of the box: each on one line with what came with
    /// it counted, 立刻发送 (the answer under way is stopped for it) and 撤回 (it is in the box again). A line under them
    /// parts them from the question being written.
    fn render_queued(&self, talk: Talk, chat: &Chat, cx: &mut Context<Self>) -> Div {
        let side = talk.side();
        // When it goes, said where the pointer rests on its clock: by itself while an answer is on its way, by the person after one was stopped or failed.
        let when = if chat.busy { t("排队中：助手做完手上这一步就会读到，不打断它") } else { t("还没发出：点「立刻发送」，或再按一次 Enter") };
        let now = if chat.busy { t("停下正在进行的回答，马上发这一条") } else { t("现在发这一条") };
        div().flex().flex_col().gap(px(4.)).pb(px(8.)).border_b_1().border_color(Theme::line()).children(chat.queued.iter().map(|queued| {
            let id = queued.id;
            let (words, with) = (ui::one_line(&queued.text), queued_with(queued));
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .h(text_px(28.))
                .pl(px(8.))
                .pr(px(2.))
                .rounded(px(8.))
                .bg(Theme::bg_sunken())
                .text_size(text_px(12.))
                .child(div().id(SharedString::from(format!("queued-when-{side}-{id}"))).flex().flex_none().tooltip(ui::tip(when)).child(ui::icon("clock", 13., Theme::text_tertiary())))
                // Cut short on its line, the words are whole where the pointer rests.
                .when(!words.is_empty(), |d| d.child(div().id(SharedString::from(format!("queued-words-{side}-{id}"))).flex_1().min_w_0().truncate().text_color(Theme::text_secondary()).tooltip(ui::tip(queued.text.chars().take(600).collect::<String>())).child(words.clone())))
                .when(!with.is_empty(), |d| d.child(div().when(words.is_empty(), |d| d.flex_1().min_w_0().truncate()).when(!words.is_empty(), |d| d.flex_none()).text_color(Theme::text_tertiary()).child(with.clone())))
                .child(ui::ghost_button(SharedString::from(format!("queued-now-{side}-{id}")), None, Some(t("立刻发送").into())).h(text_px(22.)).px(px(6.)).text_size(text_px(12.)).text_color(Theme::accent()).tooltip(ui::tip(now)).on_click(self.on(Cmd::SendNow(talk, id), cx)))
                .child(ui::icon_action(SharedString::from(format!("queued-back-{side}-{id}")), "undo-2", Theme::text_tertiary(), t("撤回：不排了，原话回到输入框")).on_click(self.on(Cmd::Unqueue(talk, id), cx)))
        }))
    }

    /// Pending image thumbnails (and loading spinners) over a question box, shared by `render_composer`
    /// and the home page's assistant box (`draft.rs`).
    pub(crate) fn render_pending_images(&self, place: Place, attachments: &[ChatImage], attaching: usize, cx: &mut Context<Self>) -> Option<Div> {
        if attachments.is_empty() && attaching == 0 { return None }
        let key = place_key(place);
        Some(
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.))
                .px(px(2.))
                .pt(px(2.))
                .children(attachments.iter().enumerate().map(|(n, picture)| {
                    let remove = match place {
                        Place::Home => Cmd::Draft(crate::draft::Do::RemoveImage(n)),
                        Place::Chat(talk) => Cmd::RemoveAttachment(talk, n),
                    };
                    div().relative().child(thumbnail(SharedString::from(format!("attachment-preview-{key}-{n}")), picture, 64., self, cx)).child(
                        div()
                            .id(SharedString::from(format!("attachment-remove-{key}-{n}")))
                            .absolute()
                            .top(px(-5.))
                            .right(px(-5.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(18.))
                            .rounded(px(9.))
                            .bg(Theme::text())
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.85))
                            .on_click(self.on(remove, cx))
                            .child(ui::icon("x", 11., Theme::bg_body())),
                    )
                }))
                .children((0..attaching).map(|n| div().flex().flex_none().items_center().justify_center().size(px(64.)).rounded(px(10.)).bg(Theme::bg_sunken()).child(ui::spinner(SharedString::from(format!("attaching-{key}-{n}")), 16., Theme::text_tertiary())))),
        )
    }

    /// Chips (and any open inline preview) for very long texts pasted into a question box, shared by
    /// `render_composer` and the home page's assistant box (`draft.rs`). Each chip offers one-click conversion
    /// back into inline full text (`Cmd::PasteToText`).
    pub(crate) fn render_pending_pastes(&self, place: Place, pastes: &[crate::chat_state::PendingPaste], cx: &mut Context<Self>) -> Vec<AnyElement> {
        if pastes.is_empty() { return vec![] }
        let key = place_key(place);
        let chips = pastes.iter().map(|paste| {
            let open = paste.preview_open;
            let headline = wisp_core::pasted::headline(&paste.text, 48);
            let tip = if headline.is_empty() {
                t("点击预览内容；发送时保存为本地文本文件以节省上下文").to_string()
            } else {
                tf!("{headline}\n点击预览内容；发送时保存为本地文本文件以节省上下文", "{headline}\nClick to preview; saved as a local text file on send to save context")
            };
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(2.))
                .max_w_full()
                .h(text_px(28.))
                .pl(px(8.))
                .pr(px(3.))
                .rounded(px(8.))
                .border_1()
                .border_color(if open { Theme::accent() } else { Theme::line() })
                .bg(if open { Theme::accent_soft() } else { Theme::bg_sunken() })
                .text_size(text_px(12.))
                .child(
                    div()
                        .id(SharedString::from(format!("pending-paste-open-{key}-{}", paste.id)))
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .min_w_0()
                        .max_w(px(240.))
                        .h_full()
                        .pr(px(4.))
                        .text_color(if open { Theme::text() } else { Theme::text_secondary() })
                        .cursor_pointer()
                        .hover(|s| s.text_color(Theme::text()))
                        .tooltip(ui::tip(tip))
                        .on_click(self.on(Cmd::TogglePastePreview(place, paste.id.clone()), cx))
                        .child(ui::icon("file-text", 13., if open { Theme::accent() } else { Theme::text_tertiary() }))
                        .child(div().min_w_0().truncate().child(tf!("粘贴文本 · {} 字 · {} 行", "Pasted text · {} chars · {} lines", paste.chars, paste.lines)))
                        .child(ui::icon(if open { "chevron-up" } else { "chevron-down" }, 11., Theme::text_tertiary())),
                )
                .child(div().flex_none().w(px(1.)).h(px(14.)).bg(Theme::line()))
                .child(
                    div()
                        .id(SharedString::from(format!("pending-paste-inline-{key}-{}", paste.id)))
                        .flex()
                        .flex_none()
                        .items_center()
                        .h(text_px(22.))
                        .px(px(6.))
                        .rounded(px(5.))
                        .text_size(text_px(11.))
                        .text_color(Theme::accent())
                        .cursor_pointer()
                        .hover(|s| s.bg(Theme::hover()))
                        .tooltip(ui::tip(t("转回输入框作为全文发送")))
                        .on_click(self.on(Cmd::PasteToText(place, paste.id.clone()), cx))
                        .child(t("转为全文")),
                )
                .child(ui::ghost_button(SharedString::from(format!("pending-paste-remove-{key}-{}", paste.id)), Some("x"), None).h(text_px(20.)).min_w(px(20.)).on_click(self.on(Cmd::RemovePaste(place, paste.id.clone()), cx)))
        });
        let mut out = vec![div().flex().flex_wrap().gap(px(6.)).px(px(2.)).pt(px(2.)).children(chips).into_any_element()];
        for paste in pastes.iter().filter(|p| p.preview_open) {
            let (slice, clipped) = wisp_core::pasted::clip_for_display(&paste.text);
            let headline = wisp_core::pasted::headline(&paste.text, 40);
            let title = if headline.is_empty() {
                tf!("粘贴文本 · {} 字 · {} 行", "Pasted text · {} chars · {} lines", paste.chars, paste.lines)
            } else {
                tf!("{headline} · {} 字 · {} 行", "{headline} · {} chars · {} lines", paste.chars, paste.lines)
            };
            out.push(
                div()
                    .flex()
                    .flex_col()
                    .mx(px(2.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(Theme::line())
                    .bg(Theme::bg_sunken())
                    .overflow_hidden()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .px(px(10.))
                            .py(px(5.))
                            .border_b_1()
                            .border_color(Theme::line())
                            .text_size(text_px(12.))
                            .text_color(Theme::text_tertiary())
                            .child(div().flex_1().min_w_0().truncate().child(title))
                            .child(
                                div()
                                    .id(SharedString::from(format!("pending-paste-preview-inline-{key}-{}", paste.id)))
                                    .flex_none()
                                    .px(px(6.))
                                    .py(px(2.))
                                    .rounded(px(5.))
                                    .text_size(text_px(11.))
                                    .text_color(Theme::accent())
                                    .cursor_pointer()
                                    .hover(|s| s.bg(Theme::hover()))
                                    .on_click(self.on(Cmd::PasteToText(place, paste.id.clone()), cx))
                                    .child(t("转为全文")),
                            )
                            .child(ui::icon_action(SharedString::from(format!("pending-paste-copy-{key}-{}", paste.id)), "copy", Theme::text_tertiary(), t("复制全部内容")).on_click(self.on(Cmd::CopyText(paste.text.clone()), cx)))
                            .child(ui::icon_action(SharedString::from(format!("pending-paste-close-{key}-{}", paste.id)), "chevron-up", Theme::text_tertiary(), t("收起")).on_click(self.on(Cmd::TogglePastePreview(place, paste.id.clone()), cx))),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("pending-paste-body-{key}-{}", paste.id)))
                            .max_h(px(180.))
                            .overflow_y_scroll()
                            .px(px(10.))
                            .py(px(8.))
                            .child(self.selectable(format!("pending-paste-text-{key}-{}", paste.id), slice.to_string(), cx).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()))
                            .when(clipped, |d| d.child(div().pt(px(6.)).text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(t("内容非常长，这里只显示开头部分；发送后保存的本地文件包含完整内容。")))),
                    )
                    .into_any_element(),
            );
        }
        out
    }

    /// The model that answers, under a conversation's box (a library's and the home page's): picked here as in
    /// 设置 › AI › 任务 (助手's model), so another can be tried without a trip to the settings.
    pub(crate) fn model_button(&self, id: SharedString, model: &str, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .id(id)
            .flex()
            .flex_none()
            .max_w(relative(0.4))
            .items_center()
            .gap(px(2.))
            .px(px(4.))
            .rounded(px(4.))
            .text_color(Theme::text_tertiary())
            .cursor_pointer()
            .hover(|s| s.bg(Theme::hover()).text_color(Theme::text_secondary()))
            .on_click(self.on_menu(MenuKind::TaskModel(wisp_core::settings::Task::Chat), cx))
            .child(div().min_w_0().truncate().child(model.to_string()))
            .child(ui::icon("chevron-down", 10., Theme::text_tertiary()))
    }

    /// The thinking effort for this conversation, beside the model under its box (`MenuKind::ChatEffort`).
    pub(crate) fn effort_button(&self, id: SharedString, place: Place, effort: &str, cx: &mut Context<Self>) -> Stateful<Div> {
        let label = t(ai::effort_label(effort));
        div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .px(px(4.))
            .rounded(px(4.))
            .text_color(Theme::text_tertiary())
            .cursor_pointer()
            .hover(|s| s.bg(Theme::hover()).text_color(Theme::text_secondary()))
            .on_click(self.on_menu(MenuKind::ChatEffort(place), cx))
            .child(tf!("思考 · {label}", "Thinking · {label}"))
            .child(ui::icon("chevron-down", 10., Theme::text_tertiary()))
    }

    /// The microphone / recording control in a chat composer (`voice.rs`).
    pub(crate) fn voice_control(&self, id: SharedString, place: Place, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Some(elapsed) = self.voice.recording_at(place) {
            let secs = elapsed.as_secs();
            return Some(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        div()
                            .id(id)
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(5.))
                            .h(text_px(30.))
                            .px(px(10.))
                            .rounded(px(15.))
                            .bg(Theme::danger().opacity(0.12))
                            .border_1()
                            .border_color(Theme::danger().opacity(0.35))
                            .text_size(text_px(12.))
                            .text_color(Theme::danger())
                            .cursor_pointer()
                            .hover(|s| s.bg(Theme::danger().opacity(0.18)))
                            .tooltip(ui::tip(t("点击结束录音并转成文字（Esc 取消）")))
                            .on_click(self.on(Cmd::VoiceToggle(place), cx))
                            .child(ui::icon("square", 11., Theme::danger()))
                            .child(format!("{}:{:02}", secs / 60, secs % 60)),
                    )
                    .child(ui::ghost_button(SharedString::from(format!("{}-cancel", place_key(place))), Some("x"), None).h(text_px(26.)).min_w(px(26.)).rounded(px(13.)).tooltip(ui::tip(t("取消录音"))).on_click(self.on(Cmd::VoiceCancel, cx)))
                    .into_any_element(),
            );
        }
        if self.voice.transcribing_at(place) {
            return Some(
                div()
                    .id(id)
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(5.))
                    .h(text_px(30.))
                    .px(px(10.))
                    .rounded(px(15.))
                    .bg(Theme::bg_sunken())
                    .text_size(text_px(12.))
                    .text_color(Theme::text_secondary())
                    .child(ui::spinner(SharedString::from(format!("{}-spin", place_key(place))), 13., Theme::accent()))
                    .child(t("识别中…"))
                    .into_any_element(),
            );
        }
        if wisp_core::asr::ready(&self.settings, "").is_err() { return None }
        let busy_elsewhere = self.voice.busy_elsewhere(place);
        Some(
            ui::ghost_button(id, Some("mic"), None)
                .h(text_px(30.))
                .min_w(px(30.))
                .rounded(px(15.))
                .when(busy_elsewhere, |d| d.opacity(0.4).cursor_default().tooltip(ui::tip(t("另一处正在录音"))))
                .when(!busy_elsewhere, |d| d.tooltip(ui::tip(t("语音输入"))).on_click(self.on(Cmd::VoiceToggle(place), cx)))
                .into_any_element(),
        )
    }
}

/// Stable key fragment for a voice control's child element IDs.
fn place_key(place: Place) -> &'static str {
    match place {
        Place::Home => "home",
        Place::Chat(talk) => talk.side(),
    }
}

/// The window's words for a button of the assistant's card that came without its own.
/// The most characters a button on an offer card shows on one line; a longer label is a sentence and wraps.
const OFFER_SHORT: usize = 12;

fn offer_label(action: &wisp_core::offer::Action) -> &'static str {
    match (action.kind.as_str(), action.arg.as_str()) {
        ("promote_library", _) => t("建成文献库"),
        ("find_pdfs", _) => t("查找开放全文"),
        (_, "screen") => t("筛选"),
        (_, "write") => t("写作"),
        (_, "figures") => t("图片库"),
        (_, "extract") => t("提取"),
        (_, "sources") => t("检索"),
        _ => t("文献"),
    }
}

/// What a question that waits carries beside its words, said in a few words for its row: pictures, quoted passages, files.
pub(crate) fn queued_with(queued: &crate::chat_state::Queued) -> String {
    let (pictures, passages, files) = queued.carries();
    let mut parts = vec![];
    if pictures > 0 { parts.push(tn!("{n} 张图片", "{n}", pictures, "picture")) }
    if passages > 0 { parts.push(tn!("{n} 段引文", "{n}", passages, "passage")) }
    if files > 0 { parts.push(tn!("{n} 个文件", "{n}", files, "file")) }
    parts.join(" · ")
}

/// What the empty question box of a paper's conversation says: one paper, or the papers kept side by side
/// (`Library::talk_papers`). Both are keys of `locales/en.json`.
pub(crate) fn paper_placeholder(papers: usize) -> &'static str {
    if papers > 1 { "就这几篇文献提问，输入 / 选择命令，@ 指图表或文献" } else { PAPER_PLACEHOLDER }
}

/// The box of a paper's conversation as it is made, before a paper is on show.
pub(crate) const PAPER_PLACEHOLDER: &str = "就这篇文献提问，输入 / 选择命令，@ 指图表或文献";
/// The box of the library's conversation (助手).
pub(crate) const LIBRARY_PLACEHOLDER: &str = "交代一件事或提一个问题，输入 / 选择命令，@ 指文献、标签等，可以粘贴图片";
/// The box of the conversation that writes the manuscript (助手写).
pub(crate) const WRITE_PLACEHOLDER: &str = "告诉助手写什么、改什么，@ 指稿件的一节、文献等";

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring in gpui's own `test` attribute.
    use super::{COLUMN_GROWTH, beside_selection, column_width, keyed_by, paper_placeholder, tools_summary};
    use crate::i18n::translate;
    use wisp_core::settings::Language;

    #[test]
    fn a_selection_is_known_by_the_message_it_is_in() {
        // The keys `selectable` texts of a conversation are drawn with: a question, a passage it quotes.
        assert!(keyed_by("asked-write-3", "write", 3));
        assert!(keyed_by("asked-quote-text-write-3-0", "write", 3));
        assert!(!keyed_by("asked-write-30", "write", 3), "another message whose place begins the same");
        assert!(!keyed_by("asked-write-3", "library", 3), "another conversation");
        assert!(!keyed_by("asked-quote-text-write-13-0", "write", 3));
    }

    #[test]
    fn the_box_says_how_many_papers_are_asked_about() {
        // One paper, none yet, or several side by side; each has its own words in English.
        assert_eq!(paper_placeholder(0), paper_placeholder(1));
        assert_ne!(paper_placeholder(1), paper_placeholder(2));
        assert_eq!(paper_placeholder(2), paper_placeholder(3));
        for papers in [1, 2] {
            let said = paper_placeholder(papers);
            assert_ne!(translate(Language::En, said), said, "missing translation: {said}");
        }
        assert!(translate(Language::En, paper_placeholder(2)).contains("these papers"));
    }

    #[test]
    fn the_conversation_widens_with_a_wide_page_up_to_a_limit() {
        // The reading width in a page that has only it to spare, more in a wider one, never past the limit.
        assert_eq!(column_width(800., 720.), 720.);
        assert_eq!(column_width(1200., 720.), 900.);
        assert_eq!(column_width(3000., 720.), 720. * COLUMN_GROWTH);
        // 铺满 is the place itself, whatever it is.
        assert!(column_width(3000., 100_000.) >= 3000.);
    }

    #[test]
    fn the_bar_stands_by_the_selection_and_inside_the_view() {
        // A view 400 by 600, a bar 160 by 30, lines 22 high.
        let (view, bar, line) = ((400., 600.), (160., 30.), 22.);
        // Under the line the selection ends on, from where it ends.
        assert_eq!(beside_selection(view, (40., 100.), (120., 144.), line, bar), Some((116., 172.)));
        // Near the right edge it is moved in, never out of the view.
        assert_eq!(beside_selection(view, (40., 100.), (390., 144.), line, bar), Some((234., 172.)));
        // Too near the foot for the bar under it: over the first line, clear of the words.
        assert_eq!(beside_selection(view, (40., 300.), (120., 560.), line, bar), Some((36., 264.)));
        // An end below the view, the start in it: over the start.
        assert_eq!(beside_selection(view, (40., 300.), (120., 900.), line, bar), Some((36., 264.)));
        // A start above the view and the end in it: under the end, at the top as need be.
        assert_eq!(beside_selection(view, (40., -500.), (120., 10.), line, bar), Some((116., 38.)));
        // The selection fills the view: at its foot.
        assert_eq!(beside_selection(view, (40., -500.), (120., 900.), line, bar), Some((36., 564.)));
        // None of it in view, above or below: no bar.
        assert_eq!(beside_selection(view, (40., -300.), (120., -40.), line, bar), None);
        assert_eq!(beside_selection(view, (40., 620.), (120., 700.), line, bar), None);
        // A view narrower than the bar: at its left edge, where it wraps.
        assert_eq!(beside_selection((120., 600.), (40., 100.), (100., 144.), line, bar), Some((6., 172.)));
    }

    #[test]
    fn a_kept_answer_names_its_section() {
        use wisp_core::review::{Review, ReviewSection};
        let mut review = Review::default();
        assert_eq!(super::section_of("## 一、引言\n\n正文一段。\n", &review), ("一、引言".to_string(), "正文一段。".to_string()));
        // Without a heading it is numbered; a heading with nothing under it is the text itself.
        assert_eq!(super::section_of("正文一段。", &review), ("正文 1".to_string(), "正文一段。".to_string()));
        assert_eq!(super::section_of("## 只有标题", &review).0, "正文 1");
        // Kept again, it is another section: a click overwrites nothing.
        review.sections.push(ReviewSection { name: "一、引言".into(), body: "旧".into() });
        assert_eq!(super::section_of("## 一、引言\n新", &review).0, "一、引言 (2)");
    }

    #[test]
    fn a_question_carries_where_the_review_stands_and_not_its_text() {
        use wisp_core::review::{Review, ReviewSection};
        let mut review = Review { requirements: "中文，600 字".into(), ..Default::default() };
        assert!(super::review_note(&review).contains("写作要求尚未确认") && super::review_note(&review).contains("中文，600 字"));
        review.requirements_confirmed = true;
        review.outline = "一、引言".into();
        assert!(super::review_note(&review).contains("大纲尚未确认"));
        review.outline_confirmed = true;
        review.sections.push(ReviewSection { name: "一、引言".into(), body: "很长的正文".into() });
        let note = super::review_note(&review);
        assert!(note.contains("已由用户确认") && note.contains("已保存的章节：一、引言") && !note.contains("很长的正文"));
        // The one question that checks the saved sections is given them, as the record holds them; an empty one is left out.
        review.sections.push(ReviewSection { name: "二、方法".into(), body: " ".into() });
        review.sections.push(ReviewSection { name: "三、结论".into(), body: "根向下长 [P1 p.2 \"Roots grow down\"]。\n".into() });
        assert!(super::verifies_sections(" /verify 已保存的各节正文 ") && super::verifies_sections(super::VERIFY_SECTIONS));
        assert!(!super::verifies_sections("/verify") && !super::verifies_sections("/verify 根向下长"));
        let sections = super::review_sections(&review);
        assert!(sections.contains("下面这 2 节") && sections.contains("## 一、引言\n很长的正文\n\n## 三、结论\n根向下长 [P1 p.2 \"Roots grow down\"]。") && !sections.contains("二、方法"));
    }

    #[test]
    fn the_last_answer_is_offered_to_the_step_once() {
        use crate::app::ChatItem;
        use wisp_core::review::{Review, ReviewSection};
        let asked = |text: &str| ChatItem::User { text: text.into(), images: vec![], prompt: String::new(), files: vec![] };
        let said = |text: &str| ChatItem::Answer(text.into());
        let mut review = Review::default();
        // The whole answer, the piece before its tool call included; nothing while the question is the last thing said.
        let mut messages = vec![asked("/review 根"), said("先查一下。"), ChatItem::Tool { call: "查看概况".into(), result: None, images: vec![] }, said("要求如下。")];
        assert_eq!(super::review_offer(&messages, 0, &review).as_deref(), Some("先查一下。\n\n要求如下。"));
        assert_eq!(super::review_offer(&messages[..1], 0, &review), None);
        // Taken, it is not offered to the step after: by the mark in this session, by what the record holds in a conversation opened again.
        review.requirements = "先查一下。\n\n要求如下。".into();
        review.requirements_confirmed = true;
        assert_eq!(super::review_offer(&messages, messages.len(), &review), None);
        assert_eq!(super::review_offer(&messages, 0, &review), None);
        // What is said next is the next step's; a mark left by a longer conversation says nothing.
        messages.extend([asked("提出初步框架"), said("框架如下。")]);
        assert_eq!(super::review_offer(&messages, 4, &review).as_deref(), Some("框架如下。"));
        assert_eq!(super::review_offer(&messages, 40, &review).as_deref(), Some("框架如下。"));
        // A text written in the record that waits to be confirmed comes before any answer.
        review.framework = "自己写的框架".into();
        assert_eq!(super::review_offer(&messages, 4, &review), None);
        // A section saved is told by its text, under whatever name.
        review = Review { framework_confirmed: true, outline: "一、引言".into(), outline_confirmed: true, ..review };
        messages.extend([asked("写第一节"), said("## 一、引言\n\n正文一段。")]);
        assert!(super::review_offer(&messages, 6, &review).is_some());
        review.sections.push(ReviewSection { name: "一、引言".into(), body: "正文一段。".into() });
        assert_eq!(super::review_offer(&messages, 0, &review), None);
    }

    #[test]
    fn the_model_is_told_which_button_takes_its_answer() {
        use wisp_core::review::Review;
        let mut review = Review::default();
        assert!(super::review_note(&review).contains("「采用为写作要求」") && super::review_note(&review).contains("完整的一份"));
        review.requirements = "中文".into();
        review.requirements_confirmed = true;
        assert!(super::review_note(&review).contains("「采用为初步框架」"));
        review.framework_confirmed = true;
        assert!(super::review_note(&review).contains("「采用为大纲」"));
        review.outline_confirmed = true;
        assert!(super::review_note(&review).contains("「保存正文」"));
    }

    #[test]
    fn tool_runs_in_a_line() {
        assert_eq!(tools_summary(&["检索全文：chromium", "查看概况", "检索全文：10x · 第 2 页起"]), "检索全文 ×2 · 查看概况");
        assert_eq!(tools_summary(&[]), "");
    }
}
