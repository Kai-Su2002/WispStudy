//! Search, filters and sorting of the paper list, plus the values the filter
//! menus offer. Pure functions over `&[Paper]`.

use crate::journals;
use crate::model::Paper;
use crate::taglook::{TagLook, name_order};
use crate::time;
use std::cmp::Ordering;
use std::collections::BTreeMap;

/// The sidebar's views: each narrows the library before the filters apply.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    /// Everything except the papers marked 排除.
    #[default]
    All,
    /// Added within the last seven days.
    Recent,
    Unread,
    Starred,
    /// No stored PDF.
    NoPdf,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filters {
    pub view: View,
    pub search: String,
    /// The tags chosen in the sidebar: a paper must hold every one (AND, as Zotero does).
    pub tags: Vec<String>,
    /// The tags excluded (反选): a paper holding any of them is hidden.
    pub not_tags: Vec<String>,
    /// One year (`2024`), a span of years with either end left open (`2020-2026`, `2020-`, `-2010`), or the
    /// last years up to this one (`last:3` is this year and the two before): `year_span`.
    pub year: String,
    /// The journal's impact factor as a span like the years' (`5-` is 5 and more, `5-10`, `-3`): `impact_span`.
    /// A paper whose journal the table (`journals`) has no factor for is left out.
    pub impact: String,
    /// The journal's zone: the partition (`journals::ZONES`) and the last zone kept, `cas:2` for 中科院 1–2 区,
    /// `jcr:1` for Q1 (`zone_parts`, written by `zone_value`). A paper of a journal without a zone there is left out.
    pub zone: String,
    pub screening: String,
    pub reading: String,
    pub fulltext: String,
    pub source: String,
    /// "yes" keeps preprints only, "no" leaves them out.
    pub preprint: String,
    /// "yes" keeps the papers retracted or under an expression of concern only, "no" leaves them out (`retraction::grave`).
    pub notice: String,
    /// Custom field id → the value a paper must hold.
    pub fields: BTreeMap<String, String>,
    /// newest, or `<key>-asc` / `<key>-desc` with key title, year, journal or authors.
    pub sort: String,
}

impl Filters {
    /// How many filters (not counting the search and the view) are set.
    pub fn active(&self) -> usize {
        [&self.year, &self.impact, &self.zone, &self.screening, &self.reading, &self.fulltext, &self.source, &self.preprint, &self.notice].iter().filter(|v| !v.is_empty()).count() + self.fields.len() + self.tags.len() + self.not_tags.len()
    }

    /// Whether a paper holds every chosen tag and none of the excluded ones. A tag stands for its branch
    /// (`tag_under`): the paper holds it under that very name or holds a tag below it.
    pub fn tagged(&self, p: &Paper) -> bool {
        Chosen::of(self).keeps(p)
    }

    pub fn excluded(&self, tag: &str) -> bool {
        let key = branch_key(tag);
        self.not_tags.iter().any(|t| branch_key(t) == key)
    }

    pub fn chosen(&self, tag: &str) -> bool {
        let key = branch_key(tag);
        self.tags.iter().any(|t| branch_key(t) == key)
    }

    /// Whether a tag chosen or excluded is this branch or stands under it: the mark of a folded row of the sidebar.
    pub fn set_under(&self, branch: &str) -> bool {
        let key = branch_key(branch);
        self.tags.iter().chain(&self.not_tags).any(|t| key_under(&branch_key(t), &key))
    }

    /// A click on a tag. An excluded tag is let go; else alone (`add` false) it chooses just this tag, or none
    /// when it was the only one chosen; with ⌘ / Ctrl (`add`) it joins the chosen tags or leaves them.
    pub fn click_tag(&mut self, tag: &str, add: bool) {
        let key = branch_key(tag);
        if self.excluded(tag) {
            self.not_tags.retain(|t| branch_key(t) != key);
        } else if add {
            if self.chosen(tag) { self.tags.retain(|t| branch_key(t) != key) } else { self.tags.push(tag.to_string()) }
        } else if self.tags.len() == 1 && self.chosen(tag) {
            self.tags.clear();
        } else {
            self.tags = vec![tag.to_string()];
        }
    }

    /// Just this tag chosen, whatever was: a click on it where the tags are not lit. An exclusion of it is let go.
    pub fn only_tag(&mut self, tag: String) {
        let key = branch_key(&tag);
        self.not_tags.retain(|t| branch_key(t) != key);
        self.tags = vec![tag];
    }

    /// Excludes a tag (no longer chosen), or lets an excluded one go.
    pub fn exclude_tag(&mut self, tag: &str) {
        let key = branch_key(tag);
        if self.excluded(tag) {
            self.not_tags.retain(|t| branch_key(t) != key);
        } else {
            self.tags.retain(|t| branch_key(t) != key);
            self.not_tags.push(tag.to_string());
        }
    }

    /// A branch renamed (`Some`) or taken off every paper (`None`): the choices in it follow it, each to where
    /// `moved` puts it.
    pub fn retag(&mut self, tag: &str, name: Option<&str>) {
        for list in [&mut self.tags, &mut self.not_tags] {
            let mut kept: Vec<String> = vec![];
            for old in list.drain(..) {
                let new = if tag_under(&old, tag) { name.and_then(|name| moved(&old, tag, name)) } else { Some(old) };
                if let Some(new) = new && !kept.iter().any(|k| branch_key(k) == branch_key(&new)) { kept.push(new) }
            }
            *list = kept;
        }
    }

    /// The tag filter as one line: `#a #b −#c`.
    pub fn tags_said(&self) -> String {
        self.tags.iter().map(|t| format!("#{t}")).chain(self.not_tags.iter().map(|t| format!("−#{t}"))).collect::<Vec<_>>().join(" ")
    }

    pub fn clear(&mut self) {
        *self = Filters { view: self.view, sort: std::mem::take(&mut self.sort), ..Default::default() };
    }
}

const WEEK_MS: i64 = 7 * 24 * 60 * 60 * 1000;

pub fn in_view(p: &Paper, view: View, now_ms: i64) -> bool {
    match view {
        View::All => true,
        View::Recent => crate::time::millis(&p.added_at) >= now_ms - WEEK_MS,
        View::Unread => p.reading == "unread",
        View::Starred => p.starred,
        View::NoPdf => !matches!(p.fulltext.as_str(), "stored" | "textless"),
    }
}

/// A span of numbers as a filter keeps it: `low-high` with either end left out, or one value alone, which is both ends.
fn span<T: std::str::FromStr>(value: &str) -> Option<(Option<T>, Option<T>)> {
    let end = |text: &str| if text.trim().is_empty() { Some(None) } else { text.trim().parse().ok().map(Some) };
    match value.split_once('-') {
        Some((low, high)) => Some((end(low)?, end(high)?)).filter(|(low, high)| low.is_some() || high.is_some()),
        None => {
            let one = value.trim();
            Some((Some(one.parse().ok()?), Some(one.parse().ok()?)))
        }
    }
}

/// A span as `Filters::year` and `Filters::impact` keep it: `2020-`, `-10`, `5-10`; nothing when neither end is given.
pub fn span_value<T: std::fmt::Display>(low: Option<T>, high: Option<T>) -> String {
    if low.is_none() && high.is_none() { return String::new() }
    format!("{}-{}", low.map(|v| v.to_string()).unwrap_or_default(), high.map(|v| v.to_string()).unwrap_or_default())
}

fn within<T: PartialOrd>(value: T, (low, high): &(Option<T>, Option<T>)) -> bool {
    low.as_ref().is_none_or(|low| value >= *low) && high.as_ref().is_none_or(|high| value <= *high)
}

/// The first and the last year a `Filters::year` keeps, either left open; `None` for a value that says no years.
/// `last:N` is the N calendar years up to the one `now_ms` falls in, and whatever is dated later.
pub fn year_span(value: &str, now_ms: i64) -> Option<(Option<i32>, Option<i32>)> {
    match value.strip_prefix("last:") {
        Some(count) => count.trim().parse::<i32>().ok().filter(|n| (1..=1000).contains(n)).map(|n| (Some(time::year_of(now_ms) - n + 1), None)),
        None => span(value),
    }
}

/// The least and the most impact factor a `Filters::impact` keeps, either left open.
pub fn impact_span(value: &str) -> Option<(Option<f64>, Option<f64>)> {
    span::<f64>(value).filter(|(low, high)| low.is_none_or(f64::is_finite) && high.is_none_or(f64::is_finite))
}

/// The partition and the last zone kept of a `Filters::zone`.
pub fn zone_parts(value: &str) -> Option<(&'static str, u8)> {
    let (which, last) = value.split_once(':')?;
    let which = journals::ZONES.iter().find(|(key, _)| *key == which)?.0;
    Some((which, last.trim().parse().ok().filter(|z| (1..=4).contains(z))?))
}

