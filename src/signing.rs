//! 署名 in 写作: whose each block of the section on show is, as a thin line in its member's colour in the
//! left margin, drawn only once two people have written in the manuscript (one person's manuscript looks as it
//! always did); and 署名与贡献, a dialog with each member's part and the statements written from the records
//! (`wisp_core::changes`). The records are the engine's: nothing here decides whose anything is.

use crate::app::{Cmd, Modal, Workspace};
use crate::i18n::t;
use crate::theme::{self, Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::ops::Range;
use wisp_core::changes::{self, Contributions, Member, Sign};

/// What the margin of the section on show says, as read from the store before the frame was drawn.
#[derive(Default)]
pub struct Signing {
    /// The section it was read for; empty is read for none.
    section: String,
    /// Read again before the next frame: the text was kept, the library read again, the person is another.
    pub stale: bool,
    /// How many people wrote in the manuscript: the margin speaks only from two.
    people: usize,
    /// Each block as it was when read, by its words, and whose it is.
    signs: Vec<(String, Sign)>,
    members: Vec<Member>,
}

/// 署名与贡献's dialog: what was summed, and the two statements.
pub struct Credits {
    pub contributions: Contributions,
    pub credit: String,
    pub ai: Option<String>,
}

impl Workspace {
    /// Before the frame: read whose the blocks of the section on show are, when that is not known for it yet.
    pub(crate) fn signs_tend(&mut self) {
        let Some(lib) = self.lib.as_mut() else { return };
        let (manuscript, section) = (lib.writing.manuscript.clone(), lib.writing.section_id.clone());
        let signing = &mut lib.writing.signing;
        if signing.section == section && !signing.stale { return }
        signing.section = section.clone();
        signing.stale = false;
        let store = &lib.store;
        signing.people = store.manuscript_people(&manuscript).map(|people| people.len()).unwrap_or(0);
        signing.members = store.members().unwrap_or_default();
        let body = lib.writing.manuscripts.iter().find(|m| m.id == manuscript).and_then(|m| m.section(&section)).map(|s| s.body.clone());
        let signs = if signing.people > 1 { store.block_signs(&section).unwrap_or_default() } else { vec![] };
        // The words are the store's: the text in the window can have moved on since it was saved.
        let stored: String = store.manuscript(&manuscript).ok().flatten().and_then(|m| m.section(&section).map(|s| s.body.clone())).or(body).unwrap_or_default();
        signing.signs = signs.into_iter().filter(|sign| sign.range.end <= stored.len()).map(|sign| (changes::key(&stored[sign.range.clone()]).to_string(), sign)).collect();
    }

    /// The runs of blocks of `text` that are the same person's: (the words' range, member, agent, writer). None while
    /// fewer than two people wrote in the manuscript; a block being written that the records do not know yet is
    /// this person's.
    fn sign_runs(&self, text: &str) -> Vec<(Range<usize>, String, String, String)> {
        let Some(lib) = self.lib.as_ref() else { return vec![] };
        let signing = &lib.writing.signing;
        if signing.people < 2 || signing.section != lib.writing.section_id { return vec![] }
        let mut used = vec![false; signing.signs.len()];
        let mut runs: Vec<(Range<usize>, String, String, String)> = vec![];
        for range in changes::pieces(text) {
            let piece = &text[range.clone()];
            let words = changes::key(piece);
            if words.is_empty() { continue }
            let start = range.start + (piece.len() - piece.trim_start().len());
            let end = start + words.len();
            let found = signing.signs.iter().enumerate().position(|(n, (said, _))| !used[n] && said == words);
            let (member, agent, writer) = match found {
                Some(n) => {
                    used[n] = true;
                    let sign = &signing.signs[n].1;
                    (sign.member.clone(), sign.agent.clone(), sign.writer.clone())
                }
                None => (self.settings.member.clone(), String::new(), String::new()),
            };
            match runs.last_mut() {
                Some(last) if last.1 == member && last.2 == agent && last.3 == writer => last.0.end = end,
                _ => runs.push((start..end, member, agent, writer)),
            }
        }
        runs
    }

    /// Who last wrote the block byte `at` of `text` is in, once two people write the manuscript: what 修订模式 says
    /// of a change (`tracking.rs`), whose words are known by the block and not by the word.
    pub(crate) fn signed_at(&self, text: &str, at: usize) -> Option<String> {
        let (_, member, agent, _) = self.sign_runs(text).into_iter().find(|(range, member, _, _)| !member.is_empty() && range.start <= at && at <= range.end)?;
        let name = self.member_name(&member);
        Some(if agent.is_empty() { name } else { tf!("{name} 的助手", "{name}'s assistant") })
    }

    /// The lines in the left margin of the editor, one for each run of blocks that are the same person's, in
    /// their colour; a block being written that the records do not know yet is this person's.
    pub(crate) fn render_sign_bars(&self, text: &str, cx: &App) -> Vec<AnyElement> {
        let Some(lib) = self.lib.as_ref() else { return vec![] };
        let editor = lib.writing.editor.read(cx);
        let runs = self.sign_runs(text);
        runs.into_iter()
            .enumerate()
            .filter(|(_, (_, member, _, _))| !member.is_empty())
            .filter_map(|(n, (range, member, agent, writer))| {
                let (top, bottom) = (editor.top_of(range.start)?, editor.top_of(range.end)?);
                let color = self.member_color(&member);
                let said = self.signed_said(&member, &agent, &writer);
                Some(
                    div()
                        .id(("sign-bar", n))
                        .absolute()
                        .left(px(1.))
                        .top(px(14.) + top + px(4.))
                        .w(px(2.))
                        .h((bottom - top).max(px(0.)) + px(18.))
                        .rounded(px(1.))
                        .bg(theme::accent_of(&color).strong().opacity(if agent.is_empty() { 0.55 } else { 0.3 }))
                        .tooltip(ui::tip(said))
                        .into_any_element(),
                )
            })
            .collect()
    }

    /// The colour a member is marked in: the one the library knows them by, else this person's own, else one by their id.
    pub(crate) fn member_color(&self, member: &str) -> String {
        let known = self.lib.as_ref().and_then(|lib| lib.writing.signing.members.iter().find(|m| m.id == member).map(|m| m.color.clone()));
        known.filter(|color| !color.is_empty()).unwrap_or_else(|| if member == self.settings.member { self.settings.member_color.clone() } else { changes::color_for(member).to_string() })
    }

    /// A member's name as the library knows it, else the name set here for this person.
    fn member_name(&self, member: &str) -> String {
        let known = self.lib.as_ref().and_then(|lib| lib.writing.signing.members.iter().find(|m| m.id == member).map(|m| m.name.clone()));
        known.filter(|name| !name.is_empty()).unwrap_or_else(|| if member == self.settings.member { self.settings.author_name() } else { "?".into() })
    }

    /// What the line of a block says on hover: who wrote it, and who changed it since.
    fn signed_said(&self, member: &str, agent: &str, writer: &str) -> String {
        let name = self.member_name(member);
        if !agent.is_empty() { return tf!("助手（{agent}）应 {name} 之请写", "Written by the assistant ({agent}) at {name}'s request") }
        if !writer.is_empty() && writer != member { return tf!("{} 写，{name} 改过", "Written by {}, changed by {name}", self.member_name(writer)) }
        tf!("{name} 写", "Written by {name}")
    }

    /// The name or the colour of this person changed: what is written from now on, and the members of the open
    /// library, say so.
    pub(crate) fn me_changed(&mut self) {
        let me = self.settings.me();
        changes::set_me(me.clone());
        if let Some(lib) = self.lib.as_mut() {
            // Under the device id the library writes under, when it took one of its own.
            let _ = lib.store.act_as(&me).and_then(|()| lib.store.own_device());
            lib.writing.signing.stale = true;
        }
    }

    /// 设置 › 写作: the colours to mark this person's part in, the one chosen ringed.
    pub(crate) fn render_member_colors(&self, cx: &mut Context<Self>) -> Div {
        div().flex().items_center().gap(px(4.)).children(theme::ACCENTS.iter().map(|accent| {
            let chosen = accent.key == self.settings.member_color;
            div()
                .id(SharedString::from(format!("member-color-{}", accent.key)))
                .flex()
                .items_center()
                .justify_center()
                .size(px(24.))
                .rounded_full()
                .cursor_pointer()
                .border_2()
                .border_color(if chosen { accent.strong() } else { gpui::transparent_black() })
                .on_click(self.on(Cmd::MemberColor(accent.key.to_string()), cx))
                .child(div().size(px(14.)).rounded_full().bg(accent.strong()))
        }))
    }

    /// 署名与贡献: the manuscript's contributions read from its records.
    pub(crate) fn open_credits(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let manuscript = lib.writing.manuscript.clone();
        let language = lib.writing.language().to_string();
        match lib.store.contributions(&manuscript) {
            Ok(contributions) => {
                let credit = changes::credit_statement(&contributions, &language);
                let ai = changes::ai_statement(&contributions, &language);
                self.modal = Some(Modal::Credits(Box::new(Credits { contributions, credit, ai })));
                cx.notify();
            }
            Err(error) => self.fail(format!("{error:#}"), cx),
        }
    }

    pub(crate) fn render_credits_dialog(&self, cx: &mut Context<Self>) -> Option<Div> {
        let Some(Modal::Credits(credits)) = self.modal.as_ref() else { return None };
        let c = &credits.contributions;
        let total = c.total.max(1);
        let rows: Vec<AnyElement> = c.shares.iter().enumerate().map(|(n, share)| {
            let member = c.members.iter().find(|m| m.id == share.member);
            let color = theme::accent_of(member.map_or_else(|| changes::color_for(&share.member), |m| m.color.as_str()));
            let name = c.name(&share.member);
            let who = if share.agent.is_empty() { name } else { tf!("助手（{}）· 应 {name} 之请", "Assistant ({}) · asked by {name}", share.agent) };
            let percent = share.standing * 100 / total;
            let mut said = vec![tf!("现稿 {percent}%", "{percent}% of the text")];
            if share.wrote > 0 { said.push(tf!("起草 {} 段", "began {} blocks", share.wrote)) }
            if share.edited > 0 { said.push(tf!("改过别人的 {} 段", "changed {} of others'", share.edited)) }
            if share.comments > 0 { said.push(tf!("批注 {} 条", "{} comments", share.comments)) }
            div().id(("credit-row", n)).flex().items_center().gap(px(10.)).py(px(6.))
                .child(div().flex_none().w(px(3.)).h(text_px(30.)).rounded(px(1.5)).bg(color.strong().opacity(if share.agent.is_empty() { 1. } else { 0.5 })))
                .child(div().flex().flex_col().flex_1().min_w_0()
                    .child(div().line_height(text_px(20.)).child(ui::one_line(&who)))
                    .child(div().text_size(text_px(12.)).line_height(text_px(17.)).text_color(Theme::text_tertiary()).child(said.join(" · "))))
                .child(div().flex_none().w(px(90.)).h(px(4.)).rounded(px(2.)).bg(Theme::bg_sunken()).child(div().h_full().rounded(px(2.)).w(relative(share.standing as f32 / total as f32)).bg(color.strong())))
                .into_any_element()
        }).collect();
        let statement = |id: &'static str, caption: &'static str, text: &str, this: &Self, cx: &mut Context<Self>| {
            div().flex().flex_col().gap(px(6.))
                .child(div().flex().items_center().child(div().flex_1().child(ui::caption(t(caption)))).child(ui::ghost_button(id, Some("copy"), Some(t("复制").into())).h(text_px(24.)).px(px(6.)).text_size(text_px(12.)).on_click(this.on(Cmd::CopyText(text.to_string()), cx))))
                .child(this.selectable(id, text.to_string(), cx).p(px(10.)).rounded(px(8.)).bg(Theme::bg_sunken()).text_size(text_px(13.)).line_height(text_px(20.)))
        };
        let unsigned = (c.unsigned > 0).then(|| div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(tf!("另有 {}% 的文字写于开始记录署名之前，不算在任何人名下。", "Another {}% of the text was written before signing was recorded and is counted for no one.", c.unsigned * 100 / total)));
        Some(ui::dialog(560.).max_w(relative(0.92))
            .child(ui::dialog_title(t("署名与贡献")))
            .child(div().flex().flex_col().gap(px(14.)).px(px(20.)).pb(px(6.))
                .child(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).child(t("按改动记录统计：一段文字算在最后写它的人名下。构思、方法、经费等记录看不出的角色，请自己补上。")))
                .child(div().flex().flex_col().children(rows).when(c.shares.is_empty(), |d| d.child(div().text_color(Theme::text_tertiary()).child(t("这份稿件还没有署名的改动。")))))
                .children(unsigned)
                .when(!credits.credit.is_empty(), |d| d.child(statement("credit-copy", "作者贡献声明（CRediT）", &credits.credit, self, cx)))
                .when_some(credits.ai.as_ref(), |d, ai| d.child(statement("ai-copy", "AI 使用声明", ai, self, cx))))
            .child(div().flex().flex_none().justify_end().px(px(20.)).py(px(14.)).child(ui::primary_button("credits-close", crate::i18n::tc("dialog.close", "关闭")).on_click(self.on(Cmd::CloseModal, cx)))))
    }
}
