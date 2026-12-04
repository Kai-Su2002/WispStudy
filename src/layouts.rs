//! 版面: how the paper on show is read, chosen in one go from the menu on its bar. Three come with the window
//! (极简阅读, 阅读, 对照译文); the person's own are the window as it stood when it was kept under a name
//! (保存当前版面…). What a layout says, and which one a window stands in, is `wisp_core::layouts`; here the window is
//! read as one (`layout_now`) and made to stand in one (`set_layout`). Nothing remembers which layout was chosen: the
//! button names the one the window is in, so one dragged, closed or split away from it is named no more.
//!
//! A layout is about the window and goes on from paper to paper. What a viewer cannot come to by itself (a map beside
//! the pages, a translation at their left) is kept in `Library::opens_as` for the papers opened after, until the person
//! has the columns otherwise.

use crate::app::{Cmd, Library, Modal, Tab, Workspace};
use crate::i18n::t;
use crate::pdf::{Shows, Split};
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use wisp_core::layouts::{self, Chat, Column, Layout, Preset, Refused, Room};

/// What 版面 is asked to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Preset(Preset),
    /// One of the person's own, by its id.
    Own(String),
    AskSave,
    Manage,
    /// A row of 管理我的版面 goes; nothing is gone before it is saved.
    Drop(usize),
}

/// The columns the papers opened after have, and whether two of them stand one over the other.
pub type OpensAs = (Vec<Column>, bool);

fn column(shows: Shows) -> Column {
    match shows {
        Shows::Pages => Column::Pages,
        Shows::Theirs => Column::Translation,
        Shows::Next => Column::Next,
        Shows::Map => Column::Map,
        Shows::Figures => Column::Figures,
    }
}

fn shows(column: Column) -> Shows {
    match column {
        Column::Pages => Shows::Pages,
        Column::Translation => Shows::Theirs,
        Column::Next => Shows::Next,
        Column::Map => Shows::Map,
        Column::Figures => Shows::Figures,
    }
}

/// The columns a paper has by itself once it is opened with 译文 on or off: nothing is kept for those.
fn opens_so(columns: &[Column], stacked: bool) -> bool {
    !stacked && matches!(columns, [Column::Pages] | [Column::Translation] | [Column::Pages, Column::Translation])
}

/// A layout in words, from the left as it stands: what the dialogs say is kept.
fn words(layout: &Layout) -> String {
    let columns = layout.columns.iter().map(|column| t(column.label())).collect::<Vec<_>>().join(if layout.stacked { " / " } else { " | " });
    let mut row: Vec<String> = vec![columns];
    if layout.chat == Chat::Beside { row.insert(if layout.pdf_first { 1 } else { 0 }, t("对话").into()) }
    if layout.list { row.insert(0, t("文献列表").into()) }
    let mut said = vec![row.join(" | ")];
    if layout.chat == Chat::Floating { said.push(t("对话悬浮").into()) }
    match layout.room {
        Room::Bare => said.push(t("极简").into()),
        Room::Window => said.push(t("占满窗口").into()),
        Room::Panel => {}
    }
    said.join(" · ")
}

fn refusal(why: Refused) -> String {
    match why {
        Refused::Unnamed => t("给这个版面起个名字。").into(),
        Refused::Preset => t("这是自带版面的名字，换一个。").into(),
        Refused::Taken => t("两个版面不能同名。").into(),
        Refused::Full => tf!("最多保存 {} 个版面，先删掉一个不用的。", "At most {} layouts can be kept. Remove one first.", layouts::MAX_OWN),
    }
}

impl Library {
    /// The columns of the paper on show, as a layout says them: none while another file of it stands in the other half,
    /// which is about this paper alone. Papers kept beside have the window's width, each with its pages and its
    /// translation.
    fn columns_now(&self, in_place: bool, cx: &App) -> Option<OpensAs> {
        let (mut columns, mut stacked) = match (&self.pdf, &self.beside) {
            (Some(_), Some(beside)) if self.pins.is_empty() => {
                if !self.beside_itself(cx) { return None }
                (vec![Column::Pages; 2], beside.split == Split::Stacked)
            }
            (Some(pdf), _) if self.pins.is_empty() => {
                let (shown, stacked) = pdf.read(cx).columns();
                (shown.into_iter().map(column).collect(), stacked)
            }
            _ => (vec![Column::Pages], false),
        };
        // 译文 is on and its paragraphs are still read.
        if self.facing && !columns.contains(&Column::Translation) {
            let pages = columns.iter().position(|column| *column == Column::Pages);
            match pages {
                _ if in_place => for column in &mut columns { if *column == Column::Pages { *column = Column::Translation } },
                Some(at) if columns.len() < layouts::MAX_COLUMNS => { columns.insert(at + 1, Column::Translation); stacked = false }
                _ => {}
            }
        }
        Some((columns, stacked))
    }
}

