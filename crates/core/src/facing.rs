//! 译稿 as an assistant reads and writes it: the two languages of a manuscript that keeps a version of itself
//! (`follow`), paragraph beside paragraph, through three tools. `read_translation` (`read`) gives a section's
//! paragraphs each with its translation and how the two stand; `edit_translation` (`edit`) changes translations
//! where their words stand; `write_translation` (`write`) writes the whole translation of one paragraph.
//!
//! Structure is the primary's alone: nothing here adds, takes out or moves a paragraph, and nothing here touches
//! the primary's words (`compose` does that). A paragraph is named by its number in its section as `read` gives
//! it: 0 is the section's name, the paragraphs that say something count from 1.
//!
//! What an assistant wrote is kept as the person's (`Kept::edited`: no run of the translation model writes over
//! it) and marked `assisted` until the person has read it over. The person's own words it takes the place of
//! are set aside first (`Kept::gone`), once: they are not dropped on a model's word.

use crate::ai::language_name;
use crate::compose::find_manuscript;
use crate::follow::{self, Kept, Part, State, Unit};
use crate::glossary::{self, Lack};
use crate::manuscript::{self, LANGUAGES, Manuscript, Section};
use crate::revise::{self, Edit, Placed};
use crate::store::Store;
use crate::time::now_iso;
use anyhow::{Result, bail};
use serde_json::{Value, json};

/// The three tools, and the two of them that write a version.
pub const TOOLS: [&str; 3] = ["read_translation", "edit_translation", "write_translation"];
pub const WRITES: [&str; 2] = ["edit_translation", "write_translation"];

fn word<'a>(args: &'a Value, key: &str) -> &'a str {
    args[key].as_str().unwrap_or("").trim()
}

/// A language as a sentence for the caller names it: 「英文（en）」.
fn said(code: &str) -> String {
    format!("{}（{code}）", language_name(code))
}

/// A version of a manuscript found against the primary as it now stands (`follow::align`, `settle`): in memory,
/// nothing saved.
struct Standing {
    manuscript: Manuscript,
    language: String,
    units: Vec<Unit>,
    kept: Vec<Kept>,
    pairs: Vec<Option<usize>>,
}

impl Standing {
    /// What is kept of a unit, when it says something.
    fn kept_at(&self, u: usize) -> Option<&Kept> {
        self.pairs[u].map(|k| &self.kept[k]).filter(|kept| !kept.text.trim().is_empty())
    }

    /// A unit's translation with its citations as the primary writes them.
    fn written(&self, u: usize) -> Option<String> {
        self.kept_at(u).map(|kept| follow::as_written(&kept.text, &self.units[u].cites))
    }

    /// The units of a section a translation is kept of, each with the number a caller names it by: 0 its name,
    /// its paragraphs from 1.
    fn numbered(&self, section: &str) -> Vec<(usize, usize)> {
        let mut paragraph = 0;
        self.units.iter().enumerate().filter(|(_, unit)| unit.section == section && unit.part != Part::Title).map(|(u, unit)| {
            if unit.part == Part::Text { paragraph += 1 }
            (if unit.part == Part::Name { 0 } else { paragraph }, u)
        }).collect()
    }
}

/// The version a call is about: `manuscript` by id or title, `language` by code or name, the only version when
/// none is said. A manuscript without one is not given one here: a version begins with a pass of the
/// translation model over the whole manuscript, which the person starts in the window.
fn standing(store: &Store, args: &Value) -> Result<Standing> {
    let manuscript = find_manuscript(store, word(args, "manuscript"))?;
    let versions = store.version_languages()?.remove(&manuscript.id).unwrap_or_default();
    let title = manuscript.shown_title().to_string();
    if versions.is_empty() { bail!("《{title}》还没有译稿，只有用{}写的主稿。译稿由用户在写作页打开（稿件上方的语言图标）；改主稿用 edit_section。", language_name(&manuscript.language)) }
    let listed = || versions.iter().map(|code| said(code)).collect::<Vec<_>>().join("、");
    let language = match word(args, "language") {
        "" if versions.len() == 1 => versions[0].clone(),
        "" => bail!("《{title}》有 {} 种译稿，用 language 指定一种：{}", versions.len(), listed()),
        wanted => {
            let lower = wanted.to_lowercase();
            let Some(code) = LANGUAGES.iter().find(|(code, name)| *code == lower || *name == wanted || language_name(wanted) == *name).map(|(code, _)| *code) else { bail!("不认识这种语言：{wanted}。《{title}》的译稿：{}", listed()) };
            if code == manuscript.language { bail!("《{title}》的主稿就是用{}写的：改主稿用 edit_section。它的译稿：{}", language_name(code), listed()) }
            if !versions.iter().any(|known| known == code) { bail!("《{title}》没有{}译稿。现有：{}", language_name(code), listed()) }
            code.to_string()
        }
    };
    let units = follow::units(&manuscript);
    let kept = store.version_blocks(&manuscript.id, &language)?;
    let pairs = follow::align(&kept, &units);
    let settled = follow::settle(kept, &units, &pairs, &now_iso());
    Ok(Standing { manuscript, language, units, kept: settled.kept, pairs: settled.pairs })
}

