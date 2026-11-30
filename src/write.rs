//! 写作: the manuscript on the left, one part at a time, and on the right
//! the sentences the library's papers have in the same part: how they open
//! it until something is asked, then those closest to the selection or the
//! paragraph at the caret, asked for by a shortcut (write_find.rs). A
//! sentence can be cited, copied, unfolded into the sentences around it,
//! or looked at where it stands in its PDF. The panel also says how much of the library there is
//! to draw on, and lets a model sort the full texts into parts or read the
//! pages of files that gave no text.

use crate::i18n::{label, t};
use crate::app::{Cmd, MenuItem, MenuKind, Side, Workspace};
use crate::settings::SettingsPage;
use crate::theme::{self, Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use serde_json::Value;
use wisp_core::settings::Task;
use wisp_core::structure::SECTIONS;

/// The tags offered for narrowing the candidates, in a menu: the commonest.
const NARROWING_TAGS: usize = 24;

/// The manuscript's right margin while comments mark it: room for their markers.
const MARGIN: f32 = 36.;
/// Room between the frame of the sheet being written and its text, at each side.
const SHEET_MARGIN: f32 = 40.;
/// A page narrower than this has no room for the manuscript and the panel side by side.
const STACK_UNDER: f32 = 680.;
/// How much of such a page's height the panel takes while it is open under the manuscript.
const DRAWER_SHARE: f32 = 0.46;

/// What the empty manuscript says: to the person who writes it, and beside the conversation in which the assistant does.
pub(crate) const PLACEHOLDER: &str = "在这里写，中文或别的语言都可以，先写下想表达的意思。写好一段，选中它：旁边出现「找句子」「配引用」「润色」这些工具。";
const PLACEHOLDER_AGENT: &str = "这一节还是空的。在左边告诉助手要写什么，它会写在这里；也可以自己动笔。";
/// Over a section that has subsections: its own text is what comes before them.
const PLACEHOLDER_OVER: &str = "这里写小节之前的概述，也可以空着。它的各个小节在下面，点一个单独写。";

/// How long a text is, as a writer counts it: a Chinese, Japanese or Korean
/// letter is one, and so is every word of a language that spaces them.
/// The second is whether letters were counted, which is what to call the number.
/// The engine counts it (`manuscript::text_length`), so the card that asks before a section is written anew says the outline's number.
/// Kept for the next frame (`memo.rs`): the outline counts every section with every frame.
pub(crate) fn text_length(text: &str) -> (usize, bool) {
    crate::memo!(LENGTHS: (usize, bool), 512);
    LENGTHS.with(|memo| memo.get(crate::memo::key(text), || wisp_core::manuscript::text_length(text)))
}

/// The pictures a manuscript shows (`manuscript::pictures_used`), kept for the next frame: the outline counts
/// them and the editor is told them with every frame.
pub(crate) fn pictures_used(manuscript: &wisp_core::manuscript::Manuscript) -> Vec<String> {
    crate::memo!(PICTURES: std::rc::Rc<Vec<String>>, 16);
    let bodies: Vec<&str> = manuscript.sections.iter().map(|section| section.body.as_str()).collect();
    PICTURES.with(|memo| memo.get(crate::memo::key(&bodies), || std::rc::Rc::new(wisp_core::manuscript::pictures_used(manuscript)))).to_vec()
}

/// That length in words: 「1200 字」 for a text with Chinese in it, 「300 词」 for one without.
pub(crate) fn length_label(text: &str) -> String {
    let (n, letters) = text_length(text);
    count_label(n, letters)
}

/// A length already counted, said: in letters (字) or in words (词).
pub(crate) fn count_label(n: usize, letters: bool) -> String {
    if letters { tf!("{n} 字", "{n} characters") } else { tf!("{n} 词", "{n} words") }
}

impl Workspace {
    pub fn render_write(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // The other mode: the assistant writes, the person talks with it beside the manuscript.
        if self.settings.agent_writing { return self.render_write_agent(width, window, cx) }
        // Too narrow for both side by side (a small window, or a paper open at the right): the manuscript has the page,
        // and the panel is a drawer under it, folded to its tabs until one is asked for. Each scrolls by itself: a page
        // that scrolled both would take the wheel from the manuscript at its end.
        let stacked = width < STACK_UNDER;
        let panel = if stacked { width } else if width > 1500. { 480. } else if width > 980. { 420. } else { 340. };
        // Read through, the manuscript has the page: the panel is for the section being written, and under 译稿 it
        // stays as it was when 译稿 was turned on (`Writing::panel_shown`), open or put away.
        let beside = self.lib.as_ref().is_none_or(|lib| lib.writing.panel_shown());
        let editor = self.render_manuscript_column(if stacked || !beside { width } else { width - panel }, false, stacked, window, cx);
        div().id("write-page").flex().size_full().when(stacked, |d| d.flex_col()).child(editor)
            .when(beside, |d| d.child(self.render_candidates(panel, stacked, window, cx)))
            .into_any_element()
    }

    /// The manuscript: its bar, the section being written (or the whole of it to read, or an earlier version of
    /// the section), and what stands under it. `width` is the column's own. Beside the conversation that writes
    /// (`agent`) the tools for a paragraph are left out: what is to change is said there, and where the person
    /// writes nothing is said to an assistant at all (the tools give back something to take or leave).
    pub(crate) fn render_manuscript_column(&mut self, width: f32, agent: bool, stacked: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.glossary_attend(cx);
        self.signs_tend();
        self.track_tend(cx);
        self.comment_reveal(window, cx);
        self.seek_reveal(window, cx);
        self.read_tend(window, cx);
        if !self.lib.as_ref().is_some_and(|lib| lib.writing.translate.loaded) { self.translate_versions() }
        // 译文对照: the translations still missing are asked for before the page is drawn (write_facing.rs).
        let facing = self.write_facing_shown();
        // 翻译: while the language beside is one the manuscript keeps a version in, that version is the right half (write_translate.rs).
        if facing { self.translate_tend(window, cx) }
        let translating = facing && self.translate_shown().is_some();
        if facing && !translating { self.write_facing_tend(cx) }
        // Over a section, the paragraph the caret was in stays in view while the rows above it fill in.
        self.write_facing_reveal(window);
        let lib = self.lib.as_ref().unwrap();
        let writing = &lib.writing;
        let text = writing.editor.read(cx).text().to_string();
        // The words comments are about, drawn on a tint in the manuscript, and a marker in its margin on each line that has some.
        let marks = self.comment_marks(&text);
        let noted: Vec<(std::ops::Range<usize>, Hsla)> = marks.iter().map(|(range, tint, _)| (range.clone(), *tint)).collect();
        let tops = writing.editor.read(cx).mark_tops().to_vec();
        let markers = self.render_comment_markers(&marks, tops.get(..marks.len()).unwrap_or(&[]), cx);
        // 修订模式 (tracking.rs): the words that came on a tint after the comments' words, those that went struck where they
        // stood, a bar in the left margin beside each change. It says all that the assistant's lit changes would.
        let tracking = self.tracking_on();
        let (tracked, ghosts, track_bars) = self.track_marks();
        let track_bars = self.render_track_bars(&track_bars, cx);
        // What the assistant has changed (revise.rs): tinted after the comments' words, a bar in the left margin on its lines.
        // The tints move for a moment after each change: frames are asked for until they rest.
        let (changed, bars, moving) = if tracking { (vec![], vec![], false) } else { self.revise_marks(&text, std::time::Instant::now()) };
        if moving { window.request_animation_frame() }
        let bars = self.render_revise_bars(&bars, cx);
        // Whose each block is, once two people wrote in the manuscript (signing.rs).
        let signed = self.render_sign_bars(&text, cx);
        let links = self.citation_links();
        let folds = self.lib.as_ref().map(|lib| lib.citing.read.here.clone()).unwrap_or_default();
        // What the search over the manuscript found here, last: a click on words is a comment's before it is anything else.
        let found = self.seek_marks(&text, cx);
        // The pictures the text shows (write_figures.rs): those of the section being written, or of every section read through.
        let shown: Vec<String> = match self.lib.as_ref().filter(|lib| lib.writing.reading).and_then(|lib| lib.writing.current()) {
            Some(manuscript) => pictures_used(manuscript),
            None => wisp_core::manuscript::picture_lines(&text).into_iter().map(|picture| picture.address).collect(),
        };
        let pictures = self.manuscript_shots(&shown, cx);
        let lib = self.lib.as_ref().unwrap();
        // How many subsections the section being written has (those right under it, as the outline counts them): 结果 shows its results under its own text.
        let subsections = lib.writing.current().and_then(|m| {
            let at = m.sections.iter().position(|s| s.id == lib.writing.section_id)?;
            Some(m.sections[wisp_core::manuscript::under(&m.sections, at)].iter().filter(|s| s.level == m.sections[at].level + 1).count())
        }).unwrap_or(0);
        lib.writing.editor.update(cx, |input, _| {
            input.set_marks(noted.into_iter().chain(tracked).chain(changed).chain(found).collect());
            input.set_ghosts(ghosts);
            input.set_links(links);
            input.set_folds(folds);
            input.set_pictures(pictures);
            input.set_placeholder(if subsections > 0 { PLACEHOLDER_OVER } else if agent { PLACEHOLDER_AGENT } else { PLACEHOLDER });
            // Over its subsections a section's own text is a few lines: they follow it, not a page left blank.
            input.min_lines = if subsections > 0 { 3 } else { 14 };
        });
        let lib = self.lib.as_ref().unwrap();
        let writing = &lib.writing;
        let text = writing.editor.read(cx).text();
        let (length, characters) = (length_label(text), text.chars().filter(|c| !c.is_whitespace()).count());
        // A section the assistant wants to write anew, waiting for a yes: what it holds and what it would, in its place.
        let proposal = writing.agent.proposal.as_ref().filter(|proposal| agent && !writing.reading && proposal.section == writing.section_id && lib.write_chat.pending.is_some());
        // An earlier version of the section, looked at in its place.
        let version = writing.agent.versions.shown().filter(|version| agent && proposal.is_none() && version.section_id == writing.section_id);
        let editing = !writing.reading && version.is_none() && proposal.is_none();
        // What is selected can be quoted to the assistant: the line says how.
        let picked = if agent && editing { text_length(writing.editor.read(cx).selected()).0 } else { 0 };
        // What the assistant changed in this section in answer to the last question: each change to go to or take back, in either mode.
        let told = writing.revise.run.as_ref().filter(|run| editing && !tracking && run.section == writing.section_id);
        // The line under it all: what there is to say of the text. The tools are beside what is selected, nowhere else.
        let status = if writing.reading {
            // Over a section beside its translation, what is said is of that section.
            let whole: String = writing.current().map_or(String::new(), |m| m.sections[writing.facing_sections()].iter().map(|s| s.body.as_str()).collect::<Vec<_>>().join("\n"));
            if let Some(said) = self.translate_status().filter(|_| translating) { said }
            else if facing && writing.facing_section() { tf!("这一节 {} · 译文只是对照 · 要改译文、让它跟着原文变，点译文栏头的「保留成译稿」 · 再点语言图标回去写", "This section: {} · The translation is only for reading · To edit it and keep it in step with the manuscript, click Keep as version over it · Click the languages icon again to write", length_label(&whole)) }
            else if facing { tf!("全文 {} · 译文只是对照 · 要改译文、让它跟着原文变，点译文栏头的「保留成译稿」", "Manuscript: {} · The translation is only for reading · To edit it and keep it in step with the manuscript, click Keep as version over it", length_label(&whole)) }
            else { tf!("全文 {} · 选中文字可以批注、复制 · 点一节的名称，回到那一节写", "Manuscript: {} · Select text to comment on or copy it · Click a section name to edit it", length_label(&whole)) }
        } else if proposal.is_some() {
            t("助手提议的改写还没有写进稿件：允许，或不允许").to_string()
        } else if version.is_some() {
            t("这是早先的一版，不能在这里改；恢复它，或回到现在的文字").to_string()
        } else if picked > 0 {
            tf!("{length} · 已选中 {picked} 字 · 点旁边的「引用到对话」带给助手", "{length} · {picked} selected · Click Quote in chat beside it to take it to the assistant")
        } else if subsections > 0 && characters == 0 {
            tf!("下面是它的 {subsections} 个小节，点一个单独写", "Its {subsections} subsections are below: click one to write it alone")
        } else if subsections > 0 {
            tf!("{length} · 已保存 · 下面是它的 {subsections} 个小节，点一个单独写", "{length} · Saved · Its {subsections} subsections are below: click one to write it alone")
        } else if characters == 0 {
            if agent { t("这一节还没有写：让助手写，或自己动笔") } else { t("随写随存") }.to_string()
        } else if agent {
            tf!("{length} · 已保存 · 可以直接在这里改", "{length} · Saved · You can edit here")
        } else {
            tf!("{length} · 已保存", "{length} · Saved")
        };
        // Under the bar everything is as wide as a sheet of the reading width, centred: in a wide window the
        // room is left beside the sheet, not inside its frame, and the boxes under it keep its edges.
        // Beside its translation the sheet is two of them: each half is read at the reading width. With each
        // translation under its paragraph, or 翻译's version alone, it is one.
        let sheet_of = |widths: f32| f32::from(theme::manuscript_width()) * widths + 2. * SHEET_MARGIN + 2. + 32.;
        let sheet = sheet_of(if self.write_facing_halves() { 2. } else { 1. });
        let inner = width.min(sheet);
        // Whether two halves would fit here, whichever is drawn: the menu of where the translation stands says so (write_facing.rs).
        if facing && let Some(lib) = self.lib.as_ref() { lib.writing.facing_room.set(crate::write_facing::halves_fit(width.min(sheet_of(2.)) - 32.)) }
        // 修订模式 says how many changes stand, after what the line says of the text.
        let status = match self.track_status().filter(|_| editing) {
            Some(track) => format!("{status} · {track}"),
            None => status,
        };
        let foot = self.render_write_foot(!agent && editing, status);
        let review = if editing { self.render_track_bar(cx) } else { None };
        let seek = self.render_seek(window, cx);
        let lib = self.lib.as_ref().unwrap();
        let writing = &lib.writing;

        let body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .max_w(px(sheet))
            .mx_auto()
            .children(seek)
            .child(
                div().flex().flex_col().flex_1().min_h_0().px(px(16.)).pb(px(8.)).when(version.is_some() || proposal.is_some(), |d| d.pt(px(12.))).child(if translating { self.render_translating(inner - 32., window, cx) } else if facing { self.render_manuscript_facing(inner - 32., window, cx) } else if writing.reading { self.render_manuscript_reading(window, cx) } else if let Some(proposal) = proposal { self.render_proposal(proposal, inner - 32., cx) } else if let Some(version) = version { self.render_version(version, inner - 32., cx) } else {
                    // A width in pixels: as `w_full().max_w(…)` in the wider sheet the words were measured at the sheet's width and drawn
                    // at the page's, in more lines than were counted, and the scroll stopped short of a long section's last paragraphs.
                    let page = div().relative().w(px((inner - 32.).min(f32::from(theme::manuscript_width())).max(0.))).mx_auto().pl(px(18.)).pr(px(if markers.is_empty() { 18. } else { MARGIN })).py(px(14.)).text_size(text_px(15.)).line_height(theme::body_line(26.)).text_color(Theme::text());
                    // What is under the section, after its own text in the same scroll: the results of 结果, each opened alone with a click.
                    let under = self.render_under_section(window, cx);
                    let writing = &self.lib.as_ref().unwrap().writing;
                    div()
                        .id("write-editor")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&writing.editor_scroll)
                        // No frame of its own: the column's lines already say where the manuscript is. One line under it, where the text scrolls away.
                        .border_b_1()
                        .border_color(Theme::line())
                        .child(div().flex().flex_col().w_full().child(page.child(crate::input::with_selection_toolbar(&writing.editor, if agent { self.render_quote_bar(cx) } else { self.render_assist_bar(cx) })).children(markers).children(signed).children(bars).children(track_bars)).children(under))
                        .into_any_element()
                }),
            )
            // The citation the pointer is on: what it names and rests on, in a card under its line.
            .children(if editing { self.render_citation_hint(cx) } else { None })
            // With the caret in a citation: the paper it names and the passage of that paper its sentence rests on.
            .children(if editing { self.render_source_strip(inner - 32., cx) } else { None })
            .when_some(told, |d, run| d.child(self.render_revise_run(run, cx)))
            .children(review)
            .child(foot);
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            // Over the panel in a narrow page: what the panel leaves of the height.
            .when(stacked, |d| d.min_h_0())
            .child(self.render_manuscript_bar(width, window, cx))
            .child(body)
    }

    /// The key that asks for candidates, as people read it.
    pub(crate) fn find_key(&self) -> String {
        let key = crate::shortcuts::key_of("write-find", &self.settings.shortcuts);
        if key.is_empty() { t("右边的按钮").into() } else { crate::shortcuts::pretty(&key) }
    }

    /// The panel beside the manuscript: what there is to draw on, and the candidates.
    /// `stacked`: under the manuscript instead, as a drawer that is its row of tabs while folded.
    fn render_candidates(&self, width: f32, stacked: bool, window: &Window, cx: &mut Context<Self>) -> Div {
        let lib = self.lib.as_ref().unwrap();
        let writing = &lib.writing;
        let search = &writing.search;
        let name = label(&SECTIONS, writing.kind());
        let found = search.candidates.as_ref().and_then(|result| result.as_ref().ok());
        let sentences: &[Value] = found.and_then(|value| value["sentences"].as_array()).map_or(&[], Vec::as_slice);
        let asked = search.asked.as_ref();
        let heading = match asked {
            None => String::new(),
            Some(asked) if asked.text.is_empty() => t("各篇文献这一部分的开头").into(),
            Some(asked) if asked.literal => tf!("含有「{}」中的词的句子", "Sentences containing words in “{}”", asked.text),
            Some(asked) => {
                let short: String = asked.text.chars().take(36).collect();
                tf!("与「{short}{}」相近的句子", "Sentences similar to “{short}{}”", if short.len() < asked.text.len() { "…" } else { "" })
            }
        };
        let drawn_on = found.map(|value| {
            let (count, papers, without) = (value["sentencesInSection"].as_u64().unwrap_or(0), value["papersWithSection"].as_u64().unwrap_or(0), value["papersWithout"].as_u64().unwrap_or(0));
            tf!("{papers} 篇文献的 {count} 句{}", "{count} sentences from {papers} papers{}", if without > 0 { tf!(" · {without} 篇没有{name}可查", " · {without} papers have no {name} to search") } else { String::new() })
        });
        // Only sentences in the manuscript's language are candidates: when that left some out, the panel says
        // which language it searched in, what it did and what it left out, the commonest language first.
        let language = t(lib.sentences_language());
        let mut elsewhere: Vec<(u64, &str)> = found.and_then(|value| value["otherLanguages"].as_object()).map_or(vec![], |counts| counts.iter().map(|(code, n)| (n.as_u64().unwrap_or(0), label(&wisp_core::structure::LANGUAGES, code))).collect());
        elsewhere.sort_by_key(|&(n, _)| std::cmp::Reverse(n));
        let left_out = elsewhere.iter().map(|&(n, other)| tn!("{other} {n} 句", "{n} in {other}", n, "sentence")).collect::<Vec<_>>().join(if crate::i18n::is_english() { ", " } else { "、" });
        let language_line = (!elsewhere.is_empty()).then(|| {
            if search.groups.is_empty() {
                tf!("稿件语言是{language}，只列出{language}写的句子；另有{left_out}没有列出。", "The manuscript is in {language}, so only sentences written in {language} are listed; {left_out} are left out.")
            } else {
                tf!("稿件语言是{language}：检索词用{language}给出，只列出{language}写的句子；另有{left_out}没有列出。", "The manuscript is in {language}: the search terms are in {language} and only sentences written in {language} are listed; {left_out} are left out.")
            }
        });
        // Most of the part left out is why the list is thin: then the line stands out.
        let left_most = elsewhere.iter().map(|(n, _)| n).sum::<u64>() > found.and_then(|value| value["sentencesInSection"].as_u64()).unwrap_or(0);
        let rows: Vec<AnyElement> = sentences.iter().enumerate().map(|(n, sentence)| self.render_candidate(n, sentence, cx)).collect();
        let narrowed = !search.tag.is_empty() || search.starred;
        // Nothing in the manuscript's language: the empty page says why, and the line is not said again above it.
        let none_in_language = found.is_some_and(|value| value["sentencesInSection"].as_u64() == Some(0)) && language_line.is_some();
        let empty = match &search.candidates {
            Some(Err(error)) => Some(ui::error_line(error).into_any_element()),
            Some(Ok(_)) if rows.is_empty() && none_in_language => Some(ui::empty_state("languages", &tf!("没有{language}写的{name}", "No {name} written in {language}"), language_line.as_deref().unwrap_or_default()).into_any_element()),
            Some(Ok(value)) if rows.is_empty() => Some(
                if value["sentencesInSection"].as_u64() == Some(0) && narrowed {
                    ui::empty_state("search", t("这些文献里没有这一部分的句子"), t("换一个标签，或者回到全部文献。"))
                } else if value["sentencesInSection"].as_u64() == Some(0) {
                    if writing.kind() == "abstract" { ui::empty_state("pen-line", t("还没有摘要可参考"), t("文献库里的文献都没有摘要。通过 DOI 或检索式添加的文献会带上摘要。")) } else { ui::empty_state("pen-line", t("还没有全文可参考"), t("把论文的 PDF 拖进文献库，或者在文献详情里附上 PDF。全文会被分成导言、方法、结果、讨论，这里就有句子可看了。")) }
                } else {
                    ui::empty_state("search", t("没有相近的句子"), t("换几个词试试，或者选中一句再查找。"))
                }
                .into_any_element(),
            ),
            _ => None,
        };
        // A kind is said once; its groups, each searched on its own, are parted by a faint slash.
        let groups: Vec<AnyElement> = wisp_core::retrieval::by_kind(&search.groups)
            .into_iter()
            .map(|(kind, words)| {
                let (mut text, mut faint) = (String::new(), vec![]);
                if !kind.is_empty() {
                    text = format!("{} · ", t(kind));
                    faint.push(0..text.len());
                }
                for (n, group) in words.iter().enumerate() {
                    if n > 0 {
                        faint.push(text.len()..text.len() + 3);
                        text.push_str(" / ");
                    }
                    text.push_str(group);
                }
                let faint = faint.into_iter().map(|range| (range, HighlightStyle { color: Some(Theme::text_tertiary()), ..Default::default() }));
                // One text each: a row of two wrapping texts is measured narrower than it is drawn.
                div().text_size(text_px(11.)).line_height(text_px(16.)).text_color(Theme::text_secondary()).child(StyledText::new(text).with_highlights(faint)).into_any_element()
            })
            .collect();
        let key = self.find_key();
        // What the panel is for, said once on hover rather than over the manuscript every time.
        let about = tf!("写哪一节，这里就列出文献库里的文献怎样开始这一部分。按 {key} 查找与选中的文字（没有选中时是光标所在的一段）相近的句子；用什么语言写都可以，模型会先把它变成几组检索词。句子是用来参考和引用的，不要照抄。", "This panel shows how the library's papers begin the part you are writing. Press {key} to find sentences similar to your selection or current paragraph; any language works, the model turns it into search terms first. Use the sentences as references and cite them; do not copy them verbatim.");
        let find_button = ui::icon_action("write-find", "scan-text", Theme::accent(), tf!("查找与选中的文字相近的句子；没有选中时，找光标所在的一段（{key}）", "Find sentences similar to the selection, or to the paragraph at the caret ({key})")).on_click(self.on(Cmd::WriteFind, cx));
        // How much there was to search: the number in the header, the rest on hover.
        let count = found.map(|value| value["sentencesInSection"].as_u64().unwrap_or(0));
        let drawn_on = count.zip(drawn_on).map(|(count, text)| div().id("write-drawn-on").flex_none().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(tf!("{count} 句", "{count} sentences")).tooltip(move |_, cx| cx.new(|_| crate::write_assist::Tip(text.clone())).into()));

        let side = div().relative().flex().flex_col().flex_none().w(px(width)).border_color(Theme::line()).bg(Theme::bg_sunken());
        let side = if stacked {
            let side = side.border_t_1().child(self.render_side_switch(Some(writing.side_open), cx));
            if !writing.side_open { return side }
            side.h(relative(DRAWER_SHARE))
        } else {
            side.h_full().border_l_1().child(ui::strip_cap(Theme::bg_sunken())).child(self.render_side_switch(None, cx))
        };
        // What an action on the text came to stands over any page of the panel.
        if writing.side != Side::Candidates {
            let card = self.render_assist_card(width, window, cx);
            let side = side.when(card.is_some(), |d| d.child(div().flex_none().h(px(10.)))).children(card);
            return match writing.side {
                Side::Comments => side.child(self.render_comments(width, window, cx)),
                Side::Glossary => side.child(self.render_glossary(width, window, cx)),
                _ => side.child(self.render_references(width, window, cx)),
            };
        }
        side
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap(px(8.))
                    .px(px(14.))
                    .pt(px(12.))
                    .pb(px(10.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(div().flex_none().text_size(text_px(14.)).font_weight(FontWeight::SEMIBOLD).child(tf!("候选句 · {name}", "Candidates · {name}")))
                            .child(ui::hint("write-about", about))
                            .when(search.searching, |d| d.child(ui::spinner("write-searching", 13., Theme::accent())))
                            .child(div().flex_1())
                            .children(drawn_on),
                    )
                    .child(div().flex().items_center().gap(px(4.)).child(div().flex_1().min_w_0().child(ui::field(&writing.find, window, cx))).child(find_button))
                    .when(!groups.is_empty(), |d| {
                        d.child(
                            div()
                                .flex()
                                .items_start()
                                .gap(px(6.))
                                .child(div().id("write-groups-about").flex_none().pt(px(2.)).child(ui::icon("sparkle", 12., Theme::accent())).tooltip(|_, cx| cx.new(|_| crate::write_assist::Tip(t("模型给出的检索词，各组分别查找后合并").into())).into()))
                                // A width in pixels: a column that shares the row is measured narrower than it is drawn, and leaves a gap under the words.
                                .child(div().flex_none().w(px(width - 28. - 18.)).flex().flex_col().gap(px(3.)).children(groups)),
                        )
                    })
                    .when_some(language_line.filter(|_| !none_in_language), |d, line| d.child(div().text_size(text_px(11.)).line_height(text_px(16.)).text_color(if left_most { Theme::warning() } else { Theme::text_tertiary() }).child(line)))
                    .when(!search.note.is_empty(), |d| d.child(div().text_size(text_px(11.)).text_color(Theme::warning()).child(search.note.clone())))
                    .child(self.render_narrowing(cx))
                    .child(self.render_groundwork(width, cx)),
            )
            .children(self.render_assist_card(width, window, cx))
            .when(!heading.is_empty(), |d| d.child(div().flex_none().px(px(14.)).pb(px(6.)).text_size(text_px(11.)).text_color(Theme::text_tertiary()).truncate().child(heading)))
            .child(match empty {
                Some(empty) => div().flex().flex_col().flex_1().min_h_0().px(px(14.)).child(empty).into_any_element(),
                None => div().id("write-candidates").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().track_scroll(&writing.scroll).px(px(10.)).pb(px(12.)).gap(px(6.)).children(rows).into_any_element(),
            })
    }

    /// Which papers the candidates come from: all, the starred, or those with a tag.
    fn render_narrowing(&self, cx: &mut Context<Self>) -> Div {
        let lib = self.lib.as_ref().unwrap();
        let search = &lib.writing.search;
        let tags = wisp_core::filter::tag_counts(&lib.papers);
        let starred = lib.papers.iter().any(|paper| paper.starred);
        if tags.is_empty() && !starred && !search.starred { return div() }
        // One button saying which papers the candidates come from; the choices are its menu.
        let mut shown: Vec<String> = vec![];
        if search.starred { shown.push(t("★ 星标").into()) }
        if !search.tag.is_empty() { shown.push(search.tag.clone()) }
        let narrowed = !shown.is_empty();
        let name = if narrowed { shown.join(" · ") } else { t("全部文献").to_string() };
        div().flex().items_center().child(
            ui::ghost_button("write-only", Some("sliders"), Some(name.into()))
                .h(text_px(24.))
                .px(px(7.))
                .max_w_full()
                .text_size(text_px(12.))
                .when(narrowed, |d| d.bg(Theme::accent_soft()).text_color(Theme::accent()))
                .child(ui::icon("chevron-down", 12., Theme::text_tertiary()))
                .on_click(self.on_menu(MenuKind::WriteNarrow, cx)),
        )
    }

    /// The menu of that button: all papers, the starred ones, the commonest tags.
    pub(crate) fn narrowing_menu(&self) -> Vec<MenuItem> {
        let Some(lib) = &self.lib else { return vec![] };
        let search = &lib.writing.search;
        let mut items = vec![MenuItem { label: t("全部文献").into(), checked: search.tag.is_empty() && !search.starred, note: None, cmd: Cmd::WriteOnly(String::new(), false) }];
        if search.starred || lib.papers.iter().any(|paper| paper.starred) { items.push(MenuItem { label: t("★ 星标").into(), checked: search.starred, note: None, cmd: Cmd::WriteOnly(search.tag.clone(), !search.starred) }) }
        for (tag, count) in wisp_core::filter::tag_counts(&lib.papers).into_iter().take(NARROWING_TAGS) {
            let on = search.tag == tag;
            items.push(MenuItem { label: tag.clone().into(), checked: on, note: Some(count.to_string().into()), cmd: Cmd::WriteOnly(if on { String::new() } else { tag }, search.starred) });
        }
        items
    }

    /// One candidate: the sentence, where it is from, and what can be done with it.
    fn render_candidate(&self, n: usize, sentence: &Value, cx: &mut Context<Self>) -> AnyElement {
        let field = |key: &str| sentence[key].as_str().unwrap_or("").to_string();
        let (paper, text, cite) = (field("paperId"), field("text"), field("cite"));
        let (before, after) = (field("before"), field("after"));
        let page = sentence["page"].as_u64().map(|page| page as usize);
        // The part of its paper the sentence is from: the part the candidates were asked of.
        let part = self.lib.as_ref().and_then(|lib| lib.writing.search.candidates.as_ref()?.as_ref().ok()?["section"].as_str().map(str::to_string)).unwrap_or_default();
        // Known by what it shows: the list is sorted anew with every search.
        let card = format!("{paper}-{}", sentence["position"].as_u64().unwrap_or(0));
        let id = |part: &str| SharedString::from(format!("write-{part}-{card}-{n}"));
        let unfolded = self.lib.as_ref().is_some_and(|lib| lib.writing.search.unfolded.contains(&card));
        // Who, which page and under what heading: the journal's name is cut short in a panel this wide.
        let mut about = vec![cite.clone(), page.map(|page| tf!("第 {page} 页", "Page {page}")).unwrap_or_default(), field("heading")];
        about.retain(|part| !part.is_empty());
        let small = |id: SharedString, name: &'static str| ui::ghost_button(id, None, Some(name.into())).h(text_px(22.)).px(px(6.)).text_size(text_px(12.));
        // 引用 stays in view; the others come up when the card is under the pointer.
        let group = id("group");
        let around = |text: String| div().text_size(text_px(12.)).line_height(text_px(19.)).text_color(Theme::text_tertiary()).child(text);
        let card_view = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(6.))
            .px(px(12.))
            .py(px(10.))
            .rounded(px(10.))
            .border_1()
            .border_color(Theme::line())
            .bg(Theme::bg_body())
            .relative()
            .group(group.clone())
            .when(unfolded && !before.is_empty(), |d| d.child(around(before.clone())))
            .child(div().text_size(text_px(13.)).line_height(text_px(21.)).text_color(Theme::text()).child(text.clone()))
            .when(unfolded && !after.is_empty(), |d| d.child(around(after.clone())))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(div().flex_1().min_w_0().truncate().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(about.join(" · ")))
                    .child(small(id("cite"), t("引用")).text_color(Theme::accent()).on_click(self.on(Cmd::WriteCiteFrom(paper.clone(), wisp_core::passage::Candidate { text: text.clone(), part, page: page.unwrap_or(0) }), cx))),
            )
            // Over the end of that line while the card is under the pointer, so it takes no width otherwise.
            .child(
                div()
                    .absolute()
                    .right(px(52.))
                    .bottom(px(9.))
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .pl(px(6.))
                    .rounded(px(6.))
                    .bg(Theme::bg_body())
                    .opacity(0.)
                    .group_hover(group.clone(), |s| s.opacity(1.))
                    .when(!before.is_empty() || !after.is_empty(), |d| d.child(small(id("around"), if unfolded { t("收起") } else { t("上下文") }).on_click(self.on(Cmd::WriteUnfold(card.clone()), cx))))
                    .child(small(id("copy"), t("复制")).on_click(self.on(Cmd::CopyText(text.clone()), cx)))
                    // With a page, the sentence is shown where it stands in the PDF; an abstract's opens the record.
                    .child(small(id("source"), if page.is_some() { t("原文") } else { t("文献") }).on_click(self.on(Cmd::GotoSource(paper.clone(), page, if page.is_some() { text } else { String::new() }), cx))),
            );
        ui::fade_in(id("card"), card_view).into_any_element()
    }

    /// What the candidates are drawn from: how many full texts there are,
    /// how they were sorted into parts, and the model's part in it.
    fn render_groundwork(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let lib = self.lib.as_ref().unwrap();
        let writing = &lib.writing;
        let sorting = &writing.sorting;
        let count = |method: &str| writing.structures.values().filter(|info| info.method == method).count();
        let (by_model, by_rule, unread) = (count("model"), count("rules"), count("none"));
        // The texts with paragraphs no heading names the part of: a model may sort those better.
        let open = writing.structures.values().filter(|info| info.worth_asking()).count();
        // Files longer than one run of reading reads: the rest of their pages are still to be read.
        let in_part = writing.structures.values().filter(|info| info.read_in_part()).count();
        let reading_now = lib.extracting.len();
        let mut facts = vec![tf!("全文 {} 篇", "{} full texts", writing.structures.len() + reading_now)];
        if by_rule > 0 { facts.push(tf!("按标题分节 {by_rule}", "{by_rule} split by headings")) }
        if by_model > 0 { facts.push(tf!("模型协助 {by_model}", "{by_model} assisted by model")) }
        if open > 0 { facts.push(tf!("{open} 篇有段落没有标题可依", "{open} papers have paragraphs without headings")) }
        if unread > 0 { facts.push(tf!("读不出文字 {unread}", "{unread} without readable text")) }
        if in_part > 0 { facts.push(tf!("{in_part} 篇的页面只读了一部分", "{in_part} papers partially read")) }
        // Which languages the texts are in, once there is more than one.
        let mut languages: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
        for info in writing.structures.values().filter(|info| info.method != "none") {
            *languages.entry(info.language.as_str()).or_default() += 1;
        }
        if languages.len() > 1 {
            let mut shown: Vec<(&str, usize)> = languages.into_iter().collect();
            shown.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
            facts.push(shown.iter().map(|(code, n)| format!("{}{n}", wisp_core::structure::LANGUAGES.iter().find(|(key, _)| key == code).map_or(t("语言不明"), |(_, name)| t(name)))).collect::<Vec<_>>().join(" "));
        }
        let unread = unread + in_part;
        if reading_now > 0 { facts.push(tf!("正在读取 {reading_now}", "Reading {reading_now}")) }
        let configured = !self.settings.profile_for_or_default(Task::Structure).key().is_empty();
        // What would read the pages of a file without text: the engine of 文字识别, when one can be asked.
        let reader = wisp_core::ocr::ready(&self.settings, "").ok();
        let button = |id: &'static str, text: String| ui::secondary_button(id, text).h(text_px(24.)).px(px(8.)).text_size(text_px(12.));
        // A model's run, as an icon with how many papers it would read; what it does is said on hover.
        let sparkle = |id: &'static str, icon: &'static str, n: usize, tip: String| {
            ui::ghost_button(id, None, Some(n.to_string().into())).h(text_px(24.)).px(px(6.)).gap(px(4.)).text_size(text_px(12.)).text_color(Theme::accent()).flex_row_reverse().child(ui::icon(icon, 13., Theme::accent())).tooltip(move |_, cx| cx.new(|_| crate::write_assist::Tip(tip.clone())).into())
        };
        let running = sorting.running();
        let titles: Vec<String> = sorting.working.iter().filter_map(|id| lib.files.iter().find(|f| f.id == *id)).filter_map(|file| lib.paper(&file.paper_id)).map(|paper| paper.title.clone()).collect();
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(6.))
                    // The first fact in words, the others on hover: they are bookkeeping, not what is written by.
                    .child(div().flex_none().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(facts[0].clone()))
                    .when(facts.len() > 1, |d| d.child(ui::hint("write-groundwork-about", facts.join(" · "))))
                    .child(div().flex_1())
                    .when(!running && !configured && open > 0, |d| d.child(ui::icon_action("write-settings", "settings-gear", Theme::text_secondary(), t("配置模型后，可以让模型为没有标题的全文分节、读出没有文字的页面")).on_click(self.on(Cmd::OpenSettings(SettingsPage::Ai), cx))))
                    .when(!running && reader.is_none() && unread > 0 && (configured || open == 0), |d| d.child(ui::icon_action("write-ocr-settings", "settings-gear", Theme::text_secondary(), t("在「设置 › AI › 任务 › 文字识别」选好引擎后，可以读出没有文字的页面")).on_click(self.on(Cmd::AiTab(crate::settings::AiTab::Tasks), cx))))
                    .when(!running && configured && open > 0, |d| d.child(sparkle("write-sort", "sparkle", open, tf!("让模型判断 {open} 篇有段落没有标题可依的全文", "Ask the model to sort {open} papers whose paragraphs have no heading")).on_click(self.on(Cmd::WriteRun(false), cx))))
                    .when_some(reader.filter(|_| !running && unread > 0), |d, reader| d.child(sparkle("write-read", "scan-text", unread, tf!("识别页面文字：{unread} 篇读不出文字或只读了一部分，用{}来读", "Recognise page text: {unread} papers without readable text, read with {}", t(reader.engine.name))).on_click(self.on(Cmd::WriteRun(true), cx))))
                    .when(running, |d| d.child(button("write-stop", t("停止").into()).on_click(self.on(Cmd::WriteStop, cx)))),
            )
            .when(sorting.total > 0 && (running || sorting.done > 0), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .p(px(10.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(Theme::line())
                        .bg(Theme::bg_body())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .text_size(text_px(12.))
                                .child(div().flex_none().font_weight(FontWeight::MEDIUM).child(match (running, sorting.reading) {
                                    (true, true) => t("正在识别页面文字"),
                                    (true, false) => t("模型正在分节"),
                                    (false, true) => t("页面读完了"),
                                    (false, false) => t("分节完成"),
                                }))
                                .child(div().flex_none().text_color(Theme::text_secondary()).child(format!("{} / {}", sorting.done, sorting.total)))
                                .when(sorting.failed > 0, |d| d.child(ui::chip(tf!("没成 {}", "{} failed", sorting.failed), Theme::danger(), Theme::danger_soft())))
                                .child(div().flex_1().min_w_0().truncate().text_right().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(sorting.model.clone())),
                        )
                        .child(crate::screen::progress_bar(sorting.done, sorting.total))
                        // A file longer than one run reads: how far it got, and that the next run goes on from there.
                        .when(!sorting.cut.is_empty(), |d| {
                            let first = &sorting.cut[0];
                            let more = if sorting.cut.len() > 1 { tf!("等 {} 篇", "{} papers waiting", sorting.cut.len()) } else { String::new() };
                            d.child(div().text_size(text_px(11.)).text_color(Theme::text_secondary()).child(tf!("「{}」{more}页数较多，这次只读了 {} / {} 页；再点「识别页面文字」从第 {} 页接着读。", "“{}”{more} has many pages; {} / {} were read. Click “Recognise page text” again to continue from page {}.", first.0, first.1, first.2, first.1 + 1)))
                        })
                        // Pages an engine stopped in the middle of: their text is there, and not all of it.
                        .when(!sorting.short.is_empty(), |d| {
                            let (title, pages) = &sorting.short[0];
                            let listed = pages.iter().take(8).map(usize::to_string).collect::<Vec<_>>().join(", ");
                            let more = if sorting.short.len() > 1 { tf!("等 {} 篇", "and {} more", sorting.short.len()) } else { String::new() };
                            d.child(div().text_size(text_px(11.)).text_color(Theme::text_secondary()).child(tf!("「{title}」{more}有页面内容太多，没有读完，文字不全：第 {listed} 页。", "“{title}” {more} has pages too full to be read to the end; their text is incomplete: page {listed}.")))
                        })
                        .children(titles.iter().enumerate().map(|(n, title)| {
                            let line = div().flex().items_center().gap(px(6.)).text_size(text_px(11.)).text_color(Theme::text_secondary()).child(ui::spinner(("write-working", n), 11., Theme::accent())).child(div().flex_1().min_w_0().truncate().child(title.clone()));
                            ui::fade_in(SharedString::from(format!("write-working-{title}")), line)
                        })),
                )
            })
            // A width in pixels: wrapping words that share the column are measured narrower than they are drawn, and leave a gap under the box.
            .when(!sorting.error.is_empty(), |d| d.child(ui::error_line(&sorting.error).flex_none().w(px(width - 28.))))
    }
}

#[cfg(test)]
mod tests {
    use super::text_length;

    #[test]
    fn length_as_a_writer_counts_it() {
        assert_eq!(text_length("Roots adapt to soil."), (4, false));
        // Each Chinese letter is one, a Latin word among them one more.
        assert_eq!(text_length("单细胞 RNA-seq 技术"), (6, true));
        assert_eq!(text_length("  "), (0, false));
        // A picture counts for its caption, not for where its file is.
        assert_eq!(text_length("Roots adapt.\n\n![Figure 1. Root length.](figures/G-1795403933728-955eed00.png)\n\n![](figures/G-2.png)"), (6, false));
    }
}