impl Workspace {
    /// The window as a layout. None where no PDF is on show, nor while two files of one paper are: no other paper
    /// could be read so.
    pub(crate) fn layout_now(&self, cx: &App) -> Option<Layout> {
        let lib = self.lib.as_ref()?;
        let paper = lib.selected.as_deref()?;
        if !lib.pdf_on_show() { return None }
        let in_place = self.settings.facing_in_place;
        let (columns, stacked) = lib.columns_now(in_place, cx)?;
        let asked = lib.tab == Tab::Ask;
        let room = match lib.reading {
            false => Room::Panel,
            true if !lib.bars && !asked && lib.pins.is_empty() && lib.pdf_file(paper).is_some() => Room::Bare,
            true => Room::Window,
        };
        let chat = if !asked { Chat::Away } else if self.settings.floating.on { Chat::Floating } else { Chat::Beside };
        Some(Layout {
            room, chat, columns, stacked, in_place,
            pdf_first: self.settings.pdf_first,
            list: !self.settings.ask_list_hidden,
            chat_width: self.settings.chat_width,
            list_width: self.settings.ask_list_width,
            ..Layout::default()
        }.normal())
    }

    /// The name of the layout the window is in, if it is in one: one of the person's own before those that come with it.
    pub(crate) fn layout_name(&self, cx: &App) -> Option<SharedString> {
        let now = self.layout_now(cx)?;
        layouts::own(&self.settings.layouts, &now).map(|own| own.name.clone().into()).or_else(|| Preset::of(&now).map(|preset| t(preset.label()).to_string().into()))
    }

