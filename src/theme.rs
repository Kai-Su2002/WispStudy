//! Design tokens. Colours are semantic (`Theme::text()`, `Theme::line()`) and
//! come in a light and a dark set; the accent follows the open library, so
//! each library looks like itself.

use gpui::{BoxShadow, Font, FontFallbacks, Hsla, Pixels, Rgba, SharedString, hsla, point, px, rgb};
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use wisp_core::settings::{self, DEFAULT_FONT_SIZE, ReadingAppearance};

pub const UI_FONT: &str = if cfg!(target_os = "linux") { "Noto Sans" } else { ".SystemUIFont" };
/// For code in an answer.
pub const MONO_FONT: &str = if cfg!(target_os = "macos") { "Menlo" } else if cfg!(target_os = "windows") { "Consolas" } else { "DejaVu Sans Mono" };

thread_local! {
    static READING: Cell<ReadingAppearance> = Cell::new(ReadingAppearance::default());
    static TYPOGRAPHY: RefCell<(Font, f32)> = RefCell::new((gpui::font(UI_FONT), 1.));
}

/// Applied on the UI thread before refreshing the whole window, including cached child views.
/// `family` draws Latin letters, digits and symbols; `cjk` is its fallback, so it draws what
/// `family` has no glyph for (Chinese). Empty is the platform's own choice for either.
pub fn set_typography(family: &str, cjk: &str, size: f32) {
    let mut font = gpui::font(if family.is_empty() { SharedString::from(UI_FONT) } else { family.to_string().into() });
    if !cjk.is_empty() { font.fallbacks = Some(FontFallbacks::from_fonts(vec![cjk.to_string()])) }
    TYPOGRAPHY.with(|value| *value.borrow_mut() = (font, settings::font_size(size) / DEFAULT_FONT_SIZE));
}

/// The interface font with its Chinese fallback; set with `.font(…)` on a root element.
pub fn ui_font() -> Font {
    TYPOGRAPHY.with(|value| value.borrow().0.clone())
}

/// Text sizes, line heights and text controls share a scale. PDF page geometry stays in pixels.
pub fn text_px(value: f32) -> Pixels {
    TYPOGRAPHY.with(|typography| px(value * typography.borrow().1))
}

pub fn set_reading(appearance: ReadingAppearance) {
    READING.with(|value| value.set(appearance));
}

/// Long-form text only: controls retain their line heights and hit areas.
pub fn body_line(value: f32) -> Pixels {
    READING.with(|appearance| text_px(value) * appearance.get().line_spacing.line_factor())
}

pub fn paragraph_factor() -> f32 {
    READING.with(|appearance| appearance.get().paragraph_spacing.paragraph_factor())
}

pub fn paragraph_gap(value: f32) -> Pixels {
    text_px(value) * paragraph_factor()
}

pub fn manuscript_width() -> Pixels {
    READING.with(|appearance| px(appearance.get().width.pixels()))
}

static HIGH_CONTRAST: AtomicBool = AtomicBool::new(false);
static WORK_ANIMATION: AtomicBool = AtomicBool::new(true);

pub fn set_high_contrast(enabled: bool) {
    HIGH_CONTRAST.store(enabled, Ordering::Relaxed);
}

pub fn work_animation() -> bool {
    WORK_ANIMATION.load(Ordering::Relaxed)
}

pub fn set_work_animation(enabled: bool) {
    WORK_ANIMATION.store(enabled, Ordering::Relaxed);
}

fn contrast() -> bool {
    HIGH_CONTRAST.load(Ordering::Relaxed)
}

pub fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

static DARK: AtomicBool = AtomicBool::new(false);

/// Whether the dark set is in use (设置 › 外观, or the system's choice).
pub fn dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

pub fn set_dark(dark: bool) {
    DARK.store(dark, Ordering::Relaxed);
}

/// The light or the dark value of a token.
fn pick(light: u32, dark_hex: u32) -> Hsla {
    c(if dark() { dark_hex } else { light })
}

