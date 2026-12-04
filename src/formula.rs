//! A formula that stands alone in an answer or a page (`Block::Math`: `$$…$$`, `\[…\]`, or a paragraph that is
//! one formula), typeset as KaTeX sets it. `katex_native` lays it out here and writes it as SVG in the text's
//! colour; resvg makes it pixels off the main thread, with KaTeX's own fonts and the system's for words in
//! `\text{…}` that KaTeX's fonts have no letters of (Chinese). It stands centred in the column, made smaller
//! where the column is narrower. One that cannot be set (a command KaTeX does not know) shows its TeX, with
//! why; one still being written shows its TeX as it comes. On hover, a button copies the TeX.

use crate::i18n::t;
use crate::theme::{self, Theme};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use resvg::usvg::fontdb;
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

/// How much larger than the words around it KaTeX sets a formula.
const EM_SCALE: f32 = 1.21;

/// How many pixels a pixel of the formula is drawn with on screen: enough for a display of double density.
const SCREEN_SCALE: f32 = 2.;

/// The most formulas kept laid out. Each is some kilobytes of SVG; a change of theme or text size sets them anew.
const KEPT: usize = 512;

/// A formula laid out: its SVG, the colour it stands on, and its size in pixels.
pub struct Set {
    key: u64,
    svg: Arc<str>,
    ground: [u8; 3],
    pub width: f32,
    pub height: f32,
}

thread_local! {
    /// What each formula came to, by its TeX, size and colours.
    static SET: RefCell<HashMap<u64, Result<Rc<Set>, String>>> = RefCell::new(HashMap::new());
    static KATEX: katex_native::katex::KatexContext = katex_native::katex::KatexContext::default();
    /// Who hears that a formula's TeX is to be copied: the workspace, once it is there.
    static COPY: RefCell<Option<Rc<dyn Fn(String, &mut Window, &mut App)>>> = const { RefCell::new(None) };
}

/// KaTeX's fonts, each under the family, weight and style it is asked for by (the files' own flags say every one
/// is upright and regular), and the system's after them for what KaTeX's have no letters of. Read once, when the
/// first formula is made pixels, on the thread that makes them.
static FONTS: LazyLock<Arc<fontdb::Database>> = LazyLock::new(|| {
    let mut fonts = fontdb::Database::new();
    for file in katex_native::FONTS {
        fonts.push_face_info(fontdb::FaceInfo {
            id: fontdb::ID::dummy(),
            source: fontdb::Source::Binary(Arc::new(file.data)),
            index: 0,
            families: vec![(file.font.family.name().to_owned(), fontdb::Language::English_UnitedStates)],
            post_script_name: file.postscript_name(),
            style: if file.font.italic { fontdb::Style::Italic } else { fontdb::Style::Normal },
            weight: if file.font.bold { fontdb::Weight::BOLD } else { fontdb::Weight::NORMAL },
            stretch: fontdb::Stretch::Normal,
            monospaced: false,
        });
    }
    fonts.load_system_fonts();
    Arc::new(fonts)
});

/// Who is told that a formula's TeX is to be copied.
pub fn on_copy(heard: impl Fn(String, &mut Window, &mut App) + 'static) {
    COPY.with(|copy| *copy.borrow_mut() = Some(Rc::new(heard)));
}

