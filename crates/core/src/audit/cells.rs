//! What every check of 核查 reads a table by: a table as named columns of the words in its cells (`Table`), where
//! each value sits in its file (`Place`), what a check found (`Finding`), and the small questions the checks ask of
//! a cell or a column over and over (is it a number, how many digits was it written with, is the column a label, an
//! index, a score). A cell is always the words a person reads in it: a check that needs a number reads it off the
//! words (`number`), so the digits a value was printed with are never lost on the way.
//!
//! The chance of a count (`chi2_sf`, `poisson_sf`, `binom_sf`, `t_sf`) is worked out here too: nothing of the
//! checks reaches outside or needs more than this file and `regex`.

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

/// At or past this a cell is a sentinel (DBL_MAX, 1e30), not a measurement.
pub const MISSING: f64 = 1e28;
/// Significant digits a value needs before meeting it again means anything.
pub const MIN_SIG: usize = 5;

/// One column of a table: its name, and the words of its cells from the top ("" for an empty one).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Column {
    pub name: String,
    pub cells: Vec<String>,
}

impl Column {
    pub fn new(name: &str, cells: &[&str]) -> Column {
        Column { name: name.to_string(), cells: cells.iter().map(|cell| cell.to_string()).collect() }
    }

    /// The cells that hold something.
    pub fn filled(&self) -> Vec<String> {
        self.cells.iter().filter(|cell| !cell.is_empty()).cloned().collect()
    }
}

/// Where a table's values sit in its file. An ordinary table has a row of the file for each value and a column's
/// letters for each column; one stored a group per row (`sideways`) has it the other way round.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    pub sideways: bool,
    /// For each value of a column, from the top: the file's row number, or for a sideways table the letters of
    /// the file's column it stands in.
    pub along: Vec<String>,
    /// For each column, in the table's order: its letters, or for a sideways table its row number. Empty for a
    /// column the file has no place for.
    pub across: Vec<String>,
}

impl Place {
    /// The cell of a value as a spreadsheet names it (`C12`), or `name[3]` where the file has no place for it.
    pub fn cell(&self, columns: &[Column], column: usize, index: usize) -> String {
        match (self.across.get(column).filter(|place| !place.is_empty()), self.along.get(index)) {
            (Some(across), Some(along)) if self.sideways => format!("{along}{across}"),
            (Some(across), Some(along)) => format!("{across}{along}"),
            _ => format!("{}[{}]", columns.get(column).map_or("", |column| column.name.as_str()), index + 1),
        }
    }

    /// 「第 6–8 行」 as the checks count (data rows from 1) said as the file numbers them (「第 8–10 行」), or
    /// as its columns (「第 G–I 列」) for a table stored sideways, where the data rows are the file's columns.
    pub fn in_file(&self, text: &str) -> String {
        static ROWS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"第 (\d+)(?:–(\d+))? 行").unwrap());
        if self.along.is_empty() { return text.to_string() }
        let unit = if self.sideways { "列" } else { "行" };
        let name = |n: &str| n.parse::<usize>().ok().filter(|n| (1..=self.along.len()).contains(n)).map_or(n.to_string(), |n| self.along[n - 1].clone());
        ROWS.replace_all(text, |found: &regex::Captures| format!("第 {}{} {unit}", name(&found[1]), found.get(2).map_or(String::new(), |to| format!("–{}", name(to.as_str()))))).into_owned()
    }
}

/// A statistics table as it stands in the sheet, for a finding about one: where it starts, its header, its rows
/// (the first 24) and the rows the finding is about.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BlockView {
    pub at: String,
    pub header: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub hits: Vec<usize>,
}

/// One table's part in a finding that sets two tables side by side.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Side {
    /// The table's place in the list the check was given.
    pub table: usize,
    pub cells: Vec<(usize, usize)>,
    pub whole: Vec<usize>,
}

/// What a check found in a table: a lead for a person to look at, never a verdict.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Finding {
    /// What kind of thing it is, a key of `KINDS`.
    pub kind: String,
    /// What it is about, in words: the columns, the rows.
    pub target: String,
    /// How much it weighs, 0 to 100: what findings are sorted by, not a probability.
    pub score: f64,
    pub detail: String,
    /// The cells it names: (the column's place in the table, the value's place in the column).
    pub cells: Vec<(usize, usize)>,
    /// The columns it is about as a whole.
    pub whole: Vec<usize>,
    /// For a finding about a statistics table: that table.
    pub block: Option<BlockView>,
    /// For a finding across tables: each table's part.
    pub sides: Vec<Side>,
}

