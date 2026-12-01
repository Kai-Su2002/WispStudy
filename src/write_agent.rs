//! 助手写: 写作's other mode (`wisp_core::compose`). The outline stays at
//! the left; in the middle the person talks with the assistant, and at the
//! right stands the manuscript, which the assistant writes with its tools
//! (`edit_section`, `write_section`, `set_outline`) while the person reads, corrects by hand
//! and goes back to an earlier version when a change was for the worse.
//! The conversation is `Library::write_chat`, the third of a library's
//! conversations (`Talk::Write`), kept in the history under the manuscript
//! it writes. After a tool wrote, the window reads the manuscripts again
//! (`manuscripts_synced`): the editor takes each change as a step of its
//! own Undo, the section changed is shown, and what changed is lit the way
//! `revise.rs` lights it (`Revising::show`), each change to be gone to or taken back.

use crate::app::{Cmd, Edge, Side, Talk, Workspace};
use crate::i18n::t;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::collections::HashMap;
use std::ops::Range;
use wisp_core::compose;
use wisp_core::follow::Part;
use wisp_core::manuscript::{self, Snapshot};
use wisp_core::quoting::Passage;

/// The least the manuscript and the conversation are given of the page's width, and the share the manuscript comes with.
const MANUSCRIPT_MIN: f32 = 340.;
const CHAT_MIN: f32 = 440.;
const MANUSCRIPT_SHARE: f32 = 0.52;
/// A page narrower than this has no room for the two side by side: the manuscript stands over the conversation.
const STACK_UNDER: f32 = 640.;
/// How much of such a page's height the manuscript takes.
const STACKED_SHARE: f32 = 0.46;

/// What the mode keeps beside the manuscript.
#[derive(Default)]
pub struct Agent {
    /// The manuscript the conversation is about: its conversations are kept under it.
    pub about: String,
    /// What the sections read before the assistant changed them in answer to the question in hand, by section.
    pub changed: HashMap<String, String>,
    /// That question, as the changes are said to answer it.
    pub asked: String,
    pub versions: Versions,
    /// A section the assistant wants to write anew and that would lose most of its words, while its conversation waits
    /// for a yes: shown in the section's place, what it would hold and what it holds (`render_proposal`).
    pub proposal: Option<compose::Proposed>,
    /// What 复制 last took from the manuscript read through: the words as they read, which is what was copied, and
    /// the passage they are (as the section writes them). Pasted into the conversation, they are that passage.
    pub copied: Option<(String, Passage)>,
}

/// The earlier versions of the section on show, to be looked at in its place.
#[derive(Default)]
pub struct Versions {
    /// Oldest first; the text as it is now comes after the last.
    pub kept: Vec<Snapshot>,
    /// The one on show; none is the text as it is.
    pub at: Option<usize>,
}

impl Versions {
    pub fn shown(&self) -> Option<&Snapshot> {
        self.at.and_then(|at| self.kept.get(at))
    }
}

/// Where words selected at the right of the conversation that writes stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The section being written, in its editor.
    Editor,
    /// The manuscript read through (预览), or the primary beside its translation.
    Read,
    /// The translation of the paragraph open in a version.
    Version,
}

/// A paste shorter than this is words for the sentence being typed (a term, a name), not a passage to quote.
const PASSAGE_LEAST: usize = 12;

/// What the mode can be told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Do {
    /// The assistant writes (true), or the person does.
    Mode(bool),
    /// The version before the one on show (false), or the one after.
    Step(bool),
    /// The text as it is now.
    Now,
    /// Put the version on show back into the section.
    Restore,
    /// 引用到对话: what is selected there goes with the next question, as a passage over the box.
    Quote(Source),
    /// A passage a paste was made into is words in the box after all: its text.
    PasteAsText(String),
}

