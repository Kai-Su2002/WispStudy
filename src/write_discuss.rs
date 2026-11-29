//! 讨论本句 in 翻译 (`write_translate.rs`, `wisp_core::discuss`): under the block being edited stands a field
//! to say what one thinks of the sentence the caret is in, and the model answers that. 重译本句 and 换个说法 give
//! versions unasked; here the person leads: a word they doubt, what the sentence should stress. An answer is words
//! to read, and where a change was asked for or is called for, the sentence written anew with 采用 beside it,
//! which puts it where the sentence stands in the block's field, as the person's change and one step of its Undo.
//!
//! The talk is of one block (`Discussing`): it goes on from sentence to sentence there, each turn telling the model
//! only what changed since the last (`discuss::message`), and is put away with × or when another block's begins.
//! Its words can be selected and copied while an answer is still coming, and what is selected put before the next
//! question as a quotation (引用追问), which the model is given with it.

use crate::app::{Cmd, Workspace};
use crate::compare::Comparison;
use crate::i18n::t;
use crate::theme::{self, Theme, text_px};
use crate::ui;
use crate::write_translate::Do;
use gpui::{prelude::FluentBuilder, *};
use std::ops::Range;
use wisp_core::ai::{self, Change};
use wisp_core::discuss::{self, About, Piece};
use wisp_core::follow::{self, Part, Unit};
use wisp_core::glossary;
use wisp_core::settings::Task;

/// A question about a sentence and its answer.
pub struct Exchange {
    /// The person's words, and what they quoted with them.
    pub words: String,
    pub quotes: Vec<String>,
    /// What was sent: the words with what the turn is about where the model had not been told (`discuss::message`).
    pub sent: String,
    pub about: About,
    /// Which sentence of how many in the block it is about; `None` for a block of one sentence.
    pub place: Option<(usize, usize)>,
    /// The answer, streaming into its one row (`Workspace::compare_ask`).
    pub answer: Comparison,
    /// What the sentence it is about says in the field now: a sentence taken stands there after.
    pub stands: String,
    /// Which of the answer's sentences was taken.
    pub taken: Option<usize>,
}

impl Exchange {
    pub fn answered(&self) -> &str {
        self.answer.rows.first().map_or("", |row| row.result.as_str())
    }
}

/// The talk about the sentences of the block being edited.
pub struct Discussing {
    pub manuscript: String,
    pub language: String,
    pub unit: usize,
    /// What the unit said when the talk began (`Unit::sent`): a talk about words that have since changed is put away.
    pub sent: String,
    /// The instructions it began under and who answers: the same for every turn.
    system: String,
    profile: ai::Profile,
    pub turns: Vec<Exchange>,
    /// The turns before the last are on show.
    pub unfolded: bool,
}

impl Discussing {
    pub fn busy(&self) -> bool {
        self.turns.last().is_some_and(|turn| turn.answer.busy())
    }

    /// What was said so far as it is sent again: the person's turns and the model's, by turns.
    fn said(&self) -> Vec<String> {
        self.turns.iter().flat_map(|turn| [turn.sent.clone(), discuss::replayed(turn.answered())]).collect()
    }
}

/// The words of an answer drawn with what a model marks in them (bold, code), selectable.
fn styles_of(rich: &wisp_core::markdown::Rich) -> Vec<(Range<usize>, HighlightStyle)> {
    rich.spans()
        .filter_map(|(range, marks)| {
            let mut style = HighlightStyle::default();
            if marks.bold { style.font_weight = Some(FontWeight::SEMIBOLD) }
            if marks.italic { style.font_style = Some(FontStyle::Italic) }
            if marks.code { style.background_color = Some(Theme::groove()) }
            (style != HighlightStyle::default()).then_some((range, style))
        })
        .collect()
}