/// A library colour: the strong tone for marks and buttons, the soft one for
/// fills, and the brighter tone that stands in for `strong` on dark surfaces.
#[derive(Clone, Copy)]
pub struct Accent {
    /// A key of `ACCENTS`; empty for a colour of the person's own (`own`).
    pub key: &'static str,
    strong: u32,
    soft: u32,
    bright: u32,
}

impl Accent {
    pub fn strong(&self) -> Hsla {
        pick(self.strong, self.bright)
    }

    pub fn soft(&self) -> Hsla {
        if dark() { c(self.bright).opacity(0.18) } else { c(self.soft) }
    }

    /// A colour of the person's own (`#RRGGBB`, `libraries::hex_color`): the colour itself is the strong tone, its
    /// soft one most of the way to white, and on dark surfaces it is made lighter, as the app's are, and more until it
    /// reads there. Lighter in its own hue and saturation, not toward white: a deep blue stays a blue, not a grey.
    pub fn own(hex: u32) -> Accent {
        let Hsla { h, s, l, .. } = c(hex);
        let lit = |up: f32| { let lifted: Rgba = hsla(h, s, (l + up).min(0.85), 1.).into(); ((lifted.r * 255.).round() as u32) << 16 | ((lifted.g * 255.).round() as u32) << 8 | (lifted.b * 255.).round() as u32 };
        let bright = (3..=14).map(|step| lit(step as f32 * 0.05)).find(|&lifted| luminance(lifted) >= 0.22).unwrap_or_else(|| lit(0.7));
        Accent { key: "", strong: hex, soft: mix(hex, 0xFFFFFF, 90), bright }
    }

    /// Whether text on a fill of the strong tone is dark: a pale colour of one's own carries dark text, as the dark set's bright fills do.
    fn pale(&self) -> bool {
        dark() || luminance(self.strong) > 0.45
    }
}

/// `color` taken `part` hundredths of the way to `toward`.
fn mix(color: u32, toward: u32, part: u32) -> u32 {
    let channel = |shift: u32| { let (a, b) = ((color >> shift) & 0xFF, (toward >> shift) & 0xFF); (a * (100 - part) + b * part + 50) / 100 };
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

/// The relative luminance of an sRGB colour (WCAG), 0 for black to 1 for white.
fn luminance(color: u32) -> f32 {
    let linear = |shift: u32| { let v = ((color >> shift) & 0xFF) as f32 / 255.; if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) } };
    0.2126 * linear(16) + 0.7152 * linear(8) + 0.0722 * linear(0)
}

/// The colours 新建 / 编辑文献库's + offers (`own_colors.rs`), as `#RRGGBB`: a row per tone from pale to deep, a column
/// per hue around the wheel and the last a grey. Taken in HSL with the saturation easing off as a tone gets paler or
/// deeper, so no row is all neon or all mud.
pub fn picker_rows() -> Vec<Vec<String>> {
    const HUES: [f32; 12] = [0., 22., 38., 52., 95., 140., 170., 192., 212., 232., 262., 300.];
    const TONES: [(f32, f32, f32); 5] = [(0.70, 0.82, 0.86), (0.66, 0.64, 0.68), (0.62, 0.48, 0.50), (0.60, 0.37, 0.34), (0.55, 0.26, 0.20)];
    let hex = |color: Hsla| { let color: Rgba = color.into(); format!("#{:02X}{:02X}{:02X}", (color.r * 255.).round() as u8, (color.g * 255.).round() as u8, (color.b * 255.).round() as u8) };
    TONES.iter().map(|&(saturation, lightness, grey)| HUES.iter().map(|hue| hex(hsla(hue / 360., saturation, lightness, 1.))).chain([hex(hsla(0., 0., grey, 1.))]).collect()).collect()
}

/// Same keys and order as `wisp_core::libraries::COLORS`.
pub const ACCENTS: [Accent; 7] = [
    Accent { key: "blue", strong: 0x2F6BDE, soft: 0xE8F0FE, bright: 0x6C9BF2 },
    Accent { key: "green", strong: 0x2E8B57, soft: 0xE4F4EA, bright: 0x57BA85 },
    Accent { key: "amber", strong: 0xB7791F, soft: 0xFBF1DC, bright: 0xDDA94B },
    Accent { key: "rose", strong: 0xC8456B, soft: 0xFCE8EE, bright: 0xE87C9B },
    Accent { key: "violet", strong: 0x7052C8, soft: 0xEEE9FB, bright: 0x9F8AEA },
    Accent { key: "teal", strong: 0x1F8A8A, soft: 0xDFF3F2, bright: 0x4DBCBC },
    Accent { key: "slate", strong: 0x4A5568, soft: 0xE9ECF0, bright: 0x9BA7BA },
];

