//! Leafing through 收藏 (#458): the dialog of a figure or of a passage goes on to the one before or after it
//! without being closed, by the two arrows in its title or by ← and →, through the list its page shows (as it is
//! searched and narrowed to a tag, in that order). What the dialog shows is made larger and smaller with ⌘ / Ctrl
//! and the wheel, or with the keys that size a PDF: a figure's picture (`figures.rs`), a passage's words
//! (`excerpts.rs`). The number in the title says how large, and a click on it puts the size back.
//!
//! What was changed in the dialog is kept before it goes on: leafing is not a way to lose what was typed.

use crate::app::{Cmd, Modal, Page, Workspace};
use crate::context::Nav;
use crate::i18n::t;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use wisp_core::excerpt::METHOD;

/// Where a dialog's thing stands in the list its page shows: its place counted from 0, how many the list
/// holds, and the ones on either side of it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Place {
    pub at: usize,
    pub of: usize,
    pub before: Option<String>,
    pub after: Option<String>,
}

/// The place of `id` among `ids`, the list in the order its page shows it. `None` when the list does not hold it.
pub(crate) fn place(ids: &[&str], id: &str) -> Option<Place> {
    let at = ids.iter().position(|other| *other == id)?;
    Some(Place { at, of: ids.len(), before: at.checked_sub(1).map(|at| ids[at].to_string()), after: ids.get(at + 1).map(|id| id.to_string()) })
}

/// A size after the wheel or a key changed it by `by` times, kept within `(least, most)`.
pub(crate) fn zoomed(zoom: f32, by: f32, (least, most): (f32, f32)) -> f32 {
    (zoom * by).clamp(least, most)
}

/// A size as the title says it. 100 is the size the dialog opened at.
pub(crate) fn percent(zoom: f32) -> u32 {
    (zoom * 100.).round() as u32
}

/// How much a press of the keys that size a PDF changes a dialog's size by.
const KEY_STEP: f32 = 1.2;

impl Workspace {
    /// Where the thing of the dialog on show stands in its page's list. Only a thing kept, looked at over the page
    /// that lists it: a figure opened from a PDF's page or from 写作's 资料库, and a passage opened from a
    /// conversation, have no list behind them.
    pub(crate) fn leaf_place(&self, cx: &App) -> Option<Place> {
        let lib = self.lib.as_ref()?;
        match self.modal.as_ref()? {
            Modal::Figure(form) if form.leafs() && lib.page == Page::Figures => place(&lib.gallery.listed(&lib.papers, cx), form.id.as_deref()?),
            Modal::Excerpt(form) if lib.page == (if form.kind == METHOD { Page::Methods } else { Page::Intros }) => place(&lib.excerpts.listed(&form.kind, &lib.papers, cx), form.id.as_deref()?),
            _ => None,
        }
    }

    /// `Cmd::Leaf`: the dialog goes on to the one after its thing in the list, or back to the one before. What was
    /// changed in it is kept first, as 保存 keeps it; when that fails the dialog stays and says why.
    pub(crate) fn leaf(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        // Read before anything is kept: keeping may move the thing in its list, or out of what is searched for.
        let Some(place) = self.leaf_place(cx) else { return };
        let Some(to) = (if forward { place.after } else { place.before }) else { return };
        let row = if forward { place.at + 1 } else { place.at - 1 };
        // A passage's kind; none for a figure.
        let kind = match self.modal.as_ref() {
            Some(Modal::Excerpt(form)) => Some(form.kind.clone()),
            _ => None,
        };
        if (kind.is_none() && self.figure_unsaved(cx)) || (kind.is_some() && self.excerpt_unsaved(cx)) {
            let kept = if kind.is_none() { self.keep_figure(window, cx) } else { self.keep_excerpt(cx) };
            if !kept { return cx.notify() }
            self.say(t("修改已保存"), cx);
        }
        // The page under the dialog follows, so that the dialog closed leaves the list where the leafing ended.
        match kind {
            None => {
                self.run(Cmd::OpenFigure(to), window, cx);
                if let Some(lib) = self.lib.as_ref() { lib.gallery.scroll.scroll_to_item(row / lib.gallery.columns.max(1), ScrollStrategy::Center) }
            }
            Some(kind) => {
                self.run(Cmd::Excerpt(crate::excerpts::Do::Open(to)), window, cx);
                if let Some(lib) = self.lib.as_ref() { lib.excerpts.shelf(&kind).scroll.scroll_to_item(row, ScrollStrategy::Center) }
            }
        }
        // The keyboard stays with the window: the next ← or → leafs again.
        window.focus(&self.focus);
        cx.notify();
    }

