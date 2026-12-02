//! Tags for several papers at once (#338): the papers a search and the filters left in the list (给这 N 篇加标签,
//! at the end of the filters' row) and the ones marked in it (the right click's 管理标签). A tag is where a narrowed
//! list is kept: the filters are for now, the tag stays. The dialog is `tag_form.rs`; the engine's
//! `Store::tag_papers` writes all of it or none and spells a tag the way the library already does; here are the
//! sentence that says how many papers gained the tag and how many had it, and the way back (the toast's 撤销).
//!
//! One paper is tagged the same way (#412): its right click and the + beside its tags in the detail panel open
//! the same dialog, a tag there is a menu that takes it off, and wherever a person writes tags the library's own
//! are under the box to take with a click (`tag_offers`), so that a subject is not spelt a second way.

use crate::app::{Cmd, Modal, Workspace};
use crate::i18n::t;
use crate::input::TextInput;
use crate::tag_form::last_entry;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use wisp_core::filter;
use wisp_core::model::{clean_tag, split_list, tag_key};
use wisp_core::organise::Tagged;

/// How many of the library's tags the dialog offers under its box: what is typed narrows a longer list.
const OFFERED: usize = 12;

/// The tags a sentence names, each in its brackets.
pub(crate) fn named(tags: &[String]) -> String {
    tags.iter().map(|tag| format!("「{tag}」")).collect()
}

/// The same for the toast, where a long list is its first few and how many there are: hundreds can go at once.
fn named_few(tags: &[String]) -> String {
    const FEW: usize = 3;
    if tags.len() <= FEW + 1 { return named(tags) }
    let (few, all) = (named(&tags[..FEW]), tags.len());
    let more = all - FEW;
    if crate::i18n::is_english() { format!("{few} and {more} more") } else { format!("{few}等 {all} 个标签") }
}

/// What is being typed in a list of tags: its last entry while that is neither finished with a separator nor the
/// name of a tag the library has. It is what narrows the tags offered, and what a click on one of them replaces.
pub(crate) fn typing<'a>(text: &'a str, known: &[(String, usize)]) -> &'a str {
    let last = text.rsplit([',', '，', ';', '；', '\n']).next().unwrap_or("").trim();
    if known.iter().any(|(tag, _)| tag_key(tag) == tag_key(last)) { "" } else { last }
}

/// The library's tags on offer under a box of tags, the most used first: those not written yet (`written`), not on
/// every paper being tagged already (`on_all`), and holding the letters being typed. `OFFERED` of them, and how many more.
fn offered(typing: &str, known: &[(String, usize)], written: &[String], on_all: &[String]) -> (Vec<String>, usize) {
    let mut fitting = known.iter().map(|(tag, _)| tag).filter(|tag| !written.iter().any(|kept| tag_key(kept) == tag_key(tag)) && !on_all.contains(*tag) && filter::tag_matches(tag, typing));
    let offered: Vec<String> = fitting.by_ref().take(OFFERED).cloned().collect();
    (offered, fitting.count())
}

/// What a tagging did, for the toast: how many papers gained the tag and how many had it already.
fn said(tagged: &Tagged) -> String {
    let (gained, held) = (tagged.papers.len(), tagged.unchanged);
    let total = gained + held;
    // Some put on and some taken off, in one go of 管理标签.
    if !tagged.removed.is_empty() && !tagged.added.is_empty() {
        let (on, off) = (named_few(&tagged.added), named_few(&tagged.removed));
        return match (total, gained) {
            (_, 0) => t("标签已经是这样，没有改动。").to_string(),
            (1, _) => tf!("已加上{on}，去掉{off}。", "Added {on}; removed {off}."),
            _ => tn!("已改 {n} 篇的标签：加上{on}，去掉{off}。", "Changed the tags of {n}: added {on}; removed {off}.", gained, "paper"),
        };
    }
    // One paper, tagged where it is read: no count of one.
    if total == 1 {
        let (names, off) = if tagged.added.is_empty() { (named_few(&tagged.removed), true) } else { (named_few(&tagged.added), false) };
        return match (off, gained) {
            (true, 0) => tf!("这篇没有{names}，没有改动。", "This paper does not have {names}; nothing changed."),
            (true, _) => tf!("已去掉标签{names}。", "Removed the tag {names}."),
            (false, 0) => tf!("这篇已经有{names}，没有改动。", "This paper already has {names}; nothing changed."),
            (false, _) => tf!("已加上标签{names}。", "Added the tag {names}."),
        };
    }
    if !tagged.removed.is_empty() && tagged.added.is_empty() {
        let names = named_few(&tagged.removed);
        return if gained == 0 { tf!("这 {total} 篇都没有{names}，没有改动。", "None of the {total} papers has {names}; nothing changed.") } else { tn!("已从 {n} 篇上去掉{names}。", "Removed {names} from {n}.", gained, "paper") };
    }
    let names = named_few(&tagged.added);
    if gained == 0 {
        tf!("这 {total} 篇都已经有{names}，没有改动。", "All {total} papers already have {names}; nothing changed.")
    } else if held == 0 {
        tn!("已给 {n} 篇加上{names}。", "Added {names} to {n}.", total, "paper")
    } else if tagged.added.len() == 1 {
        tn!("已给 {n} 篇加上{names}：新增 {gained}，已有 {held}。", "Added {names} to {n}: {gained} new, {held} already had it.", total, "paper")
    } else {
        tn!("已给 {n} 篇加上{names}：{gained} 篇有新增，{held} 篇已经都有。", "Added {names} to {n}: {gained} gained a tag, {held} already had them all.", total, "paper")
    }
}