/// The section a call names, by id or name.
fn section_named<'a>(manuscript: &'a Manuscript, wanted: &str) -> Result<&'a Section> {
    let names = || manuscript.sections.iter().map(|s| format!("「{}」", s.name)).collect::<Vec<_>>().join("、");
    if wanted.is_empty() { bail!("用 section 指定译文所在的一节（节的 ID 或名称）。现有：{}", names()) }
    let Some(section) = manuscript.sections.iter().find(|s| s.id == wanted).or_else(|| manuscript.sections.iter().find(|s| s.name == wanted)) else { bail!("这份稿件没有「{wanted}」这一节。现有：{}", names()) };
    Ok(section)
}

fn state_key(state: State) -> &'static str {
    match state {
        State::Untranslated => "untranslated",
        State::Translated => "translated",
        State::Edited => "edited",
        State::Changed => "changed",
    }
}

/// A kept source as a caller reads it: its citation placeholders are numbered as the citations stood when it was
/// translated, which is not kept, so each is said to be a citation and no more.
fn without_numbers(text: &str) -> String {
    let (mut out, mut rest) = (String::new(), text);
    while let Some(at) = rest.find("[@") {
        let after = &rest[at + 2..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        out.push_str(&rest[..at]);
        if digits > 0 && after[digits..].starts_with(']') {
            out.push_str("[引用]");
            rest = &after[digits + 1..];
        } else {
            out.push_str("[@");
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// The tool `read_translation`: a manuscript's primary and one of its versions side by side. Each section read
/// has its name and its paragraphs that say something, each with what the primary says (`source`), its
/// translation and how the two stand (`state`); a translation made from an earlier text of its paragraph also
/// says that text (`sourceWas`). With them the terms of the glossary those paragraphs hold and the
/// manuscript's standing requirement, which every translation is to follow.
pub fn read(store: &Store, args: &Value) -> Result<Value> {
    let standing = standing(store, args)?;
    let manuscript = &standing.manuscript;
    let sections: Vec<&Section> = match word(args, "section") {
        "" => manuscript.sections.iter().filter(|s| !s.body.trim().is_empty()).collect(),
        wanted => vec![section_named(manuscript, wanted)?],
    };
    let numbers = manuscript::numbers(&manuscript.sections);
    let terms = glossary::pairs(&store.glossary()?, &manuscript.language, &standing.language);
    let mut held: Vec<(String, String)> = vec![];
    let unit_said = |u: usize| -> Value {
        let unit = &standing.units[u];
        let kept = standing.kept_at(u);
        let mut out = json!({"source": follow::as_written(&unit.sent, &unit.cites), "translation": standing.written(u).unwrap_or_default(), "state": state_key(follow::state(kept))});
        if let Some(kept) = kept.filter(|kept| kept.source != kept.anchor) { out["sourceWas"] = json!(without_numbers(&kept.source)) }
        out
    };
    let mut read = vec![];
    for section in sections {
        let at = manuscript.sections.iter().position(|s| s.id == section.id).unwrap_or(0);
        let mut one = json!({"id": section.id, "number": numbers.get(at), "name": section.name, "paragraphs": []});
        for (number, u) in standing.numbered(&section.id) {
            for pair in glossary::occurring(&standing.units[u].sent, &terms) {
                if !held.contains(&pair) { held.push(pair) }
            }
            let mut unit = unit_said(u);
            if number == 0 {
                one["nameTranslation"] = unit["translation"].take();
                continue;
            }
            unit["paragraph"] = json!(number);
            if let Some(list) = one["paragraphs"].as_array_mut() { list.push(unit) }
        }
        read.push(one);
    }
    let mut out = json!({"id": manuscript.id, "title": manuscript.shown_title(), "language": manuscript.language, "translation": standing.language, "sections": read});
    if let Some(u) = standing.units.iter().position(|unit| unit.part == Part::Title) { out["titleTranslation"] = json!(standing.written(u).unwrap_or_default()) }
    if !held.is_empty() { out["glossary"] = json!(held.iter().map(|(term, wanted)| json!({"term": term, "translation": wanted})).collect::<Vec<_>>()) }
    if !manuscript.requirement.trim().is_empty() { out["requirement"] = json!(manuscript.requirement.trim()) }
    Ok(out)
}

/// A unit's translation written by an assistant, citations as the primary writes them: kept as the person's and
/// marked `assisted`, from the source as it stands. The person's own words in its place are set aside first.
/// False when the unit already says this.
fn put(store: &mut Store, standing: &mut Standing, u: usize, written: &str) -> Result<bool> {
    let unit = standing.units[u].clone();
    let text = follow::placeheld(written, &unit.cites);
    let mut one = match standing.pairs[u] {
        Some(k) => standing.kept[k].clone(),
        None => Kept { position: u, ..follow::made(&unit, "") },
    };
    if one.text == text { return Ok(false) }
    let (id, language) = (standing.manuscript.id.clone(), standing.language.clone());
    if one.id != 0 && one.edited && !one.assisted && !one.text.trim().is_empty() {
        let mut aside = Kept { id: 0, gone: now_iso(), ..one.clone() };
        store.save_version_block(&id, &language, &mut aside)?;
        standing.kept.push(aside);
    }
    (one.text, one.source, one.edited, one.assisted) = (text, unit.sent.clone(), true, true);
    store.save_version_block(&id, &language, &mut one)?;
    match standing.pairs[u] {
        Some(k) => standing.kept[k] = one,
        None => {
            standing.kept.push(one);
            standing.pairs[u] = Some(standing.kept.len() - 1);
        }
    }
    Ok(true)
}

/// What a write hands back: the section, how many paragraphs now read otherwise, and what the paragraphs written
/// still lack that their source has, found with no model: a citation, a term of the glossary, a number.
fn done(store: &Store, standing: &Standing, section: &Section, written: &[(usize, usize)]) -> Result<Value> {
    let terms = glossary::pairs(&store.glossary()?, &standing.manuscript.language, &standing.language);
    let (mut cites, mut lacks) = (vec![], vec![]);
    for &(number, u) in written {
        let (unit, Some(kept)) = (&standing.units[u], standing.kept_at(u)) else { continue };
        if !follow::cites_kept(&unit.sent, &kept.text) { cites.push(number) }
        for lack in glossary::check(&unit.sent, &kept.text, &glossary::occurring(&unit.sent, &terms)) {
            lacks.push(match lack {
                Lack::Term { source, wanted } => json!({"paragraph": number, "term": source, "translation": wanted}),
                Lack::Number(number_said) => json!({"paragraph": number, "number": number_said}),
            });
        }
    }
    let mut out = json!({"manuscript": standing.manuscript.id, "translation": standing.language, "section": {"id": section.id, "name": section.name}, "paragraphs": written.len()});
    if !cites.is_empty() {
        out["citationsOff"] = json!(cites);
        out["citationsHint"] = json!("citationsOff 里的段落，译文的引用和原文对不上：原文（source）里的每处引用 [@Key] 都要原样出现在译文里对应的位置，不多不少。");
    }
    if !lacks.is_empty() {
        out["lacks"] = json!(lacks);
        out["lacksHint"] = json!("lacks 是译文里没有对上的地方：term 是原文里的术语，术语表要求译作 translation；number 是原文里有、译文里没有的数字。确实该改的用 edit_translation 改；有意不同时在对话里告诉用户。");
    }
    Ok(out)
}

/// The tool `edit_translation`: changes to the translations of one section, each made where its words stand in
/// the translation of one paragraph (or of the section's name). Words that stand in two paragraphs name
/// neither, and words that are in none change nothing: both are handed back (`missed`) with why.
pub fn edit(store: &mut Store, args: &Value) -> Result<Value> {
    let mut standing = standing(store, args)?;
    let section = section_named(&standing.manuscript, word(args, "section"))?.clone();
    let Some(edits) = args["edits"].as_array().filter(|edits| !edits.is_empty()) else { bail!("用 edits 给出要改的地方，每项是 old 和 new。要写出一整段的译文，用 write_translation。") };
    let numbered = standing.numbered(&section.id);
    // Each unit's translation as the changes leave it; none while it has no translation.
    let before: Vec<Option<String>> = numbered.iter().map(|(_, u)| standing.written(*u)).collect();
    let mut texts = before.clone();
    let mut missed = vec![];
    for one in edits {
        let (old, new) = (one["old"].as_str().unwrap_or(""), one["new"].as_str().unwrap_or(""));
        let mut miss = |why: String| missed.push(json!({"old": old, "why": why}));
        if old.trim().is_empty() {
            miss("old 是空的：译文跟着主稿的段落走，不能另加一段。写出一整段的译文用 write_translation。".into());
            continue;
        }
        // Where the words stand: as written before in any other way.
        let found: Vec<(usize, bool)> = texts.iter().enumerate().filter_map(|(n, text)| revise::find(text.as_deref()?, old, None).map(|(_, exact)| (n, exact))).collect();
        let exact: Vec<usize> = found.iter().filter(|(_, exact)| *exact).map(|(n, _)| *n).collect();
        let places = if exact.is_empty() { found.iter().map(|(n, _)| *n).collect() } else { exact };
        match places[..] {
            [] => miss("没有在这一节的译文里找到。old 要从 read_translation 读到的 translation 里逐字摘出。".into()),
            [n] => {
                let text = texts[n].clone().unwrap_or_default();
                match revise::place(&text, &Edit { old: old.to_string(), new: new.to_string() }, None) {
                    Placed::At(range, new) => {
                        let mut changed = text.clone();
                        changed.replace_range(range, &new);
                        if changed.trim().is_empty() { miss("这样改会把这一段的译文删空，没有改。".into()) } else { texts[n] = Some(changed) }
                    }
                    Placed::Same => {}
                    Placed::Missing => miss("没有在这一节的译文里找到。".into()),
                }
            }
            _ => miss(format!("在{}的译文里都有这段文字：把 old 写长一点，只对上其中一处。", places.iter().map(|n| if numbered[*n].0 == 0 { "节的名称".to_string() } else { format!("第 {} 段", numbered[*n].0) }).collect::<Vec<_>>().join("、"))),
        }
    }
    let mut written = vec![];
    for (n, (number, u)) in numbered.iter().enumerate() {
        let Some(text) = texts[n].as_ref().filter(|text| Some(*text) != before[n].as_ref()) else { continue };
        if put(store, &mut standing, *u, text)? { written.push((*number, *u)) }
    }
    let mut out = done(store, &standing, &section, &written)?;
    if !missed.is_empty() {
        out["missed"] = json!(missed);
        out["hint"] = json!("missed 里的地方没有改，原因见各项的 why。");
    }
    Ok(out)
}

/// The tool `write_translation`: the whole translation of one paragraph of a section (0: the section's name),
/// in place of what the version keeps for it, or where it keeps nothing yet.
pub fn write(store: &mut Store, args: &Value) -> Result<Value> {
    let mut standing = standing(store, args)?;
    let section = section_named(&standing.manuscript, word(args, "section"))?.clone();
    let numbered = standing.numbered(&section.id);
    let paragraphs = numbered.iter().filter(|(number, _)| *number > 0).count();
    let Some(wanted) = args["paragraph"].as_u64() else { bail!("用 paragraph 指定是第几段（read_translation 里每段的 paragraph；0 是这一节的名称）。「{}」有 {paragraphs} 段。", section.name) };
    let Some(&(number, u)) = numbered.iter().find(|(number, _)| *number as u64 == wanted) else {
        if wanted == 0 { bail!("「{}」的名称就是稿件的题目，没有单独的译文。", section.name) }
        bail!("「{}」只有 {paragraphs} 段有文字，没有第 {wanted} 段。先用 read_translation 读这一节，paragraph 用读到的编号。", section.name)
    };
    let text = word(args, "text");
    if text.is_empty() { bail!("text 是空的：用它给出这一段完整的译文。") }
    let written: Vec<(usize, usize)> = if put(store, &mut standing, u, text)? { vec![(number, u)] } else { vec![] };
    let mut out = done(store, &standing, &section, &written)?;
    // What the primary says there, so a call that named the wrong paragraph is seen at once.
    out["paragraph"] = json!({"number": number, "source": standing.units[u].sent.chars().take(40).collect::<String>()});
    Ok(out)
}

/// What a call of one of the two tools that write would do, in a line: for the card that asks the person first,
/// where the conversation is not the manuscript's own.
pub fn preview(store: &Store, name: &str, args: &Value) -> Result<Vec<String>> {
    let standing = standing(store, args)?;
    let section = section_named(&standing.manuscript, word(args, "section"))?;
    let head = format!("《{}》的{}译稿「{}」", standing.manuscript.shown_title(), language_name(&standing.language), section.name);
    Ok(match name {
        "edit_translation" => args["edits"].as_array().map(|edits| format!("{head}：改 {} 处", edits.len())).into_iter().collect(),
        _ => match (args["paragraph"].as_u64(), args["text"].as_str()) {
            (Some(0), Some(text)) => vec![format!("{head}：节名的译文写成「{}」", text.trim())],
            (Some(number), Some(text)) => vec![format!("{head}：第 {number} 段的译文换成新写的 {}", manuscript::length_said(text))],
            _ => vec![],
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const P1: &str = "根在紧实的土壤里长得很慢，这一点早有报道 [@Li2019]。";
    const P2: &str = "我们比较了三种土壤里主根的长度，每种 20 株。";
    const T1: &str = "Roots grow slowly in compacted soil, as reported before [@1].";
    const T2: &str = "We compared primary root length in three soils, 20 plants each.";

    /// A manuscript in Chinese with an English version: its first section has two paragraphs, both translated by the model.
    fn library() -> (Store, Manuscript) {
        let mut store = Store::in_memory(std::path::Path::new("")).unwrap();
        let made = store.create_manuscript("根的生长", "zh").unwrap();
        store.save_section_body(&made.sections[0].id, &format!("{P1}\n\n{P2}")).unwrap();
        store.add_version(&made.id, "en").unwrap();
        let manuscript = store.manuscript(&made.id).unwrap().unwrap();
        for (n, unit) in follow::units(&manuscript).iter().enumerate() {
            let text = match unit.sent.as_str() {
                sent if sent.starts_with("根在") => T1,
                sent if sent.starts_with("我们") => T2,
                "根的生长" => "Root growth",
                _ => continue,
            };
            store.save_version_block(&manuscript.id, "en", &mut Kept { position: n, ..follow::made(unit, text) }).unwrap();
        }
        (store, manuscript)
    }

    fn kept(store: &Store, manuscript: &Manuscript, starts: &str) -> Kept {
        store.version_blocks(&manuscript.id, "en").unwrap().into_iter().find(|kept| kept.gone.is_empty() && kept.anchor.starts_with(starts)).unwrap()
    }

    #[test]
    fn a_version_is_read_beside_the_primary() {
        let (mut store, manuscript) = library();
        let section = &manuscript.sections[0];
        let read = read(&store, &json!({"section": section.name})).unwrap();
        assert_eq!((read["language"].as_str(), read["translation"].as_str(), read["titleTranslation"].as_str()), (Some("zh"), Some("en"), Some("Root growth")));
        let paragraphs = read["sections"][0]["paragraphs"].as_array().unwrap();
        // Citations read as the primary writes them, in both languages.
        assert_eq!(paragraphs[0], json!({"paragraph": 1, "source": P1, "translation": "Roots grow slowly in compacted soil, as reported before [@Li2019].", "state": "translated"}));
        assert_eq!((paragraphs[1]["paragraph"].as_u64(), paragraphs[1]["translation"].as_str()), (Some(2), Some(T2)));
        // The name of a section has no translation yet: it is said to have none.
        assert_eq!(read["sections"][0]["nameTranslation"], "");
        // A paragraph the primary changed since: what it was made from is said, its citation a citation and no more.
        store.save_section_body(&section.id, &format!("{}\n\n{P2}", P1.replace("很慢", "更慢"))).unwrap();
        let read = super::read(&store, &json!({"section": section.id, "language": "英文"})).unwrap();
        let first = &read["sections"][0]["paragraphs"][0];
        assert_eq!((first["state"].as_str(), first["sourceWas"].as_str()), (Some("changed"), Some("根在紧实的土壤里长得很慢，这一点早有报道 [引用]。")));
        // Nothing was saved by reading.
        assert!(kept(&store, &manuscript, "根在").anchor.contains("很慢"));
        // The whole manuscript: every section that has words.
        assert_eq!(super::read(&store, &json!({})).unwrap()["sections"].as_array().map(Vec::len), Some(1));
    }

    #[test]
    fn which_version_is_said_plainly() {
        let (mut store, manuscript) = library();
        assert!(read(&store, &json!({"language": "zh"})).unwrap_err().to_string().contains("主稿就是用中文写的"));
        assert!(read(&store, &json!({"language": "de"})).unwrap_err().to_string().contains("没有德文译稿"));
        assert!(read(&store, &json!({"language": "klingon"})).unwrap_err().to_string().contains("不认识这种语言"));
        assert!(read(&store, &json!({"language": "English"})).is_ok());
        store.add_version(&manuscript.id, "ja").unwrap();
        assert!(read(&store, &json!({})).unwrap_err().to_string().contains("用 language 指定一种"));
        let plain = store.create_manuscript("Leaves", "en").unwrap();
        assert!(read(&store, &json!({"manuscript": plain.id})).unwrap_err().to_string().contains("还没有译稿"));
        assert!(edit(&mut store, &json!({"manuscript": plain.id, "section": "x", "edits": [{"old": "a", "new": "b"}]})).unwrap_err().to_string().contains("还没有译稿"));
    }

    #[test]
    fn a_translation_is_changed_where_its_words_stand() {
        let (mut store, manuscript) = library();
        let section = &manuscript.sections[0];
        let done = edit(&mut store, &json!({"section": section.id, "language": "en", "edits": [
            {"old": "grow slowly", "new": "elongate slowly"},
            {"old": "nowhere to be found", "new": "x"},
            {"old": "", "new": "A paragraph more."},
            {"old": "soil", "new": "ground"},
        ]})).unwrap();
        // One paragraph changed; the words in neither, the empty ones and those in both are said.
        assert_eq!(done["paragraphs"], 1);
        let missed = done["missed"].as_array().unwrap();
        assert_eq!(missed.len(), 3);
        assert!(missed[2]["why"].as_str().unwrap().contains("第 1 段、第 2 段"));
        let first = kept(&store, &manuscript, "根在");
        assert_eq!((first.text.as_str(), first.edited, first.assisted, first.source == first.anchor), ("Roots elongate slowly in compacted soil, as reported before [@1].", true, true, true));
        // The other paragraph is as the model left it, and nothing of the primary moved.
        let second = kept(&store, &manuscript, "我们");
        assert_eq!((second.text.as_str(), second.edited, second.assisted), (T2, false, false));
        assert_eq!(store.manuscript(&manuscript.id).unwrap().unwrap().sections[0].body, format!("{P1}\n\n{P2}"));
        // The model's translation was no one's words to set aside.
        assert!(store.version_blocks(&manuscript.id, "en").unwrap().iter().all(|kept| kept.gone.is_empty()));
        // A citation taken out, a number changed: handed back.
        let done = edit(&mut store, &json!({"section": section.name, "edits": [{"old": " [@Li2019]", "new": ""}, {"old": "20 plants", "new": "twenty plants"}]})).unwrap();
        assert_eq!((done["paragraphs"].as_u64(), done["citationsOff"].clone()), (Some(2), json!([1])));
        assert_eq!(done["lacks"], json!([{"paragraph": 2, "number": "20"}]));
        // A translation is not emptied.
        let whole = kept(&store, &manuscript, "我们").text;
        let done = edit(&mut store, &json!({"section": section.id, "edits": [{"old": whole, "new": ""}]})).unwrap();
        assert_eq!((done["paragraphs"].as_u64(), done["missed"].as_array().map(Vec::len)), (Some(0), Some(1)));
    }

    #[test]
    fn the_persons_words_are_set_aside_once() {
        let (mut store, manuscript) = library();
        let section = &manuscript.sections[0];
        // The person rewrote the second paragraph by hand.
        let mut own = kept(&store, &manuscript, "我们");
        (own.text, own.edited) = ("Primary roots were measured in three soils.".into(), true);
        store.save_version_block(&manuscript.id, "en", &mut own).unwrap();
        let aside = |store: &Store| -> Vec<String> { store.version_blocks(&manuscript.id, "en").unwrap().into_iter().filter(|kept| !kept.gone.is_empty()).map(|kept| kept.text).collect() };
        let done = write(&mut store, &json!({"section": section.id, "paragraph": 2, "text": "We measured primary roots in three soils, 20 plants each."})).unwrap();
        assert_eq!((done["paragraphs"].as_u64(), done["paragraph"]["number"].as_u64()), (Some(1), Some(2)));
        assert!(done["paragraph"]["source"].as_str().unwrap().starts_with("我们比较了"));
        assert_eq!(aside(&store), vec!["Primary roots were measured in three soils."]);
        // The assistant's own words are changed again without another copy set aside.
        edit(&mut store, &json!({"section": section.id, "edits": [{"old": "measured", "new": "compared"}]})).unwrap();
        write(&mut store, &json!({"section": section.id, "paragraph": 2, "text": "Primary root length was compared across three soils (20 plants each)."})).unwrap();
        assert_eq!(aside(&store).len(), 1);
        let now = kept(&store, &manuscript, "我们");
        assert_eq!((now.text.as_str(), now.edited, now.assisted), ("Primary root length was compared across three soils (20 plants each).", true, true));
        // The same words again change nothing.
        assert_eq!(write(&mut store, &json!({"section": section.id, "paragraph": 2, "text": now.text})).unwrap()["paragraphs"], 0);
    }

    #[test]
    fn a_paragraph_is_named_by_its_number() {
        let (mut store, manuscript) = library();
        let section = &manuscript.sections[0];
        // The section's name, which nothing translated yet.
        let done = write(&mut store, &json!({"section": section.id, "paragraph": 0, "text": "Introduction"})).unwrap();
        assert_eq!(done["paragraphs"], 1);
        assert_eq!(read(&store, &json!({"section": section.id})).unwrap()["sections"][0]["nameTranslation"], "Introduction");
        assert!(write(&mut store, &json!({"section": section.id, "paragraph": 3, "text": "x"})).unwrap_err().to_string().contains("只有 2 段"));
        assert!(write(&mut store, &json!({"section": section.id, "text": "x"})).unwrap_err().to_string().contains("用 paragraph 指定"));
        assert!(write(&mut store, &json!({"section": section.id, "paragraph": 1, "text": " "})).unwrap_err().to_string().contains("text 是空的"));
        assert!(write(&mut store, &json!({"section": "没有这一节", "paragraph": 1, "text": "x"})).unwrap_err().to_string().contains("没有「没有这一节」这一节"));
        // A paragraph the version has nothing for yet is written all the same: a third one the primary gained.
        store.save_section_body(&section.id, &format!("{P1}\n\n{P2}\n\n突变体的根毛更短。")).unwrap();
        let done = write(&mut store, &json!({"section": section.id, "paragraph": 3, "text": "Root hairs of the mutant are shorter."})).unwrap();
        assert_eq!(done["paragraphs"], 1);
        let third = kept(&store, &manuscript, "突变体");
        assert_eq!((third.text.as_str(), third.edited, third.assisted), ("Root hairs of the mutant are shorter.", true, true));
        // The lines the consent card shows.
        assert_eq!(preview(&store, "edit_translation", &json!({"section": section.id, "edits": [{"old": "a", "new": "b"}]})).unwrap(), vec![format!("《根的生长》的英文译稿「{}」：改 1 处", section.name)]);
        assert_eq!(preview(&store, "write_translation", &json!({"section": section.id, "paragraph": 2, "text": "Two words."})).unwrap(), vec![format!("《根的生长》的英文译稿「{}」：第 2 段的译文换成新写的 2 词", section.name)]);
    }
}
