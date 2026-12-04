//! 版面: how the papers on show are read, as one thing to be chosen. Three come with the window (`Preset`);
//! others are the person's own (`Layout`, `Settings::layouts`): the panes as they stand, kept under a name.
//! A layout says where the conversation is, whether the list is there, which columns the reader shows and
//! whether the tools stay, and no more than that: not which paper, nor how far it is read. What the window
//! does with one is `src/layouts.rs`; the widths of columns side by side are `panes`.

use serde::{Deserialize, Serialize};

/// How much of the window the paper has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Room {
    /// All of it, the header and the tools always there.
    Window,
    /// All of it, and nothing but the pages: the rest waits at the edges.
    Bare,
    /// What the list of papers leaves. (Also what a word of a later version reads as.)
    #[default]
    #[serde(other)]
    Panel,
}

/// Where the paper's conversation is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Chat {
    Beside,
    Floating,
    #[default]
    #[serde(other)]
    Away,
}

/// What a column of the reader shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Column {
    Translation,
    /// The page after the one read.
    Next,
    Map,
    Figures,
    #[default]
    #[serde(other)]
    Pages,
}

impl Column {
    /// Its name in the window; translated where it is shown.
    pub fn label(self) -> &'static str {
        match self {
            Column::Pages => "原文",
            Column::Translation => "译文",
            Column::Next => "下一页",
            Column::Map => "导图",
            Column::Figures => "图片",
        }
    }
}

/// The most columns the reader shows.
pub const MAX_COLUMNS: usize = 3;
/// The most layouts of the person's own: the menu is still one to look over.
pub const MAX_OWN: usize = 12;
/// The most characters of a name: it stands on the button.
pub const MAX_NAME: usize = 20;

/// A layout: one of the person's own, or the window as it stands (then without an id and a name).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Layout {
    pub id: String,
    pub name: String,
    pub room: Room,
    pub chat: Chat,
    /// The paper is at the left of the conversation beside it.
    pub pdf_first: bool,
    /// The narrow list of papers is there while the paper is asked about.
    pub list: bool,
    /// The columns of the reader, in the order they stand in.
    pub columns: Vec<Column>,
    /// Two of them stand one over the other.
    pub stacked: bool,
    /// The translation is written on the pages themselves.
    pub in_place: bool,
    /// The widths the conversation and the list were dragged to; 0 is what they come with.
    pub chat_width: f32,
    pub list_width: f32,
}

impl Layout {
    pub fn translates(&self) -> bool {
        self.columns.contains(&Column::Translation)
    }

    /// The same layout with nothing in it that says nothing: what only matters beside a conversation where there
    /// is none, and so on. Whatever a settings file holds becomes a layout the window can show.
    pub fn normal(mut self) -> Layout {
        // One map and one column of figures, and the paper itself is always there.
        let mut columns: Vec<Column> = vec![];
        for column in std::mem::take(&mut self.columns) {
            let once = matches!(column, Column::Map | Column::Figures);
            if columns.len() < MAX_COLUMNS && !(once && columns.contains(&column)) { columns.push(column) }
        }
        if !columns.iter().any(|column| matches!(column, Column::Pages | Column::Translation)) {
            columns.truncate(MAX_COLUMNS - 1);
            columns.insert(0, Column::Pages);
        }
        self.columns = columns;
        if self.chat == Chat::Away {
            (self.list, self.pdf_first, self.chat_width, self.list_width) = (false, false, 0., 0.);
        } else {
            if self.room != Room::Panel { (self.room, self.list) = (Room::Window, false) }
            if self.chat == Chat::Floating { self.pdf_first = false }
        }
        if !self.translates() { self.in_place = false }
        if self.columns.len() != 2 { self.stacked = false }
        for width in [&mut self.chat_width, &mut self.list_width] { if !width.is_finite() || *width < 0. { *width = 0. } }
        self
    }

    /// Whether two are one layout. The widths do not count (a column dragged wider is the same layout), nor how
    /// two columns stand unless `exact`: a window that becomes narrow puts a translation under its pages by itself.
    fn same(&self, other: &Layout, exact: bool) -> bool {
        let bare = |layout: &Layout| {
            let mut layout = layout.clone().normal();
            (layout.id, layout.name, layout.chat_width, layout.list_width) = (String::new(), String::new(), 0., 0.);
            if !exact { layout.stacked = false }
            layout
        };
        bare(self) == bare(other)
    }
}