    /// ← and → while a dialog that leafs is open and no field has the keyboard (a field hears its own arrows first).
    pub(crate) fn leaf_nav(&mut self, nav: Nav, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !matches!(nav, Nav::Left | Nav::Right) || !matches!(self.modal, Some(Modal::Figure(_) | Modal::Excerpt(_))) { return false }
        self.leaf(nav == Nav::Right, window, cx);
        true
    }

    /// The size of what the dialog on show is looked at in, `by` times what it is; `None` puts it back as it opened.
    /// `at` is where in the window the pointer is, which a picture keeps under it. `false` when no dialog
    /// on show has a size.
    pub(crate) fn zoom_dialog(&mut self, by: Option<f32>, at: Option<Point<Pixels>>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let figure = match self.modal.as_ref() {
            Some(Modal::Figure(form)) if form.zooms() => true,
            Some(Modal::Excerpt(_)) => false,
            _ => return false,
        };
        let taken = if figure { self.zoom_figure(by, at, window) } else { self.zoom_excerpt(by) };
        if taken { cx.notify() }
        true
    }

    /// The keys that size a PDF (`zoom-in`, `zoom-out`, `zoom-fit`) size the dialog on show instead.
    pub(crate) fn zoom_dialog_key(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let by = match id {
            "zoom-in" => Some(KEY_STEP),
            "zoom-out" => Some(1. / KEY_STEP),
            _ => None,
        };
        self.zoom_dialog(by, None, window, cx)
    }

