//! Statistics tables in a source-data sheet (GraphPad Prism's exports): cut out of the grid so their derived
//! numbers never reach the digit tests, and asked whether they agree with themselves and with the raw data.
//!
//! Prism writes its analysis beside or below the raw data: multiple-comparison tables (Mean Diff., 95% CI,
//! Significant?, Summary, Adjusted P) and a t test's keys and values. Those numbers are derived, so "<0.0001" down
//! a column is expected, no trace. `split_sheet` cuts the blocks out of the grid; `check_blocks` asks what a
//! statistician would: do the stars match the P values, is each CI centred on its mean difference, and does the
//! table come out of the deposited raw data (as given, then rounded to fewer decimals, because authors often
//! analyse a rounded copy).
//!
//! Nothing here reaches outside: Tukey's test needs the studentized range, which is integrated from its
//! definition (`StudentRange`), and matching a label to the nearest group name is Ratcliff and Obershelp's
//! measure (`ratio`).

use super::cells::{self, BlockView, Finding, key, number, places};
use super::sheet::{self, Row};
use crate::table::column_name;
use regex::Regex;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::LazyLock;

/// What a column of a summary table is headed when it holds a standard deviation, or a standard error.
pub const SD_NAMES: [&str; 5] = ["sd", "std. deviation", "std deviation", "standard deviation", "stdev"];
pub const SEM_NAMES: [&str; 6] = ["sem", "se", "s.e.m.", "std. error", "standard error", "std. error of mean"];
/// Headers of a summary's own columns: where they stand beside raw replicates, they and nothing else are cut.
pub const STAT_NAMES: [&str; 35] = [
    "sd", "std. deviation", "std deviation", "standard deviation", "stdev", "sem", "se", "s.e.m.", "std. error", "standard error", "std. error of mean",
    "mean", "n", "count", "number of values", "median", "minimum", "maximum", "min", "max", "range", "sum", "variance", "cv", "coefficient of variation",
    "geometric mean", "lower 95% ci of mean", "upper 95% ci of mean", "lower 95% ci", "upper 95% ci", "25% percentile", "75% percentile", "p value", "p-value", "p",
];

static MULTI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)multiple comparisons test").unwrap());
static TTEST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bt[ -]test\b|Mann-Whitney|Wilcoxon").unwrap());
static STAT_HEADER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)Mean Diff|CI of diff|Significant|threshold|Summary|P Value|SE of diff|^Mean [12]$|^n[12]$|^q$|^DF$|Predicted").unwrap());
/// Prism's second table: Mean 1 | Mean 2 | Mean Diff. | SE of diff. | n1 | n2 | q.
static DETAILS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^Test details$").unwrap());
/// The second half of Prism's t test: means, difference ± SEM, CI, R².
static HOW_BIG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^How big is the difference").unwrap());
/// What Prism writes under the name of a t test. A data column that is merely headed "t-test" has numbers there.
static TTEST_KEY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(?:P value|Exact or approximate|Significantly different|One- or two-tailed|Sum of|Mann-Whitney U)|\bt, ?df\b").unwrap());
/// "Figure 2E", "Fig. 3a", "Supplementary Fig. S1".
static PANEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(?:supp\w*\.?\s*|extended data\s*)?fig").unwrap());
const NUMBER: &str = r"-?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?";
static T_DF: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"t\s*=\s*({NUMBER}).*?df\s*=\s*({NUMBER})")).unwrap());
static SPREAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"^\s*({NUMBER})\s*±\s*({NUMBER})")).unwrap());
static INTERVAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*(-?[\d.eE+-]+)\s+to\s+(-?[\d.eE+-]+)").unwrap());
/// The raw data as given, then kept to three, two, one and no decimals.
const ROUNDINGS: [Option<i32>; 5] = [None, Some(3), Some(2), Some(1), Some(0)];
/// Pairs of raw groups tried for the two a t test compared.
const TTEST_PAIRS: usize = 2000;

/// What kind of statistics table a block is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BlockKind {
    /// A multiple-comparisons table (Mean Diff., 95% CI, Significant?, Adjusted P).
    #[default]
    Comparisons,
    /// Group | Mean | SD | N rows.
    Descriptive,
    /// A t test's keys and values.
    TTest,
}

/// One statistics table cut out of a sheet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Block {
    pub kind: BlockKind,
    /// What the block calls itself: the test's name.
    pub test: String,
    /// Its first cell as a spreadsheet names it: `B12`.
    pub at: String,
    /// The label beside its header that names it ("Total"), and the panel it stands under ("Figure 2E").
    pub category: String,
    pub panel: String,
    pub header: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// For a descriptive block beside the replicates it summarises: each row's replicates.
    pub replicates: Vec<Vec<String>>,
    /// A t test's keys and values, in the sheet's order.
    pub items: Vec<(String, String)>,
    /// It could not be told which table of the sheet it belongs to.
    pub ambiguous: bool,
}

/// One group's replicates: its name as compared (`cells::key`), as written, and its numbers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    pub key: String,
    pub label: String,
    pub values: Vec<f64>,
}

/// The replicates of every group of a table, in the table's order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Groups {
    pub entries: Vec<Group>,
}

impl Groups {
    pub fn get(&self, key: &str) -> Option<&Group> {
        self.entries.iter().find(|group| group.key == key)
    }
}

/// What checking a sheet's statistics blocks came to: what was checked and held, and what did not.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Checked {
    pub checks: Vec<String>,
    pub findings: Vec<Finding>,
}

// ---- cutting blocks out of the grid

/// The grid with the statistics cells blanked, and the statistics blocks.
pub fn split_sheet(rows: Vec<Row>) -> (Vec<Row>, Vec<Block>) {
    // The panel titles are read before anything is cut: a block is named by the sheet as it stood.
    let titles: Vec<String> = rows.iter().map(title).collect();
    let mut grid = rows;
    let mut blocks = vec![];
    for r in 0..grid.len() {
        // Only a cell of words names a statistics block; the numbers, most of any sheet, are passed over.
        let (mut mean, mut spread) = (false, false);
        for cell in grid[r].cells.iter().filter(|cell| words(cell)) {
            let lower = cell.to_lowercase();
            mean |= lower == "mean";
            spread |= SD_NAMES.contains(&lower.as_str()) || SEM_NAMES.contains(&lower.as_str());
        }
        if mean && spread {
            blocks.extend(cut_descriptive(&mut grid, r));
            continue;
        }
        for c in 0..grid[r].cells.len() {
            // The row is cut in place, so every look at it sees what is left.
            let text = grid[r].cells[c].as_str();
            if !words(text) { continue }
            if MULTI.is_match(text) || (DETAILS.is_match(text) && STAT_HEADER.is_match(at(&grid, r, c + 1))) {
                blocks.push(cut_comparisons(&mut grid, r, c));
            } else if TTEST.is_match(text) && (r + 1..r + 5).any(|i| TTEST_KEY.is_match(at(&grid, i, c))) {
                blocks.push(cut_keyvalue(&mut grid, r, c));
            }
        }
    }
    // The panel each block belongs to, as the sheet titles it: the closest "Figure 2E" above.
    for block in &mut blocks {
        let above = row_of(&block.at).saturating_sub(1).min(titles.len());
        block.panel = titles[..above].iter().rev().find(|title| !title.is_empty()).cloned().unwrap_or_default();
    }
    (grid, blocks)
}

/// A cell of words: something stands in it, and it is no number.
fn words(cell: &str) -> bool {
    !cell.is_empty() && !sheet::is_number(cell)
}

/// A row that is a panel's title and nothing else: that title.
fn title(row: &Row) -> String {
    let mut filled = row.cells.iter().filter(|cell| !cell.is_empty());
    match (filled.next(), filled.next()) {
        (Some(only), None) if PANEL.is_match(only) => only.clone(),
        _ => String::new(),
    }
}

fn cut_comparisons(grid: &mut [Row], r: usize, c: usize) -> Block {
    let mut end = c + 1;
    while end < grid[r].cells.len() && STAT_HEADER.is_match(&grid[r].cells[end]) { end += 1 }
    let names: Vec<String> = grid[r].cells[c..end].to_vec();
    let (mut rows, mut i): (Vec<Vec<String>>, usize) = (vec![], r + 1);
    while i < grid.len() && !at(grid, i, c).is_empty() && !MULTI.is_match(at(grid, i, c)) && !DETAILS.is_match(at(grid, i, c)) {
        rows.push((c..end).map(|k| at(grid, i, k).to_string()).collect());
        i += 1;
    }
    // A label just left of the header with nothing under it names the block ("Total", "Vesicle").
    let mut category = String::new();
    if c > 0 && !at(grid, r, c - 1).is_empty() && (r + 1..i).all(|k| at(grid, k, c - 1).is_empty()) { category = std::mem::take(&mut grid[r].cells[c - 1]) }
    blank(grid, r, i, c, end);
    Block { kind: BlockKind::Comparisons, test: names[0].clone(), at: cell_ref(r, c), category, header: names, rows, ..Default::default() }
}

/// Group | Mean | SD | N … rows, the summary a figure's bars are drawn from.
///
/// The same headers also close a table of raw replicates (Sample | rep1 | rep2 | rep3 | Mean | SD). There the
/// replicates are the data: only the statistics columns are cut, one block per run of them, and each block keeps
/// its rows' replicates, so every Mean and SD is checked against the row it stands in. The replicates are the two
/// or more numeric columns standing before the statistics; numeric columns after them count only when the Means
/// are theirs (Gene | Mean | SD | r1 | r2 | r3), since a summary table goes on with columns of its own
/// (… | N | Lower CI | Upper CI).
fn cut_descriptive(grid: &mut [Row], r: usize) -> Vec<Block> {
    let names: Vec<String> = grid[r].cells.clone();
    let lower: Vec<String> = names.iter().map(|name| name.to_lowercase()).collect();
    let filled: Vec<usize> = (0..names.len()).filter(|k| !names[*k].is_empty()).collect();
    let (left, right) = (filled[0], filled[filled.len() - 1] + 1);
    let mut end = r + 1;
    while end < grid.len() && !at(grid, end, left).is_empty() { end += 1 }
    let numeric = |k: usize| {
        let cells: Vec<&str> = (r + 1..end).map(|i| at(grid, i, k)).filter(|cell| !cell.is_empty()).collect();
        cells.iter().filter(|cell| number(cell).is_some()).count() as f64 >= (0.5 * cells.len() as f64).max(2.0)
    };
    let stat: Vec<usize> = filled.iter().copied().filter(|k| STAT_NAMES.contains(&lower[*k].as_str())).collect();
    let data: Vec<usize> = filled.iter().copied().filter(|k| !stat.contains(k) && numeric(*k)).collect();
    let label = (!stat.contains(&left) && !data.contains(&left)).then_some(left);
    let mut runs: Vec<Vec<usize>> = vec![];
    for k in stat {
        match runs.last_mut() {
            Some(run) if run[run.len() - 1] + 1 == k => run.push(k),
            _ => runs.push(vec![k]),
        }
    }
    let (mut blocks, mut cut): (Vec<Block>, Vec<(usize, usize)>) = (vec![], vec![]);
    for (n, run) in runs.iter().enumerate() {
        let (first, last) = (run[0], run[run.len() - 1]);
        let held = |name: &str| run.iter().any(|k| lower[*k] == name);
        // A lone N or Median column stays where it is, as data.
        if !held("mean") || !SD_NAMES.iter().chain(&SEM_NAMES).any(|name| held(name)) { continue }
        let after = if n > 0 { runs[n - 1][runs[n - 1].len() - 1] + 1 } else { 0 };
        let mut source: Vec<usize> = data.iter().copied().filter(|k| after <= *k && *k < first).collect();
        if source.len() < 2 {
            let before = runs.get(n + 1).map_or(right, |next| next[0]);
            source = data.iter().copied().filter(|k| last < *k && *k < before).collect();
            let mean = run.iter().copied().find(|k| lower[*k] == "mean").unwrap_or(first);
            let theirs: Vec<bool> = (r + 1..end).filter_map(|i| {
                let values = numbers(source.iter().map(|k| at(grid, i, *k)));
                (values.len() >= 2 && number(at(grid, i, mean)).is_some()).then(|| agrees(at(grid, i, mean), average(&values)))
            }).collect();
            if source.len() < 2 || 2 * theirs.iter().filter(|agreed| **agreed).count() < theirs.len().max(1) { continue }
        }
        let labelled = |i: Option<usize>| label.map_or(String::new(), |k| i.map_or(names[k].clone(), |i| at(grid, i, k).to_string()));
        blocks.push(Block {
            kind: BlockKind::Descriptive,
            test: "描述统计".to_string(),
            at: cell_ref(r, first),
            header: [labelled(None)].into_iter().chain(run.iter().map(|k| names[*k].clone())).collect(),
            rows: (r + 1..end).map(|i| [labelled(Some(i))].into_iter().chain(run.iter().map(|k| at(grid, i, *k).to_string())).collect()).collect(),
            replicates: (r + 1..end).map(|i| source.iter().map(|k| at(grid, i, *k).to_string()).collect()).collect(),
            ..Default::default()
        });
        cut.push((first, last + 1));
    }
    // A summary table: label, statistics, and whatever else its header row holds.
    if blocks.is_empty() {
        let rows = (r + 1..end).map(|i| (left..right).map(|k| at(grid, i, k).to_string()).collect()).collect();
        blank(grid, r, end, left, right);
        return vec![Block { kind: BlockKind::Descriptive, test: "描述统计".to_string(), at: cell_ref(r, left), header: names[left..right].to_vec(), rows, ..Default::default() }];
    }
    // After every block has read its rows.
    for (from, to) in cut { blank(grid, r, end, from, to) }
    blocks
}

