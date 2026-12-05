//! The colours of their own a person keeps for libraries and tags (`Settings::palette`), beside the
//! seven that come with the app. In 新建 / 编辑文献库 the + after the swatches opens a palette of colours to choose
//! from and a field to type one as `#RRGGBB`; a colour goes in when a library takes it or when 加入调色板 is clicked,
//! and a right click on its swatch takes it out. A library or tag already in a colour that leaves the palette keeps it.

use crate::app::{Modal, Workspace};
use gpui::*;
use wisp_core::libraries::{self, PALETTE_MAX};

impl Workspace {
    /// Keep a colour (`#RRGGBB`) in the palette: at the end, once, the oldest going past `PALETTE_MAX`.
    pub(crate) fn remember_color(&mut self, color: &str, cx: &mut Context<Self>) {
        let Some(color) = libraries::hex_color(color) else { return };
        if self.settings.palette.contains(&color) { return }
        self.settings.palette.push(color);
        let over = self.settings.palette.len().saturating_sub(PALETTE_MAX);
        self.settings.palette.drain(..over);
        self.save_settings(cx);
    }

    pub(crate) fn forget_color(&mut self, color: &str, cx: &mut Context<Self>) {
        let before = self.settings.palette.len();
        self.settings.palette.retain(|kept| kept != color);
        if self.settings.palette.len() != before { self.save_settings(cx) }
    }

    /// 加入调色板 in 新建 / 编辑文献库: the colour typed in its field goes into the palette and is the one chosen.
    pub(crate) fn keep_typed_color(&mut self, cx: &mut Context<Self>) {
        let Some(Modal::Library { hex, color, picking, .. }) = self.modal.as_mut() else { return };
        let Some(typed) = libraries::hex_color(hex.read(cx).text()) else { return };
        *color = typed.clone();
        *picking = false;
        self.remember_color(&typed, cx);
    }

    /// A swatch of the dialog or of its palette chosen: the field of one's own colour shows it when it is one, and is
    /// emptied when it is not; the palette, open or not, is closed.
    pub(crate) fn pick_library_color(&mut self, value: String, cx: &mut Context<Self>) {
        let Some(Modal::Library { hex, color, picking, .. }) = self.modal.as_mut() else { return };
        let shown = if libraries::hex_value(&value).is_some() { value.clone() } else { String::new() };
        hex.update(cx, |input, cx| input.set_text(&shown, cx));
        *color = value;
        *picking = false;
    }

    /// The + of 新建 / 编辑文献库: the palette opened, its field ready to type in with what it holds selected, so a colour
    /// typed replaces it; or closed again (a press outside it, or on the + once more). Closed, what is typed goes to the
    /// name again, not to a field out of sight.
    pub(crate) fn color_picker(&mut self, open: Option<bool>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Modal::Library { name, hex, picking, .. }) = self.modal.as_mut() else { return };
        let open = open.unwrap_or(!*picking);
        if open == *picking { return }
        *picking = open;
        if open {
            hex.update(cx, |input, cx| { let all = 0..input.text().len(); input.select_range(all, cx) });
            hex.read(cx).focus(window);
        } else {
            name.read(cx).focus(window);
        }
        cx.notify();
    }
}
