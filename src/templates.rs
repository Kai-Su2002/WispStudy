//! 写作模板 in the window (`wisp_core::template`): one list of the templates, the built-in ones and the person's
//! own, with the one on show at its right, used in two places as the list of citation styles is. On 设置 › 写作 a
//! click makes a template the default, and one of the person's own is written there as it is typed; in the dialog
//! 新建稿件 opens, a click only looks and 新建 makes the manuscript. Once 「以后都用它，不再询问」 was ticked the
//! dialog is not opened again (`Settings::write_template_remembered`) until 设置 › 写作 asks for it again.

use crate::app::{Cmd, Modal, Workspace};
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::settings::SettingsPage;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use wisp_core::manuscript::MOST_LEVELS;
use wisp_core::template::{self, BUILT_IN, Chosen, Template};

/// The width of the names at the left.
const LIST_W: f32 = 224.;

/// What the templates can be told.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// 设置 › 写作: a row, the default from now on.
    Default(String),
    /// 新建稿件's dialog: a row, looked at.
    Look(String),
    /// The dialog's 「以后都用它，不再询问」.
    Remember,
    /// 新建模板: one of the person's own, beginning as the one on show.
    Add,
    /// The bin of one of the person's own.
    Remove(String),
    /// The toast's 撤销 of that: the template back at its place, and the default again if it was.
    Restore(Box<Template>, usize, bool),
    /// 设置's 「新建稿件时选择模板」.
    Ask,
    /// The dialog's 修改模板…: to 设置 › 写作.
    Manage,
}

/// The fields of the person's own template on show on 设置 › 写作, written back as they are typed.
pub(crate) struct Fields {
    id: String,
    name: Entity<TextInput>,
    outline: Entity<TextInput>,
    _subscriptions: Vec<Subscription>,
}

/// A template's name as it is listed: a built-in one's in the interface's language, one of the person's own as
/// they wrote it, or what stands for it while there is none.
fn name_of(chosen: Chosen) -> String {
    match chosen {
        Chosen::Own(template) if template.name.trim().is_empty() => t("未命名模板").to_string(),
        Chosen::Own(template) => template.name.trim().to_string(),
        builtin => t(BUILT_IN.iter().find(|(key, _)| *key == builtin.key()).map_or("", |(_, name)| *name)).to_string(),
    }
}

