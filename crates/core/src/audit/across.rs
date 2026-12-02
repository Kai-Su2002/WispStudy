//! Values shared between tables: long values that stand in two sheets or files, a run of them in the same order,
//! and rows of one table that are another's times one factor.

use super::cells::{Column, Finding, Place, Side, distinct, grain, ladder, lattice_step, measured, number, piled, places, poisson_at_least, precise, row_labels, row_name, significant, small_ratio};
use std::cell::OnceCell;
use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::Hash;

/// One table as the check across tables reads it: what it is called, its columns, and its place in its file.
pub struct Sheet<'a> {
    pub label: &'a str,
    pub columns: &'a [Column],
    pub place: &'a Place,
}

/// What a finding between two tables is called; within one table the same thing is `copied_values`.
const ACROSS: &str = "copied_across_sheets";
/// Cells one value may take across tables before it is a grid or plateau value, not a copy.
const PILE: usize = 20; // shared with copies.rs
/// A count of coincidences is a lead once chance gives it this rarely, over everything tried.
const BY_CHANCE: f64 = 1e-4; // shared with copies.rs
/// Printed steps either side of a value within which another table's values are counted.
const NEAR: f64 = 500.0;
/// A run shared between tables must be this many digits unlikely: 1e-10 for each pair of places.
const RUN_DIGITS: f64 = 10.0;

/// What tables share that chance does not give them, strongest first. A finding's `sides` name each table by its
/// place in `sheets`.
pub fn cross_sheet_test(sheets: &[Sheet]) -> Vec<Finding> {
    let mut findings = shared_values(sheets);
    findings.extend(rounding_across(sheets));
    findings.extend(shared_runs(sheets));
    findings.extend(scaled_across(sheets));
    // The sort keeps the order the checks came in where scores are equal.
    findings.sort_by(|a, b| b.score.total_cmp(&a.score));
    findings
}

/// A finding between two tables: no cells of its own, each table's part in `sides`.
fn between(kind: &str, score: f64, target: String, detail: String, sides: Vec<Side>) -> Finding {
    Finding { sides, ..Finding::of(kind, score, target, detail, vec![], vec![]) }
}

/// A map that gives its entries back in the order their keys first came: the order the findings are made in.
struct Ordered<K, V> {
    at: HashMap<K, usize>,
    entries: Vec<(K, V)>,
}

impl<K: Clone + Eq + Hash, V: Default> Ordered<K, V> {
    fn new() -> Ordered<K, V> {
        Ordered { at: HashMap::new(), entries: vec![] }
    }

    /// The value under a key, there from now on.
    fn entry(&mut self, key: K) -> &mut V {
        let at = *self.at.entry(key.clone()).or_insert(self.entries.len());
        if at == self.entries.len() { self.entries.push((key, V::default())) }
        &mut self.entries[at].1
    }
}

// ---- long values

/// A long value of a table: where it stands (its row counted from 1) and the words in the cell.
#[derive(Clone, Copy)]
struct Cell<'a> {
    table: usize,
    column: usize,
    row: usize,
    text: &'a str,
}

/// Long values that stand in two tables. The same values may be a control shown twice (the finding says so, a
/// person judges); a tail of six digits or more kept under a difference that is a short decimal (0.902304738006
/// and 0.952304738006) is a copy with a digit changed.
fn shared_values(sheets: &[Sheet]) -> Vec<Finding> {
    let mut cells: Vec<Cell> = vec![];
    for (table, sheet) in sheets.iter().enumerate() {
        for (column, held) in sheet.columns.iter().enumerate() {
            if lattice_step(&held.filled()).is_some() || piled(&held.cells) { continue }
            for (row, text) in held.cells.iter().enumerate() {
                let text = text.trim();
                if number(text).is_some() && !text.contains(['e', 'E']) && significant(text) >= 6 && !small_ratio(text) { cells.push(Cell { table, column, row: row + 1, text }) }
            }
        }
    }
    let mut by_value: Ordered<&str, Vec<usize>> = Ordered::new();
    let mut by_tail: Ordered<(usize, usize, String), Vec<usize>> = Ordered::new();
    // Every table's values, and how many of them have a tail.
    let mut texts: Vec<Vec<&str>> = vec![vec![]; sheets.len()];
    let mut tailed = vec![0usize; sheets.len()];
    for (at, cell) in cells.iter().enumerate() {
        texts[cell.table].push(cell.text);
        by_value.entry(cell.text).push(at);
        if let Some(key) = tail_key(cell.text, 6) {
            by_tail.entry(key).push(at);
            tailed[cell.table] += 1;
        }
    }
    // A value or tail on more than PILE cells is an instrument's step or a plateau (k × 3.0517578, a 16-bit
    // ADC): no copy, and pairing it is quadratic (1e5 cells of one value is 5e9 pairs held in memory).
    let short_apart = |a: &str, b: &str| {
        let (Some(x), Some(y)) = (number(a), number(b)) else { return false };
        places(format!("{:.10}", (x - y).abs()).trim_end_matches('0')) <= 2
    };
    // By the two tables and whether the values were edited: the pairs of cells that match.
    let mut same: Ordered<(usize, usize, bool), Vec<(Cell, Cell)>> = Ordered::new();
    for (edited, groups) in [(false, by_value.entries.iter().map(|(_, group)| group).collect::<Vec<_>>()), (true, by_tail.entries.iter().map(|(_, group)| group).collect())] {
        for group in groups.into_iter().filter(|group| group.len() <= PILE) {
            for (i, a) in group.iter().enumerate() {
                for b in &group[i + 1..] {
                    let (a, b) = (cells[*a], cells[*b]);
                    if a.table == b.table || (edited && (a.text == b.text || !short_apart(a.text, b.text))) { continue }
                    same.entry((a.table, b.table, edited)).push((a, b));
                }
            }
        }
    }
    // Two long tables of independent readings share values and tails by the hundred: what is found is held
    // against what chance gives two tables of this size and density, over every pair of tables.
    let tried = (sheets.len() * sheets.len().saturating_sub(1) / 2).max(1) as f64;
    // Each table's values by the number of their decimals, sorted, for `near_values`.
    let sorted: Vec<OnceCell<HashMap<usize, Vec<f64>>>> = vec![OnceCell::new(); sheets.len()];
    let by_places = |table: usize| {
        let mut grouped: HashMap<usize, Vec<f64>> = HashMap::new();
        for text in &texts[table] { grouped.entry(places(text)).or_default().extend(number(text)) }
        for values in grouped.values_mut() { values.sort_by(f64::total_cmp) }
        grouped
    };
    let said = |cell: &Cell| format!("{} {} {}", sheets[cell.table].columns[cell.column].name, sheets[cell.table].place.in_file(&format!("第 {} 行", cell.row)), cell.text);
    let mut findings = vec![];
    for ((left, right, edited), matches) in &same.entries {
        // One value twice in each table is four pairs of cells and still one value: values are what is counted
        // and shown.
        let mut seen = HashSet::new();
        let values: Vec<(Cell, Cell)> = matches.iter().filter(|(a, _)| seen.insert(a.text)).copied().collect();
        if matches.len() < 2 || (!edited && values.len() < 3) { continue }
        let (found, expected) = if *edited {
            // A tail of six digits is shared once in a million pairs of cells.
            (matches.len(), (tailed[*left] * tailed[*right]) as f64 * 1e-6)
        } else {
            let near = near_values(sorted[*left].get_or_init(|| by_places(*left)), sorted[*right].get_or_init(|| by_places(*right)));
            (values.len(), (near as f64 - matches.len() as f64 + 1.0) / (2.0 * NEAR))
        };
        if poisson_at_least(found as i64, expected.max(0.0)) * tried >= BY_CHANCE { continue }
        let examples = if *edited { matches } else { &values }.iter().take(3).map(|(a, b)| format!("{} ↔ {}", said(a), said(b))).collect::<Vec<_>>().join("；");
        // Both tables, each with the cells that match: the page shows them side by side.
        let sides = [*left, *right].into_iter().map(|table| Side { table, cells: matches.iter().flat_map(|(a, b)| [a, b]).filter(|cell| cell.table == table).map(|cell| (cell.column, cell.row - 1)).collect(), whole: vec![] }).collect();
        let target = format!("{} ↔ {}", sheets[*left].label, sheets[*right].label);
        findings.push(if *edited {
            between(ACROSS, 80.0, target, format!("{} 对数值末尾 6 位以上相同、只差一个短小数（复制后改了数字），例如：{examples}。", matches.len()), sides)
        } else {
            between(ACROSS, 60.0, target, format!("{} 个高精度数值在两张表里完全相同，例如：{examples}。如果两图声称是同一批对照，这是合理的重复展示，需要作者说明；否则是跨图复用。", values.len()), sides)
        });
    }
    findings
}