/// The open library's colour: below `OWN`, the place of a key in `ACCENTS`; with `OWN` set, a colour of one's own in the low 24 bits.
static ACCENT: AtomicU32 = AtomicU32::new(0);
const OWN: u32 = 1 << 24;

/// A key of `ACCENTS` or `#RRGGBB`; anything else is the first.
pub fn accent_of(key: &str) -> Accent {
    if let Some(hex) = wisp_core::libraries::hex_value(key) { return Accent::own(hex) }
    ACCENTS.iter().copied().find(|a| a.key == key).unwrap_or(ACCENTS[0])
}

/// Take the colour of the library being opened (or the default on the home page).
pub fn set_accent(key: &str) {
    let value = match wisp_core::libraries::hex_value(key) { Some(hex) => OWN | hex, None => ACCENTS.iter().position(|a| a.key == key).unwrap_or(0) as u32 };
    ACCENT.store(value, Ordering::Relaxed);
}

fn accent_now() -> Accent {
    let value = ACCENT.load(Ordering::Relaxed);
    if value & OWN != 0 { Accent::own(value & 0xFF_FFFF) } else { ACCENTS[value as usize % ACCENTS.len()] }
}

pub struct Theme;

impl Theme {
    /// The window surface the sidebar sits on.
    pub fn bg_window() -> Hsla { pick(0xF5F4F1, 0x1A1B1D) }
    /// The working plane: tables, panels, dialogs.
    pub fn bg_body() -> Hsla { pick(0xFFFFFF, 0x222326) }
    /// Insets on the working plane: inputs at rest, table header, code.
    pub fn bg_sunken() -> Hsla { pick(0xF7F7F5, 0x2A2B2F) }
    pub fn hover() -> Hsla { if dark() { hsla(0., 0., 1., 0.06) } else { hsla(0., 0., 0., 0.045) } }
    pub fn pressed() -> Hsla { if dark() { hsla(0., 0., 1., 0.11) } else { hsla(0., 0., 0., 0.08) } }
    pub fn text() -> Hsla { pick(0x1F2329, 0xE6E7EA) }
    pub fn text_secondary() -> Hsla { if contrast() { pick(0x333942, 0xD8DBE0) } else { pick(0x5C636E, 0xABAFB7) } }
    pub fn text_tertiary() -> Hsla { if contrast() { pick(0x535B66, 0xBBC0C8) } else { pick(0x8F959E, 0x80858E) } }
    pub fn text_placeholder() -> Hsla { if contrast() { pick(0x626B77, 0xA3ABB7) } else { pick(0xB0B5BD, 0x5E636C) } }
    pub fn line() -> Hsla { if contrast() { pick(0x969C95, 0x747A83) } else { pick(0xE7E7E3, 0x333539) } }
    pub fn line_strong() -> Hsla { if contrast() { pick(0x737B74, 0x979EA8) } else { pick(0xD5D6D2, 0x47494F) } }
    pub fn scrim() -> Hsla { hsla(0., 0., 0., if dark() { 0.5 } else { 0.28 }) }
    pub fn danger() -> Hsla { pick(0xD4483B, 0xEB7468) }
    pub fn danger_soft() -> Hsla { pick(0xFDECEA, 0x3B2523) }
    pub fn success() -> Hsla { pick(0x2E8B57, 0x57BA85) }
    /// Something that still wants the reader's attention, short of an error.
    pub fn warning() -> Hsla { pick(0x9A6410, 0xE0B25A) }
    pub fn star() -> Hsla { pick(0xE0A100, 0xE8B92E) }
    pub fn accent() -> Hsla { accent_now().strong() }
    pub fn accent_soft() -> Hsla { accent_now().soft() }
    /// Behind a link of a text field (a citation) while the pointer is on it.
    pub fn link_hover() -> Hsla { Self::accent().opacity(if dark() { 0.16 } else { 0.10 }) }
    /// Text and icons on an accent or danger fill: the dark set's fills are
    /// bright, so they carry dark text, and so does a pale colour of one's own.
    pub fn on_accent() -> Hsla { c(if accent_now().pale() { 0x141518 } else { 0xFFFFFF }) }
    /// Under the words a comment of a manuscript is about; stronger where the assistant proposes a change; the line beside a comment's quotation.
    pub fn note() -> Hsla { if dark() { hsla(0.11, 0.85, 0.6, 0.22) } else { hsla(0.11, 0.95, 0.55, 0.2) } }
    pub fn note_strong() -> Hsla { if dark() { hsla(0.11, 0.85, 0.6, 0.38) } else { hsla(0.11, 0.95, 0.55, 0.36) } }
    pub fn note_line() -> Hsla { pick(0xE0A100, 0xE8B92E) }
    /// Under words a search found, in the manuscript and on a PDF page; stronger on the one gone to.
    /// 修订模式 (`tracking.rs`): the ground of the words that came, stronger on the change being looked at; the colour of
    /// those that went, struck through where they stood, and their ground while looked at.
    pub fn inserted() -> Hsla { if dark() { hsla(150. / 360., 0.5, 0.5, 0.2) } else { hsla(150. / 360., 0.6, 0.4, 0.14) } }
    pub fn inserted_strong() -> Hsla { if dark() { hsla(150. / 360., 0.5, 0.5, 0.38) } else { hsla(150. / 360., 0.6, 0.4, 0.3) } }
    pub fn removed() -> Hsla { pick(0xC0463A, 0xEC8479) }
    pub fn removed_ground() -> Hsla { if dark() { hsla(5. / 360., 0.75, 0.6, 0.18) } else { hsla(5. / 360., 0.8, 0.5, 0.1) } }
    pub fn found() -> Hsla { if dark() { hsla(0.15, 0.9, 0.55, 0.26) } else { hsla(0.15, 1., 0.5, 0.3) } }
    pub fn found_current() -> Hsla { if dark() { hsla(0.07, 0.95, 0.55, 0.5) } else { hsla(0.07, 1., 0.55, 0.5) } }
    /// The sentence being read aloud on a PDF page: a rule of neutral ink under each of its lines over a
    /// faint wash of it. Not a fill of the accent (a selection's), of a highlight's colours or a search
    /// hit's yellow, so what is read and what is selected, marked or found tell apart where they meet.
    /// The page is white in either set, so the same in both.
    pub fn spoken() -> Hsla { hsla(220. / 360., 0.18, 0.28, 0.08) }
    pub fn spoken_line() -> Hsla { hsla(220. / 360., 0.18, 0.28, 0.62) }
    pub fn selection() -> Hsla { Self::accent().opacity(if dark() { 0.36 } else { 0.22 }) }
    /// A highlight on a PDF page, by a key of `annotation::COLORS` (anything else as the first): the page is white in either set, so the same in both.
    pub fn highlight(key: &str) -> Hsla { let (h, s, l) = highlight_hue(key); hsla(h / 360., s, l, 0.32) }
    /// The same colour as a swatch to choose it by, solid on the menu's own background.
    pub fn highlight_swatch(key: &str) -> Hsla { let (h, s, l) = highlight_hue(key); hsla(h / 360., s, l + if dark() { 0.04 } else { 0. }, 1.) }
    /// An underline on a PDF page.
    pub fn underline_mark() -> Hsla { hsla(215. / 360., 0.85, 0.48, 0.9) }
    /// Words a manuscript writes in a colour (`[words]{color=red}`, a key of `tint::INKS` or `#rrggbb`): on the light
    /// set what a Word file has (`tint::ink`, a text box's ink), lifted on the dark one so they read there.
    pub fn written_ink(key: &str) -> Hsla {
        let Some(ink) = wisp_core::tint::ink(key).map(c) else { return Self::text() };
        if dark() { hsla(ink.h, ink.s, ink.l.max(0.68), 1.) } else { ink }
    }
    /// The colour under words a manuscript marks (`[words]{bg=yellow}`, `==words==`): a PDF highlight's, laid over
    /// either set. A colour of its own (`#rrggbb`) as it is on the light set, laid over the dark one less strongly.
    pub fn written_marker(key: &str) -> Hsla {
        if let Some(rgb) = wisp_core::tint::hex(key) { return if dark() { c(rgb).opacity(0.4) } else { c(rgb) } }
        if key == "gray" { return hsla(0., 0., 0.5, 0.25) }
        Self::highlight(key)
    }
    /// A marker of `written_marker` as a swatch to choose it by.
    pub fn written_marker_swatch(key: &str) -> Hsla {
        if let Some(rgb) = wisp_core::tint::hex(key) { return c(rgb) }
        if key == "gray" { return hsla(0., 0., 0.62, 1.) }
        Self::highlight_swatch(key)
    }
    /// A sticky note folded on a PDF page: soft paper, a darker edge and mark. The page is white in either set.
    pub fn note_paper() -> Hsla { hsla(46. / 360., 0.95, 0.78, 1.) }
    pub fn note_edge() -> Hsla { hsla(40. / 360., 0.6, 0.45, 0.55) }
    pub fn note_ink() -> Hsla { hsla(35. / 360., 0.7, 0.25, 1.) }
    /// The handles of a box chosen on a PDF page: white squares ringed in the accent, which stand out from
    /// the page and from the box's own colour, whatever it is. The page is white in either set.
    pub fn handle_fill() -> Hsla { hsla(0., 0., 1., 1.) }
    pub fn handle_ring() -> Hsla { Self::accent() }
    /// A text box on a PDF page, by keys of `annotation::TEXT_FILLS` / `TEXT_BORDERS` / `TEXT_INKS` (anything else
    /// as the default's): a pale fill the words read on, an edge in the highlight's tone, words dark enough for
    /// the page. The page is white in either set, so the same in both; `none` is no colour at all.
    pub fn text_fill(key: &str) -> Hsla {
        match key {
            "none" => hsla(0., 0., 1., 0.),
            "white" => hsla(0., 0., 1., 1.),
            _ => { let (h, s, _) = highlight_hue(key); hsla(h / 360., s.min(0.9), 0.9, 1.) }
        }
    }
    pub fn text_border(key: &str) -> Hsla {
        match key {
            "none" => hsla(0., 0., 1., 0.),
            "black" => hsla(0., 0., 0.12, 1.),
            "gray" => hsla(0., 0., 0.55, 1.),
            _ => { let (h, s, l) = highlight_hue(key); hsla(h / 360., s, l, 1.) }
        }
    }
    pub fn text_ink(key: &str) -> Hsla {
        match key {
            "gray" => hsla(0., 0., 0.42, 1.),
            "red" | "orange" | "green" | "blue" | "purple" => { let (h, s, _) = highlight_hue(key); hsla(h / 360., s.min(0.85), 0.38, 1.) }
            _ => hsla(0., 0., 0.1, 1.),
        }
    }
    /// The off state of a switch and the groove of a segmented control.
    pub fn groove() -> Hsla { if dark() { hsla(0., 0., 1., 0.12) } else { hsla(0., 0., 0., 0.07) } }
    /// The chosen segment of a segmented control, lighter than its groove.
    pub fn segment() -> Hsla { pick(0xFFFFFF, 0x5A5C63) }
}