impl Workspace {
    pub(crate) fn template_do(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Do::Default(key) => {
                self.settings.write_template = key;
                self.save_settings(cx);
                self.tend_template_fields(cx);
            }
            Do::Look(key) => {
                if let Some(Modal::Template { chosen, .. }) = self.modal.as_mut() { *chosen = key }
            }
            Do::Remember => {
                if let Some(Modal::Template { remember, .. }) = self.modal.as_mut() { *remember = !*remember }
            }
            Do::Add => self.add_template(window, cx),
            Do::Remove(id) => self.remove_template(&id, cx),
            Do::Restore(template, at, default) => {
                let id = template.id.clone();
                let at = at.min(self.settings.write_templates.len());
                self.settings.write_templates.insert(at, *template);
                if default { self.settings.write_template = id }
                self.save_settings(cx);
                self.tend_template_fields(cx);
            }
            Do::Ask => {
                self.settings.write_template_remembered = !self.settings.write_template_remembered;
                self.save_settings(cx);
            }
            Do::Manage => {
                self.modal = None;
                self.open_settings(SettingsPage::Writing, window, cx);
            }
        }
        cx.notify();
    }

    /// 新建稿件: the dialog that asks which template, or at once from the default once that was asked not to be.
    pub(crate) fn ask_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.write_template_remembered {
            let key = self.settings.default_template().key().to_string();
            return self.write_new(&key, window, cx);
        }
        self.modal_error.clear();
        self.modal = Some(Modal::Template { chosen: self.settings.default_template().key().to_string(), remember: false });
        window.focus(&self.focus);
        cx.notify();
    }

    /// The dialog's 新建: the manuscript, from the template looked at; ticked, it is the default and not asked again.
    pub(crate) fn submit_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Modal::Template { chosen, remember }) = &self.modal else { return };
        let (key, remember) = (chosen.clone(), *remember);
        self.modal = None;
        if remember {
            self.settings.write_template = key.clone();
            self.settings.write_template_remembered = true;
            self.save_settings(cx);
        }
        self.write_new(&key, window, cx);
        if remember { self.say(t("以后新建稿件直接用这个模板；在 设置 › 写作 里可以改。"), cx) }
    }

    /// The fields on 设置 › 写作 are those of the default when it is one of the person's own, and none else.
    pub(crate) fn tend_template_fields(&mut self, cx: &mut Context<Self>) {
        let own = match self.settings.default_template() {
            Chosen::Own(template) => Some(template.clone()),
            _ => None,
        };
        let Some(view) = self.settings_view.as_mut() else { return };
        if view.template.as_ref().map(|fields| &fields.id) == own.as_ref().map(|template| &template.id) { return }
        view.template = own.map(|template| {
            let name = cx.new(|cx| TextInput::new(t("模板名称，例如：基金申请书"), cx).with_text(&template.name));
            let outline = cx.new(|cx| TextInput::new(t("每行一节，例如：\n立项依据\n  研究意义\n研究内容"), cx).multiline(8).with_text(&template::written(&template.sections)));
            let subscriptions = [&name, &outline]
                .into_iter()
                .map(|input| {
                    cx.subscribe(input, |this, _, event: &InputEvent, cx| {
                        if *event == InputEvent::Changed { this.save_template(cx) }
                    })
                })
                .collect();
            Fields { id: template.id, name, outline, _subscriptions: subscriptions }
        });
    }

    /// What the fields hold, into the template they are of.
    fn save_template(&mut self, cx: &mut Context<Self>) {
        let Some(fields) = self.settings_view.as_ref().and_then(|view| view.template.as_ref()) else { return };
        let (name, sections) = (fields.name.read(cx).text().trim().to_string(), template::read(fields.outline.read(cx).text()));
        let Some(template) = self.settings.write_templates.iter_mut().find(|template| template.id == fields.id) else { return };
        if template.name == name && template.sections == sections { return }
        (template.name, template.sections) = (name, sections);
        self.save_settings(cx);
        cx.notify();
    }

    /// 新建模板: one of the person's own with the sections of the one on show (IMRaD's named in the language a new
    /// manuscript is written in), the default from now on, with its name to be typed.
    fn add_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let language = self.settings.default_write_language();
        let sections = self.settings.default_template().outline(language).into_iter().map(|(name, _, level)| template::Heading { name, level }).collect();
        let made = Template::new("", sections);
        self.settings.write_template = made.id.clone();
        self.settings.write_templates.push(made);
        self.save_settings(cx);
        self.tend_template_fields(cx);
        if let Some(fields) = self.settings_view.as_ref().and_then(|view| view.template.as_ref()) { fields.name.read(cx).focus(window) }
    }

    /// The bin: the template goes, with a way to take that back; the default it was is IMRaD again.
    fn remove_template(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(at) = self.settings.write_templates.iter().position(|template| template.id == id) else { return };
        let removed = self.settings.write_templates.remove(at);
        let default = self.settings.write_template == id;
        if default { self.settings.write_template.clear() }
        self.save_settings(cx);
        self.tend_template_fields(cx);
        let name = name_of(Chosen::Own(&removed));
        self.say_undoable(tf!("已删除模板「{name}」", "Removed the template “{name}”"), Cmd::Template(Do::Restore(Box::new(removed), at, default)), cx);
    }

    /// The templates in the order they are listed: the built-in ones, then the person's own.
    fn templates_listed(&self) -> Vec<Chosen<'_>> {
        [Chosen::Imrad, Chosen::Blank].into_iter().chain(self.settings.write_templates.iter().map(Chosen::Own)).collect()
    }

    /// The list at the left and the template on show at the right, `width` wide. `at` is the key of the one on show,
    /// `pick` what a click on a row does; with `editing`, one of the person's own is written in its fields. With a
    /// `height` (a dialog's) each side scrolls in it; without (a page's), it is as tall as what it shows, the page
    /// being what scrolls.
    #[allow(clippy::too_many_arguments)]
    fn template_list(&self, at: &str, pick: fn(String) -> Cmd, editing: bool, width: f32, height: Option<f32>, window: &Window, cx: &mut Context<Self>) -> Div {
        let default = self.settings.default_template().key().to_string();
        let shown = template::chosen(at, &self.settings.write_templates);
        let mut rows: Vec<AnyElement> = vec![];
        for (i, chosen) in self.templates_listed().into_iter().enumerate() {
            // The person's own come under a caption of their own, as the styles one added do.
            if i == BUILT_IN.len() { rows.push(div().flex_none().px(px(8.)).pt(px(12.)).pb(px(4.)).child(ui::caption(t("自己的"))).into_any_element()) }
            let on = chosen.key() == shown.key();
            rows.push(
                div()
                    .id(("write-template", i))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.))
                    .h(text_px(30.))
                    .px(px(8.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .when(on, |d| d.bg(Theme::pressed()).font_weight(FontWeight::MEDIUM))
                    .when(!on, |d| d.hover(|s| s.bg(Theme::hover())))
                    .child(div().flex_1().min_w_0().truncate().child(ui::one_line(&name_of(chosen))))
                    .when(chosen.key() == default, |d| d.child(div().flex_none().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(t("默认"))))
                    .on_click(self.on(pick(chosen.key().to_string()), cx))
                    .into_any_element(),
            );
        }
        let list = div().id("write-template-list").flex().flex_col().flex_none().w(px(LIST_W)).when(height.is_some(), |d| d.h_full().overflow_y_scroll()).p(px(8.)).border_r_1().border_color(Theme::line()).children(rows);
        div()
            .flex()
            .flex_none()
            .w(px(width))
            .map(|d| match height {
                Some(height) => d.h(px(height)),
                None => d.min_h(px(240.)),
            })
            .rounded(px(12.))
            .border_1()
            .border_color(Theme::line())
            .overflow_hidden()
            .child(list)
            .child(self.template_shown(shown, editing, height.is_some(), (width - LIST_W - 2.).max(0.), window, cx))
    }

    /// The right side: the template's name, what it is, and the sections a manuscript made from it starts with.
    fn template_shown(&self, shown: Chosen, editing: bool, scrolls: bool, width: f32, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let pane = div().id("write-template-shown").flex().flex_col().flex_none().w(px(width)).when(scrolls, |d| d.h_full().overflow_y_scroll()).px(px(20.)).py(px(16.)).gap(px(14.));
        let language = self.settings.default_write_language();
        let outline = shown.outline(language);
        let about = match shown {
            Chosen::Imrad => t("内置 · 各节的名字随稿件的语言").to_string(),
            Chosen::Blank => t("内置 · 一段正文，不分节；写的时候再加标题").to_string(),
            Chosen::Own(_) if outline.is_empty() => t("还没有写节：用它新建的稿件是一段正文").to_string(),
            Chosen::Own(_) => tn!("{n} 节", "{n}", outline.len(), "section"),
        };
        let fields = self.settings_view.as_ref().and_then(|view| view.template.as_ref()).filter(|fields| editing && matches!(shown, Chosen::Own(template) if template.id == fields.id));
        let head = div()
            .flex()
            .items_start()
            .gap(px(8.))
            .child(div().flex().flex_col().flex_1().min_w_0().gap(px(3.)).child(div().text_size(text_px(15.)).line_height(text_px(21.)).font_weight(FontWeight::SEMIBOLD).child(name_of(shown))).child(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(about)))
            .when_some(fields.map(|fields| fields.id.clone()), |d, id| d.child(ui::icon_action("write-template-remove", "bin", Theme::text_secondary(), t("删除这个模板")).size(px(28.)).on_click(self.on(Cmd::Template(Do::Remove(id)), cx))));
        let pane = pane.child(head);
        let Some(fields) = fields else { return pane.when(!outline.is_empty(), |d| d.child(outline_rows(&outline))) };
        // The person's own, on 设置: its name, and its sections as they are typed beside what they make, so that
        // an indent is seen to make a subsection as it is typed.
        let inner = (width - 40.).max(240.);
        let half = (inner - 20.) / 2.;
        let typed = div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(half))
            .gap(px(6.))
            .child(ui::caption(t("各节")))
            .child(div().w(px(half)).child(ui::field(&fields.outline, window, cx)))
            .child(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(t("每行一节；比上一行多空两格，就是它下面的小节。")));
        let made = div().flex().flex_col().flex_none().w(px(half)).gap(px(6.)).child(ui::caption(t("新建的稿件"))).child(outline_rows(&outline));
        pane.child(div().flex().flex_col().gap(px(6.)).child(ui::caption(t("名称"))).child(div().w(px(inner)).child(ui::field(&fields.name, window, cx))))
            .child(div().flex().items_start().gap(px(20.)).child(typed).child(made))
    }

    /// 设置 › 写作's 写作模板: the list, the default on show and written there when it is one's own, and whether 新建稿件 asks.
    pub(crate) fn template_group(&self, width: f32, window: &Window, cx: &mut Context<Self>) -> Div {
        use crate::settings::{button, group, row, switch};
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(8.))
            .child(div().flex().items_center().justify_between().gap(px(12.)).px(px(4.)).child(crate::settings_find::marked(div().px(px(4.)).rounded(px(6.)), t("写作模板")).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text_secondary()).child(t("写作模板"))).child(button("write-template-add", t("新建模板")).on_click(self.on(Cmd::Template(Do::Add), cx))))
            .child(self.template_list(&self.settings.write_template, |key| Cmd::Template(Do::Default(key)), true, width, None, window, cx))
            .child(group(
                None,
                vec![
                    row(t("新建稿件时选择模板"), Some(t("关掉后，新建稿件直接用上面选中的默认模板。").into()), switch("write-template-ask", !self.settings.write_template_remembered).on_click(self.on(Cmd::Template(Do::Ask), cx))).into_any_element(),
                ],
            ))
    }

    /// 新建稿件's dialog: which template, the default looked at first.
    pub(crate) fn render_template_dialog(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let Some(Modal::Template { chosen, remember }) = &self.modal else { return None };
        let width = 640.;
        let remember_row = div()
            .id("write-template-remember")
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(8.))
            .cursor_pointer()
            .on_click(self.on(Cmd::Template(Do::Remember), cx))
            .child(crate::extract::tick_box(*remember, true))
            .child(div().min_w_0().text_size(text_px(12.5)).text_color(Theme::text_secondary()).child(t("以后都用它，不再询问")));
        Some(
            ui::dialog(width)
                .child(div().flex().items_center().justify_between().pr(px(14.)).child(ui::dialog_title(t("新建稿件"))).child(ui::ghost_button("write-template-manage", None, Some(t("修改模板…").into())).text_size(text_px(12.)).text_color(Theme::accent()).on_click(self.on(Cmd::Template(Do::Manage), cx))))
                .child(div().px(px(20.)).pt(px(4.)).pb(px(10.)).child(self.template_list(chosen, |key| Cmd::Template(Do::Look(key)), false, width - 40., Some(300.), window, cx)))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(8.))
                        .px(px(20.))
                        .py(px(14.))
                        .child(remember_row)
                        .child(ui::secondary_button("modal-cancel", t("取消")).on_click(self.on(Cmd::CloseModal, cx)))
                        .child(ui::primary_button("modal-ok", t("新建")).on_click(self.on(Cmd::SubmitModal, cx))),
                ),
        )
    }

    /// What the debug step `template` stands for (`dev.rs`): `<n>` the n-th row of the list open (the dialog's, else
    /// 设置's), `new` 新建模板, `remember` the dialog's tick, `ask` 设置's switch, `name;<text>` and `outline;<line>;<line>`
    /// typed into the fields of the one on show, a line's leading spaces kept.
    #[cfg(debug_assertions)]
    pub(crate) fn template_step(&mut self, arg: &str, cx: &mut Context<Self>) -> Option<Cmd> {
        let fields = || self.settings_view.as_ref().and_then(|view| view.template.as_ref());
        if let Some(text) = arg.strip_prefix("name;") {
            if let Some(fields) = fields() { fields.name.update(cx, |input, cx| input.set_text(text, cx)) }
            self.save_template(cx);
            return None;
        }
        if let Some(lines) = arg.strip_prefix("outline;") {
            let text = lines.split(';').collect::<Vec<_>>().join("\n");
            if let Some(fields) = fields() { fields.outline.update(cx, |input, cx| input.set_text(&text, cx)) }
            self.save_template(cx);
            return None;
        }
        Some(Cmd::Template(match arg {
            "new" => Do::Add,
            "remember" => Do::Remember,
            "ask" => Do::Ask,
            n => {
                let key = self.templates_listed().get(n.parse::<usize>().ok()?)?.key().to_string();
                if matches!(self.modal, Some(Modal::Template { .. })) { Do::Look(key) } else { Do::Default(key) }
            }
        }))
    }
}

