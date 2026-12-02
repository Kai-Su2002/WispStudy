//! 管理标签 (#508): the tags of one paper or of several marked ones, added and taken off in one dialog that stays
//! open while they are gone over. What is written or taken from the library's own stands at the top in the accent
//! until 确定; a tag to go is struck out where it is, and stays in sight to be let stay. Nothing is written before
//! 确定, and then all of it at once (`Workspace::tag_papers`), so the toast's 撤销 takes the whole of it back.

use crate::app::{Cmd, Workspace};
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::modal::Modal;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::collections::{HashMap, HashSet};
use wisp_core::filter;
use wisp_core::model::{Paper, clean_tag, settle_tags, split_list, tag_key};
use wisp_core::taglook::name_order;

/// How many of the tags the papers hold are drawn: a library's worth of imported keywords is found by typing, and
/// 全部去掉 is of all that match, drawn or not.
const HELD_DRAWN: usize = 300;

/// From this many tags in the library on the dialog keeps one height: typing narrows what it lists, and it would
/// otherwise grow and shrink around the pointer.
const STEADY_FROM: usize = 12;

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// What is in the box joins the tags to add (its +, and Enter while something is written).
    Write,
    /// A tag to add after all not.
    Unwrite(String),
    /// A tag the papers hold, clicked: to go, or to stay. True with Shift held: all from the one clicked before.
    Pick(String, bool),
    /// Every tag on show to go, or to stay.
    PickAll(bool),
    /// 确定.
    Done,
}

/// What the dialog is for and what was chosen in it.
pub struct TagForm {
    pub ids: Vec<String>,
    pub name: Entity<TextInput>,
    pub picks: Picks,
    /// The letters in the box found tags that were then chosen: they were a search, no tag to add. Until they change.
    pub searched: bool,
}

/// The tags the papers held as the dialog opened, and what is to become of them.
#[derive(Debug, Default)]
pub struct Picks {
    /// How many papers it is about.
    papers: usize,
    /// Each tag with how many of the papers hold it, by name.
    held: Vec<(String, usize)>,
    /// The tags to put on, in the order they were written.
    add: Vec<String>,
    /// The ones of `held` to go.
    going: HashSet<String>,
    /// The tag clicked last: Shift reaches from it.
    anchor: Option<String>,
}

/// The entry of a box of tags being written: what narrows the tags listed under it.
pub(crate) fn last_entry(text: &str) -> &str {
    text.rsplit([',', '，', ';', '；', '\n']).next().unwrap_or("").trim()
}