impl Finding {
    /// A finding about cells or whole columns of one table (the `_copy_finding` of the checks).
    pub fn of(kind: &str, score: f64, target: impl Into<String>, detail: impl Into<String>, cells: Vec<(usize, usize)>, whole: Vec<usize>) -> Finding {
        Finding { kind: kind.to_string(), target: target.into(), score, detail: detail.into(), cells, whole, ..Default::default() }
    }
}

/// The kinds of finding, strongest evidence first, with what each is called. The four last describe a label or how a
/// column's digits are spread, not one impossible number: their score is capped (`WEAK_CAP`).
pub const KINDS: [(&str, &str); 11] = [
    ("copied_values", "数值重复"),
    ("copied_across_sheets", "跨表重复"),
    ("stats_recompute", "统计量复算不符"),
    ("rounding", "取整断层"),
    ("fixed_relation", "固定关系"),
    ("grim", "均值不可能（GRIM）"),
    ("stats_internal", "统计表自相矛盾"),
    ("stats_labels", "统计标签"),
    ("last_digit", "末位数字分布"),
    ("benford", "首位数字分布"),
    ("decimal_consistency", "小数位"),
];
pub const WEAK: [&str; 4] = ["stats_labels", "last_digit", "benford", "decimal_consistency"];
pub const WEAK_CAP: f64 = 40.0;

pub fn kind_label(kind: &str) -> &'static str {
    KINDS.iter().find(|(key, _)| *key == kind).map_or("", |(_, label)| label)
}

/// Where a score stands: `critical`, `high`, `medium` or `low`.
pub fn band(score: f64) -> &'static str {
    if score >= 75.0 { "critical" } else if score >= 50.0 { "high" } else if score >= 25.0 { "medium" } else { "low" }
}

// ---- a cell

/// A cell's words as a number that can be a measurement. "NaN" and "inf" in an exported sheet mark missing
/// values, and so do the out-of-range sentinels some instruments write (1.7976931348623157e308).
pub fn number(text: &str) -> Option<f64> {
    let text = text.trim();
    // What reads as a number to `parse` and is none in a sheet: "infinity", "nan" (both out of range below), and
    // nothing else; a thousands comma or a percent sign makes a cell words.
    let value: f64 = text.parse().ok()?;
    (value > -MISSING && value < MISSING).then_some(value)
}

/// How many digits a value was written with after its point.
pub fn places(text: &str) -> usize {
    text.trim().split_once('.').map_or(0, |(_, after)| after.chars().count())
}

/// How many significant digits a value was written with: zeros at the end of a whole number are none.
pub fn significant(text: &str) -> usize {
    let digits = text.trim_start_matches('-').replace('.', "");
    let digits = digits.trim_start_matches('0');
    if text.contains('.') { digits.len() } else { digits.trim_end_matches('0').len() }
}

/// A nonzero value written with four significant digits or more.
pub fn precise(text: &str) -> Option<f64> {
    let text = text.trim();
    let value = number(text)?;
    (value != 0.0 && !text.to_lowercase().contains('e') && significant(text) >= 4).then_some(value)
}

/// Whether meeting this value again says something: five significant digits, fewer than eight places, and not a
/// small fraction written out.
pub fn informative(text: &str) -> bool {
    let text = text.trim();
    !text.is_empty() && number(text).is_some() && !text.to_lowercase().contains('e') && significant(text) >= MIN_SIG && places(text) < 8 && !small_ratio(text)
}

/// k/n or k/n × 100 with small counts (4/131 × 100 = 3.053435): long digits, little information.
pub fn small_ratio(text: &str) -> bool {
    let digits = places(text);
    if digits < 5 { return false }
    let Some(value) = number(text) else { return false };
    // A printed k/n differs from the true fraction by half a unit in the last place, no more; a looser tolerance
    // lets any number pass, since every value is near some fraction.
    [(value, digits as i32), (value / 100.0, digits as i32 + 2)].into_iter().any(|(scaled, digits)| {
        let (top, bottom) = nearest_fraction(scaled, 1000);
        top.abs() <= 1000 && (top as f64 / bottom as f64 - scaled).abs() <= 0.6 * 10f64.powi(-digits)
    })
}

