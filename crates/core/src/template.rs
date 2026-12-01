//! 写作模板: the sections a new manuscript starts with. Two are built in: a research paper, IMRaD with its
//! abstract named in the manuscript's language (`manuscript::imrad`), and a blank one, one text under no heading
//! (`Store::create_piece`). The person's own are kept in the settings (`Settings::write_templates`): a name and an
//! outline, written one section to a line, a line indented under the one before it a subsection of it (a grant
//! proposal's 立项依据, 研究内容, 研究方案, …). Each section is of the part its name says (`structure::canonical`),
//! else of the section it is under, else `other`, as the headings of a file taken in are.
//!
//! A manuscript made from a template keeps the outline it was made with (`manuscripts.started`): while it is still
//! that outline with no word written, it is the empty one 写作 opened the library with (`Store::manuscript_blank`)
//! and gives way to the first real one.

use crate::manuscript::{self, Manuscript, MOST_LEVELS, default_name, fit_levels, imrad, is_kind, LANGUAGES};
use crate::model::new_id;
use crate::store::Store;
use crate::structure;
use crate::time::now_iso;
use anyhow::{Result, bail};
use rusqlite::params;
use serde::{Deserialize, Serialize};

/// The key of the research paper's template; an empty key, or one of a template since removed, is it too.
pub const IMRAD: &str = "imrad";
/// The key of the blank one.
pub const BLANK: &str = "blank";
/// The built-in templates, (key, name), in the order they are listed, before the person's own.
pub const BUILT_IN: [(&str, &str); 2] = [(IMRAD, "研究论文（IMRaD）"), (BLANK, "空白稿件")];

/// A template of the person's own.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Template {
    /// Made once (`Template::new`): what the default names it by (`Settings::write_template`), whatever it is renamed to.
    pub id: String,
    pub name: String,
    /// In the order they are written.
    pub sections: Vec<Heading>,
}

/// A section of a template.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Heading {
    pub name: String,
    /// 1 a section, 2 a subsection of the section before it, up to `MOST_LEVELS` (`Section::level`).
    pub level: u8,
}

impl Template {
    /// A new one called `name` with these sections.
    pub fn new(name: &str, sections: Vec<Heading>) -> Template {
        Template { id: new_id("T"), name: name.trim().to_string(), sections }
    }

    /// The sections a manuscript made from it starts with: (name, kind, level), the levels such as an outline can have.
    pub fn outline(&self) -> Vec<(String, String, u8)> {
        let sections: Vec<&Heading> = self.sections.iter().filter(|heading| !heading.name.trim().is_empty()).collect();
        let mut levels: Vec<u8> = sections.iter().map(|heading| heading.level).collect();
        fit_levels(&mut levels);
        let mut outline: Vec<(String, String, u8)> = vec![];
        for (heading, level) in sections.into_iter().zip(levels) {
            let name = heading.name.trim().to_string();
            // A subsection whose name says no part is of the part of the section it is under: a method of 方法.
            let over = outline.iter().rev().find(|(_, _, above)| *above < level).map(|(_, kind, _)| kind.clone());
            let kind = structure::canonical(&name).filter(|kind| is_kind(kind)).map(str::to_string).or(over).unwrap_or_else(|| "other".to_string());
            outline.push((name, kind, level));
        }
        outline
    }
}

/// What a key names among the templates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Chosen<'a> {
    Imrad,
    Blank,
    Own(&'a Template),
}

/// The template `key` names among the built-in ones and `own`; one gone is IMRaD again.
pub fn chosen<'a>(key: &str, own: &'a [Template]) -> Chosen<'a> {
    match key {
        BLANK => Chosen::Blank,
        _ => own.iter().find(|template| template.id == key).map_or(Chosen::Imrad, Chosen::Own),
    }
}