/// Pairs of cells, one from each table and written with the same number of decimals, within NEAR printed steps
/// of each other. Where such pairs are common (two long columns on one scale) equal values come by chance, about
/// one for every 2 × NEAR of them; where the tables hold a few values far apart, none do.
fn near_values(left: &HashMap<usize, Vec<f64>>, right: &HashMap<usize, Vec<f64>>) -> usize {
    left.iter().filter_map(|(places, values)| Some((places, values, right.get(places)?))).map(|(places, values, others)| {
        let reach = (NEAR + 0.5) * 10f64.powi(-(*places as i32));
        values.iter().map(|value| others.partition_point(|other| *other <= value + reach) - others.partition_point(|other| *other < value - reach)).sum::<usize>()
    }).sum()
}

// shared with copies.rs
/// What a copy with its front edited keeps: the decimal places and the last digits of the number. Zeros at the
/// end are padding (100.00, 2500.0, 12.345000), not noise: the tail is read before them, and a value with fewer
/// digits than that has no tail to share.
fn tail_key(text: &str, digits: usize) -> Option<(usize, usize, String)> {
    if text.is_empty() { return None }
    let whole: Vec<char> = text.trim_start_matches('-').chars().filter(|c| *c != '.').collect();
    let core = whole.len() - whole.iter().rev().take_while(|c| **c == '0').count();
    if core < digits { return None }
    Some((places(text), whole.len() - core, whole[core - digits..core].iter().collect()))
}

// ---- a rounding one table has and another has not

// shared with copies.rs
/// For each column with ten or more large whole readings, by its place in the table: the share of them that are
/// multiples of 5.
fn granularity(columns: &[Column]) -> Vec<(usize, f64)> {
    columns.iter().enumerate().filter_map(|(at, column)| {
        let counts: Vec<i128> = column.cells.iter().filter_map(|cell| number(cell)).filter(|v| v.abs() >= 1000.0 && (v - v.round()).abs() < 1e-6).map(|v| v.round() as i128).collect();
        (counts.len() >= 10).then(|| (at, counts.iter().filter(|n| **n % 5 == 0).count() as f64 / counts.len() as f64))
    }).collect()
}

/// Columns of large counts under one name: all multiples of 5 in one table, mostly not in another.
fn rounding_across(sheets: &[Sheet]) -> Vec<Finding> {
    // A name as it is written, its spaces made one; names are one when that agrees whatever the case.
    let written = |name: &str| name.split_whitespace().collect::<Vec<_>>().join(" ");
    let shares: Vec<HashMap<String, f64>> = sheets.iter().map(|sheet| granularity(sheet.columns).into_iter().map(|(at, share)| (written(&sheet.columns[at].name).to_lowercase(), share)).collect()).collect();
    let names: HashMap<String, String> = sheets.iter().flat_map(|sheet| sheet.columns.iter()).map(|column| (written(&column.name).to_lowercase(), written(&column.name))).collect();
    let mut findings = vec![];
    for left in 0..sheets.len() {
        for right in left + 1..sheets.len() {
            for (whole, part) in [(left, right), (right, left)] {
                let mut columns: Vec<(&String, f64)> = shares[whole].iter().filter(|(_, share)| **share >= 0.95).filter_map(|(name, _)| Some((name, *shares[part].get(name)?))).filter(|(_, share)| *share <= 0.7).collect();
                if columns.len() < 2 { continue }
                columns.sort_by(|a, b| a.0.cmp(b.0));
                let (low, high) = columns.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), (_, share)| (low.min(*share), high.max(*share)));
                let listed = columns.iter().map(|(name, _)| names.get(*name).unwrap_or(*name).as_str()).collect::<Vec<_>>().join("、");
                let named = |table: usize| -> Vec<usize> { sheets[table].columns.iter().enumerate().filter(|(_, column)| columns.iter().any(|(name, _)| **name == written(&column.name).to_lowercase())).map(|(at, _)| at).collect() };
                let (whole_label, part_label) = (sheets[whole].label, sheets[part].label);
                findings.push(between("rounding", 55.0, format!("{whole_label} ↔ {part_label}"), format!(
                    "{whole_label} 的 {listed} 列全是 5 的倍数，而 {part_label} 的同名列只有 {:.0}%–{:.0}% 是。同一测量在两张表里的取整或换算方式不同；若是换算（例如乘 5），应当整批一致，需要说明两批数据的来源。",
                    low * 100.0, high * 100.0), [whole, part].into_iter().map(|table| Side { table, cells: vec![], whole: named(table) }).collect()));
            }
        }
    }
    findings
}

// ---- runs

/// A line of a table that a run can stand in: a measured column from the top, or a row along its measured columns.
struct Line<'a> {
    table: usize,
    /// 「name」列 for a column; for a row its label, or 第 n 行.
    name: String,
    down: bool,
    cells: Vec<(usize, usize)>,
    texts: Vec<&'a str>,
    /// The numbers, to nine decimals; none for text, a blank or a power of ten written out.
    values: Vec<Option<f64>>,
    /// What one value of the line is worth: log10 of how many printed values the middle 80% of the line spans.
    digits: f64,
}