/// Where a sentence written anew differs from the one it is for: the words it adds, shaded (as a version's are),
/// without the spaces around them.
fn added(before: &str, after: &str) -> Vec<(Range<usize>, HighlightStyle)> {
    let Some((_, pieces)) = ai::word_diff(before, after) else { return vec![] };
    if pieces.iter().map(|(_, piece)| piece.as_str()).collect::<String>() != after { return vec![] }
    let mut at = 0;
    let mut marks = vec![];
    for (change, piece) in &pieces {
        let start = at + (piece.len() - piece.trim_start().len());
        at += piece.len();
        if *change == Change::Added && !piece.trim().is_empty() { marks.push((start..start + piece.trim().len(), HighlightStyle { background_color: Some(Theme::accent_soft()), ..Default::default() })) }
    }
    marks
}

impl Workspace {
    /// What stands in the question field sent as a turn about the sentence the caret of the block's field is in (the
    /// sentences its selection touches, the words selected named with them). The first turn of a block begins its
    /// talk; while an answer is coming nothing is sent and the words stay in the field.
    pub(crate) fn discuss_send(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let translate = &lib.writing.translate;
        let Some(editing) = translate.editing.clone() else { return };
        if translate.discuss.as_ref().is_some_and(Discussing::busy) { return }
        let words = translate.ask.read(cx).text().trim().to_string();
        if words.is_empty() { return }
        let Some((id, language, unit, _)) = self.translate_unit(editing.unit).filter(|(id, language, unit, _)| *id == editing.manuscript && *language == editing.language && unit.sent == editing.sent) else { return };
        let input = translate.editor.read(cx);
        let (target_block, sel) = (input.text().to_string(), input.selection());
        if target_block.trim().is_empty() { return self.say(t("这一段还没有译文：先译出来或写上几个字，再讨论。"), cx) }
        let source_block = follow::as_written(&unit.sent, &unit.cites);
        let link = (unit.part == Part::Text).then(|| follow::sentence_pair(&source_block, &target_block, sel.clone())).flatten();
        let (span, source_sent, place) = match &link {
            Some(link) => (link.target.clone(), source_block[link.source.clone()].to_string(), (link.total > 1).then_some((link.index, link.total))),
            None => (0..target_block.len(), source_block.clone(), None),
        };
        let target_sent = target_block[span].to_string();
        // A whole sentence selected (as one just taken is) is the sentence, not words picked out of it.
        let picked = Some(target_block.get(sel).unwrap_or("").trim()).filter(|picked| *picked != target_sent.trim()).unwrap_or("").to_string();
        let about = About { source_block, target_block, source_sent, target_sent: target_sent.clone(), picked };
        let same = |talk: &&Discussing| talk.unit == editing.unit && talk.sent == unit.sent && talk.manuscript == id && talk.language == language;
        let (system, profile, mut said, last) = match translate.discuss.as_ref().filter(same) {
            Some(talk) => (talk.system.clone(), talk.profile.clone(), talk.said(), talk.turns.last().map(|turn| turn.about.clone())),
            None => {
                let (pairs, requirement) = self.translate_rules(&id, &language);
                (discuss::system(&language, &glossary::occurring(&unit.sent, &pairs), &requirement), self.settings.profile_for_or_default(Task::Translate), vec![], None)
            }
        };
        let quotes = translate.ask_quotes.clone();
        let sent = discuss::message(&about, last.as_ref(), &quotes, &words);
        said.push(sent.clone());
        let request = ai::talk_request(&profile, &system, &said.iter().map(String::as_str).collect::<Vec<_>>());
        let Some(lib) = self.lib.as_mut() else { return };
        let translate = &mut lib.writing.translate;
        translate.generation += 1;
        let generation = translate.generation;
        let exchange = Exchange { words, quotes, sent, about, place, answer: Comparison::new(std::slice::from_ref(&profile), generation), stands: target_sent, taken: None };
        match translate.discuss.as_mut().filter(|talk| same(&&**talk)) {
            Some(talk) => talk.turns.push(exchange),
            None => translate.discuss = Some(Discussing { manuscript: id, language, unit: editing.unit, sent: unit.sent.clone(), system, profile: profile.clone(), turns: vec![exchange], unfolded: false }),
        }
        translate.ask_quotes.clear();
        translate.ask.update(cx, |input, cx| input.set_text("", cx));
        translate.ask_follow.set(2);
        let library = lib.info.id.clone();
        self.compare_ask(
            library,
            generation,
            vec![(request, profile.protocol)],
            |this| this.lib.as_mut()?.writing.translate.discuss.as_mut()?.turns.last_mut().map(|turn| &mut turn.answer),
            |this| if let Some(lib) = this.lib.as_ref() { lib.writing.translate.ask_follow.set(2) },
            cx,
        );
    }

