//! The card under a citation of an answer that the pointer rests on (`markdown::Hover`): the paper it names (who
//! wrote it, the journal and year, the title), the sentence it quotes with its page and whether the paper says it,
//! else the start of the abstract, and where a click goes. A peek, not a stop on the way: the click on the
//! citation still goes straight to the paper.
//!
//! It comes up after a moment, so a pointer crossing a table of citations raises none, and at once when the
//! pointer goes from one citation to the next. It stands under the citation's last line, or over its first where
//! there is no room below, never on it, and takes no clicks: the pointer going onto it has left the citation, and
//! the card goes. A press on the citation ends it too. The card under a citation of the manuscript (`write_source`)
//! is drawn with the same parts.

use crate::app::{Chat, Talk, Workspace};
use crate::i18n::t;
use crate::markdown::{Hover, Hovered};
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::time::{Duration, Instant};
use wisp_core::ai;
use wisp_core::model::Paper;

/// How long the pointer rests on a citation before its card comes up.
const WAIT: Duration = Duration::from_millis(350);

/// The longest start of an abstract a card shows.
const ABSTRACT_CHARS: usize = 260;

/// A citation of an answer the pointer is on, since when, and whether a press on it has done with its card.
pub struct CiteHover {
    pub at: Hovered,
    since: Instant,
    pressed: bool,
}

impl CiteHover {
    /// Its card is up.
    fn shown(&self) -> bool {
        !self.pressed && self.since.elapsed() >= WAIT
    }
}

impl Workspace {
    /// What the pointer did about the citations of an answer of a conversation (`answer`, the id it was drawn with).
    pub(crate) fn hover_cited(&mut self, talk: Talk, answer: &str, hover: Hover, cx: &mut Context<Self>) {
        let Some(chat) = self.lib.as_mut().map(|lib| lib.chat_mut(talk)) else { return };
        // Each answer hears every move: one tells only of its own citations, and leaves another's card alone.
        let mine = chat.cite_hover.as_ref().is_some_and(|now| now.at.answer == answer);
        let shown = chat.cite_hover.as_ref().is_some_and(CiteHover::shown);
        match hover {
            Hover::Moved(Some(at)) => {
                if let Some(now) = chat.cite_hover.as_mut().filter(|now| now.at.same(&at)) {
                    if now.at.line != at.line {
                        now.at.line = at.line;
                        cx.notify();
                    }
                    return;
                }
                // From one card straight to the next citation: its card is up at once.
                let since = if shown { Instant::now().checked_sub(WAIT).unwrap_or_else(Instant::now) } else { Instant::now() };
                chat.cite_hover = Some(CiteHover { at, since, pressed: false });
                if shown { return cx.notify() }
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(WAIT).await;
                    this.update(cx, |_, cx| cx.notify()).ok();
                })
                .detach();
            }
            Hover::Drawn(Some(at)) if mine => {
                let Some(now) = chat.cite_hover.as_mut() else { return };
                if !now.at.same(&at) {
                    // The answer moved under a pointer that stayed: what is under it now was not pointed at.
                    chat.cite_hover = None;
                    if shown { cx.notify() }
                } else if now.at.line != at.line {
                    now.at.line = at.line;
                    if shown { cx.notify() }
                }
            }
            Hover::Moved(None) | Hover::Drawn(None) if mine => {
                chat.cite_hover = None;
                if shown { cx.notify() }
            }
            Hover::Pressed if mine => {
                if let Some(now) = chat.cite_hover.as_mut() { now.pressed = true }
                if shown { cx.notify() }
            }
            _ => {}
        }
    }

    /// The card under the citation of answer `answer` (its text `content`) the pointer rests on, once it is up.
    pub(crate) fn render_cite_card(&self, chat: &Chat, answer: &str, content: &str) -> Option<AnyElement> {
        let hovered = chat.cite_hover.as_ref().filter(|now| now.at.answer == answer && now.shown())?;
        let at = &hovered.at;
        let citation = &at.citation;
        // A conversation begun anew draws its answers under the same ids: the card is for a citation still written where it was.
        let (piece, range) = &at.at;
        if !crate::markdown::texts(content).get(*piece).and_then(|text| text.get(range.clone())).is_some_and(|part| part.contains(citation.label.as_str())) { return None }
        let lib = self.lib.as_ref()?;
        let Some(source) = chat.sources().iter().find(|source| source.label == citation.label) else {
            let missing = div().text_size(text_px(12.)).text_color(Theme::danger()).child(tf!("这次对话里没有 {} 这篇文献。", "Paper {} is not in this conversation.", citation.label));
            return Some(placed(frame(vec![missing.into_any_element()], None), at.line));
        };
        // Read in another library: only what the conversation kept of it is at hand, and the click opens that library.
        if !source.library.is_empty() {
            let head = div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(div().flex().items_baseline().gap(px(6.)).text_size(text_px(11.)).child(div().flex_none().text_color(Theme::accent()).child(source.label.clone())).child(div().min_w_0().text_color(Theme::text_tertiary()).child(tf!("文献库「{}」", "Library “{}”", source.library_name))))
                .child(title(source.title.clone()));
            let hint = tf!("点击：打开文献库「{}」，转到这篇文献", "Click: open the library “{}” at this paper", source.library_name);
            return Some(placed(frame(vec![head.into_any_element()], Some(hint)), at.line));
        }
        let Some(paper) = lib.paper(&source.paper_id) else {
            let gone = div().flex().flex_col().gap(px(3.)).child(title(source.title.clone())).child(div().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(t("这篇文献已经不在文献库里了。")));
            return Some(placed(frame(vec![gone.into_any_element()], None), at.line));
        };
        let mut rows: Vec<AnyElement> = vec![paper_head(&source.label, paper).into_any_element()];
        // An attachment cited is named by its number and file, as on the chip under the answer.
        let attachment = citation.file.and_then(|n| lib.attachments(&paper.id).get(n - 1).map(|file| (n, file.title.clone())));
        if let Some((n, name)) = &attachment {
            rows.push(div().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(ui::one_line(&tf!("附件 S{n} {name}", "Attachment S{n} {name}"))).into_any_element());
        }
        // Where the sentence was found, when it is not where the answer says: the click goes there too (`Cmd::GotoCited`).
        let check = chat.checks.get(&(citation.label.clone(), citation.file, citation.page, citation.quote.clone()));
        let page = match check {
            Some(ai::Quoted::Elsewhere(page) | ai::Quoted::Begins(page, _)) => Some(*page),
            _ => citation.page,
        };
        if !citation.quote.is_empty() {
            let verdict = crate::chat::quote_verdict(check).map(|(mark, said, color)| div().flex().items_center().gap(px(4.)).text_size(text_px(11.)).text_color(color).child(ui::icon(mark, 11., color)).child(said));
            rows.push(sentence(citation.quote.clone(), page.unwrap_or(0)).children(verdict).into_any_element());
        } else if !paper.abstract_text.trim().is_empty() {
            rows.push(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).child(cut(&ui::one_line(&paper.abstract_text), ABSTRACT_CHARS)).into_any_element());
        }
        // Without a PDF to open at it, a page is no place to go: the click shows the paper.
        let opens_pdf = page.is_some() && (attachment.is_some() || lib.pdf_file(&paper.id).is_some());
        let hint = match page {
            Some(_) if opens_pdf && !citation.quote.is_empty() => t("点击：打开原文，定位到这句").to_string(),
            Some(page) if opens_pdf => tf!("点击：打开原文第 {} 页", "Click: open the paper at page {}", page),
            _ => t("点击：打开这篇文献").to_string(),
        };
        Some(placed(frame(rows, Some(hint)), at.line))
    }
}