/// The fraction nearest to `value` whose denominator is at most `most` (continued fractions, as Python's
/// `Fraction.limit_denominator`).
pub fn nearest_fraction(value: f64, most: i64) -> (i64, i64) {
    if !value.is_finite() || value.abs() > 1e15 { return (0, 1) }
    let sign = if value < 0.0 { -1 } else { 1 };
    let x = value.abs();
    let (mut p0, mut q0, mut p1, mut q1) = (0i64, 1i64, 1i64, 0i64);
    let mut rest = x;
    loop {
        let a = rest.floor() as i64;
        let q2 = q0 + a * q1;
        if q2 > most { break }
        (p0, q0, p1, q1) = (p1, q1, p0 + a * p1, q2);
        let part = rest - a as f64;
        // The fraction is the value itself, as near as a float tells.
        if part < 1e-12 || (p1 as f64 / q1 as f64 - x).abs() <= f64::EPSILON * x { return (sign * p1, q1) }
        rest = 1.0 / part;
    }
    // The last step taken part of the way, when that comes nearer than the step before.
    let k = (most - q0) / q1;
    let (pk, qk) = (p0 + k * p1, q0 + k * q1);
    if (pk as f64 / qk as f64 - x).abs() < (p1 as f64 / q1 as f64 - x).abs() { (sign * pk, qk) } else { (sign * p1, q1) }
}

/// Half a unit in the last digit a value is written with at its shortest: the most its rounding can hide. A whole
/// number is written to its ones (1200 hides 0.5 at most), as the first tool reads it off a float's `repr`.
pub fn half_unit(value: f64) -> f64 {
    if !value.is_finite() { return 0.5 }
    let written = format!("{value:e}");
    let (mantissa, exponent) = written.split_once('e').unwrap_or((&written, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let decimals = mantissa.split_once('.').map_or(0, |(_, after)| after.len()) as i32;
    // Written plainly (from 0.0001 up to sixteen digits) the digits before the point all count.
    let last = if (-4..16).contains(&exponent) { (exponent - decimals).min(0) } else { exponent - decimals };
    0.5 * 10f64.powf(last as f64)
}

/// A name as it is compared: without its spaces, lowercase.
pub fn key(name: &str) -> String {
    name.split_whitespace().collect::<String>().to_lowercase()
}

/// A number written out exactly: its digits as a whole number and how many of them stand after the point. Sums
/// and differences of printed values are exact in it, where a float's are not (0.1 + 0.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dec {
    pub digits: i128,
    pub scale: u32,
}

impl Dec {
    /// A cell's words as an exact number: a plain decimal or one with a power of ten, at most 30 digits. None
    /// for text, a blank or a sentinel, as `number`.
    pub fn read(text: &str) -> Option<Dec> {
        let text = text.trim();
        number(text)?;
        let lower = text.to_lowercase();
        let (mantissa, power) = match lower.split_once('e') {
            Some((mantissa, power)) => (mantissa, power.parse::<i32>().ok()?),
            None => (lower.as_str(), 0),
        };
        let (negative, mantissa) = match mantissa.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, mantissa.strip_prefix('+').unwrap_or(mantissa)),
        };
        let (whole, part) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        if !whole.bytes().chain(part.bytes()).all(|b| b.is_ascii_digit()) || whole.len() + part.len() == 0 || whole.len() + part.len() > 30 { return None }
        let digits: i128 = format!("{whole}{part}").parse().ok()?;
        let mut scale = part.len() as i32 - power;
        let mut digits = if negative { -digits } else { digits };
        while scale < 0 {
            digits = digits.checked_mul(10)?;
            scale += 1;
        }
        (scale <= 30).then_some(Dec { digits, scale: scale as u32 })
    }

    /// Both written with the same number of places.
    fn aligned(self, other: Dec) -> Option<(i128, i128, u32)> {
        let scale = self.scale.max(other.scale);
        let lift = |dec: Dec| 10i128.checked_pow(scale - dec.scale).and_then(|by| dec.digits.checked_mul(by));
        Some((lift(self)?, lift(other)?, scale))
    }

    pub fn minus(self, other: Dec) -> Option<Dec> {
        let (a, b, scale) = self.aligned(other)?;
        Some(Dec { digits: a.checked_sub(b)?, scale }.reduced())
    }

    pub fn plus(self, other: Dec) -> Option<Dec> {
        let (a, b, scale) = self.aligned(other)?;
        Some(Dec { digits: a.checked_add(b)?, scale }.reduced())
    }

    /// Without the zeros at its end: 1.50 and 1.5 are one number and compare equal once reduced.
    pub fn reduced(mut self) -> Dec {
        while self.scale > 0 && self.digits % 10 == 0 {
            self.digits /= 10;
            self.scale -= 1;
        }
        self
    }

    pub fn is_zero(self) -> bool {
        self.digits == 0
    }

    pub fn value(self) -> f64 {
        self.digits as f64 / 10f64.powi(self.scale as i32)
    }

    /// Which of two is the greater, by value: 1.0 and 1.00 are equal here, which `==` (the digits as written) does not say.
    pub fn compare(self, other: Dec) -> std::cmp::Ordering {
        match self.aligned(other) {
            Some((a, b, _)) => a.cmp(&b),
            None => self.value().total_cmp(&other.value()),
        }
    }
}

