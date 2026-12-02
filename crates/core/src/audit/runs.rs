//! Exact sequences within a table, low precision and shifted copies included: a run of values that stands twice,
//! rows that differ by one constant, and a long column whose noise is one block laid end to end.
//!
//! These are leads for a person to look at, not estimates of a chance: the digits a ratio is printed with do not
//! measure what it tells, and sorted measurements want other guards than unrelated continuous readings.

use super::cells::{Column, Dec, Finding, Place, design, grain, is_label, ladder, measured, number, piled, row_labels, sorted};
use super::copies::ROW_PAIRS;
use regex::Regex;
use std::cell::OnceCell;
use std::cmp::{Ordering, Reverse};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::Hash;
use std::sync::LazyLock;

/// Cells past which a table is not searched for runs.
const MAX_CELLS: usize = 200_000;
/// Places past which a stretch of four values is a pattern of the table, not a seed to grow a run from.
const MAX_SEED_OCCURRENCES: usize = 40;
/// The rows a constant apart are looked for in small tables only.
const ROW_OFFSET_ROWS: usize = 200;

/// What a check of a table came to: its findings, and what it has to say of what it did not do.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub findings: Vec<Finding>,
    pub notes: Vec<String>,
}

/// Nothing found, and one thing to say.
fn said(note: String) -> Found {
    Found { findings: vec![], notes: vec![note] }
}

/// A column the checks of rows and runs read: numbers in it, and neither words, nor by its name a variable of
/// the design, an id or a position.
fn read(column: &Column) -> bool {
    static DESIGN_COLUMN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(?:blocks?|plants?|index|ids?|sample[_ ]?id|base|positions?|coordinates?)($|[\s_(])").unwrap());
    !design(&column.name) && !DESIGN_COLUMN.is_match(column.name.trim()) && !is_label(&column.cells) && column.cells.iter().any(|cell| number(cell).is_some())
}

/// A map that keeps its keys in the order they came: what is found is said in the order the table gives it.
struct Ordered<K, V> {
    at: HashMap<K, usize>,
    items: Vec<(K, V)>,
}

impl<K: Hash + Eq + Clone, V: Default> Ordered<K, V> {
    fn new() -> Ordered<K, V> {
        Ordered { at: HashMap::new(), items: vec![] }
    }

    fn entry(&mut self, key: K) -> &mut V {
        let at = *self.at.entry(key.clone()).or_insert_with(|| {
            self.items.push((key, V::default()));
            self.items.len() - 1
        });
        &mut self.items[at].1
    }
}

// ---- rows a constant apart

/// An exact fraction in lowest terms, its denominator positive: what a printed value is, and the ratio of two
/// small counts it may stand for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Ratio {
    top: i128,
    bottom: i128,
}

fn gcd(a: i128, b: i128) -> i128 {
    let (mut a, mut b) = (a.abs(), b.abs());
    while b != 0 { (a, b) = (b, a % b) }
    a
}

impl Ratio {
    fn new(top: i128, bottom: i128) -> Ratio {
        let shared = gcd(top, bottom).max(1);
        Ratio { top: top / shared, bottom: bottom / shared }
    }

    /// A printed value as it stands, digit for digit. `Dec::read` gives no more than 30 places.
    fn of(value: Dec) -> Ratio {
        Ratio::new(value.digits, 10i128.pow(value.scale))
    }

    /// The fraction nearest to this one whose denominator is at most `most` (continued fractions, step for step
    /// as Python's `Fraction.limit_denominator`; of two equally near, the one of the last whole step).
    fn limited(self, most: i128) -> Ratio {
        if self.bottom <= most { return self }
        let (mut p0, mut q0, mut p1, mut q1) = (0i128, 1i128, 1i128, 0i128);
        let (mut n, mut d) = (self.top, self.bottom);
        loop {
            let a = n.div_euclid(d);
            let q2 = q0 + a * q1;
            if q2 > most { break }
            (p0, q0, p1, q1) = (p1, q1, p0 + a * p1, q2);
            (n, d) = (d, n - a * d);
        }
        let k = (most - q0) / q1;
        if 2 * d * (q0 + k * q1) <= self.bottom { Ratio { top: p1, bottom: q1 } } else { Ratio { top: p0 + k * p1, bottom: q0 + k * q1 } }
    }

    /// None where the numbers are past what 128 bits hold: two such values are not said to be a constant apart.
    fn minus(self, other: Ratio) -> Option<Ratio> {
        let shared = gcd(self.bottom, other.bottom).max(1);
        let top = self.top.checked_mul(other.bottom / shared)?.checked_sub(other.top.checked_mul(self.bottom / shared)?)?;
        Some(Ratio::new(top, self.bottom.checked_mul(other.bottom / shared)?))
    }

    fn abs(self) -> Ratio {
        Ratio { top: self.top.abs(), bottom: self.bottom }
    }

    fn value(self) -> f64 {
        self.top as f64 / self.bottom as f64
    }

    /// Whether this is no more than `other`; `other` need not be in lowest terms.
    fn at_most(self, other: Ratio) -> bool {
        match (self.top.checked_mul(other.bottom), other.top.checked_mul(self.bottom)) {
            (Some(left), Some(right)) => left <= right,
            _ => self.value() <= other.value(),
        }
    }

    /// How far a printed value is from the fraction read into it, when that is within 0.6 of a unit of its last
    /// printed place: the rounding of a print can hide that much and no more.
    fn hidden(self, near: Ratio, printed: Dec) -> Option<Ratio> {
        let gap = self.minus(near)?.abs();
        gap.at_most(Ratio { top: 6, bottom: 10i128.pow(printed.scale + 1) }).then_some(gap)
    }
}

impl std::fmt::Display for Ratio {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        if self.bottom == 1 { write!(f, "{}", self.top) } else { write!(f, "{}/{}", self.top, self.bottom) }
    }
}

/// A cell as an exact number, a ratio of small counts read into it only within the rounding of its print. The
/// cap by the value's size keeps a coarse decimal from hiding a real difference; every other number stays the
/// decimal it is written as. This is no test of equality to six places.
fn printed_fraction(text: &str) -> Option<Ratio> {
    let value = Dec::read(text)?;
    let exact = Ratio::of(value);
    let near = exact.limited(1000);
    let close = exact.hidden(near, value).is_some_and(|gap| match exact.bottom.checked_mul(10i128.pow(10)) {
        Some(bottom) => gap.at_most(Ratio { top: exact.top.abs().max(exact.bottom), bottom }),
        None => gap.value() <= 1e-10 * exact.value().abs().max(1.0),
    });
    Some(if close { near } else { exact })
}

/// A column's letters as its place from the left: A is 0, Z is 25, AA is 26.
fn column_index(letters: &str) -> i64 {
    letters.to_uppercase().chars().fold(0, |index, letter| index * 26 + letter as i64 - 64) - 1
}

/// A number written with at most `digits` significant digits, as C's `%g` writes it.
fn general(value: f64, digits: usize) -> String {
    if value == 0.0 { return "0".to_string() }
    let written = format!("{:.*e}", digits.saturating_sub(1), value);
    let (mantissa, power) = written.split_once('e').unwrap_or((&written, "0"));
    let power: i32 = power.parse().unwrap_or(0);
    let short = |text: &str| if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.').to_string() } else { text.to_string() };
    if power < -4 || power >= digits as i32 { return format!("{}e{}{:02}", short(mantissa), if power < 0 { '-' } else { '+' }, power.abs()) }
    short(&format!("{:.*}", (digits as i32 - 1 - power).max(0) as usize, value))
}

/// Small row vectors that differ by one constant: weak arithmetic leads. Three observations made from counts can
/// meet by chance, so these findings weigh little and claim neither a chance nor that the samples were paired.
/// `labels` are the row names of the whole table, when `columns` is one region of it.
pub fn row_offset_test(columns: &[Column], place: &Place, labels: Option<&[String]>) -> Found {
    let names: Vec<usize> = (0..columns.len()).filter(|at| read(&columns[*at])).collect();
    if !place.sideways && (!place.along.is_empty() || !place.across.is_empty()) {
        // Columns that stand side by side in the file are one region; a column the file has between two parts them.
        let mut groups: Vec<Vec<usize>> = vec![];
        let mut previous: Option<i64> = None;
        for at in &names {
            let index = place.across.get(*at).filter(|letters| !letters.is_empty()).map(|letters| column_index(letters));
            if previous.is_none() || index.is_none() || index != previous.map(|before| before + 1) { groups.push(vec![]) }
            if let Some(group) = groups.last_mut() { group.push(*at) }
            previous = index;
        }
        if groups.len() > 1 {
            // Each region is checked alone, with the table's row names; a note two regions share is said once.
            let small = columns.iter().map(|column| column.cells.len()).max().unwrap_or(0) <= ROW_OFFSET_ROWS;
            let labels = if small { row_labels(columns) } else { vec![] }; // a long table reports nothing that needs them
            let mut found = Found::default();
            for group in &groups {
                let part = offsets(columns, group, Some(&labels));
                found.findings.extend(part.findings);
                for note in part.notes {
                    if !found.notes.contains(&note) { found.notes.push(note) }
                }
            }
            return found;
        }
    }
    offsets(columns, &names, labels)
}