fn cut_keyvalue(grid: &mut [Row], r: usize, c: usize) -> Block {
    let (mut items, mut i): (Vec<(String, String)>, usize) = (vec![], r + 1);
    while i < grid.len() && !at(grid, i, c).is_empty() {
        let (name, value) = (at(grid, i, c).to_string(), at(grid, i, c + 1).to_string());
        // A key written twice keeps its place and its last value.
        match items.iter_mut().find(|(known, _)| *known == name) {
            Some(item) => item.1 = value,
            None => items.push((name, value)),
        }
        i += 1;
        // One blank row, then "How big is the difference?": the same test goes on.
        if at(grid, i, c).is_empty() && HOW_BIG.is_match(at(grid, i + 1, c)) { i += 2 }
    }
    let test = grid[r].cells[c].clone();
    blank(grid, r, i, c, c + 2);
    Block { kind: BlockKind::TTest, test, at: cell_ref(r, c), items, ..Default::default() }
}

/// The cell at a place of the grid, "" where the grid has none.
fn at(grid: &[Row], r: usize, c: usize) -> &str {
    grid.get(r).and_then(|row| row.cells.get(c)).map_or("", |cell| cell.as_str())
}

fn blank(grid: &mut [Row], top: usize, bottom: usize, left: usize, right: usize) {
    for row in &mut grid[top..bottom] {
        let end = right.min(row.cells.len());
        for cell in &mut row.cells[left.min(end)..end] { cell.clear() }
    }
}

/// The cell as a spreadsheet names it: B12.
fn cell_ref(r: usize, c: usize) -> String {
    format!("{}{}", column_name(c), r + 1)
}

/// The row of a cell named as a spreadsheet names it.
fn row_of(cell: &str) -> usize {
    cell.trim_start_matches(|letter: char| letter.is_ascii_uppercase()).parse().unwrap_or(1)
}

// ---- raw groups, whatever the layout

/// The replicates of each group, whatever the layout, under the names the comparison tables call them by.
///
/// Three layouts occur in source data: a group per column (a header row on top), a group per row (its label in
/// the first cell, the replicates across), and a grouped table where each row label is split by condition
/// headers spanning several columns ("EV" × "Mock").
pub fn raw_groups(rows: &[Row]) -> Groups {
    let (mut groups, mut known): (Groups, HashSet<String>) = (Groups::default(), HashSet::new());
    let mut add = |name: &str, values: &[String]| {
        let (found, name_key) = (numbers(values.iter().map(|value| value.as_str())), key(name));
        if found.len() >= 2 && !known.contains(&name_key) {
            known.insert(name_key.clone());
            groups.entries.push(Group { key: name_key, label: name.split_whitespace().collect::<Vec<_>>().join(" "), values: found });
        }
    };
    for column in sheet::rows_to_columns(rows) { add(&column.name, &column.cells) }
    let mut spans: Vec<(String, usize, usize)> = vec![];
    for row in rows {
        let cells = &row.cells;
        if cells.iter().all(|cell| cell.is_empty()) { continue }
        let labels: Vec<(usize, &String)> = cells.iter().enumerate().skip(1).filter(|(_, text)| !text.is_empty() && number(text).is_none()).collect();
        if labels.len() >= 2 && !cells[1..].iter().any(|text| number(text).is_some()) {
            spans = labels.iter().enumerate().map(|(i, (k, name))| ((*name).clone(), *k, labels.get(i + 1).map_or(cells.len(), |next| next.0))).collect();
            continue;
        }
        if !cells[0].is_empty() && number(&cells[0]).is_none() {
            add(&cells[0], &cells[1..]);
            for (name, low, high) in &spans { add(&format!("{} {name}", cells[0]), &cells[(*low).min(cells.len())..(*high).min(cells.len())]) }
        }
    }
    groups
}

/// The groups with each found by its key at once: a sheet of labelled rows has thousands.
struct Raw<'a> {
    groups: &'a Groups,
    by_key: HashMap<&'a str, &'a Group>,
}

impl<'a> Raw<'a> {
    fn of(groups: &'a Groups) -> Raw<'a> {
        let mut by_key = HashMap::new();
        for group in &groups.entries { by_key.entry(group.key.as_str()).or_insert(group); }
        Raw { groups, by_key }
    }

    fn get(&self, key: &str) -> Option<&'a Group> {
        self.by_key.get(key).copied()
    }

    fn none(&self) -> bool {
        self.groups.entries.is_empty()
    }
}

// ---- checking them

/// Whether the blocks agree with themselves and with the raw data.
pub fn check_blocks(blocks: &[Block], sheet: &str, groups: &Groups) -> Checked {
    let raw = Raw::of(groups);
    let mut out = Checked::default();
    for block in blocks {
        let label = [block.panel.as_str(), block.category.as_str()].into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join("，");
        let place = format!("{sheet} {}{}", block.at, if label.is_empty() { String::new() } else { format!("（{label}）") });
        match block.kind {
            BlockKind::Comparisons => check_comparisons(block, &raw, &place, &mut out),
            BlockKind::Descriptive => check_descriptive(block, &raw, &place, &mut out),
            BlockKind::TTest => check_ttest(block, &raw, &place, &mut out),
        }
    }
    out
}

/// A finding about a block, with the block as it stands in the sheet; `rows` are the block's rows it is about.
fn finding(block: &Block, kind: &str, target: &str, score: f64, detail: String, rows: &[usize]) -> Finding {
    let (header, mut shown): (Vec<String>, Vec<Vec<String>>) = match block.kind {
        BlockKind::TTest => (vec![block.test.clone(), String::new()], block.items.iter().map(|(name, value)| vec![name.clone(), value.clone()]).collect()),
        _ => (block.header.clone(), block.rows.clone()),
    };
    shown.truncate(24);
    let hits: Vec<usize> = rows.iter().copied().filter(|k| *k < shown.len()).collect::<BTreeSet<usize>>().into_iter().collect();
    Finding { kind: kind.to_string(), target: target.to_string(), score, detail, block: Some(BlockView { at: block.at.clone(), header, rows: shown, hits }), ..Default::default() }
}

/// One row of a comparisons table, read.
struct Line<'a> {
    index: usize,
    name: &'a str,
    pair: Option<(String, String)>,
    diff: Option<f64>,
    means: (Option<f64>, Option<f64>),
    ci: Option<(f64, f64)>,
    sig: String,
    summary: &'a str,
    p: Option<(f64, f64)>,
}

fn check_comparisons(block: &Block, raw: &Raw, place: &str, out: &mut Checked) {
    let column = |pattern: &str| block.header.iter().position(|name| name.to_lowercase().contains(&pattern.to_lowercase()));
    let (m1, m2, diff, ci, sig, below, summary, p) = (column("Mean 1"), column("Mean 2"), column("Mean Diff"), column("CI"), column("Significant"), column("threshold"), column("Summary"), column("P Value"));
    let lines: Vec<Line> = block.rows.iter().enumerate().map(|(index, row)| {
        let name = get(row, Some(0));
        Line {
            index,
            name,
            pair: name.split_once(" vs. ").map(|(a, b)| (key(a), key(b))),
            diff: number(get(row, diff)),
            means: (number(get(row, m1)), number(get(row, m2))),
            ci: interval(get(row, ci)),
            // Newer Prism writes "Below threshold?" (Yes = significant) where older versions wrote "Significant?"
            sig: (if get(row, sig).is_empty() { get(row, below) } else { get(row, sig) }).to_lowercase(),
            summary: get(row, summary),
            p: p_range(get(row, p)),
        }
    }).collect();

    // Each contradiction, and the row it is in.
    let (mut internal, mut rows): (Vec<String>, Vec<usize>) = (vec![], vec![]);
    for line in &lines {
        let mut found = vec![];
        if let (Some(diff), Some(ci)) = (line.diff, line.ci) && ((ci.0 + ci.1) / 2.0 - diff).abs() > tol(ci.0) + tol(ci.1) {
            found.push(format!("{}：CI {} 到 {} 的中点不是均值差 {}", line.name, repr(ci.0), repr(ci.1), repr(diff)));
        }
        if let (Some(m1), Some(m2), Some(diff)) = (line.means.0, line.means.1, line.diff) && (m1 - m2 - diff).abs() > tol(m1) + tol(m2) + tol(diff) {
            found.push(format!("{}：Mean 1 − Mean 2 = {}，报告的均值差是 {}", line.name, general(m1 - m2, 4), repr(diff)));
        }
        found.extend(p_consistency(line.name, line.p, line.summary, &line.sig));
        rows.extend(std::iter::repeat_n(line.index, found.len()));
        internal.extend(found);
    }
    let test = block.test.as_str();
    if !internal.is_empty() {
        out.findings.push(finding(block, "stats_internal", place, 30.0, format!("{test} 表内自相矛盾 {} 处，例如：{}", internal.len(), internal[..internal.len().min(3)].join("；")), &rows));
    }

    let compared: Vec<&Line> = lines.iter().filter(|line| line.pair.is_some() && line.diff.is_some()).collect();
    let consistency = format!("{} 行，表内一致性{}", lines.len(), if internal.is_empty() { "通过" } else { "有问题" });
    // A label as compared, and as the comparison table wrote it.
    let mut written: HashMap<String, &str> = HashMap::new();
    for line in &compared {
        for part in line.name.split(" vs. ") { written.entry(key(part)).or_insert(part.trim()); }
    }
    let wanted: BTreeSet<&str> = compared.iter().filter_map(|line| line.pair.as_ref()).flat_map(|(a, b)| [a.as_str(), b.as_str()]).collect();
    let (mapping, renamed) = resolve_names(&wanted, raw);
    let renamed: Vec<(&str, &str)> = renamed.into_iter().map(|(a, b)| (written.get(a).copied().unwrap_or(a), raw.get(b).map_or(b, |group| group.label.as_str()))).collect();
    // The rows whose two groups the raw data have, with those groups.
    let pairs: Vec<(&Line, &str, &str)> = compared.iter().filter_map(|line| {
        let (a, b) = line.pair.as_ref()?;
        Some((*line, *mapping.get(a.as_str())?, *mapping.get(b.as_str())?))
    }).collect();
    let names: Vec<&str> = pairs.iter().flat_map(|(_, a, b)| [*a, *b]).collect::<BTreeSet<&str>>().into_iter().collect();
    let relabel = renamed.first().map_or(String::new(), |(a, b)| format!("；比较表的组名与原始数据不一致（例如 {a} ↔ {b}），按最接近的组名对应"));
    if diff.is_none() {
        out.checks.push(format!("{place} {test}：{consistency}；只给了 P 值、没有均值差，也没写明检验方法，未复算。"));
        return;
    }
    if raw.none() {
        out.checks.push(format!("{place} {test}：{consistency}；这张表只有统计结果、没有原始数据，未复算。"));
        return;
    }
    if block.ambiguous {
        out.checks.push(format!("{place} {test}：{consistency}；本表堆叠了多个子表，无法确定它对应哪一个，未复算。"));
        return;
    }
    let values: Vec<&[f64]> = names.iter().map(|name| raw.get(name).map_or(&[][..], |group| group.values.as_slice())).collect();
    if pairs.is_empty() || values.iter().any(|values| values.len() < 2) {
        out.checks.push(format!("{place} {test}：{consistency}；比较组名对不上本表原始列，未复算。"));
        return;
    }
    // "A vs. A" is no family.
    let tukey = test.to_lowercase().contains("tukey") && ci.is_some() && names.len() > 1;
    let index = |name: &str| names.binary_search(&name).unwrap_or(0);
    // Deviations are measured against the CI half-width: a mean difference near 0 makes relative error meaningless.
    let widths: Vec<f64> = pairs.iter().filter_map(|(line, _, _)| line.ci).map(|ci| (ci.1 - ci.0) / 2.0).collect();
    let mut scale = if widths.is_empty() { pairs.iter().filter_map(|(line, _, _)| line.diff).map(f64::abs).fold(f64::NEG_INFINITY, f64::max) } else { widths.iter().copied().fold(f64::NEG_INFINITY, f64::max) };
    if scale == 0.0 { scale = 1.0 }
    // The family's studentized range is the same at every rounding: the sizes of the groups do not change.
    let sizes: Vec<f64> = values.iter().map(|values| values.len() as f64).collect();
    let freedom = sizes.iter().sum::<f64>() - sizes.len() as f64;
    let family = tukey.then(|| {
        let range = StudentRange::new(names.len(), freedom);
        let critical = range.ppf(0.95);
        (range, critical)
    });
    // The rounding that comes nearest: how many rows miss, the worst deviation over the scale, its digits, the misses.
    let mut best: Option<(usize, f64, Option<i32>, Vec<(usize, String)>)> = None;
    // The first rounding where every mean difference matches, if CI and P never do.
    let mut data_only: Option<(String, usize)> = None;
    for digits in ROUNDINGS {
        let data: Vec<Vec<f64>> = values.iter().map(|values| rounded(values, digits)).collect();
        let means: Vec<f64> = data.iter().map(|values| average(values)).collect();
        // The mean square within the groups, and with it the standard error of the range between two of them.
        let square = data.iter().zip(&sizes).map(|(values, size)| variance(values) * (size - 1.0)).sum::<f64>() / freedom;
        let error = |i: usize, j: usize| ((1.0 / sizes[i] + 1.0 / sizes[j]) * square / 2.0).sqrt();
        let (mut misses, mut model, mut worst): (Vec<(usize, String)>, usize, f64) = (vec![], 0, 0.0);
        for (line, a, b) in &pairs {
            let (i, j) = (index(a), index(b));
            let (reported, diff) = (line.diff.unwrap_or(0.0), means[i] - means[j]);
            let off = (diff - reported).abs();
            if off / scale > worst { worst = off / scale }
            if off > tol(reported) {
                misses.push((line.index, format!("{} 报告 {}，算得 {}", line.name, repr(reported), general(diff, 4))));
            } else if let Some((range, critical)) = &family {
                let reach = critical * error(i, j);
                if let Some(ci) = line.ci && ((diff - reach - ci.0).abs() > tol(ci.0) * 2.0 || (diff + reach - ci.1).abs() > tol(ci.1) * 2.0) {
                    model += 1;
                } else if let Some(p) = line.p && !p_close([range.sf(diff.abs() / error(i, j)); 2], p) {
                    model += 1;
                }
            }
        }
        let how = digits.map_or("原始数据".to_string(), |digits| format!("原始数据保留 {digits} 位小数后"));
        if misses.is_empty() && model == 0 {
            let what = if tukey { "均值差、95% CI 和校正 P" } else { "均值差" };
            out.checks.push(format!("{place} {test}：{} 行{what}可由{how}复现{relabel}。", pairs.len()));
            flag_relabel(&renamed, place, block, out);
            return;
        }
        if misses.is_empty() && data_only.is_none() { data_only = Some((how, model)) }
        if best.as_ref().is_none_or(|best| misses.len() < best.0 || (misses.len() == best.0 && worst < best.1)) { best = Some((misses.len(), worst, digits, misses)) }
    }
    if let Some((how, model)) = data_only {
        // The data agree; CI and P also depend on the model (one-way or two-way ANOVA, which family is corrected).
        out.checks.push(format!("{place} {test}：{} 行均值差可由{how}复现{relabel}；{model} 行的 CI/P 与单因素 Tukey 不同，多半是用了双因素 ANOVA 或不同的比较族，不作为数据线索。", pairs.len()));
        flag_relabel(&renamed, place, block, out);
        return;
    }
    let Some((count, worst, digits, misses)) = best else { return };
    let how = digits.map_or("原精度".to_string(), |digits| format!("保留 {digits} 位小数"));
    // Raw data of mixed precision leave this much rounding noise.
    if worst < 0.01 {
        out.checks.push(format!("{place} {test}：{} 行在舍入误差内可复现（按{how}算，最大偏差是 CI 半宽的 {:.1}%）。", pairs.len(), worst * 100.0));
        return;
    }
    let (score, head) = if worst < 0.05 {
        (35.0, format!("{test} 与本表原始数据有小幅出入（最接近的是按{how}算，{count}/{} 行不符，最大偏差是 CI 半宽的 {:.1}%），可能是个别数值在分析后被改动或录入不同", pairs.len(), worst * 100.0))
    } else {
        (60.0, format!("{test} 无法由本表原始数据复现（原精度和保留 3/2/1/0 位小数都试过，最接近的按{how}算仍有 {count}/{} 行不符，最大偏差是 CI 半宽的 {:.0}%）", pairs.len(), worst * 100.0))
    };
    let shown: Vec<&str> = misses.iter().take(3).map(|(_, text)| text.as_str()).collect();
    out.findings.push(finding(block, "stats_recompute", place, score, format!("{head}，例如：{}", shown.join("；")), &misses.iter().map(|(index, _)| *index).collect::<Vec<_>>()));
}