// ---- a column

/// A dose, time or other variable of the design, by the column's name: its values are set, not measured.
pub fn design(name: &str) -> bool {
    static DESIGN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(dpi|dpa|hpi|hpt|dat|day|days|time|hour|hours|h|min|week|weeks|dose|conc\.?|concentration|temperature|temp|age|replicate|rep)\b").unwrap());
    DESIGN.is_match(name.trim())
}

/// Whether a column is words: half of what it holds, and two cells at least, are no numbers.
pub fn is_label(cells: &[String]) -> bool {
    let filled: Vec<&String> = cells.iter().filter(|cell| !cell.is_empty()).collect();
    let words = filled.iter().filter(|cell| number(cell).is_none()).count();
    words as f64 >= (0.5 * filled.len() as f64).max(2.0)
}

/// Replicate numbers or row ids: 1, 2, 3, … n. Every cell is a whole number, each one more than the last.
pub fn is_index(cells: &[String]) -> bool {
    let Some(numbers) = cells.iter().map(|cell| cell.trim().parse::<f64>().ok()).collect::<Option<Vec<f64>>>() else { return false };
    numbers.iter().all(|n| n.fract() == 0.0 && n.is_finite()) && numbers.iter().enumerate().all(|(i, n)| *n == numbers[0] + i as f64)
}

/// m when (almost) every value is a whole multiple of 1/m: means of m replicates, counts times a dilution factor
/// over m, half-point scores. The tolerance follows the printed precision, with room for a spreadsheet's noise
/// (254999.9999); an m is tried only where that tolerance can still tell a lattice from ordinary decimals.
pub fn lattice_step(cells: &[String]) -> Option<u32> {
    let numbers: Vec<(f64, i32)> = cells.iter().filter_map(|cell| number(cell).map(|value| (value, places(cell) as i32))).collect();
    // Whole numbers sit on every lattice, so only the others are evidence for one.
    let fractional: Vec<(f64, i32)> = numbers.iter().copied().filter(|(value, _)| (value - value.round()).abs() > 1e-6).collect();
    let mut distinct: Vec<f64> = fractional.iter().map(|(value, _)| *value).collect();
    distinct.sort_by(f64::total_cmp);
    distinct.dedup();
    // One value repeated is a pile, not evidence of a lattice.
    if numbers.len() < 10 || fractional.len() < 5 || distinct.len() < 3 { return None }
    (2..13u32).find(|m| {
        let tolerance = |places: i32| (*m as f64 * 0.5 * 10f64.powi(-places)).max(5e-4);
        let usable: Vec<&(f64, i32)> = fractional.iter().filter(|(_, places)| tolerance(*places) < 0.25).collect();
        if usable.len() < 5 { return false }
        let hits = usable.iter().filter(|(value, places)| (value * *m as f64 - (value * *m as f64).round()).abs() <= tolerance(*places)).count();
        hits as f64 >= 0.95 * usable.len() as f64
    })
}

/// Many readings on a few dozen values: raw instrument output on its ADC step (k × 3.0517578) prints six digits,
/// but values meet by chance, within a row, a ratio or another table.
pub fn piled(cells: &[String]) -> bool {
    let numbers: Vec<f64> = cells.iter().filter_map(|cell| number(cell)).collect();
    numbers.len() >= 50 && (distinct(&numbers) as f64) < 0.1 * numbers.len() as f64
}

/// Scores and small counts: coincidences between columns are expected, not suspicious.
pub fn discrete(cells: &[String]) -> bool {
    if lattice_step(cells).is_some() { return true }
    let numbers: Vec<f64> = cells.iter().filter_map(|cell| number(cell)).collect();
    if numbers.is_empty() { return false }
    let different = distinct(&numbers);
    // A score scale or small counts: whole or half steps over a small range (large whole readings such as
    // luminescence counts stay continuous).
    let scale = numbers.iter().all(|n| (n * 2.0 - (n * 2.0).round()).abs() < 1e-9) && numbers.iter().fold(0f64, |most, n| most.max(n.abs())) <= 100.0 && different <= 20;
    // Eight values in eight rows is not a scale.
    let repeated = different <= 10 && different as f64 <= 0.5 * numbers.len() as f64;
    scale || repeated || piled(cells)
}

