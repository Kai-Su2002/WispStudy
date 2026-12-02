//! What a column's digits say: how its last and first digits are spread, how many places it is written with,
//! whether two columns keep one exact relation, and whether a reported mean can come of whole numbers at all
//! (GRIM, GRIMMER). All but the last two describe a spread, not one impossible number: weak leads.
//!
//! The scores and the sentences are those of the tool these checks were first written in, digit for digit: a
//! number is rounded and written out here as Python does it (`rounded`, `repr`, `general`), and a column is added
//! up in numpy's order (`total`), so a column read by both comes to the same words.

use super::cells::{Column, Dec, Finding, binom_at_least, chi2_sf, discrete, lattice_step, number, places, t_sf};
use super::stats::{SD_NAMES, SEM_NAMES};
use regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

/// How unlikely a repeated fragment of decimals has to be before it counts as repetition.
pub const REPEAT_CHANCE: f64 = 1e-3;
/// A relation is only called fixed where the printed digits pin it down this closely: 3, 4 and 5 are too coarse
/// to tell 2× from 2.2×, 0.983333 is not.
const PRECISE: f64 = 1e-3;

/// What a test of a column's digits, or of two columns' relation, came to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tested {
    /// 0 to 100.
    pub score: f64,
    /// What it means, in a sentence.
    pub words: String,
    /// For the last digit: a harmless cause the digits are explained by (a key `artifact_note` knows). The test
    /// is then not applicable: reported, never scored.
    pub artifact: Option<&'static str>,
    /// For a relation of two columns: it is an exact ratio or an exact difference.
    pub exact: bool,
    /// How many values, or pairs of them, it was made of.
    pub n: usize,
    /// `low`, `medium`, `medium-high` or `high`.
    pub level: &'static str,
    /// For the spread of a digit: the chance of one this far from the expected.
    pub p: Option<f64>,
    /// For the spread of a digit: how often each came, by the digit (a first digit is never 0).
    pub digits: Vec<usize>,
    /// For the spread of a digit: its chi-square.
    pub chi_square: f64,
    /// For the spread of a digit: how far it is from the expected one. Of last digits the root mean square of the
    /// shares' distances from a tenth over 0.3, 1 at most; of first digits their mean distance from Benford's.
    pub deviation: f64,
    /// For the places: what counted against the column (`decimal_places_uniform`, `high_repetition`,
    /// `moderate_repetition`).
    pub factors: Vec<&'static str>,
    /// For a relation of two columns: what the differences, the ratios and a straight line came to, each None
    /// where it could not be asked.
    pub difference: Option<Fixed>,
    pub ratio: Option<Fixed>,
    pub line: Option<Line>,
}

/// The differences, or the ratios, of two columns row by row.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fixed {
    pub mean: f64,
    pub std: f64,
    /// The spread over the mean: infinite where the mean is nothing and the spread is something.
    pub cv: f64,
    /// One number fits every row, give or take what rounding hides.
    pub fixed: bool,
    /// Every row comes to the same number at six places.
    pub exact: bool,
}

/// The straight line through two columns.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub slope: f64,
    pub intercept: f64,
    pub r_squared: f64,
    pub p: f64,
    pub max_residual: f64,
    pub suspicious: bool,
}

/// What GRIM made of a table of reported means and sample sizes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Grim {
    pub score: f64,
    pub words: String,
    /// The columns read: the mean, the sample size, and the standard deviation when there is one.
    pub columns: Vec<usize>,
    /// How many rows were tested, and the rows (by their place in the columns) whose mean or SD cannot be.
    pub items: usize,
    pub inconsistent: Vec<usize>,
    /// Of those, the rows whose mean can be and whose SD cannot (GRIMMER).
    pub sd_inconsistent: Vec<usize>,
    /// `low`, `medium`, `medium-high` or `high`.
    pub level: &'static str,
}

// ---- numbers as the first tool wrote them

/// A number rounded to `places` as Python's `round` does it: to the nearest of what the float really is.
fn rounded(value: f64, places: usize) -> f64 {
    format!("{value:.places$}").parse().unwrap_or(value)
}