fn check_descriptive(block: &Block, raw: &Raw, place: &str, out: &mut Checked) {
    let header: Vec<String> = block.header.iter().map(|name| name.to_lowercase()).collect();
    let column = |names: &[&str]| header.iter().position(|name| names.contains(&name.as_str()));
    let (mean_i, sd_i, sem_i, n_i) = (column(&["mean"]), column(&SD_NAMES), column(&SEM_NAMES), column(&["n", "count", "number of values"]));
    // Statistics standing beside their own replicates are checked row by row.
    let beside = !block.replicates.is_empty();
    // The sheet row of the block's first data row.
    let first = row_of(&block.at) + 1;
    // What is off: how much it weighs, in words, and the row.
    let (mut problems, mut matched): (Vec<(f64, String, usize)>, usize) = (vec![], 0);
    for (k, row) in block.rows.iter().enumerate() {
        let own: Vec<f64>;
        let values: &[f64] = if beside {
            own = numbers(block.replicates.get(k).map_or(&[][..], |cells| cells.as_slice()).iter().map(|cell| cell.as_str()));
            if own.len() < 2 { continue }
            &own
        } else {
            let Some(group) = raw.get(&key(get(row, Some(0)))) else { continue };
            &group.values
        };
        matched += 1;
        let name = if get(row, Some(0)).is_empty() { format!("第 {} 行", first + k) } else { get(row, Some(0)).to_string() };
        let n = values.len();
        let mean = average(values);
        let sd = if n > 1 { variance(values).sqrt() } else { 0.0 };
        if let Some(reported) = number(get(row, n_i)) && reported as i64 != n as i64 {
            problems.push((50.0, format!("{name}：N 报告 {}，原始数据有 {n} 个值", reported as i64), k));
        }
        for (index, value, label) in [(mean_i, mean, "Mean"), (sd_i, sd, "SD"), (sem_i, if n > 0 { sd / (n as f64).sqrt() } else { 0.0 }, "SEM")] {
            let text = get(row, index);
            let Some(reported) = number(text) else { continue };
            if !agrees(text, value) {
                let size = (reported - value).abs() / value.abs().max(1e-9);
                problems.push((if size > 0.01 { 60.0 } else { 35.0 }, format!("{name}：{label} 报告 {text}，原始数据算得 {}", general(value, 6)), k));
            }
        }
    }
    let wrong: BTreeSet<usize> = problems.iter().map(|(_, _, k)| *k).collect();
    if beside && matched == 0 {
        out.checks.push(format!("{place} 描述统计：同一行里没有两个以上的重复值，未核对。"));
    } else if beside && 2 * wrong.len() > matched {
        // Most rows off: these columns are not what the Mean and SD were computed from (another group's
        // replicates, a design column among them, a population SD). Nothing to hold against the data.
        out.checks.push(format!("{place} 描述统计：{}/{matched} 行的 Mean/SD 不是由同行左侧的数值列算出，无法确定它汇总的是哪些列，未核对。", wrong.len()));
    } else if !beside && raw.none() {
        out.checks.push(format!("{place} 描述统计：这张表没有原始数据，未核对。"));
    } else if matched == 0 {
        out.checks.push(format!("{place} 描述统计：组名对不上本表原始数据，未核对。"));
    } else if problems.is_empty() {
        out.checks.push(format!("{place} 描述统计：{matched} {}一致。", if beside { "行的 Mean/SD/N 与同行的重复值" } else { "组的 Mean/SD/N 与原始数据" }));
    } else {
        let score = problems.iter().map(|(score, _, _)| *score).fold(0.0, f64::max);
        let shown: Vec<&str> = problems.iter().take(4).map(|(_, text, _)| text.as_str()).collect();
        let detail = format!("描述统计与{}不符 {} 处：{}", if beside { "同行的重复值" } else { "本表原始数据" }, problems.len(), shown.join("；"));
        out.findings.push(finding(block, "stats_recompute", place, score, detail, &wrong.into_iter().collect::<Vec<_>>()));
    }
}

/// A printed statistic against the value the data give, to the digits it is printed with.
fn agrees(text: &str, value: f64) -> bool {
    let tolerance = if text.contains('.') { (0.6 * 10f64.powi(-(places(text) as i32))).max(1e-6 * value.abs()) } else { 0.51 };
    number(text).is_some_and(|reported| (reported - value).abs() <= tolerance)
}

/// Comparison labels to raw group keys: the same name, then the one group whose name starts with it ("…sm" for
/// "…sm1021"), then the one closest name. A closest name means the labels differ from the data: those pairs are
/// given back too.
fn resolve_names<'a>(names: &BTreeSet<&'a str>, raw: &Raw<'a>) -> (HashMap<&'a str, &'a str>, Vec<(&'a str, &'a str)>) {
    let (mut mapping, mut renamed): (HashMap<&str, &str>, Vec<(&str, &str)>) = (HashMap::new(), vec![]);
    for name in names.iter().copied() {
        if let Some(group) = raw.get(name) {
            mapping.insert(name, group.key.as_str());
            continue;
        }
        let longer: Vec<&Group> = raw.groups.entries.iter().filter(|group| group.key.starts_with(name)).collect();
        if let [only] = longer[..] {
            mapping.insert(name, only.key.as_str());
            continue;
        }
        // Compared with each key and with the key cut to the label's length, so an abbreviated condition
        // ("…1wt sm" for "…2wt sm1021") still lands on the cell, not the pooled row.
        let letters: Vec<char> = name.chars().collect();
        let mut ranked: Vec<(f64, &str)> = raw.groups.entries.iter().map(|group| {
            let other: Vec<char> = group.key.chars().collect();
            (ratio(&letters, &other).max(ratio(&letters, &other[..letters.len().min(other.len())])), group.key.as_str())
        }).collect();
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(a.1)));
        if let Some(nearest) = ranked.first() && nearest.0 >= 0.85 && (ranked.len() == 1 || nearest.0 - ranked[1].0 > 0.02) {
            mapping.insert(name, nearest.1);
            renamed.push((name, nearest.1));
        }
    }
    // Two labels on one group: no mapping to trust.
    if mapping.values().collect::<HashSet<_>>().len() < mapping.len() { return (HashMap::new(), vec![]) }
    (mapping, renamed)
}

fn flag_relabel(renamed: &[(&str, &str)], place: &str, block: &Block, out: &mut Checked) {
    if renamed.is_empty() { return }
    let shown: Vec<String> = renamed.iter().take(3).map(|(a, b)| format!("{a} → {b}")).collect();
    let detail = format!("{} 的组名和本表原始数据的组名对不上（{}），按最接近的组名对应后数值可以复现。多半是统计模板里的标签没改，数值本身属于这组数据；仍建议请作者更正标签。", block.test, shown.join("；"));
    out.findings.push(finding(block, "stats_labels", place, 25.0, detail, &[]));
}