impl Workspace {
    pub(crate) fn run_tagging(&mut self, cmd: Cmd, window: &mut Window, cx: &mut Context<Self>) {
        match cmd {
            Cmd::TagPapers(ids) => self.open_tag_form(ids, window, cx),
            // Every paper on show, as the list has them now: the count on the button is the count tagged.
            Cmd::TagShown => {
                let ids: Vec<String> = self.lib.as_ref().map(|lib| lib.shown.iter().map(|&i| lib.papers[i].id.clone()).collect()).unwrap_or_default();
                if !ids.is_empty() { self.run_tagging(Cmd::TagPapers(ids), window, cx) }
            }
            Cmd::OfferTag(tag) => {
                if matches!(self.modal, Some(Modal::TagPapers(_))) { return self.offer_to_form(&tag, window, cx) }
                // A paper's own 标签 field: what that paper holds is written in it.
                let Some(Modal::Paper(form)) = self.modal.as_ref() else { return };
                let name = form.tags.clone();
                let known = self.lib.as_ref().map(|lib| lib.tags.clone()).unwrap_or_default();
                name.update(cx, |input, cx| {
                    let (mut tags, typed) = (split_list(input.text()), typing(input.text(), &known).to_string());
                    // The letters typed to find it are not a tag of their own.
                    if let Some(at) = tags.iter().rposition(|kept| !typed.is_empty() && *kept == typed) { tags.remove(at); }
                    if !tags.iter().any(|kept| tag_key(kept) == tag_key(&tag)) { tags.push(tag) }
                    // Ended with a separator: the letters typed next look for the next tag, they do not go on with this one.
                    input.set_text(&format!("{}, ", tags.join(", ")), cx);
                    input.choosing = false;
                });
                name.read(cx).focus(window);
                self.modal_error.clear();
                cx.notify();
            }
            // A tag of the paper in the detail panel, taken off it there: said, with the way back, as the dialog's is.
            Cmd::DropTag(id, tag) => self.tag_papers(vec![id], vec![], vec![tag], window, cx),
            Cmd::UndoTagging(tagged) => {
                self.toast = None;
                let mut back = 0;
                let done = self.change(cx, |lib| {
                    back = lib.store.untag(&tagged)?;
                    Ok(())
                });
                // Nothing to take back where the library has been left since.
                if done && back > 0 { self.say(tn!("已撤销：{n} 篇的标签回到了之前。", "Undone: the tags of {n} are as they were.", back, "paper"), cx) }
            }
            _ => {}
        }
    }

    /// The tag that `name`, as another name for the branch `tag`, would join: one the library has under that name
    /// outside the branch, case and width aside, or the parent of tags it has there (`单细胞` when only `单细胞/植物` is
    /// held). Spelt as the library spells it, with how many papers are in its branch now.
    pub(crate) fn tag_merged(&self, tag: &str, name: &str) -> Option<(String, usize)> {
        let lib = self.lib.as_ref()?;
        let there: Vec<&String> = lib.tags.iter().map(|(kept, _)| kept).filter(|kept| !filter::tag_under(kept, tag) && filter::tag_under(kept, name)).collect();
        let key = filter::branch_key(name);
        let kept = match there.iter().find(|kept| kept.as_str() == name).or_else(|| there.iter().find(|kept| filter::branch_key(kept) == key)) {
            Some(kept) => kept.to_string(),
            None => filter::tag_levels(there.first()?).into_iter().take(filter::tag_levels(name).len()).collect::<Vec<_>>().join("/"),
        };
        let held = filter::branch_use(&lib.papers, &kept).1;
        Some((kept, held))
    }