fn hash_of(value: impl Hash) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// `tex` laid out for words `size` pixels high in the window's colours now, or why it cannot be. Laid out once
/// and kept: this is asked for in every frame the answer is drawn.
pub fn set(tex: &str, size: f32) -> Result<Rc<Set>, String> {
    let ground = Theme::bg_body();
    let ink = crate::diagram::hex(Theme::text(), ground);
    let ground = crate::diagram::hex(ground, ground);
    let em = size * EM_SCALE;
    let key = hash_of((tex, em.to_bits(), &ink, &ground));
    if let Some(kept) = SET.with(|kept| kept.borrow().get(&key).cloned()) { return kept }
    let laid = KATEX.with(|katex| katex_native::layout(katex, tex, true)).map_err(|err| plain_error(&err.to_string()));
    let result = laid.map(|layout| {
        let tag = layout.tag.as_deref();
        // As `svg::to_svg` sizes it: a tag stands an em after the formula.
        let width = layout.width + tag.map_or(0., |tag| 1. + tag.width);
        let height = layout.height.max(tag.map_or(0., |tag| tag.height)) + layout.depth.max(tag.map_or(0., |tag| tag.depth));
        let svg = katex_native::svg::to_svg(&layout, f64::from(em), &ink);
        Rc::new(Set { key, svg: svg.into(), ground: crate::diagram::rgb_of(&ground), width: width as f32 * em, height: height as f32 * em })
    });
    SET.with(|kept| {
        let mut kept = kept.borrow_mut();
        if kept.len() >= KEPT { kept.clear() }
        kept.insert(key, result.clone());
    });
    result
}

/// KaTeX's message without its own prefix and the TeX it underlines letter by letter, which say nothing in a line.
fn plain_error(message: &str) -> String {
    let message = message.strip_prefix("KaTeX parse error: ").unwrap_or(message);
    match message.find(" at position ") {
        Some(at) => message[..at].to_string(),
        None => message.to_string(),
    }
}

/// A formula's SVG as pixels: `scale` pixels to a unit, straight RGBA, BGRA as the window draws. Where nothing
/// is drawn the pixels are `ground` seen through entirely, not black, so that a picture made smaller mixes no
/// grey into the edges of its strokes.
fn pixels(svg: &str, scale: f32, ground: [u8; 3]) -> Result<image::RgbaImage, String> {
    let options = resvg::usvg::Options { fontdb: FONTS.clone(), ..Default::default() };
    let tree = resvg::usvg::Tree::from_str(svg, &options).map_err(|err| err.to_string())?;
    let size = tree.size();
    let (width, height) = ((size.width() * scale).ceil().max(1.) as u32, (size.height() * scale).ceil().max(1.) as u32);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height).ok_or("公式太大了")?;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    let mut bytes = Vec::with_capacity(pixmap.pixels().len() * 4);
    for pixel in pixmap.pixels() {
        let color = pixel.demultiply();
        if color.alpha() == 0 { bytes.extend_from_slice(&[ground[2], ground[1], ground[0], 0]) } else { bytes.extend_from_slice(&[color.blue(), color.green(), color.red(), color.alpha()]) }
    }
    image::RgbaImage::from_raw(width, height, bytes).ok_or_else(|| "公式太大了".to_string())
}

/// What the picture of a formula is loaded by: the key stands for its SVG.
#[derive(Clone)]
struct Sheet {
    key: u64,
    svg: Arc<str>,
    ground: [u8; 3],
}

impl Hash for Sheet {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.key.hash(state);
    }
}

/// The pixels of a formula, made off the main thread and kept by the window like any picture it loads.
struct Picture;

impl Asset for Picture {
    type Source = Sheet;
    type Output = Result<Arc<RenderImage>, ImageCacheError>;

    // Not an `async fn`: its future would hold on to `_cx`, and the trait wants one that outlives the call.
    #[allow(clippy::manual_async_fn)]
    fn load(source: Self::Source, _cx: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        async move {
            let picture = pixels(&source.svg, SCREEN_SCALE, source.ground).map_err(|err| ImageCacheError::Other(Arc::new(anyhow::anyhow!(err))))?;
            Ok(Arc::new(RenderImage::new(vec![image::Frame::new(picture)])))
        }
    }
}