fn check_ttest(block: &Block, raw: &Raw, place: &str, out: &mut Checked) {
    // The keys in lowercase; one written twice keeps its place and its last value.
    let mut items: Vec<(String, &str)> = vec![];
    for (name, value) in &block.items {
        let name = name.to_lowercase();
        match items.iter_mut().find(|(known, _)| *known == name) {
            Some(item) => item.1 = value,
            None => items.push((name, value)),
        }
    }
    let p = p_range(item(&items, |name| name.starts_with("p value") && !name.contains("summary")));
    let summary = item(&items, |name| name.contains("summary"));
    let sig = item(&items, |name| name.starts_with("significant")).to_lowercase();
    let mut problems = p_consistency(&block.test, p, summary, &sig);
    // Also "Welch-corrected t, df", whose df is fractional: 728.8.
    let t_df = item(&items, |name| name.contains("t, df") || name.contains("t,df"));
    let read: Option<(f64, f64)> = T_DF.captures(t_df).and_then(|found| Some((number(&found[1])?, number(&found[2])?)));
    let one_tailed = item(&items, |name| name.contains("tailed")).to_lowercase().contains("one");
    if let (Some((t, df)), Some(p)) = (read, p) {
        let tails = if one_tailed { 1.0 } else { 2.0 };
        let implied = [tails * t_sf(t.abs() + tol(t), df), tails * t_sf(t.abs() - tol(t), df)];
        if !p_close(implied, p) { problems.push(format!("t={}, df={} 对应 P≈{}，与报告的 P 不符", repr(t), general(df, 6), general((implied[0] + implied[1]) / 2.0, 3))) }
    }
    if let Some((t, df)) = read { problems.extend(difference_problems(&items, t.abs(), df)) }
    if !problems.is_empty() {
        out.findings.push(finding(block, "stats_internal", place, 30.0, format!("{} 自相矛盾：{}", block.test, problems[..problems.len().min(3)].join("；")), &[]));
    }
    let note = if raw.none() { "没有原始数据，未复算 t".to_string() } else { ttest_source(&block.test, read.map(|(t, df)| (t.abs(), df)), raw) };
    out.checks.push(format!("{place} {}：表内一致性{}；{note}。", block.test, if problems.is_empty() { "通过" } else { "有问题" }));
}

/// The value of the first key that fits, "" when none does.
fn item<'a>(items: &[(String, &'a str)], fits: impl Fn(&str) -> bool) -> &'a str {
    items.iter().find(|(name, _)| fits(name)).map_or("", |(_, value)| *value)
}

/// Prism's "How big is the difference?" against the test above it, needing no raw data: the means' difference,
/// t = difference / SEM, the CI = difference ± t(0.975, df) × SEM, R² = t² / (t² + df). Every number is printed to
/// four significant digits, so each comparison allows for that rounding.
fn difference_problems(items: &[(String, &str)], t: f64, df: f64) -> Vec<String> {
    let spread = SPREAD.captures(item(items, |name| name.starts_with("difference between means"))).and_then(|found| Some((number(&found[1])?, number(&found[2])?)));
    let Some((diff, sem)) = spread else { return vec![] };
    let mut problems = vec![];
    let means: Vec<Option<f64>> = items.iter().filter(|(name, _)| name.starts_with("mean of ")).map(|(_, value)| number(value)).collect();
    if let [Some(a), Some(b)] = means[..] && (b - a - diff).abs() > tol(a) + tol(b) + tol(diff) {
        problems.push(format!("两组均值 {} 与 {} 相差 {}，报告的均值差是 {}", general(a, 6), general(b, 6), general(b - a, 4), general(diff, 6)));
    }
    if sem > tol(sem) {
        let (low, high) = ((diff.abs() - tol(diff)) / (sem + tol(sem)), (diff.abs() + tol(diff)) / (sem - tol(sem)));
        let fitting = low - tol(t) <= t && t <= high + tol(t);
        if !fitting { problems.push(format!("均值差 {} ÷ SEM {} = {}，报告的 t 是 {}", general(diff, 6), general(sem, 6), general(diff.abs() / sem, 4), general(t, 6))) }
    }
    if let Some(ci) = interval(item(items, |name| name.starts_with("95% confidence"))) && df > 0.0 {
        let critical = cells::t_ppf(0.975, df);
        let slack = tol(diff) + critical * tol(sem);
        let expected = (diff - critical * sem, diff + critical * sem);
        if [(ci.0, expected.0), (ci.1, expected.1)].iter().any(|(got, want)| (got - want).abs() > slack + tol(*got)) {
            problems.push(format!("95% CI 应为均值差 ± t×SEM = {} 到 {}，报告的是 {} 到 {}", general(expected.0, 4), general(expected.1, 4), general(ci.0, 6), general(ci.1, 6)));
        }
    }
    if let Some(r2) = number(item(items, |name| name.starts_with("r squared"))) && df > 0.0 {
        let implied = t * t / (t * t + df);
        // How far rounding t moves R².
        let slack = 2.0 * t * df / (t * t + df).powi(2) * tol(t) + tol(r2);
        if (r2 - implied).abs() > slack { problems.push(format!("t={}, df={} 给出 R²={}，报告的是 {}", general(t, 6), general(df, 6), general(implied, 4), general(r2, 6))) }
    }
    problems
}

/// Which two raw groups the reported t comes from, as the check line says it.
///
/// Only pairs whose sizes give the reported degrees of freedom are tried, and no more than `TTEST_PAIRS` of them:
/// a sheet of a thousand labelled rows is half a million pairs, and among so many some pair reproduces any t by
/// chance. For the same reason a t that several pairs reproduce names none of them.
fn ttest_source(test: &str, target: Option<(f64, f64)>, raw: &Raw) -> String {
    let nothing = "没有在本表原始列里找到能复现 t 值的两列".to_string();
    let Some((target, df)) = target else { return nothing };
    let lowered = test.to_lowercase();
    let (paired, welch) = (lowered.contains("paired") && !lowered.contains("unpaired"), lowered.contains("welch"));
    let groups: Vec<&Group> = raw.groups.entries.iter().filter(|group| group.values.len() >= 2).collect();
    let fits = |x: usize, y: usize| {
        let (x, y) = (x as f64, y as f64);
        if paired { x == y && (x - 1.0 - df).abs() < 0.5 } else if welch { x.min(y) - 1.5 < df && df < x + y - 1.5 } else { (x + y - 2.0 - df).abs() < 0.5 }
    };
    // Whether two groups fit is a matter of their sizes alone, so the pairs are counted by size before any is made.
    let mut sized: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (place, group) in groups.iter().enumerate() { sized.entry(group.values.len()).or_default().push(place) }
    let sized: Vec<(usize, Vec<usize>)> = sized.into_iter().collect();
    let fitting: Vec<(usize, usize)> = (0..sized.len()).flat_map(|a| (a..sized.len()).map(move |b| (a, b))).filter(|(a, b)| fits(sized[*a].0, sized[*b].0)).collect();
    let count: usize = fitting.iter().map(|(a, b)| if a == b { sized[*a].1.len() * (sized[*a].1.len() - 1) / 2 } else { sized[*a].1.len() * sized[*b].1.len() }).sum();
    if count > TTEST_PAIRS { return format!("自由度对得上的原始组有 {count} 对，太多，没有逐对寻找能复现 t 值的两列") }
    let mut pairs: Vec<(usize, usize)> = vec![];
    for (a, b) in fitting {
        for (n, i) in sized[a].1.iter().enumerate() {
            for j in if a == b { &sized[b].1[n + 1..] } else { &sized[b].1[..] } { pairs.push((*i.min(j), *i.max(j))) }
        }
    }
    pairs.sort_unstable();
    let mut found: Vec<String> = vec![];
    for (a, b) in pairs {
        for digits in ROUNDINGS {
            let (x, y) = (rounded(&groups[a].values, digits), rounded(&groups[b].values, digits));
            let t = if paired { t_paired(&x, &y) } else if welch { t_welch(&x, &y) } else { t_pooled(&x, &y) };
            // Welch's own degrees of freedom have to be the reported ones too.
            if welch {
                let (va, vb) = (variance(&x) / x.len() as f64, variance(&y) / y.len() as f64);
                let own = (va + vb).powi(2) / (va * va / (x.len() as f64 - 1.0) + vb * vb / (y.len() as f64 - 1.0));
                let near = (own - df).abs() <= tol(df) * 2.0;
                if !near { continue }
            }
            if t.is_finite() && (t.abs() - target).abs() <= tol(target) * 2.0 {
                found.push(format!("{} 与 {}{}", groups[a].label, groups[b].label, digits.map_or(String::new(), |digits| format!("（保留 {digits} 位小数）"))));
                break;
            }
        }
    }
    match &found[..] {
        [] => nothing,
        [only] => format!("对应原始列 {only}"),
        [first, second, ..] => format!("有 {} 对原始组都能复现这个 t 值（例如 {first}；{second}），无法确定对应哪两列", found.len()),
    }
}

// ---- P values and stars

fn p_consistency(name: &str, p: Option<(f64, f64)>, summary: &str, sig: &str) -> Vec<String> {
    let mut problems = vec![];
    let Some(p) = p else { return problems };
    let ns = summary.to_lowercase() == "ns";
    if ns || (!summary.is_empty() && summary.chars().all(|star| star == '*')) {
        let stars = if ns { 0 } else { summary.chars().count() };
        let allowed = [stars_classic(p.0), stars_classic(p.1), stars_gp(p.0), stars_gp(p.1)];
        if stars < allowed.into_iter().min().unwrap_or(0) || stars > allowed.into_iter().max().unwrap_or(4) { problems.push(format!("{name}：P {} 对应不上 {summary}", show(p))) }
    }
    if matches!(sig, "yes" | "no") && (sig == "yes") != (p.0 < 0.05) && (sig == "yes") != (p.1 < 0.05) {
        problems.push(format!("{name}：P {} 却标为 Significant={sig}", show(p)));
    }
    problems
}

fn stars_classic(p: f64) -> usize {
    if p <= 0.0001 { 4 } else if p <= 0.001 { 3 } else if p <= 0.01 { 2 } else if p <= 0.05 { 1 } else { 0 }
}

/// Prism's default "GP" style: 0.1234 ns, 0.0332 *, 0.0021 **, 0.0002 ***, <0.0001 ****.
fn stars_gp(p: f64) -> usize {
    if p < 0.0001 { 4 } else if p <= 0.0002 { 3 } else if p <= 0.0021 { 2 } else if p <= 0.0332 { 1 } else { 0 }
}

/// The P values a printed one may stand for: "<0.0001" is anything under it, "0.0312" anything that rounds to it.
fn p_range(text: &str) -> Option<(f64, f64)> {
    let text = text.trim().replace(' ', "");
    if let Some(rest) = text.strip_prefix('<') { return number(rest).map(|value| (0.0, value)) }
    if let Some(rest) = text.strip_prefix('>') { return number(rest).map(|value| (value, 1.0)) }
    let value = number(&text)?;
    let mut half = if text.contains('.') { 0.5 * 10f64.powi(-(places(&text) as i32)) } else { 0.0 };
    // 1.2e-5: the last printed digit is the mantissa's, five places further down.
    let lower = text.to_lowercase();
    if let Some((mantissa, exponent)) = lower.split_once('e') && let Ok(power) = exponent.parse::<i32>() { half = 0.5 * 10f64.powi(power - places(mantissa) as i32) }
    Some(((value - half).max(0.0), (value + half).min(1.0)))
}

/// Whether the P values worked out (the least and the most) meet the range a printed one stands for.
fn p_close(values: [f64; 2], reported: (f64, f64)) -> bool {
    // Not `f64::min`: a value that is no number has to fail the comparison, not drop out of it.
    let (low, high) = (if values[1] < values[0] { values[1] } else { values[0] }, if values[1] > values[0] { values[1] } else { values[0] });
    let slack = if 0.02 * high > 2e-4 { 0.02 * high } else { 2e-4 };
    low <= reported.1 + slack && high >= reported.0 - slack
}

fn show(p: (f64, f64)) -> String {
    if p.0 == 0.0 { format!("<{}", repr(p.1)) } else if p.1 == 1.0 { format!(">{}", repr(p.0)) } else { general((p.0 + p.1) / 2.0, 4) }
}

// ---- small readers

fn get(row: &[String], index: Option<usize>) -> &str {
    index.and_then(|index| row.get(index)).map_or("", |cell| cell.as_str())
}

/// "1.2 to 3.8" as its two ends.
fn interval(text: &str) -> Option<(f64, f64)> {
    let found = INTERVAL.captures(text)?;
    Some((number(&found[1])?, number(&found[2])?))
}

fn numbers<'a>(values: impl Iterator<Item = &'a str>) -> Vec<f64> {
    values.filter_map(number).collect()
}

/// One unit in the 4th significant digit: Prism prints four.
fn tol(value: f64) -> f64 {
    let value = value.abs();
    if value > 0.0 { 10f64.powf(value.log10().floor() - 3.0) } else { 1e-4 }
}

/// A number as the messages write a value read off the sheet: its shortest digits, with a point always
/// (`3.0`), and a power of ten below 0.0001 and from 1e16 (`1e-05`).
fn repr(value: f64) -> String {
    if !value.is_finite() { return if value.is_nan() { "nan".to_string() } else if value > 0.0 { "inf".to_string() } else { "-inf".to_string() } }
    let written = format!("{value:e}");
    let (mantissa, power) = written.split_once('e').unwrap_or((&written, "0"));
    let power: i32 = power.parse().unwrap_or(0);
    if (-4..16).contains(&power) {
        let fixed = format!("{value}");
        if fixed.contains('.') { fixed } else { format!("{fixed}.0") }
    } else {
        format!("{mantissa}e{}{:02}", if power < 0 { '-' } else { '+' }, power.abs())
    }
}