/// What `Filters::zone` is for the zones 1 to `last` of a partition.
pub fn zone_value(which: &str, last: u8) -> String {
    format!("{which}:{last}")
}

/// A zone filter as it is under another partition: the same zones of that one. Anything else as it is.
pub fn zone_in(value: &str, which: &str) -> String {
    zone_parts(value).map_or_else(|| value.to_string(), |(_, last)| zone_value(which, last))
}

/// Everything the search box matches, lowercased.
fn haystack(p: &Paper) -> String {
    let mut hay = [p.title.as_str(), &p.authors, &p.doi, &p.pmid, &p.journal, &p.abstract_text, &p.notes].join(" ");
    for tag in &p.tags {
        hay.push(' ');
        hay.push_str(tag);
    }
    for values in p.fields.values() {
        for value in values {
            hay.push(' ');
            hay.push_str(value);
        }
    }
    if let Some(year) = p.year {
        hay.push_str(&format!(" {year}"));
    }
    hay.to_lowercase()
}

pub fn matches(p: &Paper, f: &Filters, now_ms: i64) -> bool {
    matches_in(p, f, &Chosen::of(f), now_ms)
}

/// `matches` with the tags chosen and excluded read once for a whole list (`Chosen`).
fn matches_in(p: &Paper, f: &Filters, chosen: &Chosen, now_ms: i64) -> bool {
    // Papers marked irrelevant stay in the library only so that imports skip
    // them; they show up when asked for by name.
    if f.screening.is_empty() { if p.screening == "irrelevant" { return false } } else if p.screening != f.screening { return false }
    if !in_view(p, f.view, now_ms) { return false }
    if !chosen.keeps(p) { return false }
    if !f.year.is_empty() && !year_span(&f.year, now_ms).zip(p.year).is_some_and(|(span, year)| within(year, &span)) { return false }
    if !f.impact.is_empty() || !f.zone.is_empty() {
        // Both are the journal's, as the table that comes with the app has it.
        let journal = journals::find(&p.journal);
        if !f.impact.is_empty() && !impact_span(&f.impact).zip(journal.and_then(|j| j.impact)).is_some_and(|(span, impact)| within(impact, &span)) { return false }
        if !f.zone.is_empty() && !zone_parts(&f.zone).zip(journal).is_some_and(|((which, last), j)| j.zone_number(which).is_some_and(|zone| zone <= last)) { return false }
    }
    if !f.reading.is_empty() && p.reading != f.reading { return false }
    if !f.fulltext.is_empty() && p.fulltext != f.fulltext { return false }
    if !f.source.is_empty() && p.source != f.source { return false }
    match f.preprint.as_str() {
        "yes" if p.publication_status != "preprint" => return false,
        "no" if p.publication_status == "preprint" => return false,
        _ => {}
    }
    match f.notice.as_str() {
        "yes" if !crate::retraction::grave(&p.notice) => return false,
        "no" if crate::retraction::grave(&p.notice) => return false,
        _ => {}
    }
    for (field, wanted) in &f.fields {
        if !p.fields.get(field).is_some_and(|values| values.contains(wanted)) { return false }
    }
    says(p, &f.search)
}

/// Whether a paper holds every word of what was typed into a search box, somewhere in its record; nothing typed matches every paper.
pub fn says(p: &Paper, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() { return true }
    let hay = haystack(p);
    query.split_whitespace().all(|word| hay.contains(word))
}

/// The key and direction of a sort value; anything unknown is "newest".
pub fn sort_parts(sort: &str) -> (&str, bool) {
    match sort.rsplit_once('-') {
        Some((key, dir)) if ["title", "year", "journal", "authors", "impact", "cas", "xr", "jcr"].contains(&key) => (key, dir == "desc"),
        _ => ("added", true),
    }
}

/// Clicking a column header: flip the direction when it already sorts, else its default.
pub fn toggle_sort(current: &str, key: &str) -> String {
    let (now, desc) = sort_parts(current);
    if now == key {
        format!("{key}-{}", if desc { "asc" } else { "desc" })
    } else {
        format!("{key}-{}", if key == "year" || key == "impact" { "desc" } else { "asc" })
    }
}

/// Text order in either direction; blank values always sink to the end.
fn text_cmp(a: &str, b: &str, desc: bool) -> Ordering {
    let (a, b) = (a.trim(), b.trim());
    match (a.is_empty(), b.is_empty()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        _ => {
            let order = a.to_lowercase().cmp(&b.to_lowercase());
            if desc { order.reverse() } else { order }
        }
    }
}

fn compare(a: &Paper, b: &Paper, key: &str, desc: bool) -> Ordering {
    match key {
        "title" => text_cmp(&a.title, &b.title, desc),
        "journal" => text_cmp(&a.journal, &b.journal, desc),
        "authors" => text_cmp(&a.authors, &b.authors, desc),
        "year" => match (a.year, b.year) {
            (None, None) => Ordering::Equal,
            (None, _) => Ordering::Greater,
            (_, None) => Ordering::Less,
            (Some(x), Some(y)) => if desc { y.cmp(&x) } else { x.cmp(&y) },
        },
        // The journal's impact factor or zone (`journals`): papers of journals the table does not know sink.
        "impact" => sunk(journals::find(&a.journal).and_then(|j| j.impact), journals::find(&b.journal).and_then(|j| j.impact), desc),
        "cas" | "xr" | "jcr" => sunk(journals::find(&a.journal).and_then(|j| j.zone_rank(key)), journals::find(&b.journal).and_then(|j| j.zone_rank(key)), desc),
        _ => b.added_at.cmp(&a.added_at),
    }
}

/// Order in either direction, with what has no value at the end.
fn sunk<T: PartialOrd>(a: Option<T>, b: Option<T>, desc: bool) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, _) => Ordering::Greater,
        (_, None) => Ordering::Less,
        (Some(x), Some(y)) => {
            let order = x.partial_cmp(&y).unwrap_or(Ordering::Equal);
            if desc { order.reverse() } else { order }
        }
    }
}

/// The indices of the papers that pass the filters, in display order.
pub fn filter_papers(papers: &[Paper], f: &Filters, now_ms: i64) -> Vec<usize> {
    let (key, desc) = sort_parts(&f.sort);
    let chosen = Chosen::of(f);
    let mut found: Vec<usize> = (0..papers.len()).filter(|&i| matches_in(&papers[i], f, &chosen, now_ms)).collect();
    // Stable: equal keys keep the library's newest-first order.
    found.sort_by(|&a, &b| compare(&papers[a], &papers[b], key, desc));
    found
}

/// How many papers each sidebar view holds.
pub fn view_count(papers: &[Paper], view: View, now_ms: i64) -> usize {
    papers.iter().filter(|p| p.screening != "irrelevant" && in_view(p, view, now_ms)).count()
}

/// The sidebar's views, in the order `Counts::views` holds them.
pub const VIEWS: [View; 5] = [View::All, View::Recent, View::Unread, View::Starred, View::NoPdf];

/// What the sidebar counts under the search and filters that are set: how many papers each view would
/// show, and each tag. A view is counted as if it were the one chosen, under the tags chosen and excluded.
/// A tag is counted among the papers on show (the view chosen and the tags too): how many would stay if it
/// were added to the chosen ones, so a chosen tag counts all on show and a tag none of them holds counts 0.
/// An excluded tag counts the papers it alone hides, those that would be on show holding it were it not
/// excluded. Everything else set narrows both. With nothing set, the counts of the whole library.
/// A tag is a branch here as in the list (`tag_under`): a paper counts once for every branch one of its tags
/// is or stands under, so `tags` is by `branch_key` and holds the parents no paper has under their own name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Counts {
    pub views: [usize; 5],
    pub tags: std::collections::HashMap<String, usize>,
}

impl Counts {
    pub fn view(&self, view: View) -> usize {
        VIEWS.iter().position(|v| *v == view).map_or(0, |i| self.views[i])
    }

    pub fn tag(&self, tag: &str) -> usize {
        self.tags.get(&branch_key(tag)).copied().unwrap_or(0)
    }
}