/// Hue (degrees), saturation and lightness of each highlight colour.
fn highlight_hue(key: &str) -> (f32, f32, f32) {
    wisp_core::annotation::hue(key)
}

/// The tile a model provider's mark is drawn on (设置 › AI): the service's
/// own colour, from the top of the tile to its bottom, the same in both sets.
/// The mark on it is white.
pub fn provider_tile(preset: &str) -> (Hsla, Hsla) {
    let (top, bottom) = match preset {
        "deepseek" => (0x6A86FF, 0x3D5AF1),
        "kimi" => (0x3A3D45, 0x111216),
        "glm" => (0x7B6BFF, 0x4338E0),
        "claude" => (0xE69477, 0xC9603E),
        "openai" => (0x19B48E, 0x0B7A5F),
        "gemini" => (0x5B9BFF, 0x7A5CF0),
        "ark" => (0x2FC4D8, 0x1677E0),
        "typesafe" => (0x2B2F3A, 0x0F1115),
        "opencode-go" => (0x4A4A50, 0x1A1A1E),
        _ => (0x9AA0AA, 0x6E737D),
    };
    (c(top), c(bottom))
}

/// The (text, fill) of a status chip.
pub fn status_colors(value: &str) -> (Hsla, Hsla) {
    let (light, fill, bright) = match value {
        "included" | "read" | "stored" | "published" => (0x23764A, 0xE4F4EA, 0x63C48F),
        "skimmed" | "linked" => (0x2A5FC4, 0xE8F0FE, 0x7CA8F5),
        "uncertain" | "preprint" | "textless" | "concern" => (0x9A6410, 0xFBF1DC, 0xE0B25A),
        "irrelevant" | "retracted" => (0xB23B30, 0xFDECEA, 0xEE877C),
        _ => (0x5C636E, 0xEFEFEC, 0xABAFB7),
    };
    if dark() { (c(bright), c(bright).opacity(0.16)) } else { (c(light), c(fill)) }
}