/// A number to `digits` significant digits as C's `%g` writes it: zeros at the end dropped, a power of ten below
/// 0.0001 and from 10^digits.
fn general(value: f64, digits: usize) -> String {
    if !value.is_finite() { return repr(value) }
    let digits = digits.max(1);
    let written = format!("{value:.*e}", digits - 1);
    let (mantissa, power) = written.split_once('e').unwrap_or((&written, "0"));
    let power: i32 = power.parse().unwrap_or(0);
    let trimmed = |text: &str| if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.').to_string() } else { text.to_string() };
    if power < -4 || power >= digits as i32 {
        format!("{}e{}{:02}", trimmed(mantissa), if power < 0 { '-' } else { '+' }, power.abs())
    } else {
        trimmed(&format!("{value:.*}", (digits as i32 - 1 - power) as usize))
    }
}

// ---- the arithmetic

fn average(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / values.len() as f64
}

/// The variance of a sample (n − 1 under the sum).
fn variance(values: &[f64]) -> f64 {
    let mean = average(values);
    values.iter().map(|value| (value - mean).powi(2)).sum::<f64>() / (values.len() as f64 - 1.0)
}

/// The values kept to `digits` decimals, a half going to the even digit; `None` leaves them as they are.
fn rounded(values: &[f64], digits: Option<i32>) -> Vec<f64> {
    let Some(digits) = digits else { return values.to_vec() };
    let by = 10f64.powi(digits);
    values.iter().map(|value| (value * by).round_ties_even() / by).collect()
}

/// Student's t of two samples taken to have one variance.
fn t_pooled(x: &[f64], y: &[f64]) -> f64 {
    let (n, m) = (x.len() as f64, y.len() as f64);
    let pooled = ((n - 1.0) * variance(x) + (m - 1.0) * variance(y)) / (n + m - 2.0);
    (average(x) - average(y)) / (pooled * (1.0 / n + 1.0 / m)).sqrt()
}

/// Welch's t of two samples, each with a variance of its own.
fn t_welch(x: &[f64], y: &[f64]) -> f64 {
    (average(x) - average(y)) / (variance(x) / x.len() as f64 + variance(y) / y.len() as f64).sqrt()
}

/// The t of the differences between two samples paired value by value.
fn t_paired(x: &[f64], y: &[f64]) -> f64 {
    let apart: Vec<f64> = x.iter().zip(y).map(|(a, b)| a - b).collect();
    average(&apart) / (variance(&apart) / apart.len() as f64).sqrt()
}

/// The chance that Student's t is past `t`; no number where there are no degrees of freedom to speak of.
fn t_sf(t: f64, df: f64) -> f64 {
    if df > 0.0 { cells::t_sf(t, df) } else { f64::NAN }
}

/// The normal distribution from −9 to 9 in steps of 1/64: at each, the chance of a value under it and the
/// density there.
static NORMAL: LazyLock<Vec<(f64, f64)>> = LazyLock::new(|| (0..=1152).map(|i| {
    let x = -9.0 + i as f64 / 64.0;
    let tail = 0.5 * cells::gamma_q(0.5, x * x / 2.0);
    (if x < 0.0 { tail } else { 1.0 - tail }, (-x * x / 2.0).exp() / (2.0 * std::f64::consts::PI).sqrt())
}).collect());

/// The chance that a standard normal value is under `x`, read between the steps of `NORMAL` by the cubic that
/// has the right value and slope at both ends (good to 1e-10).
fn normal(x: f64) -> f64 {
    if x.is_nan() { return f64::NAN }
    if x <= -9.0 { return 0.0 }
    if x >= 9.0 { return 1.0 }
    let place = (x + 9.0) * 64.0;
    let i = (place.floor() as usize).min(1151);
    let t = place - i as f64;
    let ((y0, d0), (y1, d1)) = (NORMAL[i], NORMAL[i + 1]);
    let (t2, t3) = (t * t, t * t * t);
    (2.0 * t3 - 3.0 * t2 + 1.0) * y0 + (t3 - 2.0 * t2 + t) * d0 / 64.0 + (3.0 * t2 - 2.0 * t3) * y1 + (t3 - t2) * d1 / 64.0
}

/// The chance that `k` standard normal values lie within `width` of each other: any of the k is the highest, at z
/// with density φ(z), and the other k − 1 each lie in the `width` under it with chance Φ(z) − Φ(z − width); that
/// is k φ(z) (Φ(z) − Φ(z − width))^(k − 1), summed over z. The sum is the trapezoid rule in steps of 1/8, which
/// for a curve this smooth is exact to 1e-9.
fn huddled(width: f64, k: usize) -> f64 {
    if width <= 0.0 { return 0.0 }
    let sum: f64 = (0..=136).map(|j| {
        let (under, density) = NORMAL[32 + 8 * j];
        density * (under - normal(-8.5 + j as f64 / 8.0 - width)).max(0.0).powi(k as i32 - 1)
    }).sum();
    (k as f64 * sum / 8.0).min(1.0)
}

/// The studentized range of `k` groups on `df` degrees of freedom: the range of k standard normal means over an
/// estimate s of their standard deviation made apart from them, df s² being a chi-square of df. What Tukey's
/// test reads its P values and its confidence intervals from.
///
/// Its distribution is the chance that the normals lie within q s of each other (`huddled`), averaged over s.
/// The density of s is s^(df − 1) e^(−df s² / 2) up to a constant; with s = e^u that is e^(df (u − e^2u / 2)) du,
/// a curve that falls away on both sides, so equal steps in u sum it to 1e-9 (the trapezoid rule again). The
/// places and their weights are kept: they are the same for every q.
struct StudentRange {
    k: usize,
    /// s and its weight, the weights summing to 1.
    nodes: Vec<(f64, f64)>,
}

impl StudentRange {
    fn new(k: usize, df: f64) -> StudentRange {
        let mut nodes: Vec<(f64, f64)> = vec![];
        // Under one degree of freedom there is no estimate to speak of: every chance asked is no number.
        let sound = df >= 1.0 && df.is_finite() && k >= 2;
        if !sound { return StudentRange { k, nodes } }
        let step = (0.5 / (2.0 * df).sqrt()).min(0.125);
        // The density against its peak, which is at u = 0.
        let weight = |u: f64| (df * (u - ((2.0 * u).exp() - 1.0) / 2.0)).exp();
        for side in [1.0, -1.0] {
            for j in (if side > 0.0 { 0 } else { 1 }).. {
                let u = side * j as f64 * step;
                if weight(u) < 1e-17 { break }
                nodes.push((u.exp(), weight(u)));
            }
        }
        let total: f64 = nodes.iter().map(|(_, weight)| weight).sum();
        for node in &mut nodes { node.1 /= total }
        StudentRange { k, nodes }
    }

    /// The chance of a range of `q` or less.
    fn cdf(&self, q: f64) -> f64 {
        if q.is_nan() || self.nodes.is_empty() { return f64::NAN }
        if q <= 0.0 { return 0.0 }
        if q == f64::INFINITY { return 1.0 }
        self.nodes.iter().map(|(s, weight)| weight * huddled(q * s, self.k)).sum::<f64>().min(1.0)
    }

    /// The chance of a range past `q`; no number stays no number.
    fn sf(&self, q: f64) -> f64 {
        let under = self.cdf(q);
        if under.is_nan() { under } else { (1.0 - under).max(0.0) }
    }

    /// The range that `p` of the distribution lies under (by halving).
    fn ppf(&self, p: f64) -> f64 {
        if self.nodes.is_empty() { return f64::NAN }
        let (mut low, mut high) = (0.0, 8.0);
        while self.cdf(high) < p && high < 1e6 { high *= 2.0 }
        for _ in 0..48 {
            let middle = 0.5 * (low + high);
            if self.cdf(middle) < p { low = middle } else { high = middle }
        }
        0.5 * (low + high)
    }
}

/// How alike two names are, 0 to 1: twice the letters they share over the letters of both (Ratcliff and
/// Obershelp). The shared letters are those of the longest stretch the two have in common, and then of the
/// longest in what is left on its left and on its right, and so on.
fn ratio(a: &[char], b: &[char]) -> f64 {
    if a.is_empty() && b.is_empty() { return 1.0 }
    // Where each letter stands in b. In a long name a letter met more than once in a hundred starts no stretch.
    let mut places: HashMap<char, Vec<usize>> = HashMap::new();
    for (j, letter) in b.iter().enumerate() { places.entry(*letter).or_default().push(j) }
    if b.len() >= 200 { places.retain(|_, at| at.len() <= b.len() / 100 + 1) }
    let (mut shared, mut left) = (0, vec![(0, a.len(), 0, b.len())]);
    while let Some((a0, a1, b0, b1)) = left.pop() {
        let (i, j, size) = longest(a, b, &places, (a0, a1, b0, b1));
        if size == 0 { continue }
        shared += size;
        if a0 < i && b0 < j { left.push((a0, i, b0, j)) }
        if i + size < a1 && j + size < b1 { left.push((i + size, a1, j + size, b1)) }
    }
    2.0 * shared as f64 / (a.len() + b.len()) as f64
}

/// The longest stretch a[a0..a1] and b[b0..b1] have in common: where it starts in each, and its length. Of two
/// as long, the one that starts first in a, then first in b.
fn longest(a: &[char], b: &[char], places: &HashMap<char, Vec<usize>>, (a0, a1, b0, b1): (usize, usize, usize, usize)) -> (usize, usize, usize) {
    let (mut at_a, mut at_b, mut size) = (a0, b0, 0);
    // For each place j of b, the length of the stretch that ends at a's letter before this one and at b[j − 1].
    let (mut before, mut now) = (vec![0usize; b.len() + 1], vec![0usize; b.len() + 1]);
    for (i, letter) in a.iter().enumerate().take(a1).skip(a0) {
        for j in places.get(letter).map_or(&[][..], |at| at.as_slice()).iter().copied().filter(|j| (b0..b1).contains(j)) {
            let k = before[j] + 1;
            now[j + 1] = k;
            if k > size { (at_a, at_b, size) = (i + 1 - k, j + 1 - k, k) }
        }
        std::mem::swap(&mut before, &mut now);
        now.fill(0);
    }
    // A letter that starts no stretch still lengthens one.
    while at_a > a0 && at_b > b0 && a[at_a - 1] == b[at_b - 1] { (at_a, at_b, size) = (at_a - 1, at_b - 1, size + 1) }
    while at_a + size < a1 && at_b + size < b1 && a[at_a + size] == b[at_b + size] { size += 1 }
    (at_a, at_b, size)
}

#[cfg(test)]
mod tests {
    use super::super::sheet::{Table, tables_of, tests::grid};
    use super::*;