/// The rows a constant apart among the columns `names` of a table.
fn offsets(columns: &[Column], names: &[usize], labels: Option<&[String]>) -> Found {
    if !(3..=12).contains(&names.len()) { return Found::default() }
    if names.iter().all(|at| sorted(&columns[*at].cells)) { return said("各测量列均按值排序，行号是秩；未把行对同差值作为样本关系线索。".to_string()) }
    let size = names.iter().map(|at| columns[*at].cells.len()).max().unwrap_or(0);
    if size > ROW_OFFSET_ROWS { return said(format!("表超过 {ROW_OFFSET_ROWS} 行，小样本行向量固定差值检查没有做。")) }
    let mut rows: Vec<(usize, Vec<Ratio>)> = vec![];
    for i in 0..size {
        let Some(values) = names.iter().map(|at| columns[*at].cells.get(i).and_then(|cell| printed_fraction(cell))).collect::<Option<Vec<Ratio>>>() else { continue };
        if values.iter().collect::<HashSet<_>>().len() >= 3 && !ladder(&values.iter().map(|value| value.value()).collect::<Vec<f64>>()) { rows.push((i, values)) }
    }
    let mut matches: Vec<(usize, usize, Ratio)> = vec![];
    for (k, (a, left)) in rows.iter().enumerate() {
        for (b, right) in &rows[k + 1..] {
            let mut differences = left.iter().zip(right).map(|(x, y)| y.minus(*x));
            let Some(Some(offset)) = differences.next() else { continue };
            if offset.top != 0 && differences.all(|difference| difference == Some(offset)) { matches.push((*a, *b, offset)) }
        }
    }
    // A whole additive grid describes one transformation of the table, not a row used twice.
    if matches.len() > 1 && matches.len() as f64 >= 0.8 * rows.len() as f64 * (rows.len() as f64 - 1.0) / 2.0 {
        return said("行向量普遍保持固定差值，呈整体加性结构；没有把各行对逐项报为局部线索。".to_string());
    }
    let own;
    let labels = match labels {
        Some(labels) => labels,
        None => {
            own = row_labels(columns);
            &own
        }
    };
    let label = |i: usize| format!("第 {} 行{}", i + 1, labels.get(i).filter(|label| !label.is_empty()).map_or(String::new(), |label| format!("（{label}）")));
    let findings = matches.iter().map(|(a, b, offset)| {
        let cells: Vec<(usize, usize)> = names.iter().map(|at| (*at, *a)).chain(names.iter().map(|at| (*at, *b))).collect();
        let detail = format!(
            "{} 个对应列均保持同一差值：第 {} 行 = 第 {} 行 {} {}（约 {}）。这是小样本算术关系，证据较弱；计数比例的格点、派生变换和行间样本对应方式需结合原始记录核对。",
            names.len(), b + 1, a + 1, if offset.top > 0 { '+' } else { '−' }, offset.abs(), general(offset.abs().value(), 10),
        );
        Finding::of("fixed_relation", 25.0, format!("{} ↔ {}", label(*a), label(*b)), detail, cells, vec![])
    }).collect();
    Found { findings, notes: vec![] }
}

// ---- a run that stands twice

/// One line of numbers a run is looked for in: a stretch of a column with no gap and no boundary in it, or what
/// a row holds from one gap to the next.
struct Line {
    /// A row of the table; a stretch of a column otherwise.
    row: bool,
    /// The column's place in the table, or the row's.
    key: usize,
    label: String,
    cells: Vec<(usize, usize)>,
    /// Each value without the zeros at its end, so that 1.50 and 1.5 are one value.
    values: Vec<Dec>,
    floats: Vec<f64>,
    texts: Vec<String>,
    support: OnceCell<f64>,
}

/// A value as a key: `Dec` is none by itself.
fn bits(value: &Dec) -> (i128, u32) {
    (value.digits, value.scale)
}

fn different(values: &[Dec]) -> usize {
    values.iter().map(bits).collect::<HashSet<_>>().len()
}

/// Where one experiment ends and the next begins, as places among the rows: a group named anew, a plant number
/// that starts over, and rows the file has between two of the table's.
fn boundaries(columns: &[Column], rows: usize, place: &Place) -> BTreeSet<usize> {
    static GROUP_COLUMN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)block|genotype|group|condition|treatment|batch|repeat|strain|组别|基因型|批次").unwrap());
    static NUMERIC_GROUP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(?:blocks?|batch|batches|repeat|group[_ ]?id)$").unwrap());
    static SAMPLE_COLUMN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(?:plants?|replicates?|rep|sample[_ ]?(?:id|number))($|[\s_(])").unwrap());
    let groups: Vec<&Column> = columns.iter().filter(|column| {
        let filled: Vec<&String> = column.cells.iter().filter(|cell| !cell.is_empty()).collect();
        let words = is_label(&column.cells);
        let kinds = filled.iter().collect::<HashSet<_>>().len();
        let categorical = words && ((filled.len() as f64) < rows as f64 / 2.0 || (1 < kinds && kinds < filled.len()));
        // "treatment" often heads a column of measurements, not one of group names.
        (words && GROUP_COLUMN.is_match(&column.name)) || NUMERIC_GROUP.is_match(column.name.trim()) || categorical
    }).collect();
    let samples: Vec<&Column> = columns.iter().filter(|column| SAMPLE_COLUMN.is_match(&column.name)).collect();
    let mut carried: Vec<Option<&String>> = vec![None; groups.len()];
    let mut previous: Vec<Option<Dec>> = vec![None; samples.len()];
    // Only an ordinary table has a row of the file for each of its rows.
    let refs: Vec<Option<i64>> = if place.sideways { vec![] } else { place.along.iter().map(|row| row.trim().parse().ok()).collect() };
    let mut found = BTreeSet::from([0, rows]);
    for i in 0..rows {
        if i > 0 && i < refs.len() && matches!((refs[i - 1], refs[i]), (Some(before), Some(here)) if here != before + 1) { found.insert(i); }
        for (k, column) in groups.iter().enumerate() {
            let Some(cell) = column.cells.get(i).filter(|cell| !cell.is_empty()) else { continue };
            if carried[k].is_some_and(|before| before != cell) { found.insert(i); }
            carried[k] = Some(cell);
        }
        for (k, column) in samples.iter().enumerate() {
            let Some(value) = column.cells.get(i).and_then(|cell| Dec::read(cell)) else { continue };
            if previous[k].is_some_and(|before| value.compare(before) != Ordering::Greater) { found.insert(i); }
            previous[k] = Some(value);
        }
    }
    found
}

/// The lines of a table: each column cut at the boundaries and at its gaps, and each row cut at its gaps. A line
/// has four values at least, all four different.
fn lines(columns: &[Column], place: &Place) -> Vec<Line> {
    let names: Vec<usize> = (0..columns.len()).filter(|at| read(&columns[*at]) && !piled(&columns[*at].cells)).collect();
    let rows = names.iter().map(|at| columns[*at].cells.len()).max().unwrap_or(0);
    let bounds = boundaries(columns, rows, place);
    let labels = row_labels(columns);
    let mut found: Vec<Line> = vec![];
    let mut add = |row: bool, key: usize, cells: &mut dyn Iterator<Item = (usize, usize)>| {
        let (mut chunk, mut values, mut floats, mut texts) = (vec![], vec![], vec![], vec![]);
        for cell in cells.map(Some).chain([None]) {
            let text = cell.and_then(|(at, i)| columns[at].cells.get(i));
            match (cell, text.and_then(|text| Dec::read(text)), text.and_then(|text| number(text))) {
                (Some(cell), Some(value), Some(float)) => {
                    chunk.push(cell);
                    values.push(value.reduced());
                    floats.push(float);
                    texts.push(text.cloned().unwrap_or_default());
                }
                _ => {
                    let (cells, values, floats, texts) = (std::mem::take(&mut chunk), std::mem::take(&mut values), std::mem::take(&mut floats), std::mem::take(&mut texts));
                    if values.len() < 4 || different(&values) < 4 { continue }
                    let first = cells[0].1;
                    let name = if row { format!("第 {} 行", first + 1) } else { format!("「{}」列", columns[key].name) };
                    let context = labels.get(first).filter(|label| !label.is_empty()).map_or(String::new(), |label| format!("（{label}）"));
                    found.push(Line { row, key, label: name + &context, cells, values, floats, texts, support: OnceCell::new() });
                }
            }
        }
    };
    for at in &names {
        let mut start = 0;
        for end in bounds.iter().filter(|end| **end != 0) {
            add(false, *at, &mut (start..(*end).min(columns[*at].cells.len())).map(|i| (*at, i)));
            start = *end;
        }
    }
    // A long matrix off an instrument has no rows compared two by two; they are not brought back in here.
    if rows <= ROW_PAIRS {
        for i in 0..rows { add(true, i, &mut names.iter().map(|at| (*at, i))) }
    }
    found
}