pub fn shadow_panel() -> Vec<BoxShadow> {
    let strength = if dark() { 3. } else { 1. };
    vec![
        BoxShadow { color: hsla(0., 0., 0., 0.10 * strength), offset: point(px(0.), px(8.)), blur_radius: px(28.), spread_radius: px(0.) },
        BoxShadow { color: hsla(0., 0., 0., 0.06 * strength), offset: point(px(0.), px(1.)), blur_radius: px(3.), spread_radius: px(0.) },
    ]
}

/// Under a pane lifted off the row it stands in (carry.rs), `off` from 0 (down) to 1: deeper than a card's, the pane is as large as the window is high.
pub fn shadow_lifted(off: f32) -> Vec<BoxShadow> {
    let strength = off * if dark() { 2.4 } else { 1. };
    vec![
        BoxShadow { color: hsla(0., 0., 0., 0.24 * strength), offset: point(px(0.), px(6.)), blur_radius: px(36.), spread_radius: px(0.) },
        BoxShadow { color: hsla(0., 0., 0., 0.12 * strength), offset: point(px(0.), px(1.)), blur_radius: px(6.), spread_radius: px(0.) },
    ]
}

pub fn shadow_card() -> Vec<BoxShadow> {
    vec![BoxShadow { color: hsla(0., 0., 0., if dark() { 0.2 } else { 0.05 }), offset: point(px(0.), px(1.)), blur_radius: px(3.), spread_radius: px(0.) }]
}

#[cfg(test)]
mod own_colour_tests {
    use super::{ACCENTS, Accent, luminance, mix};

    #[test]
    fn a_colour_of_ones_own_has_its_three_tones() {
        assert_eq!((mix(0x000000, 0xFFFFFF, 50), mix(0x123456, 0xFFFFFF, 0), mix(0x123456, 0xFFFFFF, 100)), (0x808080, 0x123456, 0xFFFFFF));
        let navy = Accent::own(0x123456);
        assert_eq!(navy.strong, 0x123456);
        // Lifted on dark surfaces until it reads there, and still a blue: more blue than red.
        assert!(luminance(navy.bright) >= 0.22 && (navy.bright & 0xFF) > (navy.bright >> 16) + 0x30, "{:06X}", navy.bright);
        // The app's own blue made lighter by about what its bright tone is.
        let blue = Accent::own(0x2F6BDE).bright;
        assert!(luminance(blue) >= 0.22 && luminance(blue) < 0.5, "{blue:06X}");
        assert!(luminance(navy.soft) > 0.8);
        // A pale colour carries dark text; the app's own carry white.
        assert!(luminance(0xFFE066) > 0.45 && ACCENTS.iter().all(|accent| luminance(accent.strong) <= 0.45));
    }
}