/// How many different numbers there are.
pub fn distinct(numbers: &[f64]) -> usize {
    let mut sorted: Vec<f64> = numbers.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted.dedup();
    sorted.len()
}

/// Whether a column's numbers (eight or more) go one way nine steps in ten.
pub fn sorted(cells: &[String]) -> bool {
    let numbers: Vec<f64> = cells.iter().filter_map(|cell| number(cell)).collect();
    if numbers.len() < 8 { return false }
    let steps: Vec<f64> = numbers.windows(2).map(|pair| pair[1] - pair[0]).collect();
    let most = 0.9 * steps.len() as f64;
    steps.iter().filter(|d| **d <= 0.0).count() as f64 >= most || steps.iter().filter(|d| **d >= 0.0).count() as f64 >= most
}

/// A dose, time or dilution axis: equal steps or equal ratios.
pub fn ladder(values: &[f64]) -> bool {
    let steps: Vec<f64> = values.windows(2).map(|pair| pair[1] - pair[0]).collect();
    if steps.iter().all(|step| (step - steps[0]).abs() <= 1e-9 * steps[0].abs().max(1.0)) { return true }
    let ratios: Vec<f64> = values.windows(2).filter(|pair| pair[0] != 0.0).map(|pair| pair[1] / pair[0]).collect();
    ratios.len() == steps.len() && ratios.iter().all(|ratio| (ratio - ratios[0]).abs() <= 1e-6 * ratios[0].abs())
}

/// The columns of measurements, by their place in the table: numbers, not labels, an index, a design variable,
/// a score or a lattice.
pub fn measured(columns: &[Column]) -> Vec<usize> {
    (0..columns.len()).filter(|at| {
        let column = &columns[*at];
        let filled = column.filled();
        column.cells.iter().any(|cell| number(cell).is_some()) && !is_label(&column.cells) && !design(&column.name) && !is_index(&filled) && !discrete(&filled)
    }).collect()
}

/// Readable row names from the text columns, carried down ("1h A17", "", "R108" reads "1h R108").
pub fn row_labels(columns: &[Column]) -> Vec<String> {
    let words = |cell: &String| !cell.is_empty() && number(cell).is_none();
    let text: Vec<&Column> = columns.iter().filter(|column| column.cells.iter().filter(|cell| words(cell)).count() as f64 >= (0.5 * column.cells.iter().filter(|cell| !cell.is_empty()).count() as f64).max(2.0)).collect();
    let rows = columns.iter().map(|column| column.cells.len()).max().unwrap_or(0);
    let mut carried = vec![String::new(); text.len()];
    (0..rows).map(|i| {
        for (k, column) in text.iter().enumerate() {
            if let Some(cell) = column.cells.get(i).filter(|cell| words(cell) && !matches!(cell.as_str(), "-" | "—" | "–" | "/")) { carried[k] = cell.clone() }
        }
        carried.iter().filter(|part| !part.is_empty()).cloned().collect::<Vec<_>>().join(" ")
    }).collect()
}

/// A row as a finding names it: by its label, else by its number among the data rows.
pub fn row_name(labels: &[String], i: usize) -> String {
    match labels.get(i).filter(|label| !label.is_empty()) {
        Some(label) => format!("「{label}」"),
        None => format!("第 {} 行", i + 1),
    }
}

/// The largest step every number sits on give or take `tol`, or 0 when there is none coarser than `tol`: values
/// worked out from coarser ones (a + 0.000603659, a / 1.37) carry more digits than information. The step divides
/// the smallest gap; each candidate is fitted anew point by point.
pub fn grid(numbers: &[f64], tol: f64) -> f64 {
    let mut points: Vec<f64> = numbers.to_vec();
    points.sort_by(f64::total_cmp);
    points.dedup();
    if points.len() < 8 { return 0.0 }
    let smallest = points.windows(2).map(|pair| pair[1] - pair[0]).fold(f64::INFINITY, f64::min);
    'tries: for j in 1..=200 {
        let mut step = smallest / j as f64;
        if step < 40.0 * tol { break }
        let (mut top, mut bottom) = (0.0, 0.0);
        for x in &points[1..] {
            let from = x - points[0];
            let n = (from / step).round();
            if (from - n * step).abs() > 0.25 * step { continue 'tries }
            (top, bottom) = (top + n * from, bottom + n * n);
            step = top / bottom;
        }
        if points.iter().all(|x| (x - points[0] - ((x - points[0]) / step).round() * step).abs() <= 2.0 * tol) { return step }
    }
    0.0
}

