//! 设置 › 自定义 › 插件 › Python 与 R: which Python and which `Rscript` plugins run with, the folder R installs its
//! packages into, the mirrors pip, CRAN and Bioconductor download from, and whether an install of packages is asked
//! about (`wisp_core::plugin::Runtime`, kept as `Settings::plugin_runtime`).
//!
//! The fields are made when the page is opened and kept while 设置 is; what is typed is put to use once the typing has
//! paused, as the proxy is (`settle`): a mirror half typed is no address, and the last one that was stays until this
//! one is. Each interpreter is asked what it is (`wisp_net::plugin::probe`) when the page opens and when its path
//! changes, so the page says whether a run would find it.

use crate::app::{Cmd, Workspace};
use crate::custom::Do;
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::plugins::Page;
use crate::settings::{INPUT_W, button, field_of, group, note, row, row_said, switch};
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::time::Duration;
use wisp_core::plugin::{self, BIOC_MIRRORS, CRAN_MIRRORS, PIP_MIRRORS, Runtime};

/// A mirror the page sets: pip's, CRAN's or Bioconductor's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mirror {
    Pip,
    Cran,
    Bioc,
}

impl Mirror {
    fn presets(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Mirror::Pip => &PIP_MIRRORS,
            Mirror::Cran => &CRAN_MIRRORS,
            Mirror::Bioc => &BIOC_MIRRORS,
        }
    }

    /// Its field among `Fields::inputs`.
    fn field(self) -> usize {
        match self {
            Mirror::Pip => PIP,
            Mirror::Cran => CRAN,
            Mirror::Bioc => BIOC,
        }
    }

    fn value(self, runtime: &Runtime) -> &str {
        match self {
            Mirror::Pip => &runtime.pip_index,
            Mirror::Cran => &runtime.cran,
            Mirror::Bioc => &runtime.bioc,
        }
    }

    fn of(self, runtime: &mut Runtime) -> &mut String {
        match self {
            Mirror::Pip => &mut runtime.pip_index,
            Mirror::Cran => &mut runtime.cran,
            Mirror::Bioc => &mut runtime.bioc,
        }
    }
}

const PYTHON: usize = 0;
const RSCRIPT: usize = 1;
const R_LIBRARY: usize = 2;
const PIP: usize = 3;
const CRAN: usize = 4;
const BIOC: usize = 5;

/// The page's fields while 设置 is open, and what the interpreters said they are.
pub(crate) struct Fields {
    inputs: [Entity<TextInput>; 6],
    /// How many times a field was typed into: what they hold is put to use once that stops going up for a moment.
    typed: usize,
    /// What Python and `Rscript` said they are, for the paths they were asked under; none while they are asked.
    versions: [Option<(String, Result<String, String>)>; 2],
    _subscriptions: Vec<Subscription>,
}

impl Workspace {
    /// Open the page, making its fields the first time, and ask the interpreters what they are.
    pub(crate) fn open_runtime(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.settings_view.as_ref() else { return };
        if view.runtime.is_none() {
            let runtime = &self.settings.plugin_runtime;
            let windows = cfg!(windows);
            let made = [
                (runtime.python.as_str(), if windows { "python" } else { "python3" }),
                (runtime.rscript.as_str(), "Rscript"),
                (runtime.r_library.as_str(), t("留空则由 R 决定")),
                (runtime.pip_index.as_str(), t("留空则用 pip 自己的设置")),
                (runtime.cran.as_str(), t("留空则用 R 自己的设置")),
                (runtime.bioc.as_str(), t("留空则用 R 自己的设置")),
            ];
            let inputs = made.map(|(text, placeholder)| cx.new(|cx| TextInput::new(placeholder, cx).with_text(text)));
            let subscriptions = inputs.iter().map(|input| cx.subscribe(input, |this, _, event: &InputEvent, cx| {
                if *event == InputEvent::Changed { this.runtime_typed(cx) }
            })).collect();
            let Some(view) = self.settings_view.as_mut() else { return };
            view.runtime = Some(Fields { inputs, typed: 0, versions: [None, None], _subscriptions: subscriptions });
        }
        self.probe_runtime(false, cx);
    }