    /// A sentence an answer wrote anew put where the sentence it is for stands in the block's field: one step of the
    /// field's Undo, kept as the person's change as typing is. The sentence is found by its words, so one taken
    /// before, or words typed elsewhere in the block since, do not put it in the wrong place; where its words are no
    /// longer there it goes in place of the field's selection, and with none nothing is changed.
    fn discuss_take(&mut self, turn: usize, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let translate = &mut lib.writing.translate;
        let Some(talk) = translate.discuss.as_mut() else { return };
        if !translate.editing.as_ref().is_some_and(|editing| editing.unit == talk.unit && editing.sent == talk.sent && editing.manuscript == talk.manuscript && editing.language == talk.language) { return }
        let Some(exchange) = talk.turns.get(turn).filter(|exchange| !exchange.answer.busy()) else { return };
        let Some(chosen) = discuss::rewrites(exchange.answered()).into_iter().nth(n) else { return };
        let (stood, asked) = (exchange.stands.clone(), exchange.about.target_sent.clone());
        let editor = translate.editor.clone();
        let (current, sel) = { let input = editor.read(cx); (input.text().to_string(), input.selection()) };
        // As it stands since the last taking, else as it was when asked about (a taking undone in the field). Its
        // leading and trailing spaces belong to the block, not to the sentence.
        let found = [stood.trim(), asked.trim()].into_iter().filter(|words| !words.is_empty()).find_map(|words| current.find(words).map(|at| at..at + words.len()));
        let Some(span) = found.or((!sel.is_empty()).then_some(sel)) else {
            return self.say(t("这一句后来改过，找不到它原来的样子了：在上面选中要换掉的地方，再点采用。"), cx);
        };
        for exchange in talk.turns.iter_mut().filter(|exchange| exchange.stands == stood) { exchange.stands = chosen.clone() }
        for (at, exchange) in talk.turns.iter_mut().enumerate() {
            if at == turn { exchange.taken = Some(n) } else if exchange.stands == chosen { exchange.taken = None }
        }
        // The caret after the sentence, which the talk goes on about; Undo in the field takes the change back.
        let end = span.start + chosen.len();
        editor.update(cx, |input, cx| {
            input.replace_range(span, &chosen, cx);
            input.select_range(end..end, cx);
        });
        editor.read(cx).focus(window);
    }

    /// The last turn, which got no answer, asked again: its words and quotations go back into the field and are sent.
    fn discuss_retry(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let translate = &mut lib.writing.translate;
        let Some(talk) = translate.discuss.as_mut().filter(|talk| !talk.busy()) else { return };
        if !talk.turns.last().is_some_and(|turn| turn.answered().trim().is_empty()) { return }
        let Some(turn) = talk.turns.pop() else { return };
        if talk.turns.is_empty() { translate.discuss = None }
        translate.ask_quotes = turn.quotes;
        translate.ask.update(cx, |input, cx| input.set_text(&turn.words, cx));
        self.discuss_send(cx);
    }

    /// The words selected in the talk, else those selected in the primary beside the block, put before the next
    /// question as a quotation.
    fn discuss_quote(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let said = self.picked.as_ref().filter(|picked| picked.key.starts_with(KEY)).map(|picked| picked.chosen().trim().to_string()).filter(|chosen| !chosen.is_empty());
        let Some(chosen) = said.clone().or_else(|| self.read_picked_text().map(|text| text.trim().to_string())) else { return };
        let Some(lib) = self.lib.as_mut() else { return };
        if said.is_some() { self.picked = None } else { lib.writing.read.pick = None }
        let translate = &mut lib.writing.translate;
        if translate.editing.is_none() { return }
        if !translate.ask_quotes.contains(&chosen) { translate.ask_quotes.push(chosen) }
        translate.ask.read(cx).focus(window);
    }