/// The same numbers in the same order in two tables, down a column or along a row, at any precision (220, 188,
/// 122, 166, 128 in Fig 1 and again in Fig 4). The match of single values needs six significant digits, so
/// whole-number volumes, counts and one-decimal readings were never compared. A run counts once its values are
/// worth RUN_DIGITS together (after paperconan's recurring_row_vector and cross_sheet_column_duplicate, MIT).
fn shared_runs(sheets: &[Sheet]) -> Vec<Finding> {
    let mut lines: Vec<Line> = vec![];
    for (table, sheet) in sheets.iter().enumerate() {
        let columns = sheet.columns;
        let names = measured(columns);
        let labels = row_labels(columns);
        let rows = names.iter().map(|at| columns[*at].cells.len()).max().unwrap_or(0);
        let mut shapes: Vec<(Vec<(usize, usize)>, String, bool)> = names.iter().map(|at| ((0..columns[*at].cells.len()).map(|i| (*at, i)).collect(), format!("「{}」列", columns[*at].name), true)).collect();
        shapes.extend((0..rows).map(|i| (names.iter().filter(|at| i < columns[**at].cells.len()).map(|at| (*at, i)).collect(), row_name(&labels, i), false)));
        for (cells, name, down) in shapes {
            let texts: Vec<&str> = cells.iter().map(|(column, i)| columns[*column].cells[*i].trim()).collect();
            let values: Vec<Option<f64>> = texts.iter().map(|text| number(text).filter(|_| !text.contains(['e', 'E']))).collect();
            let mut numbers: Vec<f64> = values.iter().flatten().copied().collect();
            if numbers.len() < 4 { continue }
            numbers.sort_by(f64::total_cmp);
            let grain = grain(&texts.iter().zip(&values).filter(|(_, value)| value.is_some()).map(|(text, _)| text.to_string()).collect::<Vec<_>>());
            let (low, high) = (percentile(&numbers, 0.1), percentile(&numbers, 0.9));
            let digits = ((high - low) / grain(low.abs().max(high.abs())) + 1.0).log10();
            lines.push(Line { table, name, down, cells, texts, values: values.iter().map(|value| value.map(rounded)).collect(), digits });
        }
    }
    // Where each four values in a row stand: a run is looked for from every place two lines share four.
    let mut index: Ordered<[u64; 4], Vec<(usize, usize)>> = Ordered::new();
    for (k, line) in lines.iter().enumerate() {
        for (s, window) in line.values.windows(4).enumerate() {
            let Some(window) = window.iter().copied().collect::<Option<Vec<f64>>>() else { continue };
            if distinct(&window) >= 3 && !ladder(&window) { index.entry([window[0].to_bits(), window[1].to_bits(), window[2].to_bits(), window[3].to_bits()]).push((k, s)) }
        }
    }
    let mut runs: Ordered<(usize, usize, usize, usize), usize> = Ordered::new();
    // How far down each pair of lines, set against each other one way, a run already goes.
    let mut reached: HashMap<(usize, usize, isize), Vec<(usize, usize)>> = HashMap::new();
    for (_, spots) in &index.entries {
        // A plateau or grid value comes again everywhere.
        if spots.len() > PILE { continue }
        for (x, (ka, seed_a)) in spots.iter().enumerate() {
            for (kb, seed_b) in &spots[x + 1..] {
                let (a, b) = (&lines[*ka].values, &lines[*kb].values);
                let shift = *seed_a as isize - *seed_b as isize;
                if lines[*ka].table == lines[*kb].table || reached.get(&(*ka, *kb, shift)).is_some_and(|spans| spans.iter().any(|(from, to)| from <= seed_a && seed_a < to)) { continue }
                let (mut sa, mut sb) = (*seed_a, *seed_b);
                while sa > 0 && sb > 0 && a[sa - 1].is_some() && a[sa - 1] == b[sb - 1] { (sa, sb) = (sa - 1, sb - 1) }
                let mut length = 0;
                while sa + length < a.len() && sb + length < b.len() && a[sa + length].is_some() && a[sa + length] == b[sb + length] { length += 1 }
                *runs.entry((*ka, *kb, sa, sb)) = length;
                reached.entry((*ka, *kb, shift)).or_default().push((sa, sa + length));
            }
        }
    }
    let mut longest: Vec<&((usize, usize, usize, usize), usize)> = runs.entries.iter().collect();
    longest.sort_by_key(|(_, length)| Reverse(*length));
    let mut found: Ordered<(usize, usize), Vec<(usize, usize, usize, usize, usize)>> = Ordered::new();
    // A run along rows inside runs down columns already told is the same cells again.
    let mut shown: HashSet<(usize, usize, usize)> = HashSet::new();
    for ((ka, kb, sa, sb), length) in longest {
        let (a, b) = (&lines[*ka], &lines[*kb]);
        let run: Vec<f64> = a.values[*sa..sa + length].iter().flatten().copied().collect();
        // A sorted run (cluster ids 0, 0, 1, 1, 2 …) holds far less than its length.
        if (*length as f64) * a.digits.min(b.digits) < RUN_DIGITS || ladder(&run) || run.windows(2).all(|pair| pair[1] - pair[0] >= 0.0) || run.windows(2).all(|pair| pair[1] - pair[0] <= 0.0) { continue }
        // Values of six digits: the match of single values tells these.
        if a.texts[*sa..sa + length].iter().filter(|text| significant(text) >= 6 && !small_ratio(text)).count() >= 3 { continue }
        let cells: HashSet<(usize, usize, usize)> = a.cells[*sa..sa + length].iter().map(|(column, i)| (a.table, *column, *i)).chain(b.cells[*sb..sb + length].iter().map(|(column, i)| (b.table, *column, *i))).collect();
        if cells.is_subset(&shown) { continue }
        shown.extend(cells);
        found.entry((a.table, b.table)).push((*ka, *kb, *sa, *sb, *length));
    }
    // Where a run stands, as its file numbers the rows.
    let place = |line: &Line, start: usize, length: usize| {
        let sheet = &sheets[line.table];
        if line.down { return format!("{}{}", line.name, sheet.place.in_file(&format!("第 {}–{} 行", start + 1, start + length))) }
        format!("{} {} 至 {}", sheet.place.in_file(&line.name), sheet.columns[line.cells[start].0].name, sheet.columns[line.cells[start + length - 1].0].name)
    };
    let mut findings = vec![];
    for ((left, right), mut matches) in found.entries {
        matches.sort_by_key(|run| Reverse(run.4));
        let (left_label, right_label) = (sheets[left].label, sheets[right].label);
        let examples = matches.iter().take(3).map(|(ka, kb, sa, sb, n)| {
            let (a, b) = (&lines[*ka], &lines[*kb]);
            format!("{left_label} {} ↔ {right_label} {}：{}{}", place(a, *sa, *n), place(b, *sb, *n), a.texts[*sa..sa + (*n).min(6)].join("、"), if *n > 6 { "…" } else { "" })
        }).collect::<Vec<_>>().join("；");
        let sides = vec![
            Side { table: left, cells: matches.iter().flat_map(|(ka, _, sa, _, n)| lines[*ka].cells[*sa..sa + n].iter().copied()).collect(), whole: vec![] },
            Side { table: right, cells: matches.iter().flat_map(|(_, kb, _, sb, n)| lines[*kb].cells[*sb..sb + n].iter().copied()).collect(), whole: vec![] },
        ];
        findings.push(between(ACROSS, 60.0, format!("{left_label} ↔ {right_label}"), format!(
            "{} 段数值在两张表里按同样的顺序原样出现（最长 {} 个）。例如 {examples}。单个整数或一两位小数相同很常见，一整段按顺序相同就不是巧合。如果两图声称是同一批样本或共用对照，这是合理的重复展示，需要作者说明；否则是跨图复用。",
            matches.len(), matches[0].4), sides));
    }
    findings
}