/// How many values a line could tell apart over its range: its range in steps of what its values really move
/// by, and one.
fn support(line: &Line) -> f64 {
    *line.support.get_or_init(|| {
        let low = line.floats.iter().copied().fold(f64::INFINITY, f64::min);
        let high = line.floats.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let mut step = grain(&line.texts)(low.abs().max(high.abs()));
        // A short series made from counts may have too few different points for `grain`. A small denominator
        // they share is found here, so that the digits k/24 is printed with are never taken for the precision of
        // a measurement.
        let mut denominator: i128 = 1;
        let shared = line.texts.iter().all(|text| {
            let Some(value) = Dec::read(text) else { return false };
            let exact = Ratio::of(value);
            let near = exact.limited(1000);
            if exact.hidden(near, value).is_none() { return false }
            denominator = denominator / gcd(denominator, near.bottom).max(1) * near.bottom;
            denominator <= 1000
        });
        if shared { step = step.max(1.0 / denominator as f64) }
        (high - low) / step.max(1e-300) + 1.0
    })
}

/// One run found twice: the two lines it stands in, where it starts in each, and how long it is.
struct Match {
    score: f64,
    left: usize,
    right: usize,
    from: usize,
    to: usize,
    length: usize,
}

/// Exact runs in either direction, low-precision cells kept. `covered` are the cells findings already name.
///
/// Four values, three of them different, start a comparison. Coarse or tied measurements must agree over a
/// whole line of twelve values at least; short runs on a small grid, constants and ladders are left out. A run
/// never crosses an empty cell or the boundary between two experiments.
pub fn sequence_copy_test(columns: &[Column], covered: &[Vec<(usize, usize)>], place: &Place) -> Found {
    if columns.iter().map(|column| column.cells.len()).sum::<usize>() > MAX_CELLS { return said(format!("表超过 {MAX_CELLS} 格，补充的低精度/错位序列检查没有做。")) }
    let lines = lines(columns, place);
    let mut index: Ordered<(bool, [(i128, u32); 4]), Vec<(usize, usize)>> = Ordered::new();
    for (k, line) in lines.iter().enumerate() {
        for (start, four) in line.values.windows(4).enumerate() {
            if different(four) >= 3 { index.entry((line.row, [bits(&four[0]), bits(&four[1]), bits(&four[2]), bits(&four[3])])).push((k, start)) }
        }
    }
    let covered: Vec<HashSet<(usize, usize)>> = covered.iter().map(|cells| cells.iter().copied().collect()).collect();
    let mut reached: HashMap<(usize, usize, isize), usize> = HashMap::new();
    let mut groups: Ordered<(bool, usize, usize), Vec<Match>> = Ordered::new();
    let mut skipped = 0;
    for (_, places) in &index.items {
        if places.len() > MAX_SEED_OCCURRENCES {
            skipped += 1;
            continue;
        }
        for (n, (ka, seed_a)) in places.iter().enumerate() {
            for (kb, seed_b) in &places[n + 1..] {
                let (a, b) = (&lines[*ka], &lines[*kb]);
                let key = (*ka, *kb, *seed_a as isize - *seed_b as isize);
                if reached.get(&key).is_some_and(|end| seed_a < end) { continue }
                let (mut sa, mut sb) = (*seed_a, *seed_b);
                while sa > 0 && sb > 0 && a.values[sa - 1] == b.values[sb - 1] { (sa, sb) = (sa - 1, sb - 1) }
                let mut length = 0;
                while sa + length < a.values.len() && sb + length < b.values.len() && a.values[sa + length] == b.values[sb + length] { length += 1 }
                reached.insert(key, sa + length);
                let left: HashSet<(usize, usize)> = a.cells[sa..sa + length].iter().copied().collect();
                let right: HashSet<(usize, usize)> = b.cells[sb..sb + length].iter().copied().collect();
                let cells: HashSet<(usize, usize)> = left.union(&right).copied().collect();
                if !left.is_disjoint(&right) || covered.iter().any(|old| cells.is_subset(old)) { continue }
                // The finding of a row that stands twice already says this of the two rows.
                if a.row && covered.iter().any(|old| old.is_subset(&cells) && old.intersection(&left).count() >= 3 && old.intersection(&right).count() >= 3) { continue }
                let values = &a.values[sa..sa + length];
                let distinct = different(values);
                if distinct < 4 || ladder(&a.floats[sa..sa + length]) { continue }
                let whole = length == a.values.len() && length == b.values.len();
                let coarse = support(a).min(support(b)) < 32.0;
                let tied = (distinct as f64) < 0.8 * length as f64;
                if (coarse || tied) && !(whole && length >= 12) { continue }
                if coarse || tied {
                    let head = values.iter().position(|value| *value != values[0]).unwrap_or(length);
                    let tail = values.iter().rev().position(|value| *value != values[length - 1]).unwrap_or(length);
                    // On a small scale a floor or a ceiling both lines sit on is to be expected.
                    if head.max(tail) as f64 >= (0.4 * length as f64).max(4.0) { continue }
                }
                let ascending = values.windows(2).all(|pair| pair[0].compare(pair[1]) != Ordering::Greater);
                let descending = values.windows(2).all(|pair| pair[0].compare(pair[1]) != Ordering::Less);
                let score = if coarse || tied { 45.0 } else if ascending || descending { 60.0 } else { 75.0 };
                groups.entry((a.row, a.key, b.key)).push(Match { score, left: *ka, right: *kb, from: sa, to: sb, length });
            }
        }
    }
    // Where a run stands in its line, in words.
    let spot = |line: &Line, start: usize, length: usize| {
        let (first, last) = (line.cells[start], line.cells[start + length - 1]);
        if line.row { format!("{} {} 至 {}", line.label, columns[first.0].name, columns[last.0].name) } else { format!("{}第 {}–{} 行", line.label, first.1 + 1, last.1 + 1) }
    };
    let mut findings = vec![];
    for ((row, left, right), mut matches) in groups.items {
        matches.sort_by_key(|found| (Reverse(found.length), found.from, found.to));
        let examples: Vec<String> = matches.iter().take(3).map(|found| format!("{} ↔ {}（{} 个值）", spot(&lines[found.left], found.from, found.length), spot(&lines[found.right], found.to, found.length), found.length)).collect();
        let target = if row { format!("第 {} 行 ↔ 第 {} 行", left + 1, right + 1) } else { format!("{} ↔ {}", columns[left].name, columns[right].name) };
        // The cells in the order of their columns' names, then down each column.
        let mut cells: Vec<(usize, usize)> = matches.iter().flat_map(|found| lines[found.left].cells[found.from..found.from + found.length].iter().chain(&lines[found.right].cells[found.to..found.to + found.length])).copied().collect::<HashSet<_>>().into_iter().collect();
        cells.sort_by(|a, b| columns[a.0].name.cmp(&columns[b.0].name).then(a.1.cmp(&b.1)).then(a.0.cmp(&b.0)));
        let score = matches.iter().map(|found| found.score).fold(0.0, f64::max);
        let detail = format!("{} 段连续数值完全相同，最长 {} 个。{}。这是整段一致的复核线索；排序、计量精度、比例来源与共用样本均需结合实验记录解释。", matches.len(), matches[0].length, examples.join("；"));
        findings.push(Finding::of("copied_values", score, target, detail, cells, vec![]));
    }
    let notes = if skipped > 0 { vec![format!("{skipped} 类四值片段各出现超过 {MAX_SEED_OCCURRENCES} 次，作为高频重复片段未展开错位序列配对。")] } else { vec![] };
    Found { findings, notes }
}

// ---- noise laid end to end