pub fn counts(papers: &[Paper], f: &Filters, now_ms: i64) -> Counts {
    let rest = Filters { view: View::All, tags: vec![], not_tags: vec![], ..f.clone() };
    let (chosen, none) = (Chosen::of(f), Chosen::default());
    let mut counts = Counts::default();
    let mut keys: Vec<String> = vec![];
    for p in papers.iter().filter(|p| matches_in(p, &rest, &none, now_ms)) {
        keys.clear();
        keys.extend(p.tags.iter().map(|tag| branch_key(tag)));
        let held = chosen.held.iter().all(|branch| keys.iter().any(|key| key_under(key, branch)));
        let mut hidden_by = chosen.hidden.iter().filter(|branch| keys.iter().any(|key| key_under(key, branch)));
        let (first, second) = (hidden_by.next(), hidden_by.next());
        if held && first.is_none() {
            for (n, view) in counts.views.iter_mut().zip(VIEWS) {
                if in_view(p, view, now_ms) { *n += 1 }
            }
        }
        // On show, the paper counts for each branch its tags are in; hidden by one excluded tag alone, for that one.
        if held && second.is_none() && in_view(p, f.view, now_ms) {
            if let Some(branch) = first {
                *counts.tags.entry(branch.clone()).or_default() += 1;
            } else {
                for branch in branches_of(&keys) {
                    *counts.tags.entry(branch.to_string()).or_default() += 1;
                }
            }
        }
    }
    counts
}

/// Every distinct value with the number of papers holding it, most used first.
fn tally<'a>(values: impl Iterator<Item = &'a str>) -> Vec<(String, usize)> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for value in values.filter(|v| !v.is_empty()) {
        *counts.entry(value).or_default() += 1;
    }
    let mut list: Vec<(String, usize)> = counts.into_iter().map(|(v, n)| (v.to_string(), n)).collect();
    list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
    list
}

fn active(papers: &[Paper]) -> impl Iterator<Item = &Paper> {
    papers.iter().filter(|p| p.screening != "irrelevant")
}

pub fn tag_counts(papers: &[Paper]) -> Vec<(String, usize)> {
    tally(active(papers).flat_map(|p| p.tags.iter().map(String::as_str)))
}

/// Whether a tag holds every word typed into the sidebar's tag search, case aside, in any order.
pub fn tag_matches(tag: &str, words: &str) -> bool {
    let tag = tag.to_lowercase();
    words.split_whitespace().all(|word| tag.contains(&word.to_lowercase()))
}

// ---- Nested tags: a tag whose name has `/` stands under the tag named before it.
//
// Nothing of this is stored: a tag is kept under its whole name (`单细胞/植物`), as an import from Zotero writes a
// collection's path, and a shared folder or an older build carries and shows that name as it is. The tree is read
// off the names.

/// A tag's name without the `#` it may be referred to with, as `model::clean_tag` takes it off.
fn bare(tag: &str) -> &str {
    tag.trim().trim_start_matches(['#', '＃'])
}

/// The levels of a tag's name, outermost first: `单细胞/植物` is 植物 under 单细胞. The full-width `／` divides as `/`
/// does (they are one sign to `model::tag_key`), blanks around a level are not part of it, and a slash with nothing
/// on one side of it divides nothing: `/a//b/` is `a`, `b`. A name of slashes alone is one level, itself.
pub fn tag_levels(tag: &str) -> Vec<&str> {
    let levels: Vec<&str> = bare(tag).split(['/', '／']).map(str::trim).filter(|level| !level.is_empty()).collect();
    if levels.is_empty() { vec![bare(tag)] } else { levels }
}

/// What a branch of the tree is known by: its levels joined by `/`, each as `model::tag_key` has it, so the
/// case and width of its letters aside. `A/b` and `a/c` are in one branch, and `a／b`, `a//b` and `A / B` one tag.
pub fn branch_key(tag: &str) -> String {
    let key = crate::model::tag_key(tag);
    if !key.contains('/') { return key }
    let levels: Vec<&str> = key.split('/').map(str::trim).filter(|level| !level.is_empty()).collect();
    if levels.is_empty() { "/".into() } else { levels.join("/") }
}

/// The levels of a `branch_key`.
fn key_levels(key: &str) -> Vec<&str> {
    if key == "/" { vec![key] } else { key.split('/').collect() }
}

/// Whether the branch known by `key` is the branch known by `branch` or stands under it.
fn key_under(key: &str, branch: &str) -> bool {
    key == branch || (!branch.is_empty() && branch != "/" && key.len() > branch.len() && key.starts_with(branch) && key.as_bytes()[branch.len()] == b'/')
}

/// Whether a tag is `branch` or stands under it: `单细胞/植物` is under `单细胞` and under itself, `单细胞图谱` under neither.
/// This is what a tag chosen means wherever it picks papers: itself and whatever is below it.
pub fn tag_under(tag: &str, branch: &str) -> bool {
    key_under(&branch_key(tag), &branch_key(branch))
}

/// Whether one of a paper's tags is `branch` or stands under it.
pub fn holds(tags: &[String], branch: &str) -> bool {
    let branch = branch_key(branch);
    tags.iter().any(|tag| key_under(&branch_key(tag), &branch))
}

/// Every branch the keys are in, each once: `a/b/c` is in `a`, `a/b` and `a/b/c`.
fn branches_of(keys: &[String]) -> Vec<&str> {
    let mut found: Vec<&str> = vec![];
    for key in keys {
        let ends = if key == "/" { vec![] } else { key.match_indices('/').map(|(at, _)| at).collect() };
        for end in ends.into_iter().chain([key.len()]) {
            if !found.contains(&&key[..end]) { found.push(&key[..end]) }
        }
    }
    found
}

/// The branches a tag stands under, itself apart, as `branch_key` knows them: what a click on it unfolds.
pub fn branches_above(tag: &str) -> Vec<String> {
    let key = branch_key(tag);
    branches_of(std::slice::from_ref(&key)).into_iter().filter(|branch| *branch != key).map(str::to_string).collect()
}

/// A tag's last level and the levels above it as one path: what a row says of a tag found by its words, where
/// the tree is not drawn around it. `Zotero/植物/根` is 根 under `Zotero/植物`.
pub fn tag_place(tag: &str) -> (String, String) {
    let levels = tag_levels(tag);
    (levels[levels.len() - 1].to_string(), levels[..levels.len() - 1].join("/"))
}

/// The tags chosen and excluded as the branches they stand for, read once for a whole list.
#[derive(Default)]
struct Chosen {
    held: Vec<String>,
    hidden: Vec<String>,
}

impl Chosen {
    fn of(f: &Filters) -> Self {
        Chosen { held: f.tags.iter().map(|tag| branch_key(tag)).collect(), hidden: f.not_tags.iter().map(|tag| branch_key(tag)).collect() }
    }

    /// Whether a paper holds every chosen branch and none of the excluded ones.
    fn keeps(&self, p: &Paper) -> bool {
        if self.held.is_empty() && self.hidden.is_empty() { return true }
        let keys: Vec<String> = p.tags.iter().map(|tag| branch_key(tag)).collect();
        self.held.iter().all(|branch| keys.iter().any(|key| key_under(key, branch))) && !self.hidden.iter().any(|branch| keys.iter().any(|key| key_under(key, branch)))
    }
}

/// A tag under `branch` as it is named once the branch is named `name`: the levels it has below the branch stay
/// below the new name, which may be at another depth (`a/b` under `a` renamed `x/y` is `x/y/b`). The new name's
/// levels are joined by a plain `/`. Nothing for a tag that is not under the branch.
pub fn moved(tag: &str, branch: &str, name: &str) -> Option<String> {
    if !tag_under(tag, branch) { return None }
    let (levels, depth) = (tag_levels(tag), tag_levels(branch).len());
    let mut path = tag_levels(name);
    path.extend(&levels[depth.min(levels.len())..]);
    Some(path.join("/"))
}

/// A paper's tags once a branch is renamed (`Some`) or taken off (`None`). Its tags under the branch move with it
/// (`moved`), spelt as the library spells the tag they become where it has that tag already (`known`, the most
/// used first, the branch's own tags apart); a paper that then held one tag twice keeps it once, where the one
/// that stayed stands. Its other tags are as they were, in their order.
pub fn retagged(tags: &[String], branch: &str, name: Option<&str>, known: &[(String, usize)]) -> Vec<String> {
    let stay: Vec<String> = tags.iter().filter(|tag| !tag_under(tag, branch)).map(|tag| branch_key(tag)).collect();
    let (mut out, mut made): (Vec<String>, Vec<String>) = (vec![], vec![]);
    for tag in tags {
        if !tag_under(tag, branch) {
            out.push(tag.clone());
            continue;
        }
        let Some(new) = name.and_then(|name| moved(tag, branch, name)) else { continue };
        let key = branch_key(&new);
        if stay.contains(&key) || made.contains(&key) { continue }
        let elsewhere = |kept: &&(String, usize)| !tag_under(&kept.0, branch);
        let new = if known.iter().filter(elsewhere).any(|(kept, _)| *kept == new) { new } else { known.iter().filter(elsewhere).find(|(kept, _)| branch_key(kept) == key).map_or(new, |(kept, _)| kept.clone()) };
        made.push(key);
        out.push(new);
    }
    out
}

