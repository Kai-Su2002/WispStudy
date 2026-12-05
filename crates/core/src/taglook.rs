//! How a library's tags stand in the sidebar (#508): by name or by how many papers they are on, the ones kept at the
//! top, and the colours given to some. Kept in `library.json` (`LibraryInfo::tag_look`), so it goes where the folder
//! goes; the tags themselves are on the papers, and none of this changes what a tag is or finds.
//!
//! A tag is known here by its `filter::branch_key`, as it is in the tree: case and width aside.

use crate::filter::{branch_key, moved, tag_under};
use crate::libraries::is_color;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TagLook {
    /// The most used first; otherwise by name (`name_order`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub by_count: bool,
    /// The tags kept over the others of their branch, in this order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pinned: Vec<String>,
    /// The colour of a tag that has one: a key of `libraries::COLORS`, or `#RRGGBB`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub colors: BTreeMap<String, String>,
}

impl TagLook {
    /// Nothing set: a library's file is written without it.
    pub fn is_plain(&self) -> bool {
        *self == TagLook::default()
    }

    /// The colour given to a tag, if one was.
    pub fn color(&self, tag: &str) -> Option<&str> {
        if self.colors.is_empty() { return None }
        self.colors.get(&branch_key(tag)).map(String::as_str).filter(|color| is_color(color))
    }

    /// A tag in a colour of `COLORS` or `#RRGGBB`; with anything else it has none.
    pub fn paint(&mut self, tag: &str, color: &str) {
        let key = branch_key(tag);
        if is_color(color) { self.colors.insert(key, color.to_string()); } else { self.colors.remove(&key); }
    }

    /// Where a branch key stands among those kept at the top.
    pub fn place(&self, key: &str) -> Option<usize> {
        self.pinned.iter().position(|kept| kept == key)
    }

    pub fn pinned(&self, tag: &str) -> bool {
        self.place(&branch_key(tag)).is_some()
    }

    /// A tag to the very top, whether it was kept there or not, so a few of them come in any order; or let go.
    pub fn pin(&mut self, tag: &str, top: bool) {
        let key = branch_key(tag);
        self.pinned.retain(|kept| *kept != key);
        if top { self.pinned.insert(0, key) }
    }

    /// A branch renamed (`Some`) or taken off every paper (`None`): what was set for it and for what is under it
    /// follows. Renamed onto a tag that has a colour of its own, that one stays.
    pub fn retag(&mut self, tag: &str, name: Option<&str>) {
        let follow = |key: &str| if tag_under(key, tag) { name.and_then(|name| moved(key, tag, name)).map(|new| branch_key(&new)) } else { Some(key.to_string()) };
        let mut pinned: Vec<String> = vec![];
        for key in self.pinned.iter().filter_map(|key| follow(key)) { if !pinned.contains(&key) { pinned.push(key) } }
        self.pinned = pinned;
        let (going, mut colors): (BTreeMap<String, String>, BTreeMap<String, String>) = std::mem::take(&mut self.colors).into_iter().partition(|(key, _)| tag_under(key, tag));
        for (key, color) in going { if let Some(key) = follow(&key) { colors.entry(key).or_insert(color); } }
        self.colors = colors;
    }
}

/// What names are put in order by: letters by the alphabet, case aside, and Chinese after them by its reading
/// (拼音). The common characters (the 3755 of GB 2312's first level) are laid out by reading in that set, so their
/// place there is the order; the rare ones follow them. A `/` comes before everything, so a tag stands right before
/// the ones under it. Digits are read as the number they write: 2 comes before 10.
pub fn name_order(name: &str) -> Vec<u32> {
    let name = name.to_lowercase();
    let (mut chars, mut order) = (name.chars().peekable(), vec![]);
    while let Some(c) = chars.next() {
        if let Some(digit) = c.to_digit(10) {
            let mut number = digit;
            while let Some(digit) = chars.peek().and_then(|c| c.to_digit(10)) {
                number = number.saturating_mul(10).saturating_add(digit);
                chars.next();
            }
            order.extend(['0' as u32, number]);
        } else {
            order.push(letter_order(c));
        }
    }
    order
}