/// How far apart two values of a line can really be, at a given value: the printed step, or a coarser one the
/// values sit on, added (a column that moves in thousandths under nine printed decimals) or multiplied (2^-ΔΔCt
/// from Ct values of two decimals moves in hundredths of log2).
pub fn grain(texts: &[String]) -> impl Fn(f64) -> f64 + use<> {
    let numbers: Vec<f64> = texts.iter().filter_map(|text| number(text)).collect();
    let most = texts.iter().filter(|text| number(text).is_some()).map(|text| places(text)).max().unwrap_or(0);
    let half = 0.5 * 10f64.powi(-(most as i32));
    let added = (2.0 * half).max(grid(&numbers, half));
    let positive: Vec<f64> = numbers.iter().copied().filter(|v| *v > 0.0).collect();
    let logged = if !positive.is_empty() && positive.len() == numbers.len() {
        grid(&positive.iter().map(|v| v.ln()).collect::<Vec<_>>(), positive.iter().map(|v| half / v).fold(0.0, f64::max))
    } else {
        0.0
    };
    move |value: f64| added.max(value.abs() * logged)
}

// ---- chance

/// ln Γ(x), x > 0 (Lanczos).
pub fn ln_gamma(x: f64) -> f64 {
    const G: [f64; 9] = [0.999_999_999_999_809_9, 676.520_368_121_885_1, -1_259.139_216_722_402_8, 771.323_428_777_653_1, -176.615_029_162_140_6, 12.507_343_278_686_905, -0.138_571_095_265_720_12, 9.984_369_578_019_572e-6, 1.505_632_735_149_311_6e-7];
    if x < 0.5 { return (std::f64::consts::PI / (std::f64::consts::PI * x).sin()).ln() - ln_gamma(1.0 - x) }
    let x = x - 1.0;
    let t = x + 7.5;
    let sum = G.iter().enumerate().skip(1).fold(G[0], |sum, (i, g)| sum + g / (x + i as f64));
    0.5 * (2.0 * std::f64::consts::PI).ln() + (x + 0.5) * t.ln() - t + sum.ln()
}

/// The regularised incomplete gamma function's upper part Q(a, x): the chance that a gamma variable of shape a
/// is past x.
pub fn gamma_q(a: f64, x: f64) -> f64 {
    if x <= 0.0 || a <= 0.0 { return 1.0 }
    let scale = (-x + a * x.ln() - ln_gamma(a)).exp();
    if x < a + 1.0 {
        // The series of the lower part.
        let (mut term, mut sum, mut n) = (1.0 / a, 1.0 / a, a);
        for _ in 0..1000 {
            n += 1.0;
            term *= x / n;
            sum += term;
            if term.abs() < sum.abs() * 1e-16 { break }
        }
        (1.0 - sum * scale).clamp(0.0, 1.0)
    } else {
        // The continued fraction of the upper part (Lentz).
        let tiny = 1e-300;
        let mut b = x + 1.0 - a;
        let mut c = 1.0 / tiny;
        let mut d = 1.0 / b;
        let mut h = d;
        for i in 1..1000 {
            let an = -(i as f64) * (i as f64 - a);
            b += 2.0;
            d = an * d + b;
            if d.abs() < tiny { d = tiny }
            c = b + an / c;
            if c.abs() < tiny { c = tiny }
            d = 1.0 / d;
            let delta = d * c;
            h *= delta;
            if (delta - 1.0).abs() < 1e-16 { break }
        }
        (scale * h).clamp(0.0, 1.0)
    }
}

/// The chance that a chi-square variable of `df` degrees of freedom is `x` or more.
pub fn chi2_sf(x: f64, df: f64) -> f64 {
    gamma_q(df / 2.0, x / 2.0)
}

/// The chance of `k` events or more where `mean` are expected (Poisson). `k` may be 0 or less: certain.
pub fn poisson_at_least(k: i64, mean: f64) -> f64 {
    if k <= 0 { return 1.0 }
    if mean <= 0.0 { return 0.0 }
    1.0 - gamma_q(k as f64, mean)
}