    // The sheets of the reference's tests, their random numbers written out; the Tukey tables under them were worked
    // out apart from this file (numpy, the range integrated with the system's own erfc) and printed as Prism prints.
    const TUKEY: &[&[&str]] = &[
        &["", "WT", "mut", "comp"],
        &["1", "11.69053", "6.99911", "10.0053"],
        &["2", "9.53406", "5.24528", "9.23864"],
        &["3", "10.03282", "8.01766", "9.25725"],
        &["4", "10.40752", "7.6005", "8.04676"],
        &["5", "9.21108", "6.37457", "10.05458"],
        &["6", "10.00207", "6.82845", "9.62388"],
        &[],
        &["", "Tukey's multiple comparisons test", "Mean Diff.", "95.00% CI of diff.", "Significant?", "Summary", "Adjusted P Value"],
        &["", "WT vs. mut", "3.3", "2.004 to 4.596", "Yes", "****", "<0.0001"],
        &["", "WT vs. comp", "0.7733", "-0.5222 to 2.069", "No", "ns", "0.2967"],
        &["", "mut vs. comp", "-2.527", "-3.822 to -1.231", "Yes", "***", "0.0004"],
    ];
    const STACKED: &[&[&str]] = &[
        &["GeneA", "WT", "mut", "comp"],
        &["1", "11.69053", "6.99911", "10.0053"],
        &["2", "9.53406", "5.24528", "9.23864"],
        &["3", "10.03282", "8.01766", "9.25725"],
        &["4", "10.40752", "7.6005", "8.04676"],
        &["5", "9.21108", "6.37457", "10.05458"],
        &["6", "10.00207", "6.82845", "9.62388"],
        &[],
        &[],
        &["GeneB", "WT", "mut", "comp"],
        &["1", "12.69053", "7.99911", "11.0053"],
        &["2", "10.53406", "6.24528", "10.23864"],
        &["3", "11.03282", "9.01766", "10.25725"],
        &["4", "11.40752", "8.6005", "9.04676"],
        &["5", "10.21108", "7.37457", "11.05458"],
        &["6", "11.00207", "7.82845", "10.62388"],
        &[],
        &["GeneA", "Tukey's multiple comparisons test", "Mean Diff.", "95.00% CI of diff.", "Significant?", "Summary", "Adjusted P Value"],
        &["", "WT vs. mut", "3.3", "2.004 to 4.596", "Yes", "****", "<0.0001"],
        &["", "WT vs. comp", "0.7733", "-0.5222 to 2.069", "No", "ns", "0.2967"],
        &["", "mut vs. comp", "-2.527", "-3.822 to -1.231", "Yes", "***", "0.0004"],
        &["GeneB", "Tukey's multiple comparisons test", "Mean Diff.", "95.00% CI of diff.", "Significant?", "Summary", "Adjusted P Value"],
        &["", "WT vs. mut", "3.3", "2.004 to 4.596", "Yes", "****", "<0.0001"],
        &["", "WT vs. comp", "0.7733", "-0.5222 to 2.069", "No", "ns", "0.2967"],
        &["", "mut vs. comp", "-2.527", "-3.822 to -1.231", "Yes", "***", "0.0004"],
    ];
    const DRIFTED: &[&[&str]] = &[
        &["", "KO/EV", "KO/GENE2WT"],
        &["1", "1.1789", "1.9723"],
        &["2", "1.0437", "1.9645"],
        &["3", "1.0096", "1.9917"],
        &["4", "0.8137", "1.9373"],
        &[],
        &["", "Tukey's multiple comparisons test", "Mean Diff.", "95.00% CI of diff.", "Significant?", "Summary", "Adjusted P Value"],
        &["", "KO/EV vs. KO/GENE1WT", "-0.955", "-1.141 to -0.7685", "Yes", "****", "<0.0001"],
    ];
    const COPIED: &[&[&str]] = &[
        &["Sample", "rep1", "rep2", "rep3", "Mean", "SD"],
        &["s0", "30.473", "48.019", "15.766", "31.4193", "16.1473"],
        &["s1", "47.946", "22.473", "26.933", "32.4507", "13.6034"],
        &["s2", "43.108", "26.368", "31.984", "33.82", "8.5197"],
        &["s3", "11.102", "40.141", "31.526", "27.5897", "14.9143"],
        &["s4", "11.102", "40.141", "31.526", "28.9513", "10.9124"],
        &["s5", "28.14", "15.362", "26.125", "23.209", "6.87"],
        &["s6", "18.138", "20.493", "40.015", "26.2153", "12.0087"],
        &["s7", "21.216", "29.408", "49.229", "33.2843", "14.4032"],
        &["s8", "48.466", "38.992", "31.649", "39.7023", "8.431"],
        &["s9", "21.076", "16.426", "48.797", "28.7663", "17.5022"],
        &["s10", "30.643", "14.635", "34.94", "26.7393", "10.7006"],
        &["s11", "41.067", "34.52", "46.692", "40.7597", "6.0918"],
    ];
    const BESIDE: &[&[&str]] = &[
        &["Sample", "rep1", "rep2", "rep3", "Mean", "SD"],
        &["s0", "20.464", "21.94", "42.569", "28.3243", "12.3583"],
        &["s1", "13.677", "34.004", "39.142", "28.941", "13.4663"],
        &["s2", "17.516", "12.206", "20.999", "16.907", "4.428"],
        &["s3", "36.297", "32.491", "16.002", "28.2633", "10.7878"],
        &["s4", "27.305", "36.772", "26.911", "30.3293", "5.583"],
        &["s5", "35.327", "48.697", "37.323", "40.449", "7.2124"],
        &["s6", "25.665", "17.49", "23.838", "22.331", "4.2908"],
        &["s7", "30.443", "45.648", "41.023", "39.038", "7.7944"],
        &["s8", "22.726", "46.969", "28.836", "32.8437", "12.6086"],
        &["s9", "37.75", "14.288", "14.182", "22.0733", "13.5765"],
        &["s10", "18.076", "45.378", "37.192", "33.5487", "14.0109"],
        &["s11", "43.969", "35.777", "26.262", "35.336", "8.8617"],
    ];
    const OTHERS: &[&[&str]] = &[
        &["Sample", "dose", "weight", "Mean", "SD"],
        &["s0", "0", "1.69", "2.894", "0.801"],
        &["s1", "5", "5.66", "1.753", "0.433"],
        &["s2", "10", "4.83", "2.278", "0.735"],
        &["s3", "15", "1.91", "4.13", "0.517"],
        &["s4", "20", "4.45", "5.694", "0.738"],
        &["s5", "25", "8.65", "3.274", "0.649"],
        &["s6", "30", "6.57", "3.342", "0.001"],
        &["s7", "35", "8.79", "3.387", "0.314"],
    ];
    const BEFORE: &[&[&str]] = &[
        &["Gene", "Mean", "SD", "r1", "r2", "r3"],
        &["g0", "31.4193", "16.1473", "30.473", "48.019", "15.766"],
        &["g1", "32.4507", "13.6034", "47.946", "22.473", "26.933"],
        &["g2", "33.82", "8.5197", "43.108", "26.368", "31.984"],
        &["g3", "27.5897", "14.9143", "11.102", "40.141", "31.526"],
        &["g4", "28.9513", "10.9124", "23.189", "41.537", "22.128"],
        &["g5", "23.209", "6.87", "28.14", "15.362", "26.125"],
        &["g6", "26.2153", "12.0087", "18.138", "20.493", "40.015"],
        &["g7", "33.2843", "14.4032", "21.216", "29.408", "49.229"],
    ];
    const TWO: &[&[&str]] = &[
        &["Gene", "WT1", "WT2", "WT3", "Mean", "SD", "KO1", "KO2", "KO3", "Mean", "SD"],
        &["g0", "48.466", "38.992", "31.649", "39.7023", "8.431", "21.076", "16.426", "48.797", "28.7663", "17.5022"],
        &["g1", "30.643", "14.635", "34.94", "26.7393", "10.7006", "41.067", "34.52", "46.692", "40.7597", "6.0918"],
        &["g2", "11.584", "31.144", "28.373", "23.7003", "10.5841", "12.494", "35.653", "44.105", "30.7507", "16.3658"],
        &["g3", "33.718", "20.404", "43.595", "32.5723", "11.6379", "30.38", "30.436", "40.121", "33.6457", "5.6079"],
        &["g4", "15.917", "42.785", "37.331", "32.011", "14.2021", "41.484", "17.665", "42.095", "33.748", "13.9316"],
        &["g5", "17.653", "13.262", "44.209", "25.0413", "16.7442", "44.451", "45.061", "28.876", "39.4627", "9.999"],
        &["g6", "20.962", "10.284", "35.829", "22.3583", "12.8296", "38.796", "43.423", "21.275", "34.498", "11.6828"],
        &["g7", "18.609", "35.573", "42.202", "32.128", "12.1679", "48.547", "16.021", "29.288", "31.2853", "16.3547"],
    ];
    const HEADED: &[&[&str]] = &[
        &["Gene", "Ctrl", "Treat", "t-test", "FDR"],
        &["g0", "8.5444", "5.0906", "0.97624", "0.08084"],
        &["g1", "5.8588", "4.0119", "0.8019", "0.17453"],
        &["g2", "7.9731", "5.3515", "0.90222", "0.47715"],
        &["g3", "4.444", "7.3116", "0.98415", "0.36973"],
        &["g4", "8.7515", "8.4322", "0.17769", "0.60885"],
        &["g5", "6.6389", "8.5424", "0.66566", "0.1334"],
        &["g6", "4.9829", "4.949", "0.50023", "0.95858"],
        &["g7", "3.7995", "2.7902", "0.52209", "0.64117"],
        &["g8", "8.5129", "5.6561", "0.26783", "0.92977"],
        &["g9", "4.9338", "6.4064", "0.47604", "0.21698"],
        &["g10", "6.5404", "7.165", "0.19079", "0.45992"],
        &["g11", "3.8945", "2.3658", "0.22135", "0.96251"],
    ];

    /// Prism's t test of Figure 2E of a real deposit: Welch's, with "How big is the difference?" under it.
    fn prism_ttest(p: &str, ci: &str, r2: &str, mean_b: &str) -> Vec<Vec<String>> {
        grid(&[
            &["Figure 2E", ""], &["3 DAI", ""], &["wt-7th", ""], &["vs.", ""], &["wt-1st", ""], &["", ""],
            &["Unpaired t test with Welch's correction", ""], &["P value", p], &["P value summary", "ns"],
            &["Significantly different (P < 0.05)?", "No"], &["One- or two-tailed P value?", "Two-tailed"],
            &["Welch-corrected t, df", "t=1.100, df=728.8"], &["", ""],
            &["How big is the difference?", ""], &["Mean of column A", "1.055"], &["Mean of column B", mean_b],
            &["Difference between means (B - A) ± SEM", "-0.0008938 ± 0.0008124"], &["95% confidence interval", ci],
            &["R squared (eta squared)", r2],
        ])
    }

    /// Three columns of replicates and a t test under them.
    fn ttest_sheet(groups: &[(&str, [&str; 6])], t: &str, df: &str, test: &str) -> Table {
        let mut rows: Vec<Vec<String>> = vec![[""].into_iter().chain(groups.iter().map(|(name, _)| *name)).map(str::to_string).collect()];
        rows.extend((0..6).map(|i| [(i + 1).to_string()].into_iter().chain(groups.iter().map(|(_, values)| values[i].to_string())).collect()));
        rows.extend(grid(&[&[], &[test, ""], &["P value", "0.5"], &["t, df", &format!("t={t}, df={df}")]]));
        tables_of("F", rows).remove(0)
    }

    fn only(name: &str, rows: Vec<Vec<String>>) -> Table {
        let mut tables = tables_of(name, rows);
        assert_eq!(tables.len(), 1);
        tables.remove(0)
    }

    fn check(table: &Table) -> Checked {
        check_blocks(&table.stats, &table.name, &table.groups)
    }

    fn names(table: &Table) -> Vec<&str> {
        table.columns.iter().map(|column| column.name.as_str()).collect()
    }

    fn kinds(checked: &Checked) -> Vec<&str> {
        checked.findings.iter().map(|finding| finding.kind.as_str()).collect()
    }

    fn hits(finding: &Finding) -> Vec<usize> {
        finding.block.as_ref().map(|block| block.hits.clone()).unwrap_or_default()
    }

    #[test]
    fn statistics_blocks_are_checked_not_digit_tested() {
        let table = only("Fig. 1c", grid(TUKEY));
        assert!(["WT", "mut", "comp"].iter().all(|name| names(&table).contains(name)) && !names(&table).contains(&"Mean Diff."));
        let checked = check(&table);
        assert!(checked.checks.iter().any(|check| check.contains("保留 2 位小数后复现")), "{:?}", checked.checks);
        assert!(checked.findings.is_empty(), "{:?}", checked.findings);

        let mut tampered = grid(TUKEY);
        let last = tampered.len() - 1;
        // One mean difference edited (-2.527 × 1.5), and stars that contradict the P value.
        tampered[last][2] = "-3.7905".to_string();
        tampered[last - 1][5] = "****".to_string();
        let checked = check(&only("Fig. 1c", tampered));
        assert!(kinds(&checked).contains(&"stats_recompute") && kinds(&checked).contains(&"stats_internal"), "{:?}", checked);
        let recompute = checked.findings.iter().find(|finding| finding.kind == "stats_recompute").unwrap();
        assert_eq!((recompute.score, hits(recompute), recompute.target.as_str()), (60.0, vec![2], "Fig. 1c B9"));
        assert!(recompute.detail.contains("mut vs. comp 报告 -3.7905，算得 -2.527"), "{}", recompute.detail);
        let internal = checked.findings.iter().find(|finding| finding.kind == "stats_internal").unwrap();
        assert_eq!((internal.score, hits(internal)), (30.0, vec![1, 2]));
        assert!(internal.detail.contains("WT vs. comp：P 0.2967 对应不上 ****") && internal.detail.contains("的中点不是均值差 -3.7905"), "{}", internal.detail);

        // Two tables stacked, each with a Tukey table under its own name.
        let parts = tables_of("Fig. 2", grid(STACKED));
        assert_eq!(parts.iter().map(|part| part.name.as_str()).collect::<Vec<_>>(), vec!["Fig. 2 · GeneA", "Fig. 2 · GeneB"]);
        for part in &parts {
            let checked = check(part);
            assert!(checked.checks.iter().any(|check| check.contains("复现") && !check.contains("未复算")), "{:?}", checked.checks);
            assert_eq!(part.stats[0].category, if part.name.ends_with('A') { "GeneA" } else { "GeneB" });
        }
    }