/// A paper's title as a card shows it.
fn title(title: String) -> Div {
    div().text_size(text_px(13.)).line_height(text_px(18.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(title)
}

/// The head of a paper on a card: the label it is cited by in the accent, who wrote it and when, its title, and
/// the journal and year.
pub(crate) fn paper_head(label: &str, paper: &Paper) -> Div {
    let about = [paper.journal.trim().to_string(), paper.year.map(|year| year.to_string()).unwrap_or_default()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
    div()
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(div().flex().items_baseline().gap(px(6.)).text_size(text_px(11.)).child(div().flex_none().text_color(Theme::accent()).child(label.to_string())).child(div().min_w_0().text_color(Theme::text_tertiary()).child(paper.citation())))
        .child(title(paper.title.clone()))
        .when(!about.is_empty(), |d| d.child(div().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(about)))
}

/// The sentence of a paper a citation rests on, set off by the accent, with its page (none when 0).
pub(crate) fn sentence(sentence: String, page: usize) -> Div {
    div()
        .mt(px(4.))
        .pl(px(8.))
        .border_l_2()
        .border_color(Theme::accent())
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).child(cut(&sentence, 320)))
        .when(page > 0, |d| d.child(div().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(tf!("第 {} 页", "Page {}", page))))
}

/// A card of papers: its rows, and under a line what a click on the citation does.
pub(crate) fn frame(rows: Vec<AnyElement>, hint: Option<String>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .w(px(380.))
        .px(px(12.))
        .py(px(10.))
        .rounded(px(10.))
        .border_1()
        .border_color(Theme::line_strong())
        .bg(Theme::bg_body())
        .shadow(crate::theme::shadow_panel())
        .children(rows)
        .when_some(hint, |d, hint| d.child(div().pt(px(6.)).border_t_1().border_color(Theme::line()).text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(hint)))
}

/// A card set by the citation it is about (`line`, the box of its lines in the window): under its last line, or
/// over its first where the window has no room below. Something as tall as the citation stands in its place on the
/// side the card is not, so the card never covers it, whichever way it opens.
pub(crate) fn placed(card: Div, line: Bounds<Pixels>) -> AnyElement {
    let gap = px(4.);
    let column = div().flex().flex_col().child(div().h(line.size.height + gap)).child(card).child(div().h(gap));
    deferred(anchored().position(line.origin).child(column)).with_priority(2).into_any_element()
}

/// The first `most` characters of a text, and an ellipsis when it goes on.
fn cut(text: &str, most: usize) -> String {
    if text.chars().count() <= most { return text.to_string() }
    format!("{}…", text.chars().take(most).collect::<String>().trim_end())
}