// A noise template: the differences from one step of a long series to the next repeat as one block, laid end to
// end. The noise of an instrument never repeats, and never repeats between samples measured apart.
const MIN_PERIOD: usize = 6;
const MIN_REPEATS: usize = 3;
const MIN_STEPS: usize = 60;
/// The share of steps a block must give back, and how near a step must come to count, in robust step sizes.
const TEMPLATE_MATCH: f64 = 0.9;
const TEMPLATE_TOL: f64 = 0.05;
/// How alike two blocks must be for two columns to share one, and for a column to have one laid under a curve.
const SHARED_R: f64 = 0.99;
const OVERLAID_R: f64 = 0.98;

/// The longest run of numbers in a column that no empty cell or word breaks; the first of two as long.
fn series(cells: &[String]) -> Vec<f64> {
    let (mut best, mut start) = ((0, 0), None);
    for i in 0..=cells.len() {
        match (cells.get(i).and_then(|cell| number(cell)), start) {
            (None, Some(from)) => {
                if i - from > best.1 - best.0 { best = (from, i) }
                start = None;
            }
            (Some(_), None) => start = Some(i),
            _ => {}
        }
    }
    cells[best.0..best.1].iter().filter_map(|cell| number(cell)).collect()
}

/// The middle value, or the mean of the two in the middle.
fn median(values: &[f64]) -> f64 {
    middle(&mut values.to_vec())
}

/// The median of values that may be left in another order: found by selecting, not by sorting, since a long
/// column that swings is folded at thousands of lags.
fn middle(values: &mut [f64]) -> f64 {
    if values.is_empty() { return f64::NAN }
    let odd = values.len() % 2 == 1;
    let (below, at, _) = values.select_nth_unstable_by(values.len() / 2, f64::total_cmp);
    if odd { *at } else { (below.iter().copied().fold(f64::NEG_INFINITY, f64::max) + *at) / 2.0 }
}

/// The block a series of steps folds to at a period: the median, over the whole repeats, of each place in it.
fn fold(d: &[f64], period: usize) -> Vec<f64> {
    let mut place = Vec::with_capacity(d.len() / period);
    (0..period).map(|k| {
        place.clear();
        place.extend(d.chunks_exact(period).map(|block| block[k]));
        middle(&mut place)
    }).collect()
}

/// The median of the window around each step, the series taken to go on past its ends with its end values.
fn running_median(r: &[f64], window: usize) -> Vec<f64> {
    let half = (window / 2) as isize;
    let Some(last) = r.len().checked_sub(1) else { return vec![] };
    let at = |i: isize| r[i.clamp(0, last as isize) as usize];
    // The window kept in order: one value leaves and one comes in with every step.
    let mut ordered: Vec<f64> = (-half..=half).map(at).collect();
    ordered.sort_by(f64::total_cmp);
    let mut medians = Vec::with_capacity(r.len());
    for i in 0..r.len() as isize {
        medians.push(ordered[half as usize]);
        let (gone, come) = (at(i - half), at(i + half + 1));
        ordered.remove(ordered.partition_point(|value| *value < gone));
        ordered.insert(ordered.partition_point(|value| *value < come), come);
    }
    medians
}

/// A robust size of a step: one row of totals or one spike at the end of a column must not set the tolerance.
fn scale(d: &[f64]) -> f64 {
    let middle = median(d);
    let mad = median(&d.iter().map(|value| (value - middle).abs()).collect::<Vec<f64>>());
    if mad > 0.0 { return 1.4826 * mad }
    let mean = d.iter().sum::<f64>() / d.len() as f64;
    (d.iter().map(|value| (value - mean) * (value - mean)).sum::<f64>() / d.len() as f64).sqrt()
}

/// The share of steps a folded block gives back, once a slow drift is taken out of what it leaves.
fn template_match(d: &[f64], template: &[f64], scale: f64) -> f64 {
    let mut residual: Vec<f64> = d.iter().enumerate().map(|(i, value)| value - template[i % template.len()]).collect();
    let drift = running_median(&residual, 31);
    for (value, drift) in residual.iter_mut().zip(drift) { *value -= drift }
    residual.iter().filter(|value| value.abs() <= TEMPLATE_TOL * scale).count() as f64 / d.len() as f64
}

/// Four different steps and many changes of sign: a ladder of the design told over (0, 1, 2, 5, 10 …) climbs and
/// drops once, a block of noise changes its sign all the time.
fn is_noise(template: &[f64], tol: f64) -> bool {
    let distinct = template.iter().map(|value| if tol != 0.0 { (value / tol).round_ties_even() } else { *value }).map(|value| if value == 0.0 { 0f64.to_bits() } else { value.to_bits() }).collect::<HashSet<u64>>().len();
    let flips = template.windows(2).filter(|pair| pair[0] * pair[1] < 0.0).count();
    distinct >= 4 && flips as f64 >= template.len() as f64 / 4.0
}

/// The discrete Fourier transform of `re + i·im`, in place; their length is a power of two. `back` is the
/// inverse.
fn fft(re: &mut [f64], im: &mut [f64], back: bool) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let turn = if back { 2.0 } else { -2.0 } * std::f64::consts::PI / n as f64;
    let turns: Vec<(f64, f64)> = (0..n / 2).map(|k| (turn * k as f64).sin_cos()).collect();
    let mut width = 2;
    while width <= n {
        let (half, stride) = (width / 2, n / width);
        for start in (0..n).step_by(width) {
            for k in 0..half {
                let (sin, cos) = turns[k * stride];
                let (a, b) = (start + k, start + k + half);
                let (x, y) = (re[b] * cos - im[b] * sin, re[b] * sin + im[b] * cos);
                (re[b], im[b]) = (re[a] - x, im[a] - y);
                (re[a], im[a]) = (re[a] + x, im[a] + y);
            }
        }
        width *= 2;
    }
    if back {
        for value in re.iter_mut().chain(im.iter_mut()) { *value /= n as f64 }
    }
}

/// The sum of a series times itself moved along by each lag up to `lags`, all of them in one transform: the
/// series is filled up with zeros to a power of two past twice its length, so that no lag wraps round.
fn autocorrelation(x: &[f64], lags: usize) -> Vec<f64> {
    let size = 1usize << (usize::BITS - (2 * x.len()).saturating_sub(1).leading_zeros());
    let (mut re, mut im) = (vec![0.0; size], vec![0.0; size]);
    re[..x.len()].copy_from_slice(x);
    fft(&mut re, &mut im, false);
    for (a, b) in re.iter_mut().zip(im.iter_mut()) { (*a, *b) = (*a * *a + *b * *b, 0.0) }
    fft(&mut re, &mut im, true);
    re.truncate(lags);
    re
}

/// The period a series of steps repeats at, the block it repeats and the share of steps the block gives back.
fn find_period(d: &[f64]) -> Option<(usize, Vec<f64>, f64)> {
    let scale = scale(d);
    if scale.is_nan() || scale <= 0.0 { return None }
    let middle = median(d);
    // Cut off at eight step sizes: a stray row of totals does not own the autocorrelation.
    let mut centred: Vec<f64> = d.iter().map(|value| (value - middle).clamp(-8.0 * scale, 8.0 * scale)).collect();
    let mean = centred.iter().sum::<f64>() / centred.len() as f64;
    for value in centred.iter_mut() { *value -= mean }
    let power: f64 = centred.iter().map(|value| value * value).sum();
    // Every lag's autocorrelation in one transform; it only picks the lags worth the exact sum below (by a
    // margin wider than its rounding), so what is found is what summing lag by lag would find.
    let quick = autocorrelation(&centred, d.len() / MIN_REPEATS + 1);
    // The smallest lag that works, so that a block laid end to end is not reported at twice its length.
    for lag in (MIN_PERIOD..quick.len()).filter(|lag| quick[*lag] / power >= 0.5 - 1e-6) {
        if centred.iter().zip(&centred[lag..]).map(|(a, b)| a * b).sum::<f64>() / power < 0.5 { continue }
        // The fold alone says whether the block is noise; only then is the drift taken out and the match counted.
        let template = fold(d, lag);
        if !is_noise(&template, TEMPLATE_TOL * scale) { continue }
        let share = template_match(d, &template, scale);
        if share >= TEMPLATE_MATCH { return Some((lag, template, share)) }
    }
    None
}