impl Chosen<'_> {
    /// Its key: what `chosen` reads back.
    pub fn key(&self) -> &str {
        match self {
            Chosen::Imrad => IMRAD,
            Chosen::Blank => BLANK,
            Chosen::Own(template) => &template.id,
        }
    }

    /// The sections a manuscript in `language` made from it starts with: (name, kind, level). None for the blank one,
    /// which is one text under no heading; an own template with no section written is that too.
    pub fn outline(&self, language: &str) -> Vec<(String, String, u8)> {
        match self {
            Chosen::Imrad => imrad(language).into_iter().map(|(name, kind)| (name, kind.to_string(), 1)).collect(),
            Chosen::Blank => vec![],
            Chosen::Own(template) => template.outline(),
        }
    }
}

/// An outline as it is typed: a section to a line, a line indented more than the one before it a subsection of
/// it, one indented as far as a line before it a section beside that one. Blank lines are nothing.
pub fn read(text: &str) -> Vec<Heading> {
    // How far each line in is: a tab is four spaces, an ideographic space two (what a Chinese keyboard types).
    let indent = |line: &str| line.chars().take_while(|c| c.is_whitespace()).map(|c| match c { '\t' => 4, '\u{3000}' => 2, _ => 1 }).sum::<usize>();
    let mut stack: Vec<usize> = vec![];
    let mut sections = vec![];
    for line in text.lines() {
        let name = line.trim();
        if name.is_empty() { continue }
        let at = indent(line);
        while stack.last().is_some_and(|last| *last > at) { stack.pop(); }
        if stack.last() != Some(&at) { stack.push(at) }
        sections.push(Heading { name: name.to_string(), level: stack.len().min(u8::MAX as usize) as u8 });
    }
    let mut levels: Vec<u8> = sections.iter().map(|heading| heading.level).collect();
    fit_levels(&mut levels);
    for (heading, level) in sections.iter_mut().zip(levels) { heading.level = level }
    sections
}

/// The sections as `read` reads them: two spaces in for each level under the first.
pub fn written(sections: &[Heading]) -> String {
    sections.iter().map(|heading| format!("{}{}", "  ".repeat(heading.level.clamp(1, MOST_LEVELS) as usize - 1), heading.name)).collect::<Vec<_>>().join("\n")
}

/// The outline as the blank check compares it: a line for each section, of its level, its kind, whether it stands
/// under no heading and its name, a name that is the default of its part in some language (`default_name`, 正文
/// and Text for a text under no heading) left out, since a change of the manuscript's language renames it.
pub(crate) fn shape<'a>(sections: impl IntoIterator<Item = (&'a str, &'a str, u8, bool)>) -> String {
    let plain = |name: &'a str, kind: &str, bare: bool| {
        let default = if bare { matches!(name, "正文" | "Text") } else { LANGUAGES.iter().any(|(code, _)| default_name(kind, code) == name) };
        if default { "" } else { name }
    };
    sections.into_iter().map(|(name, kind, level, bare)| format!("{level}\t{kind}\t{}\t{}", u8::from(bare), plain(name, kind, bare))).collect::<Vec<_>>().join("\n")
}

/// The shape of a manuscript made with no template's outline kept: IMRaD.
pub(crate) fn imrad_shape() -> String {
    shape(imrad(manuscript::DEFAULT_LANGUAGE).iter().map(|(name, kind)| (name.as_str(), *kind, 1, false)))
}

impl Store {
    /// A new manuscript from a template, its sections named as the template names them (IMRaD's in the manuscript's language).
    pub fn create_from_template(&mut self, title: &str, language: &str, template: Chosen) -> Result<Manuscript> {
        let outline = template.outline(language);
        let made = match (template, outline.is_empty()) {
            (Chosen::Imrad, _) => return self.create_manuscript(title, language),
            (_, true) => self.create_piece(title, language)?,
            (_, false) => self.create_outlined(title, language, &outline)?,
        };
        // What it was made as, for the blank check: still that, with nothing written, it is the empty one to write in.
        let started = shape(made.sections.iter().map(|section| (section.name.as_str(), section.kind.as_str(), section.level, section.bare)));
        self.db.execute("UPDATE manuscripts SET started = ?2 WHERE id = ?1", params![made.id, started])?;
        Ok(made)
    }