    /// The dialog's 确定, and a tag taken off in the detail panel: written as a whole, said with its numbers, and with the way back beside them.
    pub(crate) fn tag_papers(&mut self, ids: Vec<String>, add: Vec<String>, remove: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let add: Vec<String> = add.iter().map(|tag| clean_tag(tag)).filter(|tag| !tag.is_empty()).collect();
        if add.is_empty() && remove.is_empty() { return }
        let mut tagged = None;
        let done = self.change(cx, |lib| {
            tagged = Some(lib.store.tag_papers(&ids, &add, &remove)?);
            Ok(())
        });
        let Some(tagged) = tagged.filter(|_| done) else { return };
        if self.modal.is_some() { self.run(Cmd::CloseModal, window, cx) }
        let said = said(&tagged);
        if tagged.papers.is_empty() { self.say(said, cx) } else { self.say_undoable(said, Cmd::UndoTagging(tagged), cx) }
    }

    /// The tag Tab would take in 管理标签: the first one on offer while letters are being typed to find it.
    pub(crate) fn tag_completion(&self, cx: &App) -> Option<String> {
        let (lib, Some(Modal::TagPapers(form))) = (self.lib.as_ref()?, self.modal.as_ref()) else { return None };
        // Letters an input method is still composing are not yet a name to look for, and Tab is its key then.
        let (words, composing) = (last_entry(form.name.read(cx).text()), form.name.read(cx).composing());
        if composing || words.is_empty() { return None }
        offered(words, &lib.tags, form.picks.added(), &form.picks.unoffered()).0.into_iter().next()
    }

    /// 管理标签's box changed: while there is a tag for Tab to take, the field hands that key over (`TextInput::choosing`).
    pub(crate) fn tag_typed(&mut self, cx: &mut Context<Self>) {
        let Some(Modal::TagPapers(form)) = self.modal.as_ref() else { return };
        let (name, found) = (form.name.clone(), self.tag_completion(cx).is_some());
        name.update(cx, |input, _| input.choosing = found);
        self.modal_error.clear();
        cx.notify();
    }

    /// The library's tags under a box of tags (管理标签, a paper's own 标签 field), the most used first, to take with
    /// a click: those not written yet (in the box, or `added` already) nor on every paper (`on_all`), and only the
    /// ones holding `words`, the letters being typed. While letters are typed in 管理标签 the first is the one Tab
    /// takes, and says so. Past `OFFERED` of them a last line says how many more there are.
    pub(crate) fn tag_offers(&self, name: &Entity<TextInput>, words: &str, on_all: &[String], added: &[String], cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(lib) = self.lib.as_ref() else { return vec![] };
        let mut written = split_list(name.read(cx).text());
        // The name being typed is still looked for, whole as it may be; the field of a paper's form is the one it is kept in.
        if !words.is_empty() { written.retain(|tag| tag != words) }
        written.extend(added.iter().cloned());
        let (offers, more) = offered(words, &lib.tags, &written, on_all);
        let taken_by_tab = name.read(cx).choosing;
        let mut chips: Vec<AnyElement> = offers
            .into_iter()
            .enumerate()
            .map(|(i, tag)| {
                let first = taken_by_tab && i == 0;
                div()
                    .id(("tag-offer", i))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(5.))
                    .h(text_px(22.))
                    .px(px(8.))
                    .rounded(px(11.))
                    .border_1()
                    .border_color(if first { Theme::accent() } else { Theme::line_strong() })
                    .text_size(text_px(12.))
                    .text_color(Theme::text_secondary())
                    .cursor_pointer()
                    .hover(|s| s.bg(Theme::hover()).border_color(Theme::accent()))
                    .on_click(self.on(Cmd::OfferTag(tag.clone()), cx))
                    .child(format!("+ {tag}"))
                    .when(first, |d| d.child(ui::keycap("Tab").h(text_px(15.))))
                    .into_any_element()
            })
            .collect();
        if more > 0 { chips.push(div().flex().flex_none().items_center().h(text_px(22.)).text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(tn!("还有 {n} 个标签，输入以查找", "{n} not listed: type to find one", more, "tag")).into_any_element()) }
        chips
    }
}