    /// Ask Python and `Rscript` what they are: those not yet asked under their paths as set, or all of them `again`.
    pub(crate) fn probe_runtime(&mut self, again: bool, cx: &mut Context<Self>) {
        let words = self.settings.plugin_runtime.program_words();
        let Some(fields) = self.settings_view.as_mut().and_then(|view| view.runtime.as_mut()) else { return };
        for (n, word) in words.into_iter().enumerate() {
            if !again && fields.versions[n].as_ref().is_some_and(|(asked, _)| *asked == word) { continue }
            fields.versions[n] = None;
            cx.spawn(async move |this, cx| {
                let asked = word.clone();
                let said = cx.background_executor().spawn(async move { wisp_net::plugin::probe(&asked) }).await;
                this.update(cx, |this, cx| {
                    // Said of a path no longer set: another answer is on its way.
                    if this.settings.plugin_runtime.program_words()[n] != word { return }
                    let Some(fields) = this.settings_view.as_mut().and_then(|view| view.runtime.as_mut()) else { return };
                    fields.versions[n] = Some((word, said));
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
        cx.notify();
    }

    fn runtime_typed(&mut self, cx: &mut Context<Self>) {
        let Some(fields) = self.settings_view.as_mut().and_then(|view| view.runtime.as_mut()) else { return };
        fields.typed += 1;
        let typed = fields.typed;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(600)).await;
            this.update(cx, |this, cx| {
                if this.settings_view.as_ref().and_then(|view| view.runtime.as_ref()).is_none_or(|fields| fields.typed != typed) { return }
                this.save_runtime(cx);
            })
            .ok();
        })
        .detach();
    }

    /// Keep what the fields hold: the paths as typed, a mirror once it is an address (or nothing). The interpreters
    /// are asked again when their paths changed.
    pub(crate) fn save_runtime(&mut self, cx: &mut Context<Self>) {
        let Some(fields) = self.settings_view.as_ref().and_then(|view| view.runtime.as_ref()) else { return };
        let text = |n: usize| fields.inputs[n].read(cx).text().trim().to_string();
        let mut runtime = self.settings.plugin_runtime.clone();
        (runtime.python, runtime.rscript, runtime.r_library) = (text(PYTHON), text(RSCRIPT), text(R_LIBRARY));
        for mirror in [Mirror::Pip, Mirror::Cran, Mirror::Bioc] {
            let typed = text(mirror.field());
            if plugin::mirror_problem(&typed).is_none() { *mirror.of(&mut runtime) = typed }
        }
        if runtime == self.settings.plugin_runtime { return }
        self.settings.plugin_runtime = runtime;
        self.save_settings(cx);
        self.probe_runtime(false, cx);
    }

    /// A mirror chosen by its name: in its field and in use at once. An empty one is none of the app's.
    pub(crate) fn set_mirror(&mut self, mirror: Mirror, url: String, cx: &mut Context<Self>) {
        if let Some(fields) = self.settings_view.as_ref().and_then(|view| view.runtime.as_ref()) {
            fields.inputs[mirror.field()].update(cx, |input, cx| input.set_text(&url, cx));
        }
        *mirror.of(&mut self.settings.plugin_runtime) = url;
        self.save_settings(cx);
        cx.notify();
    }

    pub(crate) fn toggle_install_unasked(&mut self, cx: &mut Context<Self>) {
        let runtime = &mut self.settings.plugin_runtime;
        runtime.install_unasked = !runtime.install_unasked;
        self.save_settings(cx);
        cx.notify();
    }

    /// How the page stands, for its row on the list.
    pub(crate) fn runtime_standing(&self) -> (&'static str, Hsla) {
        let runtime = &self.settings.plugin_runtime;
        if runtime.install_unasked { (t("装包不询问"), Theme::warning()) } else if *runtime == Runtime::default() { (t("默认"), Theme::text_tertiary()) } else { (t("已设置"), Theme::success()) }
    }

    pub(crate) fn runtime_page(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(fields) = self.settings_view.as_ref().and_then(|view| view.runtime.as_ref()) else { return div().into_any_element() };
        let runtime = &self.settings.plugin_runtime;
        let header = div().flex().flex_none().items_center().gap(px(14.))
            .child(div().flex().flex_none().items_center().justify_center().size(px(40.)).rounded(px(10.)).bg(Theme::bg_sunken()).child(ui::icon("sliders", 20., Theme::text_secondary())))
            .child(div().flex().flex_col().flex_1().min_w_0().gap(px(4.))
                .child(div().text_size(text_px(22.)).line_height(text_px(28.)).font_weight(FontWeight::SEMIBOLD).child(t("Python 与 R")))
                .child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(t("插件运行代码、安装包时用的解释器和镜像。execute_code 和从它新建的插件都用这里的设置。"))))
            .child(button("runtime-probe", t("重新检测")).on_click(self.on(Cmd::Custom(Do::ProbeRuntime), cx)));
        // What an interpreter said it is, under its row's name.
        let found = |n: usize, name: &str| -> (SharedString, Hsla) {
            match &fields.versions[n] {
                None => (t("正在检测…").into(), Theme::text_tertiary()),
                Some((_, Ok(version))) => (version.clone().into(), Theme::success()),
                Some((_, Err(why))) => {
                    let why = crate::i18n::phrase(why);
                    (tf!("找不到能用的 {name}：{why}", "No working {name}: {why}").into(), Theme::danger())
                }
            }
        };
        let interpreters = vec![
            row_said("Python", Some(found(PYTHON, "Python")), field_of(&fields.inputs[PYTHON], INPUT_W, false, window, cx)).into_any_element(),
            row_said("Rscript", Some(found(RSCRIPT, "Rscript")), field_of(&fields.inputs[RSCRIPT], INPUT_W, false, window, cx)).into_any_element(),
            row(t("R 包的位置"), Some(t("R 安装包、先找包的文件夹，不存在时会建立。留空则装到 R 默认的位置。").into()), field_of(&fields.inputs[R_LIBRARY], INPUT_W, false, window, cx)).into_any_element(),
        ];
        let mirror_row = |mirror: Mirror, title: &'static str, detail: &'static str, cx: &mut Context<Self>| -> AnyElement {
            let typed = fields.inputs[mirror.field()].read(cx).text().trim().to_string();
            let wrong = plugin::mirror_problem(&typed);
            let chosen = typed.trim_end_matches('/');
            let chips = div().flex().flex_wrap().justify_end().gap(px(6.)).children(mirror.presets().iter().enumerate().map(|(i, (name, url))| {
                let on = chosen == url.trim_end_matches('/');
                div().id(SharedString::from(format!("mirror-{mirror:?}-{i}"))).flex().flex_none().items_center().h(text_px(22.)).px(px(8.)).rounded(px(11.)).cursor_pointer().text_size(text_px(12.))
                    .when(on, |d| d.bg(Theme::accent()).text_color(Theme::on_accent()))
                    .when(!on, |d| d.bg(Theme::bg_sunken()).text_color(Theme::text_secondary()).hover(|s| s.text_color(Theme::text())))
                    .tooltip(ui::tip(url.to_string()))
                    .on_click(self.on(Cmd::Custom(Do::SetMirror(mirror, url.to_string())), cx))
                    .child(t(name))
            })).child(div().id(SharedString::from(format!("mirror-{mirror:?}-none"))).flex().flex_none().items_center().h(text_px(22.)).px(px(8.)).rounded(px(11.)).cursor_pointer().text_size(text_px(12.))
                .when(chosen.is_empty(), |d| d.bg(Theme::accent()).text_color(Theme::on_accent()))
                .when(!chosen.is_empty(), |d| d.bg(Theme::bg_sunken()).text_color(Theme::text_secondary()).hover(|s| s.text_color(Theme::text())))
                .on_click(self.on(Cmd::Custom(Do::SetMirror(mirror, String::new())), cx))
                .child(t("不设")));
            let said: (SharedString, Hsla) = match &wrong {
                Some(problem) => {
                    let (problem, kept) = (crate::i18n::phrase(problem), mirror.value(runtime));
                    let kept = if kept.is_empty() { t("自己的设置").to_string() } else { kept.to_string() };
                    (tf!("{problem}仍在使用 {kept}。", "{problem} Still using {kept}.").into(), Theme::danger())
                }
                None => (t(detail).into(), Theme::text_tertiary()),
            };
            row_said(t(title), Some(said), div().flex().flex_col().items_end().gap(px(6.)).child(field_of(&fields.inputs[mirror.field()], INPUT_W, wrong.is_some(), window, cx)).child(chips)).into_any_element()
        };
        let mirrors = vec![
            mirror_row(Mirror::Pip, "pip", "Python 的包从这里下载（PIP_INDEX_URL）。", cx),
            mirror_row(Mirror::Cran, "CRAN", "R 的包从这里下载（options(repos)）。", cx),
            mirror_row(Mirror::Bioc, "Bioconductor", "DESeq2、limma 这类 Bioconductor 的包从这里下载（options(BioC_mirror)）。", cx),
        ];
        let installs = vec![
            row(t("安装依赖不需同意"), Some(t("打开后，助手调用 install_packages 安装缺少的包时直接安装，不再先问你。只有参数全是包名（可带版本）时才这样；写了网址、路径或选项的仍会询问。安装包会运行包自带的安装脚本，只在你信任这些包的来源时打开。").into()), switch("runtime-install-unasked", runtime.install_unasked).on_click(self.on(Cmd::Custom(Do::InstallUnasked), cx))).into_any_element(),
        ];
        div().flex().flex_col().flex_none().w_full().gap(px(18.))
            .child(header)
            .child(group(Some(t("解释器")), interpreters))
            .child(note(t("留空时用终端里能找到的 python3（Windows 上是 python）和 Rscript。系统自带的 Python 往往不允许 pip 往里装包：建一个虚拟环境或 conda 环境，把它的 python 的完整路径填在这里，装的包就都在那个环境里。")))
            .child(group(Some(t("下载镜像")), mirrors))
            .child(note(t("设了镜像后，助手会被告知从这些地址下载包和数据，install_packages 也自动使用它们；网络从官方地址下载很慢时选一个近的。")))
            .child(group(Some(t("安装依赖")), installs))
            .into_any_element()
    }

    /// Its row on the list of plugins.
    pub(crate) fn runtime_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let (standing, color) = self.runtime_standing();
        crate::settings_find::marked(div(), t("Python 与 R")).flex().w_full()
            .child(div().id("plugin-runtime").flex().items_center().w_full().gap(px(14.)).p(px(18.))
                .cursor_pointer().hover(|s| s.bg(Theme::hover()))
                .on_click(self.on(Cmd::Custom(Do::SelectPlugin(Page::Runtime)), cx))
                .child(div().flex().flex_none().items_center().justify_center().size(px(36.)).rounded(px(9.)).bg(Theme::bg_sunken()).child(ui::icon("sliders", 18., Theme::text_secondary())))
                .child(div().flex().flex_col().flex_1().min_w_0().gap(px(3.))
                    .child(div().font_weight(FontWeight::MEDIUM).child(t("Python 与 R")))
                    .child(div().text_size(text_px(12.)).text_color(Theme::text_tertiary()).truncate().child(t("解释器的路径、R 包的位置、pip / CRAN / Bioconductor 镜像、装包是否询问"))))
                .child(div().flex_none().text_size(text_px(12.)).text_color(color).child(standing))
                .child(ui::icon("chevron-right", 16., Theme::text_tertiary())))
            .into_any_element()
    }
}
