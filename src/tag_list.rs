//! The tags in a library's sidebar: a tree read off their names (`filter::tag_tree`, made in `Library::reload`), in
//! the order, with the ones kept at the top and in the colours of `LibraryInfo::tag_look` (#508). A row narrows the
//! list to its tag; the box at its left, seen under the pointer, adds it to the ones chosen. The list is as tall as
//! its upper edge is dragged to (`Settings::tags_height`), or folded to its caption (`Settings::tags_folded`).

use crate::app::{Cmd, Edge, FilterKey, Library, MenuItem, MenuKind, Page, Workspace};
use crate::i18n::t;
use crate::theme::{self, Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::ops::Range;
use std::rc::Rc;
use wisp_core::filter;
use wisp_core::taglook::TagLook;

/// The search beside the caption shows past this many tags.
const FIND_FROM: usize = 12;
/// How far a row of the tree stands in from the row it is under.
const STEP: f32 = 14.;
/// The least the tags have, and what the rows over them keep however far the edge is pulled up.
const TAGS_MIN: f32 = 80.;
const NAV_MIN: f32 = 96.;

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// The most used first, or by name.
    ByCount(bool),
    /// A tag to the top of its branch, or let go from there.
    Pin(String, bool),
    /// A colour for a tag, by a key of `libraries::COLORS`; empty takes it away.
    Paint(String, String),
    /// The list folded to its caption, or back.
    Fold,
}

/// The tags' edge as it was when the pointer took it: where the pointer was, how tall the tags were, how tall they
/// are by themselves, with every row over them in sight, and how tall they can become.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TagsDrag {
    y: f32,
    from: f32,
    natural: f32,
    most: f32,
}

impl TagsDrag {
    /// The height kept for a pointer at `y`: 0, which is the room that is left over, until the tags take some of the
    /// rows' over them. There is nothing to gain below that: the room would stand empty.
    fn height(&self, y: f32) -> f32 {
        let height = (self.from + self.y - y).min(self.most);
        if height <= self.natural + 4. { 0. } else { height }
    }
}

/// The colour a tag is written in and the ground of its chip: its own, or the library's.
pub(crate) fn ink(look: &TagLook, tag: &str) -> (Hsla, Hsla) {
    look.color(tag).map_or_else(|| (Theme::accent(), Theme::accent_soft()), |color| { let own = theme::accent_of(color); (own.strong(), own.soft()) })
}

/// The name of a colour of `libraries::COLORS`.
pub(crate) fn color_name(key: &str) -> &'static str {
    match key { "blue" => t("蓝色"), "green" => t("绿色"), "amber" => t("琥珀色"), "rose" => t("玫红色"), "violet" => t("紫色"), "teal" => t("青色"), _ => t("灰色") }
}

impl Library {
    /// The rows of the tree the sidebar lists, by their place in it: what is unfolded, or what the words typed find.
    fn tags_listed(&self, words: &str) -> Vec<usize> {
        if words.trim().is_empty() { filter::tag_rows(&self.tag_tree, |node| self.tags_open.contains(&node.key)) } else { filter::tag_hits(&self.tag_tree, words) }
    }

    /// A tag chosen from elsewhere (a paper's row, a mention) is seen in the list: what it stands under unfolds, and
    /// the list goes to it where it is out of sight.
    pub(crate) fn show_tag(&mut self, tag: &str, cx: &App) {
        self.tags_open.extend(filter::branches_above(tag));
        let key = filter::branch_key(tag);
        let rows = self.tags_listed(self.tag_find.read(cx).text());
        if let Some(row) = rows.iter().position(|&at| self.tag_tree[at].key == key) { self.tags_scroll.scroll_to_item(row, ScrollStrategy::Center) }
    }
}

impl Workspace {
    pub(crate) fn run_tag_list(&mut self, what: Do, cx: &mut Context<Self>) {
        if what == Do::Fold {
            self.settings.tags_folded = !self.settings.tags_folded;
            self.save_settings(cx);
            return cx.notify();
        }
        let Some(lib) = self.lib.as_mut() else { return };
        let look = &mut lib.info.tag_look;
        match what {
            Do::ByCount(by_count) => look.by_count = by_count,
            Do::Pin(tag, top) => look.pin(&tag, top),
            Do::Paint(tag, color) => look.paint(&tag, &color),
            Do::Fold => {}
        }
        lib.tag_tree = filter::tag_tree(&lib.papers, &lib.info.tag_look);
        if let Err(err) = wisp_core::libraries::save(&lib.info) { self.fail(format!("{err:#}"), cx) }
        cx.notify();
    }