#[cfg(test)]
mod tests {
    use super::{offered, said, typing};
    use wisp_core::organise::Tagged;

    #[test]
    fn the_last_entry_is_what_is_being_typed() {
        let known = vec![("CAR-T".to_string(), 3), ("耗竭".to_string(), 1)];
        assert_eq!(typing("综述, 耗", &known), "耗");
        assert_eq!(typing("耗", &known), "耗");
        // Finished with a separator, or the name of a tag there is: nothing is being looked for.
        assert_eq!(typing("综述，", &known), "");
        assert_eq!(typing("综述, car-t", &known), "");
        assert_eq!(typing("", &known), "");
    }

    #[test]
    fn a_tagging_is_said_with_its_numbers() {
        let paper = |id: &str| (id.to_string(), vec![], vec!["耗竭".to_string()]);
        let tagged = |papers: usize, unchanged: usize| Tagged { added: vec!["耗竭".into()], removed: vec![], papers: (0..papers).map(|i| paper(&i.to_string())).collect(), unchanged };
        assert_eq!(said(&tagged(25, 12)), "已给 37 篇加上「耗竭」：新增 25，已有 12。");
        assert_eq!(said(&tagged(37, 0)), "已给 37 篇加上「耗竭」。");
        assert_eq!(said(&tagged(0, 37)), "这 37 篇都已经有「耗竭」，没有改动。");
        let off = Tagged { added: vec![], removed: vec!["耗竭".into(), "根".into()], papers: vec![paper("a"), paper("b")], unchanged: 3 };
        assert_eq!(said(&off), "已从 2 篇上去掉「耗竭」「根」。");
        // Some on and some off in one go; a long list is its first few.
        let many: Vec<String> = (1..=12).map(|i| format!("t{i}")).collect();
        let both = Tagged { added: vec!["耗竭".into()], removed: many.clone(), papers: vec![paper("a"), paper("b")], unchanged: 1 };
        assert_eq!(said(&both), "已改 2 篇的标签：加上「耗竭」，去掉「t1」「t2」「t3」等 12 个标签。");
        assert_eq!(said(&Tagged { papers: vec![paper("a")], unchanged: 0, removed: vec!["根".into()], ..both.clone() }), "已加上「耗竭」，去掉「根」。");
        assert_eq!(said(&Tagged { papers: vec![], unchanged: 2, ..both }), "标签已经是这样，没有改动。");
        assert_eq!(said(&Tagged { added: vec![], removed: many, papers: vec![paper("a")], unchanged: 0 }), "已去掉标签「t1」「t2」「t3」等 12 个标签。");
        // One paper, tagged where it is read, is not counted.
        assert_eq!(said(&tagged(1, 0)), "已加上标签「耗竭」。");
        assert_eq!(said(&tagged(0, 1)), "这篇已经有「耗竭」，没有改动。");
        assert_eq!(said(&Tagged { added: vec![], removed: vec!["耗竭".into()], papers: vec![paper("a")], unchanged: 0 }), "已去掉标签「耗竭」。");
    }

    #[test]
    fn the_tags_on_offer_are_the_ones_left_to_add() {
        let known: Vec<(String, usize)> = ["CAR-T", "耗竭", "综述", "机器学习", "机制"].iter().enumerate().map(|(i, tag)| (tag.to_string(), 9 - i)).collect();
        let strings = |tags: &[&str]| tags.iter().map(|tag| tag.to_string()).collect::<Vec<_>>();
        let all = |typing: &str, written: &[&str], on_all: &[&str]| offered(typing, &known, &strings(written), &strings(on_all));
        assert_eq!(all("", &[], &[]).0, ["CAR-T", "耗竭", "综述", "机器学习", "机制"]);
        // Written already, in whatever case, or on every paper marked: not offered again.
        assert_eq!(all("", &["car-t"], &["综述"]).0, ["耗竭", "机器学习", "机制"]);
        // The letters being typed narrow them.
        assert_eq!(all("机", &["综述"], &[]).0, ["机器学习", "机制"]);
        // Past the number shown, how many more there are.
        let many: Vec<(String, usize)> = (0..20).map(|i| (format!("tag-{i}"), 1)).collect();
        let (shown, more) = offered("", &many, &[], &[]);
        assert_eq!((shown.len(), more), (super::OFFERED, 20 - super::OFFERED));
        let (shown, more) = offered("g-1", &many, &[], &[]);
        assert_eq!((shown.len(), more), (11, 0));
    }
}