/// How many tags, as they are stored, are `branch` or under it, and how many papers hold one of them: what a
/// rename or a removal of the branch changes. Every paper counts, those judged irrelevant too.
pub fn branch_use(papers: &[Paper], branch: &str) -> (usize, usize) {
    let branch = branch_key(branch);
    let mut tags: Vec<&str> = vec![];
    let mut holding = 0;
    for p in papers {
        let mut held = false;
        for tag in p.tags.iter().filter(|tag| key_under(&branch_key(tag), &branch)) {
            held = true;
            if !tags.contains(&tag.as_str()) { tags.push(tag) }
        }
        if held { holding += 1 }
    }
    (tags.len(), holding)
}

/// A row of the sidebar's tree of tags (`tag_tree`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TagNode {
    /// The branch by name, as it is chosen, counted, renamed and taken off: the tag itself, spelt as most papers
    /// spell it, where papers hold it under its own name; else its levels joined by `/`.
    pub path: String,
    /// `branch_key(path)`: what the row is known by while the names around it change.
    pub key: String,
    /// What the row says: the last level, after the levels above it that have no row of their own.
    pub label: String,
    /// How many rows it stands under.
    pub depth: usize,
    /// The papers holding it or a tag below it, each once, those judged irrelevant apart.
    pub papers: usize,
    /// The tags, as they are stored, that are it or below it.
    pub tags: usize,
    /// Whether papers hold it under its own name; a parent may be there for its branch alone.
    pub held: bool,
    /// Whether rows stand under it.
    pub parent: bool,
}

/// The library's tags as a tree, read off their names (`tag_levels`): every row before the rows under it, the
/// rows of one parent in the order `look` has them: those kept at the top, then by name, or by how many papers
/// they are on, the most first. A parent no paper
/// holds under its own name still has a row, for its branch. One that has a single row under it has none: it is
/// written on that row (`Zotero/植物`), so a tag whose slash divides nothing (`PD-1/PD-L1`, with no other tag
/// beginning `PD-1/`) reads as it always did, and a tree is drawn only where the names branch.
pub fn tag_tree(papers: &[Paper], look: &TagLook) -> Vec<TagNode> {
    #[derive(Default)]
    struct Build {
        levels: Vec<String>,
        own: Option<String>,
        spellings: usize,
        under: Vec<String>,
    }
    let mut built: std::collections::HashMap<String, Build> = Default::default();
    let mut roots: Vec<String> = vec![];
    // The most used first, so a branch is spelt the way the most used tag in it spells it.
    for (tag, _) in tag_counts(papers) {
        let (key, levels) = (branch_key(&tag), tag_levels(&tag));
        let ends: Vec<usize> = if key == "/" { vec![] } else { key.match_indices('/').map(|(at, _)| at).collect() };
        for (depth, end) in ends.into_iter().chain([key.len()]).enumerate() {
            let branch = &key[..end];
            if !built.contains_key(branch) {
                built.insert(branch.to_string(), Build { levels: levels.iter().take(depth + 1).map(|level| level.to_string()).collect(), ..Default::default() });
                match key_levels(branch).len() {
                    1 => roots.push(branch.to_string()),
                    _ => if let Some(above) = branch.rfind('/').and_then(|at| built.get_mut(&branch[..at])) { above.under.push(branch.to_string()) },
                }
            }
        }
        let node = built.get_mut(&key).expect("made above");
        node.own.get_or_insert(tag);
        node.spellings += 1;
    }
    // How many papers each branch is on, and how many stored tags are in it.
    let mut papers_in: std::collections::HashMap<String, usize> = Default::default();
    let mut keys: Vec<String> = vec![];
    for p in active(papers) {
        keys.clear();
        keys.extend(p.tags.iter().map(|tag| branch_key(tag)));
        for branch in branches_of(&keys) { *papers_in.entry(branch.to_string()).or_default() += 1 }
    }
    let mut tags_in: std::collections::HashMap<String, usize> = Default::default();
    for (key, node) in built.iter().filter(|(_, node)| node.spellings > 0) {
        for branch in branches_of(std::slice::from_ref(key)) { *tags_in.entry(branch.to_string()).or_default() += node.spellings }
    }
    // A branch without a row of its own (below) is kept at the top as the row it is written on, which is what was clicked.
    let row_key = |key: &str, built: &std::collections::HashMap<String, Build>| {
        let mut at = key.to_string();
        while let Some(node) = built.get(&at) && node.own.is_none() && node.under.len() == 1 { at = node.under[0].clone() }
        at
    };
    let order = |list: &mut Vec<String>, built: &std::collections::HashMap<String, Build>| list.sort_by_cached_key(|key| {
        let place = if look.pinned.is_empty() { None } else { look.place(&row_key(key, built)) };
        (place.unwrap_or(usize::MAX), std::cmp::Reverse(if look.by_count { papers_in.get(key).copied().unwrap_or(0) } else { 0 }), name_order(key))
    });
    order(&mut roots, &built);
    // Not by recursion: a name may have as many levels as it has slashes.
    let mut tree = vec![];
    let mut todo: Vec<(String, usize, String)> = roots.into_iter().rev().map(|key| (key, 0, String::new())).collect();
    while let Some((key, depth, above)) = todo.pop() {
        let Some(mut node) = built.remove(&key) else { continue };
        let label = format!("{above}{}", node.levels.last().map_or("", String::as_str));
        if node.own.is_none() && node.under.len() == 1 {
            todo.push((node.under.remove(0), depth, format!("{label}/")));
            continue;
        }
        order(&mut node.under, &built);
        tree.push(TagNode { path: node.own.take().unwrap_or_else(|| node.levels.join("/")), label, depth, papers: papers_in.get(&key).copied().unwrap_or(0), tags: tags_in.get(&key).copied().unwrap_or(0), held: node.spellings > 0, parent: !node.under.is_empty(), key });
        todo.extend(node.under.into_iter().rev().map(|under| (under, depth + 1, String::new())));
    }
    tree
}

/// The rows of the tree on show in the sidebar, by their place in it: a folded parent (`open` says no) hides what is
/// under it, whatever is open below.
pub fn tag_rows(tree: &[TagNode], open: impl Fn(&TagNode) -> bool) -> Vec<usize> {
    let mut hidden_below: Option<usize> = None;
    (0..tree.len()).filter(|&at| {
        let node = &tree[at];
        if hidden_below.is_some_and(|depth| node.depth > depth) { return false }
        hidden_below = (node.parent && !open(node)).then_some(node.depth);
        true
    }).collect()
}

/// The rows of the tree whose path holds the words typed into the sidebar's tag search (`tag_matches`), by their
/// place in it: the one on the most papers first, a parent before what is under it.
pub fn tag_hits(tree: &[TagNode], words: &str) -> Vec<usize> {
    let mut hits: Vec<usize> = (0..tree.len()).filter(|&at| tag_matches(&tree[at].path, words)).collect();
    hits.sort_by(|&a, &b| tree[b].papers.cmp(&tree[a].papers));
    hits
}

pub fn source_counts(papers: &[Paper]) -> Vec<(String, usize)> {
    tally(active(papers).map(|p| p.source.as_str()))
}

pub fn field_counts(papers: &[Paper], field: &str) -> Vec<(String, usize)> {
    tally(active(papers).filter_map(|p| p.fields.get(field)).flat_map(|values| values.iter().map(String::as_str)))
}

/// How many papers a filter by itself would keep, those marked irrelevant apart: the number beside a choice in a
/// filter's menu, which like `years` and `tag_counts` is of the whole library.
pub fn count_with(papers: &[Paper], set: impl FnOnce(&mut Filters), now_ms: i64) -> usize {
    let mut f = Filters::default();
    set(&mut f);
    papers.iter().filter(|p| matches(p, &f, now_ms)).count()
}