    #[test]
    fn labels_that_drifted_from_the_data_are_mapped_and_noted() {
        // The statistics still say GENE1, the raw data were GENE2.
        let checked = check(&only("Fig. 9e", grid(DRIFTED)));
        assert!(checked.checks.iter().any(|check| check.contains("复现") && check.contains("不一致")), "{:?}", checked.checks);
        assert_eq!(kinds(&checked), vec!["stats_labels"]);
        assert!(checked.checks[0].contains("1 行均值差、95% CI 和校正 P可由原始数据复现；比较表的组名与原始数据不一致（例如 KO/GENE1WT ↔ KO/GENE2WT）"), "{:?}", checked.checks);
        assert!(checked.findings[0].detail.contains("KO/GENE1WT → KO/GENE2WT") && checked.findings[0].score == 25.0, "{}", checked.findings[0].detail);
    }

    #[test]
    fn a_t_test_is_checked_whole_without_raw_data() {
        let run = |rows: Vec<Vec<String>>| {
            // The titles left around the block are no table.
            let table = only("Figure 2", rows);
            assert!(table.columns.is_empty());
            check(&table)
        };
        let clean = run(prism_ttest("0.2717", "-0.002489 to 0.0007012", "0.001658", "1.054"));
        assert!(clean.findings.is_empty(), "{:?}", clean.findings);
        assert!(clean.checks[0].contains("A7（Figure 2E）") && clean.checks[0].contains("没有原始数据"), "{:?}", clean.checks);
        for (broken, says) in [
            (prism_ttest("0.2717", "-0.003489 to 0.0007012", "0.001658", "1.054"), "95% CI"),
            (prism_ttest("0.2717", "-0.002489 to 0.0007012", "0.01658", "1.054"), "R²"),
            (prism_ttest("0.2717", "-0.002489 to 0.0007012", "0.001658", "1.064"), "两组均值"),
        ] {
            let found = run(broken).findings;
            assert!(found.len() == 1 && found[0].kind == "stats_internal" && found[0].detail.contains(says), "{says}: {found:?}");
        }
        // t = 1.100 on 728.8 degrees of freedom is P 0.27.
        let welch = run(prism_ttest("0.0271", "-0.002489 to 0.0007012", "0.001658", "1.054"));
        assert!(welch.findings[0].detail.contains("t=1.1, df=728.8 对应 P≈0.272，与报告的 P 不符"), "{}", welch.findings[0].detail);
        let view = welch.findings[0].block.as_ref().unwrap();
        assert_eq!((view.at.as_str(), view.header[0].as_str(), view.rows.len(), view.rows[0].clone()), ("A7", "Unpaired t test with Welch's correction", 10, vec!["P value".to_string(), "0.0271".to_string()]));
    }

    #[test]
    fn replicates_beside_their_mean_and_sd_stay_a_data_table() {
        // One sample's replicates copied onto the next, its Mean and SD left as they were.
        let table = only("Fig1", grid(COPIED));
        // Only Mean and SD were cut out.
        assert_eq!(names(&table), vec!["Sample", "rep1", "rep2", "rep3"]);
        let block = &table.stats[0];
        assert_eq!((table.stats.len(), block.header.clone(), block.at.as_str(), block.replicates.len()), (1, vec!["Sample".to_string(), "Mean".into(), "SD".into()], "E1", 12));
        let checked = check(&table);
        // s4's Mean belongs to other numbers.
        let recomputed = checked.findings.iter().find(|finding| finding.kind == "stats_recompute").unwrap();
        assert!(recomputed.detail.contains("同行的重复值") && hits(recomputed) == vec![4], "{recomputed:?}");
    }

    #[test]
    fn a_mean_and_sd_are_checked_against_the_row_they_stand_in() {
        let checked = check(&only("Fig1", grid(BESIDE)));
        assert!(checked.findings.is_empty(), "{:?}", checked.findings);
        assert!(checked.checks.iter().any(|check| check.contains("12 行的 Mean/SD/N 与同行的重复值一致")), "{:?}", checked.checks);
        let mut rows = grid(BESIDE);
        // s2's Mean, a fifth more.
        rows[3][4] = "20.2884".to_string();
        let checked = check(&only("Fig1", rows));
        assert_eq!(kinds(&checked), vec!["stats_recompute"]);
        let finding = &checked.findings[0];
        assert!(finding.score == 60.0 && finding.detail.contains("s2：Mean 报告 20.2884，原始数据算得 16.907") && hits(finding) == vec![2], "{finding:?}");
    }

    #[test]
    fn statistics_not_computed_from_the_columns_beside_them_are_left_alone() {
        // Mean and SD of something else: no row agrees.
        let checked = check(&only("Fig1", grid(OTHERS)));
        assert!(checked.findings.is_empty(), "{:?}", checked.findings);
        assert!(checked.checks.iter().any(|check| check.contains("无法确定它汇总的是哪些列")), "{:?}", checked.checks);
    }

    #[test]
    fn a_summary_table_is_still_cut_whole() {
        let table = only("Fig1", grid(&[&["Group", "Mean", "SD", "N", "Median"], &["A", "3.4", "1.1", "20", "3.5"], &["B", "2.8", "0.9", "20", "3"], &["C", "4.1", "0.8", "20", "4"]]));
        assert!(table.columns.is_empty());
        assert_eq!(table.stats.iter().map(|block| block.header.join(" ")).collect::<Vec<_>>(), vec!["Group Mean SD N Median"]);
        assert!(table.stats[0].replicates.is_empty() && table.stats[0].rows.len() == 3);
        assert!(check(&table).checks[0].contains("这张表没有原始数据，未核对"));
        // Columns of its own after the statistics (a confidence interval) are no replicates: their mean is the
        // Mean only by symmetry, and here not even that.
        let table = only("Fig1", grid(&[&["Group", "Mean", "SD", "Lower limit", "Upper limit"], &["A", "3.4", "1.1", "2.1", "5.9"], &["B", "2.8", "0.9", "1.9", "4.6"], &["C", "4.1", "0.8", "3", "6.1"]]));
        assert!(table.columns.is_empty() && table.stats[0].replicates.is_empty());
    }

    #[test]
    fn statistics_written_before_their_replicates_and_two_groups_in_one_table() {
        let table = only("F", grid(BEFORE));
        assert_eq!((names(&table), table.stats[0].replicates.len()), (vec!["Gene", "r1", "r2", "r3"], 8));
        assert!(check(&table).checks.iter().any(|check| check.contains("8 行的 Mean/SD/N 与同行的重复值一致")));

        // g5's KO SD is 9.999 in the sheet.
        let table = only("F", grid(TWO));
        assert_eq!(names(&table), vec!["Gene", "WT1", "WT2", "WT3", "KO1", "KO2", "KO3"]);
        // Each group's statistics against its own replicates.
        assert_eq!(table.stats.iter().map(|block| block.at.as_str()).collect::<Vec<_>>(), vec!["E1", "J1"]);
        let checked = check(&table);
        assert_eq!(checked.findings.len(), 1);
        let finding = &checked.findings[0];
        assert!(finding.kind == "stats_recompute" && finding.target.starts_with("F J1") && finding.detail.contains("g5：SD 报告 9.999"), "{finding:?}");
    }

    #[test]
    fn a_data_column_headed_t_test_is_not_a_prism_block() {
        let table = only("DE", grid(HEADED));
        assert!(names(&table) == vec!["Gene", "Ctrl", "Treat", "t-test", "FDR"] && table.stats.is_empty());
        let table = only("F", grid(&[&["Unpaired t test", ""], &["P value", "0.04"], &["t, df", "t=2.345, df=10"]]));
        assert_eq!(table.stats.iter().map(|block| block.kind).collect::<Vec<_>>(), vec![BlockKind::TTest]);
    }

    #[test]
    fn statistics_blocks_mark_the_rows_they_name() {
        let table = only("F", grid(&[
            &["", "A", "BA", "B"], &["1", "1.1", "2.2", "3.1"], &["2", "1.3", "2.1", "3.3"], &["3", "1.2", "2.4", "3.2"], &[],
            &["Group", "Mean", "SD", "N"], &["A", "1.2", "0.1", "3"], &["BA", "9.9", "0.153", "3"], &["B", "3.2", "0.1", "3"],
        ]));
        let checked = check(&table);
        // "A" and "B" are in the words of the finding too, and are not what it names.
        assert_eq!((kinds(&checked), hits(&checked.findings[0])), (vec!["stats_recompute"], vec![1]));
        assert!(checked.findings[0].detail.contains("描述统计与本表原始数据不符 1 处：BA：Mean 报告 9.9，原始数据算得 2.23333"), "{}", checked.findings[0].detail);

        // 0.000012 is ****, in either star style.
        let table = only("F", grid(&[
            &["Tukey's multiple comparisons test", "Mean Diff.", "95.00% CI of diff.", "Significant?", "Summary", "Adjusted P Value"],
            &["WT vs. KO", "2.5", "1.2 to 3.8", "Yes", "*", "0.0312"],
            &["WT vs. OE", "1", "-0.3 to 2.3", "No", "ns", "0.1622"],
            &["KO vs. OE", "-3.6", "-4.9 to -2.3", "Yes", "**", "1.2e-5"],
        ]));
        let checked = check(&table);
        assert_eq!((kinds(&checked), hits(&checked.findings[0])), (vec!["stats_internal"], vec![2]));
        assert!(checked.findings[0].detail.contains("KO vs. OE：P 1.2e-05 对应不上 **"), "{}", checked.findings[0].detail);
        assert!(checked.checks[0].contains("3 行，表内一致性有问题；这张表只有统计结果、没有原始数据，未复算。"), "{:?}", checked.checks);
        let near = |range: Option<(f64, f64)>, low: f64, high: f64| range.is_some_and(|(a, b)| (a - low).abs() < 1e-6 * low && (b - high).abs() < 1e-6 * high);
        assert!(near(p_range("1.2e-5"), 1.15e-5, 1.25e-5) && near(p_range("0.0012"), 0.00115, 0.00125));
        assert_eq!((p_range("<0.0001"), p_range("> 0.9999"), p_range("ns"), p_range("")), (Some((0.0, 0.0001)), Some((0.9999, 1.0)), None, None));
    }

    #[test]
    fn stars_and_significance_are_held_against_the_p_value() {
        let said = |p: &str, summary: &str, sig: &str| p_consistency("x", p_range(p), summary, sig);
        assert!(said("0.0312", "*", "yes").is_empty() && said("<0.0001", "****", "yes").is_empty() && said("0.2", "ns", "no").is_empty());
        // 0.0005 is *** to the classic style and ** to Prism's: either is taken.
        assert!(said("0.0005", "***", "").is_empty() && said("0.0005", "**", "").is_empty());
        assert_eq!(said("0.0312", "***", "no"), vec!["x：P 0.0312 对应不上 ***", "x：P 0.0312 却标为 Significant=no"]);
        assert_eq!(said("<0.0001", "ns", ""), vec!["x：P <0.0001 对应不上 ns"]);
        // A summary that is no stars (a letter of a compact display) says nothing; a P at the threshold may round either way.
        assert!(said("0.5", "a", "").is_empty() && said("0.05", "", "yes").is_empty() && said("0.05", "", "no").is_empty());
    }

    #[test]
    fn malformed_statistics_text_is_read_or_left_never_a_crash() {
        for text in ["t=2.345. df=10", "t=1.2.3, df=4", "t=., df=3", "t=abc"] {
            let table = only("F", grid(&[&["Unpaired t test", ""], &["P value", "0.04"], &["t, df", text], &["Difference between means (B - A) ± SEM", "1.2.3 ± 0.5"]]));
            let checked = check(&table);
            assert!(checked.checks.len() == 1 && checked.checks[0].contains("Unpaired t test"), "{text}: {:?}", checked.checks);
        }
        // One group is no family for Tukey.
        let lone = only("F", grid(&[
            &["", "A", "B"], &["1", "1.1", "2.2"], &["2", "1.3", "2.1"], &["3", "1.2", "2.4"], &[],
            &["", "Tukey's multiple comparisons test", "Mean Diff.", "95.00% CI of diff."], &["", "A vs. A", "0", "-1 to 1"],
        ]));
        assert_eq!(check(&lone).checks, vec!["F B6 Tukey's multiple comparisons test：1 行均值差可由原始数据复现。"]);
    }