/// A number to nine decimals, rounded as its exact value says; a zero is one zero whatever its sign.
fn rounded(value: f64) -> f64 {
    let value: f64 = format!("{value:.9}").parse().unwrap_or(value);
    if value == 0.0 { 0.0 } else { value }
}

/// The value a share `q` of sorted numbers lies under, between two of them where it falls between (numpy's
/// `percentile`, step for step: which end the last step is taken from changes the last digit).
fn percentile(sorted: &[f64], q: f64) -> f64 {
    let Some(last) = sorted.len().checked_sub(1) else { return f64::NAN };
    let at = last as f64 * q;
    if at >= last as f64 { return sorted[last] }
    let (below, part) = (at.floor() as usize, at - at.floor());
    let (a, b) = (sorted[below], sorted[below + 1]);
    if part >= 0.5 { b - (b - a) * (1.0 - part) } else { a + (b - a) * part }
}

// ---- rows that are another table's times one factor

/// A row of a table that can be another's multiple: its name as the file numbers it, a cell and a value for each
/// measured column (no value where the cell is not precise).
struct Row {
    table: usize,
    name: String,
    cells: Vec<(usize, usize)>,
    values: Vec<Option<f64>>,
}

/// A row of one table equal to a row of another times one constant (a DMSO row × 1.05 = the MMS row). Rows line
/// up by their measured columns in order. Candidates share the ratio of two neighbouring cells, which scaling
/// keeps, and are then checked cell by cell. A cell agreeing counts as much as its table's grain allows: 2^-ΔΔCt
/// values sit on a log2 ladder, so their ratios agree by chance. When most rows of both tables match, it is the
/// whole table converted or normalised: not told (after paperconan's scaled_row_reuse, MIT).
fn scaled_across(sheets: &[Sheet]) -> Vec<Finding> {
    let (mut rows, mut eligible, mut grains, mut spreads): (Vec<Row>, Vec<usize>, Vec<_>, Vec<f64>) = (vec![], vec![0; sheets.len()], vec![], vec![]);
    for (table, sheet) in sheets.iter().enumerate() {
        let columns = sheet.columns;
        let names = measured(columns);
        let labels = row_labels(columns);
        let texts: Vec<String> = names.iter().flat_map(|at| columns[*at].cells.iter()).filter(|cell| precise(cell).is_some()).cloned().collect();
        grains.push(grain(&texts));
        let mut logs: Vec<f64> = texts.iter().filter_map(|text| number(text)).map(|value| value.abs().ln()).collect();
        logs.sort_by(f64::total_cmp);
        spreads.push(if logs.is_empty() { 0.0 } else { percentile(&logs, 0.9) - percentile(&logs, 0.1) });
        for i in 0..names.iter().map(|at| columns[*at].cells.len()).max().unwrap_or(0) {
            let values: Vec<Option<f64>> = names.iter().map(|at| columns[*at].cells.get(i).and_then(|cell| precise(cell))).collect();
            if values.iter().flatten().count() < 3 { continue }
            rows.push(Row { table, name: sheet.place.in_file(&row_name(&labels, i)), cells: names.iter().map(|at| (*at, i)).collect(), values });
            eligible[table] += 1;
        }
    }
    // In log ratio, wider than any printing error `same_ratio` lets through.
    let width = 1e-5;
    let mut buckets: HashMap<(usize, bool, i64), Vec<usize>> = HashMap::new();
    for (k, row) in rows.iter().enumerate() {
        for (c, pair) in row.values.windows(2).enumerate() {
            let (Some(first), Some(next)) = (pair[0], pair[1]) else { continue };
            let ratio = next / first;
            buckets.entry((c, ratio > 0.0, (ratio.abs().ln() / width).floor() as i64)).or_default().push(k);
        }
    }
    let mut candidates: BTreeSet<(usize, usize)> = BTreeSet::new();
    for ((c, sign, bucket), members) in &buckets {
        // One bucket up; the one below looks up at this one.
        let near: Vec<usize> = members.iter().chain(buckets.get(&(*c, *sign, bucket + 1)).into_iter().flatten()).copied().collect();
        // A constant pair of columns: no row is special.
        if near.len() > 50 { continue }
        candidates.extend(members.iter().flat_map(|x| near.iter().map(move |y| (*x.min(y), *x.max(y)))).filter(|(x, y)| rows[*x].table != rows[*y].table));
    }
    let mut found: Ordered<(usize, usize), Vec<(usize, usize, f64, Vec<usize>)>> = Ordered::new();
    let tried = (rows.len() * rows.len().saturating_sub(1)) as f64 / 2.0;
    for (x, y) in candidates {
        let (a, b) = (&rows[x], &rows[y]);
        let ratios: Vec<(usize, f64)> = a.values.iter().zip(&b.values).enumerate().filter_map(|(k, (va, vb))| Some((k, (*vb)? / (*va)?))).collect();
        // The cells that agree on one ratio, as many as do; the first such set where two are as large.
        let mut same: Vec<usize> = vec![];
        for (_, ratio) in &ratios {
            let agreeing: Vec<usize> = ratios.iter().filter(|(_, other)| same_ratio(*other, *ratio)).map(|(k, _)| *k).collect();
            if agreeing.len() > same.len() { same = agreeing }
        }
        let Some((_, ratio)) = ratios.iter().find(|(k, _)| same.first() == Some(k)).copied() else { continue };
        let fraction = ratio.abs().log10().rem_euclid(1.0);
        // Three different values each side: a constant row times k matches any row with three equal cells.
        let pairs: Vec<(f64, f64)> = same.iter().filter_map(|k| Some((a.values[*k]?, b.values[*k]?))).collect();
        let different = distinct(&pairs.iter().map(|pair| pair.0).collect::<Vec<_>>()).min(distinct(&pairs.iter().map(|pair| pair.1).collect::<Vec<_>>()));
        // Powers of ten are units.
        if different < 3 || (ratio - 1.0).abs() <= 1e-6 || fraction.min(1.0 - fraction) <= 1e-6 { continue }
        // Each further cell agrees by chance about as often as one grain of both values in the spread of the tables.
        let grain = mean(&pairs.iter().map(|(va, vb)| grains[a.table](*va) / va.abs() + grains[b.table](*vb) / vb.abs()).collect::<Vec<_>>());
        let chance = (grain / spreads[a.table].max(spreads[b.table]).max(1e-12)).min(1.0);
        if tried * chance.powf((same.len() - 1) as f64) < 1e-4 { found.entry((a.table, b.table)).push((x, y, ratio, same)) }
    }
    let mut findings = vec![];
    for ((left, right), matches) in &found.entries {
        // The whole table converted or normalised.
        let matched = |right: bool| matches.iter().map(|(x, y, _, _)| if right { *y } else { *x }).collect::<HashSet<_>>().len() as f64;
        if matched(false) >= 0.8 * eligible[*left] as f64 && matched(true) >= 0.8 * eligible[*right] as f64 { continue }
        let (left_label, right_label) = (sheets[*left].label, sheets[*right].label);
        let examples = matches.iter().take(3).map(|(x, y, ratio, same)| format!("{left_label} {} × {} = {right_label} {}（{} 格）", rows[*x].name, general(*ratio), rows[*y].name, same.len())).collect::<Vec<_>>().join("；");
        let sides = vec![
            Side { table: *left, cells: matches.iter().flat_map(|(x, _, _, same)| same.iter().map(|k| rows[*x].cells[*k])).collect(), whole: vec![] },
            Side { table: *right, cells: matches.iter().flat_map(|(_, y, _, same)| same.iter().map(|k| rows[*y].cells[*k])).collect(), whole: vec![] },
        ];
        findings.push(between(ACROSS, 85.0, format!("{left_label} ↔ {right_label}"), format!(
            "{} 对行在两张表之间逐格成同一倍数：{examples}。不同处理的数据不会逐格按同一比例对应，像是把一张表的数据乘系数当成另一组。", matches.len()), sides));
    }
    findings
}

