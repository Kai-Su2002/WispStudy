//! One table screened: every check run on it, what they found put in order, and what they have to say of what
//! they did not do. A score is what findings are sorted by, never a chance of anything: the table's own follows
//! its strongest piece of evidence, and the spread of a column's digits is capped where it is made (`WEAK_CAP`).
//!
//! What a finding is about is shown as the file has it (`excerpt`: the rows it names with two of context either
//! side, the columns it names beside the row labels, every row and column under its address), and handed to a
//! model as the cells themselves (`evidence`), so nobody judges a finding by a preview that left its cells out.

use super::cells::{self, BlockView, Column, Finding, Place, WEAK, WEAK_CAP, number};
use super::copies::copied_values_test;
use super::digits::{self, Tested};
use super::sheet::Table;
use super::stats::{self, BlockKind};
use serde::{Deserialize, Serialize};

/// Numbers a column needs before its digits or its relation to another column mean anything.
pub const MIN_COLUMN: usize = 5;
/// The check of two columns' relation tries every pair up to a budget: `PAIR_CELLS` rows in all, `PAIR_LIMIT`
/// pairs at most, and never fewer than `PAIRS_KEPT`. A hundred columns of 3,000 rows, or twenty-eight of
/// 50,000, are compared in full.
const PAIR_CELLS: usize = 20_000_000;
const PAIR_LIMIT: usize = 5000;
const PAIRS_KEPT: usize = 12;
/// Fixed relations one table lists; past that it is one transformation, said in a note.
const RELATIONS_SHOWN: usize = 40;
/// Rows and columns of a table an excerpt shows.
pub const EXCERPT_ROWS: usize = 24;
pub const EXCERPT_COLUMNS: usize = 10;

/// What screening one table came to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Screened {
    /// Strongest first, each with its rows said as the file numbers them.
    pub findings: Vec<Finding>,
    /// What was looked at and explained, and what was not done.
    pub checks: Vec<String>,
    pub score: f64,
    /// How many columns of numbers the digit tests read, and how many rows the table has.
    pub numeric: usize,
    pub rows: usize,
}

/// A column of an excerpt: its name, its address in the file (its letters, or 「第 3 行」 for a table stored
/// sideways) and whether the finding names it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Headed {
    pub name: String,
    pub at: String,
    pub flagged: bool,
}

/// A row of an excerpt: its address (a row number, or a column's letters), whether rows were left out before
/// it, and its cells, each with a mark: 2 for a cell the finding names, 1 for a cell of a column it is about as
/// a whole, 0 for context.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lined {
    pub at: String,
    pub gap: bool,
    pub cells: Vec<(String, u8)>,
}

/// The part of a table a finding is about, as the file has it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Excerpt {
    pub columns: Vec<Headed>,
    pub rows: Vec<Lined>,
    pub sideways: bool,
    /// Rows the finding is about that are not shown.
    pub more_rows: usize,
}

/// A finding of a test of digits or of a relation, about whole columns.
fn tested(kind: &str, target: String, result: &Tested, whole: Vec<usize>) -> Finding {
    Finding::of(kind, if WEAK.contains(&kind) { result.score.min(WEAK_CAP) } else { result.score }, target, result.words.clone(), vec![], whole)
}

/// numpy's percentile of sorted values, between the two nearest.
fn percentile(sorted: &[f64], q: f64) -> f64 {
    let at = q / 100.0 * (sorted.len() - 1) as f64;
    let (low, high) = (at.floor() as usize, at.ceil() as usize);
    sorted[low] + (sorted[high] - sorted[low]) * (at - low as f64)
}