impl Picks {
    pub fn of<'a>(papers: impl Iterator<Item = &'a Paper>) -> Self {
        let (mut counts, mut count): (HashMap<&str, usize>, usize) = (HashMap::new(), 0);
        for paper in papers {
            count += 1;
            for tag in &paper.tags { *counts.entry(tag).or_default() += 1 }
        }
        let mut held: Vec<(String, usize)> = counts.into_iter().map(|(tag, count)| (tag.to_string(), count)).collect();
        held.sort_by_cached_key(|(tag, _)| (name_order(tag), tag.clone()));
        Picks { papers: count, held, ..Default::default() }
    }

    /// A tag to put on every one of the papers, spelt as the library spells it. One that was to go stays; one that
    /// all of them hold is there already.
    fn put(&mut self, tag: &str, known: &[(String, usize)]) {
        let Some(tag) = settle_tags(&[tag], known).pop() else { return };
        let key = tag_key(&tag);
        let mut on_all = false;
        for (held, count) in self.held.iter().filter(|(held, _)| tag_key(held) == key) {
            self.going.remove(held);
            on_all |= *count == self.papers;
        }
        if !on_all && !self.add.iter().any(|kept| tag_key(kept) == key) { self.add.push(tag) }
    }

    /// The tags held whose names have the words being typed, in their order.
    fn matching<'a>(&'a self, words: &'a str) -> impl Iterator<Item = &'a (String, usize)> {
        self.held.iter().filter(move |(tag, _)| words.is_empty() || filter::tag_matches(tag, words))
    }

    fn set(&mut self, tag: &str, go: bool) {
        if go {
            let key = tag_key(tag);
            self.add.retain(|kept| tag_key(kept) != key);
            self.going.insert(tag.to_string());
        } else {
            self.going.remove(tag);
        }
    }

    /// A click on a tag held: it goes, or stays. With `reach`, all from the one clicked before become as that one is.
    fn pick(&mut self, tag: &str, reach: bool, words: &str) {
        let shown: Vec<String> = self.matching(words).map(|(tag, _)| tag.clone()).collect();
        let at = |tag: &str| shown.iter().position(|kept| kept == tag);
        match self.anchor.as_deref().filter(|_| reach).and_then(at).zip(at(tag)) {
            Some((from, to)) => {
                let go = self.going.contains(&shown[from]);
                for tag in &shown[from.min(to)..=from.max(to)] { self.set(tag, go) }
            }
            None => self.set(tag, !self.going.contains(tag)),
        }
        self.anchor = Some(tag.to_string());
    }

    fn pick_all(&mut self, go: bool, words: &str) {
        let shown: Vec<String> = self.matching(words).map(|(tag, _)| tag.clone()).collect();
        for tag in &shown { self.set(tag, go) }
        self.anchor = None;
    }

    pub fn added(&self) -> &[String] {
        &self.add
    }

    /// The tags not to be offered: every one of the papers holds them, or they were just chosen to go.
    pub fn unoffered(&self) -> Vec<String> {
        self.held.iter().filter(|(tag, count)| *count == self.papers || self.going.contains(tag)).map(|(tag, _)| tag.clone()).collect()
    }

    /// The tags to go, in the order they are listed.
    fn goers(&self) -> Vec<String> {
        self.held.iter().filter(|(tag, _)| self.going.contains(tag)).map(|(tag, _)| tag.clone()).collect()
    }

    /// What 确定 will do, beside it.
    fn said(&self) -> Option<String> {
        match (self.add.len(), self.going.len()) {
            (0, 0) => None,
            (add, 0) => Some(tn!("加上 {n} 个标签", "Adds {n}", add, "tag")),
            (0, going) => Some(tn!("去掉 {n} 个标签", "Removes {n}", going, "tag")),
            (add, going) => Some(tf!("加上 {add} 个，去掉 {going} 个", "Adds {add}, removes {going}")),
        }
    }
}

impl Workspace {
    pub(crate) fn open_tag_form(&mut self, ids: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        // One pass over the library's papers, whatever the number marked. The ones judged 排除 count too: they can be marked.
        let marked: HashSet<&str> = ids.iter().map(String::as_str).collect();
        let picks = Picks::of(lib.papers.iter().chain(&lib.inbox).filter(|paper| marked.contains(paper.id.as_str())));
        self.modal_subscriptions.clear();
        self.modal_error.clear();
        let name = self.modal_input("输入标签，回车加上", "", false, window, cx);
        // Letters typed to find a tag: Tab takes the first one found (the field hands the key over while there is one).
        let typed = cx.subscribe_in(&name, window, |this, input, event: &InputEvent, window, cx| match event {
            InputEvent::Changed => {
                if let Some(Modal::TagPapers(form)) = this.modal.as_mut() { form.searched = false }
                this.tag_typed(cx);
            }
            InputEvent::Tab => if let Some(tag) = this.tag_completion(cx) { this.run_tagging(Cmd::OfferTag(tag), window, cx) },
            // With a tag for Tab the field keeps Esc to itself: there is no list to close first, so it is the dialog's.
            InputEvent::Cancel if input.read(cx).choosing => this.run(Cmd::CloseModal, window, cx),
            _ => {}
        });
        self.modal_subscriptions.push(typed);
        name.read(cx).focus(window);
        self.modal = Some(Modal::TagPapers(Box::new(TagForm { ids, name, picks, searched: false })));
        cx.notify();
    }