/// The button that copies a formula's TeX, at its top right while the pointer is over it (`group`).
fn copy_button(id: &str, group: &SharedString, tex: &str) -> Div {
    let copied = format!("$$\n{tex}\n$$");
    let copy = ui::icon_action(SharedString::from(format!("{id}-copy")), "copy", Theme::text_secondary(), t("复制 LaTeX"))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, cx| {
            if let Some(heard) = COPY.with(|copy| copy.borrow().clone()) { heard(copied.clone(), window, cx) }
        });
    div().absolute().top(px(0.)).right(px(0.)).p(px(2.)).rounded(px(8.)).border_1().border_color(Theme::line()).bg(Theme::bg_body()).cursor_default().invisible().group_hover(group.clone(), |s| s.visible()).child(copy)
}

/// The picture of a formula, centred in the column at its own size, made smaller where the column is narrower.
pub fn picture(id: &str, tex: &str, set: &Rc<Set>) -> AnyElement {
    let group = SharedString::from(format!("{id}-group"));
    let sheet = Sheet { key: set.key, svg: set.svg.clone(), ground: set.ground };
    let loaded = ImageSource::Custom(Arc::new(move |window, cx| window.use_asset::<Picture>(&sheet, cx)));
    let source = tex.to_string();
    let picture = img(loaded).object_fit(ObjectFit::Contain).with_fallback(move || div().font_family(theme::MONO_FONT).text_size(theme::text_px(12.5)).text_color(Theme::text_secondary()).child(source.clone()).into_any_element());
    let mut frame = div().w_full().max_w(px(set.width.max(1.)));
    frame.style().aspect_ratio = Some(set.width.max(1.) / set.height.max(1.));
    div()
        .id(SharedString::from(id.to_string()))
        .group(group.clone())
        .relative()
        .w_full()
        .flex()
        .justify_center()
        .py(px(4.))
        .cursor_default()
        .child(frame.child(picture.size_full()))
        .child(copy_button(id, &group, tex))
        .into_any_element()
}

/// A formula shown as its TeX, `code` drawn by the caller (so that it can be selected): one still being written,
/// or one KaTeX cannot set (`failed` says why).
pub fn source(id: &str, tex: &str, code: AnyElement, failed: Option<&str>) -> AnyElement {
    let group = SharedString::from(format!("{id}-group"));
    div()
        .group(group.clone())
        .relative()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(code)
        .when_some(failed, |d, why| d.child(div().text_size(theme::text_px(12.)).line_height(theme::body_line(18.)).text_color(Theme::text_tertiary()).child(tf!("这个公式排不出来：{why}", "This formula cannot be typeset: {why}"))))
        .when(failed.is_some(), |d| d.child(copy_button(id, &group, tex)))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring in gpui's own `test` attribute.
    use super::{pixels, plain_error};

    #[test]
    fn katex_says_what_is_wrong_in_a_line() {
        assert_eq!(plain_error("KaTeX parse error: Undefined control sequence: \\foo at position 1: \\̲f̲o̲o̲{x}"), "Undefined control sequence: \\foo");
        assert_eq!(plain_error("something else"), "something else");
    }

    #[test]
    fn a_formula_is_set_and_drawn_with_words_in_chinese() {
        let katex = katex_native::katex::KatexContext::default();
        for tex in [r"p = \frac{e^{-(E_f+E_b)}}{1 + e^{-E_f} + e^{-(E_f+E_b)}}", r"\text{结合比例} = \frac{\text{FB}}{U+F+FB}", r"\begin{aligned} a &= b \\ &= c \end{aligned}"] {
            let layout = katex_native::layout(&katex, tex, true).unwrap();
            let svg = katex_native::svg::to_svg(&layout, 17., "#202020");
            let drawn = pixels(&svg, 2., [255, 255, 255]).unwrap();
            // Something is drawn, in the text's colour.
            assert!(drawn.pixels().any(|pixel| pixel.0[3] > 200 && pixel.0[0] < 0x40), "{tex}");
        }
        assert!(katex_native::layout(&katex, r"\frac{1}{", true).is_err());
    }
}
