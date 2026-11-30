//! Tags for several papers at once (#338): the papers a search and the filters left in the list (给这 N 篇加标签,
//! at the end of the filters' row) and the ones marked in it (the right click's 添加标签 and 去掉标签). A tag is
//! where a narrowed list is kept: the filters are for now, the tag stays. The engine's `Store::tag_papers` writes
//! all of it or none and spells a tag the way the library already does; here are the two dialogs, the sentence
//! that says how many papers gained the tag and how many had it, and the way back (the toast's 撤销).
//!
//! One paper is tagged the same way (#412): its right click and the + beside its tags in the detail panel open
//! the same dialog, a tag there is a menu that takes it off, and wherever a person writes tags the library's own
//! are under the box to take with a click (`tag_offers`), so that a subject is not spelt a second way.

use crate::app::{Cmd, Modal, Workspace};
use crate::input::{InputEvent, TextInput};
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::collections::HashMap;
use wisp_core::filter;
use wisp_core::model::{clean_tag, split_list, tag_key};
use wisp_core::organise::Tagged;

/// How many of the library's tags the dialog offers under its box: what is typed narrows a longer list.
const OFFERED: usize = 12;

/// The tags a sentence names, each in its brackets.
pub(crate) fn named(tags: &[String]) -> String {
    tags.iter().map(|tag| format!("「{tag}」")).collect()
}

/// What is being typed in a list of tags: its last entry while that is neither finished with a separator nor the
/// name of a tag the library has. It is what narrows the tags offered, and what a click on one of them replaces.
fn typing<'a>(text: &'a str, known: &[(String, usize)]) -> &'a str {
    let last = text.rsplit([',', '，', ';', '；', '\n']).next().unwrap_or("").trim();
    if known.iter().any(|(tag, _)| tag_key(tag) == tag_key(last)) { "" } else { last }
}

/// The entries of a box of tags that would be tags the library does not have yet, as they would be kept.
fn fresh(text: &str, known: &[(String, usize)]) -> Vec<String> {
    let mut fresh: Vec<String> = vec![];
    for tag in split_list(text).iter().map(|tag| clean_tag(tag)).filter(|tag| !tag.is_empty()) {
        let key = tag_key(&tag);
        if !known.iter().any(|(kept, _)| tag_key(kept) == key) && !fresh.iter().any(|kept| tag_key(kept) == key) { fresh.push(tag) }
    }
    fresh
}

/// The library's tags on offer under a box of tags, the most used first: those not written in it yet, not on every
/// paper being tagged already (`on_all`), and holding the letters being typed. `OFFERED` of them, and how many more.
fn offered(text: &str, known: &[(String, usize)], on_all: &[String]) -> (Vec<String>, usize) {
    let (written, typing) = (split_list(text), typing(text, known));
    let mut fitting = known.iter().map(|(tag, _)| tag).filter(|tag| !written.iter().any(|kept| tag_key(kept) == tag_key(tag)) && !on_all.contains(*tag) && filter::tag_matches(tag, typing));
    let offered: Vec<String> = fitting.by_ref().take(OFFERED).cloned().collect();
    (offered, fitting.count())
}