    pub(crate) fn run_tag_form(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        let known = self.lib.as_ref().map(|lib| lib.tags.clone()).unwrap_or_default();
        let Some(Modal::TagPapers(form)) = self.modal.as_mut() else { return };
        let (name, picks) = (form.name.clone(), &mut form.picks);
        let text = name.read(cx).text().to_string();
        match what {
            Do::Write | Do::Done => {
                // What was typed to find the tags chosen since is not a tag of its own, unless its + is pressed.
                if what == Do::Write || !form.searched { for tag in split_list(&text) { picks.put(&tag, &known) } }
                if what == Do::Done {
                    let (ids, add, going) = (form.ids.clone(), picks.add.clone(), picks.goers());
                    if add.is_empty() && going.is_empty() { return self.run(Cmd::CloseModal, window, cx) }
                    return self.tag_papers(ids, add, going, window, cx);
                }
                name.update(cx, |input, cx| {
                    input.set_text("", cx);
                    input.choosing = false;
                });
            }
            Do::Unwrite(tag) => picks.add.retain(|kept| *kept != tag),
            Do::Pick(tag, reach) => {
                form.searched = !last_entry(&text).is_empty();
                picks.pick(&tag, reach, last_entry(&text));
            }
            Do::PickAll(go) => {
                form.searched = !last_entry(&text).is_empty();
                picks.pick_all(go, last_entry(&text));
            }
        }
        // The keyboard stays with the box: the next tag is typed, or Enter ends it.
        name.read(cx).focus(window);
        self.modal_error.clear();
        cx.notify();
    }