/// The regularised incomplete beta function I_x(a, b).
pub fn beta_i(x: f64, a: f64, b: f64) -> f64 {
    if x <= 0.0 { return 0.0 }
    if x >= 1.0 { return 1.0 }
    let front = (ln_gamma(a + b) - ln_gamma(a) - ln_gamma(b) + a * x.ln() + b * (1.0 - x).ln()).exp();
    // The continued fraction converges fast on the near side of the mean; the far side is the other tail.
    if x > (a + 1.0) / (a + b + 2.0) { return 1.0 - beta_i(1.0 - x, b, a) }
    let tiny = 1e-300;
    let (mut c, mut d) = (1.0, 1.0 - (a + b) * x / (a + 1.0));
    if d.abs() < tiny { d = tiny }
    d = 1.0 / d;
    let mut h = d;
    for m in 1..500 {
        let m = m as f64;
        for step in [m * (b - m) * x / ((a + 2.0 * m - 1.0) * (a + 2.0 * m)), -(a + m) * (a + b + m) * x / ((a + 2.0 * m) * (a + 2.0 * m + 1.0))] {
            d = 1.0 + step * d;
            if d.abs() < tiny { d = tiny }
            c = 1.0 + step / c;
            if c.abs() < tiny { c = tiny }
            d = 1.0 / d;
            h *= d * c;
        }
        if (d * c - 1.0).abs() < 1e-15 { break }
    }
    (front * h / a).clamp(0.0, 1.0)
}

/// The chance of `k` successes or more in `n` tries of chance `p` each (binomial). `k` may be 0 or less: certain.
pub fn binom_at_least(k: i64, n: u64, p: f64) -> f64 {
    if k <= 0 { return 1.0 }
    if k as u64 > n { return 0.0 }
    beta_i(p, k as f64, (n - k as u64) as f64 + 1.0)
}

/// The chance that Student's t with `df` degrees of freedom is past `t` (one tail).
pub fn t_sf(t: f64, df: f64) -> f64 {
    let tail = 0.5 * beta_i(df / (df + t * t), df / 2.0, 0.5);
    if t >= 0.0 { tail } else { 1.0 - tail }
}