    /// 按名称 or 按篇数.
    pub(crate) fn tag_order_menu(&self) -> Vec<MenuItem> {
        let by_count = self.lib.as_ref().is_some_and(|lib| lib.info.tag_look.by_count);
        [(t("按名称排序"), false), (t("按篇数排序"), true)].into_iter().map(|(label, value)| MenuItem { label: label.into(), checked: by_count == value, note: None, cmd: Cmd::TagList(Do::ByCount(value)) }).collect()
    }

    /// The colours in a tag's menu, as a row of swatches: a click gives the tag one, the first takes it away.
    pub(crate) fn render_tag_colors(&self, tag: &str, cx: &mut Context<Self>) -> AnyElement {
        let now = self.lib.as_ref().and_then(|lib| lib.info.tag_look.color(tag)).unwrap_or("").to_string();
        let swatch = |key: &str, name: String, cx: &mut Context<Self>| {
            div()
                .id(SharedString::from(format!("tag-color-{key}")))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(24.))
                .rounded_full()
                .cursor_pointer()
                .hover(|s| s.bg(Theme::hover()))
                .when(now == key, |d| d.border_2().border_color(Theme::text_secondary()))
                .tooltip(ui::tip(name))
                .on_click(self.on(Cmd::TagList(Do::Paint(tag.to_string(), key.to_string())), cx))
        };
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(px(1.))
            .px(px(6.))
            .py(px(3.))
            .child(swatch("", t("不用颜色").to_string(), cx).child(div().size(px(13.)).rounded_full().border_1().border_color(Theme::line_strong())))
            .children(theme::ACCENTS.iter().map(|accent| swatch(accent.key, color_name(accent.key).to_string(), cx).child(div().size(px(13.)).rounded_full().bg(accent.strong()))))
            // The person's own colours (`own_colors.rs`), after the app's; a tag already in one that left the palette keeps it, and shows it here.
            .children(self.settings.palette.iter().map(String::as_str).chain((!now.is_empty() && now.starts_with('#') && !self.settings.palette.contains(&now)).then_some(now.as_str())).map(|own| swatch(own, own.to_string(), cx).child(div().size(px(13.)).rounded_full().bg(theme::accent_of(own).strong()))))
            .into_any_element()
    }

    /// The upper edge of the tags is being dragged.
    pub(crate) fn drag_tags(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.resizing != Some(Edge::Tags) { return }
        if event.pressed_button != Some(MouseButton::Left) { return self.end_drag(cx) }
        let Some(drag) = self.lib.as_ref().and_then(|lib| lib.tags_drag) else { return self.end_drag(cx) };
        let height = drag.height(f32::from(event.position.y));
        if (height - self.settings.tags_height).abs() < 0.5 { return }
        self.settings.tags_height = height;
        cx.notify();
    }

    /// The rows of pages over the tags: whole while the tags have what is left over, else in what the tags leave them, scrolled.
    pub(crate) fn render_sidebar_nav(&self, groups: Vec<Div>) -> AnyElement {
        let Some(lib) = self.lib.as_ref() else { return div().into_any_element() };
        let taken = self.settings.tags_height > 0. && !self.settings.tags_folded;
        div().id("library-nav").flex().flex_col().gap(px(10.)).track_scroll(&lib.nav_scroll).when(taken, |d| d.flex_1().min_h(px(NAV_MIN)).overflow_y_scroll()).when(!taken, |d| d.flex_none()).children(groups).into_any_element()
    }

    pub(crate) fn render_tags(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(lib) = self.lib.as_ref() else { return div().into_any_element() };
        let (folded, height) = (self.settings.tags_folded, self.settings.tags_height);
        let words = lib.tag_find.read(cx).text().to_string();
        let finding = !words.trim().is_empty();
        let rows = Rc::new(if folded { vec![] } else { lib.tags_listed(&words) });
        let on_papers = lib.page == Page::Papers;
        let set = on_papers && !(lib.filters.tags.is_empty() && lib.filters.not_tags.is_empty());
        let find_focused = lib.tag_find.focus_handle(cx).is_focused(window);
        let menu_open = self.menu.as_ref().is_some_and(|menu| menu.kind == MenuKind::TagOrder);
        // Out of sight until the pointer is over the tags; their places are kept, so nothing moves when they show.
        let find = (!folded && (lib.tags.len() > FIND_FROM || finding)).then(|| {
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(5.))
                .h(text_px(24.))
                .px(px(6.))
                .rounded(px(6.))
                .text_size(text_px(12.))
                .bg(Theme::bg_sunken())
                .border_1()
                .border_color(if find_focused { Theme::accent() } else { Theme::bg_sunken() })
                .when(!find_focused && !finding, |d| d.opacity(0.).group_hover("tags-area", |s| s.opacity(1.)))
                .child(ui::icon("search", 13., Theme::text_tertiary()))
                .child(div().flex().flex_1().min_w_0().child(lib.tag_find.clone()))
                .when(finding, |d| d.child(ui::ghost_button("tags-find-clear", Some("x"), None).h(text_px(18.)).min_w(px(18.)).on_click(self.on(Cmd::FindTag, cx))))
        });
        let spread = find.is_none();
        let order = (!folded && lib.tag_tree.len() > 1).then(|| {
            ui::ghost_button("tags-order", Some("sort-down"), None).h(text_px(24.)).min_w(text_px(24.)).when(!menu_open, |d| d.opacity(0.).group_hover("tags-area", |s| s.opacity(1.))).tooltip(ui::tip(t("标签的顺序"))).on_click(self.on_menu(MenuKind::TagOrder, cx))
        });
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .h(text_px(28.))
            .pr(px(2.))
            // The caption folds the list. Its arrow hangs in the margin, so the caption stands where the rows' icons do, and is quiet while the list is there; the caption is lit where a tag chosen is folded away.
            .child(
                div()
                    .id("tags-head")
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(1.))
                    .h_full()
                    .ml(px(-5.))
                    .pr(px(4.))
                    .cursor_pointer()
                    .tooltip(ui::tip(if folded { t("展开标签") } else { t("收起标签") }))
                    .on_click(self.on(Cmd::TagList(Do::Fold), cx))
                    .child(div().when(!folded, |d| d.opacity(0.).group_hover("tags-area", |s| s.opacity(1.))).child(ui::icon(if folded { "chevron-right" } else { "chevron-down" }, 12., if folded && set { Theme::accent() } else { Theme::text_tertiary() })))
                    .child(ui::caption(t("标签")).when(folded && set, |d| d.text_color(Theme::accent())))
                    .when(folded && !lib.tags.is_empty(), |d| d.child(ui::caption(lib.tags.len().to_string()).pl(px(4.)))),
            )
            .children(find)
            .when(spread, |d| d.child(div().flex_1()))
            .children(order)
            // While tags are chosen or excluded, 清除 lets them all go.
            .when(set, |d| d.child(div().id("tags-clear").flex_none().px(px(4.)).text_size(text_px(11.)).text_color(Theme::text_tertiary()).cursor_pointer().hover(|s| s.text_color(Theme::text_secondary())).on_click(self.on(Cmd::SetFilter(FilterKey::Tag, String::new()), cx)).child(t("清除"))));
        let list = if folded {
            None
        } else if rows.is_empty() {
            Some(div().px(px(8.)).py(px(4.)).text_size(text_px(12.)).text_color(Theme::text_placeholder()).child(if finding { tf!("没有含「{}」的标签", "No tag holds “{}”", words.trim()) } else { t("编辑文献时添加标签").to_string() }).into_any_element())
        } else {
            let listed = rows.clone();
            Some(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(uniform_list("tags", rows.len(), cx.processor(move |this, range: Range<usize>, _, cx| this.render_tag_rows(&listed, range, finding, cx))).track_scroll(lib.tags_scroll.clone()).flex_1())
                    // In the sidebar's margin, beside the numbers and not over them.
                    .child(div().absolute().top_0().bottom_0().right(px(-7.)).w(px(8.)).child(crate::scrollbar::scrollbar("tags-bar", lib.tags_scroll.clone())))
                    .into_any_element(),
            )
        };
        div()
            .relative()
            .group("tags-area")
            .flex()
            .flex_col()
            .gap(px(2.))
            .when(folded, |d| d.flex_none())
            .when(!folded && height <= 0., |d| d.flex_1().min_h(px(TAGS_MIN)))
            .when(!folded && height > 0., |d| d.flex_shrink().h(px(height)).min_h(px(TAGS_MIN)))
            .child(head)
            .children(list)
            .when(!folded && !rows.is_empty(), |d| d.child(self.render_tags_edge(cx)))
            .into_any_element()
    }

    /// The band over the caption that is held to give the tags more room or less; clicked twice they have what is left over.
    fn render_tags_edge(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let held = self.resizing == Some(Edge::Tags);
        div()
            .id("tags-edge")
            .group("tags-edge")
            .absolute()
            .top(px(-8.))
            .left_0()
            .w_full()
            .h(px(8.))
            .flex()
            .flex_col()
            .justify_center()
            .cursor_row_resize()
            .occlude()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                if event.click_count >= 2 {
                    this.resizing = None;
                    this.settings.tags_height = 0.;
                    this.save_settings(cx);
                } else if let Some(lib) = this.lib.as_mut() {
                    // The caption's row and the gap under it, then the list: as tall as they were drawn.
                    let from = f32::from(lib.tags_scroll.0.borrow().base_handle.bounds().size.height + text_px(28.)) + 2.;
                    let (nav, hidden) = (f32::from(lib.nav_scroll.bounds().size.height), f32::from(lib.nav_scroll.max_offset().height));
                    let hidden = if this.settings.tags_height > 0. { hidden } else { 0. };
                    lib.tags_drag = Some(TagsDrag { y: f32::from(event.position.y), from, natural: from - hidden, most: from + (nav - NAV_MIN).max(0.) });
                    this.resizing = Some(Edge::Tags);
                }
                cx.notify();
            }))
            // A tap is over before the layer that follows the pointer is drawn: the edge hears the end of it itself.
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| this.end_drag(cx)))
            .child(div().h(px(2.)).w_full().when(held, |d| d.bg(Theme::accent())).when(!held, |d| d.group_hover("tags-edge", |s| s.bg(Theme::accent().opacity(0.5)))))
    }

    /// Chosen (all must be held) a row is lit and ticked; excluded it is struck through, quiet, and a click lets it go.
    /// Its number is then how many papers it hides. A parent stands for its branch in all of this.
    fn render_tag_rows(&self, rows: &[usize], range: Range<usize>, finding: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(lib) = self.lib.as_ref() else { return vec![] };
        let on_papers = lib.page == Page::Papers;
        let look = &lib.info.tag_look;
        // Where the names branch, a column for the arrows stands before the boxes; a library of flat tags has none.
        let arrows = if !finding && lib.tag_tree.iter().any(|node| node.parent) { STEP } else { 0. };
        rows.get(range).unwrap_or(&[]).iter().filter_map(|&at| lib.tag_tree.get(at)).map(|node| {
            let count = lib.counts.tag(&node.path);
            let (active, excluded) = (on_papers && lib.filters.chosen(&node.path), on_papers && lib.filters.excluded(&node.path));
            // Found by its words a tag is a row by itself: its own name, then quietly what it stands under.
            let (label, above) = if finding { filter::tag_place(&node.path) } else { (node.label.clone(), String::new()) };
            let (parent, left) = (node.parent && !finding, if finding { 0. } else { STEP * node.depth as f32 });
            let open = parent && lib.tags_open.contains(&node.key);
            // Folded over a tag that is chosen or excluded, the arrow is lit: the choice is in there.
            let within = parent && !open && !active && !excluded && on_papers && lib.filters.set_under(&node.path);
            let own = look.color(&node.path).map(|color| theme::accent_of(color).strong());
            let clicked = node.path.clone();
            let group = SharedString::from(format!("tag-{}", node.key));
            let dot = match (excluded, own) {
                (true, _) => div().w(px(6.)).h(px(1.5)).rounded_full().bg(Theme::text_tertiary()),
                (_, Some(own)) => div().size(px(8.)).rounded_full().bg(own),
                _ => div().size(px(6.)).rounded_full().bg(Theme::text_placeholder()),
            };
            let square = || div().flex().items_center().justify_center().size(px(14.)).rounded(px(4.)).border_1();
            // The box over the dot: there under the pointer, and filled while the tag is chosen.
            let tick = div()
                .id("tick")
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .w(px(14.))
                .h_full()
                .tooltip(ui::tip(if active { t("不再要求这个标签").to_string() } else if excluded { t("取消排除").to_string() } else { tf!("同时要有这个标签（{}），{}排除", "Also require this tag ({}); {} to exclude", crate::context::held_click(false), crate::context::held_click(true)) }))
                .on_click(self.on_alone(Cmd::ClickTag(node.path.clone(), true), cx))
                .when(active, |d| d.child(square().bg(Theme::accent()).border_color(Theme::accent()).child(ui::icon("check", 10., Theme::on_accent()))))
                .when(!active, |d| {
                    d.child(dot.group_hover(group.clone(), |s| s.opacity(0.)))
                        .child(div().absolute().inset_0().flex().items_center().justify_center().opacity(0.).group_hover(group.clone(), |s| s.opacity(1.)).child(square().bg(Theme::bg_body()).border_color(own.unwrap_or(Theme::text_placeholder()))))
                });
            div()
                .id(group.clone())
                .group(group)
                .relative()
                .flex()
                .items_center()
                .gap(px(4.))
                .w_full()
                .h(text_px(28.))
                .pl(px(4. + arrows + left))
                .pr(px(8.))
                .rounded(px(6.))
                .cursor_pointer()
                .when(active, |d| d.bg(Theme::accent_soft()).text_color(Theme::accent()))
                .when(!active, |d| d.hover(|s| s.bg(Theme::hover())))
                .when(excluded, |d| d.text_color(Theme::text_tertiary()))
                // Alone a click chooses just this tag; ⌘ / Ctrl adds it to those chosen, as the box does, ⌥ / Alt excludes it.
                .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                    let held = ev.modifiers();
                    this.run(if held.alt { Cmd::ExcludeTag(clicked.clone()) } else { Cmd::ClickTag(clicked.clone(), held.secondary()) }, window, cx)
                }))
                .on_mouse_down(MouseButton::Right, self.on_context(MenuKind::Tag(node.path.clone()), cx))
                .when(parent, |d| d.child(
                    div()
                        .id("fold")
                        .absolute()
                        .left(px(left))
                        .top_0()
                        .h_full()
                        .w(px(4. + STEP))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(ui::icon(if open { "chevron-down" } else { "chevron-right" }, 12., if active || within { Theme::accent() } else { Theme::text_tertiary() }))
                        .on_click(self.on_alone(Cmd::FoldTag(node.key.clone()), cx)),
                ))
                .child(tick)
                .child(div().flex().flex_1().min_w_0().gap(px(6.)).child(div().flex_shrink().min_w_0().truncate().when(excluded, |d| d.line_through()).child(label)).when(!above.is_empty(), |d| d.child(div().flex_1().min_w_0().truncate().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(above))))
                // Why it stands over the others.
                .when(look.pinned.contains(&node.key) && !finding, |d| d.child(ui::icon("pin", 11., Theme::text_placeholder())))
                .child(div().flex_none().text_size(text_px(12.)).text_color(if count == 0 || excluded { Theme::text_placeholder() } else { Theme::text_tertiary() }).child(count.to_string()))
                .into_any_element()
        }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::TagsDrag;

    #[test]
    fn the_tags_take_room_only_from_the_rows_over_them() {
        // 300 tall as they are, every row over them in sight; up to 200 more can be had.
        let drag = TagsDrag { y: 500., from: 300., natural: 300., most: 500. };
        assert_eq!((drag.height(400.), drag.height(100.)), (400., 500.));
        // Down from there would leave the room empty: they have what is left over.
        assert_eq!((drag.height(600.), drag.height(498.)), (0., 0.));
        // Pulled up before, 100 of the rows over them hidden: back down to where nothing is.
        let drag = TagsDrag { y: 400., from: 400., natural: 300., most: 500. };
        assert_eq!((drag.height(450.), drag.height(520.)), (350., 0.));
    }
}