fn letter_order(c: char) -> u32 {
    match c {
        '/' | '／' => 0,
        '\u{4E00}'..='\u{9FFF}' => {
            let mut buffer = [0; 4];
            let (bytes, _, missing) = encoding_rs::GBK.encode(c.encode_utf8(&mut buffer));
            match bytes.as_ref() {
                [high @ 0xB0..=0xD7, low @ 0xA1..=0xFE] if !missing => 0x11_0000 + ((*high as u32) << 8) + *low as u32,
                _ => 0x12_0000 + c as u32,
            }
        }
        c => c as u32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_in_the_order_of_their_letters_and_readings() {
        let mut names = ["综述", "Zotero", "植物", "单细胞/植物", "atlas", "机器学习", "单细胞", "ApoE", "单细胞图谱", "癌症", "10x"];
        names.sort_by_key(|name| name_order(name));
        assert_eq!(names, ["10x", "ApoE", "atlas", "Zotero", "癌症", "单细胞", "单细胞/植物", "单细胞图谱", "机器学习", "植物", "综述"]);
        let mut names = ["keyword 10", "keyword 2", "keyword 1", "keyword", "10x", "2019"];
        names.sort_by_key(|name| name_order(name));
        assert_eq!(names, ["10x", "2019", "keyword", "keyword 1", "keyword 2", "keyword 10"]);
        // A character GB 2312 has not among the common ones comes after them, not before.
        assert!(name_order("綜述") > name_order("综述") && name_order("龘") > name_order("做"));
    }

    #[test]
    fn a_tag_is_kept_at_the_top_and_coloured_by_its_branch() {
        let mut look = TagLook::default();
        assert!(look.is_plain());
        look.pin("综述", true);
        look.pin("AI/大模型", true);
        assert_eq!(look.pinned, ["ai/大模型", "综述"]);
        // Kept already, it goes to the very top.
        look.pin("综述", true);
        assert_eq!((look.place("综述"), look.pinned("ai／大模型")), (Some(0), true));
        look.pin("综述", false);
        assert!(!look.pinned("综述"));
        look.paint("CAR-T", "rose");
        assert_eq!((look.color("car-t"), look.color("CAR")), (Some("rose"), None));
        // Anything that is no colour takes it away, and a key of another build is not drawn.
        look.paint("car-t", "");
        assert!(look.colors.is_empty());
        look.colors.insert("x".into(), "plaid".into());
        assert_eq!(look.color("x"), None);
        look.paint("x", "#12AB5F");
        assert_eq!(look.color("x"), Some("#12AB5F"));
    }

    #[test]
    fn what_was_set_follows_a_rename() {
        let mut look = TagLook { pinned: vec!["a/b".into(), "x".into()], colors: [("a", "rose"), ("a/b", "teal"), ("x", "green")].map(|(k, v)| (k.to_string(), v.to_string())).into(), ..Default::default() };
        look.retag("A", Some("X"));
        // Merged into `x`, which keeps its own colour.
        assert_eq!(look.pinned, ["x/b", "x"]);
        assert_eq!(look.colors, [("x", "green"), ("x/b", "teal")].map(|(k, v)| (k.to_string(), v.to_string())).into());
        look.retag("x", None);
        assert!(look.is_plain());
    }

    #[test]
    fn a_plain_look_is_not_written() {
        assert_eq!(serde_json::to_string(&TagLook::default()).unwrap(), "{}");
        let look = TagLook { by_count: true, ..Default::default() };
        assert_eq!(serde_json::from_str::<TagLook>(&serde_json::to_string(&look).unwrap()).unwrap(), look);
    }
}