/// The layout of the person's own that the window stands in.
pub fn own<'a>(layouts: &'a [Layout], now: &Layout) -> Option<&'a Layout> {
    layouts.iter().find(|layout| layout.same(now, true)).or_else(|| layouts.iter().find(|layout| layout.same(now, false)))
}

/// A name as it is kept: one line, no longer than the button has room for.
pub fn clean_name(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_NAME).collect::<String>().trim_end().to_string()
}

/// The place of the layout with this name, case aside.
pub fn named(layouts: &[Layout], name: &str) -> Option<usize> {
    let name = clean_name(name).to_lowercase();
    layouts.iter().position(|layout| clean_name(&layout.name).to_lowercase() == name)
}

/// Why a name is none a layout can have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    Unnamed,
    /// One of those that come with the window.
    Preset,
    /// Another of the person's own has it (`rename`).
    Taken,
    /// There are `MAX_OWN` already.
    Full,
}

fn name_for(name: &str) -> Result<String, Refused> {
    let name = clean_name(name);
    if name.is_empty() { return Err(Refused::Unnamed) }
    if Preset::ALL.iter().any(|preset| preset.label() == name) { return Err(Refused::Preset) }
    Ok(name)
}

/// The layouts under other names (`names` by id), without those that have none there any more: 管理我的版面 saved.
/// Nothing is changed when one of the names is none.
pub fn rename(layouts: &[Layout], names: &[(String, String)]) -> Result<Vec<Layout>, Refused> {
    let mut out: Vec<Layout> = vec![];
    for (id, name) in names {
        let Some(layout) = layouts.iter().find(|layout| &layout.id == id) else { continue };
        let name = name_for(name)?;
        if named(&out, &name).is_some() { return Err(Refused::Taken) }
        out.push(Layout { name, ..layout.clone() });
    }
    Ok(out)
}

/// Keep the window as it stands (`now`) under a name: a new layout at the end, or in the place of the one that has
/// the name. The id it has.
pub fn keep(layouts: &mut Vec<Layout>, name: &str, now: Layout) -> Result<String, Refused> {
    let name = name_for(name)?;
    let mut made = now.normal();
    made.name = name;
    if let Some(at) = named(layouts, &made.name) {
        made.id = layouts[at].id.clone();
        layouts[at] = made;
        return Ok(layouts[at].id.clone());
    }
    if layouts.len() >= MAX_OWN { return Err(Refused::Full) }
    made.id = (1..).map(|n| format!("l{n}")).find(|id| layouts.iter().all(|layout| &layout.id != id)).unwrap_or_default();
    layouts.push(made);
    Ok(layouts.last().map(|layout| layout.id.clone()).unwrap_or_default())
}

/// What a settings file holds, made good: every layout one the window can show, with a name and an id of its own.
pub fn tidy(layouts: &mut Vec<Layout>) {
    for layout in std::mem::take(layouts) {
        let mut layout = layout.normal();
        layout.name = clean_name(&layout.name);
        if layout.name.is_empty() || layouts.len() >= MAX_OWN || layouts.iter().any(|other| other.id == layout.id) || layout.id.is_empty() { continue }
        layouts.push(layout);
    }
}

/// The layouts that come with the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Zen,
    Read,
    Translate,
}

impl Preset {
    pub const ALL: [Preset; 3] = [Preset::Zen, Preset::Read, Preset::Translate];