    /// Under what a dialog shows: it hears the wheel turned with ⌘ or Ctrl held before anything there scrolls, as a
    /// PDF's pages do (`PdfView::wheel`), and sizes what the dialog shows by it.
    pub(crate) fn zoom_wheel(cx: &mut Context<Self>) -> Canvas<Hitbox> {
        let this = cx.entity();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, window, _| {
                window.on_mouse_event(move |event: &ScrollWheelEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture || !hitbox.is_hovered(window) || !(event.modifiers.secondary() || event.modifiers.control) { return }
                    cx.stop_propagation();
                    let turned = f32::from(event.delta.pixel_delta(px(20.)).y);
                    if turned != 0. { this.update(cx, |this, cx| { this.zoom_dialog(Some((turned / 240.).exp()), Some(event.position), window, cx); }) }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// The title of a dialog that leafs: its name, how large what it shows is (a click puts it back), and the two
    /// arrows with the place between them. The row is as high with them as without, and the arrows stay where
    /// they are whatever the place reads. `tips` name the arrows by what is leafed through. `held` is the dialog of a
    /// figure beside its page, which is moved by its name: not by the whole row, where a press on the number would
    /// be a hold of the dialog and never a click.
    pub(crate) fn render_leaf_title(&self, title: &str, zoom: Option<f32>, place: Option<&Place>, tips: (&'static str, &'static str), held: bool, cx: &mut Context<Self>) -> Div {
        let quiet = |d: Div| d.text_size(text_px(12.)).font_weight(FontWeight::NORMAL);
        let size = zoom.map(|zoom| {
            let (shown, held) = (percent(zoom), if cfg!(target_os = "macos") { "⌘" } else { "Ctrl" });
            let rest = shown == 100;
            quiet(div())
                .id("leaf-zoom")
                .flex()
                .flex_none()
                .items_center()
                .h(text_px(22.))
                .px(px(6.))
                .rounded(px(6.))
                .text_color(if rest { Theme::text_tertiary() } else { Theme::accent() })
                .when(!rest, |d| d.cursor_pointer().hover(|s| s.bg(Theme::hover())).active(|s| s.bg(Theme::pressed())).on_click(self.on(Cmd::ZoomDialog, cx)))
                .tooltip(ui::tip(if rest { tf!("按住 {held} 转动滚轮，放大或缩小", "Hold {held} and turn the wheel to zoom") } else { t("恢复原来的大小").to_string() }))
                .child(format!("{shown}%"))
        });
        let arrows = place.map(|place| {
            let arrow = |id: &'static str, icon: &'static str, there: bool, forward: bool, tip: &'static str, this: &Self, cx: &mut Context<Self>| {
                div()
                    .id(id)
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .w(px(24.))
                    .h(text_px(22.))
                    .rounded(px(6.))
                    .child(ui::icon(icon, 15., if there { Theme::text_secondary() } else { Theme::text_placeholder() }))
                    .when(there, |d| d.cursor_pointer().hover(|s| s.bg(Theme::hover())).active(|s| s.bg(Theme::pressed())).on_click(this.on(Cmd::Leaf(forward), cx)).tooltip(ui::tip(tip)))
            };
            // As wide as the last place reads, so the arrow before it is under the pointer at every place.
            let digits = place.of.to_string().len() as f32;
            div()
                .flex()
                .flex_none()
                .items_center()
                .child(arrow("leaf-before", "chevron-left", place.before.is_some(), false, tips.0, self, cx))
                .child(quiet(div()).flex().flex_none().justify_center().min_w(text_px(15. * digits + 14.)).text_color(Theme::text_tertiary()).child(format!("{} / {}", place.at + 1, place.of)))
                .child(arrow("leaf-after", "chevron-right", place.after.is_some(), true, tips.1, self, cx))
        });
        // As high as `ui::dialog_title`, its words where that has them: two pixels of the padding above and below
        // are the row's, for the arrows.
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .h(text_px(20.) + px(24.))
            .px(px(20.))
            .pt(px(16.))
            .pb(px(4.))
            .child(div().flex_1().min_w_0().truncate().text_size(text_px(16.)).font_weight(FontWeight::SEMIBOLD).child(title.to_string()).when(held, |d| d.cursor(CursorStyle::OpenHand).on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, window, cx| this.figure_grab(event.position, window, cx)))))
            .children(size)
            .children(arrows)
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring in gpui's own `test` attribute.
    use super::{Place, percent, place, zoomed};

    #[test]
    fn a_place_knows_its_neighbours() {
        let ids = ["a", "b", "c"];
        assert_eq!(place(&ids, "a"), Some(Place { at: 0, of: 3, before: None, after: Some("b".into()) }));
        assert_eq!(place(&ids, "b"), Some(Place { at: 1, of: 3, before: Some("a".into()), after: Some("c".into()) }));
        assert_eq!(place(&ids, "c"), Some(Place { at: 2, of: 3, before: Some("b".into()), after: None }));
        // The only one listed has neither; one the list does not hold (searched away) has no place.
        assert_eq!(place(&["a"], "a"), Some(Place { at: 0, of: 1, before: None, after: None }));
        assert_eq!(place(&ids, "d"), None);
        assert_eq!(place(&[], "a"), None);
    }

    #[test]
    fn a_size_stays_within_its_ends() {
        assert_eq!(zoomed(1., 2., (0.25, 8.)), 2.);
        assert_eq!(zoomed(6., 2., (0.25, 8.)), 8.);
        assert_eq!(zoomed(0.3, 0.5, (0.25, 8.)), 0.25);
        assert_eq!(percent(1.004), 100);
        assert_eq!(percent(1.5), 150);
    }
}