// shared with copies.rs
/// Whether two ratios are one, as near as printed values tell.
fn same_ratio(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6 * a.abs().max(b.abs())
}

/// The mean, added up as numpy adds (eight sums side by side, halves of a long list apart), so that the last
/// digit is numpy's.
fn mean(values: &[f64]) -> f64 {
    fn sum(values: &[f64]) -> f64 {
        if values.len() < 8 { return values.iter().fold(0.0, |sum, value| sum + value) }
        if values.len() > 128 {
            let half = values.len() / 2 - (values.len() / 2) % 8;
            return sum(&values[..half]) + sum(&values[half..]);
        }
        let mut sums = [0.0; 8];
        sums.copy_from_slice(&values[..8]);
        let whole = values.len() - values.len() % 8;
        for eight in values[8..whole].as_chunks::<8>().0 {
            for (sum, value) in sums.iter_mut().zip(eight) { *sum += value }
        }
        values[whole..].iter().fold(((sums[0] + sums[1]) + (sums[2] + sums[3])) + ((sums[4] + sums[5]) + (sums[6] + sums[7])), |sum, value| sum + value)
    }
    sum(values) / values.len() as f64
}

// shared with copies.rs
/// A number in six significant digits at most, as C's `%.6g` writes it: 1.05, 123457, 1.23457e+06.
fn general(value: f64) -> String {
    let written = format!("{value:.5e}");
    let Some((mantissa, exponent)) = written.split_once('e').and_then(|(mantissa, exponent)| Some((mantissa, exponent.parse::<i32>().ok()?))) else { return written };
    let bare = |digits: &str| if digits.contains('.') { digits.trim_end_matches('0').trim_end_matches('.').to_string() } else { digits.to_string() };
    let after = (5 - exponent).max(0) as usize;
    if (-4..6).contains(&exponent) { return bare(&format!("{value:.after$}")) }
    format!("{}e{}{:02}", bare(mantissa), if exponent < 0 { '-' } else { '+' }, exponent.abs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audit::sheet::tables_of;

    /// What is found between tables given by name and columns, none with a place in a file.
    fn across(tables: &[(&str, Vec<Column>)]) -> Vec<Finding> {
        let place = Place::default();
        cross_sheet_test(&tables.iter().map(|(label, columns)| Sheet { label, columns, place: &place }).collect::<Vec<_>>())
    }

    fn held(name: &str, cells: Vec<String>) -> Column {
        Column { name: name.to_string(), cells }
    }

    /// Numbers for the tables of the tests: the same from run to run.
    struct Dice(u64);

    impl Dice {
        fn below(&mut self, n: u64) -> u64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 33) % n
        }

        /// Readings between `low` and `high` written with `places` decimals, likelier near the middle (four draws added).
        fn readings(&mut self, n: usize, low: u64, high: u64, places: u32) -> Vec<String> {
            let unit = 10u64.pow(places);
            (0..n).map(|_| {
                let value = low * unit + (0..4).map(|_| self.below((high - low) * unit / 4)).sum::<u64>();
                format!("{}.{:0width$}", value / unit, value % unit, width = places as usize)
            }).collect()
        }

        /// Ten columns of independent readings around 100.
        fn independent(&mut self, places: u32, rows: usize) -> Vec<Column> {
            (0..10).map(|c| held(&format!("m{c}"), self.readings(rows, 40, 160, places))).collect()
        }
    }

    fn side(table: usize, column: usize, rows: std::ops::Range<usize>) -> Side {
        Side { table, cells: rows.map(|i| (column, i)).collect(), whole: vec![] }
    }

    #[test]
    fn reuse_between_tables_is_found_and_ratios_are_not() {
        let fig1 = vec![Column::new("WT", &["0.902304738006", "1.0155225125", "1.22735751927", "3.053435"])];
        // Digits edited; 3.053435 is 400/131.
        let fig9 = vec![Column::new("comp", &["0.952304738006", "1.1155225125", "1.12735751927", "3.053435"])];
        // The same control shown again.
        let fig4 = vec![Column::new("WT", &["0.902304738006", "1.0155225125", "1.22735751927", "9.9"])];
        let found = across(&[("Fig1", fig1), ("Fig9", fig9), ("Fig4", fig4)]);
        assert_eq!(found.iter().map(|f| (f.kind.as_str(), f.target.as_str(), f.score)).collect::<Vec<_>>(), vec![("copied_across_sheets", "Fig1 ↔ Fig9", 80.0), ("copied_across_sheets", "Fig9 ↔ Fig4", 80.0), ("copied_across_sheets", "Fig1 ↔ Fig4", 60.0)]);
        assert_eq!(found[0].detail, "3 对数值末尾 6 位以上相同、只差一个短小数（复制后改了数字），例如：WT 第 1 行 0.902304738006 ↔ comp 第 1 行 0.952304738006；WT 第 2 行 1.0155225125 ↔ comp 第 2 行 1.1155225125；WT 第 3 行 1.22735751927 ↔ comp 第 3 行 1.12735751927。");
        assert_eq!(found[2].detail, "3 个高精度数值在两张表里完全相同，例如：WT 第 1 行 0.902304738006 ↔ WT 第 1 行 0.902304738006；WT 第 2 行 1.0155225125 ↔ WT 第 2 行 1.0155225125；WT 第 3 行 1.22735751927 ↔ WT 第 3 行 1.22735751927。如果两图声称是同一批对照，这是合理的重复展示，需要作者说明；否则是跨图复用。");
        assert!(found.iter().all(|f| !f.detail.contains("3.053435") && f.cells.is_empty() && f.whole.is_empty()));
        assert_eq!((&found[1].sides, &found[2].sides), (&vec![side(1, 0, 0..3), side(2, 0, 0..3)], &vec![side(0, 0, 0..3), side(2, 0, 0..3)]));
    }

    #[test]
    fn runs_and_scaled_rows_shared_between_tables() {
        let fig1 = vec![Column::new("Vehicle", &["220", "188", "122", "166", "128", "166", "205"]), Column::new("Drug", &["723", "853", "824", "580", "1424", "616", "1020"]), Column::new("Day", &["0", "3", "6", "9", "12", "15", "18"])];
        let fig4 = vec![Column::new("Control", &["624", "729", "220", "188", "122", "166", "128", "166"]), Column::new("Drug", &["1482", "361", "985", "697", "1044", "1157", "561", "1041"]), Column::new("Day", &["0", "3", "6", "9", "12", "15", "18", "21"])];
        // The volumes, not the day axis both have.
        let found = across(&[("Fig1", fig1.clone()), ("Fig4", fig4.clone())]);
        assert_eq!(found.iter().map(|f| (f.kind.as_str(), f.target.as_str(), f.score)).collect::<Vec<_>>(), vec![("copied_across_sheets", "Fig1 ↔ Fig4", 60.0)]);
        assert_eq!(found[0].detail, "1 段数值在两张表里按同样的顺序原样出现（最长 6 个）。例如 Fig1 「Vehicle」列第 1–6 行 ↔ Fig4 「Control」列第 3–8 行：220、188、122、166、128、166。单个整数或一两位小数相同很常见，一整段按顺序相同就不是巧合。如果两图声称是同一批样本或共用对照，这是合理的重复展示，需要作者说明；否则是跨图复用。");
        assert_eq!(found[0].sides, vec![side(0, 0, 0..6), side(1, 0, 2..8)]);
        // The rows as each file numbers them: one table from its third row, the other stored a group to a row.
        let (below, sideways) = (Place { along: (3..10).map(|n| n.to_string()).collect(), ..Default::default() }, Place { sideways: true, along: "BCDEFGHI".chars().map(String::from).collect(), ..Default::default() });
        let placed = cross_sheet_test(&[Sheet { label: "Fig1", columns: &fig1, place: &below }, Sheet { label: "Fig4", columns: &fig4, place: &sideways }]);
        assert!(placed[0].detail.contains("Fig1 「Vehicle」列第 3–8 行 ↔ Fig4 「Control」列第 D–I 列：220"), "{}", placed[0].detail);

        let group = Column::new("Group", &["a", "b", "c"]);
        let table = |rows: [[&str; 6]; 3]| std::iter::once(group.clone()).chain((0..6).map(|k| Column::new(&format!("t{k}"), &[rows[0][k], rows[1][k], rows[2][k]]))).collect::<Vec<_>>();
        let rows = [["1983.7790", "1413.8339", "7801.5308", "1071.1664", "8830.1405", "7616.0242"], ["7281.6877", "1384.6679", "2659.5141", "7798.9250", "4459.9585", "6019.7435"], ["1978.2592", "2490.6905", "4978.1433", "7075.7326", "5318.8576", "1855.0406"]];
        // Row b of MMS is row b of DMSO times 1.05.
        let mms = [["7929.4886", "2117.2713", "4517.2621", "5694.7958", "3553.1960", "4344.4333"], ["7645.772085", "1453.901295", "2792.489805", "8188.871250", "4682.956425", "6320.730675"], ["8095.7159", "4633.0856", "5313.9769", "8763.9132", "3207.8651", "8158.3215"]];
        let found = across(&[("DMSO", table(rows)), ("MMS", table(mms))]);
        assert_eq!(found.iter().map(|f| (f.kind.as_str(), f.target.as_str(), f.score)).collect::<Vec<_>>(), vec![("copied_across_sheets", "DMSO ↔ MMS", 85.0)]);
        assert_eq!(found[0].detail, "1 对行在两张表之间逐格成同一倍数：DMSO 「b」 × 1.05 = MMS 「b」（6 格）。不同处理的数据不会逐格按同一比例对应，像是把一张表的数据乘系数当成另一组。");
        assert_eq!(found[0].sides, (0..2).map(|table| Side { table, cells: (1..7).map(|column| (column, 1)).collect(), whole: vec![] }).collect::<Vec<_>>());
        // The whole table divided by one number is a table normalised, not a row reused.
        let normalised = rows.map(|row| row.map(|cell| format!("{:.9}", cell.parse::<f64>().unwrap() / 2345.6)));
        assert_eq!(across(&[("raw", table(rows)), ("normalised", table(normalised.each_ref().map(|row| row.each_ref().map(|cell| cell.as_str()))))]), vec![]);
    }

    #[test]
    fn tables_under_one_name_are_still_compared() {
        let mut dice = Dice(11);
        let shared = dice.readings(8, 1, 9, 6);
        let mut table = || vec![held("x", shared.clone()), held("y", dice.readings(8, 1, 9, 6))];
        let (first, second) = (table(), table());
        let found = across(&[("fig1/data.csv · data", first.clone()), ("fig2/data.csv · data", second.clone())]);
        assert_eq!(found.iter().map(|f| (f.target.as_str(), f.score, &f.sides)).collect::<Vec<_>>(), vec![("fig1/data.csv · data ↔ fig2/data.csv · data", 60.0, &vec![side(0, 0, 0..8), side(1, 0, 0..8)])]);
        assert!(found[0].detail.starts_with("8 个高精度数值在两张表里完全相同，例如：x 第 1 行 4.819698 ↔ x 第 1 行 4.819698；"), "{}", found[0].detail);
        // Two tables are two tables whatever they are called: a table is known by its place in the list.
        let found = across(&[("data.csv · data", first), ("data.csv · data", second)]);
        assert_eq!(found.iter().map(|f| (f.target.as_str(), &f.sides)).collect::<Vec<_>>(), vec![("data.csv · data ↔ data.csv · data", &vec![side(0, 0, 0..8), side(1, 0, 0..8)])]);
    }

    #[test]
    fn adc_steps_and_long_tables_stay_quiet_and_fast() {
        // Raw 16-bit instrument output (Nature 10.1038/s41586-026-10361-6, 5000 rows × 100 columns a sheet): values
        // on k × 3.0517578 meet by chance, and pairing every two cells never ended.
        let mut dice = Dice(7);
        let mut step = |n: usize| (0..n).map(|_| general((dice.below(45) as f64 - 5.0) * 100.0 / 32768.0)).collect::<Vec<_>>();
        let columns: Vec<Column> = (0..20).map(|c| held(&format!("well {c}"), step(3000))).collect();
        let other = vec![held("well 0", step(3000))];
        assert!(columns[0].cells.iter().any(|cell| cell == "0.00915527") && piled(&columns[0].cells));
        let start = std::time::Instant::now();
        assert_eq!(across(&[("Fig.2h", columns), ("Fig.3j", other)]), vec![]);
        assert!(start.elapsed().as_secs() < 30);
    }

    #[test]
    fn zeros_at_the_end_are_no_shared_tail() {
        assert_eq!(across(&[("F1", vec![Column::new("x", &["1500000.0", "2500000.0", "3712345.6"])]), ("F2", vec![Column::new("y", &["3500000.0", "4500000.0", "9987654.3"])])]), vec![]);
        assert_eq!((tail_key("12.345000", 6), tail_key("12.345000", 4), tail_key("100.00", 4), tail_key("-2500.0", 4)), (None, Some((6, 3, "2345".to_string())), None, None));
        assert_eq!((tail_key("0.902304738006", 6), tail_key("77.902900", 6), tail_key("", 4)), (Some((12, 0, "738006".to_string())), Some((6, 2, "779029".to_string())), None));
    }

    #[test]
    fn what_two_long_tables_share_by_chance_is_no_reuse() {
        let mut dice = Dice(5);
        // Equal values by the dozen, and shared tails by the hundred: what chance gives tables of this size.
        assert_eq!(across(&[("A", dice.independent(4, 300)), ("B", dice.independent(4, 300))]), vec![]);
        assert_eq!(across(&[("A", dice.independent(6, 2000)), ("B", dice.independent(6, 2000))]), vec![]);
        // Twelve of them carried over, the front digits changed or not, are still found among a thousand.
        let (a, mut b) = (dice.independent(6, 100), dice.independent(6, 100));
        b[3].cells[40..52].clone_from_slice(&a[7].cells[60..72]);
        let found = across(&[("A", a.clone()), ("B", b.clone())]);
        assert_eq!(found.iter().map(|f| (f.score, &f.sides)).collect::<Vec<_>>(), vec![(60.0, &vec![side(0, 7, 60..72), side(1, 3, 40..52)])]);
        assert!(found[0].detail.starts_with("12 个高精度数值"), "{}", found[0].detail);
        for (cell, from) in b[3].cells[40..52].iter_mut().zip(&a[7].cells[60..72]) {
            let (whole, part) = from.split_once('.').unwrap();
            *cell = format!("{}.{part}", whole.parse::<u32>().unwrap() + 30);
        }
        let found = across(&[("A", a), ("B", b)]);
        assert_eq!(found.iter().map(|f| (f.score, &f.sides)).collect::<Vec<_>>(), vec![(80.0, &vec![side(0, 7, 60..72), side(1, 3, 40..52)])]);
        assert!(found[0].detail.starts_with("12 对数值末尾 6 位以上相同"), "{}", found[0].detail);
    }

    #[test]
    fn the_same_values_are_counted_as_values() {
        // One value, four pairs of cells.
        assert_eq!(across(&[("Fig1", vec![Column::new("x", &["0.123456789", "0.123456789", "5.5", "6.5"])]), ("Fig2", vec![Column::new("y", &["0.123456789", "0.123456789", "7.5", "8.5"])])]), vec![]);
        let found = across(&[("Fig1", vec![Column::new("x", &["0.902304738", "1.015522512", "1.227357519", "0.902304738"])]), ("Fig2", vec![Column::new("y", &["0.902304738", "1.015522512", "1.227357519"])])]);
        assert_eq!(found.len(), 1);
        assert!(found[0].detail.starts_with("3 个高精度数值") && found[0].detail.matches("0.902304738 ↔").count() == 1, "{}", found[0].detail);
        // Every pair of cells is marked, the cell that is in two pairs twice.
        assert_eq!(found[0].sides, vec![Side { table: 0, cells: vec![(0, 0), (0, 3), (0, 1), (0, 2)], whole: vec![] }, Side { table: 1, cells: vec![(0, 0), (0, 0), (0, 1), (0, 2)], whole: vec![] }]);
    }

    #[test]
    fn a_cell_out_of_range_is_a_missing_value_and_the_tables_are_still_compared() {
        let mut dice = Dice(9);
        let (a, mut b, mut c) = (dice.readings(12, 100, 900, 4), dice.readings(12, 100, 900, 4), dice.readings(12, 100, 900, 4));
        b[2..6].clone_from_slice(&a[2..6]);
        for sentinel in ["1e30", "1.7976931348623157e308", "-1.7976931348623157e308", "12345678901234567890123456789", "NaN", "inf"] {
            c[8] = sentinel.to_string();
            let found = across(&[("x", vec![held("a", a.clone()), held("c", c.clone())]), ("y", vec![held("b", b.clone())])]);
            assert_eq!(found.iter().map(|f| (f.target.as_str(), f.score, &f.sides)).collect::<Vec<_>>(), vec![("x ↔ y", 60.0, &vec![side(0, 0, 2..6), side(1, 0, 2..6)])], "{sentinel}");
        }
    }

    #[test]
    fn a_control_shown_in_another_figure_is_found_and_a_scaled_column_is_not() {
        let mut dice = Dice(3);
        let wt = dice.readings(8, 9, 15, 2);
        let sheet = |name: &str, columns: [(&str, &Vec<String>); 2]| {
            let rows = std::iter::once(columns.iter().map(|(name, _)| name.to_string()).collect()).chain((0..8).map(|i| columns.iter().map(|(_, cells)| cells[i].clone()).collect())).collect();
            tables_of(name, rows).remove(0)
        };
        let both = |ctrl: &Vec<String>, dice: &mut Dice| {
            let tables = [sheet("Fig 1", [("WT", &wt), ("KO", &dice.readings(8, 6, 12, 2))]), sheet("Fig 4", [("Ctrl", ctrl), ("Treat", &dice.readings(8, 12, 18, 2))])];
            cross_sheet_test(&tables.iter().map(|table| Sheet { label: &table.name, columns: &table.columns, place: &table.place }).collect::<Vec<_>>())
        };
        let reused = both(&wt, &mut dice);
        assert_eq!(reused.iter().map(|f| (f.kind.as_str(), f.target.as_str(), &f.sides)).collect::<Vec<_>>(), vec![("copied_across_sheets", "Fig 1 ↔ Fig 4", &vec![side(0, 0, 0..8), side(1, 0, 0..8)])]);
        // Two decimals are too few for the match of single values: it is the run that tells, by the file's rows.
        assert!(reused[0].detail.starts_with("1 段数值在两张表里按同样的顺序原样出现（最长 8 个）。例如 Fig 1 「WT」列第 2–9 行 ↔ Fig 4 「Ctrl」列第 2–9 行：11.25、10.37、10.53、12.38、11.71、12.08…。"), "{}", reused[0].detail);
        // A known limit: rows are held against rows times a factor, columns are not.
        let scaled: Vec<String> = wt.iter().map(|cell| format!("{:.2}", cell.parse::<f64>().unwrap() * 1.08)).collect();
        assert_eq!(both(&scaled, &mut dice), vec![]);
    }

    #[test]
    fn counts_rounded_to_fives_in_one_table_only() {
        let mut dice = Dice(4);
        // Instrument counts, a group to a row of the sheet.
        let mut raw = |fives: bool| (0..15).map(|_| 1_000_000 + dice.below(5_000_000)).map(|count| if fives { count / 5 * 5 } else { count }.to_string()).collect::<Vec<_>>();
        let mut sheet = |name: &str, fives: bool| tables_of(name, ["WT Mock", "mut Mock"].iter().map(|group| std::iter::once(group.to_string()).chain(raw(fives)).collect()).collect()).remove(0);
        let tables = [sheet("9k", true), sheet("9j", false)];
        assert_eq!(tables[0].columns.iter().map(|column| (column.name.as_str(), column.cells.len())).collect::<Vec<_>>(), vec![("WT Mock", 15), ("mut Mock", 15)]);
        let found = cross_sheet_test(&tables.iter().map(|table| Sheet { label: &table.name, columns: &table.columns, place: &table.place }).collect::<Vec<_>>());
        assert_eq!(found.iter().map(|f| (f.kind.as_str(), f.target.as_str(), f.score)).collect::<Vec<_>>(), vec![("rounding", "9k ↔ 9j", 55.0)]);
        assert_eq!(found[0].detail, "9k 的 mut Mock、WT Mock 列全是 5 的倍数，而 9j 的同名列只有 0%–33% 是。同一测量在两张表里的取整或换算方式不同；若是换算（例如乘 5），应当整批一致，需要说明两批数据的来源。");
        assert_eq!(found[0].sides, (0..2).map(|table| Side { table, cells: vec![], whole: vec![0, 1] }).collect::<Vec<_>>());
        // Names are one whatever their case and spaces; the table that is all fives is named first, wherever it stands.
        let (honest, fives) = (vec![held("WT  mock", raw(false)), held("Mut Mock", raw(false))], vec![held("WT Mock", raw(true)), held("mut Mock", raw(true)), held("n", vec!["1".into()])]);
        let found = across(&[("9j", honest), ("9k", fives)]);
        assert_eq!(found.iter().map(|f| (f.kind.as_str(), f.target.as_str(), &f.sides)).collect::<Vec<_>>(), vec![("rounding", "9k ↔ 9j", &vec![Side { table: 1, cells: vec![], whole: vec![0, 1] }, Side { table: 0, cells: vec![], whole: vec![0, 1] }])]);
        assert!(found[0].detail.starts_with("9k 的 mut Mock、WT Mock 列全是 5 的倍数"), "{}", found[0].detail);
        let counts: Vec<String> = [1000, 1005, 1010, 1015, 1020, 1025, 1030, 1035, 1040, 1041].iter().map(|n| n.to_string()).chain(["x", "12", "999.5"].map(String::from)).collect();
        assert_eq!(granularity(&[held("a", counts), held("b", vec!["1000".to_string(); 9])]), vec![(0, 0.9)]);
    }

    #[test]
    fn numbers_are_worked_out_and_written_as_the_reference_does() {
        let written: Vec<String> = [1.05, 1.0499999, 123456.7, 1234567.0, 0.000123456789, 0.0000123456789, -2.5, 1e-5, 100000.0, 999999.5, 9.9999995, 0.5, 1.0 / 3.0, 1e22, 12345678.9, 0.0].iter().map(|value| general(*value)).collect();
        assert_eq!(written, ["1.05", "1.05", "123457", "1.23457e+06", "0.000123457", "1.23457e-05", "-2.5", "1e-05", "100000", "1e+06", "10", "0.5", "0.333333", "1e+22", "1.23457e+07", "0"]);
        // A half goes to the even digit, in a share written as a percentage and in a value kept to nine decimals.
        assert_eq!(format!("{:.0}% {:.0}% {:.0}% {:.0}%", 0.125 * 100.0, 0.375 * 100.0, 0.625 * 100.0, 2.0 / 3.0 * 100.0), "12% 38% 62% 67%");
        assert_eq!([0.1234567894999, 2.5e-10, -4e-10, 123456.7890123456, 220.0].map(rounded), [0.123456789, 0.0, 0.0, 123456.789012346, 220.0]);
        assert!(rounded(-4e-10).is_sign_positive());
        assert!((0..=22).all(|places| 10f64.powi(-places) == format!("1e-{places}").parse::<f64>().unwrap()));
        let sorted = [0.1, 0.7, 1.3, 2.9, 3.1, 4.7, 5.3, 6.9, 7.1, 8.3, 9.7];
        assert_eq!((percentile(&sorted, 0.1), percentile(&sorted, 0.9), percentile(&[3.5], 0.9)), (0.7, 8.3, 3.5));
        assert_eq!((percentile(&[122.0, 128.0, 166.0, 166.0, 188.0, 205.0, 220.0], 0.1), percentile(&[122.0, 128.0, 166.0, 166.0, 188.0, 205.0, 220.0], 0.9)), (125.6, 211.0));
        let values: Vec<f64> = (1..20).map(|k| 0.1 * k as f64 + 1.0 / 3.0).collect();
        assert_eq!((mean(&values), mean(&values[..5])), (1.3333333333333335, 0.6333333333333334));
        assert_eq!(mean(&(1..300).map(|k| 1.0 / (k as f64 + 0.37)).collect::<Vec<_>>()), 0.019384442203873795);
        // Within 500 printed steps, the same number of decimals: 100.0 and 100.02 each meet three of the other's four.
        let (left, right) = (HashMap::from([(4, vec![100.0, 100.02, 250.5]), (2, vec![1.25])]), HashMap::from([(4, vec![100.01, 100.05, 100.0501, 300.0]), (2, vec![6.25, 6.26]), (0, vec![5.0])]));
        assert_eq!(near_values(&left, &right), 6);
        assert!(same_ratio(1.05, 1.0500005) && !same_ratio(1.05, 1.0501));
    }
}
