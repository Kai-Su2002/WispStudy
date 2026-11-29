//! How the selected words of the manuscript look: their colour, the colour under them as a highlighter marks
//! them, and the underline (`wisp_core::tint`). The head of the bar beside the selection (`render_assist_bar`):
//! a chip for each colour, which opens its swatches in a row under the bar as a text box's colours open on a PDF
//! page, and the underline, lit while every word selected has it. A swatch changes the words at once, one step of
//! Undo, and the row stays open on them so another can be tried; it is the selection's, and goes with it.

use crate::app::{Cmd, Workspace};
use crate::i18n::t;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use wisp_core::tint::{self, Paint};

impl Workspace {
    /// The swatches of `paint` under the bar, for the selection on show; asked again, put away.
    pub(crate) fn write_palette(&mut self, paint: Paint, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let selection = lib.writing.editor.read(cx).selection();
        let assist = &mut lib.writing.assist;
        assist.palette = if assist.palette.as_ref().is_some_and(|(open, at)| *open == paint && *at == selection) { None } else { Some((paint, selection)) };
        cx.notify();
    }

    /// `paint` for what is selected in the manuscript (`TextInput::paint`); `None` takes it off. The swatches stay open
    /// on the words, which are still selected.
    pub(crate) fn write_paint(&mut self, paint: Paint, value: Option<&'static str>, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let editor = lib.writing.editor.clone();
        editor.update(cx, |input, cx| input.paint(paint, value, cx));
        let selection = editor.read(cx).selection();
        if let Some((_, at)) = lib.writing.assist.palette.as_mut() { *at = selection }
        cx.notify();
    }

    /// The palette open for the selection on show, if one is.
    fn palette_open(&self, cx: &App) -> Option<Paint> {
        let writing = &self.lib.as_ref()?.writing;
        let selection = writing.editor.read(cx).selection();
        writing.assist.palette.as_ref().filter(|(_, at)| *at == selection).map(|(paint, _)| *paint)
    }

    /// A click on the bar that keeps it open: the bar puts itself away after any other.
    fn kept_open(&self, cmd: Cmd, cx: &mut Context<Self>) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            this.run(cmd.clone(), window, cx);
        })
    }

    /// The chips of the two colours, each showing what the selected words have, and the underline.
    pub(crate) fn paint_tools(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(lib) = self.lib.as_ref() else { return vec![] };
        let editor = lib.writing.editor.read(cx);
        let has = |paint: Paint| editor.painted(paint).flatten();
        let (color, background, underlined) = (has(Paint::Color), has(Paint::Background), has(Paint::Underline).is_some());
        let open = self.palette_open(cx);
        let mut items = vec![];
        for (paint, now, id, name) in [(Paint::Color, color, "write-paint-color", "字体颜色"), (Paint::Background, background, "write-paint-background", "背景颜色")] {
            let tip = match &now {
                Some(key) => tf!("{}：{}", "{}: {}", t(name), colour_name(paint, Some(key))),
                None => t(name).to_string(),
            };
            items.push(
                div()
                    .id(id)
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(3.))
                    .h(px(30.))
                    .px(px(6.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|s| s.bg(Theme::hover()))
                    .when(open == Some(paint), |d| d.bg(Theme::hover()))
                    .child(swatch(paint, now.as_deref(), 16.))
                    .child(ui::icon("chevron-down", 11., Theme::text_tertiary()))
                    .tooltip(ui::tip(tip))
                    .on_click(self.kept_open(Cmd::WritePalette(paint), cx))
                    .into_any_element(),
            );
        }
        let key =crate::shortcuts::key_of("underline", &self.settings.shortcuts);
        let tip = if key.is_empty() { t("下划线").to_string() } else { tf!("下划线（{}）", "Underline ({})", crate::shortcuts::pretty(&key)) };
        items.push(
            div()
                .id("write-paint-underline")
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .h(px(30.))
                .w(px(28.))
                .rounded(px(6.))
                .cursor_pointer()
                .hover(|s| s.bg(Theme::hover()))
                .text_size(text_px(14.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if underlined { Theme::accent() } else { Theme::text() })
                .child(div().underline().child("U"))
                .tooltip(ui::tip(tip))
                .on_click(self.kept_open(Cmd::WritePaint(Paint::Underline, (!underlined).then_some(tint::UNDERLINE)), cx))
                .into_any_element(),
        );
        items
    }

    /// The swatches of the colour whose chip is open, in a row under the bar: none first, then the colours; the one
    /// every word selected has is ringed.
    pub(crate) fn render_swatches(&self, cx: &mut Context<Self>) -> Option<Div> {
        let paint = self.palette_open(cx)?;
        let now = self.lib.as_ref()?.writing.editor.read(cx).painted(paint);
        let keys = std::iter::once(None).chain(match paint { Paint::Color => tint::INKS, _ => tint::MARKERS }.iter().map(|key| Some(*key)));
        let swatches: Vec<Stateful<Div>> = keys
            .map(|key| {
                div()
                    .id(SharedString::from(format!("write-paint-{}", key.unwrap_or("none"))))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(26.))
                    .rounded_full()
                    .cursor_pointer()
                    .hover(|s| s.bg(Theme::hover()))
                    .when(now.as_ref().is_some_and(|now| now.as_deref() == key), |d| d.border_2().border_color(Theme::text_secondary()))
                    .child(swatch(paint, key, 16.))
                    .tooltip(ui::tip(colour_name(paint, key)))
                    .on_click(self.kept_open(Cmd::WritePaint(paint, key), cx))
            })
            .collect();
        Some(div().flex().items_center().gap(px(1.)).pt(px(3.)).mt(px(2.)).border_t_1().border_color(Theme::line()).children(swatches))
    }
}

/// What a colour of `paint` is called; none is 默认 for the words' colour and 无 under them.
fn colour_name(paint: Paint, key: Option<&str>) -> String {
    match key {
        None if paint == Paint::Color => t("默认").to_string(),
        None => t("无").to_string(),
        Some(key) if key.starts_with('#') => key.to_string(),
        Some(key) => t(crate::pdf::text_color_name(key)).to_string(),
    }
}

/// A colour of `paint` as a swatch, as a text box's on a PDF page: a letter in the words' colour, a disc of the colour
/// under them, a ring with a cross for none under them.
fn swatch(paint: Paint, key: Option<&str>, size: f32) -> Div {
    let chip = div().flex().flex_none().items_center().justify_center().size(px(size)).rounded_full();
    match (paint, key) {
        (Paint::Background, None) => chip.border_1().border_color(Theme::line_strong()).child(ui::icon("x", size * 0.7, Theme::text_tertiary())),
        (Paint::Background, Some(key)) => chip.bg(Theme::written_marker_swatch(key)),
        (_, ink) => chip.bg(Theme::bg_body()).border_1().border_color(Theme::line_strong()).text_size(px(size * 0.72)).font_weight(FontWeight::BOLD).text_color(ink.map_or_else(Theme::text, Theme::written_ink)).child("A"),
    }
}