/// What a tagging did, for the toast: how many papers gained the tag and how many had it already.
fn said(tagged: &Tagged) -> String {
    let (gained, held) = (tagged.papers.len(), tagged.unchanged);
    let total = gained + held;
    // One paper, tagged where it is read: no count of one.
    if total == 1 {
        let (names, off) = if tagged.added.is_empty() { (named(&tagged.removed), true) } else { (named(&tagged.added), false) };
        return match (off, gained) {
            (true, 0) => tf!("这篇没有{names}，没有改动。", "This paper does not have {names}; nothing changed."),
            (true, _) => tf!("已去掉标签{names}。", "Removed the tag {names}."),
            (false, 0) => tf!("这篇已经有{names}，没有改动。", "This paper already has {names}; nothing changed."),
            (false, _) => tf!("已加上标签{names}。", "Added the tag {names}."),
        };
    }
    if !tagged.removed.is_empty() && tagged.added.is_empty() {
        let names = named(&tagged.removed);
        return if gained == 0 { tf!("这 {total} 篇都没有{names}，没有改动。", "None of the {total} papers has {names}; nothing changed.") } else { tn!("已从 {n} 篇上去掉{names}。", "Removed {names} from {n}.", gained, "paper") };
    }
    let names = named(&tagged.added);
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
            Cmd::TagPapers(ids) => {
                self.modal_subscriptions.clear();
                self.modal_error.clear();
                let name = self.modal_input("例如 综述、方法", "", false, window, cx);
                // Letters typed to find a tag: Tab takes the first one found (the field hands the key over while there is one).
                let typed = cx.subscribe_in(&name, window, |this, input, event: &InputEvent, window, cx| match event {
                    InputEvent::Changed => this.tag_typed(cx),
                    InputEvent::Tab => if let Some(tag) = this.tag_completion(cx) { this.run_tagging(Cmd::OfferTag(tag), window, cx) },
                    // With a tag for Tab the field keeps Esc to itself: there is no list to close first, so it is the dialog's.
                    InputEvent::Cancel if input.read(cx).choosing => this.run(Cmd::CloseModal, window, cx),
                    _ => {}
                });
                self.modal_subscriptions.push(typed);
                name.read(cx).focus(window);
                self.modal = Some(Modal::TagPapers { ids, name });
            }
            // Every paper on show, as the list has them now: the count on the button is the count tagged.
            Cmd::TagShown => {
                let ids: Vec<String> = self.lib.as_ref().map(|lib| lib.shown.iter().map(|&i| lib.papers[i].id.clone()).collect()).unwrap_or_default();
                if !ids.is_empty() { self.run_tagging(Cmd::TagPapers(ids), window, cx) }
            }
            Cmd::OfferTag(tag) => {
                let Some((name, _)) = self.tag_box() else { return };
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
            Cmd::UntagPapers(ids) => {
                self.modal_subscriptions.clear();
                self.modal_error.clear();
                self.modal = Some(Modal::UntagPapers { ids, chosen: vec![] });
                cx.notify();
            }
            Cmd::ChooseUntag(tag) => {
                let Some(Modal::UntagPapers { chosen, .. }) = self.modal.as_mut() else { return };
                match chosen.iter().position(|kept| *kept == tag) {
                    Some(at) => { chosen.remove(at); }
                    None => chosen.push(tag),
                }
                self.modal_error.clear();
                cx.notify();
            }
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

    /// The dialogs' 添加 and 去掉: written as a whole, said with its numbers, and with the way back beside them.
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

    /// The box of tags a dialog on show has, and the papers it is for: 添加标签's, or the 标签 field of a paper's own
    /// form (no papers: what that paper holds is written in the field).
    fn tag_box(&self) -> Option<(Entity<TextInput>, &[String])> {
        match self.modal.as_ref()? {
            Modal::TagPapers { ids, name } => Some((name.clone(), ids)),
            Modal::Paper(form) => Some((form.tags.clone(), &[])),
            _ => None,
        }
    }

    /// The tags every one of `ids` holds already: there is nothing to add them to. One pass over the library's
    /// papers, whatever the number marked.
    fn tags_on_all(&self, ids: &[String]) -> Vec<String> {
        let Some(lib) = self.lib.as_ref().filter(|_| !ids.is_empty()) else { return vec![] };
        let marked: std::collections::HashSet<&str> = ids.iter().map(String::as_str).collect();
        let mut held: HashMap<&str, usize> = HashMap::new();
        for paper in lib.papers.iter().chain(&lib.inbox).filter(|paper| marked.contains(paper.id.as_str())) {
            for tag in &paper.tags { *held.entry(tag).or_default() += 1 }
        }
        held.into_iter().filter(|(_, count)| *count == marked.len()).map(|(tag, _)| tag.to_string()).collect()
    }

    /// The tag Tab would take in 添加标签: the first one on offer while letters are being typed to find it.
    fn tag_completion(&self, cx: &App) -> Option<String> {
        let (lib, (name, ids)) = (self.lib.as_ref()?, self.tag_box()?);
        // Letters an input method is still composing are not yet a name to look for, and Tab is its key then.
        let (text, composing) = (name.read(cx).text(), name.read(cx).composing());
        if composing || typing(text, &lib.tags).is_empty() { return None }
        offered(text, &lib.tags, &self.tags_on_all(ids)).0.into_iter().next()
    }

    /// 添加标签's box changed: while there is a tag for Tab to take, the field hands that key over (`TextInput::choosing`).
    fn tag_typed(&mut self, cx: &mut Context<Self>) {
        let Some(Modal::TagPapers { name, .. }) = self.modal.as_ref() else { return };
        let (name, found) = (name.clone(), self.tag_completion(cx).is_some());
        name.update(cx, |input, _| input.choosing = found);
        self.modal_error.clear();
        cx.notify();
    }

    /// The library's tags under a box of tags (添加标签, a paper's own 标签 field), the most used first, to take with
    /// a click: those not written yet nor on every one of `ids` already, and only the ones holding the letters being
    /// typed. While letters are typed in 添加标签 the first is the one Tab takes, and says so. Past `OFFERED` of
    /// them a last line says how many more there are, as the sidebar does.
    pub(crate) fn tag_offers(&self, name: &Entity<TextInput>, ids: &[String], cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(lib) = self.lib.as_ref() else { return vec![] };
        let text = name.read(cx).text().to_string();
        let (offers, more) = offered(&text, &lib.tags, &self.tags_on_all(ids));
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

    /// What 添加标签's box holds that the library has no tag for yet, as a line under it: Enter makes these, so a
    /// name meant for a tag there is shows as new before it becomes a second spelling. Not while an input method
    /// composes: its letters are no name yet.
    pub(crate) fn tags_fresh(&self, name: &Entity<TextInput>, cx: &App) -> Option<String> {
        let fresh = fresh(name.read(cx).text(), &self.lib.as_ref()?.tags);
        if fresh.is_empty() || name.read(cx).composing() { return None }
        let names = named(&fresh);
        Some(if fresh.len() == 1 { tf!("{names}是新标签。", "{names} will be a new tag.") } else { tf!("{names}是新标签。", "{names} will be new tags.") })
    }

    /// The tags the papers of 去掉标签 hold, each with how many of them hold it; the ones chosen to go are struck out.
    pub(crate) fn untag_choices(&self, ids: &[String], chosen: &[String], cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(lib) = self.lib.as_ref() else { return vec![] };
        // Counted over every one of them, the ones judged 排除 too: they are in the list that was marked.
        let mut held: Vec<(String, usize)> = vec![];
        for tag in ids.iter().filter_map(|id| lib.paper(id)).flat_map(|paper| paper.tags.iter()) {
            match held.iter_mut().find(|(kept, _)| kept == tag) {
                Some((_, count)) => *count += 1,
                None => held.push((tag.clone(), 1)),
            }
        }
        held.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
        held.into_iter()
            .enumerate()
            .map(|(i, (tag, count))| {
                let going = chosen.contains(&tag);
                div()
                    .id(("untag-choice", i))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.))
                    .h(text_px(24.))
                    .px(px(9.))
                    .rounded(px(12.))
                    .border_1()
                    .text_size(text_px(12.))
                    .cursor_pointer()
                    .when(going, |d| d.bg(Theme::danger_soft()).border_color(Theme::danger_soft()).text_color(Theme::danger()))
                    .when(!going, |d| d.border_color(Theme::line_strong()).text_color(Theme::text_secondary()).hover(|s| s.bg(Theme::hover())))
                    .on_click(self.on(Cmd::ChooseUntag(tag.clone()), cx))
                    .child(div().when(going, |d| d.line_through()).child(tag))
                    .child(div().text_color(if going { Theme::danger() } else { Theme::text_tertiary() }).child(count.to_string()))
                    .into_any_element()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{fresh, offered, said, typing};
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
        // One paper, tagged where it is read, is not counted.
        assert_eq!(said(&tagged(1, 0)), "已加上标签「耗竭」。");
        assert_eq!(said(&tagged(0, 1)), "这篇已经有「耗竭」，没有改动。");
        assert_eq!(said(&Tagged { added: vec![], removed: vec!["耗竭".into()], papers: vec![paper("a")], unchanged: 0 }), "已去掉标签「耗竭」。");
    }

    #[test]
    fn the_tags_on_offer_are_the_ones_left_to_add() {
        let known: Vec<(String, usize)> = ["CAR-T", "耗竭", "综述", "机器学习", "机制"].iter().enumerate().map(|(i, tag)| (tag.to_string(), 9 - i)).collect();
        let all = |text: &str, on_all: &[&str]| offered(text, &known, &on_all.iter().map(|tag| tag.to_string()).collect::<Vec<_>>());
        assert_eq!(all("", &[]).0, ["CAR-T", "耗竭", "综述", "机器学习", "机制"]);
        // Written already, in whatever case, or on every paper marked: not offered again.
        assert_eq!(all("car-t, ", &["综述"]).0, ["耗竭", "机器学习", "机制"]);
        // The letters being typed narrow them; a finished entry does not.
        assert_eq!(all("综述, 机", &[]).0, ["机器学习", "机制"]);
        assert_eq!(all("机器学习", &[]).0, ["CAR-T", "耗竭", "综述", "机制"]);
        // Past the number shown, how many more there are.
        let many: Vec<(String, usize)> = (0..20).map(|i| (format!("tag-{i}"), 1)).collect();
        let (shown, more) = offered("", &many, &[]);
        assert_eq!((shown.len(), more), (super::OFFERED, 20 - super::OFFERED));
        let (shown, more) = offered("g-1", &many, &[]);
        assert_eq!((shown.len(), more), (11, 0));
    }

    #[test]
    fn what_is_written_and_no_tag_yet_is_new() {
        let known = vec![("CAR-T".to_string(), 3), ("耗竭".to_string(), 1)];
        assert_eq!(fresh("car-t, #耗竭", &known), Vec::<String>::new());
        assert_eq!(fresh("机器, car-t; 机器 ,  Machine  Learning", &known), ["机器", "Machine Learning"]);
        assert_eq!(fresh("", &known), Vec::<String>::new());
    }
}