/// The t that `p` of Student's distribution with `df` degrees of freedom lies under (by halving).
pub fn t_ppf(p: f64, df: f64) -> f64 {
    if p <= 0.0 { return f64::NEG_INFINITY }
    if p >= 1.0 { return f64::INFINITY }
    let (mut low, mut high) = (-1e6, 1e6);
    for _ in 0..200 {
        let middle = 0.5 * (low + high);
        if 1.0 - t_sf(middle, df) < p { low = middle } else { high = middle }
    }
    0.5 * (low + high)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn a_cell_is_read_as_its_words_say() {
        assert_eq!(number(" 1.50 "), Some(1.5));
        assert_eq!(number("1e-3"), Some(0.001));
        for none in ["", "NaN", "inf", "-inf", "1e30", "1.7976931348623157e308", "12%", "1,234", "n/a"] { assert_eq!(number(none), None, "{none}") }
        assert_eq!((places("3.40"), places("12"), significant("0.00120"), significant("1200"), significant("-12.0")), (2, 0, 3, 2, 3));
        assert_eq!((precise("12.34"), precise("0.5"), precise("1.234e5")), (Some(12.34), None, None));
        assert!(informative("3.0531") && !informative("3.05") && !informative("0.123456789"));
        // 4/131 × 100, and a reading that is no small fraction.
        assert!(small_ratio("3.053435") && !small_ratio("7.389056") && !small_ratio("12.34") && !informative("3.053435") && informative("7.389056"));
        assert_eq!((half_unit(1.25), half_unit(1200.0), half_unit(0.001)), (0.005, 0.5, 0.0005));
        assert_eq!(key(" WT  Mock "), "wtmock");
    }

    #[test]
    fn a_fraction_is_found_as_python_finds_it() {
        assert_eq!(nearest_fraction(0.03053435, 1000), (4, 131));
        assert_eq!(nearest_fraction(std::f64::consts::PI, 1000), (355, 113));
        assert_eq!(nearest_fraction(-0.5, 1000), (-1, 2));
        assert_eq!(nearest_fraction(0.3333, 10), (1, 3));
    }

    #[test]
    fn an_exact_decimal_keeps_its_digits() {
        let (a, b) = (Dec::read("0.1").unwrap(), Dec::read("0.2").unwrap());
        assert_eq!(a.plus(b), Dec::read("0.3"));
        assert_eq!(Dec::read("12.50").unwrap().reduced(), Dec::read("12.5").unwrap());
        assert_eq!(Dec::read("1.5e2").unwrap().reduced(), Dec { digits: 150, scale: 0 });
        assert_eq!(Dec::read("1.5e-2").unwrap(), Dec { digits: 15, scale: 3 });
        assert_eq!(Dec::read("7.25").unwrap().minus(Dec::read("7.2").unwrap()).map(Dec::value), Some(0.05));
        assert!(Dec::read("abc").is_none() && Dec::read("").is_none() && Dec::read("1e30").is_none());
        assert_eq!(Dec::read("2.0").unwrap().compare(Dec::read("2").unwrap()), std::cmp::Ordering::Equal);
    }

    #[test]
    fn a_column_is_told_by_what_it_holds() {
        assert!(is_label(&cells(&["WT", "KO", "1"])) && !is_label(&cells(&["1", "2", "x"])));
        assert!(is_index(&cells(&["3", "4", "5"])) && !is_index(&cells(&["1", "2", "4"])) && !is_index(&cells(&["1", "x"])));
        // Means of three replicates sit on thirds.
        let thirds = cells(&["1.33", "2.67", "3", "4.33", "5.67", "6", "7.33", "8.67", "9", "10.33", "11.67"]);
        assert_eq!(lattice_step(&thirds), Some(3));
        assert!(discrete(&thirds) && discrete(&cells(&["1", "2", "2", "3", "1", "2", "3", "3"])));
        let readings = cells(&["12.31", "45.02", "33.87", "21.44", "56.91", "40.13", "18.75", "29.66", "61.08", "37.52"]);
        assert!(lattice_step(&readings).is_none() && !discrete(&readings));
        assert!(sorted(&cells(&["1", "2", "3", "4", "5", "6", "7", "8"])) && !sorted(&readings));
        assert!(ladder(&[1.0, 2.0, 4.0, 8.0]) && ladder(&[0.0, 5.0, 10.0]) && !ladder(&[1.0, 2.0, 5.0]));
        assert!(design("Time (h)") && design("dose") && !design("timepoint_value"));
        let columns = vec![Column::new("Sample", &["a", "b", "c"]), Column::new("Day", &["1", "2", "3"]), Column::new("Height", &["12.31", "45.02", "33.87"])];
        assert_eq!(measured(&columns), vec![2]);
        assert_eq!(row_labels(&[Column::new("Time", &["1h", "", "2h"]), Column::new("Line", &["A17", "R108", "A17"])]), vec!["1h A17", "1h R108", "2h A17"]);
    }

    #[test]
    fn a_step_under_the_printed_digits_is_found() {
        // Readings that move in steps of 0.125 under five printed places.
        let numbers: Vec<f64> = [3, 7, 8, 12, 19, 21, 30, 34, 41, 55].iter().map(|k| 2.0 + *k as f64 * 0.125).collect();
        assert!((grid(&numbers, 0.000005) - 0.125).abs() < 1e-9);
        assert_eq!(grid(&[1.0, 2.0, 3.0], 0.005), 0.0);
    }

    #[test]
    fn a_place_names_cells_as_the_file_does() {
        let columns = vec![Column::new("WT", &["1", "2"]), Column::new("KO", &["3", "4"])];
        let place = Place { sideways: false, along: vec!["5".into(), "6".into()], across: vec!["B".into(), "C".into()] };
        assert_eq!((place.cell(&columns, 1, 0), place.cell(&columns, 0, 5)), ("C5".to_string(), "WT[6]".to_string()));
        assert_eq!(place.in_file("第 1–2 行与第 2 行"), "第 5–6 行与第 6 行");
        let sideways = Place { sideways: true, along: vec!["B".into(), "C".into()], across: vec!["3".into(), "4".into()] };
        assert_eq!((sideways.cell(&columns, 1, 0), sideways.in_file("第 2 行")), ("B4".to_string(), "第 C 列".to_string()));
    }

    #[test]
    fn chances_agree_with_the_tables() {
        let near = |a: f64, b: f64| (a - b).abs() <= 1e-6 * b.abs().max(1e-12) + 1e-12;
        // scipy: chi2.sf(16.92, 9), chi2.sf(3.84, 1), poisson.sf(2, 0.5), binom.sf(2, 10, 0.1), t.sf(2.0, 10), t.ppf(0.975, 10)
        assert!(near(chi2_sf(16.918977604620448, 9.0), 0.05), "{}", chi2_sf(16.918977604620448, 9.0));
        assert!(near(chi2_sf(3.841458820694124, 1.0), 0.05));
        assert!(near(poisson_at_least(3, 0.5), 0.014387677966970687), "{}", poisson_at_least(3, 0.5));
        assert!(near(binom_at_least(3, 10, 0.1), 0.0701908264), "{}", binom_at_least(3, 10, 0.1));
        assert!(near(t_sf(2.0, 10.0), 0.036694017385370196), "{}", t_sf(2.0, 10.0));
        assert!((t_ppf(0.975, 10.0) - 2.2281388519649385).abs() < 1e-6);
        assert!(near(ln_gamma(10.0), 12.801827480081469));
        assert_eq!((poisson_at_least(0, 3.0), binom_at_least(0, 5, 0.5), binom_at_least(6, 5, 0.5)), (1.0, 1.0, 0.0));
    }
}