/// The years papers were published in, latest first.
pub fn years(papers: &[Paper]) -> Vec<(String, usize)> {
    let mut counts: BTreeMap<i32, usize> = BTreeMap::new();
    for year in active(papers).filter_map(|p| p.year) {
        *counts.entry(year).or_default() += 1;
    }
    counts.into_iter().rev().map(|(y, n)| (y.to_string(), n)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paper(title: &str, year: Option<i32>, added: &str) -> Paper {
        let mut p = Paper { id: title.into(), title: title.into(), year, added_at: added.into(), ..Default::default() };
        p.normalize();
        p.added_at = added.into();
        p
    }

    fn library() -> Vec<Paper> {
        let mut a = paper("Zebra fish atlas", Some(2021), "2026-01-03T00:00:00.000Z");
        a.tags = vec!["atlas".into(), "fish".into()];
        a.fields.insert("F1".into(), vec!["Danio rerio".into()]);
        let mut b = paper("apple genome", None, "2026-01-02T00:00:00.000Z");
        b.starred = true;
        b.publication_status = "preprint".into();
        let mut c = paper("Maize root cells", Some(2024), "2026-01-01T00:00:00.000Z");
        c.tags = vec!["atlas".into()];
        c.reading = "read".into();
        let mut d = paper("Off topic", Some(2020), "2026-01-04T00:00:00.000Z");
        d.screening = "irrelevant".into();
        vec![a, b, c, d]
    }

    #[test]
    fn a_search_box_asks_for_every_word() {
        let papers = library();
        assert!(says(&papers[0], "  FISH atlas ") && says(&papers[0], "danio 2021") && says(&papers[0], ""));
        assert!(!says(&papers[0], "fish maize") && !says(&papers[1], "atlas"));
    }

    fn titles(papers: &[Paper], f: &Filters) -> Vec<String> {
        filter_papers(papers, f, 0).into_iter().map(|i| papers[i].title.clone()).collect()
    }

    #[test]
    fn default_hides_irrelevant_and_sorts_newest() {
        let papers = library();
        assert_eq!(titles(&papers, &Filters::default()), ["Zebra fish atlas", "apple genome", "Maize root cells"]);
        let asked = Filters { screening: "irrelevant".into(), ..Default::default() };
        assert_eq!(titles(&papers, &asked), ["Off topic"]);
    }

    #[test]
    fn search_and_filters() {
        let papers = library();
        let f = |edit: fn(&mut Filters)| {
            let mut f = Filters::default();
            edit(&mut f);
            titles(&papers, &f)
        };
        assert_eq!(f(|f| f.search = "ATLAS fish".into()), ["Zebra fish atlas"]);
        assert_eq!(f(|f| f.search = "danio".into()), ["Zebra fish atlas"]);
        assert_eq!(f(|f| f.tags = vec!["atlas".into()]).len(), 2);
        assert_eq!(f(|f| f.year = "2024".into()), ["Maize root cells"]);
        assert_eq!(f(|f| f.preprint = "yes".into()), ["apple genome"]);
        assert_eq!(f(|f| f.preprint = "no".into()).len(), 2);
        assert_eq!((f(|f| f.notice = "yes".into()).len(), f(|f| f.notice = "no".into()).len()), (0, 3));
        assert_eq!(f(|f| f.view = View::Starred), ["apple genome"]);
        assert_eq!(f(|f| f.view = View::Unread).len(), 2);
        assert_eq!(f(|f| { f.fields.insert("F1".into(), "Danio rerio".into()); }), ["Zebra fish atlas"]);
        assert_eq!(f(|f| { f.fields.insert("F1".into(), "Mus".into()); }).len(), 0);
    }

    #[test]
    fn sorting_sinks_blanks() {
        let papers = library();
        let sorted = |sort: &str| titles(&papers, &Filters { sort: sort.into(), ..Default::default() });
        assert_eq!(sorted("title-asc"), ["apple genome", "Maize root cells", "Zebra fish atlas"]);
        assert_eq!(sorted("year-desc"), ["Maize root cells", "Zebra fish atlas", "apple genome"]);
        assert_eq!(sorted("year-asc"), ["Zebra fish atlas", "Maize root cells", "apple genome"]);
        assert_eq!(toggle_sort("newest", "year"), "year-desc");
        assert_eq!(toggle_sort("year-desc", "year"), "year-asc");
        assert_eq!(toggle_sort("year-asc", "title"), "title-asc");
    }

    #[test]
    fn sorting_by_the_journal_metrics() {
        let mut papers = library();
        papers[0].journal = "PLoS One".into();
        papers[1].journal = "Nature".into();
        papers[2].journal = "No Such Journal Anywhere".into();
        let sorted = |sort: &str| titles(&papers, &Filters { sort: sort.into(), ..Default::default() });
        assert_eq!(sorted("impact-desc"), ["apple genome", "Zebra fish atlas", "Maize root cells"]);
        assert_eq!(sorted("impact-asc"), ["Zebra fish atlas", "apple genome", "Maize root cells"]);
        assert_eq!(sorted("cas-asc"), ["apple genome", "Zebra fish atlas", "Maize root cells"]);
        assert_eq!(toggle_sort("newest", "impact"), "impact-desc");
        assert_eq!(toggle_sort("newest", "cas"), "cas-asc");
    }

    #[test]
    fn tallies() {
        let papers = library();
        assert_eq!(tag_counts(&papers), [("atlas".to_string(), 2), ("fish".to_string(), 1)]);
        assert_eq!(years(&papers), [("2024".to_string(), 1), ("2021".to_string(), 1)]);
        assert_eq!(view_count(&papers, View::All, 0), 3);
        assert_eq!(field_counts(&papers, "F1"), [("Danio rerio".to_string(), 1)]);
        let mut f = Filters { tags: vec!["x".into()], search: "q".into(), sort: "year-asc".into(), view: View::Starred, ..Default::default() };
        assert_eq!(f.active(), 1);
        f.clear();
        assert_eq!((f.active(), f.search.as_str(), f.sort.as_str(), f.view), (0, "", "year-asc", View::Starred));
    }

    #[test]
    fn several_tags_are_all_held_and_excluded_ones_hide() {
        let papers = library();
        let tagged = |tags: &[&str], not_tags: &[&str]| titles(&papers, &Filters { tags: tags.iter().map(|t| t.to_string()).collect(), not_tags: not_tags.iter().map(|t| t.to_string()).collect(), ..Default::default() });
        assert_eq!(tagged(&["atlas"], &[]), ["Zebra fish atlas", "Maize root cells"]);
        assert_eq!(tagged(&["atlas", "fish"], &[]), ["Zebra fish atlas"]);
        assert_eq!(tagged(&["fish", "none"], &[]).len(), 0);
        assert_eq!(tagged(&["atlas"], &["fish"]), ["Maize root cells"]);
        assert_eq!(tagged(&[], &["atlas"]), ["apple genome"]);
        assert_eq!(tagged(&[], &["fish", "atlas"]), ["apple genome"]);
        let f = Filters { tags: vec!["a".into()], not_tags: vec!["b".into(), "c".into()], ..Default::default() };
        assert_eq!((f.active(), f.tags_said().as_str()), (3, "#a −#b −#c"));
    }

    #[test]
    fn clicks_choose_add_and_exclude_tags() {
        let mut f = Filters::default();
        let state = |f: &Filters| (f.tags.join(","), f.not_tags.join(","));
        f.click_tag("a", false);
        assert_eq!(state(&f), ("a".into(), "".into()));
        // Alone, a click on the only tag chosen lets it go.
        f.click_tag("a", false);
        assert_eq!(state(&f), ("".into(), "".into()));
        f.click_tag("a", false);
        f.click_tag("b", true);
        assert_eq!(state(&f), ("a,b".into(), "".into()));
        // Alone, a click on one of several chooses just that one.
        f.click_tag("b", false);
        assert_eq!(state(&f), ("b".into(), "".into()));
        f.click_tag("a", true);
        f.click_tag("b", true);
        assert_eq!(state(&f), ("a".into(), "".into()));
        // Excluding a chosen tag takes it out of the chosen; a click on an excluded tag lets the exclusion go.
        f.exclude_tag("a");
        f.exclude_tag("c");
        assert_eq!(state(&f), ("".into(), "a,c".into()));
        f.click_tag("a", false);
        assert_eq!(state(&f), ("".into(), "c".into()));
        f.exclude_tag("c");
        assert_eq!(state(&f), ("".into(), "".into()));
        // Renamed onto one already chosen, a tag is chosen once; taken off the papers, it is no choice.
        let mut f = Filters { tags: vec!["a".into(), "b".into()], not_tags: vec!["c".into()], ..Default::default() };
        f.retag("a", Some("b"));
        f.retag("c", None);
        assert_eq!(state(&f), ("b".into(), "".into()));
        f.clear();
        assert_eq!(f, Filters::default());
    }

    #[test]
    fn a_tag_counts_what_would_stay_were_it_added() {
        let papers = library();
        let with = |tags: &[&str], not_tags: &[&str]| Filters { tags: tags.iter().map(|t| t.to_string()).collect(), not_tags: not_tags.iter().map(|t| t.to_string()).collect(), ..Default::default() };
        let c = counts(&papers, &with(&["atlas"], &[]), 0);
        assert_eq!((c.view(View::All), c.view(View::Unread), c.tag("atlas"), c.tag("fish")), (2, 1, 2, 1));
        let c = counts(&papers, &with(&["atlas", "fish"], &[]), 0);
        assert_eq!((c.view(View::All), c.tag("atlas"), c.tag("fish")), (1, 1, 1));
        // An excluded tag counts the papers it alone hides.
        let c = counts(&papers, &with(&[], &["fish"]), 0);
        assert_eq!((c.view(View::All), c.tag("atlas"), c.tag("fish")), (2, 1, 1));
        let c = counts(&papers, &with(&[], &["fish", "atlas"]), 0);
        assert_eq!((c.view(View::All), c.tag("atlas"), c.tag("fish")), (1, 1, 0));
        let c = counts(&papers, &with(&["atlas"], &["fish"]), 0);
        assert_eq!((c.view(View::All), c.tag("atlas"), c.tag("fish")), (1, 1, 1));
        // A tag not excluded counts what the list shows with it added to the chosen ones.
        for f in [with(&[], &[]), with(&["atlas"], &[]), with(&[], &["fish"]), Filters { view: View::Unread, ..with(&["fish"], &[]) }] {
            let c = counts(&papers, &f, 0);
            for (tag, _) in tag_counts(&papers).into_iter().filter(|(tag, _)| !f.excluded(tag)) {
                let mut added = f.clone();
                if !added.chosen(&tag) { added.tags.push(tag.clone()) }
                assert_eq!(c.tag(&tag), filter_papers(&papers, &added, 0).len(), "{tag} under {f:?}");
            }
        }
    }

    #[test]
    fn the_sidebar_counts_follow_the_search_and_filters() {
        let papers = library();
        // Nothing set: the whole library, without the irrelevant paper.
        let all = counts(&papers, &Filters::default(), 0);
        assert_eq!((all.view(View::All), all.view(View::Starred), all.view(View::Unread)), (3, 1, 2));
        assert_eq!((all.tag("atlas"), all.tag("fish"), all.tag("none")), (2, 1, 0));
        assert_eq!(all.view(View::All), view_count(&papers, View::All, 0));
        // A search narrows every view and every tag.
        let searched = counts(&papers, &Filters { search: "atlas".into(), ..Default::default() }, 0);
        assert_eq!((searched.view(View::All), searched.view(View::Unread), searched.view(View::Starred)), (2, 1, 0));
        assert_eq!((searched.tag("atlas"), searched.tag("fish")), (2, 1));
        // The tags chosen narrow the views, and a tag counts the papers on show; the view chosen narrows the tags, not the other views.
        let tagged = counts(&papers, &Filters { tags: vec!["fish".into()], view: View::Unread, ..Default::default() }, 0);
        assert_eq!((tagged.view(View::All), tagged.view(View::Unread), tagged.view(View::Starred)), (1, 1, 0));
        assert_eq!((tagged.tag("atlas"), tagged.tag("fish")), (1, 1));
        // Asked for by name, the irrelevant paper is counted.
        let irrelevant = counts(&papers, &Filters { screening: "irrelevant".into(), ..Default::default() }, 0);
        assert_eq!(irrelevant.view(View::All), 1);
        // Each count is what the list shows with that view chosen.
        let f = Filters { search: "a".into(), year: "2021".into(), ..Default::default() };
        let c = counts(&papers, &f, 0);
        for view in VIEWS {
            assert_eq!(c.view(view), filter_papers(&papers, &Filters { view, ..f.clone() }, 0).len());
        }
    }

    #[test]
    fn years_are_one_year_a_span_or_the_last_few() {
        let papers = library();
        let now = time::millis("2026-06-15T00:00:00.000Z");
        let kept = |year: &str| {
            let mut found: Vec<i32> = filter_papers(&papers, &Filters { year: year.into(), ..Default::default() }, now).into_iter().filter_map(|i| papers[i].year).collect();
            found.sort();
            found
        };
        // The irrelevant paper of 2020 stays out, and the one without a year passes no filter by year.
        assert_eq!(kept("2024"), [2024]);
        assert_eq!(kept("2021-2024"), [2021, 2024]);
        assert_eq!(kept("2022-"), [2024]);
        assert_eq!(kept("-2021"), [2021]);
        assert_eq!(kept("2025-2021"), [] as [i32; 0]);
        // 近 3 年 in 2026 is 2024, 2025 and 2026; 近 6 年 reaches 2021.
        assert_eq!((kept("last:3"), kept("last:6")), (vec![2024], vec![2021, 2024]));
        assert_eq!(year_span("last:3", now), Some((Some(2024), None)));
        // What says no years keeps no paper, and does not pass for "everything".
        for nonsense in ["soon", "-", "last:0", "last:x", "20x0-2024"] {
            assert_eq!((year_span(nonsense, now), kept(nonsense).len()), (None, 0), "{nonsense}");
        }
        assert_eq!((span_value(Some(2020), None::<i32>), span_value(None, Some(2010)), span_value(Some(5.5), Some(10.)), span_value(None::<i32>, None)), ("2020-".into(), "-2010".into(), "5.5-10".into(), String::new()));
        assert_eq!(year_span(&span_value(Some(2000), Some(2026)), now), Some((Some(2000), Some(2026))));
    }

    #[test]
    fn impact_and_zone_are_the_journals() {
        // A journal of the table in 中科院's zone 3 with a low factor, beside Nature.
        let modest = journals::table().journals.iter().find(|j| j.cas == Some(3) && j.impact.is_some_and(|f| f < 5.) && j.quartile == "Q2" && journals::find(j.name()).is_some_and(|found| std::ptr::eq(found, *j))).unwrap();
        let mut papers = library();
        papers[0].journal = "Nature".into();
        papers[1].journal = modest.name().to_string();
        papers[2].journal = "Journal of Things Nobody Indexed".into();
        let kept = |edit: fn(&mut Filters)| {
            let mut f = Filters::default();
            edit(&mut f);
            titles(&papers, &f)
        };
        assert_eq!(kept(|f| f.impact = "10-".into()), ["Zebra fish atlas"]);
        assert_eq!(kept(|f| f.impact = "-5".into()), ["apple genome"]);
        assert_eq!(kept(|f| f.impact = "0-".into()), ["Zebra fish atlas", "apple genome"]);
        assert_eq!(kept(|f| f.impact = "many".into()).len(), 0);
        assert_eq!(impact_span("2.5-10"), Some((Some(2.5), Some(10.))));
        assert_eq!((impact_span("inf-"), impact_span("-")), (None, None));
        // 1 区 alone, then 1–3 区; JCR counts its quartiles the same way.
        assert_eq!(kept(|f| f.zone = "cas:1".into()), ["Zebra fish atlas"]);
        assert_eq!(kept(|f| f.zone = "cas:3".into()), ["Zebra fish atlas", "apple genome"]);
        assert_eq!(kept(|f| f.zone = "jcr:1".into()), ["Zebra fish atlas"]);
        assert_eq!(kept(|f| f.zone = "jcr:2".into()), ["Zebra fish atlas", "apple genome"]);
        assert_eq!(kept(|f| f.zone = "cas:9".into()).len(), 0);
        assert_eq!((zone_parts("xr:2"), zone_parts("cas"), zone_parts("abc:1")), (Some(("xr", 2)), None, None));
        // The same zones under another partition, when the 分区 column changes to it.
        assert_eq!((zone_in("cas:2", "jcr"), zone_in("", "jcr")), ("jcr:2".to_string(), String::new()));
        // The filters work together, and each counts as one that is set.
        let both = Filters { year: "2020-2022".into(), impact: "10-".into(), zone: "cas:1".into(), ..Default::default() };
        assert_eq!((titles(&papers, &both), both.active()), (vec!["Zebra fish atlas".to_string()], 3));
        assert_eq!(counts(&papers, &both, 0).view(View::All), 1);
        assert_eq!((count_with(&papers, |f| f.impact = "10-".into(), 0), count_with(&papers, |f| f.zone = "cas:3".into(), 0), count_with(&papers, |_| {}, 0)), (1, 2, 3));
    }

    #[test]
    fn tags_found_by_their_words() {
        assert!(tag_matches("单细胞转录组", "转录"));
        assert!(tag_matches("BiblioCell已纳入", "bibliocell"));
        assert!(tag_matches("细胞分化与谱系", "谱系 分化"));
        assert!(!tag_matches("细胞分化与谱系", "谱系 图谱"));
        assert!(tag_matches("atlas", "  "));
    }

    /// A library of papers named by number, each with the tags given.
    fn tagged_library(tags: &[&[&str]]) -> Vec<Paper> {
        tags.iter().enumerate().map(|(i, tags)| {
            let mut p = paper(&format!("P{i}"), None, "2026-01-01T00:00:00.000Z");
            p.tags = tags.iter().map(|tag| tag.to_string()).collect();
            p
        }).collect()
    }

    /// The tree with the most used first, as the sidebar has it when asked for.
    fn by_count(papers: &[Paper]) -> Vec<TagNode> {
        tag_tree(papers, &TagLook { by_count: true, ..Default::default() })
    }

    /// The tree as lines: each row indented by its depth, its label and how many papers it is on.
    fn drawn(tree: &[TagNode]) -> Vec<String> {
        tree.iter().map(|node| format!("{}{} {}", "  ".repeat(node.depth), node.label, node.papers)).collect()
    }

    #[test]
    fn a_name_is_read_as_levels() {
        assert_eq!(tag_levels("单细胞/植物"), ["单细胞", "植物"]);
        assert_eq!(tag_levels("atlas"), ["atlas"]);
        // A slash with nothing on one side of it divides nothing, and blanks around a level are not part of it.
        assert_eq!(tag_levels("/a//b/"), ["a", "b"]);
        assert_eq!(tag_levels(" a / b c "), ["a", "b c"]);
        // The full-width slash is the same sign, as it is to `tag_key`; the `#` a tag is referred to with is no level.
        assert_eq!(tag_levels("单细胞／植物"), ["单细胞", "植物"]);
        assert_eq!(tag_levels("#a/b"), ["a", "b"]);
        // A name of slashes alone is one level, itself; a backslash divides nothing.
        assert_eq!((tag_levels("/"), tag_levels("//"), tag_levels("a\\b")), (vec!["/"], vec!["//"], vec!["a\\b"]));
        // A branch is known case and width aside, however its slashes were typed.
        assert_eq!(branch_key("AI/虚拟细胞"), "ai/虚拟细胞");
        assert_eq!((branch_key("a／b"), branch_key("/A // B/"), branch_key("#a/b")), ("a/b".to_string(), "a/b".to_string(), "a/b".to_string()));
        assert_eq!((branch_key("/"), branch_key("//"), branch_key("CAR-T")), ("/".to_string(), "/".to_string(), "car-t".to_string()));
        // As many levels by name as by key, whatever the name.
        for name in ["a", "a/b", "/a//b/", "/", "//", "#/a", "a／b/c", " a / ", ""] {
            assert_eq!(tag_levels(name).len(), key_levels(&branch_key(name)).len(), "{name:?}");
        }
    }

    #[test]
    fn a_tag_is_under_its_parents_and_itself() {
        assert!(tag_under("单细胞/植物", "单细胞") && tag_under("单细胞/植物", "单细胞/植物") && tag_under("单细胞/植物/根", "单细胞"));
        // Not under a name it merely begins with, nor under what is below it.
        assert!(!tag_under("单细胞图谱", "单细胞") && !tag_under("单细胞", "单细胞/植物") && !tag_under("ab/c", "a"));
        // Case, width and stray slashes aside.
        assert!(tag_under("ai/大模型", "AI") && tag_under("AI／虚拟细胞", "ai") && tag_under("a//b", "/a/"));
        // The tag of slashes alone holds only itself.
        assert!(tag_under("/", "/") && tag_under("//", "/") && !tag_under("a/b", "/") && !tag_under("/", "a"));
        assert!(holds(&["x".into(), "Zotero/植物/根".into()], "zotero/植物") && !holds(&["x".into()], "zotero"));
        assert_eq!(branches_above("Zotero/植物/根"), ["zotero", "zotero/植物"]);
        assert_eq!((branches_above("atlas"), branches_above("/")), (Vec::<String>::new(), Vec::<String>::new()));
        assert_eq!(tag_place("Zotero/植物/根"), ("根".to_string(), "Zotero/植物".to_string()));
        assert_eq!(tag_place("atlas"), ("atlas".to_string(), String::new()));
    }

    #[test]
    fn tags_are_drawn_as_a_tree() {
        let papers = tagged_library(&[&["单细胞/植物"], &["单细胞/植物", "AI/虚拟细胞"], &["单细胞/肿瘤"], &["综述"], &["综述", "单细胞/肿瘤/免疫"], &["综述"], &["综述"]]);
        let tree = by_count(&papers);
        // The most used first among the rows of one parent, by name where two are on as many; a parent no paper holds
        // by its own name has a row and counts its branch, each paper once. `AI` has one row under it and so none of its own.
        assert_eq!(drawn(&tree), ["单细胞 4", "  植物 2", "  肿瘤 2", "    免疫 1", "综述 4", "AI/虚拟细胞 1"]);
        let row = |label: &str| tree.iter().find(|node| node.label == label).unwrap();
        assert_eq!((row("单细胞").path.as_str(), row("单细胞").held, row("单细胞").parent, row("单细胞").tags), ("单细胞", false, true, 3));
        assert_eq!((row("肿瘤").path.as_str(), row("肿瘤").held, row("肿瘤").parent, row("肿瘤").tags), ("单细胞/肿瘤", true, true, 2));
        assert_eq!((row("AI/虚拟细胞").path.as_str(), row("AI/虚拟细胞").key.as_str(), row("AI/虚拟细胞").parent), ("AI/虚拟细胞", "ai/虚拟细胞", false));
        // A paper judged irrelevant counts for no row, and a tag only it holds has none.
        let mut papers = papers;
        papers[0].screening = "irrelevant".into();
        papers[1].tags = vec!["单细胞/植物".into()];
        assert_eq!(drawn(&by_count(&papers)), ["综述 4", "单细胞 3", "  肿瘤 2", "    免疫 1", "  植物 1"]);
        assert!(by_count(&[]).is_empty());
    }

    #[test]
    fn a_tree_is_drawn_only_where_names_branch() {
        // A slash that divides nothing leaves the tag as it reads; a second tag beginning the same makes the parent.
        let tree = by_count(&tagged_library(&[&["PD-1/PD-L1"], &["and/or"]]));
        assert_eq!(drawn(&tree), ["and/or 1", "PD-1/PD-L1 1"]);
        let tree = by_count(&tagged_library(&[&["PD-1/PD-L1"], &["PD-1/TIM-3"]]));
        assert_eq!(drawn(&tree), ["PD-1 2", "  PD-L1 1", "  TIM-3 1"]);
        // `a/b` with `a` and without: a parent papers hold has its row even over a single one.
        assert_eq!(drawn(&by_count(&tagged_library(&[&["a/b"], &["a"], &["a", "a/b"]]))), ["a 3", "  b 2"]);
        assert_eq!(drawn(&by_count(&tagged_library(&[&["a/b"]]))), ["a/b 1"]);
        // As Zotero's collections come: the levels that do not branch are written on one row.
        let tree = by_count(&tagged_library(&[&["Zotero/植物/根"], &["Zotero/植物/根", "Zotero/植物/叶"], &["Zotero/植物/根/根毛"]]));
        assert_eq!(drawn(&tree), ["Zotero/植物 3", "  根 3", "    根毛 1", "  叶 1"]);
        assert_eq!((tree[0].path.as_str(), tree[0].key.as_str(), tree[0].tags), ("Zotero/植物", "zotero/植物", 3));
        // Stray slashes and the full-width one put a tag where its levels say; a name of slashes alone is a row.
        let tree = by_count(&tagged_library(&[&["/a//b/"], &["a／c"], &["/"], &["a/b"]]));
        assert_eq!(drawn(&tree), ["a 3", "  b 2", "  c 1", "/ 1"]);
        // Two spellings of one tag are one row, named as most papers spell it, and its count is of both.
        assert_eq!((tree[1].path.as_str(), tree[1].tags, tree[2].path.as_str()), ("/a//b/", 2, "a／c"));
        // Case aside `A/b` and `a/c` are one branch, spelt as its most used tag spells it.
        let tree = by_count(&tagged_library(&[&["a/c"], &["A/b"], &["A/b"]]));
        assert_eq!(drawn(&tree), ["A 3", "  b 2", "  c 1"]);
        assert_eq!((tree[0].path.as_str(), tree[2].path.as_str()), ("A", "a/c"));
        // Very many levels are no trouble.
        let deep = vec!["x"; 5000].join("/");
        let tree = by_count(&tagged_library(&[&[deep.as_str()]]));
        assert_eq!((tree.len(), tree[0].label.len()), (1, deep.len()));
    }

    #[test]
    fn a_parent_stands_for_its_branch_in_the_list_and_the_counts() {
        let papers = tagged_library(&[&["单细胞/植物"], &["单细胞/植物", "AI/虚拟细胞"], &["单细胞/肿瘤"], &["综述"], &["综述", "单细胞"], &[]]);
        let shown = |tags: &[&str], not_tags: &[&str]| titles(&papers, &Filters { tags: tags.iter().map(|t| t.to_string()).collect(), not_tags: not_tags.iter().map(|t| t.to_string()).collect(), ..Default::default() });
        // A parent shows the papers holding it or anything below it; a leaf is as it was.
        assert_eq!(shown(&["单细胞"], &[]), ["P0", "P1", "P2", "P4"]);
        assert_eq!(shown(&["单细胞/植物"], &[]), ["P0", "P1"]);
        assert_eq!(shown(&["AI"], &[]), ["P1"]);
        // Every tag chosen must be held, each in its own branch; an excluded parent hides its branch.
        assert_eq!(shown(&["单细胞", "AI"], &[]), ["P1"]);
        assert_eq!(shown(&["单细胞", "综述"], &[]), ["P4"]);
        assert_eq!(shown(&[], &["单细胞"]), ["P3", "P5"]);
        assert_eq!(shown(&["单细胞"], &["单细胞/植物"]), ["P2", "P4"]);
        // A name that only begins the same is another tag.
        assert_eq!(shown(&["单"], &[]).len(), 0);
        // Each row's number is what the list shows with the row added to the chosen ones, parents too.
        let tree = by_count(&papers);
        for f in [Filters::default(), Filters { tags: vec!["单细胞".into()], ..Default::default() }, Filters { tags: vec!["综述".into()], not_tags: vec!["AI".into()], ..Default::default() }, Filters { not_tags: vec!["单细胞/植物".into()], ..Default::default() }] {
            let c = counts(&papers, &f, 0);
            for node in tree.iter().filter(|node| !f.excluded(&node.path) && !f.not_tags.iter().any(|not| tag_under(&node.path, not))) {
                let mut added = f.clone();
                if !added.chosen(&node.path) { added.tags.push(node.path.clone()) }
                assert_eq!(c.tag(&node.path), filter_papers(&papers, &added, 0).len(), "{} under {f:?}", node.path);
            }
        }
        // With nothing set a row's number is the tree's own, and an excluded parent counts what it alone hides.
        let c = counts(&papers, &Filters::default(), 0);
        assert!(tree.iter().all(|node| c.tag(&node.path) == node.papers));
        let c = counts(&papers, &Filters { not_tags: vec!["单细胞".into()], ..Default::default() }, 0);
        assert_eq!((c.view(View::All), c.tag("单细胞"), c.tag("单细胞/植物"), c.tag("综述")), (2, 4, 0, 1));
        // The choices go by branch too: another spelling of a chosen tag is that tag.
        let mut f = Filters::default();
        f.click_tag("AI/虚拟细胞", false);
        assert!(f.chosen("ai／虚拟细胞") && !f.chosen("AI") && f.set_under("AI") && !f.set_under("AI/虚拟细胞/x") && !f.set_under("单细胞"));
        f.click_tag("ai/虚拟细胞", true);
        assert!(f.tags.is_empty());
        f.exclude_tag("单细胞");
        f.click_tag("单细胞/", false);
        assert_eq!(f, Filters::default());
    }

    #[test]
    fn a_branch_is_renamed_with_what_is_under_it() {
        assert_eq!(moved("单细胞/植物", "单细胞", "scRNA").as_deref(), Some("scRNA/植物"));
        assert_eq!(moved("单细胞", "单细胞", "scRNA").as_deref(), Some("scRNA"));
        // To another depth, and under itself.
        assert_eq!(moved("a/b/c", "a/b", "x").as_deref(), Some("x/c"));
        assert_eq!(moved("a/b", "a", "x/y").as_deref(), Some("x/y/b"));
        assert_eq!((moved("a", "a", "a/b").as_deref(), moved("a/b", "a", "a/b").as_deref()), (Some("a/b"), Some("a/b/b")));
        // The new name's slashes are set right; what is not under the branch does not move.
        assert_eq!(moved("A／b", "a", " x//y/ ").as_deref(), Some("x/y/b"));
        assert_eq!((moved("ab", "a", "x"), moved("b/a", "a", "x")), (None, None));
        let known = [("综述".to_string(), 3), ("AI/大模型".to_string(), 2), ("单细胞/植物".to_string(), 2), ("单细胞".to_string(), 1), ("ai/虚拟细胞".to_string(), 1)];
        let after = |tags: &[&str], branch: &str, name: Option<&str>| retagged(&tags.iter().map(|t| t.to_string()).collect::<Vec<_>>(), branch, name, &known);
        assert_eq!(after(&["综述", "单细胞/植物", "单细胞"], "单细胞", Some("scRNA")), ["综述", "scRNA/植物", "scRNA"]);
        // Renamed onto a tag the library has, the branch is merged into it and spelt its way; a paper holding both keeps one.
        assert_eq!(after(&["ai/虚拟细胞", "单细胞/植物"], "ai", Some("AI")), ["AI/虚拟细胞", "单细胞/植物"]);
        assert_eq!(after(&["单细胞/植物/大模型"], "单细胞/植物", Some("ai")), ["AI/大模型"]);
        assert_eq!(after(&["单细胞/植物/大模型", "AI/大模型", "x"], "单细胞/植物", Some("ai")), ["AI/大模型", "x"]);
        assert_eq!(after(&["a/x", "A/X", "综述"], "a/x", Some("综述")), ["综述"]);
        // Only the case changed: no other tag is that name, so it is spelt as typed.
        assert_eq!(after(&["单细胞/植物", "单细胞"], "单细胞", Some("单细胞组")), ["单细胞组/植物", "单细胞组"]);
        // Taken off, the whole branch goes and the rest stays in its order; a paper without it is as it was.
        assert_eq!(after(&["综述", "单细胞/植物", "x", "单细胞"], "单细胞", None), ["综述", "x"]);
        assert_eq!(after(&["综述", "单细胞图谱"], "单细胞", Some("y")), ["综述", "单细胞图谱"]);
        // The tags chosen in the branch follow it.
        let mut f = Filters { tags: vec!["单细胞/植物".into(), "综述".into()], not_tags: vec!["单细胞".into(), "x".into()], ..Default::default() };
        f.retag("单细胞", Some("scRNA"));
        assert_eq!((f.tags.join(","), f.not_tags.join(",")), ("scRNA/植物,综述".to_string(), "scRNA,x".to_string()));
        f.retag("scrna", None);
        assert_eq!((f.tags.join(","), f.not_tags.join(",")), ("综述".to_string(), "x".to_string()));
        // What a rename or a removal would change: the stored tags in the branch and the papers holding one.
        let mut papers = tagged_library(&[&["单细胞/植物"], &["单细胞/植物", "单细胞"], &["单细胞/肿瘤"], &["综述"]]);
        papers[2].screening = "irrelevant".into();
        assert_eq!((branch_use(&papers, "单细胞"), branch_use(&papers, "单细胞/植物"), branch_use(&papers, "无")), ((3, 3), (1, 2), (0, 0)));
    }

    #[test]
    fn the_rows_of_one_parent_are_by_name_or_by_count_after_those_kept_at_the_top() {
        let papers = tagged_library(&[&["综述", "单细胞/植物"], &["综述", "atlas"], &["单细胞/肿瘤", "Zotero/根/根毛"], &["单细胞/肿瘤", "BMP"]]);
        let names = |look: &TagLook| tag_tree(&papers, look).into_iter().map(|node| format!("{}{}", "  ".repeat(node.depth), node.label)).collect::<Vec<_>>();
        assert_eq!(names(&TagLook::default()), ["atlas", "BMP", "Zotero/根/根毛", "单细胞", "  植物", "  肿瘤", "综述"]);
        assert_eq!(names(&TagLook { by_count: true, ..Default::default() }), ["单细胞", "  肿瘤", "  植物", "综述", "atlas", "BMP", "Zotero/根/根毛"]);
        // Kept at the top of its branch; a row that stands for levels without rows of their own is kept as that row.
        let mut look = TagLook::default();
        for tag in ["单细胞/肿瘤", "综述", "Zotero/根/根毛"] { look.pin(tag, true) }
        assert_eq!(names(&look), ["Zotero/根/根毛", "综述", "atlas", "BMP", "单细胞", "  肿瘤", "  植物"]);
    }

    #[test]
    fn the_sidebar_lists_what_is_unfolded() {
        // Folded, a parent hides every row under it, whatever is open below.
        let tree = by_count(&tagged_library(&[&["a/b/c"], &["a/b/d"], &["a/e"], &["f"]]));
        let labels = |rows: &[usize]| rows.iter().map(|&at| tree[at].label.clone()).collect::<Vec<_>>();
        assert_eq!(labels(&tag_rows(&tree, |node| node.key == "a/b")), ["a", "f"]);
        assert_eq!(labels(&tag_rows(&tree, |node| node.key == "a")), ["a", "b", "e", "f"]);
        assert_eq!(labels(&tag_rows(&tree, |_| true)), ["a", "b", "c", "d", "e", "f"]);
        // Found by words anywhere in its path, a parent before what is under it, the most used first.
        let paths = |words: &str| tag_hits(&tree, words).into_iter().map(|at| tree[at].path.clone()).collect::<Vec<_>>();
        assert_eq!(paths("b"), ["a/b", "a/b/c", "a/b/d"]);
        assert_eq!(paths("a d"), ["a/b/d"]);
        assert_eq!((paths("f"), paths("zz").len()), (vec!["f".to_string()], 0));
    }
}