    /// Whether the words selected are the talk's: its menu then offers 引用追问 (`context.rs`).
    pub(crate) fn discuss_picked(&self) -> bool {
        self.picked.as_ref().is_some_and(|picked| picked.key.starts_with(KEY) && !picked.chosen().trim().is_empty()) && self.lib.as_ref().is_some_and(|lib| lib.writing.translate.editing.is_some())
    }

    pub(crate) fn run_discuss(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Do::Discuss => self.discuss_send(cx),
            Do::DiscussTake(turn, n) => self.discuss_take(turn, n, window, cx),
            Do::DiscussRetry => self.discuss_retry(cx),
            Do::DiscussQuote => self.discuss_quote(window, cx),
            Do::DiscussFocus(asking) => {
                let Some(translate) = self.lib.as_ref().map(|lib| &lib.writing.translate) else { return };
                if asking { translate.ask.read(cx).focus(window) } else { translate.editor.read(cx).focus(window) }
            }
            what => {
                let Some(translate) = self.lib.as_mut().map(|lib| &mut lib.writing.translate) else { return };
                match what {
                    Do::DiscussStop => if let Some(turn) = translate.discuss.as_mut().and_then(|talk| talk.turns.last_mut()) { turn.answer.stop() },
                    Do::DiscussUnfold => if let Some(talk) = translate.discuss.as_mut() { talk.unfolded = !talk.unfolded },
                    Do::DiscussClose => translate.discuss = None,
                    Do::DiscussUnquote(n) if n < translate.ask_quotes.len() => { translate.ask_quotes.remove(n); }
                    _ => {}
                }
            }
        }
        cx.notify();
    }

    /// Before a frame: the question field says what it is for, and a talk about a block whose words changed is gone.
    pub(crate) fn discuss_tend(&mut self, cx: &mut Context<Self>) {
        let Some(translate) = self.lib.as_mut().map(|lib| &mut lib.writing.translate) else { return };
        let Some(editing) = translate.editing.as_ref() else { return };
        let going = translate.discuss.as_ref().is_some_and(|talk| talk.unit == editing.unit && talk.sent == editing.sent && talk.manuscript == editing.manuscript && talk.language == editing.language);
        let placeholder: &'static str = if going { t("接着说…") } else { t("讨论这一句：哪里不对，想要什么样…") };
        translate.ask.update(cx, |input, _| input.set_placeholder(placeholder));
    }

    /// One paragraph of the talk, selectable. Under the one that holds a finished selection stand 引用追问 and 复制.
    fn discuss_text(&self, key: String, text: String, styles: &[(Range<usize>, HighlightStyle)], cx: &mut Context<Self>) -> Div {
        let key = SharedString::from(key);
        let chosen = self.picked.as_ref().filter(|picked| picked.key == key && !picked.held && picked.text.as_ref() == text.as_str()).map(|picked| picked.chosen().to_string()).filter(|chosen| !chosen.trim().is_empty());
        let words = self.selectable_styled(key.clone(), text, styles, vec![], cx);
        div().flex().flex_col().gap(px(2.)).child(words).children(chosen.map(|chosen| {
            let small = |sub: &str, icon: &'static str, label: &'static str| ui::ghost_button(SharedString::from(format!("{key}-{sub}")), Some(icon), Some(t(label).into())).h(text_px(22.)).px(px(6.)).text_size(text_px(11.5));
            div()
                .flex()
                .items_center()
                .gap(px(2.))
                .ml(px(-6.))
                .child(small("quote", "quote", "引用追问").text_color(Theme::accent()).tooltip(ui::tip(t("把选中的字放到下一个问题前面，一起发给模型"))).on_click(self.on(Cmd::Translate(Do::DiscussQuote), cx)))
                .child(small("copy", "copy", "复制").on_click(self.on(Cmd::CopyText(chosen), cx)))
        }))
    }

    /// What stands under the bar of the block being edited: the talk about its sentences, if there is one, and the
    /// field to say something of the sentence the caret is in.
    pub(crate) fn render_discuss(&self, u: usize, unit: &Unit, key: &str, half: f32, cx: &mut Context<Self>) -> AnyElement {
        let lib = self.lib.as_ref().unwrap();
        let translate = &lib.writing.translate;
        let talk = translate.discuss.as_ref().filter(|talk| talk.unit == u && talk.sent == unit.sent);
        let busy = talk.is_some_and(Discussing::busy);
        // The words of the talk stand where the field's do: inside its border and padding.
        let column = half - 18.;
        let mut thread = div().flex().flex_col().gap(px(10.)).w(px(column)).text_size(text_px(13.)).line_height(theme::body_line(21.)).text_color(Theme::text());
        if let Some(talk) = talk {
            let earlier = talk.turns.len().saturating_sub(1);
            let who = crate::write_assist::model_name(&talk.profile);
            thread = thread.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .h(text_px(22.))
                    .text_size(text_px(11.))
                    .line_height(text_px(16.))
                    .text_color(Theme::text_tertiary())
                    .child(div().flex_none().child(t("讨论本句")))
                    .child(div().min_w_0().truncate().child(format!("· {who}")))
                    .when(earlier > 0, |d| {
                        let said = if talk.unfolded { t("收起前面的").to_string() } else { tf!("前面还有 {earlier} 轮", "{earlier} earlier") };
                        d.child(ui::ghost_button(SharedString::from(format!("{key}-talk-unfold")), None, Some(said.into())).h(text_px(20.)).px(px(5.)).text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(ui::icon(if talk.unfolded { "chevron-up" } else { "chevron-down" }, 10., Theme::text_tertiary())).on_click(self.on(Cmd::Translate(Do::DiscussUnfold), cx)))
                    })
                    .child(div().flex_1())
                    .child(ui::icon_action(SharedString::from(format!("{key}-talk-close")), "x", Theme::text_tertiary(), t("收起这次讨论")).on_click(self.on(Cmd::Translate(Do::DiscussClose), cx))),
            );
            let from = if talk.unfolded { 0 } else { earlier };
            for (at, turn) in talk.turns.iter().enumerate().skip(from) {
                thread = thread.child(self.render_exchange(talk, at, turn, key, column, cx));
            }
        }
        // The field: what was quoted for the question over it, the question, and the button that sends or stops.
        let ready = !busy && !translate.ask.read(cx).text().trim().is_empty();
        let round = |id: String, icon: &'static str, lit: bool| div().id(SharedString::from(id)).flex().flex_none().items_center().justify_center().size(px(24.)).rounded(px(12.)).bg(if lit { Theme::accent() } else { Theme::groove() }).cursor_pointer().hover(|s| s.opacity(0.88)).child(ui::icon(icon, 12., if lit { Theme::on_accent() } else { Theme::text_tertiary() }));
        let send = if busy {
            round(format!("{key}-talk-stop"), "square", true).tooltip(ui::tip(t("停下这个回答"))).on_click(self.on(Cmd::Translate(Do::DiscussStop), cx))
        } else {
            let model = crate::write_assist::model_name(&talk.map(|talk| talk.profile.clone()).unwrap_or_else(|| self.settings.profile_for_or_default(Task::Translate)));
            round(format!("{key}-talk-send"), "send", ready).tooltip(ui::tip(tf!("问{model}（Enter）；它看得到原句、这一句和整段", "Ask {model} (Enter); it sees the source sentence, this sentence and the paragraph"))).on_click(self.on(Cmd::Translate(Do::Discuss), cx))
        };
        let quotes: Vec<Div> = translate.ask_quotes.iter().enumerate().map(|(n, quote)| {
            div()
                .flex()
                .items_start()
                .gap(px(6.))
                .child(div().flex_1().min_w_0().pl(px(8.)).border_l_2().border_color(Theme::line_strong()).line_clamp(2).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).child(ui::one_line(quote)))
                .child(ui::ghost_button(SharedString::from(format!("{key}-talk-unquote-{n}")), Some("x"), None).h(text_px(20.)).min_w(px(20.)).on_click(self.on(Cmd::Translate(Do::DiscussUnquote(n)), cx)))
        }).collect();
        // Where the field ends in the page: while an answer comes, the page follows it so the field stays in view.
        let follows = {
            let (follow, scroll) = (translate.ask_follow.clone(), lib.citing.read_scroll.clone());
            canvas(|_, _, _| (), move |bounds, _, window, _| {
                if follow.get() == 0 { return }
                follow.set(follow.get() - 1);
                let (view, offset) = (scroll.bounds(), scroll.offset());
                let over = bounds.bottom() + px(12.) - view.bottom();
                if over > px(0.) && view.size.height > px(0.) {
                    scroll.set_offset(point(offset.x, offset.y - over));
                    window.request_animation_frame();
                }
            })
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        };
        let field = div()
            .id(SharedString::from(format!("{key}-talk-field")))
            .relative()
            .flex()
            .flex_col()
            .gap(px(6.))
            .w(px(half))
            .ml(px(-9.))
            .pl(px(9.))
            .pr(px(5.))
            .py(px(5.))
            .rounded(px(8.))
            .border_1()
            .border_color(Theme::line())
            .bg(Theme::bg_body())
            // Tab in the question goes back to the block's field, as Tab there comes here.
            .on_action(cx.listener(|this, _: &crate::input::Complete, window, cx| this.run_discuss(Do::DiscussFocus(false), window, cx)))
            .child(follows)
            .children(quotes)
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(px(6.))
                    .child(div().flex_none().w(px(half - 9. - 5. - 2. - 24. - 6.)).py(px(2.)).text_size(text_px(13.)).line_height(text_px(20.)).text_color(Theme::text()).child(translate.ask.clone()))
                    .child(send),
            );
        div().flex().flex_col().gap(px(8.)).when(talk.is_some(), |d| d.pt(px(4.)).child(thread)).child(field).into_any_element()
    }

    /// A turn of the talk: the person's words at the right in a quiet bubble, what they are about over them when
    /// that is not what the turn before was about, and the answer under them.
    fn render_exchange(&self, talk: &Discussing, at: usize, turn: &Exchange, key: &str, column: f32, cx: &mut Context<Self>) -> AnyElement {
        let before = at.checked_sub(1).and_then(|before| talk.turns.get(before));
        let moved = before.is_none_or(|before| before.about.source_sent != turn.about.source_sent);
        let about = if !turn.about.picked.is_empty() && (moved || before.is_none_or(|before| before.about.picked != turn.about.picked)) {
            let picked: String = ui::one_line(&turn.about.picked);
            let short = if picked.chars().count() > 28 { format!("{}…", picked.chars().take(28).collect::<String>()) } else { picked };
            Some(tf!("选中「{short}」", "Selected “{short}”"))
        } else {
            turn.place.filter(|_| moved).map(|(index, _)| tf!("第 {} 句", "Sentence {}", index + 1))
        };
        let asked = div()
            .flex()
            .flex_col()
            .items_end()
            .gap(px(2.))
            .children(about.map(|about| div().text_size(text_px(11.)).line_height(text_px(16.)).text_color(Theme::text_tertiary()).child(about)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .max_w(px(column * 0.88))
                    .px(px(12.))
                    .py(px(6.))
                    .rounded(px(14.))
                    .bg(Theme::groove())
                    .children(turn.quotes.iter().map(|quote| div().pl(px(8.)).border_l_2().border_color(Theme::line_strong()).line_clamp(3).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).child(ui::one_line(quote))))
                    .child(self.discuss_text(format!("{KEY}{key}-{at}-asked"), turn.words.clone(), &[], cx)),
            );
        let row = turn.answer.rows.first();
        let (answering, error, note) = (row.is_some_and(|row| row.busy), row.map_or("", |row| row.error.as_str()), row.map_or("", |row| row.note.as_str()));
        let pieces = discuss::parse(turn.answered());
        let last = pieces.len().saturating_sub(1);
        let mut answer = div().flex().flex_col().gap(px(8.));
        let mut sentence = 0;
        for (p, piece) in pieces.iter().enumerate() {
            match piece {
                Piece::Said(said) => {
                    for (q, paragraph) in said.split("\n\n").map(str::trim).filter(|paragraph| !paragraph.is_empty()).enumerate() {
                        let rich = wisp_core::markdown::inline(paragraph);
                        answer = answer.child(self.discuss_text(format!("{KEY}{key}-{at}-{p}-{q}"), rich.text.clone(), &styles_of(&rich), cx));
                    }
                }
                Piece::Rewrite(words) => {
                    let n = sentence;
                    sentence += 1;
                    // The one still being written is not to be taken yet.
                    let coming = answering && p == last;
                    // Taken, and still standing in the field: Undo there takes the mark away with the sentence.
                    let taken = turn.taken == Some(n) && self.lib.as_ref().is_some_and(|lib| lib.writing.translate.editor.read(cx).text().contains(words.as_str()));
                    let take = if coming {
                        ui::spinner(SharedString::from(format!("{key}-talk-{at}-coming-{n}")), 11., Theme::text_tertiary()).into_any_element()
                    } else if taken {
                        div().flex().flex_none().items_center().gap(px(3.)).h(text_px(22.)).text_size(text_px(11.5)).text_color(Theme::text_tertiary()).child(ui::icon("check", 11., Theme::text_tertiary())).child(t("已采用")).into_any_element()
                    } else {
                        ui::ghost_button(SharedString::from(format!("{key}-talk-{at}-take-{n}")), None, Some(t("采用").into())).h(text_px(22.)).px(px(6.)).text_size(text_px(12.)).text_color(Theme::accent()).tooltip(ui::tip(t("换掉上面的这一句；撤销一步就回来"))).on_click(self.on(Cmd::Translate(Do::DiscussTake(at, n)), cx)).into_any_element()
                    };
                    answer = answer.child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(8.))
                            .w(px(column + 18.))
                            .ml(px(-9.))
                            .pl(px(9.))
                            .pr(px(5.))
                            .py(px(6.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(Theme::line())
                            .bg(Theme::bg_sunken())
                            .child(div().flex_1().min_w_0().child(self.discuss_text(format!("{KEY}{key}-{at}-{p}-new"), words.clone(), &added(&turn.about.target_sent, words), cx)))
                            .child(take),
                    );
                }
            }
        }
        if answering && pieces.is_empty() {
            answer = answer.child(div().flex().items_center().gap(px(6.)).h(theme::body_line(21.)).child(ui::spinner(SharedString::from(format!("{key}-talk-{at}-busy")), 12., Theme::text_tertiary())).when(!note.is_empty(), |d| d.child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(note.to_string()))));
        } else if !note.is_empty() {
            answer = answer.child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(note.to_string()));
        }
        // A turn that ended with nothing: why (an error, or the person stopped it), and for the last one, asking again.
        let nothing = !answering && pieces.is_empty();
        if !error.is_empty() || nothing {
            let again = (at + 1 == talk.turns.len() && nothing).then(|| ui::icon_action(SharedString::from(format!("{key}-talk-{at}-retry")), "refresh-cw", Theme::text_tertiary(), t("再问一次")).on_click(self.on(Cmd::Translate(Do::DiscussRetry), cx)));
            let said = if error.is_empty() { div().text_color(Theme::text_tertiary()).child(t("停下了，没有回答。")) } else { div().text_color(Theme::danger()).child(self.selectable(format!("{KEY}{key}-{at}-error"), error.to_string(), cx)) };
            answer = answer.child(div().flex().items_center().gap(px(4.)).child(said.flex_1().min_w_0().text_size(text_px(12.)).line_height(text_px(18.))).children(again));
        }
        div().flex().flex_col().gap(px(8.)).child(asked).child(answer).into_any_element()
    }
}

/// What the keys of the talk's selectable texts begin with: a selection there is told from any other by it.
const KEY: &str = "discuss-";

#[cfg(test)]
mod tests {
    use super::added;

    #[test]
    fn a_sentence_written_anew_shades_only_what_it_adds() {
        let before = "We separately constructed candidate gene sets.";
        let after = "We constructed candidate gene sets on their own.";
        let marks: Vec<&str> = added(before, after).into_iter().map(|(range, _)| &after[range]).collect();
        assert_eq!(marks, vec!["on their own"]);
        assert!(added(before, before).is_empty());
    }
}