    pub(crate) fn layouts_do(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Do::Preset(preset) => {
                let Some(lib) = self.lib.as_ref() else { return };
                let asked = lib.tab == Tab::Ask && lib.split;
                let room = if !lib.reading { Room::Panel } else if self.immersed() { Room::Bare } else { Room::Window };
                self.set_layout(preset.layout(room, asked, self.settings.facing_in_place), window, cx)
            }
            Do::Own(id) => if let Some(layout) = self.settings.layouts.iter().find(|layout| layout.id == id).cloned() { self.set_layout(layout, window, cx) },
            Do::AskSave => {
                let Some(now) = self.layout_now(cx) else { return };
                self.modal_subscriptions.clear();
                self.modal_error.clear();
                // In one of the person's own: its name, to keep the widths dragged since, or to be typed over.
                let name = layouts::own(&self.settings.layouts, &now).map(|own| own.name.clone()).unwrap_or_default();
                let input = self.modal_input("名字，例如：精读", &name, false, window, cx);
                input.update(cx, |input, cx| input.select_range(0..name.len(), cx));
                input.read(cx).focus(window);
                self.modal = Some(Modal::KeepLayout { now: Box::new(now), name: input });
            }
            Do::Manage => {
                self.modal_subscriptions.clear();
                self.modal_error.clear();
                let kept: Vec<(String, String)> = self.settings.layouts.iter().map(|layout| (layout.id.clone(), layout.name.clone())).collect();
                let rows = kept.into_iter().map(|(id, name)| (id, self.modal_input("版面的名字", &name, false, window, cx))).collect();
                self.modal = Some(Modal::Layouts(rows));
            }
            Do::Drop(at) => if let Some(Modal::Layouts(rows)) = self.modal.as_mut() && at < rows.len() { rows.remove(at); },
        }
        cx.notify();
    }

    /// The paper is read in this layout, and so are those opened after it. With papers kept beside, the columns are
    /// each paper's pages and, where the layout has it, its translation.
    pub(crate) fn set_layout(&mut self, layout: Layout, window: &mut Window, cx: &mut Context<Self>) {
        let layout = layout.normal();
        let asked = layout.chat != Chat::Away;
        let Some(lib) = self.lib.as_mut().filter(|lib| lib.selected.is_some()) else { return };
        lib.opens_as = None;
        (lib.reading, lib.bars) = (layout.room != Room::Panel, layout.room == Room::Window);
        if asked {
            lib.split = true;
            lib.float_drag = None;
            (self.settings.floating.on, self.settings.floating.folded) = (layout.chat == Chat::Floating, false);
            if layout.chat == Chat::Beside { self.settings.pdf_first = layout.pdf_first }
            // With papers kept beside, the widths follow from the papers each time the window is drawn (`pane_frame`),
            // anew from here on; the reader's widths beside one paper stay what they are.
            if lib.pins.is_empty() { (self.settings.chat_width, self.settings.ask_list_width) = (layout.chat_width, layout.list_width) } else { lib.pane_chat = 0. }
            if layout.room == Room::Panel { self.hide_ask_list(!layout.list, window, cx) }
        }
        if layout.translates() && layout.in_place != self.settings.facing_in_place { self.run(Cmd::FacingPlace(layout.in_place), window, cx) }
        self.save_settings(cx);
        self.run(Cmd::SetTab(if asked { Tab::Ask } else { Tab::Pdf }), window, cx);
        if self.lib.as_ref().is_some_and(|lib| lib.facing != layout.translates()) { self.toggle_facing(cx) }
        self.arrange_columns(&layout.columns, layout.stacked, cx);
        if let Some(lib) = self.lib.as_mut() { lib.opens_as = (!opens_so(&layout.columns, layout.stacked)).then_some((layout.columns, layout.stacked)) }
        self.room_for_panes(window, cx);
        cx.notify();
    }

    /// The columns of the paper on show, all at once. Papers kept beside have the width they would take.
    fn arrange_columns(&mut self, columns: &[Column], stacked: bool, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref().filter(|lib| lib.pins.is_empty()) else { return };
        let Some(pdf) = lib.pdf.clone() else { return };
        if lib.beside_itself(cx) { self.join_itself(cx) } else { self.close_beside(cx) }
        let mut columns: Vec<Shows> = columns.iter().map(|column| shows(*column)).collect();
        if columns.contains(&Shows::Map) && self.ensure_map(&pdf, cx).is_none() { columns.retain(|shows| *shows != Shows::Map) }
        // 分屏 自由: the pages twice are two viewers of the file.
        if self.settings.pdf_split_free && columns == [Shows::Pages, Shows::Pages] {
            pdf.update(cx, |pdf, cx| pdf.arrange(&[Shows::Pages], false, cx));
            self.split_itself(if stacked { Split::Stacked } else { Split::Side }, None, false, cx);
            return;
        }
        pdf.update(cx, |pdf, cx| pdf.arrange(&columns, stacked, cx));
    }

    /// A viewer was opened for the paper on show: it has the columns of the layout chosen before (`Library::opens_as`).
    pub(crate) fn open_in_layout(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        // Another file stands in the other half: one file was changed for another, the halves stay.
        if lib.beside.is_none() && let Some((columns, stacked)) = lib.opens_as.clone() { self.arrange_columns(&columns, stacked, cx) }
    }

    /// Once a frame, before the library is drawn: the person has the columns otherwise than the layout chosen, so the
    /// papers opened after are theirs to arrange; and tools that stay are a matter of one reading.
    pub(crate) fn layout_tend(&mut self, cx: &mut Context<Self>) {
        let in_place = self.settings.facing_in_place;
        let Some(lib) = self.lib.as_mut() else { return };
        if !lib.reading { lib.bars = false }
        if lib.opens_as.is_none() || lib.pdf.is_none() || !lib.pdf_on_show() || !lib.pins.is_empty() { return }
        let now = lib.columns_now(in_place, cx);
        if now.map(|now| now.0) != lib.opens_as.as_ref().map(|asked| asked.0.clone()) { lib.opens_as = None }
    }

    pub(crate) fn submit_layouts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.modal.as_ref() {
            Some(Modal::KeepLayout { now, name }) => {
                let (now, name) = ((**now).clone(), name.read(cx).text().to_string());
                match layouts::keep(&mut self.settings.layouts, &name, now) {
                    Ok(_) => {
                        let name = layouts::clean_name(&name);
                        self.save_settings(cx);
                        self.run(Cmd::CloseModal, window, cx);
                        self.say(tf!("已保存为「{name}」，在「版面」里随时换回来。", "Saved as “{name}”. Choose it in Layout any time."), cx);
                    }
                    Err(why) => self.modal_error = refusal(why),
                }
            }
            Some(Modal::Layouts(rows)) => {
                let names: Vec<(String, String)> = rows.iter().map(|(id, name)| (id.clone(), name.read(cx).text().to_string())).collect();
                match layouts::rename(&self.settings.layouts, &names) {
                    Ok(kept) => {
                        self.settings.layouts = kept;
                        self.save_settings(cx);
                        self.run(Cmd::CloseModal, window, cx);
                    }
                    Err(why) => self.modal_error = refusal(why),
                }
            }
            _ => {}
        }
    }

    /// What 保存当前版面 keeps, and the name it is kept under.
    pub(crate) fn render_keep_layout(&self, now: &Layout, name: &Entity<crate::input::TextInput>, window: &Window, cx: &App) -> Div {
        let typed = layouts::clean_name(name.read(cx).text());
        let replaces = layouts::named(&self.settings.layouts, &typed).filter(|_| !typed.is_empty()).map(|at| self.settings.layouts[at].name.clone());
        let line = |said: String| div().text_size(text_px(12.)).line_height(text_px(18.)).child(said);
        div().flex().flex_col().gap(px(10.))
            .child(div().px(px(10.)).py(px(8.)).rounded(px(6.)).bg(Theme::bg_sunken()).text_color(Theme::text_secondary()).child(words(now)))
            .child(ui::field(name, window, cx))
            .map(|d| match replaces {
                Some(name) => d.child(line(tf!("已有「{name}」：保存会换成现在的样子。", "“{name}” is there already: saving replaces it with how things stand now.")).text_color(Theme::accent())),
                None => d.child(line(t("各栏的顺序和宽度都会记下，换一篇文献也这样打开。").into()).text_color(Theme::text_tertiary())),
            })
    }

    /// The person's own layouts, each with its name to change, what it is, and the way to let it go.
    pub(crate) fn render_own_layouts(&self, rows: &[(String, Entity<crate::input::TextInput>)], window: &Window, cx: &mut Context<Self>) -> Div {
        let list = rows.iter().enumerate().filter_map(|(at, (id, name))| {
            let layout = self.settings.layouts.iter().find(|layout| &layout.id == id)?;
            Some(div().flex().items_center().gap(px(10.))
                .child(div().flex_none().w(px(170.)).child(ui::field(name, window, cx)))
                .child(div().flex_1().min_w_0().truncate().text_size(text_px(12.)).text_color(Theme::text_tertiary()).child(words(layout)))
                .child(ui::icon_action(SharedString::from(format!("layout-drop-{id}")), "bin", Theme::text_secondary(), t("删除")).on_click(self.on(Cmd::Layout(Do::Drop(at)), cx))))
        }).collect::<Vec<_>>();
        div().flex().flex_col().gap(px(8.))
            .when(list.is_empty(), |d| d.child(div().text_color(Theme::text_tertiary()).child(t("都删掉了，保存后生效。"))))
            .children(list)
    }
}

#[cfg(test)]
mod tests {
    use super::{Chat, Column, Layout, Room, column, opens_so, shows, words};

    #[test]
    fn columns_are_the_readers_views_and_back() {
        for one in [Column::Pages, Column::Translation, Column::Next, Column::Map, Column::Figures] { assert_eq!(column(shows(one)), one) }
        assert!(opens_so(&[Column::Pages, Column::Translation], false) && !opens_so(&[Column::Pages, Column::Translation], true));
        assert!(!opens_so(&[Column::Translation, Column::Pages], false) && !opens_so(&[Column::Pages, Column::Map], false));
    }

    #[test]
    fn a_layout_is_said_from_the_left_as_it_stands() {
        let asked = Layout { chat: Chat::Beside, list: true, columns: vec![Column::Pages, Column::Translation], ..Layout::default() };
        assert_eq!(words(&asked), "文献列表 | 对话 | 原文 | 译文");
        assert_eq!(words(&Layout { pdf_first: true, list: false, room: Room::Window, ..asked.clone() }), "原文 | 译文 | 对话 · 占满窗口");
        assert_eq!(words(&Layout { chat: Chat::Floating, list: false, stacked: true, ..asked }), "原文 / 译文 · 对话悬浮");
    }
}