    #[test]
    fn a_t_test_names_its_two_columns_only_when_they_are_the_only_ones() {
        let wt = ["10.126", "9.868", "10.64", "10.105", "9.464", "10.362"];
        let ko = ["13.304", "12.947", "11.296", "10.735", "11.377", "12.041"];
        let oe = ["12.675", "14.781", "13.754", "14.268", "14.456", "14.684"];
        let said = |groups: &[(&str, [&str; 6])], t: &str, df: &str, test: &str| {
            let checked = check(&ttest_sheet(groups, t, df, test));
            assert_eq!(checked.checks.len(), 1);
            checked.checks[0].clone()
        };
        let three = [("WT", wt), ("KO", ko), ("OE", oe)];
        // The names as the sheet writes them.
        assert!(said(&three, "4.189", "10", "Unpaired t test").contains("对应原始列 WT 与 KO"));
        // The t fits, the sample sizes do not: not these columns.
        assert!(said(&three, "4.189", "22", "Unpaired t test").contains("没有在本表原始列里找到"));
        let twice = said(&[("WT", wt), ("KO", ko), ("KO again", ko)], "4.189", "10", "Unpaired t test");
        assert!(twice.contains("有 2 对原始组都能复现这个 t 值（例如 WT 与 KO；WT 与 KO again）") && twice.contains("无法确定"), "{twice}");
        assert!(said(&three, "11.077", "7.463", "Unpaired t test with Welch's correction").contains("对应原始列 WT 与 OE"));
        assert!(said(&three, "4.075", "5", "Paired t test").contains("对应原始列 WT 与 KO"));
        // The same values worked out by hand: pooled, Welch's, paired.
        let read = |values: [&str; 6]| values.iter().filter_map(|value| number(value)).collect::<Vec<f64>>();
        let (x, y, z) = (read(wt), read(ko), read(oe));
        assert!((t_pooled(&x, &y).abs() - 4.189).abs() < 5e-4 && (t_welch(&x, &z).abs() - 11.077).abs() < 5e-4 && (t_paired(&x, &y).abs() - 4.075).abs() < 5e-4);
        assert!((t_pooled(&[1.0, 2.0, 3.0], &[2.0, 4.0, 9.0]) + 3.0 / (14f64 / 3.0).sqrt()).abs() < 1e-12 && t_pooled(&[1.0, 1.0], &[1.0, 1.0]).is_nan());
    }

    #[test]
    fn a_sheet_of_many_labelled_rows_is_not_searched_for_a_chance_t() {
        let mut seed = 7u64;
        let mut reading = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            format!("{:.3}", 3.0 + (seed >> 33) as f64 / (1u64 << 31) as f64 * 4.0)
        };
        let mut rows = grid(&[&["gene", "r1", "r2", "r3", "r4"]]);
        rows.extend((0..400).map(|k| vec![format!("g{k}"), reading(), reading(), reading(), reading()]));
        rows.extend(grid(&[&[], &["Unpaired t test", ""], &["P value", "0.2717"], &["t, df", "t=1.100, df=6"]]));
        let table = only("F", rows);
        // The four columns and the 400 rows; only two rows have the eight values the test's df asks for.
        assert_eq!(table.groups.entries.len(), 404);
        let checked = check(&table);
        assert!(checked.checks[0].contains("79800 对，太多") && !checked.checks[0].contains("对应原始列"), "{:?}", checked.checks);
    }

    #[test]
    fn groups_are_read_whatever_the_layout() {
        let rows = |cells: &[&[&str]]| grid(cells).into_iter().enumerate().map(|(at, cells)| Row { number: at + 1, column: 0, cells }).collect::<Vec<Row>>();
        // A group per column.
        let groups = raw_groups(&rows(&[&["", "WT  Mock", "KO"], &["1", "1.5", "2.5"], &["2", "1.6", ""], &["3", "n.d.", "2.7"]]));
        assert_eq!(groups.entries.iter().map(|group| (group.key.as_str(), group.label.as_str(), group.values.clone())).collect::<Vec<_>>(), vec![("column_1", "column_1", vec![1.0, 2.0, 3.0]), ("wtmock", "WT Mock", vec![1.5, 1.6]), ("ko", "KO", vec![2.5, 2.7])]);
        // A group per row, and each row split by the conditions that span its columns.
        let groups = raw_groups(&rows(&[&["", "Mock", "", "flg22", ""], &["EV", "1.1", "1.2", "3.1", "3.2"], &["OE", "2.1", "2.2", "5.1", "5.2"]]));
        let found = |name: &str| groups.get(name).map(|group| group.values.clone());
        assert_eq!((found("ev"), found("evmock"), found("oeflg22"), found("evflg22")), (Some(vec![1.1, 1.2, 3.1, 3.2]), Some(vec![1.1, 1.2]), Some(vec![5.1, 5.2]), Some(vec![3.1, 3.2])));
        // The columns under the conditions are groups too, as any column is.
        assert_eq!(found("mock"), Some(vec![1.1, 2.1]));
    }

    #[test]
    fn a_block_keeps_its_place_its_label_and_its_panel() {
        let rows: Vec<Row> = grid(&[
            &["Figure 2E"],
            &["", "x", "1.5"],
            &["Total", "Dunnett's multiple comparisons test", "Mean Diff.", "Adjusted P Value", "note"],
            &["", "A vs. B", "1.5", "0.01", "kept"],
            &["", "Test details", "Mean 1", "Mean 2"],
            &["", "A vs. B", "3", "1.5"],
        ]).into_iter().enumerate().map(|(at, cells)| Row { number: at + 1, column: 0, cells }).collect();
        let (left, blocks) = split_sheet(rows);
        assert_eq!(blocks.iter().map(|block| (block.at.as_str(), block.category.as_str(), block.panel.as_str(), block.header.len(), block.rows.len())).collect::<Vec<_>>(), vec![("B3", "Total", "Figure 2E", 3, 1), ("B5", "", "Figure 2E", 3, 1)]);
        // The statistics and the label that named them are gone from the grid; what stood beside them is not.
        assert_eq!(left[2].cells, vec!["", "", "", "", "note"]);
        assert_eq!((left[3].cells.clone(), left[5].cells.clone(), left[1].cells.clone()), (vec!["".to_string(), "".into(), "".into(), "".into(), "kept".into()], vec![String::new(); 4], vec!["".to_string(), "x".into(), "1.5".into()]));
        assert!(SD_NAMES.iter().chain(&SEM_NAMES).all(|name| STAT_NAMES.contains(name)));
    }

    #[test]
    fn numbers_are_written_as_the_reference_writes_them() {
        assert_eq!([3.0, 1e-5, 0.0001, -3.7905, 1e16, 123456789012345680.0, 0.1, -0.0, 2.5e-7, 1e15].map(repr), ["3.0", "1e-05", "0.0001", "-3.7905", "1e+16", "1.2345678901234568e+17", "0.1", "-0.0", "2.5e-07", "1000000000000000.0"]);
        let written: Vec<String> = [(0.000012345, 4), (1234.5, 4), (728.8, 6), (0.5, 4), (123456.0, 4), (100.0, 6), (0.0, 4), (-0.0008938, 4), (0.2717, 3), (99995.0, 4), (9.9995, 4), (0.00001, 6), (2.2333333333, 6), (f64::NAN, 3)].iter().map(|(value, digits)| general(*value, *digits)).collect();
        assert_eq!(written, ["1.234e-05", "1234", "728.8", "0.5", "1.235e+05", "100", "0", "-0.0008938", "0.272", "1e+05", "9.999", "1e-05", "2.23333", "nan"]);
        assert_eq!((tol(2.5), tol(0.0312), tol(-1234.0), tol(0.0)), (0.001, 1e-5, 1.0, 1e-4));
        assert!(agrees("3.40", 3.4049) && !agrees("3.40", 3.407) && agrees("12", 12.5) && !agrees("12", 12.52));
        assert_eq!(rounded(&[0.125, 0.135, 2.5, -0.5], Some(2)), vec![0.12, 0.14, 2.5, -0.5]);
        assert_eq!((rounded(&[0.5, 1.5, 2.5], Some(0)), rounded(&[0.125], None)), (vec![0.0, 2.0, 2.0], vec![0.125]));
    }

    #[test]
    fn names_are_as_alike_as_difflib_says() {
        let alike = |a: &str, b: &str| ratio(&a.chars().collect::<Vec<_>>(), &b.chars().collect::<Vec<_>>());
        // difflib.SequenceMatcher(None, a, b).ratio(), the order of the two telling.
        assert_eq!((alike("tide", "diet"), alike("diet", "tide"), alike("abcd", "bcde"), alike("", ""), alike("abc", "")), (0.25, 0.5, 0.75, 1.0, 0.0));
        assert_eq!((alike("ko/gene1wt", "ko/gene2wt"), alike("ko/gene1wt", "ko/ev"), alike("wtsm", "wtsm1021"), alike("col-0mock", "col0flg22")), (0.9, 0.5333333333333333, 0.6666666666666666, 0.4444444444444444));
        // Past 200 letters, one met more than once in a hundred starts no stretch, and still lengthens one.
        assert_eq!(alike(&format!("{}{}", "a".repeat(150), "b".repeat(100)), &format!("{}{}", "b".repeat(100), "a".repeat(150))), 0.0);
        assert_eq!(alike(&format!("{}unique{}", "ab".repeat(60), "ab".repeat(60)), &format!("{}unique{}", "ba".repeat(60), "ba".repeat(60))), 0.024390243902439025);
        assert_eq!(alike(&format!("{}unique{}", "ab".repeat(60), "ba".repeat(60)), &format!("{}unique{}", "ab".repeat(50), "ba".repeat(52))), 0.9210526315789473);

        let groups = Groups { entries: ["ko/ev", "ko/gene2wt", "wtsm1021", "wtsm2011", "oe"].iter().map(|name| Group { key: name.to_string(), label: name.to_uppercase(), values: vec![1.0, 2.0] }).collect() };
        let raw = Raw::of(&groups);
        // The same name, the one name that starts with it, the one nearest; two that start with it are none.
        let (mapping, renamed) = resolve_names(&["ko/ev", "wtsm1", "ko/gene1wt", "wtsm"].into_iter().collect(), &raw);
        assert_eq!((mapping.get("ko/ev"), mapping.get("wtsm1"), mapping.get("ko/gene1wt"), mapping.get("wtsm")), (Some(&"ko/ev"), Some(&"wtsm1021"), Some(&"ko/gene2wt"), None));
        assert_eq!(renamed, vec![("ko/gene1wt", "ko/gene2wt")]);
        // Two labels on one group: no mapping to trust.
        assert!(resolve_names(&["ko/gene1wt", "ko/gene3wt"].into_iter().collect(), &raw).0.is_empty());
    }

    #[test]
    fn the_studentized_range_agrees_with_its_tables() {
        // The normal distribution the range is built of: Φ(1.96), Φ(−3.1234), and between the steps of the table.
        assert!((normal(1.96) - 0.9750021048517795).abs() < 1e-10 && (normal(-3.1234) - 0.0008938730190995428).abs() < 1e-10 && (normal(0.3333) - 0.6305460803074295).abs() < 1e-10 && normal(0.0) == 0.5);
        // Two groups are a t test: the range is |t| √2.
        for (q, df) in [(1.0, 2.0), (3.0, 5.0), (4.5, 30.0), (2.0, 1000.0), (6.0, 3.0)] {
            let (range, t) = (StudentRange::new(2, df).sf(q), 2.0 * cells::t_sf(q / 2f64.sqrt(), df));
            assert!((range - t).abs() < 1e-8, "{q} {df}: {range} {t}");
        }
        // The 5% and 1% points of the printed tables (q, groups, degrees of freedom).
        for (q, k, df, p) in [(3.773, 3, 12.0, 0.05), (3.958, 4, 20.0, 0.05), (3.877, 3, 10.0, 0.05), (4.232, 5, 20.0, 0.05), (5.046, 3, 12.0, 0.01), (8.331, 3, 2.0, 0.05), (5.598, 10, 10.0, 0.05), (4.735, 10, 40.0, 0.05)] {
            let found = StudentRange::new(k, df).sf(q);
            assert!((found - p).abs() < 5e-5, "{q} {k} {df}: {found}");
        }
        // The same integral worked out apart from this file, on steps half as wide.
        for (q, k, df, p) in [(3.5, 3, 12.0, 0.0699954852752), (4.0, 4, 20.0, 0.0470688518374), (3.0, 5, 8.0, 0.297733075356), (5.0, 10, 30.0, 0.0374229828485), (2.0, 3, 2.0, 0.476560568374), (6.0, 6, 5.0, 0.051050493067), (1.0, 4, 100.0, 0.894064761197), (4.5, 3, 1000.0, 0.00429898842738)] {
            let found = StudentRange::new(k, df).sf(q);
            assert!((found - p).abs() < 1e-8, "{q} {k} {df}: {found}");
        }
        for (k, df, q) in [(3, 12.0, 3.772928966), (4, 20.0, 3.958293561), (3, 15.0, 3.673377659), (2, 10.0, 3.151064183), (10, 40.0, 4.734512884)] {
            let found = StudentRange::new(k, df).ppf(0.95);
            assert!((found - q).abs() < 1e-6, "{k} {df}: {found}");
        }
        let range = StudentRange::new(3, 12.0);
        assert!(range.cdf(0.0) == 0.0 && range.sf(f64::INFINITY) == 0.0 && range.sf(f64::NAN).is_nan() && StudentRange::new(3, 0.0).sf(3.0).is_nan());
    }
}