/// How alike two blocks of one length are at their best: Pearson's r over every turn of one against the other,
/// so that a block pasted from another starting point still counts. All the turns come of one transform.
fn circular_r(a: &[f64], b: &[f64]) -> f64 {
    let centred = |x: &[f64]| {
        let mean = x.iter().sum::<f64>() / x.len() as f64;
        x.iter().map(|value| value - mean).collect::<Vec<f64>>()
    };
    let (a, b) = (centred(a), centred(b));
    let norm = (a.iter().map(|value| value * value).sum::<f64>() * b.iter().map(|value| value * value).sum::<f64>()).sqrt();
    if a.len() != b.len() || norm.is_nan() || norm <= 0.0 { return 0.0 }
    // The first block written out twice, the second once, zeros after both: the sum at each of the first
    // `period` lags is then the sum round the circle, and a length that is a power of two will do.
    let period = a.len();
    let size = (2 * period).next_power_of_two();
    let (mut ar, mut ai, mut br, mut bi) = (vec![0.0; size], vec![0.0; size], vec![0.0; size], vec![0.0; size]);
    for (k, value) in ar.iter_mut().take(2 * period).enumerate() { *value = a[k % period] }
    br[..period].copy_from_slice(&b);
    fft(&mut ar, &mut ai, false);
    fft(&mut br, &mut bi, false);
    for k in 0..size { (ar[k], ai[k]) = (ar[k] * br[k] + ai[k] * bi[k], ai[k] * br[k] - ar[k] * bi[k]) }
    fft(&mut ar, &mut ai, true);
    ar[..period].iter().copied().fold(f64::NEG_INFINITY, f64::max) / norm
}

/// A column whose steps repeat as one block: its place in the table, the period, the block, the share it gives
/// back.
struct Tiled {
    column: usize,
    period: usize,
    template: Vec<f64>,
    share: f64,
}