    /// Enter in the box: what is written there joins the tags to add; with nothing written it is 确定. After a search
    /// it ends the search: the box is empty for the next one, and nothing is added or written.
    pub(crate) fn submit_tag_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Modal::TagPapers(form)) = self.modal.as_ref() else { return };
        if form.searched {
            let name = form.name.clone();
            name.update(cx, |input, cx| {
                input.set_text("", cx);
                input.choosing = false;
            });
            if let Some(Modal::TagPapers(form)) = self.modal.as_mut() { form.searched = false }
            return cx.notify();
        }
        let written = split_list(form.name.read(cx).text()).iter().any(|tag| !clean_tag(tag).is_empty());
        self.run_tag_form(if written { Do::Write } else { Do::Done }, window, cx);
    }

    /// A tag of the library taken under the box: it joins the tags to add, and the letters typed to find it go.
    pub(crate) fn offer_to_form(&mut self, tag: &str, window: &mut Window, cx: &mut Context<Self>) {
        let known = self.lib.as_ref().map(|lib| lib.tags.clone()).unwrap_or_default();
        let Some(Modal::TagPapers(form)) = self.modal.as_mut() else { return };
        form.picks.put(tag, &known);
        let name = form.name.clone();
        name.update(cx, |input, cx| {
            let kept = input.text().len() - input.text().rsplit([',', '，', ';', '；', '\n']).next().map_or(0, str::len);
            let before = input.text()[..kept].to_string();
            input.set_text(&before, cx);
            input.choosing = false;
        });
        name.read(cx).focus(window);
        self.modal_error.clear();
        cx.notify();
    }

    pub(crate) fn render_tag_form(&self, form: &TagForm, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let picks = &form.picks;
        let (text, composing) = (form.name.read(cx).text().to_string(), form.name.read(cx).composing());
        let words = if composing { "" } else { last_entry(&text) };
        let known: &[(String, usize)] = self.lib.as_ref().map_or(&[], |lib| &lib.tags);
        let chip = |id: (&'static str, usize)| div().id(id).flex().flex_none().items_center().gap(px(6.)).max_w_full().h(text_px(24.)).px(px(9.)).rounded(px(12.)).border_1().text_size(text_px(12.)).cursor_pointer();
        let row = || div().flex().flex_wrap().gap(px(6.));

        // What will be put on, in the accent, right under the box. One the library has not had says so: a name meant
        // for a tag there is shows before it becomes a second spelling.
        let added: Vec<AnyElement> = picks.add.iter().enumerate().map(|(i, tag)| {
            let fresh = !known.iter().any(|(kept, _)| kept == tag);
            chip(("tag-added", i))
                .bg(Theme::accent_soft())
                .border_color(Theme::accent())
                .text_color(Theme::accent())
                .hover(|s| s.opacity(0.8))
                .on_click(self.on(Cmd::TagForm(Do::Unwrite(tag.clone())), cx))
                .child(div().min_w_0().truncate().child(tag.clone()))
                .when(fresh, |d| d.child(div().flex_none().text_size(text_px(11.)).opacity(0.75).child(t("新标签"))))
                .child(ui::icon("x", 11., Theme::accent()))
                .into_any_element()
        }).collect();

        let shown: Vec<&(String, usize)> = picks.matching(words).collect();
        let (matched, staying) = (shown.len(), shown.iter().any(|(tag, _)| !picks.going.contains(tag)));
        let held: Vec<AnyElement> = shown.into_iter().take(HELD_DRAWN).enumerate().map(|(i, (tag, count))| {
            let going = picks.going.contains(tag);
            let picked = tag.clone();
            chip(("tag-held", i))
                .when(going, |d| d.bg(Theme::danger_soft()).border_color(Theme::danger_soft()).text_color(Theme::danger()))
                .when(!going, |d| d.border_color(Theme::line_strong()).text_color(Theme::text_secondary()).hover(|s| s.bg(Theme::hover())))
                .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| this.run(Cmd::TagForm(Do::Pick(picked.clone(), ev.modifiers().shift)), window, cx)))
                .child(div().min_w_0().truncate().when(going, |d| d.line_through()).child(tag.clone()))
                // Of several papers, how many hold it; one paper holds what it holds.
                .when(picks.papers > 1, |d| d.child(div().flex_none().text_color(if going { Theme::danger() } else { Theme::text_tertiary() }).child(count.to_string())))
                .into_any_element()
        }).collect();
        let undrawn = matched - held.len();
        let offers = self.tag_offers(&form.name, words, &picks.unoffered(), &picks.add, cx);
        let quiet = |text: String| div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(text);

        let steady = known.len().max(picks.held.len()) > STEADY_FROM;
        let written = !clean_tag(&text).is_empty();
        ui::dialog(540.)
            .when(steady, |d| d.h(px(520.)))
            .child(ui::dialog_title(if form.ids.len() == 1 { t("管理标签").to_string() } else { tn!("管理 {n} 篇文献的标签", "Tags of {n}", form.ids.len(), "paper") }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap(px(10.))
                    .px(px(20.))
                    .pt(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().flex_1().min_w_0().child(ui::field(&form.name, window, cx)))
                            .child(ui::tool_button("tag-write", "plus", t("加上写的标签（回车）")).when(!written, |d| d.opacity(0.4)).on_click(self.on(Cmd::TagForm(Do::Write), cx))),
                    )
                    .when(!added.is_empty(), |d| d.child(row().id("tags-added").max_h(px(120.)).overflow_y_scroll().children(added))),
            )
            .child(
                div()
                    .id("modal-body")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap(px(8.))
                    .px(px(20.))
                    .py(px(12.))
                    .when(!picks.held.is_empty(), |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_none()
                                .items_center()
                                .justify_between()
                                .child(ui::caption(if words.is_empty() { tf!("已有标签 · {matched}", "Tags now · {matched}") } else { tf!("已有标签 · 找到 {matched} 个", "Tags now · {matched} found") }))
                                // Of what is listed: typed letters narrow what the button takes off.
                                .when(matched > 1, |d| d.child(div().id("tags-all").text_size(text_px(12.)).text_color(if staying { Theme::danger() } else { Theme::text_secondary() }).cursor_pointer().hover(|s| s.opacity(0.75)).on_click(self.on(Cmd::TagForm(Do::PickAll(staying)), cx)).child(if !staying { t("全部留下").to_string() } else if words.is_empty() { t("全部去掉").to_string() } else { tf!("去掉这 {matched} 个", "Remove these {matched}") }))),
                        )
                        .when(matched > 0, |d| d.child(row().flex_none().children(held).when(undrawn > 0, |d| d.child(div().flex().flex_none().items_center().h(text_px(24.)).child(quiet(tn!("还有 {n} 个标签，输入以查找", "{n} not listed: type to find one", undrawn, "tag")))))))
                    })
                    .when(!offers.is_empty(), |d| d.child(ui::caption(t("文献库里的其他标签")).when(!picks.held.is_empty(), |d| d.mt(px(8.)))).child(row().flex_none().children(offers)))
                    .child(ui::error_line(&self.modal_error)),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.))
                    .px(px(20.))
                    .py(px(14.))
                    // What will be done, said where it is agreed to; before anything is chosen, how the tags held are.
                    .child(div().flex_1().min_w_0().child(match picks.said() {
                        Some(said) => quiet(said).text_color(Theme::text_secondary()),
                        None => quiet(if picks.held.is_empty() { String::new() } else { t("点已有的标签去掉它，再点留下；按住 Shift 选一段").to_string() }),
                    }))
                    .child(ui::secondary_button("modal-cancel", t("取消")).on_click(self.on(Cmd::CloseModal, cx)))
                    .child(ui::primary_button("modal-ok", t("确定")).on_click(self.on(Cmd::TagForm(Do::Done), cx))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Picks, last_entry};
    use wisp_core::model::Paper;

    fn picks(papers: &[&[&str]]) -> Picks {
        let papers: Vec<Paper> = papers.iter().map(|tags| Paper { tags: tags.iter().map(|tag| tag.to_string()).collect(), ..Default::default() }).collect();
        Picks::of(papers.iter())
    }

    fn names(picks: &Picks) -> Vec<&str> {
        picks.held.iter().map(|(tag, _)| tag.as_str()).collect()
    }

    #[test]
    fn the_tags_held_are_by_name_with_their_counts() {
        let picks = picks(&[&["综述", "b"], &["b", "A"]]);
        assert_eq!((names(&picks), picks.held[1].1, picks.unoffered()), (vec!["A", "b", "综述"], 2, vec!["b".to_string()]));
    }

    #[test]
    fn a_click_strikes_out_and_shift_reaches() {
        let mut p = picks(&[&["a", "b", "c", "d", "e"]]);
        p.pick("b", false, "");
        p.pick("d", true, "");
        assert_eq!(p.goers(), ["b", "c", "d"]);
        // Back with Shift from one let stay: all between stay.
        p.pick("d", false, "");
        p.pick("b", true, "");
        assert!(p.goers().is_empty());
        // Shift with nothing clicked before is a click.
        let mut p = picks(&[&["a", "b", "c"]]);
        p.pick("c", true, "");
        assert_eq!(p.goers(), ["c"]);
    }

    #[test]
    fn all_is_of_what_the_words_leave() {
        let mut p = picks(&[&["Zotero/a", "Zotero/b", "综述"]]);
        p.pick_all(true, "zotero");
        assert_eq!(p.goers(), ["Zotero/a", "Zotero/b"]);
        // A reach does not go over what is not listed.
        p.pick_all(false, "");
        p.pick("Zotero/a", false, "o/");
        p.pick("Zotero/b", true, "o/");
        assert_eq!(p.goers(), ["Zotero/a", "Zotero/b"]);
    }

    #[test]
    fn a_tag_written_is_spelt_as_the_library_has_it_and_kept_from_going() {
        let known = vec![("CAR-T".to_string(), 3), ("综述".to_string(), 2)];
        let mut p = picks(&[&["综述"], &["综述", "根"]]);
        p.put("car-t", &known);
        p.put("# CAR-T ", &known);
        p.put("新的", &known);
        assert_eq!(p.add, ["CAR-T", "新的"]);
        // All of them hold it: nothing to add; struck out before, it stays.
        p.pick("综述", false, "");
        p.put("综述", &known);
        assert_eq!((p.add.len(), p.goers().len()), (2, 0));
        // On one of the two: put on both. Struck out after, it is not added either.
        p.put("根", &known);
        assert_eq!(p.add.len(), 3);
        p.pick("根", false, "");
        assert_eq!((p.add.len(), p.goers()), (2, vec!["根".to_string()]));
    }

    #[test]
    fn the_last_entry_is_the_one_being_written() {
        assert_eq!((last_entry("综述, 机"), last_entry("综述，"), last_entry(" 耗 ")), ("机", "", "耗"));
    }
}