/// A template's sections, numbered as the outline numbers them (3, 3.1), each with the part its candidates come
/// from when its name says one.
fn outline_rows(outline: &[(String, String, u8)]) -> Div {
    let mut counts = [0usize; MOST_LEVELS as usize];
    let rows = outline.iter().map(|(name, kind, level)| {
        let depth = (*level).clamp(1, MOST_LEVELS) as usize;
        counts[depth - 1] += 1;
        for deeper in counts.iter_mut().skip(depth) { *deeper = 0 }
        let number = counts[..depth].iter().map(usize::to_string).collect::<Vec<_>>().join(".");
        let part = (kind != "other").then(|| t(crate::i18n::label(&wisp_core::structure::SECTIONS, kind)).to_string());
        div()
            .flex()
            .items_baseline()
            .gap(px(8.))
            .pl(px(16. * (depth - 1) as f32))
            .text_size(text_px(13.))
            .line_height(text_px(22.))
            .child(div().flex_none().min_w(text_px(if depth == 1 { 18. } else { 30. })).text_color(Theme::text_tertiary()).child(number))
            .child(div().flex_1().min_w_0().when(depth == 1, |d| d.font_weight(FontWeight::MEDIUM)).child(ui::one_line(name)))
            .children(part.map(|part| div().flex_none().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(part)))
    });
    div().flex().flex_col().children(rows)
}