    pub fn key(self) -> &'static str {
        match self {
            Preset::Zen => "zen",
            Preset::Read => "read",
            Preset::Translate => "translate",
        }
    }

    pub fn from_key(key: &str) -> Option<Preset> {
        Preset::ALL.into_iter().find(|preset| preset.key() == key)
    }

    /// Its name in the window; translated where it is shown.
    pub fn label(self) -> &'static str {
        match self {
            Preset::Zen => "极简阅读",
            Preset::Read => "阅读",
            Preset::Translate => "对照译文",
        }
    }

    /// The preset the window stands in. 对照译文 is what is read and takes whatever room the paper has; the pages alone
    /// are 极简阅读 without the tools, else 阅读.
    pub fn of(now: &Layout) -> Option<Preset> {
        let now = now.clone().normal();
        if now.chat != Chat::Away { return None }
        match now.columns[..] {
            [Column::Pages, Column::Translation] | [Column::Translation] => Some(Preset::Translate),
            [Column::Pages] if now.room == Room::Bare => Some(Preset::Zen),
            [Column::Pages] => Some(Preset::Read),
            _ => None,
        }
    }

    /// What the preset makes of a window where the paper has `room` (and is `asked` about, its conversation with it),
    /// `in_place` being how the person has translations. A paper that had the window keeps it.
    pub fn layout(self, room: Room, asked: bool, in_place: bool) -> Layout {
        let wide = if asked && room == Room::Panel { Room::Window } else { room };
        let (room, columns) = match self {
            Preset::Zen => (Room::Bare, vec![Column::Pages]),
            Preset::Read => (if wide == Room::Bare { Room::Window } else { wide }, vec![Column::Pages]),
            Preset::Translate => (wide, if in_place { vec![Column::Translation] } else { vec![Column::Pages, Column::Translation] }),
        };
        Layout { room, columns, in_place, ..Layout::default() }.normal()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 对话在右，原文、译文、导图三栏，占满窗口: what 精读 was, and a map.
    fn study() -> Layout {
        Layout { room: Room::Window, chat: Chat::Beside, pdf_first: true, columns: vec![Column::Pages, Column::Translation, Column::Map], chat_width: 420., ..Layout::default() }
    }

    #[test]
    fn a_preset_is_known_by_what_it_makes() {
        for preset in Preset::ALL {
            assert_eq!(Preset::from_key(preset.key()), Some(preset));
            for room in [Room::Panel, Room::Window, Room::Bare] {
                for asked in [false, true] {
                    for in_place in [false, true] {
                        assert_eq!(Preset::of(&preset.layout(room, asked, in_place)), Some(preset), "{preset:?} {room:?} {asked} {in_place}");
                    }
                }
            }
        }
        // A paper asked about had the window: 阅读 leaves it the window.
        assert_eq!(Preset::Read.layout(Room::Panel, true, false).room, Room::Window);
        assert_eq!(Preset::Read.layout(Room::Panel, false, false).room, Room::Panel);
        assert_eq!(Preset::Read.layout(Room::Bare, false, false).room, Room::Window);
        assert_eq!(Preset::Translate.layout(Room::Bare, false, false).room, Room::Bare);
    }

    #[test]
    fn what_is_no_preset_has_no_name_of_one() {
        // Asked about, or with a column more: 提问 and 精读 are no presets.
        assert_eq!(Preset::of(&study()), None);
        assert_eq!(Preset::of(&Layout { chat: Chat::Beside, list: true, ..Layout::default() }), None);
        assert_eq!(Preset::of(&Layout { columns: vec![Column::Pages, Column::Pages], ..Layout::default() }), None);
        assert_eq!(Preset::of(&Layout { columns: vec![Column::Pages, Column::Map], ..Layout::default() }), None);
    }

    #[test]
    fn a_layout_is_kept_found_again_and_replaced() {
        let mut layouts = vec![];
        let id = keep(&mut layouts, "  我的\n精读 ", study()).unwrap();
        assert_eq!((layouts[0].name.as_str(), id.as_str()), ("我的 精读", "l1"));
        // Dragged to another width it is the same layout; with the conversation on the other side it is not.
        assert_eq!(own(&layouts, &Layout { chat_width: 300., ..study() }).map(|l| l.id.as_str()), Some("l1"));
        assert_eq!(own(&layouts, &Layout { pdf_first: false, ..study() }), None);
        // The same name is the same layout, as the window stands now.
        assert_eq!(keep(&mut layouts, "我的 精读", Layout { pdf_first: false, ..study() }).as_deref(), Ok("l1"));
        assert_eq!((layouts.len(), layouts[0].pdf_first), (1, false));
        assert_eq!(keep(&mut layouts, "b", study()).as_deref(), Ok("l2"));
        // An id is free again once its layout went.
        layouts.remove(0);
        assert_eq!(keep(&mut layouts, "c", study()).as_deref(), Ok("l1"));
        assert_eq!(keep(&mut layouts, " \n", study()), Err(Refused::Unnamed));
        assert_eq!(keep(&mut layouts, "阅读", study()), Err(Refused::Preset));
        while layouts.len() < MAX_OWN { let name = format!("n{}", layouts.len()); keep(&mut layouts, &name, study()).unwrap(); }
        assert_eq!(keep(&mut layouts, "one more", study()), Err(Refused::Full));
        assert!(keep(&mut layouts, "B", study()).is_ok());
    }

    #[test]
    fn names_are_changed_together_or_not_at_all() {
        let mut layouts = vec![];
        for name in ["a", "b", "c"] { keep(&mut layouts, name, study()).unwrap(); }
        let names = |pairs: &[(&str, &str)]| pairs.iter().map(|(id, name)| (id.to_string(), name.to_string())).collect::<Vec<_>>();
        // Two that change names with each other, and one let go.
        let done = rename(&layouts, &names(&[("l1", "b"), ("l2", " a ")])).unwrap();
        assert_eq!(done.iter().map(|l| (l.id.as_str(), l.name.as_str())).collect::<Vec<_>>(), [("l1", "b"), ("l2", "a")]);
        assert_eq!(done[0].columns, layouts[0].columns);
        assert_eq!(rename(&layouts, &names(&[("l1", "b"), ("l2", "B")])), Err(Refused::Taken));
        assert_eq!(rename(&layouts, &names(&[("l1", "")])), Err(Refused::Unnamed));
        assert_eq!(rename(&layouts, &names(&[("l1", "阅读")])), Err(Refused::Preset));
        assert_eq!(rename(&layouts, &[]), Ok(vec![]));
    }

    #[test]
    fn two_that_differ_in_how_they_stand_are_told_apart_where_they_can_be() {
        let pair = |stacked| Layout { columns: vec![Column::Pages, Column::Map], stacked, ..Layout::default() };
        let mut layouts = vec![];
        keep(&mut layouts, "side", pair(false)).unwrap();
        // Alone, it is also the one a narrow window stacked by itself.
        assert_eq!(own(&layouts, &pair(true)).map(|l| l.name.as_str()), Some("side"));
        keep(&mut layouts, "over", pair(true)).unwrap();
        assert_eq!(own(&layouts, &pair(true)).map(|l| l.name.as_str()), Some("over"));
        assert_eq!(own(&layouts, &pair(false)).map(|l| l.name.as_str()), Some("side"));
    }

    #[test]
    fn whatever_is_read_is_a_layout_the_window_can_show() {
        let read: Layout = serde_json::from_str(r#"{"id":"l1","name":"x","room":"sphere","chat":"beside","columns":["map","map","figures","hologram","pages"],"chatWidth":-4,"later":1}"#).unwrap();
        let read = read.normal();
        assert_eq!((read.room, read.chat, read.chat_width), (Room::Panel, Chat::Beside, 0.));
        assert_eq!(read.columns, [Column::Map, Column::Figures, Column::Pages]);
        assert_eq!(Layout::default().normal().columns, [Column::Pages]);
        assert_eq!(Layout { columns: vec![Column::Map, Column::Figures], ..Layout::default() }.normal().columns, [Column::Pages, Column::Map, Column::Figures]);
        // Beside a conversation there is no bare reading; without one its side says nothing.
        let odd = Layout { room: Room::Bare, list: true, ..study() }.normal();
        assert_eq!((odd.room, odd.list), (Room::Window, false));
        assert!(!Layout { chat: Chat::Away, ..study() }.normal().pdf_first);
        let written = serde_json::to_string(&study()).unwrap();
        assert_eq!(serde_json::from_str::<Layout>(&written).unwrap(), study());

        let named = |id: &str, name: &str| Layout { id: id.into(), name: name.into(), ..study() };
        let mut layouts = vec![named("l1", "a"), named("l1", "b"), named("l2", "  "), named("", "c"), named("l3", "d")];
        tidy(&mut layouts);
        assert_eq!(layouts.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["a", "d"]);
    }
}