/// Long columns whose step-to-step differences are one block tiled, and the columns that share that block.
///
/// Column by column and no two rows compared, so unlike the checks of row pairs it reads a table of any length:
/// one transform gives every lag's autocorrelation, and only the lags that reach the threshold are folded (a
/// long column that really swings has many of them, and takes seconds). A column that fails the exact match and
/// still folds to the same block (a smooth response curve laid over the same noise) is listed as overlaid.
pub fn periodic_template_test(columns: &[Column]) -> Found {
    let diffs: Vec<(usize, Vec<f64>)> = measured(columns).into_iter().filter_map(|at| {
        let x = series(&columns[at].cells);
        (x.len() > MIN_STEPS).then(|| (at, x.windows(2).map(|pair| pair[1] - pair[0]).collect()))
    }).collect();
    let exact: Vec<Tiled> = diffs.iter().filter_map(|(at, d)| find_period(d).map(|(period, template, share)| Tiled { column: *at, period, template, share })).collect();
    let mut order: Vec<&Tiled> = exact.iter().collect();
    order.sort_by(|a, b| b.share.total_cmp(&a.share).then_with(|| columns[a.column].name.cmp(&columns[b.column].name)));
    let name = |at: &usize| columns[*at].name.as_str();
    let mut findings = vec![];
    let mut used: HashSet<usize> = HashSet::new();
    for tiled in order {
        if used.contains(&tiled.column) { continue }
        let members: Vec<usize> = exact.iter().filter(|other| !used.contains(&other.column) && other.period == tiled.period && circular_r(&tiled.template, &other.template) >= SHARED_R).map(|other| other.column).collect();
        used.extend(&members);
        // A column that only matched at a multiple of this period, or not at all, still folds to the same block
        // when the block is laid under a response curve.
        let overlaid: Vec<usize> = diffs.iter().filter(|(at, d)| !used.contains(at) && d.len() >= MIN_REPEATS * tiled.period && circular_r(&tiled.template, &fold(d, tiled.period)) >= OVERLAID_R).map(|(at, _)| *at).collect();
        used.extend(&overlaid);
        let repeats = diffs.iter().find(|(at, _)| *at == tiled.column).map_or(0, |(_, d)| d.len() / tiled.period);
        let shown = members.iter().take(4).map(name).collect::<Vec<_>>().join("、") + &if members.len() > 4 { format!(" 等 {} 列", members.len()) } else { String::new() };
        let mut detail = format!("逐格差分按同一段 {} 步的模板循环重复 {repeats} 次（{:.0}% 的步长在 {:.0}% 容差内吻合）。", tiled.period, tiled.share * 100.0, TEMPLATE_TOL * 100.0);
        if members.len() > 1 { detail += &format!("{} 列共用这段模板（循环相关 ≥ {SHARED_R}）。", members.len()) }
        if !overlaid.is_empty() { detail += &format!("另有 {} 列（{}{}）在平滑曲线之上叠加了同一模板。", overlaid.len(), overlaid.iter().take(4).map(name).collect::<Vec<_>>().join("、"), if overlaid.len() > 4 { "…" } else { "" }) }
        detail += "独立测量的噪声不会周期循环，也不会在不同样本之间逐格相同，像是用同一段噪声拼出的曲线。";
        let score = if members.len() > 1 || !overlaid.is_empty() { 90.0 } else { 80.0 };
        findings.push(Finding::of("copied_values", score, shown, detail, vec![], members.into_iter().chain(overlaid).collect()));
    }
    Found { findings, notes: vec![] }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(name: &str, cells: Vec<String>) -> Column {
        Column { name: name.to_string(), cells }
    }

    fn words(cells: &[&str]) -> Vec<String> {
        cells.iter().map(|cell| cell.to_string()).collect()
    }

    /// The runs of a table nothing is known of but its cells.
    fn runs(columns: &[Column]) -> Vec<Finding> {
        sequence_copy_test(columns, &[], &Place::default()).findings
    }

    fn offsets_of(columns: &[Column]) -> Found {
        row_offset_test(columns, &Place::default(), None)
    }

    fn place(along: std::ops::RangeInclusive<usize>, across: &[&str]) -> Place {
        Place { sideways: false, along: along.map(|row| row.to_string()).collect(), across: words(across) }
    }

    /// Numbers that look measured and are the same on every run.
    struct Dice(u64);

    impl Dice {
        fn next(&mut self) -> f64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }

        fn between(&mut self, low: f64, high: f64) -> f64 {
            low + (high - low) * self.next()
        }

        /// A whole number from `low` up to `high`, `high` left out.
        fn whole(&mut self, low: i64, high: i64) -> i64 {
            low + (self.next() * (high - low) as f64) as i64
        }

        /// Near enough to a normal reading: twelve even ones added up.
        fn normal(&mut self, mean: f64, sd: f64) -> f64 {
            mean + sd * ((0..12).map(|_| self.next()).sum::<f64>() - 6.0)
        }
    }

    fn ascending(mut values: Vec<f64>) -> Vec<f64> {
        values.sort_by(f64::total_cmp);
        values
    }

    #[test]
    fn a_run_of_two_decimal_values_keeps_its_cells() {
        let shared = ["8.19", "8.23", "8.47", "8.97", "9.01", "9.1", "9.13", "9.17", "9.44", "9.77", "10.24", "12.48", "13.41", "13.43"];
        let around = |first: &str, last: &str| [first].iter().chain(&shared).chain(&[last]).map(|cell| cell.to_string()).collect::<Vec<String>>();
        let columns = vec![column("Plants", (1..=16).map(|i| i.to_string()).collect()), column("control", around("7.83", "14.12")), column("treatment", around("7.96", "14.53"))];
        let place = place(2..=17, &["A", "B", "C"]);
        let found = sequence_copy_test(&columns, &[], &place);
        let [finding] = found.findings.as_slice() else { panic!("{found:?}") };
        assert_eq!((finding.kind.as_str(), finding.target.as_str(), finding.score), ("copied_values", "control ↔ treatment", 60.0));
        assert_eq!(finding.detail, "1 段连续数值完全相同，最长 14 个。「control」列第 2–15 行 ↔ 「treatment」列第 2–15 行（14 个值）。这是整段一致的复核线索；排序、计量精度、比例来源与共用样本均需结合实验记录解释。");
        // As the file numbers its rows.
        assert!(place.in_file(&finding.detail).contains("第 3–16 行"));
        assert_eq!(finding.cells, (1..=2).flat_map(|at| (1..=14).map(move |i| (at, i))).collect::<Vec<_>>());
        assert!(finding.whole.is_empty() && found.notes.is_empty());
    }

    #[test]
    fn a_run_moved_along_keeps_both_starts() {
        let shared = ["0.826086956522", "0.844660194175", "0.844827586207", "0.846846846847", "0.848214285714", "0.856", "0.869918699187", "0.870689655172", "0.875", "0.878787878788", "0.880341880342"];
        let columns = vec![column("year_a", words(&[&["0.71", "0.73", "0.77", "0.81"], &shared[..]].concat())), column("year_b", words(&[&["0.70", "0.74", "0.80"], &shared[..], &["0.91"]].concat()))];
        let found = runs(&columns);
        let [finding] = found.as_slice() else { panic!("{found:?}") };
        assert!(finding.detail.contains("最长 11 个。「year_a」列第 5–15 行 ↔ 「year_b」列第 4–14 行（11 个值）"), "{}", finding.detail);
        assert_eq!((finding.cells[0], finding.cells[11], finding.cells.len()), ((0, 4), (1, 3), 22));
    }

    #[test]
    fn whole_rows_of_coarse_values_agree_under_two_label_columns() {
        // Lesion lengths in tenths: two repeats of strain A are one row twice, strain B beside each is not.
        let shared = [10, 10, 10, 10, 20, 20, 30, 30, 30, 40, 40, 40, 40, 40, 40, 40, 40, 45, 45];
        let text = |tenths: i32| if tenths % 10 == 0 { (tenths / 10).to_string() } else { format!("{}.{}", tenths / 10, tenths % 10) };
        let mut columns = vec![column("Lesion length", words(&["Repeat 1", "", "Repeat 2", ""])), column("column_2", words(&["strain A", "strain B", "strain A", "strain B"]))];
        for (k, value) in shared.iter().enumerate() { columns.push(column(&format!("column_{}", k + 3), vec![text(*value), text(value + 3), text(*value), text(value + 7)])) }
        let across: Vec<String> = (b'A'..=b'U').map(|letter| (letter as char).to_string()).collect();
        let found = sequence_copy_test(&columns, &[], &Place { sideways: false, along: words(&["2", "3", "4", "5"]), across });
        let [finding] = found.findings.as_slice() else { panic!("{found:?}") };
        assert_eq!((finding.target.as_str(), finding.score), ("第 1 行 ↔ 第 3 行", 45.0));
        assert!(finding.detail.starts_with("1 段连续数值完全相同，最长 19 个。第 1 行（Repeat 1 strain A） column_3 至 column_21 ↔ 第 3 行（Repeat 2 strain A） column_3 至 column_21（19 个值）。"), "{}", finding.detail);
        // The cells in the order of the columns' names: column_10 before column_3.
        assert_eq!((&finding.cells[..2], &finding.cells[36..], finding.cells.len()), (&[(9, 0), (9, 2)][..], &[(8, 0), (8, 2)][..], 38));
    }

    #[test]
    fn a_group_boundary_or_an_empty_cell_ends_a_run() {
        let values = ["8.19", "8.47", "9.10", "12.48"];
        let mut columns = vec![column("Genotype", words(&["A", "", "B", ""])), column("control", words(&values)), column("treatment", words(&values))];
        assert!(runs(&columns).is_empty());
        columns.remove(0);
        // Rows 2, 3, 8 and 9 of the file: two experiments.
        assert!(sequence_copy_test(&columns, &[], &place(2..=5, &["A", "B"])).findings.len() == 1);
        let apart = Place { sideways: false, along: words(&["2", "3", "8", "9"]), across: words(&["A", "B"]) };
        assert!(sequence_copy_test(&columns, &[], &apart).findings.is_empty());
        // The same rows read off a table stored sideways are no rows of the file.
        assert_eq!(sequence_copy_test(&columns, &[], &Place { sideways: true, ..apart }).findings.len(), 1);
        for column in columns.iter_mut() { column.cells.insert(2, String::new()) }
        assert!(runs(&columns).is_empty());
    }

    #[test]
    fn a_copy_between_two_experiments_is_found() {
        let shared = ["0.793296089385", "0.802083333333", "0.804597701149", "0.818181818182"];
        let columns = vec![
            column("Genotype", words(&["EV", "", "", "", "mutant", "", "", ""])),
            column("a", words(&[&shared[..], &["0.11", "0.16", "0.23", "0.37"]].concat())),
            column("b", words(&[&["0.12", "0.18", "0.21", "0.32"], &shared[..]].concat())),
        ];
        let found = runs(&columns);
        let [finding] = found.as_slice() else { panic!("{found:?}") };
        assert!(finding.detail.contains("「a」列（EV）第 1–4 行 ↔ 「b」列（mutant）第 5–8 行（4 个值）"), "{}", finding.detail);
        assert_eq!(finding.cells, (0..4).map(|i| (1, i)).chain((4..8).map(|i| (2, i))).collect::<Vec<_>>());
    }

    #[test]
    fn a_run_that_a_finding_already_names_is_not_said_again() {
        let left = ["1.0048", "1.1377", "0.8647", "1.0505", "1.0769", "0.8626", "1.0529", "1.0487", "0.9013"];
        let mut right = left;
        (right[2], right[7]) = ("0.9627", "1.0439");
        let columns = vec![column("EV", words(&left)), column("LRR", words(&right))];
        let found = runs(&columns);
        let [finding] = found.as_slice() else { panic!("{found:?}") };
        assert_eq!((finding.target.as_str(), finding.score), ("EV ↔ LRR", 75.0));
        assert!(finding.detail.contains("「EV」列第 4–7 行 ↔ 「LRR」列第 4–7 行（4 个值）"));
        // Seven rows of nine that agree are one finding of another check; the four in a row are within it.
        let seven: Vec<(usize, usize)> = (0..2).flat_map(|at| [0, 1, 3, 4, 5, 6, 8].map(|i| (at, i))).collect();
        assert!(sequence_copy_test(&columns, &[seven], &Place::default()).findings.is_empty());
        // Cells that only touch the run do not cover it.
        assert_eq!(sequence_copy_test(&columns, &[vec![(0, 3), (1, 3)]], &Place::default()).findings.len(), 1);
    }

    #[test]
    fn sorted_coarse_and_ratio_columns_are_no_copies() {
        let mut dice = Dice(21);
        for _ in 0..100 {
            let two: Vec<Column> = ["a", "b"].iter().map(|name| column(name, ascending((0..15).map(|_| (dice.between(10.0, 25.0) * 100.0).round() / 100.0).collect()).iter().map(|v| v.to_string()).collect())).collect();
            let halves: Vec<Column> = ["a", "b"].iter().map(|name| column(name, ascending((0..30).map(|_| dice.whole(0, 8) as f64 / 2.0).collect()).iter().map(|v| format!("{v:?}")).collect())).collect();
            let ratios: Vec<Column> = ["a", "b"].iter().map(|name| column(name, ascending((0..15).map(|_| dice.whole(10, 24) as f64).collect()).iter().map(|v| general(v / 24.0, 12)).collect())).collect();
            for columns in [two, halves, ratios] { assert!(runs(&columns).is_empty(), "{columns:?}") }
        }
        let ladder: Vec<Column> = ["a", "b"].iter().map(|name| column(name, (1..=30).map(|i| i.to_string()).collect())).collect();
        assert!(runs(&ladder).is_empty());
    }

    #[test]
    fn exact_means_exact_and_a_run_sliding_along_itself_is_one() {
        let left: Vec<f64> = [(71.0, 97.0), (83.0, 101.0), (88.0, 103.0), (92.0, 107.0)].iter().map(|(n, d)| n / d).collect();
        let columns = vec![column("a", left.iter().map(|v| v.to_string()).collect()), column("b", left.iter().map(|v| (v + 1e-10).to_string()).collect())];
        assert_eq!(columns[0].cells[0], "0.7319587628865979");
        assert!(runs(&columns).is_empty());
        // A block of five and then itself again, one value over: rows 1–6 agree with rows 6–11 and share row 6.
        // One run sliding along itself is not two copies; the same block twice with a value between them is.
        let block = ["1.1", "2.2", "3.3", "4.7", "6.9"];
        assert!(runs(&[column("a", words(&[&block[..], &block[..], &["1.1"]].concat()))]).is_empty());
        let found = runs(&[column("a", words(&[&block[..], &["9.9"], &block[..]].concat()))]);
        let [apart] = found.as_slice() else { panic!("{found:?}") };
        assert_eq!((apart.target.as_str(), apart.score), ("a ↔ a", 60.0));
        assert!(apart.detail.contains("「a」列第 1–5 行 ↔ 「a」列第 7–11 行（5 个值）"));
        assert_eq!(apart.cells, (0..5).chain(6..11).map(|i| (0, i)).collect::<Vec<_>>());
    }

    #[test]
    fn a_stretch_of_four_that_stands_everywhere_is_no_seed() {
        // Five values over and over down three columns, and six of each column's own so that it is no pile.
        let pattern = ["1.11", "2.72", "3.14", "1.41", "1.73"];
        let columns: Vec<Column> = ["a", "b", "c"].iter().enumerate().map(|(k, name)| column(name, pattern.iter().cycle().take(75).map(|cell| cell.to_string()).chain((4..10).map(|i| format!("{i}.{k}7"))).collect())).collect();
        let found = sequence_copy_test(&columns, &[], &Place::default());
        assert_eq!(found.notes, vec!["5 类四值片段各出现超过 40 次，作为高频重复片段未展开错位序列配对。"]);
        assert!(found.findings.is_empty());
    }

    #[test]
    fn a_table_too_large_for_the_runs_says_so() {
        let long: Vec<Column> = ["a", "b"].iter().map(|name| column(name, vec!["1.5".to_string(); MAX_CELLS / 2 + 1])).collect();
        assert_eq!(sequence_copy_test(&long, &[], &Place::default()), Found { findings: vec![], notes: vec!["表超过 200000 格，补充的低精度/错位序列检查没有做。".to_string()] });
    }

    /// Survival as counts of 24, printed with twelve digits: two tables of three columns, a spacer between them.
    fn survival() -> (Vec<Column>, Place) {
        let counts: [(&str, [u32; 8]); 6] = [
            ("NIPB", [17, 16, 15, 15, 14, 17, 13, 19]), ("CR1", [7, 7, 5, 6, 5, 7, 9, 6]), ("CR2", [9, 8, 7, 6, 5, 5, 6, 4]),
            ("NIPB_2", [13, 14, 13, 12, 15, 15, 13, 14]), ("OE1", [7, 6, 7, 8, 7, 4, 4, 5]), ("OE2", [13, 14, 12, 14, 11, 12, 14, 15]),
        ];
        (counts.iter().map(|(name, counts)| column(name, counts.iter().map(|count| general(*count as f64 / 24.0, 12)).collect())).collect(), place(3..=10, &["A", "B", "C", "E", "F", "G"]))
    }

    #[test]
    fn rows_a_constant_apart_are_found_on_both_sides_of_a_spacer() {
        let (columns, place) = survival();
        assert_eq!(columns[0].cells[0], "0.708333333333");
        let found = row_offset_test(&columns, &place, None);
        let [left, right] = found.findings.as_slice() else { panic!("{found:?}") };
        assert_eq!((left.kind.as_str(), left.target.as_str(), left.score), ("fixed_relation", "第 1 行 ↔ 第 3 行", 25.0));
        assert_eq!(left.detail, "3 个对应列均保持同一差值：第 3 行 = 第 1 行 − 1/12（约 0.08333333333）。这是小样本算术关系，证据较弱；计数比例的格点、派生变换和行间样本对应方式需结合原始记录核对。");
        assert_eq!((right.target.as_str(), right.score), ("第 7 行 ↔ 第 8 行", 25.0));
        assert!(right.detail.starts_with("3 个对应列均保持同一差值：第 8 行 = 第 7 行 + 1/24（约 0.04166666667）。"), "{}", right.detail);
        assert_eq!((&left.cells, &right.cells), (&vec![(0, 0), (1, 0), (2, 0), (0, 2), (1, 2), (2, 2)], &vec![(3, 6), (4, 6), (5, 6), (3, 7), (4, 7), (5, 7)]));
        let named: Vec<String> = found.findings.iter().flat_map(|finding| finding.cells.iter().map(|(at, i)| place.cell(&columns, *at, *i))).collect();
        assert_eq!(named, ["A3", "B3", "C3", "A5", "B5", "C5", "E9", "F9", "G9", "E10", "F10", "G10"]);
        assert!(found.notes.is_empty());
        // With no place in a file the six columns are one region, and no two of its rows are a constant apart.
        assert_eq!(offsets_of(&columns), Found::default());
        // One region alone, with the row names of the table it is part of.
        let labels = words(&["", "", "mock"]);
        let alone = row_offset_test(&columns[..3], &Place::default(), Some(&labels));
        assert_eq!(alone.findings.iter().map(|finding| finding.target.as_str()).collect::<Vec<_>>(), ["第 1 行 ↔ 第 3 行（mock）"]);
    }

    #[test]
    fn rounding_a_whole_grid_and_flat_rows_are_no_offsets() {
        let table = |columns: [(&str, &[&str]); 3]| columns.iter().map(|(name, cells)| Column::new(name, cells)).collect::<Vec<Column>>();
        // 0.1 apart in two columns and 0.0999999 in the third.
        let almost = table([("a", &["0.7134567", "0.6134567"]), ("b", &["0.2934123", "0.1934124"]), ("c", &["0.3854621", "0.2854621"])]);
        assert_eq!(offsets_of(&almost), Found::default());
        let additive = table([("a", &["1", "3", "6"]), ("b", &["5", "7", "10"]), ("c", &["10", "12", "15"])]);
        assert_eq!(offsets_of(&additive), Found { findings: vec![], notes: vec!["行向量普遍保持固定差值，呈整体加性结构；没有把各行对逐项报为局部线索。".to_string()] });
        let flat = table([("a", &["0.5", "0.6"]), ("b", &["0.5", "0.6"]), ("c", &["0.5", "0.6"])]);
        assert_eq!(offsets_of(&flat), Found::default());
        // The same difference in plain decimals is one, and said as a decimal.
        let plain = table([("a", &["7.13", "1.02", "7.18"]), ("b", &["2.93", "8.80", "2.98"]), ("c", &["3.85", "4.41", "3.90"])]);
        let found = offsets_of(&plain);
        let [finding] = found.findings.as_slice() else { panic!("{found:?}") };
        assert!(finding.detail.contains("第 3 行 = 第 1 行 + 1/20（约 0.05）。"), "{}", finding.detail);
    }

    #[test]
    fn row_offsets_keep_row_names_and_say_a_limit_once() {
        let counts: [(&str, [u32; 5]); 3] = [("a", [17, 16, 15, 15, 14]), ("b", [7, 7, 5, 6, 5]), ("c", [9, 8, 7, 6, 5])];
        let mut columns = vec![column("line", (0..5).map(|k| format!("line{k}")).collect())];
        columns.extend(counts.iter().map(|(name, counts)| column(name, counts.iter().map(|count| general(*count as f64 / 24.0, 12)).collect())));
        columns.extend([("d", ["0.796", "0.722", "0.788", "0.45", "0.105"]), ("e", ["0.329", "0.673", "0.835", "0.488", "0.764"]), ("f", ["0.583", "0.832", "0.121", "0.152", "0.887"])].iter().map(|(name, cells)| Column::new(name, cells)));
        let found = row_offset_test(&columns, &place(2..=6, &["A", "B", "C", "D", "F", "G", "H"]), None);
        // The second region used to drop the names.
        assert_eq!(found.findings.iter().map(|finding| finding.target.as_str()).collect::<Vec<_>>(), ["第 1 行（line0） ↔ 第 3 行（line2）"]);
        assert_eq!(found.findings[0].cells, [(1, 0), (2, 0), (3, 0), (1, 2), (2, 2), (3, 2)]);
        // Three regions of three columns, D and H empty: what none of them was checked for is said once.
        let mut dice = Dice(9);
        let long: Vec<Column> = "abcdefghi".chars().map(|name| column(&name.to_string(), (0..250).map(|_| format!("{:.3}", dice.between(1.0, 9.0))).collect())).collect();
        let found = row_offset_test(&long, &place(2..=251, &["A", "B", "C", "E", "F", "G", "I", "J", "K"]), None);
        assert_eq!(found, Found { findings: vec![], notes: vec!["表超过 200 行，小样本行向量固定差值检查没有做。".to_string()] });
        let sorted: Vec<Column> = long[..4].iter().map(|one| column(&one.name, ascending(one.cells.iter().filter_map(|cell| number(cell)).collect()).iter().map(|v| format!("{v:.3}")).collect())).collect();
        assert_eq!(offsets_of(&sorted).notes, ["各测量列均按值排序，行号是秩；未把行对同差值作为样本关系线索。"]);
    }

    fn written(values: impl Iterator<Item = f64>) -> Vec<String> {
        values.map(|value| general(value, 15)).collect()
    }

    /// A block of steps laid end to end and added up: a closed cycle, as a block pasted down a column is.
    fn tiled_noise(dice: &mut Dice, period: usize, steps: usize) -> Vec<f64> {
        let mut template: Vec<f64> = (0..period).map(|_| dice.whole(-5, 6) as f64 / 100.0).collect();
        template[period - 1] -= template.iter().sum::<f64>();
        let mut level = 0.0;
        (0..steps).map(|i| {
            level += template[i % period];
            level
        }).collect()
    }

    #[test]
    fn a_block_of_noise_laid_end_to_end_is_found_and_shared() {
        let mut dice = Dice(7);
        let noise = tiled_noise(&mut dice, 21, 1208);
        let t = |i: usize| i as f64;
        let columns = vec![
            column("sample", (1..=1200).map(|i| i.to_string()).collect()),
            column("WT R1", written((0..1200).map(|i| 0.2 + noise[i] + 0.00002 * t(i)))),
            column("WT R2", written((0..1200).map(|i| 0.15 + noise[i] - 0.00003 * t(i)))),
            // A response curve with noise of its own over the same block: no exact repeat, the same template.
            column("WT CO4", written((0..1200).map(|i| 0.2 + noise[i] + 0.8 * (-((t(i) - 300.0) / 120.0).powi(2)).exp() + dice.normal(0.0, 0.02)).collect::<Vec<f64>>().into_iter())),
            column("real", written((0..1200).map(|_| 0.2 + dice.normal(0.0, 0.015)).collect::<Vec<f64>>().into_iter())),
        ];
        let found = periodic_template_test(&columns);
        let [finding] = found.findings.as_slice() else { panic!("{found:?}") };
        assert_eq!((finding.kind.as_str(), finding.target.as_str(), finding.score), ("copied_values", "WT R1、WT R2", 90.0));
        assert_eq!(finding.detail, "逐格差分按同一段 21 步的模板循环重复 57 次（100% 的步长在 5% 容差内吻合）。2 列共用这段模板（循环相关 ≥ 0.99）。另有 1 列（WT CO4）在平滑曲线之上叠加了同一模板。独立测量的噪声不会周期循环，也不会在不同样本之间逐格相同，像是用同一段噪声拼出的曲线。");
        // The exact members, then the overlaid one; "real" is no part of it.
        assert_eq!((&finding.whole, finding.cells.len()), (&vec![1, 2, 3], 0));
        assert!(found.notes.is_empty());
        // One column alone weighs less, and a block pasted from another starting point is still the same block.
        let alone = periodic_template_test(&columns[..2]);
        assert_eq!((alone.findings[0].target.as_str(), alone.findings[0].score, &alone.findings[0].whole), ("WT R1", 80.0, &vec![1]));
        let turned = vec![columns[1].clone(), column("later", written((0..1200).map(|i| 0.3 + noise[i + 8] + 0.00001 * t(i))))];
        assert_eq!(periodic_template_test(&turned).findings[0].whole, [0, 1]);
    }

    #[test]
    fn a_design_ladder_told_over_and_real_noise_are_no_template() {
        let mut dice = Dice(3);
        let ladder = [0.0, 1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0];
        let columns = vec![column("level", written((0..120).map(|i| ladder[i % 8]))), column("signal", written((0..120).map(|_| 10.0 + dice.normal(0.0, 1.0)).collect::<Vec<f64>>().into_iter()))];
        assert_eq!(periodic_template_test(&columns), Found::default());
        // The ladder with readings on it is measured, repeats, and is still no noise: it climbs and drops once.
        let steps: Vec<f64> = (0..240).map(|i| ladder[i % 8] * 1.37 + 0.011).collect();
        let d: Vec<f64> = steps.windows(2).map(|pair| pair[1] - pair[0]).collect();
        assert!(find_period(&d).is_none() && !is_noise(&fold(&d, 8), TEMPLATE_TOL * scale(&d)));
    }

    #[test]
    fn a_printed_ratio_is_read_as_python_reads_it() {
        let read = |text: &str| printed_fraction(text).map(|ratio| ratio.to_string());
        // Fraction.limit_denominator(1000), then kept only within the rounding of the print.
        for (text, ratio) in [("0.708333333333", "17/24"), ("0.7083", "7083/10000"), ("3.14159265358979", "314159265358979/100000000000000"), ("-0.333333333333", "-1/3"), ("1.50", "3/2"), ("12", "12"),
            ("0.0005", "1/2000"), ("0.123456789012", "30864197253/250000000000"), ("2.6180339887", "26180339887/10000000000"), ("1e-3", "1/1000"), ("0.6666666667", "2/3"), ("41.666666666667", "125/3")] {
            assert_eq!(read(text).as_deref(), Some(ratio), "{text}");
        }
        assert_eq!(read("x"), None);
        let limited = |text: &str| Ratio::of(Dec::read(text).unwrap()).limited(1000).to_string();
        assert_eq!((limited("0.7083"), limited("3.14159265358979"), limited("0.0005"), limited("2.6180339887"), limited("0.123456789012")), ("692/977".to_string(), "355/113".to_string(), "0".to_string(), "2584/987".to_string(), "10/81".to_string()));
        assert_eq!((column_index("A"), column_index("z"), column_index("AA")), (0, 25, 26));
    }

    #[test]
    fn a_number_is_written_as_percent_g_writes_it() {
        for (value, digits, text) in [(1.0 / 24.0, 10, "0.04166666667"), (0.5, 10, "0.5"), (5.0, 10, "5"), (1e-7, 10, "1e-07"), (12345678901.0, 10, "1.23456789e+10"), (17.0 / 24.0, 12, "0.708333333333"),
            (0.0001, 10, "0.0001"), (123456.789, 15, "123456.789"), (0.1 + 0.2, 15, "0.3"), (1e15, 15, "1e+15"), (1e14, 15, "100000000000000"), (99999999999.5, 10, "1e+11"), (0.0, 10, "0"), (-2.5, 10, "-2.5")] {
            assert_eq!(general(value, digits), text);
        }
    }

    #[test]
    fn the_transforms_give_what_summing_gives() {
        let mut dice = Dice(1);
        let x: Vec<f64> = (0..75).map(|_| dice.normal(0.0, 1.0)).collect();
        let quick = autocorrelation(&x, 26);
        for (lag, value) in quick.iter().enumerate() {
            let slow: f64 = x.iter().zip(&x[lag..]).map(|(a, b)| a * b).sum();
            assert!((value - slow).abs() < 1e-9, "{lag}: {value} {slow}");
        }
        // Two blocks of 21, a length that is no power of two: Pearson's r at the best of the 21 turns.
        let (a, b): (Vec<f64>, Vec<f64>) = (x[..21].to_vec(), x[30..51].to_vec());
        let r = |a: &[f64], b: &[f64], turn: usize| {
            let (ma, mb) = (a.iter().sum::<f64>() / 21.0, b.iter().sum::<f64>() / 21.0);
            let top: f64 = (0..21).map(|n| (a[(n + turn) % 21] - ma) * (b[n] - mb)).sum();
            top / (a.iter().map(|v| (v - ma).powi(2)).sum::<f64>() * b.iter().map(|v| (v - mb).powi(2)).sum::<f64>()).sqrt()
        };
        let best = (0..21).map(|turn| r(&a, &b, turn)).fold(f64::NEG_INFINITY, f64::max);
        assert!((circular_r(&a, &b) - best).abs() < 1e-12, "{} {best}", circular_r(&a, &b));
        let turned: Vec<f64> = (0..21).map(|n| a[(n + 5) % 21]).collect();
        assert!((circular_r(&a, &turned) - 1.0).abs() < 1e-12);
        assert_eq!(circular_r(&[1.0; 21], &a), 0.0);
    }

    #[test]
    fn medians_are_as_numpy_and_scipy_give_them() {
        assert_eq!((median(&[3.0, 1.0, 2.0]), median(&[4.0, 1.0, 3.0, 2.0])), (2.0, 2.5));
        assert_eq!(fold(&[1.0, 10.0, 2.0, 20.0, 9.0, 30.0, 7.0], 2), [2.0, 20.0]);
        // The window of 31 round each value, the ends repeated past the series.
        let mut dice = Dice(5);
        let r: Vec<f64> = (0..100).map(|_| dice.whole(-9, 10) as f64).collect();
        let slow: Vec<f64> = (0..100i64).map(|i| median(&(i - 15..=i + 15).map(|k| r[k.clamp(0, 99) as usize]).collect::<Vec<f64>>())).collect();
        assert_eq!(running_median(&r, 31), slow);
        assert_eq!(running_median(&[2.0, 9.0, 4.0], 31), [2.0, 4.0, 4.0]);
        assert_eq!((scale(&[1.0, 2.0, 3.0, 4.0, 100.0]), scale(&[1.0, 1.0, 1.0, 3.0])), (1.4826, 0.75f64.sqrt()));
        // The longest run of numbers no word or gap breaks, the first of two as long.
        assert_eq!(series(&words(&["1", "2", "", "3", "4", "x", "5", "6", "7", "nan", "8"])), [5.0, 6.0, 7.0]);
        assert_eq!(series(&words(&["1", "2", "", "3", "4"])), [1.0, 2.0]);
    }
}