    /// A new manuscript with these sections, (name, kind, level), and nothing written in them.
    fn create_outlined(&mut self, title: &str, language: &str, outline: &[(String, String, u8)]) -> Result<Manuscript> {
        if !manuscript::is_language(language) { bail!("不认识这种语言：{language}") }
        let (id, now) = (new_id("M"), now_iso());
        let tx = self.db.transaction()?;
        tx.execute("INSERT INTO manuscripts(id, title, language, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)", params![id, title.trim(), language, now])?;
        for (position, (name, kind, level)) in outline.iter().enumerate() {
            tx.execute("INSERT INTO manuscript_sections(id, manuscript_id, position, name, kind, body, updated_at, level) VALUES (?1, ?2, ?3, ?4, ?5, '', ?6, ?7)", params![new_id("S"), id, position as i64, name, kind, now, level])?;
        }
        tx.commit()?;
        self.manuscript(&id)?.ok_or_else(|| anyhow::anyhow!("新稿件保存后未找到"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heading(name: &str, level: u8) -> Heading {
        Heading { name: name.into(), level }
    }

    #[test]
    fn an_outline_is_read_from_its_indents() {
        let typed = "立项依据\n  研究意义\n  国内外现状\n\n研究内容\n\t目标\n\t\t关键问题\n    更深的一行\n研究方案\n 　 \n创新点";
        assert_eq!(read(typed), [heading("立项依据", 1), heading("研究意义", 2), heading("国内外现状", 2), heading("研究内容", 1), heading("目标", 2), heading("关键问题", 3), heading("更深的一行", 2), heading("研究方案", 1), heading("创新点", 1)]);
        // An ideographic space is an indent too, and an outline can go no deeper than a manuscript's.
        assert_eq!(read("　引言\n背景\n　　细节\n　　　　更深\n　　　　　　再深"), [heading("引言", 1), heading("背景", 1), heading("细节", 2), heading("更深", 3), heading("再深", 3)]);
        // What `written` writes is read back as it was.
        let sections = read(typed);
        assert_eq!(read(&written(&sections)), sections);
        assert_eq!(written(&[heading("A", 1), heading("B", 2), heading("C", 3)]), "A\n  B\n    C");
    }

    #[test]
    fn a_templates_sections_are_of_the_part_their_names_say() {
        let template = Template::new(" 基金申请书 ", read("摘要\n研究背景\n  国内外研究现状\n研究方案\n  实验方法\n  技术路线\n预期结果\n参考文献"));
        assert!(template.id.starts_with('T'));
        assert_eq!(template.name, "基金申请书");
        let outline = template.outline();
        let kinds: Vec<(&str, &str, u8)> = outline.iter().map(|(name, kind, level)| (name.as_str(), kind.as_str(), *level)).collect();
        assert_eq!(kinds, [
            ("摘要", "abstract", 1),
            ("研究背景", "introduction", 1),
            // A subsection whose name says no part is of the one it is under.
            ("国内外研究现状", "introduction", 2),
            ("研究方案", "other", 1),
            ("实验方法", "methods", 2),
            ("技术路线", "other", 2),
            ("预期结果", "other", 1),
            // The back matter is no part of the text a candidate comes from.
            ("参考文献", "other", 1),
        ]);
    }

    #[test]
    fn a_key_names_a_template_and_one_gone_is_imrad() {
        let own = vec![Template::new("本子", read("立项依据\n研究内容"))];
        assert_eq!(chosen("", &own), Chosen::Imrad);
        assert_eq!(chosen(IMRAD, &own), Chosen::Imrad);
        assert_eq!(chosen(BLANK, &own), Chosen::Blank);
        assert_eq!(chosen(&own[0].id, &own), Chosen::Own(&own[0]));
        assert_eq!(chosen("T-gone", &own), Chosen::Imrad);
        assert_eq!(chosen(&own[0].id, &own).key(), own[0].id);
        assert_eq!(Chosen::Imrad.outline("zh").iter().map(|(name, _, _)| name.as_str()).collect::<Vec<_>>(), ["摘要", "导言", "方法", "结果", "讨论"]);
        assert!(Chosen::Blank.outline("en").is_empty());
    }

    #[test]
    fn a_manuscript_is_made_from_a_template() {
        let mut store = Store::in_memory(std::path::Path::new("/tmp/wisp-template-test")).unwrap();
        let own = [Template::new("本子", read("立项依据\n  研究意义\n研究方法\n参考文献")), Template::new("空的", vec![heading("  ", 1)])];
        let made = store.create_from_template("", "zh", Chosen::Own(&own[0])).unwrap();
        let shown: Vec<(&str, &str, u8, bool)> = made.sections.iter().map(|section| (section.name.as_str(), section.kind.as_str(), section.level, section.bare)).collect();
        assert_eq!(shown, [("立项依据", "other", 1, false), ("研究意义", "other", 2, false), ("研究方法", "methods", 1, false), ("参考文献", "other", 1, false)]);
        assert_eq!(made.language, "zh");
        let paper = store.create_from_template("Roots", "en", Chosen::Imrad).unwrap();
        assert_eq!((paper.title.as_str(), paper.sections.iter().map(|section| section.name.as_str()).collect::<Vec<_>>()), ("Roots", vec!["Abstract", "Introduction", "Methods", "Results", "Discussion"]));
        // The blank one, and a template with no section written, are one text under no heading.
        for template in [Chosen::Blank, Chosen::Own(&own[1])] {
            let piece = store.create_from_template("", "zh", template).unwrap();
            assert_eq!(piece.sections.iter().map(|section| (section.name.as_str(), section.bare)).collect::<Vec<_>>(), [("正文", true)]);
        }
        assert!(store.create_from_template("", "xx", Chosen::Own(&own[0])).is_err());
    }

    #[test]
    fn one_made_from_a_template_is_blank_until_something_is_done_with_it() {
        let mut store = Store::in_memory(std::path::Path::new("/tmp/wisp-template-test")).unwrap();
        let own = Template::new("本子", read("立项依据\n  研究意义\n方法"));
        let blank = store.create_from_template("", "zh", Chosen::Own(&own)).unwrap();
        assert!(store.manuscript_blank(&blank.id).unwrap());
        // A change of its language renames what is a default name (方法 → Methods): it is still the one it was made as.
        store.set_manuscript_language(&blank.id, "en").unwrap();
        assert_eq!(store.manuscript(&blank.id).unwrap().unwrap().sections[2].name, "Methods");
        assert!(store.manuscript_blank(&blank.id).unwrap());
        // A section of the person's own, a word, a name changed: no more.
        let added = store.create_from_template("", "zh", Chosen::Own(&own)).unwrap();
        store.add_section(&added.id, "研究基础", "other").unwrap();
        let written = store.create_from_template("", "zh", Chosen::Own(&own)).unwrap();
        store.save_section_body(&written.sections[1].id, "很重要。").unwrap();
        let renamed = store.create_from_template("", "zh", Chosen::Own(&own)).unwrap();
        store.edit_section(&renamed.sections[0].id, "立项依据与意义", "other").unwrap();
        for manuscript in [&added, &written, &renamed] { assert!(!store.manuscript_blank(&manuscript.id).unwrap(), "{}", manuscript.id) }
        // The blank one made from a template, in either language, is blank as IMRaD's is.
        let piece = store.create_from_template("", "en", Chosen::Blank).unwrap();
        assert!(store.manuscript_blank(&piece.id).unwrap());
        store.set_manuscript_language(&piece.id, "zh").unwrap();
        assert!(store.manuscript_blank(&piece.id).unwrap());
        // One the home page begins, a piece no template made, is kept though nothing is written in it.
        let begun = store.create_piece("", "zh").unwrap();
        assert!(!store.manuscript_blank(&begun.id).unwrap());
        // A real one made: the empty ones give way to it.
        let real = store.create_from_template("根毛", "zh", Chosen::Own(&own)).unwrap();
        let mut retired = store.retire_blank_manuscripts(&real.id).unwrap();
        retired.sort();
        let mut expected = vec![blank.id.clone(), piece.id.clone()];
        expected.sort();
        assert_eq!(retired, expected);
    }
}