/// A number written as Python's `repr` writes one: its shortest digits, always with a point (2.0), and with a
/// power of ten past sixteen digits or under 0.0001 (1e-05).
fn repr(value: f64) -> String {
    if value.is_nan() { return "nan".to_string() }
    if value.is_infinite() { return if value > 0.0 { "inf" } else { "-inf" }.to_string() }
    let written = format!("{value:e}");
    let (mantissa, exponent) = written.split_once('e').unwrap_or((&written, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    if (-4..16).contains(&exponent) {
        let plain = format!("{value}");
        return if plain.contains('.') { plain } else { format!("{plain}.0") }
    }
    format!("{mantissa}e{}{:02}", if exponent < 0 { '-' } else { '+' }, exponent.abs())
}

/// A number written with `digits` significant digits and no zeros at its end, as Python's `:.{digits}g`.
fn general(value: f64, digits: usize) -> String {
    if value.is_nan() { return "nan".to_string() }
    if value.is_infinite() { return if value > 0.0 { "inf" } else { "-inf" }.to_string() }
    let digits = digits.max(1);
    let after = digits - 1;
    let written = format!("{value:.after$e}");
    let (mantissa, exponent) = written.split_once('e').unwrap_or((&written, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let trimmed = |text: &str| if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.').to_string() } else { text.to_string() };
    if exponent < -4 || exponent >= digits as i32 { return format!("{}e{}{:02}", trimmed(mantissa), if exponent < 0 { '-' } else { '+' }, exponent.abs()) }
    trimmed(&format!("{value:.*}", (digits as i32 - 1 - exponent) as usize))
}

/// A sum added up in the order numpy adds one (eight running sums, long columns by halves), so that a mean comes
/// to the same last digit here as there.
fn total(values: &[f64]) -> f64 {
    let n = values.len();
    if n < 8 { return values.iter().fold(0.0, |sum, value| sum + value) }
    if n > 128 {
        let half = n / 2 - (n / 2) % 8;
        return total(&values[..half]) + total(&values[half..])
    }
    let mut parts = [0f64; 8];
    parts.copy_from_slice(&values[..8]);
    let whole = n - n % 8;
    for chunk in values[8..whole].as_chunks::<8>().0 {
        for (part, value) in parts.iter_mut().zip(chunk) { *part += value }
    }
    values[whole..].iter().fold(((parts[0] + parts[1]) + (parts[2] + parts[3])) + ((parts[4] + parts[5]) + (parts[6] + parts[7])), |sum, value| sum + value)
}

fn mean(values: &[f64]) -> f64 {
    total(values) / values.len() as f64
}

/// The spread of all of them (not of a sample: divided by their number).
fn std(values: &[f64]) -> f64 {
    let middle = mean(values);
    (total(&values.iter().map(|value| (value - middle) * (value - middle)).collect::<Vec<_>>()) / values.len() as f64).sqrt()
}

/// The largest, and no number when one of them is none (a fold over `f64::max` would pass it by).
fn largest(values: impl Iterator<Item = f64>) -> f64 {
    values.fold(f64::NEG_INFINITY, |most, value| if most.is_nan() || value.is_nan() { f64::NAN } else { most.max(value) })
}

fn smallest(values: impl Iterator<Item = f64>) -> f64 {
    -largest(values.map(|value| -value))
}

fn median(values: &[f64]) -> f64 {
    if values.is_empty() || values.iter().any(|value| value.is_nan()) { return f64::NAN }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let half = sorted.len() / 2;
    if sorted.len() % 2 == 1 { sorted[half] } else { (sorted[half - 1] + sorted[half]) / 2.0 }
}

/// Whether every number is the same once rounded to six places, as numpy rounds (times a million, to the
/// nearest whole, back).
fn one_at_six_places(values: &[f64]) -> bool {
    // Adding nothing makes -0 a 0: the two are one number.
    let mut seen: Vec<f64> = values.iter().map(|value| (value * 1e6).round_ties_even() / 1e6 + 0.0).collect();
    seen.sort_by(f64::total_cmp);
    seen.dedup_by(|a, b| a == b || (a.is_nan() && b.is_nan()));
    seen.len() == 1
}

/// The value met most often and how often (of several, the one met first), and how many different ones there are.
fn commonest<T: std::hash::Hash + Eq + Copy>(values: &[T]) -> Option<(T, usize, usize)> {
    let mut counts: HashMap<T, (usize, usize)> = HashMap::new();
    for (at, value) in values.iter().enumerate() { counts.entry(*value).or_insert((at, 0)).1 += 1 }
    let different = counts.len();
    counts.into_iter().max_by(|a, b| a.1.1.cmp(&b.1.1).then(b.1.0.cmp(&a.1.0))).map(|(value, (_, count))| (value, count, different))
}

fn has_exponent(text: &str) -> bool {
    text.contains(['e', 'E'])
}

/// Up to four names, and how many there are when there are more.
pub fn names<S: AsRef<str>>(columns: &[S]) -> String {
    let shown = columns.iter().take(4).map(|name| name.as_ref()).collect::<Vec<_>>().join("、");
    if columns.len() > 4 { format!("{shown} 等 {} 列", columns.len()) } else { shown }
}

// ---- the last digit

/// The last digit of a value that is no zero at its end (3.140 ends in 4); 0 when nothing is left. A value
/// written with a power of ten is read at ten places first.
pub fn last_digit(value: &str) -> Option<u32> {
    let mut text = value.trim().trim_start_matches('-').to_string();
    if has_exponent(&text) { text = format!("{:.10}", text.trim().parse::<f64>().ok()?).trim_end_matches('0').to_string() }
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text.is_empty() { return Some(0) }
    text.chars().rev().find_map(|ch| ch.to_digit(10))
}

/// The last written digit, zeros included: once padded, 22.0 ends in 0, not 2.
fn literal_last(text: &str) -> Option<u32> {
    let text = text.trim();
    if has_exponent(text) { return last_digit(text) }
    text.chars().last().and_then(|ch| ch.to_digit(10))
}

fn pad(text: &str, places: usize) -> String {
    if has_exponent(text) { return text.to_string() }
    let (whole, part) = text.split_once('.').unwrap_or((text, ""));
    format!("{whole}.{part}{}", "0".repeat(places.saturating_sub(part.chars().count())))
}

/// Values stored at a fixed precision whose last digit is always even (or always 0 or 5): which of the two, as
/// the sentence says it, or nothing.
fn parity_artifact(values: &[String]) -> &'static str {
    let texts: Vec<&str> = values.iter().map(|value| value.trim()).filter(|text| !text.is_empty()).collect();
    let most = texts.iter().map(|text| places(text)).max().unwrap_or(0);
    if most == 0 { return "" }
    let full: Vec<u32> = texts.iter().filter(|text| places(text) == most).filter_map(|text| literal_last(text)).collect();
    if full.len() < 10 { return "" }
    let seen: Vec<u32> = (0..10).filter(|digit| full.contains(digit)).collect();
    // A conversion spreads over its allowed digits; a pile on one digit is still a pile.
    if seen == [0, 5] { return " 0 和 5" }
    if seen.iter().all(|digit| digit % 2 == 0) && seen.len() >= 3 { return "偶数" }
    ""
}

/// A structural explanation, not a trace: reported, never scored.
fn not_applicable(n: usize, why: impl Into<String>, reason: &'static str) -> Tested {
    Tested { words: why.into(), artifact: Some(reason), n, level: "low", ..Default::default() }
}

/// How the last digits of a column's numbers are spread. None when there are too few to say (ten are needed);
/// where the digits have a harmless cause the test does not apply, and what comes back says so (`artifact`,
/// with a score of 0).
pub fn last_digit_test(values: &[String]) -> Option<Tested> {
    let texts: Vec<String> = values.iter().map(|value| value.trim().to_string()).filter(|text| !text.is_empty()).collect();
    // The more specific explanation first.
    if let Some(step) = lattice_step(&texts) { return Some(not_applicable(texts.len(), format!("数值都是 1/{step} 的整数倍，末位只能是少数几个数字，末位检验不适用。"), "lattice")) }
    if discrete(&texts) { return Some(not_applicable(texts.len(), "只有少数几个不同的取值（评分或计数），末位检验不适用。", "discrete")) }
    if texts.iter().all(|text| places(text) == 0) && (texts.iter().filter(|text| number(text).unwrap_or(0.0).abs() >= 10.0).count() as f64) < 0.8 * texts.len() as f64 {
        return Some(not_applicable(texts.len(), "多是一位数的整数（计数或评分），末位就是数值本身，末位检验不适用。", "small_integers"))
    }
    let written: Vec<usize> = texts.iter().filter(|text| !has_exponent(text)).map(|text| places(text)).collect();
    let top = written.iter().copied().max().unwrap_or(0);
    let at_top = written.iter().filter(|n| **n == top).count() as f64 / written.len().max(1) as f64;
    if top >= 2 && (at_top < 0.75 || written.iter().filter(|n| **n + 2 <= top).count() as f64 > 0.05 * written.len() as f64) {
        let least = written.iter().copied().min().unwrap_or(0);
        return Some(not_applicable(texts.len(), format!("同一列里小数位数从 {least} 到 {top} 位都有，精度混杂，末位检验不适用。"), "mixed"))
    }
    // A spreadsheet drops the zeros at the end (12.30 → 12.3, 22.0 → 22): every value is read at the column's
    // precision.
    let values: Vec<String> = if top > 0 { texts.iter().map(|text| pad(text, top)).collect() } else { texts };
    let digits: Vec<usize> = values.iter().filter_map(|value| literal_last(value)).map(|digit| digit as usize).collect();
    if digits.len() < 10 { return None }
    let artifact = parity_artifact(&values);
    if !artifact.is_empty() {
        return Some(not_applicable(digits.len(), format!("末位只出现{artifact}。这是换算（例如乘 2、除以 5 或按固定步长取值）留下的必然结构，不是测量痕迹，末位卡方检验在这里不适用。"), "parity"))
    }
    let n = digits.len() as f64;
    let mut counts = vec![0usize; 10];
    for digit in &digits { counts[*digit] += 1 }
    let observed: Vec<f64> = counts.iter().map(|count| *count as f64).collect();
    let expected = n / 10.0;
    let chi_square = total(&observed.iter().map(|seen| (seen - expected) * (seen - expected) / expected).collect::<Vec<_>>());
    let p = chi2_sf(chi_square, 9.0);
    let most = (0..10).fold(0, |most, digit| if observed[digit] > observed[most] { digit } else { most });
    let share = observed[most] / n;
    let deviation = ((total(&observed.iter().map(|seen| (seen / n - 0.1) * (seen / n - 0.1)).collect::<Vec<_>>()) / 10.0).sqrt() / 0.3).min(1.0);
    let (level, score) = if p < 0.001 {
        ("high", (80.0 + (1.0 - p) * 20.0).min(100.0))
    } else if p < 0.01 {
        ("medium-high", 60.0 + (0.01 - p) / 0.009 * 20.0)
    } else if p < 0.05 {
        ("medium", 40.0 + (0.05 - p) / 0.04 * 20.0)
    } else {
        ("low", (40.0 * (1.0 - p)).max(0.0))
    };
    // The two digits met most, of equal ones the later (as a sort that keeps their order leaves them).
    let mut order: Vec<usize> = (0..10).collect();
    order.sort_by(|a, b| observed[*a].total_cmp(&observed[*b]));
    let zero_and_five = order[8..].contains(&0) && order[8..].contains(&5);
    let others = largest((0..10).filter(|digit| *digit != 0 && *digit != 5).map(|digit| observed[digit]));
    if p < 0.05 && (most == 0 || zero_and_five) && others <= (expected * 1.6).max(expected + 2.0) {
        let why = format!("末位 0 和 5 偏多（合计 {:.0}%，其余数字大致均匀）。这是人工读数取整数或半格的偏好，尺子、目测和计数里很常见，单独出现不构成造假线索。", (observed[0] + observed[5]) / n * 100.0);
        return Some(Tested { digits: counts, p: Some(p), ..not_applicable(digits.len(), why, "heaping") })
    }
    Some(Tested {
        score: rounded(score, 1),
        words: format!("末位数字 {most} 占 {:.1}%（均匀期望 10%），p = {}。", share * 100.0, general(p, 4)),
        n: digits.len(),
        level,
        p: Some(p),
        digits: counts,
        chi_square: rounded(chi_square, 4),
        deviation: rounded(deviation, 4),
        ..Default::default()
    })
}

/// What is said of the columns whose last digits a harmless cause explains.
pub fn artifact_note(artifact: &str) -> &'static str {
    match artifact {
        "lattice" => "数值都落在 1/m 的格点上（例如 m 次重复的均值、按固定稀释倍数换算的计数），末位只能是少数几个数字，末位检验不适用。",
        "small_integers" => "多是一位数的整数（计数或评分），末位就是数值本身，末位检验不适用。",
        "discrete" => "只有少数几个不同的取值（评分或计数），末位检验不适用。",
        "mixed" => "小数位数混杂，多是软件算出的派生值，末位检验不适用。",
        "parity" => "末位只有偶数（或只有 0 和 5）：数值经过乘 2、乘 5 或取整一类处理，末位检验不适用；同一测量在别处是完整精度时需要说明。",
        "heaping" => "末位 0 和 5 偏多，是人工读数的取整偏好（尺子、目测、计数），单独出现不构成线索。",
        _ => "",
    }
}

// ---- the first digit

/// The first digit of a number that is not nothing: 5 of 0.0052.
pub fn first_digit(value: &str) -> Option<u32> {
    let value = value.trim().parse::<f64>().ok()?.abs();
    if value == 0.0 || !value.is_finite() { return None }
    format!("{value:.10e}").chars().next().and_then(|ch| ch.to_digit(10)).filter(|digit| *digit >= 1)
}

/// How the first digits are spread against Benford's law, which holds only for natural data over several orders
/// of magnitude: the caller keeps percentages, scores and other narrow ranges away. None when there are too few
/// to say (thirty are needed).
pub fn benford_test(values: &[String]) -> Option<Tested> {
    let digits: Vec<usize> = values.iter().filter_map(|value| first_digit(value)).map(|digit| digit as usize).collect();
    if digits.len() < 30 { return None }
    let n = digits.len() as f64;
    let mut counts = vec![0usize; 10];
    for digit in &digits { counts[*digit] += 1 }
    let law: Vec<f64> = (1..10).map(|digit| (1.0 + 1.0 / digit as f64).log10()).collect();
    let observed: Vec<f64> = counts[1..].iter().map(|count| *count as f64).collect();
    let chi_square = total(&observed.iter().zip(&law).map(|(seen, share)| (seen - share * n) * (seen - share * n) / (share * n)).collect::<Vec<_>>());
    let p = chi2_sf(chi_square, 8.0);
    let mad = mean(&observed.iter().zip(&law).map(|(seen, share)| (seen / n - share).abs()).collect::<Vec<_>>());
    let conformity = if mad < 0.006 { "高度符合" } else if mad < 0.012 { "可接受" } else if mad < 0.015 { "边缘" } else { "不符合" };
    let (level, score) = if p < 0.001 && mad >= 0.015 {
        ("high", 75.0 + (mad * 500.0).min(25.0))
    } else if p < 0.01 {
        ("medium-high", 55.0 + (mad * 400.0).min(20.0))
    } else if p < 0.05 {
        ("medium", 35.0 + (mad * 300.0).min(20.0))
    } else {
        ("low", (mad * 200.0).max(0.0))
    };
    Some(Tested {
        score: rounded(score, 1),
        words: format!("MAD = {mad:.4}（{conformity}），p = {}。", general(p, 4)),
        n: digits.len(),
        level,
        p: Some(p),
        digits: counts,
        chi_square: rounded(chi_square, 4),
        deviation: rounded(mad, 6),
        ..Default::default()
    })
}

// ---- the places

/// How many places the values are written with, and whether a fragment of decimals repeats past chance. None
/// when there are fewer than five values.
pub fn decimal_consistency_test(values: &[String]) -> Option<Tested> {
    if values.len() < 5 { return None }
    let written: Vec<usize> = values.iter().map(|value| places(value)).collect();
    let uniformity = commonest(&written)?.1 as f64 / values.len() as f64;
    let fragments: Vec<&str> = values.iter().filter_map(|value| value.trim().split_once('.').map(|(_, after)| after)).collect();
    let (mut repetition, mut by_chance) = (0.0, 1.0);
    if fragments.len() >= 5 && let Some((fragment, count, _)) = commonest(&fragments) {
        repetition = count as f64 / fragments.len() as f64;
        // A share is repetition only where chance does not give it: of twelve one-decimal values the commonest
        // digit takes a third as often as not. The commonest fragment is held against a uniform draw over the
        // 10^k fragments of its length, any of which could have been the one.
        let space = 10f64.powf(fragment.chars().count() as f64);
        by_chance = (space * binom_at_least(count as i64, fragments.len() as u64, 1.0 / space)).min(1.0);
    }
    let mut factors = vec![];
    if uniformity > 0.95 && values.len() > 10 { factors.push(("decimal_places_uniform", 20.0)) }
    if repetition > 0.5 && by_chance < REPEAT_CHANCE {
        factors.push(("high_repetition", 30.0))
    } else if repetition > 0.3 && by_chance < REPEAT_CHANCE {
        factors.push(("moderate_repetition", 15.0))
    }
    // 50 at most.
    let score: f64 = factors.iter().map(|(_, points)| points).sum();
    Some(Tested {
        score,
        words: format!("小数位数一致率 {:.0}%，小数片段最高重复率 {:.0}%。", uniformity * 100.0, repetition * 100.0),
        n: values.len(),
        level: if score >= 45.0 { "medium-high" } else if score >= 25.0 { "medium" } else { "low" },
        factors: factors.iter().map(|(name, _)| *name).collect(),
        ..Default::default()
    })
}

// ---- two columns

/// Half a unit in the last digit a value was written with, as the first tool reads it off a float: a whole
/// number is written to its ones (1200 hides 0.5 at most), where `cells::half_unit` takes the zeros at its end
/// for rounding (50). The `units` of `fixed_relation_test` are these.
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

/// Whether these per-row ratios (or differences) share one number, each allowed its own rounding slack.
fn within_rounding(values: &[f64], slack: &[f64]) -> bool {
    largest(values.iter().zip(slack).map(|(value, slack)| value - slack)) <= smallest(values.iter().zip(slack).map(|(value, slack)| value + slack))
}

/// The spread over the mean, as it is kept: infinite where the mean is nothing and the spread is something.
fn variation(mean: f64, std: f64) -> f64 {
    if mean.abs() < 1e-10 { if std > 0.0 { f64::INFINITY } else { 0.0 } } else { rounded((std / mean).abs(), 6) }
}

fn fixed_difference(left: &[f64], right: &[f64], units: Option<(&[f64], &[f64])>) -> Option<Fixed> {
    if left.len() < 3 { return None }
    let differences: Vec<f64> = left.iter().zip(right).map(|(a, b)| b - a).collect();
    let (middle, spread) = (mean(&differences), std(&differences));
    let exact = one_at_six_places(&differences);
    // Fixed means the same difference on every row up to rounding, not "within 1%": columns that barely vary
    // (proportions near 1) keep any two of them within 1% of each other.
    let slack: Vec<f64> = match units {
        Some((a, b)) => a.iter().zip(b).map(|(a, b)| a + b).collect(),
        None => left.iter().zip(right).map(|(a, b)| half_unit(*a) + half_unit(*b)).collect(),
    };
    let size = median(&right.iter().map(|value| value.abs()).collect::<Vec<_>>());
    let size = if 1e-12 > size { 1e-12 } else { size };
    let precise = slack.iter().all(|slack| *slack <= PRECISE * size);
    Some(Fixed { mean: rounded(middle, 6), std: rounded(spread, 6), cv: variation(middle, spread), fixed: exact || (precise && within_rounding(&differences, &slack)), exact })
}

fn fixed_ratio(left: &[f64], right: &[f64], units: Option<(&[f64], &[f64])>) -> Option<Fixed> {
    let kept: Vec<usize> = (0..left.len()).filter(|i| left[*i] != 0.0).collect();
    if kept.len() < 3 { return None }
    let of = |values: &[f64]| kept.iter().map(|i| values[*i]).collect::<Vec<f64>>();
    let (left, right) = (of(left), of(right));
    let (left_units, right_units) = match units {
        Some((a, b)) => (of(a), of(b)),
        None => (left.iter().map(|value| half_unit(*value)).collect(), right.iter().map(|value| half_unit(*value)).collect()),
    };
    // A column of p values down to 1e-300 under another column: the ratios leave the float range, and there is
    // no fixed ratio to find.
    let ratios: Vec<f64> = left.iter().zip(&right).map(|(a, b)| b / a).collect();
    let (middle, spread) = (mean(&ratios), std(&ratios));
    if !(middle.is_finite() && spread.is_finite()) { return None }
    let exact = one_at_six_places(&ratios);
    // Each row's ratio may move by what rounding its two printed values hides; fixed means one ratio fits them
    // all. A 1% band called 0.983333/0.981982 and 0.968421/0.958333 the same.
    let slack: Vec<f64> = (0..ratios.len()).map(|i| (right_units[i] + ratios[i].abs() * left_units[i]) / left[i].abs() + 1e-12 * ratios[i].abs()).collect();
    let precise = ratios.iter().zip(&slack).all(|(ratio, slack)| *slack <= PRECISE * if 1e-12 > ratio.abs() { 1e-12 } else { ratio.abs() });
    Some(Fixed { mean: rounded(middle, 6), std: rounded(spread, 6), cv: variation(middle, spread), fixed: exact || (precise && within_rounding(&ratios, &slack)), exact })
}

/// The least-squares line through the pairs, with the chance of an r this far from 0 (two-sided).
fn linear_relationship(left: &[f64], right: &[f64]) -> Option<Line> {
    // A column of one value has no line through it (its spread may still be a last digit off nothing).
    if left.len() < 3 || std(left) == 0.0 || left.iter().all(|value| *value == left[0]) { return None }
    let n = left.len() as f64;
    let (left_mean, right_mean) = (mean(left), mean(right));
    let across = |a: &[f64], a_mean: f64, b: &[f64], b_mean: f64| total(&a.iter().zip(b).map(|(a, b)| (a - a_mean) * (b - b_mean)).collect::<Vec<_>>()) / n;
    let (ssx, ssxy, ssy) = (across(left, left_mean, left, left_mean), across(left, left_mean, right, right_mean), across(right, right_mean, right, right_mean));
    let r = if ssx == 0.0 || ssy == 0.0 { 0.0 } else { (ssxy / (ssx * ssy).sqrt()).clamp(-1.0, 1.0) };
    let slope = ssxy / ssx;
    let intercept = right_mean - slope * left_mean;
    let df = n - 2.0;
    let t = r * (df / ((1.0 - r + 1e-20) * (1.0 + r + 1e-20))).sqrt();
    let max_residual = largest(left.iter().zip(right).map(|(a, b)| (b - (slope * a + intercept)).abs()));
    let r_squared = r * r;
    let spread = std(right);
    let suspicious = r_squared > 0.9999 && max_residual < 0.001 * if spread == 0.0 { 1.0 } else { spread };
    Some(Line { slope: rounded(slope, 6), intercept: rounded(intercept, 6), r_squared: rounded(r_squared, 8), p: 2.0 * t_sf(t.abs(), df), max_residual: rounded(max_residual, 8), suspicious })
}

/// Whether two columns, paired row by row, keep one ratio, one difference or one straight line. `units` are each
/// value's half unit in its last written digit, when the caller worked them out. Columns of two lengths, or
/// fewer than three pairs, come to nothing: a score of 0, and why in `words`.
pub fn fixed_relation_test(left: &[f64], right: &[f64], left_name: &str, right_name: &str, units: Option<(&[f64], &[f64])>) -> Tested {
    if left.len() != right.len() { return Tested { words: "两列长度不一致".to_string(), ..Default::default() } }
    if left.len() < 3 { return Tested { words: "至少需要 3 个配对点".to_string(), ..Default::default() } }
    let units = units.filter(|(a, b)| a.len() == left.len() && b.len() == left.len());
    let (difference, ratio, line) = (fixed_difference(left, right, units), fixed_ratio(left, right, units), linear_relationship(left, right));
    let suspicious = [difference.as_ref().is_some_and(|found| found.fixed), ratio.as_ref().is_some_and(|found| found.fixed), line.as_ref().is_some_and(|found| found.suspicious)];
    let (mut level, mut score) = match suspicious.iter().filter(|found| **found).count() {
        3 => ("high", 85.0),
        2 => ("medium-high", 65.0),
        1 => ("medium", 45.0),
        _ => ("low", 10.0),
    };
    let exact = difference.as_ref().is_some_and(|found| found.exact) || ratio.as_ref().is_some_and(|found| found.exact);
    if exact { (level, score) = ("high", f64::max(score, 90.0)) }
    let mut notes = vec![];
    if let Some(found) = difference.as_ref().filter(|found| found.fixed) { notes.push(format!("固定差值 {}", repr(found.mean))) }
    if let Some(found) = ratio.as_ref().filter(|found| found.fixed) { notes.push(format!("固定比值 {}", repr(found.mean))) }
    if let Some(found) = line.as_ref().filter(|found| found.suspicious) { notes.push(format!("近乎完美线性 R²={}", repr(found.r_squared))) }
    let words = if notes.is_empty() { format!("{left_name} 与 {right_name} 未发现固定数学关系。") } else { format!("{left_name} 与 {right_name}：{}", notes.join("；")) };
    Tested { score, words, exact, n: left.len(), level, difference, ratio, line, ..Default::default() }
}

// ---- means no whole numbers give

/// GRIM for one reported mean: whether `n` whole numbers can have it as it is printed, with `decimals` places.
/// None for a mean that is no number and for a sample of none.
pub fn grim_test_single(mean: &str, n: i64, decimals: usize) -> Option<bool> {
    let mean = Dec::read(mean)?;
    if n <= 0 { return None }
    // The sums the printed mean allows, (mean ± half a unit) × n, worked out exactly and only then made floats:
    // 3.395 × 20 is 67.9 and not a hair under it.
    let scale = mean.scale.max(decimals as u32 + 1);
    let lifted = |digits: i128, from: u32| 10i128.checked_pow(scale - from).and_then(|by| digits.checked_mul(by));
    let sums = || -> Option<(f64, f64)> {
        let (mean, half) = (lifted(mean.digits, mean.scale)?, lifted(5, decimals as u32 + 1)?);
        let float = |top: i128| format!("{}e-{scale}", top.checked_mul(n as i128)?).parse::<f64>().ok();
        Some((float(mean.checked_sub(half)?)?, float(mean.checked_add(half)?)?))
    };
    // Past the digits a whole number holds, floats from the start.
    let (low, high) = sums().unwrap_or_else(|| {
        let half = 0.5 * 10f64.powf(-(decimals as f64));
        ((mean.value() - half) * n as f64, (mean.value() + half) * n as f64)
    });
    Some(low.ceil() <= high.floor())
}

/// Whether `n` whole numbers can have this mean and this SD, both as printed (GRIMMER): the sum of squares has
/// to be a whole number with the parity of the sum. A sample's SD or a population's, either passes, so an
/// unknown convention never counts against the data (after paperconan, MIT).
pub fn grimmer_consistent(mean: f64, sd: f64, n: i64, mean_places: usize, sd_places: usize) -> bool {
    if n <= 1 || sd < 0.0 { return true }
    let (mean_half, sd_half) = (0.5 * 10f64.powf(-(mean_places as f64)), 0.5 * 10f64.powf(-(sd_places as f64)));
    let size = n as f64;
    for total in ((mean - mean_half) * size - 1e-9).ceil() as i64..=((mean + mean_half) * size + 1e-9).floor() as i64 {
        let of_the_sum = (total as i128 * total as i128) as f64 / size;
        for ddof in [1.0, 0.0] {
            let least = if 0.0 > sd - sd_half { 0.0 } else { sd - sd_half };
            let (low, high) = (least * least * (size - ddof) + of_the_sum, (sd + sd_half) * (sd + sd_half) * (size - ddof) + of_the_sum);
            // The first whole number with the sum's parity.
            let squares = (low - 1e-9).ceil() as i128;
            let squares = squares.saturating_add(squares.saturating_sub(total as i128).rem_euclid(2));
            if squares as f64 <= high + 1e-9 { return true }
        }
    }
    false
}

/// One row of a table of means: where it stands, its mean as written with the places the column prints, its
/// sample size, and its SD as written with its column's places when it has one.
struct Item {
    row: usize,
    mean: String,
    n: i64,
    decimals: usize,
    sd: Option<(String, usize)>,
}

fn grim_test_batch(items: &[Item]) -> Grim {
    let (mut inconsistent, mut sd_inconsistent) = (vec![], vec![]);
    for item in items {
        // A row that cannot be asked (no mean to read, a sample of none) counts among the tested and not
        // against them.
        let Some(consistent) = grim_test_single(&item.mean, item.n, item.decimals) else { continue };
        let sd_fits = !consistent || item.sd.as_ref().is_none_or(|(sd, sd_places)| match (number(&item.mean), number(sd)) {
            (Some(mean), Some(sd)) => grimmer_consistent(mean, sd, item.n, item.decimals, *sd_places),
            _ => true,
        });
        if !sd_fits { sd_inconsistent.push(item.row) }
        if !consistent || !sd_fits { inconsistent.push(item.row) }
    }
    let total = items.len();
    let rate = if total > 0 { inconsistent.len() as f64 / total as f64 } else { 0.0 };
    let (level, score) = if rate > 0.5 {
        ("high", 70.0 + rate * 30.0)
    } else if rate > 0.25 {
        ("medium-high", 50.0 + rate * 40.0)
    } else if rate > 0.0 {
        ("medium", 30.0 + rate * 40.0)
    } else {
        ("low", 5.0)
    };
    let mut words = format!("{}/{total} 个报告均值与整数粒度不兼容。", inconsistent.len() - sd_inconsistent.len());
    if !sd_inconsistent.is_empty() { words += &format!("另有 {} 个均值对得上、但标准差不可能由整数数据得到（GRIMMER）。", sd_inconsistent.len()) }
    Grim { score: rounded(score, 1), words, columns: vec![], items: total, inconsistent, sd_inconsistent, level }
}

/// GRIM over a table that has a column of means and one of sample sizes, by their names; with the SD column
/// when there is one.
fn maybe_grim(columns: &[Column]) -> Option<Grim> {
    let lowered: Vec<String> = columns.iter().map(|column| column.name.trim().to_lowercase()).collect();
    // Of two columns under one name, the later.
    let find = |keys: &[&str]| keys.iter().find_map(|key| lowered.iter().rposition(|name| name == key));
    let (mean, size) = (find(&["mean", "均值", "average", "m"])?, find(&["n", "sample_size", "样本量", "n_obs"])?);
    // In this order, so a table with both an SD and a Std column reads the same one on every run.
    let mut sorted = SD_NAMES;
    sorted.sort_unstable();
    let sd = find(&[&["sd", "std", "s.d.", "stdev"][..], &sorted[..], &["标准差"][..]].concat());
    // Places as the column prints them: a spreadsheet drops the zero at the end of 3.40, the column still means
    // two.
    let printed = |column: usize| columns[column].cells.iter().filter(|cell| number(cell).is_some()).map(|cell| places(cell)).max().unwrap_or(0);
    let (mean_places, sd_places) = (printed(mean), sd.map_or(0, printed));
    let rows = columns[mean].cells.len().min(columns[size].cells.len()).min(sd.map_or(usize::MAX, |sd| columns[sd].cells.len()));
    let items: Vec<Item> = (0..rows).filter_map(|row| {
        number(&columns[mean].cells[row])?;
        let n = number(&columns[size].cells[row])? as i64;
        let sd = sd.map(|sd| &columns[sd].cells[row]).filter(|cell| number(cell).is_some()).map(|cell| (cell.trim().to_string(), sd_places));
        Some(Item { row, mean: columns[mean].cells[row].trim().to_string(), n, decimals: mean_places, sd })
    }).collect();
    if items.len() < 2 { return None }
    Some(Grim { columns: [Some(mean), Some(size), sd].into_iter().flatten().collect(), ..grim_test_batch(&items) })
}

/// Whether words say that what was measured is whole numbers: scores, counts, items. GRIM holds for those only;
/// a mean of continuous readings misses the grid of whole numbers four times in five. The words stand alone
/// ("account", "upscaled" and "background-corrected" name no scale), and the phrases that hold one of them and
/// mean something else are taken out first: the error of a mean, an identifier, how many animals went into the N
/// column, a standardised (continuous) score.
pub fn integer_scale(words: &str) -> bool {
    // "No letter before or after" is written as a character taken or an end, the engine having no looking
    // around; where a phrase is taken out, that character is put back.
    static INTEGER_SCALE: LazyLock<Regex> = LazyLock::new(|| Regex::new(concat!(
        r"(?i)(?:^|[^A-Za-z])(?:scores?|scales?|likert|counts?|numbers?|frequenc(?:y|ies)|ratings?|items?|correct|errors)(?:[^A-Za-z]|$)",
        r"|评分|得分|计数|个数|数量|次数|条数",
    )).unwrap());
    static NOT_A_SCALE: LazyLock<Regex> = LazyLock::new(|| Regex::new(concat!(
        r"(?i)(?:std\.?|standard)\s+errors?(?:\s+of(?:\s+the)?\s+mean)?|errors?\s+bars?|scale\s+bars?|log\d*[\s-]scale",
        r"|(?:accession|sample|catalog(?:ue)?|lot|batch|serial|id|copy)\s+numbers?",
        r"|numbers?\s+of\s+(?:replicates?|repeats?|samples?|animals?|mice|rats|plants?|subjects?|patients?|participants?",
        r"|experiments?|observations?|values|independent\s+\w+)",
        r"|(^|[^A-Za-z])[zt][\s-]?scores?",
    )).unwrap());
    INTEGER_SCALE.is_match(&NOT_A_SCALE.replace_all(words, "${1} "))
}

/// GRIM for a table of reported means and sample sizes: what it made of them, the finding when the table reads
/// as whole-number data (by the sheet's name, the headers or the row labels), and otherwise a note for the
/// reader who knows what was measured, since the same table of continuous data would fail GRIM by design.
pub fn grim_check(columns: &[Column], sheet: &str, target: &str) -> (Option<Grim>, Option<Finding>, Option<String>) {
    let Some(grim) = maybe_grim(columns) else { return (None, None, None) };
    if grim.inconsistent.is_empty() { return (Some(grim), None, None) }
    // A column headed SD, SEM or "Std. Error" says nothing about what was measured.
    let of_a_spread = |name: &str| SD_NAMES.contains(&name) || SEM_NAMES.contains(&name);
    let headers = columns.iter().map(|column| column.name.as_str()).filter(|name| !of_a_spread(&name.trim().to_lowercase()));
    let labels = columns.iter().flat_map(|column| &column.cells).filter(|cell| !cell.is_empty() && number(cell).is_none()).map(|cell| cell.as_str());
    let words = [sheet].into_iter().chain(headers).chain(labels).collect::<Vec<_>>().join(" ");
    if integer_scale(&words) {
        let finding = Finding::of("grim", grim.score, target, grim.words.clone(), vec![], grim.columns.clone());
        return (Some(grim), Some(finding), None)
    }
    let note = format!("{}/{} 个均值不可能由 N 个整数得到（GRIM：{}）。若 Mean 汇总的是计数或评分，这是数据线索；若是连续测量，GRIM 不适用。", grim.inconsistent.len(), grim.items, grim.words);
    (Some(grim), None, Some(note))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    fn table(columns: &[(&str, &[&str])]) -> Vec<Column> {
        columns.iter().map(|(name, cells)| Column::new(name, cells)).collect()
    }

    #[test]
    fn last_digit_and_grim_and_ratio() {
        assert_eq!((last_digit("3.14"), last_digit("-5.67"), last_digit("1e5"), last_digit("2.50"), last_digit("abc")), (Some(4), Some(7), Some(0), Some(5), None));
        assert_eq!((first_digit("0.0052"), first_digit("-731"), first_digit("0"), first_digit("n/a")), (Some(5), Some(7), None, None));
        let uniform: Vec<String> = (1..13).flat_map(|i| (0..10).map(move |d| format!("{i}.{d}"))).collect();
        let low = last_digit_test(&uniform).unwrap();
        assert_eq!((low.level, low.score, low.n, low.artifact), ("low", 0.0, 120, None));
        assert_eq!((low.words.as_str(), &low.digits), ("末位数字 0 占 10.0%（均匀期望 10%），p = 1。", &vec![12; 10]));
        // Twenty different values, every one ending in 5.
        let piled: Vec<String> = (1..21).map(|i| format!("{i}.{}5", (i * 7) % 10)).collect();
        let piled = last_digit_test(&piled).unwrap();
        assert_eq!((piled.digits[5], piled.score, piled.level, piled.chi_square, piled.deviation), (20, 100.0, "high", 180.0, 1.0));
        assert_eq!(piled.words, "末位数字 5 占 100.0%（均匀期望 10%），p = 5.067e-34。");
        assert_eq!(last_digit_test(&cells(&["1.2", "3.4"])), None);
        assert_eq!((grim_test_single("3.40", 20, 2), grim_test_single("3.47", 20, 2)), (Some(true), Some(false)));
        assert_eq!(benford_test(&cells(&["1.2", "3.4"])), None);
        let left = [1.1, 2.2, 3.3, 4.4, 5.5];
        let relation = fixed_relation_test(&left, &left.map(|v| v * 2.0), "control", "treatment", None);
        assert!(relation.score >= 90.0 && relation.exact && relation.ratio.as_ref().unwrap().exact && !relation.difference.as_ref().unwrap().exact);
        assert_eq!((relation.words.as_str(), relation.level, relation.n), ("control 与 treatment：固定比值 2.0；近乎完美线性 R²=1.0", "high", 5));
        assert_eq!(relation.difference, Some(Fixed { mean: 3.3, std: 1.555635, cv: 0.471405, fixed: false, exact: false }));
    }

    #[test]
    fn ratios_past_the_float_range_are_no_fixed_ratio() {
        // p values down to 1e-300 under a fold change: the ratios overflow.
        let p_values: Vec<f64> = ["1e-300", "2e-305", "5e-310", "3e-200", "1e-250", "4e-280"].iter().map(|text| text.parse().unwrap()).collect();
        let result = fixed_relation_test(&p_values, &[1.5, -2.0, 0.8, 1.1, 3.3, -0.7], "p_val", "avg_log2FC", None);
        assert!(result.ratio.is_none() && result.line.is_none() && !result.exact);
        assert_eq!((result.score, result.words.as_str()), (10.0, "p_val 与 avg_log2FC 未发现固定数学关系。"));
        assert_eq!(result.difference, Some(Fixed { mean: 0.666667, std: 1.673984, cv: 2.510976, fixed: false, exact: false }));
        // What cannot be asked comes to nothing, in words.
        assert_eq!(fixed_relation_test(&[1.0, 2.0], &[2.0, 4.0], "a", "b", None), Tested { words: "至少需要 3 个配对点".to_string(), ..Default::default() });
        assert_eq!(fixed_relation_test(&[1.0, 2.0, 3.0], &[2.0, 4.0], "a", "b", None).words, "两列长度不一致");
    }

    #[test]
    fn a_fixed_ratio_means_exact_to_the_printed_digits() {
        // Embryo-stage proportions near 1: their ratios run 0.9997 to 1.0105, within 1% of each other only
        // because the numbers barely vary; that is no fixed ratio.
        let stages = [0.983333, 0.979798, 0.964286, 0.968421, 0.927928];
        let other = [0.981982, 0.973214, 0.964602, 0.958333, 0.918367];
        let apart = fixed_relation_test(&stages, &other, "Column A", "Column B", None);
        assert!(apart.score < 45.0 && apart.words == "Column A 与 Column B 未发现固定数学关系。");
        assert_eq!(apart.ratio, Some(Fixed { mean: 0.994303, std: 0.004462, cv: 0.004487, fixed: false, exact: false }));
        let line = apart.line.unwrap();
        assert_eq!((line.slope, line.intercept, line.r_squared, line.max_residual, line.suspicious), (1.098274, -0.100264, 0.97057276, 0.00581551, false));
        let measured = [325750.7, 263544.4, 239282.5, 241855.0, 198311.2];
        // Made by a formula, and then rounded.
        assert!(fixed_relation_test(&measured, &measured.map(|v| v * 0.85), "a", "b", None).score >= 90.0);
        let rounded_off = fixed_relation_test(&measured, &measured.map(|v| rounded(v * 0.85, 2)), "a", "b", None);
        assert!(rounded_off.ratio.as_ref().unwrap().fixed && rounded_off.words == "a 与 b：固定比值 0.85；近乎完美线性 R²=1.0");
        // Too coarse to tell.
        let coarse = fixed_relation_test(&[3.0, 4.0, 5.0], &[6.0, 8.0, 11.0], "a", "b", None);
        assert!(!coarse.ratio.as_ref().unwrap().fixed && coarse.score == 10.0);
        // The same with the half units worked out by the caller, and a difference that is fixed.
        let units = (measured.map(half_unit), measured.map(|v| half_unit(v + 12.5)));
        let shifted = fixed_relation_test(&measured, &measured.map(|v| v + 12.5), "a", "b", Some((&units.0, &units.1)));
        assert_eq!((shifted.score, shifted.exact, shifted.words.as_str()), (90.0, true, "a 与 b：固定差值 12.5；近乎完美线性 R²=1.0"));
    }

    #[test]
    fn two_columns_are_paired_row_by_row() {
        // The pairs a table leaves once a blank cell of one column is taken out with its row.
        let a = [609.569, 132.779, 113.222, 750.616, 830.204, 585.309, 683.597, 534.900, 848.058, 752.683, 102.191];
        let b = [518.13365, 112.86215, 96.23870, 638.02360, 705.67340, 497.51265, 581.05745, 454.66500, 720.84930, 639.78055, 86.86235];
        let paired = fixed_relation_test(&a, &b, "a", "b", None);
        assert_eq!((paired.score, paired.n, paired.words.as_str()), (90.0, 11, "a 与 b：固定比值 0.85；近乎完美线性 R²=1.0"));
        // One column a row down against the other: no relation in the same row.
        let staggered = fixed_relation_test(&[315.829, 132.779, 113.222, 750.616, 830.204, 585.309, 683.597, 534.900, 848.058, 752.683], &[518.13365, 268.45465, 112.86215, 96.23870, 638.02360, 705.67340, 497.51265, 581.05745, 454.66500, 720.84930], "a", "c", None);
        assert_eq!((staggered.score, staggered.level, staggered.exact), (10.0, "low", false));
        assert_eq!(staggered.ratio, Some(Fixed { mean: 1.006947, std: 0.510719, cv: 0.507196, fixed: false, exact: false }));
    }

    #[test]
    fn a_line_is_fitted_as_the_tables_have_it() {
        let line = fixed_relation_test(&[1.0, 2.0, 3.0, 4.0, 5.0], &[2.0, 4.0, 5.0, 4.0, 5.0], "x", "y", None).line.unwrap();
        assert_eq!((line.slope, line.intercept, line.r_squared, line.suspicious), (0.6, 2.2, 0.6, false));
        assert!((line.p - 0.124027065).abs() < 1e-7, "{}", line.p);
        // A column of one value has no line, whatever its last digit makes of its spread.
        let flat = fixed_relation_test(&[0.1, 0.1, 0.1], &[1.0, 2.0, 4.0], "x", "y", None);
        assert!(flat.line.is_none() && flat.score == 10.0);
    }

    #[test]
    fn structured_numbers_are_explained_not_flagged() {
        let reason = |values: &[String]| last_digit_test(values).and_then(|tested| tested.artifact);
        // CFU = count × 2500 / 3.
        let thirds: Vec<String> = (60..84).map(|k| if k % 3 > 0 { format!("{:.1}", k as f64 * 2500.0 / 3.0) } else { (k * 2500 / 3).to_string() }).collect();
        let lattice = last_digit_test(&thirds).unwrap();
        assert_eq!((lattice.artifact, lattice.score, lattice.n, lattice.words.as_str()), (Some("lattice"), 0.0, 24, "数值都是 1/3 的整数倍，末位只能是少数几个数字，末位检验不适用。"));
        assert_eq!(reason(&cells(&["0", "0", "0.5", "1", "1.5", "2.5", "3", "3.5", "4", "4", "4", "4", "4", "4", "4"])), Some("discrete"));
        assert_eq!(reason(&cells(&["0", "1", "1", "2", "0", "3", "1", "2", "4", "0", "1", "2", "1", "0", "3", "1"])), Some("discrete"));
        // Read at the column's precision: 22 is 22.0 and ends in 0.
        let padded = last_digit_test(&cells(&["22", "12.5", "13.2", "14.8", "15.5", "20", "11.1", "12.7", "9.3", "8", "16.4", "17.6"])).unwrap();
        assert_eq!((padded.n, padded.score, padded.artifact, padded.words.as_str()), (12, 5.5, None, "末位数字 0 占 25.0%（均匀期望 10%），p = 0.8623。"));
        assert_eq!((&padded.digits, padded.chi_square, padded.deviation), (&vec![3, 1, 1, 1, 1, 2, 1, 1, 1, 0], 4.6667, 0.2079));
        let even: Vec<String> = (1000..1020).zip([2, 4, 6, 8].into_iter().cycle()).map(|(i, d)| format!("2.{i:04}{d}")).collect();
        let parity = last_digit_test(&even).unwrap();
        assert_eq!((parity.artifact, parity.n), (Some("parity"), 20));
        assert!(parity.words.starts_with("末位只出现偶数。这是换算"));
        let mixed = last_digit_test(&cells(&["1.2", "3.45", "2.718", "9.87654", "1.1", "2.22", "3.333", "4.4444", "5.1", "6.12", "7.123"])).unwrap();
        assert_eq!((mixed.artifact, mixed.words.as_str()), (Some("mixed"), "同一列里小数位数从 1 到 5 位都有，精度混杂，末位检验不适用。"));
        for key in ["lattice", "small_integers", "discrete", "mixed", "parity", "heaping"] { assert!(artifact_note(key).contains("末位"), "{key}") }
        assert_eq!((artifact_note("other"), names(&["a", "b", "c", "d", "e"]), names(&["a", "b"])), ("", "a、b、c、d 等 5 列".to_string(), "a、b".to_string()));
    }

    #[test]
    fn last_digit_explains_heaped_readings_and_small_counts() {
        // Readings of one decimal, three in four of them read to the half unit.
        let heaped = last_digit_test(&cells(&[
            "23.1", "24.0", "50.5", "14.0", "40.0", "46.0", "19.5", "12.0", "23.7", "42.0", "38.5", "17.0", "31.6", "43.0", "31.5", "41.0", "58.4", "44.0", "29.5", "19.0",
            "27.3", "35.0", "54.5", "48.0", "25.9", "56.0", "33.5", "44.0", "15.4", "15.0", "20.5", "54.0", "44.0", "52.0", "42.5", "30.0", "35.8", "39.0", "53.5", "31.0",
        ])).unwrap();
        assert_eq!((heaped.artifact, heaped.score, heaped.n, &heaped.digits), (Some("heaping"), 0.0, 40, &vec![22, 1, 0, 1, 2, 10, 1, 1, 1, 1]));
        assert!(heaped.words.starts_with("末位 0 和 5 偏多（合计 80%，其余数字大致均匀）。") && heaped.p.unwrap() < 1e-18);
        let counts = last_digit_test(&cells(&[
            "14", "26", "13", "18", "2", "24", "13", "14", "2", "20", "18", "10", "23", "15", "1", "6", "7", "3", "15", "1",
            "15", "21", "17", "13", "8", "26", "9", "25", "13", "11", "20", "29", "23", "17", "3", "22", "23", "12", "10", "5",
        ])).unwrap();
        assert_eq!((counts.artifact, counts.score), (Some("small_integers"), 0.0));
    }

    #[test]
    fn decimal_repetition_has_to_beat_chance() {
        // Twelve readings of one decimal, three hundred times over: a third sharing one decimal is ordinary.
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let mut draw = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            10.0 + 50.0 * (state >> 11) as f64 / (1u64 << 53) as f64
        };
        let flagged = (0..300).filter(|_| decimal_consistency_test(&(0..12).map(|_| format!("{:.1}", draw())).collect::<Vec<_>>()).unwrap().score >= 25.0).count();
        assert!(flagged <= 3, "{flagged}");
        let stuck = decimal_consistency_test(&cells(&["12.37", "15.37", "18.37", "21.37", "35.37", "41.37", "47.37", "52.37", "13.94", "27.05", "33.61", "44.18"])).unwrap();
        assert_eq!((&stuck.factors, stuck.level, stuck.score, stuck.n), (&vec!["decimal_places_uniform", "high_repetition"], "medium-high", 50.0, 12));
        assert_eq!(stuck.words, "小数位数一致率 100%，小数片段最高重复率 67%。");
        // Thirds repeat their one decimal by what they are, and whole numbers have no fragment to repeat.
        let thirds: Vec<String> = (60..84).map(|k| if k % 3 > 0 { format!("{:.1}", k as f64 * 2500.0 / 3.0) } else { (k * 2500 / 3).to_string() }).collect();
        let lattice = decimal_consistency_test(&thirds).unwrap();
        assert_eq!((&lattice.factors, lattice.score, lattice.words.as_str()), (&vec!["moderate_repetition"], 15.0, "小数位数一致率 67%，小数片段最高重复率 50%。"));
        let whole = decimal_consistency_test(&cells(&["0", "1", "1", "2", "0", "3", "1", "2", "4", "0", "1", "2", "1", "0", "3", "1"])).unwrap();
        assert_eq!((&whole.factors, whole.score, whole.level), (&vec!["decimal_places_uniform"], 20.0, "low"));
        assert_eq!(decimal_consistency_test(&cells(&["1.2", "3.4", "5.6", "7.8"])), None);
    }

    #[test]
    fn first_digits_made_up_are_far_from_benford() {
        // Every value starts with 5 to 9, over three orders of magnitude.
        let made_up = benford_test(&cells(&[
            "8.95", "584.21", "57.44", "88.13", "5.82", "82.54", "6.48", "734.27", "926.17", "957.16", "7.32", "66.19", "6.58", "91.04", "744.24", "5.39", "9.71", "90.88", "91.69", "8.51",
            "940.46", "86.65", "733.29", "91.97", "893.18", "824.39", "61.47", "82.80", "933.97", "5.23", "75.36", "69.37", "5.13", "5.42", "6.67", "588.47", "899.98", "61.44", "853.73", "98.81",
            "7.05", "558.83", "5.17", "67.68", "7.94", "75.38", "600.90", "90.64", "74.16", "98.47", "9.24", "8.67", "5.41", "62.65", "8.70", "730.83", "937.19", "87.65", "949.52", "578.39",
        ])).unwrap();
        assert!(made_up.score > 90.0);
        assert_eq!((made_up.score, made_up.level, made_up.n, made_up.chi_square, made_up.deviation), (100.0, "high", 60, 160.9631, 0.155327));
        assert_eq!(made_up.words, "MAD = 0.1553（不符合），p = 1.006e-30。");
        assert!(made_up.digits[..5].iter().all(|count| *count == 0) && made_up.digits.iter().sum::<usize>() == 60);
        // Powers of two keep to the law.
        let doubling: Vec<String> = (0..60).map(|k| format!("{}", 2f64.powi(k))).collect();
        let natural = benford_test(&doubling).unwrap();
        assert!(natural.level == "low" && natural.score < 10.0, "{natural:?}");
    }

    #[test]
    fn grimmer_flags_an_sd_no_integers_can_give() {
        assert!(grimmer_consistent(4.5, 1.05, 6, 2, 2) && !grimmer_consistent(4.5, 1.06, 6, 2, 2));
        let columns = table(&[("Group", &["A", "B", "C"]), ("Mean", &["4.50", "3.40", "2.50"]), ("SD", &["1.06", "1.14", "0.55"]), ("N", &["6", "5", "6"])]);
        let (grim, finding, note) = grim_check(&columns, "", "reported means");
        let grim = grim.unwrap();
        // 3.40 × 5 = 17 and SD 1.14 fit.
        assert_eq!((&grim.sd_inconsistent, &grim.inconsistent, grim.items, &grim.columns), (&vec![0], &vec![0], 3, &vec![1, 3, 2]));
        assert_eq!((grim.score, grim.level, grim.words.as_str()), (63.3, "medium-high", "0/3 个报告均值与整数粒度不兼容。另有 1 个均值对得上、但标准差不可能由整数数据得到（GRIMMER）。"));
        // Nothing says the means are of whole numbers: a note, no finding.
        assert_eq!(finding, None);
        assert_eq!(note.unwrap(), "1/3 个均值不可能由 N 个整数得到（GRIM：0/3 个报告均值与整数粒度不兼容。另有 1 个均值对得上、但标准差不可能由整数数据得到（GRIMMER）。）。若 Mean 汇总的是计数或评分，这是数据线索；若是连续测量，GRIM 不适用。");
        // 23.8 ≈ 24/7 at one place.
        let (grim, finding, note) = grim_check(&table(&[("mean", &["3.4", "2.5"]), ("n", &["7", "4"])]), "", "reported means");
        let grim = grim.unwrap();
        assert_eq!((grim.inconsistent.len(), grim.score, grim.words.as_str(), finding, note), (0, 5.0, "0/2 个报告均值与整数粒度不兼容。", None, None));
        // No table of means, or one row of them, is not asked.
        assert_eq!(grim_check(&table(&[("Height", &["3.4", "2.5"]), ("n", &["7", "4"])]), "", "t"), (None, None, None));
        assert_eq!(grim_check(&table(&[("mean", &["3.4", "x"]), ("n", &["7", "4"])]), "", "t"), (None, None, None));
    }

    #[test]
    fn grim_marks_the_rows_it_names() {
        // C, not the second row with numbers.
        let columns = table(&[("Group", &["A", "B", "C", "D"]), ("Mean", &["n.d.", "3.40", "4.50", "2.50"]), ("SD", &["", "1.14", "1.06", "0.55"]), ("N", &["6", "5", "6", "6"])]);
        let (grim, finding, note) = grim_check(&columns, "scores", "scores B2");
        let (grim, finding) = (grim.unwrap(), finding.unwrap());
        assert_eq!((&grim.inconsistent, grim.items, note), (&vec![2], 3, None));
        assert_eq!(finding, Finding { kind: "grim".to_string(), target: "scores B2".to_string(), score: 63.3, detail: grim.words.clone(), whole: vec![1, 3, 2], ..Default::default() });
    }

    #[test]
    fn grim_speaks_up_for_integer_scales_only() {
        let continuous: [(&str, &[&str]); 4] = [("Group", &["A", "B", "C"]), ("Mean", &["4.53", "3.47", "2.51"]), ("Std. Error", &["0.31", "0.22", "0.19"]), ("N", &["6", "5", "6"])];
        let (grim, finding, note) = grim_check(&table(&continuous), "protein conc", "reported means");
        assert_eq!((grim.unwrap().inconsistent, finding), (vec![0, 1, 2], None));
        assert_eq!(note.unwrap(), "3/3 个均值不可能由 N 个整数得到（GRIM：3/3 个报告均值与整数粒度不兼容。）。若 Mean 汇总的是计数或评分，这是数据线索；若是连续测量，GRIM 不适用。");
        let (_, finding, note) = grim_check(&table(&continuous), "Nodule count", "reported means");
        assert_eq!((finding.map(|finding| (finding.kind, finding.score, finding.whole)), note), (Some(("grim".to_string(), 100.0, vec![1, 3])), None));
        let mut labelled = continuous;
        labelled[0].1 = &["lesion_score A", "B", "C"];
        assert!(grim_check(&table(&labelled), "Fig 2", "reported means").1.is_some());
        for text in ["Std. Error", "standard error of the mean", "background-corrected", "account", "discount", "z-score", "Accession number", "upscaled", "encounter", "error bars: SD", "number of mice", "log2 scale"] {
            assert!(!integer_scale(text), "{text}");
        }
        for text in ["Pain score", "nodule_count", "Number of nodules", "Likert", "errors per trial", "得分", "5-point scale"] { assert!(integer_scale(text), "{text}") }
    }

    #[test]
    fn the_sd_column_is_the_same_one_on_every_run() {
        let columns = table(&[("Mean", &["4.50", "3.40", "2.50"]), ("N", &["6", "5", "6"]), ("Std", &["9.99", "9.99", "9.99"]), ("SD", &["1.05", "1.14", "0.55"])]);
        let grim = grim_check(&columns, "", "reported means").0.unwrap();
        assert_eq!((grim.columns, grim.inconsistent, grim.score), (vec![0, 1, 3], vec![], 5.0));
    }

    #[test]
    fn an_out_of_range_cell_is_a_missing_value() {
        for sentinel in ["1e30", "1.7976931348623157e308", "-1.7976931348623157e308", "12345678901234567890123456789", "NaN", "inf"] {
            let grim = grim_check(&table(&[("mean", &[sentinel, "2.5", "3.4"]), ("n", &["4", "4", "7"])]), "s", "reported means").0.unwrap();
            assert_eq!((grim.items, grim.inconsistent.len()), (2, 0), "{sentinel}");
        }
    }

    #[test]
    fn a_mean_that_cannot_be_read_is_left_never_a_crash() {
        assert_eq!((grim_test_single("abc", 10, 2), grim_test_single("1e400", 10, 2), grim_test_single("3.40", 0, 2)), (None, None, None));
        assert_eq!((grim_test_single("3.47", 20, 2), grim_test_single("3.5", 2, 1), grim_test_single("-0.33", 3, 2)), (Some(false), Some(true), Some(true)));
        // More places than a whole number holds: floats from the start, and still an answer.
        assert_eq!(grim_test_single("2.5", 4, 60), Some(true));
        // A sample of none and a mean that is no number count among the rows and not against them.
        let grim = grim_check(&table(&[("Mean", &["3.47", "3.47", "3.40"]), ("N", &["20", "0", "20"])]), "score", "t").0.unwrap();
        assert_eq!((grim.items, grim.inconsistent, grim.score, grim.words.as_str()), (3, vec![0], 63.3, "1/3 个报告均值与整数粒度不兼容。"));
    }

    #[test]
    fn numbers_are_written_as_the_first_tool_wrote_them() {
        assert_eq!((repr(2.0), repr(0.85), repr(1e-5), repr(1.5e16), repr(1e15), repr(-0.0), repr(0.0001)), ("2.0".into(), "0.85".into(), "1e-05".into(), "1.5e+16".into(), "1000000000000000.0".into(), "-0.0".to_string(), "0.0001".to_string()));
        assert_eq!((general(1.0, 4), general(0.86234438, 4), general(5.066746e-34, 4), general(0.00012345, 4), general(123456.0, 4), general(0.0, 4)), ("1".into(), "0.8623".into(), "5.067e-34".into(), "0.0001234".into(), "1.235e+05".to_string(), "0".to_string()));
        assert_eq!((rounded(2.675, 2), rounded(0.5, 0), rounded(1.5, 0), rounded(63.33333333333333, 1)), (2.67, 0.0, 2.0, 63.3));
        // A whole number is written to its ones, whatever zeros it ends in.
        assert_eq!((half_unit(1200.0), half_unit(1.25), half_unit(0.001), half_unit(1e-5), half_unit(1.5e20), half_unit(0.0)), (0.5, 0.005, 0.0005, 5e-6, 5e18, 0.5));
        // Sixteen tenths in numpy's order, and in a row.
        let tenths = [0.1; 16];
        assert_eq!((total(&tenths), tenths.iter().sum::<f64>()), (1.6, 1.6000000000000003));
        assert_eq!((mean(&[1.0, 2.0, 4.0]), std(&[2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0]), median(&[3.0, 1.0, 2.0, 10.0])), (7.0 / 3.0, 2.0, 2.5));
    }
}