impl Workspace {
    pub(crate) fn run_agent(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Do::Mode(on) => {
                if self.settings.agent_writing == on { return }
                self.settings.agent_writing = on;
                self.save_settings(cx);
                self.agent_attend(cx);
                self.agent_versions(cx);
                let Some(lib) = self.lib.as_mut() else { return };
                lib.writing.agent.versions.at = None;
                if on { lib.write_chat.input.read(cx).focus(window) } else { lib.writing.editor.read(cx).focus(window) }
            }
            Do::Step(later) => {
                // The versions as they are kept now: one may have been taken since they were last read.
                let at = self.lib.as_ref().and_then(|lib| lib.writing.agent.versions.at);
                self.agent_versions(cx);
                let Some(lib) = self.lib.as_mut() else { return };
                let versions = &mut lib.writing.agent.versions;
                versions.at = match (at, later) {
                    (None, false) => versions.kept.len().checked_sub(1),
                    (None, true) => None,
                    (Some(at), false) => (!versions.kept.is_empty()).then_some(at.saturating_sub(1).min(versions.kept.len().saturating_sub(1))),
                    (Some(at), true) => Some(at + 1).filter(|next| *next < versions.kept.len()),
                };
            }
            Do::Now => {
                if let Some(lib) = self.lib.as_mut() { lib.writing.agent.versions.at = None }
            }
            Do::Restore => {
                let Some(lib) = self.lib.as_mut() else { return };
                let Some(version) = lib.writing.agent.versions.shown().cloned() else { return };
                match lib.store.restore_snapshot(version.id) {
                    Ok(_) => {
                        // The marks were of the text given up.
                        lib.writing.agent.changed.remove(&version.section_id);
                        self.write_reload(Some(version.section_id), cx);
                        self.say(t("已恢复这一版。恢复前的文字也留了一个版本，可以再换回去。"), cx);
                    }
                    Err(err) => self.fail(format!("{err:#}"), cx),
                }
            }
            Do::Quote(source) => self.agent_quote(source, window, cx),
            Do::PasteAsText(text) => {
                let Some(lib) = self.lib.as_mut() else { return };
                lib.write_chat.passages.retain(|passage| passage.text != text);
                lib.write_chat.input.update(cx, |input, cx| input.paste_text(&text, cx));
                lib.write_chat.input.read(cx).focus(window);
                self.toast = None;
            }
        }
        cx.notify();
    }

    /// The conversation that writes is about the manuscript on show: one about another manuscript is put away
    /// (it is in that manuscript's history) and this manuscript's last one is taken up again.
    pub(crate) fn agent_attend(&mut self, cx: &mut Context<Self>) {
        let Some(manuscript) = self.lib.as_ref().map(|lib| lib.writing.manuscript.clone()).filter(|id| !id.is_empty()) else { return };
        if self.lib.as_ref().is_some_and(|lib| lib.writing.agent.about == manuscript) { return }
        // An answer still being given was about the manuscript left: it is kept as far as it got.
        self.stop_chat(Talk::Write, cx);
        let Some(lib) = self.lib.as_mut() else { return };
        lib.writing.agent = Agent { about: manuscript.clone(), ..Default::default() };
        match lib.store.list_conversations(&manuscript).ok().and_then(|list| list.into_iter().next()) {
            Some(last) => self.open_chat(Talk::Write, &last.id, cx),
            None => lib.write_chat.reset(cx),
        }
    }

    /// Read the versions kept of the section on show; the text as it is now is on show again.
    pub(crate) fn agent_versions(&mut self, cx: &App) {
        let Some(lib) = self.lib.as_mut() else { return };
        let section = lib.writing.section_id.clone();
        let mut kept = lib.store.snapshots(&section).unwrap_or_default();
        kept.reverse();
        // The newest that says what the section says now is no version to go back to.
        let text = lib.writing.editor.read(cx).text().trim_end().to_string();
        if kept.last().is_some_and(|last| last.body.trim_end() == text) { kept.pop(); }
        lib.writing.agent.versions = Versions { kept, at: None };
    }

    /// A question is on its way to the assistant that writes: what the last one changed has been seen.
    pub(crate) fn agent_asked(&mut self, question: &str) {
        let Some(lib) = self.lib.as_mut() else { return };
        lib.writing.agent.changed.clear();
        // So has what it changed in the versions.
        lib.writing.translate.assisted.clear();
        // The person's own words: a passage that went with them is what they are about, not what was asked.
        lib.writing.agent.asked = wisp_core::quoting::words(question).split_whitespace().collect::<Vec<_>>().join(" ");
        lib.writing.agent.versions.at = None;
        lib.writing.revise.leave();
    }

    /// The section's own text is what stands at the right: not the manuscript read through, an earlier version of
    /// the section, or a rewriting of it that waits for a yes (`render_manuscript_column` draws those in its place).
    pub(crate) fn agent_editing(&self) -> bool {
        let Some(lib) = self.lib.as_ref() else { return false };
        let writing = &lib.writing;
        let proposed = writing.agent.proposal.as_ref().is_some_and(|proposal| proposal.section == writing.section_id && lib.write_chat.pending.is_some());
        let earlier = writing.agent.versions.shown().is_some_and(|version| version.section_id == writing.section_id);
        !writing.reading && !proposed && !earlier
    }

    /// The paragraph whose translation the person has open in the version on show beside the manuscript the
    /// conversation is about: its section, its number there as `facing::read` counts (0 is the section's name),
    /// and the version's language.
    fn agent_translation(&self) -> Option<(String, usize, String)> {
        let lib = self.lib.as_ref()?;
        let about = &lib.writing.agent.about;
        let language = self.translate_shown().filter(|(id, _)| id == about).map(|(_, language)| language)?;
        let translate = &lib.writing.translate;
        let editing = translate.editing.as_ref().filter(|editing| editing.manuscript == *about && editing.language == language)?;
        let units = &translate.kept.get(&(editing.manuscript.clone(), editing.language.clone()))?.units;
        let unit = units.get(editing.unit).filter(|unit| unit.sent == editing.sent && unit.part != Part::Title)?;
        let paragraph = if unit.part == Part::Name { 0 } else { units[..=editing.unit].iter().filter(|other| other.section == unit.section && other.part == Part::Text).count() };
        Some((unit.section.clone(), paragraph, language))
    }

    /// The conversation that writes is about the manuscript on show: only then is what stands at the right its to quote.
    pub(crate) fn agent_beside(&self) -> bool {
        self.settings.agent_writing && self.lib.as_ref().is_some_and(|lib| !lib.writing.manuscript.is_empty() && lib.writing.agent.about == lib.writing.manuscript)
    }

    /// What is selected at the right of that conversation, as a passage that can be quoted in it: in the section
    /// being written, in the manuscript read through (预览, or beside its translation), or in the translation open
    /// for editing. Nothing is taken from a selection unasked: the person quotes it (`agent_quote`).
    pub(crate) fn agent_selected(&self, source: Source, cx: &App) -> Option<Passage> {
        let lib = self.lib.as_ref().filter(|_| self.agent_beside())?;
        let writing = &lib.writing;
        let manuscript = writing.current()?;
        let name = |section: &str| manuscript.section(section).map_or(String::new(), |s| s.name.clone());
        let from = |section: &str| tf!("选自稿件「{}」", "From “{}” of the manuscript", name(section));
        let (from, text) = match source {
            Source::Editor if self.agent_editing() => (from(&writing.section_id), writing.editor.read(cx).selected().to_string()),
            Source::Editor => return None,
            Source::Read => {
                writing.read.pick.as_ref().filter(|pick| writing.reading && pick.selects())?;
                // As the section writes them, so that a change is made to these very words; as they read where that cannot be told.
                let written = self.read_written().and_then(|(section, range)| Some((from(&section), manuscript.section(&section)?.body.get(range)?.to_string())));
                written.or_else(|| Some((from(&writing.read.pick.as_ref()?.section), self.read_picked_text()?)))?
            }
            Source::Version => {
                let (section, paragraph, language) = self.agent_translation()?;
                (self.agent_version_from(&language, &name(&section), paragraph), writing.translate.editor.read(cx).selected().to_string())
            }
        };
        (!text.trim().is_empty()).then(|| Passage { from, text: text.trim().to_string() })
    }

    /// Where a passage of a version is from, as the person and the model are told.
    fn agent_version_from(&self, language: &str, section: &str, paragraph: usize) -> String {
        let language = t(&wisp_core::ai::language_name(language)).to_string();
        if paragraph == 0 { tf!("选自{}译稿「{}」的节名", "From the {} version, the name of “{}”", language, section) } else { tf!("选自{}译稿「{}」第 {} 段", "From the {} version, “{}”, paragraph {}", language, section, paragraph) }
    }

    /// 引用到对话: what is selected there stands over the box as a passage, to go with the next question, and the
    /// keyboard goes to the box. The same passage is not held twice.
    fn agent_quote(&mut self, source: Source, window: &mut Window, cx: &mut Context<Self>) {
        let Some(passage) = self.agent_selected(source, cx) else { return };
        let Some(lib) = self.lib.as_mut() else { return };
        // The stretch of the manuscript read through was selected to be quoted: its tools go with it.
        if source == Source::Read { lib.writing.read.unpick(); }
        if !lib.write_chat.passages.contains(&passage) { lib.write_chat.passages.push(passage) }
        lib.write_chat.input.read(cx).focus(window);
    }

    /// Text pasted into the box of that conversation: when it is words of the manuscript (a sentence or more, not a
    /// term for the sentence being typed), it becomes a passage over the box that says where it stands, and true is
    /// returned; the toast puts it into the box as words after all. Found by what 复制 last took from the manuscript
    /// read through (which reads otherwise than it is written), then word for word in the sections, then in the
    /// translations of the versions the window has read.
    pub(crate) fn agent_pasted(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        let pasted = text.trim();
        if !self.agent_beside() || pasted.chars().filter(|c| !c.is_whitespace()).count() < PASSAGE_LEAST { return false }
        let Some(lib) = self.lib.as_ref() else { return false };
        let writing = &lib.writing;
        let Some(manuscript) = writing.current() else { return false };
        // Line ends as the clipboard of another system writes them are the same words.
        let same = |a: &str, b: &str| a.replace("\r\n", "\n").trim() == b.replace("\r\n", "\n").trim();
        let pasted = pasted.replace("\r\n", "\n");
        let copied = writing.agent.copied.as_ref().filter(|(read, _)| same(read, &pasted)).map(|(_, passage)| passage.clone());
        let written = || manuscript.sections.iter().find(|section| section.body.contains(&pasted)).map(|section| Passage { from: tf!("选自稿件「{}」", "From “{}” of the manuscript", section.name), text: pasted.clone() });
        let translated = || {
            writing.translate.kept.iter().filter(|((id, _), _)| *id == manuscript.id).find_map(|((_, language), version)| {
                let at = (0..version.units.len()).find(|&at| version.units[at].part != Part::Title && version.kept_at(at).is_some_and(|kept| kept.text.contains(&pasted)))?;
                let unit = &version.units[at];
                let paragraph = if unit.part == Part::Name { 0 } else { version.units[..=at].iter().filter(|other| other.section == unit.section && other.part == Part::Text).count() };
                Some(Passage { from: self.agent_version_from(language, manuscript.section(&unit.section).map_or("", |s| s.name.as_str()), paragraph), text: pasted.clone() })
            })
        };
        let Some(passage) = copied.or_else(written).or_else(translated) else { return false };
        let (from, text) = (passage.from.clone(), passage.text.clone());
        let Some(lib) = self.lib.as_mut() else { return false };
        if !lib.write_chat.passages.contains(&passage) { lib.write_chat.passages.push(passage) }
        self.say_with(tf!("粘贴的是稿件里的文字，已作为引文放在输入框上方（{from}）", "The pasted words are the manuscript's: quoted over the box ({from})"), t("贴成文字"), Cmd::Agent(Do::PasteAsText(text)), cx);
        true
    }

    /// What a question of that conversation tells the model about the manuscript (`compose::note`); `quoted` when
    /// the question begins with passages of it.
    pub(crate) fn agent_note(&self, quoted: bool) -> Option<String> {
        let lib = self.lib.as_ref()?;
        let writing = &lib.writing;
        let manuscript = writing.manuscripts.iter().find(|m| m.id == writing.agent.about)?;
        // What is on show is said only of the manuscript the conversation is about.
        let on_show = writing.manuscript == manuscript.id;
        let here = on_show && !writing.reading;
        // The versions it keeps of itself, the one on show beside it and the paragraph whose translation is open there.
        let languages = lib.store.version_languages().ok().and_then(|mut all| all.remove(&manuscript.id)).unwrap_or_default();
        let facing = self.translate_shown().filter(|(id, _)| *id == manuscript.id).map(|(_, language)| language).unwrap_or_default();
        let open = self.agent_translation();
        let beside = compose::Beside { languages: &languages, showing: &facing, editing: open.as_ref().map(|(section, paragraph, _)| (section.as_str(), *paragraph)) };
        // Read beside its translation over a section, that section is the one on show.
        let showing = if here || (on_show && !facing.is_empty() && writing.facing_section()) { writing.section_id.as_str() } else { "" };
        Some(compose::note(&compose::Asked { manuscript, showing, quoted, beside: Some(beside) }))
    }

    /// The tool beside what is selected in the section's text in this mode: one, 引用到对话 (the others are said to the assistant).
    pub(crate) fn render_quote_bar(&self, cx: &mut Context<Self>) -> Div {
        div().flex().flex_none().p(px(4.)).text_color(Theme::text()).child(
            ui::ghost_button("agent-quote", Some("quote"), Some(t("引用到对话").into())).h(text_px(26.)).text_size(text_px(12.)).text_color(Theme::accent()).tooltip(ui::tip(t("把选中的文字放到输入框上方，随下一句话带给助手"))).on_click(self.on(Cmd::Agent(Do::Quote(Source::Editor)), cx)),
        )
    }

    /// A tool wrote a manuscript: the window reads them again. The editor of the section on show takes each
    /// change as a step of its own Undo; when the changes are elsewhere, the section last changed is shown
    /// (in the assistant's mode); and what changed is lit.
    pub(crate) fn manuscripts_synced(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let now = match lib.store.manuscripts() {
            Ok(list) => list,
            Err(err) => return self.fail(format!("{err:#}"), cx),
        };
        if now == lib.writing.manuscripts { return }
        // Sections a round put another's words into while the tool ran (records from other devices the window has
        // not read yet): what changed there is not all the assistant's, so none of it is lit or said as its.
        let elsewhere = lib.store.others_since(lib.writing.others_seen).unwrap_or_default();
        if let Ok(mark) = lib.store.others_mark() { lib.writing.others_seen = mark }
        let before = std::mem::replace(&mut lib.writing.manuscripts, now);
        // A manuscript begun on the home page is listed under its title, the one the assistant gave it too.
        let titled = lib.writing.current().filter(|now| before.iter().find(|was| was.id == now.id).is_some_and(|was| was.title != now.title)).map(|now| now.title.clone());
        if let Some(title) = titled { self.writing_named(&title, cx) }
        let Some(lib) = self.lib.as_mut() else { return };
        let writing = &mut lib.writing;
        let Some(current) = writing.manuscripts.iter().find(|m| m.id == writing.manuscript) else {
            // The manuscript on show is no longer listed: nothing of this window's to bring along.
            return;
        };
        let was = before.iter().find(|m| m.id == current.id);
        let reshaped = was.is_none_or(|was| was.sections.iter().map(|s| (&s.id, &s.name, &s.kind)).ne(current.sections.iter().map(|s| (&s.id, &s.name, &s.kind))));
        // The sections that read otherwise now, with what they read before the first change in answer to this question.
        let mut touched: Vec<String> = vec![];
        // In a manuscript that came from a Word file each change is said where it was made, as a comment: section, the words before, the words now.
        let mut said: Vec<(String, String, String)> = vec![];
        for section in &current.sections {
            let old = was.and_then(|was| was.section(&section.id)).map_or("", |s| s.body.as_str());
            if old == section.body || elsewhere.contains(&section.id) { continue }
            writing.agent.changed.entry(section.id.clone()).or_insert_with(|| old.to_string());
            touched.push(section.id.clone());
            said.extend(compose::hunks(old, &section.body).into_iter().map(|hunk| (section.id.clone(), old[hunk.before].to_string(), section.body[hunk.after].to_string())));
        }
        let why = writing.agent.asked.clone();
        if was.is_none_or(|was| was.title != current.title) {
            let title = current.title.clone();
            writing.title.update(cx, |input, cx| input.set_text(&title, cx));
        }
        let (manuscript, showing) = (current.id.clone(), writing.section_id.clone());
        let body = current.section(&showing).map(|s| s.body.clone());
        let following = self.settings.agent_writing && lib.page == crate::app::Page::Write && !lib.writing.reading;
        match body {
            // The section on show with another's words in it: the editor takes them as any change from elsewhere.
            Some(_) if elsewhere.contains(&showing) => {
                let text = lib.writing.editor.read(cx).text().to_string();
                self.write_keep(&text, cx);
            }
            // The section on show: its editor takes the changes from the last to the first, so each stays where it belongs.
            Some(body) if touched.contains(&showing) || !following || touched.is_empty() => {
                let text = lib.writing.editor.read(cx).text().to_string();
                for hunk in compose::hunks(&text, &body).iter().rev() {
                    lib.writing.editor.update(cx, |input, cx| input.replace_apart(hunk.before.clone(), &body[hunk.after.clone()], cx));
                }
                self.agent_marks(cx);
                self.agent_versions(cx);
            }
            // The changes are in another section, or the one on show is gone: the assistant is followed there.
            _ => {
                let to = touched.last().cloned().unwrap_or_default();
                self.write_show(manuscript, to, cx);
            }
        }
        for (section, old, new) in &said { self.comment_on_change_in(section, old, new, &why) }
        // The first change comes into view.
        if touched.contains(&self.lib.as_ref().map(|lib| lib.writing.section_id.clone()).unwrap_or_default()) { self.run_revise(crate::revise::Do::Go(0), cx) }
        let Some(lib) = self.lib.as_mut() else { return };
        // What the manuscript cites and what its citations rest on may be more now.
        if let Ok(kept) = lib.store.cite_keys() { lib.citing.kept = kept }
        self.sources_load();
        // A section's kind decides its candidates.
        if reshaped {
            if let Some(lib) = self.lib.as_mut() { lib.writing.search.asked = None }
            self.write_openers(cx);
        }
        cx.notify();
    }

    /// Light what the assistant changed in the section on show in answer to the question in hand.
    pub(crate) fn agent_marks(&mut self, cx: &App) {
        let Some(lib) = self.lib.as_mut() else { return };
        let writing = &mut lib.writing;
        let Some(before) = writing.agent.changed.get(&writing.section_id) else { return };
        let text = writing.editor.read(cx).text().to_string();
        let changes: Vec<(Range<usize>, String)> = compose::hunks(before, &text).into_iter().map(|hunk| (hunk.after, before[hunk.before].to_string())).collect();
        if changes.is_empty() { return }
        writing.revise.show(&writing.section_id, &text, changes);
    }

    /// How wide the manuscript stands beside the conversation, of a page this wide.
    pub(crate) fn agent_manuscript_width(&self, page: f32) -> f32 {
        let own = if self.settings.agent_manuscript_width > 0. { self.settings.agent_manuscript_width } else { page * MANUSCRIPT_SHARE };
        own.min(page - CHAT_MIN).max(MANUSCRIPT_MIN.min(page * 0.5))
    }

    /// The edge between the conversation and the manuscript is being dragged: the manuscript reaches from the pointer to the page's right edge.
    pub fn drag_manuscript(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.resizing != Some(Edge::Manuscript) { return }
        if event.pressed_button != Some(MouseButton::Left) { return self.end_drag(cx) }
        let right = f32::from(window.viewport_size().width) - self.detail_width(window);
        let page = right - self.sidebar_width(window);
        // An open reference list takes its width off the right of both.
        let references = self.agent_references_width(page);
        let (right, page) = (right - references, page - references);
        let width = (right - f32::from(event.position.x)).min(page - CHAT_MIN).max(MANUSCRIPT_MIN.min(page * 0.5));
        if (width - self.settings.agent_manuscript_width).abs() < 0.5 { return }
        self.settings.agent_manuscript_width = width;
        cx.notify();
    }

    /// 写作 with the assistant leading: the conversation, and the manuscript to its right.
    pub(crate) fn render_write_agent(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // The reference list, when it is asked for (the outline's 参考文献), stands at the right of the manuscript;
        // in a page without room for a third column it stands in the manuscript's place until it is closed.
        let references_width = self.agent_references_width(width);
        let instead = references_width == 0. && self.agent_references_open();
        let stacked = width < STACK_UNDER;
        let width = width - references_width;
        let manuscript_width = if stacked { width } else { self.agent_manuscript_width(width) };
        let chat = self.render_chat(Talk::Write, window, cx);
        let manuscript = if instead { self.render_agent_references(manuscript_width, window, cx) } else { self.render_manuscript_column(manuscript_width, true, false, window, cx) };
        // Too narrow for the two side by side: the manuscript over the conversation, each scrolling by itself.
        if stacked {
            return div().id("write-page").flex().flex_col().size_full()
                .child(div().flex().flex_none().w(px(width)).h(relative(STACKED_SHARE)).overflow_hidden().border_b_1().border_color(Theme::line()).child(manuscript))
                .child(div().flex_1().min_h_0().w(px(width)).overflow_hidden().child(chat))
                .into_any_element();
        }
        // The edge between the two: drag it to give either more room, click it twice for the widths they came with.
        let held = self.resizing == Some(Edge::Manuscript);
        let between = div()
            .id("agent-edge")
            .group("agent-edge")
            .absolute()
            .top_0()
            .right(px(manuscript_width + references_width - 4.))
            .w(px(9.))
            .h_full()
            .flex()
            .justify_center()
            .cursor_col_resize()
            .occlude()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, _, cx| {
                if event.click_count >= 2 {
                    this.resizing = None;
                    this.settings.agent_manuscript_width = 0.;
                    this.save_settings(cx);
                } else {
                    this.resizing = Some(Edge::Manuscript);
                }
                cx.notify();
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.end_drag(cx)))
            .child(div().w(px(2.)).h_full().when(held, |d| d.bg(Theme::accent())).when(!held, |d| d.group_hover("agent-edge", |s| s.bg(Theme::accent().opacity(0.5)))));
        div()
            .id("write-page")
            .relative()
            .flex()
            .size_full()
            // Widths in pixels for both: a conversation that shares the row is measured wider than it is drawn.
            .child(div().flex_none().w(px(width - manuscript_width)).h_full().overflow_hidden().child(chat))
            // The column fills a place of its own: it comes as one that shares a row, and its basis would outdo a width given to it here.
            .child(div().relative().flex().flex_none().w(px(manuscript_width)).h_full().border_l_1().border_color(Theme::line()).child(ui::strip_cap(Theme::bg_body())).child(manuscript))
            .when(references_width > 0., |d| d.child(self.render_agent_references(references_width, window, cx)))
            .child(between)
            .into_any_element()
    }

    /// How wide the reference list beside the manuscript is in this mode; nothing while it is closed, the manuscript is read through, or the page has no room for a third column (it then stands in the manuscript's place).
    pub(crate) fn agent_references_width(&self, page: f32) -> f32 {
        let width = if page > 1280. { 360. } else { 300. };
        // A column of its own only where the conversation and the manuscript keep their widths beside it.
        if self.agent_references_open() && page - width >= CHAT_MIN + MANUSCRIPT_MIN { width } else { 0. }
    }

    /// Whether the reference list is asked for in this mode: not while the manuscript is read through, which ends in it.
    fn agent_references_open(&self) -> bool {
        self.lib.as_ref().is_some_and(|lib| lib.writing.side == Side::References && !lib.writing.reading)
    }

    /// The manuscript's reference list at the right of the page, with a way to close it: the same page the other mode has beside its manuscript.
    fn render_agent_references(&self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let head = ui::column_head()
            .px(px(14.))
            .child(div().flex_1().min_w_0().text_size(text_px(13.)).font_weight(FontWeight::MEDIUM).text_color(Theme::text()).child(t("参考文献")))
            .child(ui::icon_action("agent-references-close", "x", Theme::text_tertiary(), t("收起参考文献")).on_click(self.on(Cmd::WriteSide(Side::Candidates), cx)));
        div().relative().flex().flex_col().flex_none().w(px(width)).h_full().border_l_1().border_color(Theme::line()).bg(Theme::bg_sunken()).child(ui::strip_cap(Theme::bg_sunken())).child(head).child(self.render_references(width, window, cx))
    }

    /// The two ways of writing, to choose between, as two icons: beside the outline's title, or among the manuscript's buttons while the outline is away.
    pub(crate) fn render_mode_switch(&self, cx: &mut Context<Self>) -> Div {
        let on = self.settings.agent_writing;
        // The key that goes from one to the other, said by the one it would go to.
        let key = crate::shortcuts::pretty(&crate::shortcuts::key_of("write-mode", &self.settings.shortcuts));
        let tab = |id: &'static str, icon: &'static str, name: &'static str, tip: &'static str, lit: bool, to: bool, this: &Self, cx: &mut Context<Self>| {
            let named = if lit || key.is_empty() { t(name).to_string() } else { format!("{} {key}", t(name)) };
            div()
                .id(id)
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .w(px(30.))
                .h(text_px(24.))
                .rounded(px(6.))
                .cursor_pointer()
                .when(lit, |d| d.bg(Theme::segment()))
                .when(!lit, |d| d.hover(|s| s.bg(Theme::hover())))
                .on_click(this.on(Cmd::Agent(Do::Mode(to)), cx))
                // Icons alone, so the name is said with what the mode does.
                .tooltip(move |_, cx| cx.new(|_| crate::write_assist::Tip(format!("{named} — {}", t(tip)))).into())
                .child(ui::icon(icon, 14., if lit { Theme::accent() } else { Theme::text_tertiary() }))
        };
        div()
            .flex()
            .flex_none()
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(8.))
            .bg(Theme::groove())
            .child(tab("write-mode-own", "pen-line", "自己写", "你来写：助手只是手边的工具，找句子、配引用、润色一段，结果由你取舍", !on, false, self, cx))
            .child(tab("write-mode-agent", "sparkle", "助手写", "和助手对话，由它查文献、动笔；稿件在右边，你看着它写，随时亲手改或换回早先的版本", on, true, self, cx))
    }

    /// Over the manuscript beside the conversation: which version of the section is on show, and the way to the others.
    pub(crate) fn render_version_stepper(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let lib = self.lib.as_ref()?;
        let versions = &lib.writing.agent.versions;
        if lib.writing.reading || versions.kept.is_empty() { return None }
        let (count, at) = (versions.kept.len() + 1, versions.at.unwrap_or(versions.kept.len()) + 1);
        let arrow = |id: &'static str, icon: &'static str, on: bool, later: bool, this: &Self, cx: &mut Context<Self>| {
            ui::ghost_button(id, Some(icon), None).size(px(22.)).min_w(px(22.)).when(!on, |d| d.opacity(0.35)).when(on, |d| d.on_click(this.on(Cmd::Agent(Do::Step(later)), cx)))
        };
        Some(
            div()
                .id("agent-versions")
                .flex()
                .flex_none()
                .items_center()
                .h(text_px(26.))
                .px(px(2.))
                .rounded(px(6.))
                .border_1()
                .border_color(if versions.at.is_some() { Theme::accent().opacity(0.45) } else { Theme::line() })
                .tooltip(|_, cx| cx.new(|_| crate::write_assist::Tip(t("这一节的各个版本：助手每次动笔前、你停笔或离开时都会留一版。翻到早先的一版可以看，也可以恢复").to_string())).into())
                .child(arrow("agent-version-earlier", "chevron-left", at > 1, false, self, cx))
                .child(div().flex_none().px(px(4.)).text_size(text_px(12.)).text_color(if versions.at.is_some() { Theme::accent() } else { Theme::text_secondary() }).child(tf!("版本 {at}/{count}", "Version {at}/{count}")))
                .child(arrow("agent-version-later", "chevron-right", at < count, true, self, cx)),
        )
    }

    /// A section the assistant wants to write anew, in the manuscript's place while its conversation waits for a yes:
    /// what the section would hold, then what it holds now and would lose, and the answers the conversation's card has.
    /// The question is put where the text is: two numbers in a card do not say what goes.
    pub(crate) fn render_proposal(&self, proposal: &compose::Proposed, width: f32, cx: &mut Context<Self>) -> AnyElement {
        use crate::chat_state::Consent;
        let count = |n: usize| crate::write::count_label(n, proposal.replacing.letters);
        let (before, after) = (count(proposal.replacing.before), count(proposal.replacing.after));
        let answer = |id: &'static str, label: &'static str, consent: Consent, this: &Self, cx: &mut Context<Self>| {
            let shell = if consent == Consent::Once { ui::primary_button(id, label) } else { ui::secondary_button(id, label) };
            shell.h(text_px(24.)).text_size(text_px(12.)).on_click(this.on(Cmd::AnswerTools(Talk::Write, consent), cx))
        };
        // One of the two texts under what it is: the one to come at the accent's edge, the one to go at the danger's, a little back.
        let part = |id: &'static str, label: String, text: &str, going: bool| {
            let edge = if going { Theme::danger() } else { Theme::accent() };
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(div().text_size(text_px(12.)).font_weight(FontWeight::MEDIUM).text_color(edge).child(label))
                .child(div().pl(px(12.)).border_l_2().border_color(edge.opacity(0.55)).text_size(text_px(15.)).text_color(if going { Theme::text_secondary() } else { Theme::text() }).child(crate::markdown::render(id, &manuscript::section_markdown(text, 2), None, None)))
        };
        div()
            .id("agent-proposal")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .rounded(px(10.))
            .border_1()
            .border_color(Theme::accent().opacity(0.45))
            .bg(Theme::bg_body())
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .px(px(14.))
                    .py(px(8.))
                    .border_b_1()
                    .border_color(Theme::line())
                    .bg(Theme::accent_soft())
                    .child(ui::icon("info", 13., Theme::accent()))
                    .child(div().flex_1().min_w(px(160.)).text_size(text_px(12.)).text_color(Theme::text()).child(tf!("助手想整节重写：{before} → {after}", "The assistant wants to rewrite this whole section: {before} → {after}")))
                    .child(answer("agent-proposal-deny", t("不允许"), Consent::Deny, self, cx))
                    .child(answer("agent-proposal-always", t("这次对话里都允许"), Consent::Always, self, cx))
                    .child(answer("agent-proposal-once", t("允许"), Consent::Once, self, cx)),
            )
            .child(
                div().id("agent-proposal-text").flex_1().min_h_0().overflow_y_scroll().child(
                    div()
                        // In pixels, as the page being written is: measured at the sheet's width, a long text's end was out of the scroll's reach.
                        .w(px(width.min(f32::from(crate::theme::manuscript_width())).max(0.)))
                        .mx_auto()
                        .flex()
                        .flex_col()
                        .gap(px(18.))
                        .px(px(18.))
                        .py(px(14.))
                        .child(part("agent-proposal-after", tf!("换成的文字 · {after}", "The new text · {after}"), &proposal.after, false))
                        .child(part("agent-proposal-before", tf!("现在的文字 · {before} · 会被整节换掉", "The text now · {before} · all of it would be replaced"), &proposal.before, true)),
                ),
            )
            .into_any_element()
    }

    /// An earlier version of the section, in the manuscript's place: what it said, when it was kept, and the two ways on.
    pub(crate) fn render_version(&self, version: &Snapshot, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let why = crate::manuscripts::snapshot_why(&version.why);
        let when = wisp_core::time::short_time(&version.taken_at);
        div()
            .id("agent-version")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .rounded(px(10.))
            .border_1()
            .border_color(Theme::accent().opacity(0.45))
            .bg(Theme::bg_body())
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .px(px(14.))
                    .py(px(8.))
                    .border_b_1()
                    .border_color(Theme::line())
                    .bg(Theme::accent_soft())
                    .child(ui::icon("history", 13., Theme::accent()))
                    .child(div().flex_1().min_w(px(120.)).text_size(text_px(12.)).text_color(Theme::text()).child(if why.is_empty() { tf!("{when} 的版本", "Version of {when}") } else { tf!("{when} 的版本 · {why}", "Version of {when} · {why}") }))
                    .child(ui::secondary_button("agent-version-now", t("回到现在")).h(text_px(24.)).text_size(text_px(12.)).on_click(self.on(Cmd::Agent(Do::Now), cx)))
                    .child(ui::primary_button("agent-version-restore", t("恢复这一版")).h(text_px(24.)).text_size(text_px(12.)).on_click(self.on(Cmd::Agent(Do::Restore), cx))),
            )
            .child(
                div().id("agent-version-text").flex_1().min_h_0().overflow_y_scroll().child(
                    div()
                        // In pixels, as the page being written is: measured at the sheet's width, a long text's end was out of the scroll's reach.
                        .w(px(width.min(f32::from(crate::theme::manuscript_width())).max(0.)))
                        .mx_auto()
                        .px(px(18.))
                        .py(px(14.))
                        .text_size(text_px(15.))
                        .text_color(Theme::text())
                        .when(version.body.trim().is_empty(), |d| d.child(div().text_size(text_px(13.)).text_color(Theme::text_tertiary()).child(t("（这一版是空的）"))))
                        .when(!version.body.trim().is_empty(), |d| d.child(crate::markdown::render("agent-version-body", &manuscript::section_markdown(&version.body, 2), None, None))),
                ),
            )
            .into_any_element()
    }

    /// The conversation that writes, before anything is said: what the assistant can be asked to do with this manuscript.
    /// `width` is the conversation's as last drawn (`Chat::drawn_width`, 0 before the first frame).
    pub(crate) fn render_agent_start(&self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let lib = self.lib.as_ref().unwrap();
        let writing = &lib.writing;
        let manuscript = writing.manuscripts.iter().find(|m| m.id == writing.agent.about);
        let written = manuscript.is_some_and(|m| m.sections.iter().any(|s| !s.body.trim().is_empty()));
        let section = writing.section().map(|s| s.name.clone()).unwrap_or_default();
        // What fits a manuscript that is still to be written, and one that has text.
        let asks: Vec<String> = if written {
            vec![
                tf!("通读全文，说说哪里论证不够、衔接不顺，再把你有把握的地方改好。", "Read the whole manuscript, tell me where the argument is thin or the flow breaks, and fix what you are sure of."),
                tf!("给「{section}」里还没有出处的论断配上文献库里的引用。", "Find citations in the library for the claims of “{section}” that have none."),
                tf!("把「{section}」写得更紧凑，不改变意思，也不动已有的引用。", "Tighten “{section}” without changing its meaning or its citations."),
                tf!("对照文献库，看看「{section}」还缺哪些重要的工作，补上一段。", "Check “{section}” against the library for important work it leaves out, and add a paragraph."),
            ]
        } else {
            vec![
                tf!("看看文献库里有什么，为这份稿件拟一个大纲，写进左边的大纲里。", "Look through the library and draft an outline for this manuscript; put it into the outline at the left."),
                tf!("写「{section}」的初稿：每个论断都要有文献库里的出处。", "Write a first draft of “{section}”: every claim needs a source in the library."),
                tf!("我来说要点，你来成文。先问我这篇稿件要讲什么。", "I give the points, you write. Start by asking me what this manuscript is about."),
            ]
        };
        // A card's width in pixels, what the column leaves less the empty state's padding, at most 520: as `w_full().max_w(…)`
        // its text was laid out at the column's whole width and the card cut to 520 after, a line's last words past its border.
        let card = |button: Stateful<Div>| if width > 0. { button.w(px((width - 48.).clamp(0., 520.))) } else { button.w_full().max_w(px(520.)) };
        ui::empty_state("sparkle", t("让助手来写"), t("交代要写什么、改什么，助手会查文献库、读全文，直接写进右边的稿件，并说明依据。每次动笔前，那一节的文字都会留一个版本，随时可以换回去；稿件你也可以随时亲手改。"))
            .id("agent-start")
            .w_full()
            .min_h_0()
            .overflow_y_scroll()
            .justify_start()
            .children(asks.into_iter().enumerate().map(|(n, text)| ui::secondary_button(("agent-suggest", n), "").map(card).h_auto().min_h(px(30.)).py(px(6.)).child(div().flex_1().min_w_0().child(text.clone())).on_click(self.on(Cmd::Suggest(Talk::Write, text), cx))))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring in gpui's own `test` attribute.
    use super::Versions;
    use wisp_core::manuscript::Snapshot;

    #[test]
    fn the_version_on_show() {
        let kept: Vec<Snapshot> = (1..=2).map(|id| Snapshot { id, body: format!("v{id}"), ..Default::default() }).collect();
        let mut versions = Versions { kept, at: None };
        assert!(versions.shown().is_none());
        versions.at = Some(1);
        assert_eq!(versions.shown().map(|v| v.body.as_str()), Some("v2"));
        versions.at = Some(5);
        assert!(versions.shown().is_none());
    }
}