/// The checks of the columns themselves: digits, relations between two columns, copies, GRIM. The findings
/// (their rows still counted from the first data row), the notes, the score, the columns whose last digits a
/// harmless cause explains (by cause), and how many columns of numbers were read.
fn screen_columns(columns: &[Column], sheet: &str, place: &Place, skip: &[&str]) -> (Vec<Finding>, Vec<String>, f64, Vec<(&'static str, Vec<usize>)>, usize) {
    // The columns of numbers: half of what a column holds, five at least, and no index or design variable.
    let numeric: Vec<(usize, Vec<String>)> = columns.iter().enumerate().filter_map(|(at, column)| {
        let kept: Vec<String> = column.cells.iter().map(|cell| cell.trim()).filter(|cell| !cell.is_empty() && number(cell).is_some()).map(str::to_string).collect();
        (kept.len() >= MIN_COLUMN.max(column.cells.len().max(1) / 2) && !cells::is_index(&kept) && !cells::design(&column.name)).then_some((at, kept))
    }).collect();
    let (mut scores, mut findings): (Vec<f64>, Vec<Finding>) = (vec![], vec![]);
    let mut explained: Vec<(&'static str, Vec<usize>)> = vec![];

    for (at, values) in &numeric {
        let Some(result) = digits::last_digit_test(values) else { continue };
        if let Some(artifact) = result.artifact {
            match explained.iter_mut().find(|(known, _)| *known == artifact) {
                Some((_, held)) => held.push(*at),
                None => explained.push((artifact, vec![*at])),
            }
            continue;
        }
        scores.push(result.score.min(WEAK_CAP));
        if result.score >= 40.0 { findings.push(tested("last_digit", columns[*at].name.clone(), &result, vec![*at])) }
    }

    for (at, values) in &numeric {
        let mut logs: Vec<f64> = values.iter().filter_map(|value| number(value)).filter(|value| *value > 0.0).map(f64::log10).collect();
        if logs.len() < 30 { continue }
        // Benford needs the bulk of a column spread over orders of magnitude, not one stray value: the middle
        // 80% must cover 1.5 decades. qPCR Ct values, scores and counts up to a few dozen never get there.
        logs.sort_by(f64::total_cmp);
        if percentile(&logs, 90.0) - percentile(&logs, 10.0) < 1.5 { continue }
        let Some(result) = digits::benford_test(values) else { continue };
        scores.push(result.score.min(WEAK_CAP));
        if result.score >= 40.0 { findings.push(tested("benford", columns[*at].name.clone(), &result, vec![*at])) }
    }

    for (at, values) in &numeric {
        if !values.iter().any(|value| value.contains('.')) || cells::discrete(values) { continue }
        let Some(result) = digits::decimal_consistency_test(values) else { continue };
        scores.push(result.score.min(WEAK_CAP));
        if result.score >= 25.0 { findings.push(tested("decimal_consistency", columns[*at].name.clone(), &result, vec![*at])) }
    }

    // Two columns are paired row by row as the table has them, not by their order among each column's numbers:
    // one blank cell must not shift every row below it against the other column.
    let paired: Vec<usize> = numeric.iter().filter(|(_, values)| !cells::discrete(values)).map(|(at, _)| *at).collect();
    let aligned: Vec<Vec<Option<f64>>> = paired.iter().map(|at| columns[*at].cells.iter().map(|cell| number(cell)).collect()).collect();
    let units: Vec<Vec<f64>> = aligned.iter().map(|values| values.iter().map(|value| value.map_or(0.0, cells::half_unit)).collect()).collect();
    let total = paired.len() * paired.len().saturating_sub(1) / 2;
    let longest = aligned.iter().map(|values| values.len()).max().unwrap_or(1).max(1);
    let budget = PAIRS_KEPT.max(PAIR_LIMIT.min(PAIR_CELLS / longest));
    let (mut seen, mut tried, mut related) = (0, 0, 0);
    let mut exact: Vec<f64> = vec![];
    for i in 0..paired.len() {
        for j in i + 1..paired.len() {
            if tried >= budget { break }
            seen += 1;
            let both: Vec<usize> = (0..aligned[i].len().min(aligned[j].len())).filter(|row| aligned[i][*row].is_some() && aligned[j][*row].is_some()).collect();
            if both.len() < MIN_COLUMN { continue }
            let pick = |values: &[Option<f64>]| both.iter().map(|row| values[*row].unwrap_or(0.0)).collect::<Vec<f64>>();
            let unit = |values: &[f64]| both.iter().map(|row| values[*row]).collect::<Vec<f64>>();
            let (left, right) = (&columns[paired[i]].name, &columns[paired[j]].name);
            let result = digits::fixed_relation_test(&pick(&aligned[i]), &pick(&aligned[j]), left, right, Some((&unit(&units[i]), &unit(&units[j]))));
            tried += 1;
            let flagged = result.score >= 45.0;
            if flagged { related += 1 }
            // Thirty columns that are all one column rescaled are 435 pairs and one thing to say.
            if flagged && related > RELATIONS_SHOWN { continue }
            // A wide table tries thousands of pairs: the first count, and the leads.
            if tried <= PAIRS_KEPT || flagged {
                scores.push(result.score);
                if result.exact { exact.push(result.score) }
            }
            if flagged { findings.push(tested("fixed_relation", format!("{left} ↔ {right}"), &result, vec![paired[i], paired[j]])) }
        }
    }

    let copied = copied_values_test(columns, place, skip);
    let mut notes = copied.notes;
    if seen < total { notes.push(format!("数值列有 {} 列、两两 {total} 对，两列固定关系按顺序比了前 {seen} 对，其余 {} 对没有比。", paired.len(), total - seen)) }
    if related > RELATIONS_SHOWN { notes.push(format!("成立的两列固定关系有 {related} 对，只列出前 {RELATIONS_SHOWN} 对；这么多列互成固定关系，多半是同一组数据的换算或归一化。")) }
    let strongest_copy = copied.findings.iter().map(|finding| finding.score).fold(None, |most: Option<f64>, score| Some(most.map_or(score, |most| most.max(score))));
    if let Some(score) = strongest_copy { scores.push(score) }
    findings.extend(copied.findings);

    let (grim, finding, note) = digits::grim_check(columns, sheet, "reported means");
    if let Some(grim) = grim {
        scores.push(if finding.is_some() { grim.score } else { 0.0 });
        findings.extend(finding);
        notes.extend(note);
    }

    findings.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut overall = if scores.is_empty() { 0.0 } else { (0.6 * scores.iter().copied().fold(0.0, f64::max) + 0.4 * scores.iter().sum::<f64>() / scores.len() as f64).min(100.0) };
    // Copied cells and an exact fixed ratio or difference are not diluted by milder tests of a spread.
    for score in strongest_copy.into_iter().chain(exact) { overall = overall.max(score) }
    (findings, notes, (overall * 10.0).round() / 10.0, explained, numeric.len())
}

/// GRIM over the Mean | SD | N blocks cut out of the grid, where no raw data can be recomputed against them
/// (with raw data the recomputation says more).
fn grim_blocks(table: &Table, checks: &mut Vec<String>) -> Vec<Finding> {
    let mut findings = vec![];
    for block in &table.stats {
        if block.kind != BlockKind::Descriptive || !block.replicates.is_empty() || block.rows.iter().any(|row| row.first().is_some_and(|name| table.groups.get(&cells::key(name)).is_some())) { continue }
        let columns: Vec<Column> = block.header.iter().enumerate().map(|(k, name)| Column { name: name.clone(), cells: block.rows.iter().map(|row| row.get(k).cloned().unwrap_or_default()).collect() }).collect();
        let label = [block.panel.as_str(), block.category.as_str()].into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join("，");
        let place = format!("{} {}{}", table.name, block.at, if label.is_empty() { String::new() } else { format!("（{label}）") });
        let (grim, finding, note) = digits::grim_check(&columns, &table.name, &place);
        if let (Some(grim), Some(mut finding)) = (grim, finding) {
            finding.target = place;
            // The finding is about the block, which is its own table: its columns are no columns of this one.
            finding.whole.clear();
            finding.block = Some(BlockView { at: block.at.clone(), header: block.header.clone(), rows: block.rows.iter().take(EXCERPT_ROWS).cloned().collect(), hits: grim.inconsistent.iter().copied().filter(|row| *row < EXCERPT_ROWS).collect() });
            findings.push(finding);
        } else if let Some(note) = note {
            checks.push(format!("{place} {note}"));
        }
    }
    findings
}

/// Every check of one table: the digit tests on its raw columns, the structural checks, and the checks of the
/// statistics tables that belong to it. `skip` names checks turned off (`periodic`).
pub fn screen(table: &Table, skip: &[&str]) -> Screened {
    let (mut findings, notes, mut score, explained, numeric) = screen_columns(&table.columns, &table.name, &table.place, skip);
    let mut checks: Vec<String> = explained.iter().map(|(reason, columns)| format!("{}：{} {}", table.name, digits::names(&columns.iter().map(|at| table.columns[*at].name.as_str()).collect::<Vec<_>>()), digits::artifact_note(reason))).collect();
    checks.extend(notes.iter().map(|note| format!("{}：{}", table.name, table.place.in_file(note))));
    // Said, not passed over in silence.
    let most = table.columns.iter().map(|column| column.cells.iter().filter(|cell| number(cell).is_some()).count()).max().unwrap_or(0);
    if numeric == 0 && most > 0 && most < MIN_COLUMN { checks.push(format!("{}：每列最多 {most} 个数，末位、本福特、小数位和两列固定关系要一列至少 {MIN_COLUMN} 个数，这张表不做这几项。", table.name)) }
    for finding in findings.iter_mut() {
        finding.target = table.place.in_file(&finding.target);
        finding.detail = table.place.in_file(&finding.detail);
    }
    if !table.stats.is_empty() {
        let checked = stats::check_blocks(&table.stats, &table.name, &table.groups);
        checks.extend(checked.checks);
        let mut of_blocks = checked.findings;
        of_blocks.extend(grim_blocks(table, &mut checks));
        if !of_blocks.is_empty() {
            score = score.max(of_blocks.iter().map(|finding| finding.score).fold(0.0, f64::max));
            of_blocks.extend(findings);
            findings = of_blocks;
            findings.sort_by(|a, b| b.score.total_cmp(&a.score));
        }
    }
    Screened { findings, checks, score, numeric, rows: table.columns.iter().map(|column| column.cells.len()).max().unwrap_or(0) }
}

/// The label columns of a table, found once for every excerpt of it.
pub fn label_columns(columns: &[Column]) -> Vec<usize> {
    (0..columns.len()).filter(|at| cells::is_label(&columns[*at].cells)).collect()
}

/// The part of a table a finding is about, as the file has it: the rows it names with `context` rows either
/// side, the columns it names next to the row labels, and every row and column under its address.
pub fn excerpt(columns: &[Column], place: &Place, cells: &[(usize, usize)], whole: &[usize], labels: &[usize]) -> Excerpt {
    const CONTEXT: usize = 2;
    let flagged: Vec<usize> = (0..columns.len()).filter(|at| whole.contains(at) || cells.iter().any(|(column, _)| column == at)).collect();
    let labels: Vec<usize> = labels.iter().copied().filter(|at| !flagged.contains(at)).take(2).collect();
    let shown: Vec<usize> = (0..columns.len()).filter(|at| flagged.contains(at) || labels.contains(at)).take(EXCERPT_COLUMNS).collect();
    let rows = shown.iter().map(|at| columns[*at].cells.len()).max().unwrap_or(0);
    let mut wanted: Vec<usize> = if cells.is_empty() { (0..rows).collect() } else { cells.iter().flat_map(|(_, row)| row.saturating_sub(CONTEXT)..=row + CONTEXT).filter(|row| *row < rows).collect() };
    wanted.sort_unstable();
    wanted.dedup();
    let mut previous: Option<usize> = None;
    let lines = wanted.iter().take(EXCERPT_ROWS).map(|row| {
        let line = Lined {
            at: place.along.get(*row).cloned().unwrap_or_else(|| (row + 1).to_string()),
            gap: previous.is_some_and(|previous| *row != previous + 1),
            cells: shown.iter().map(|at| (columns[*at].cells.get(*row).cloned().unwrap_or_default(), if cells.contains(&(*at, *row)) { 2 } else if whole.contains(at) { 1 } else { 0 })).collect(),
        };
        previous = Some(*row);
        line
    }).collect();
    let address = |at: usize| match place.across.get(at).filter(|across| !across.is_empty()) {
        Some(across) if place.sideways => format!("第 {across} 行"),
        Some(across) => across.clone(),
        None => String::new(),
    };
    Excerpt { columns: shown.iter().map(|at| Headed { name: columns[*at].name.clone(), at: address(*at), flagged: flagged.contains(at) }).collect(), rows: lines, sideways: place.sideways, more_rows: wanted.len().saturating_sub(EXCERPT_ROWS) }
}

/// The first rows of a table as the file has them, for a look at it: every cell in the text's own colour.
pub fn opening(columns: &[Column], place: &Place, rows: usize, wide: usize) -> Excerpt {
    let whole: Vec<usize> = (0..columns.len().min(wide)).collect();
    let cut: Vec<Column> = columns.iter().take(wide).map(|column| Column { cells: column.cells.iter().take(rows).cloned().collect(), ..column.clone() }).collect();
    excerpt(&cut, place, &[], &whole, &[])
}

/// Every value a finding marks, each under its cell's address, up to `limit`: unlike an excerpt, nothing between
/// the first and the last is left out. With it, how many cells the finding marks in all.
pub fn evidence(columns: &[Column], place: &Place, cells: &[(usize, usize)], whole: &[usize], limit: usize) -> (Vec<(String, String)>, usize) {
    let mut wanted: Vec<(usize, usize)> = cells.iter().copied().chain(whole.iter().flat_map(|at| (0..columns.get(*at).map_or(0, |column| column.cells.len())).map(|row| (*at, row)))).filter(|(at, row)| columns.get(*at).is_some_and(|column| *row < column.cells.len())).collect();
    // Row by row, as the table is read.
    wanted.sort_unstable_by_key(|(at, row)| (*row, *at));
    wanted.dedup();
    (wanted.iter().take(limit).map(|(at, row)| (place.cell(columns, *at, *row), columns[*at].cells[*row].clone())).collect(), wanted.len())
}

/// What kind of likeness a finding of copied values is, by the words of its detail: what it is called, and what
/// the marks on its excerpt mean. The marked cells of a scaled copy are not equal values, and a reader must be
/// told so.
pub fn likeness(finding_kind: &str, target: &str, detail: &str) -> Option<(&'static str, &'static str)> {
    if finding_kind == "fixed_relation" && detail.contains("个对应列均保持同一差值") { return Some(("行间固定差值（弱线索）", "小样本算术关系；标出的单元格加减后对应，需核对计数格点与实验设计。")) }
    if !matches!(finding_kind, "copied_values" | "copied_across_sheets") { return None }
    let has = |phrases: &[&str]| phrases.iter().any(|phrase| detail.contains(phrase));
    if detail.contains("模板循环重复") { return Some(("周期噪声模板", "逐格差分按同一段模板循环；标出的是整列。独立测量的噪声不会周期重复。")) }
    if has(&["相差 10 的整数倍", "只差整十"]) { return Some(("整十差值", "小数部分相同，整数部分不同；标出的单元格并不相等。")) }
    if has(&["同一差值", "固定差值填充"]) { return Some(("差值对应", "标出的单元格加减固定数值后对应，原值并不相同。")) }
    if has(&["同一比例", "精确比例", "精确等比", "逐格成同一倍数"]) { return Some(("比例对应", "标出的单元格乘系数后对应，不是原值相同。")) }
    if detail.contains("复制后改了") || (detail.contains("末尾") && has(&["前面不同", "只差"])) { return Some(("尾数相同", "标出的单元格部分数字不同但尾数相同，不是整个数值重复。")) }
    if has(&["完全相同", "原样出现", "在同一行的值都是", "散布的重复值"]) || target == "散布的重复值" { return Some(("数值相同", "标出的是原值相等的单元格；一条线索里可能有几组不同的重复值。")) }
    None
}

/// What a score's band means, in a sentence.
pub fn conclusion(score: f64) -> &'static str {
    match cells::band(score) {
        "critical" => "多项指标同时偏离。这是需要核对原始记录的线索，不是造假结论。",
        "high" => "有几处不自然的数值关系或分布。建议对照实验记录逐项复核。",
        "medium" => "有轻微模式。仪器精度、单位换算或四舍五入都可能造成同样的痕迹。",
        _ => "这些列没有出现明显的统计破绽。通过筛查不等于数据真实。",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> (Vec<Column>, Place) {
        let columns = vec![Column::new("Sample", &["a", "b", "c", "d", "e", "f", "g"]), Column::new("WT", &["1.1", "1.2", "1.3", "1.4", "1.5", "1.6", "1.7"]), Column::new("KO", &["2.1", "2.2", "2.3", "2.4", "2.5", "2.6", "2.7"]), Column::new("Other", &["9", "9", "9", "9", "9", "9", "9"])];
        let place = Place { sideways: false, along: (3..10).map(|n| n.to_string()).collect(), across: vec!["A".into(), "B".into(), "C".into(), "D".into()] };
        (columns, place)
    }

    #[test]
    fn an_excerpt_shows_the_cells_named_with_their_addresses() {
        let (columns, place) = table();
        let shown = excerpt(&columns, &place, &[(1, 0), (2, 5)], &[], &label_columns(&columns));
        // The label column and the two flagged ones; rows 0–2 and 3–6, with a gap said between them.
        assert_eq!(shown.columns.iter().map(|column| (column.name.as_str(), column.at.as_str(), column.flagged)).collect::<Vec<_>>(), vec![("Sample", "A", false), ("WT", "B", true), ("KO", "C", true)]);
        assert_eq!(shown.rows.iter().map(|row| row.at.as_str()).collect::<Vec<_>>(), vec!["3", "4", "5", "6", "7", "8", "9"]);
        assert_eq!(shown.rows[0].cells, vec![("a".to_string(), 0), ("1.1".to_string(), 2), ("2.1".to_string(), 0)]);
        assert_eq!((shown.rows[5].cells[2].clone(), shown.more_rows), (("2.6".to_string(), 2), 0));
        let apart = excerpt(&columns, &place, &[(1, 0), (1, 6)], &[], &[]);
        assert_eq!(apart.rows.iter().map(|row| (row.at.as_str(), row.gap)).collect::<Vec<_>>(), vec![("3", false), ("4", false), ("5", false), ("7", true), ("8", false), ("9", false)]);
        // A finding about whole columns shows them whole.
        let whole = excerpt(&columns, &place, &[], &[2], &[0]);
        assert_eq!((whole.rows.len(), whole.rows[3].cells.clone()), (7, vec![("d".to_string(), 0), ("2.4".to_string(), 1)]));
    }

    #[test]
    fn evidence_holds_every_marked_cell_row_by_row() {
        let (columns, place) = table();
        let (held, total) = evidence(&columns, &place, &[(2, 1), (1, 1), (1, 0), (1, 0)], &[], 10);
        assert_eq!((held, total), (vec![("B3".to_string(), "1.1".to_string()), ("B4".into(), "1.2".into()), ("C4".into(), "2.2".into())], 3));
        let (held, total) = evidence(&columns, &place, &[], &[1, 2], 4);
        assert_eq!((held.len(), total, held[3].0.as_str()), (4, 14, "C4"));
    }

    #[test]
    fn a_likeness_is_told_by_the_words_of_the_finding() {
        assert_eq!(likeness("copied_values", "WT", "第 1–4 行与第 9–12 行完全相同（1.1、1.2、1.3…）。").map(|found| found.0), Some("数值相同"));
        assert_eq!(likeness("copied_values", "a ↔ b", "逐格成同一倍数 × 1.37").map(|found| found.0), Some("比例对应"));
        assert_eq!(likeness("fixed_relation", "第 1 行 ↔ 第 2 行", "3 个对应列均保持同一差值：第 2 行 = 第 1 行 + 0.5").map(|found| found.0), Some("行间固定差值（弱线索）"));
        assert!(likeness("benford", "WT", "首位数字分布偏离").is_none() && likeness("copied_values", "WT", "别的说法").is_none());
    }

    #[test]
    fn a_small_table_says_what_was_not_done() {
        let table = Table { name: "S1".into(), columns: vec![Column::new("WT", &["1.5", "2.5", "3.5"]), Column::new("KO", &["4.5", "5.5", "6.5"])], ..Default::default() };
        let screened = screen(&table, &[]);
        assert!(screened.findings.is_empty() && screened.numeric == 0 && screened.rows == 3);
        assert!(screened.checks.iter().any(|check| check.contains("每列最多 3 个数")), "{:?}", screened.checks);
    }
}
