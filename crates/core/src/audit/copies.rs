//! Cells that independent measurements cannot give by chance: rows that stand twice, a noisy tail kept under a
//! changed front, a stretch of a column repeated, rows that are another's exact multiple, a rounding that breaks.
//!
//! The checks are structural, and each count of coincidences is held against what chance gives a table of that
//! size. The cells and tails read alone need five significant digits and are no computed ratio (`informative`); a
//! shared tail is read before any zeros at the end. What needs a number exactly (a difference of two printed
//! values, the part after the point) is worked out on the digits as written (`Dec`), never on floats.

use super::cells::{Column, Dec, Finding, Place, design, discrete, grain, informative, is_index, lattice_step, ln_gamma, measured, number, piled, places, poisson_at_least, precise, row_labels, significant, small_ratio, sorted};
use super::runs::{Found, periodic_template_test, row_offset_test, sequence_copy_test};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Rows past which every two rows are no longer compared.
// ponytail: the row-pair checks compare every two rows, O(rows^2); a longer table (raw instrument output, 5000
// rows) skips them and the report says so. Index rows by value if long tables need them.
pub const ROW_PAIRS: usize = 1000;
/// Cells one value may take across tables before it is a grid or plateau value, not a copy.
pub const PILE: usize = 20;
/// Digits of measurement noise an edited copy keeps of its source.
pub const TAIL: usize = 4;
/// A count of coincidences is a lead once chance gives it this rarely, over everything tried.
pub const BY_CHANCE: f64 = 1e-4;
/// The steps of a dilution series or a standard curve: a row that climbs by one of them is a design.
pub const DILUTIONS: [f64; 10] = [0.1, 0.2, 0.25, 1.0 / 3.0, 0.5, 2.0, 3.0, 4.0, 5.0, 10.0];

/// What a copy with its front edited keeps of a value: its decimal places, how many zeros pad its end, and its
/// last digits before them.
pub type Tail = (usize, usize, String);

/// A printed value as a set holds it: its digits and places, the zeros at its end dropped.
type Exact = (i128, u32);

fn copy(score: f64, target: String, detail: String, cells: Vec<(usize, usize)>) -> Finding {
    Finding::of("copied_values", score, target, detail, cells, vec![])
}

/// The structural checks of one table. `skip` names checks turned off (`periodic`).
///
/// Identical rows across groups, a shared noisy tail under a different front (copied, then a digit edited), a
/// group copied whole, a value or a tail met along a row, a row that climbs by an exact ratio that is no dilution,
/// a run repeated inside a column; then the checks of rows against rows and columns against columns, and the
/// exact sequences of `runs`.
pub fn copied_values_test(columns: &[Column], place: &Place, skip: &[&str]) -> Found {
    let name = |at: usize| columns[at].name.as_str();
    // The columns whose values say something when met again, and of each the cells that do ("" for the others).
    let telling: Vec<Vec<bool>> = columns.iter().map(|column| column.cells.iter().map(|cell| informative(cell)).collect()).collect();
    let names: Vec<usize> = (0..columns.len()).filter(|at| telling[*at].iter().filter(|keep| **keep).count() >= 2 && lattice_step(&columns[*at].filled()).is_none() && !piled(&columns[*at].cells)).collect();
    let n_rows = names.iter().map(|at| columns[*at].cells.len()).max().unwrap_or(0);
    let cell: Vec<Vec<&str>> = names.iter().map(|at| (0..n_rows).map(|i| if telling[*at].get(i) == Some(&true) { columns[*at].cells[i].as_str() } else { "" }).collect()).collect();
    let tail: Vec<Vec<Option<Tail>>> = cell.iter().map(|texts| texts.iter().map(|text| tail_key(text, TAIL)).collect()).collect();
    let tried = names.len() * names.len().saturating_sub(1) / 2;
    let (mut findings, mut notes): (Vec<Finding>, Vec<String>) = (vec![], vec![]);
    let mut covered: HashSet<(usize, usize)> = HashSet::new();

    // Every two columns are compared cell by cell: on numbers standing for the texts and for the tails (0 for
    // none), so a pair costs two passes over whole numbers, not a comparison of words in every row.
    let mut texts: HashMap<&str, u32> = HashMap::new();
    let code: Vec<Vec<u32>> = cell.iter().map(|column| column.iter().map(|text| {
        if text.is_empty() { return 0 }
        let next = texts.len() as u32 + 1;
        *texts.entry(*text).or_insert(next)
    }).collect()).collect();
    let mut tails: HashMap<&Tail, u32> = HashMap::new();
    let tail_code: Vec<Vec<u32>> = tail.iter().map(|column| column.iter().map(|key| {
        let Some(key) = key else { return 0 };
        let next = tails.len() as u32 + 1;
        *tails.entry(key).or_insert(next)
    }).collect()).collect();
    for (p, a) in names.iter().enumerate() {
        for (q, b) in names.iter().enumerate().skip(p + 1) {
            let same: Vec<usize> = (0..n_rows).filter(|i| code[p][*i] != 0 && code[p][*i] == code[q][*i]).collect();
            let run = longest_run(&same);
            if run.len() >= 3 {
                covered.extend(run.iter().flat_map(|i| [(*a, *i), (*b, *i)]));
                findings.push(copy(85.0, format!("{} ↔ {}", name(*a), name(*b)), format!("第 {}–{} 行两组数值逐行完全相同（例如 {}）。不同组的独立测量不会逐行相同，像是复制了同一组数据。", run[0] + 1, run[run.len() - 1] + 1, cell[p][run[0]]), run.iter().flat_map(|i| [(*a, *i), (*b, *i)]).collect()));
            }
            let edited: Vec<usize> = (0..n_rows).filter(|i| tail_code[p][*i] != 0 && tail_code[p][*i] == tail_code[q][*i] && code[p][*i] != code[q][*i]).collect();
            if edited.len() >= 2 && tails_beat_chance(edited.len(), &tail[p], &tail[q], tried) {
                let i = edited[0];
                findings.push(copy(80.0, format!("{} ↔ {}", name(*a), name(*b)), format!("{} 行只差前面个别数字、末尾 {} 位完全相同（例如 {} 与 {}）。末位是测量噪声，不同样本不会恰好相同，像是复制后改了数字。", edited.len(), shared_tail(cell[p][i], cell[q][i]), cell[p][i], cell[q][i]), edited.iter().flat_map(|k| [(*a, *k), (*b, *k)]).collect()));
            }
        }
    }

    // A group copied whole: three 2-decimal values do not line up row for row by chance, so this needs neither
    // the five significant digits above (those tell an edited tail apart) nor five rows.
    let groups: Vec<usize> = (0..columns.len()).filter(|at| {
        let filled = columns[*at].filled();
        !design(name(*at)) && !is_index(&filled) && !discrete(&filled) && columns[*at].cells.iter().filter(|cell| number(cell).is_some() && significant(cell) >= 3).count() >= 3
    }).collect();
    let numbers: Vec<Vec<Option<f64>>> = groups.iter().map(|at| columns[*at].cells.iter().map(|cell| number(cell)).collect()).collect();
    for (p, a) in groups.iter().enumerate() {
        for (q, b) in groups.iter().enumerate().skip(p + 1) {
            // The rows where both hold a number; two unrelated columns part at the first.
            let (mut rows, mut differ) = (vec![], false);
            for (i, pair) in numbers[p].iter().zip(&numbers[q]).enumerate() {
                let (Some(x), Some(y)) = pair else { continue };
                if x != y {
                    differ = true;
                    break;
                }
                rows.push(i);
            }
            if differ || rows.len() < 3 || different(rows.iter().filter_map(|i| numbers[p][*i])) < 3 { continue }
            // The run check above reported these cells.
            if rows.iter().all(|i| covered.contains(&(*a, *i))) { continue }
            covered.extend(rows.iter().flat_map(|i| [(*a, *i), (*b, *i)]));
            findings.push(copy(85.0, format!("{} ↔ {}", name(*a), name(*b)), format!("两组 {} 个值逐行完全相同（例如 {}）。不同组的独立测量不会逐行相同，像是复制了同一组数据。", rows.len(), columns[*a].cells[rows[0]]), rows.iter().flat_map(|i| [(*a, *i), (*b, *i)]).collect()));
        }
    }

    // How often two tails of different rows meet, and the rows with three tails to compare: found when first needed.
    let mut row_tails: Option<(f64, usize)> = None;
    for i in 0..n_rows {
        // Each different value among the row's cells no finding names yet, in the row's order, with how many
        // groups hold it. Of two that tie, here and below, the first in the row is taken.
        let mut values: Vec<(&str, usize)> = vec![];
        for k in (0..names.len()).filter(|k| !cell[*k][i].is_empty() && !covered.contains(&(names[*k], i))) {
            match values.iter_mut().find(|(text, _)| *text == cell[k][i]) {
                Some(entry) => entry.1 += 1,
                None => values.push((cell[k][i], 1)),
            }
        }
        if let Some((top, count)) = values.iter().rev().max_by_key(|(_, count)| *count).filter(|(_, count)| *count >= 3) {
            findings.push(copy(70.0, format!("第 {} 行", i + 1), format!("{count} 组在同一行的值都是 {top}，独立测量不会这样。"), (0..names.len()).filter(|k| cell[*k][i] == *top && !covered.contains(&(names[*k], i))).map(|k| (names[k], i)).collect()));
        }
        let mut shared: Vec<(Tail, Vec<&str>)> = vec![];
        for (text, _) in &values {
            let Some(key) = tail_key(text, TAIL) else { continue };
            match shared.iter_mut().find(|(tail, _)| *tail == key) {
                Some(group) => group.1.push(text),
                None => shared.push((key, vec![text])),
            }
        }
        if let Some((_, edited)) = shared.iter().rev().max_by_key(|(_, group)| group.len()).filter(|(_, group)| group.len() >= 3) {
            let (rate, rows) = *row_tails.get_or_insert_with(|| row_tail_rate(&(0..n_rows).map(|k| tail.iter().filter_map(|column| column[k].as_ref()).collect()).collect::<Vec<Vec<&Tail>>>()));
            // Sets of this many values among the row's, each further one sharing the tail by chance, over every row.
            let by_chance = choose(shared.iter().map(|(_, group)| group.len()).sum(), edited.len()) * rate.powi(edited.len() as i32 - 1) * rows as f64;
            if by_chance < BY_CHANCE {
                let mut shown = edited.clone();
                shown.sort_unstable();
                shown.truncate(5);
                findings.push(copy(80.0, format!("第 {} 行", i + 1), format!("{} 组的值末尾 {TAIL} 位相同、前面不同（{}）。末位是测量噪声，不同样本不会恰好相同，像是复制后改了前面的数字。", edited.len(), shown.join("、")), (0..names.len()).filter(|k| edited.contains(&cell[*k][i])).map(|k| (names[k], i)).collect()));
            }
        }
        if let Some((ratio, length, start)) = ratio_run(&cell.iter().map(|column| number(column[i])).collect::<Vec<_>>(), 4) {
            if DILUTIONS.iter().any(|d| (ratio - d).abs() <= 1e-3 * d) {
                notes.push(format!("第 {} 行连续 {length} 个值依次是前一个的 {} 倍，像稀释梯度或标准曲线。", i + 1, general(ratio, 4)));
            } else {
                findings.push(copy(85.0, format!("第 {} 行", i + 1), format!("连续 {length} 个值依次是前一个的 {} 倍。实测数据不会呈精确等比，像是按公式生成。", general(ratio, 4)), names[start..start + length].iter().map(|at| (*at, i)).collect()));
            }
        }
    }

    // An exact ratio held row after row is structural even for ratio-derived values (k/76 × 1.02), so this check
    // takes every precise column that is no score, not only the informative ones.
    let ratio_columns: Vec<usize> = (0..columns.len()).filter(|at| columns[*at].cells.iter().filter(|cell| precise(cell).is_some()).count() >= 4 && !discrete(&columns[*at].filled())).collect();
    let rows = columns.iter().map(|column| column.cells.len()).max().unwrap_or(0);
    let paired = rows <= ROW_PAIRS;
    if !paired { notes.push(format!("表有 {rows} 行，超过 {ROW_PAIRS} 行，逐行两两比对（整行复制、横向重复序列、整块成倍数、两行整十平移）没有做。")) }
    if paired { findings.extend(scaled_blocks(columns, &names, n_rows)) }
    findings.extend(partial_ratios(columns, &ratio_columns, 4));
    findings.extend(partial_offsets(columns, &measured(columns), 4));
    findings.extend(round_shifts(columns, paired));
    if paired { findings.extend(row_copies(columns, 3)) }
    findings.extend(granularity_breaks(columns));

    for (k, at) in names.iter().enumerate() {
        let values = &cell[k];
        let mut seen: HashMap<(&str, &str), usize> = HashMap::new();
        for i in 0..n_rows.saturating_sub(1) {
            let pair = (values[i], values[i + 1]);
            // A block of ties in a sorted column is not a copied sequence.
            if pair.0.is_empty() || pair.1.is_empty() || pair.0 == pair.1 { continue }
            if let Some(j) = seen.get(&pair).copied().filter(|j| j + 1 < i) {
                // The earlier stretch ends where the later one begins: a, b, a, b, a, b is one pair twice, not rows 1–4 and 3–6.
                let mut length = 2;
                while i + length < n_rows && j + length < i && !values[i + length].is_empty() && values[j + length] == values[i + length] { length += 1 }
                let shown = format!("{}{}", values[j..j + length.min(3)].join("、"), if length > 3 { "…" } else { "" });
                findings.push(copy(75.0, name(*at).to_string(), format!("第 {}–{} 行与第 {}–{} 行完全相同（{shown}）。", j + 1, j + length, i + 1, i + length), [j, i].into_iter().flat_map(|start| (start..start + length).map(|row| (*at, row))).collect()));
                break;
            }
            seen.entry(pair).or_insert(i);
        }
    }

    // Scattered matches are judged against the cells as they stood: taking a new short run out first can erase a
    // broader repeat (seven values of nine).
    let named: HashSet<(usize, usize)> = findings.iter().flat_map(|finding| finding.cells.iter().copied()).collect();
    let scattered = scattered_repeats(columns, &named);
    let sequences = sequence_copy_test(columns, &findings.iter().chain(&scattered).map(|finding| finding.cells.clone()).collect::<Vec<_>>(), place);
    findings.extend(sequences.findings);
    notes.extend(sequences.notes);
    findings.extend(scattered);
    let offsets = row_offset_test(columns, place, None);
    findings.extend(offsets.findings);
    notes.extend(offsets.notes);
    if skip.contains(&"periodic") {
        notes.push("按设置跳过了周期噪声模板扫描。".to_string());
    } else {
        // Column by column, so not behind the row limit.
        findings.extend(periodic_template_test(columns).findings);
    }
    Found { findings, notes }
}

// ---- rows against rows

/// Two different rows (conditions, genotypes, time points) with the same values in the same columns: a row copied
/// sideways. Three 4-digit values matching in order do not happen by chance.
fn row_copies(columns: &[Column], min_cells: usize) -> Vec<Finding> {
    // A column sorted by value (ranks, not samples) gives its rows no meaning across columns.
    let numeric: Vec<usize> = (0..columns.len()).filter(|at| columns[*at].cells.iter().filter(|cell| precise(cell).is_some()).count() >= 2 && !discrete(&columns[*at].filled()) && !sorted(&columns[*at].cells)).collect();
    let n_rows = numeric.iter().map(|at| columns[*at].cells.len()).max().unwrap_or(0);
    let grid: Vec<Vec<&str>> = (0..n_rows).map(|i| numeric.iter().map(|at| columns[*at].cells.get(i).filter(|cell| precise(cell).is_some()).map_or("", |cell| cell.as_str())).collect()).collect();
    let labels = row_labels(columns);
    let label = |i: usize| labels.get(i).filter(|label| !label.is_empty()).cloned().unwrap_or_else(|| format!("第 {} 行", i + 1));
    let mut findings = vec![];
    for i in 0..n_rows {
        for j in i + 1..n_rows {
            let same: Vec<usize> = (0..numeric.len()).filter(|k| !grid[i][*k].is_empty() && grid[i][*k] == grid[j][*k]).collect();
            if same.len() < min_cells { continue }
            let (left, right) = (label(i), label(j));
            let shown = same.iter().take(4).map(|k| grid[i][*k]).collect::<Vec<_>>().join("、");
            findings.push(copy(85.0, format!("{left} ↔ {right}"), format!("「{left}」与「{right}」两行有 {} 个值完全相同（{shown}）。不同条件或样本的测量不会整行一致，像是把一行复制到了另一行。", same.len()), same.iter().flat_map(|k| [(numeric[*k], i), (numeric[*k], j)]).collect()));
        }
    }
    findings
}

/// Consecutive rows that equal earlier rows times one constant across several columns (rows 6–8 = rows 1–3 ×
/// 0.85): a block generated from existing data.
fn scaled_blocks(columns: &[Column], names: &[usize], n_rows: usize) -> Vec<Finding> {
    let grid: Vec<Vec<Option<f64>>> = names.iter().map(|at| (0..n_rows).map(|i| columns[*at].cells.get(i).and_then(|cell| precise(cell))).collect()).collect();
    let at = |k: usize, i: usize| grid[k].get(i).copied().flatten();
    // Every later row over this one: the ratios of a pair of rows sorted, where three equal ratios sit side by
    // side; the first such three give the pair's ratio.
    let mut ratio_at: BTreeMap<(usize, usize), f64> = BTreeMap::new();
    let mut ratios: Vec<f64> = Vec::with_capacity(names.len());
    for first in 0..if names.len() >= 3 { n_rows.saturating_sub(1) } else { 0 } {
        for second in first + 1..n_rows {
            ratios.clear();
            ratios.extend((0..names.len()).filter_map(|k| Some(at(k, second)? / at(k, first)?)).filter(|ratio| !ratio.is_nan()));
            ratios.sort_by(f64::total_cmp);
            if let Some(three) = ratios.windows(3).find(|three| (three[1] - 1.0).abs() > 1e-6 && same_ratio(three[0], three[2])) { ratio_at.insert((first, second), three[1]); }
        }
    }
    let (mut findings, mut used) = (vec![], HashSet::new());
    for (&(first, second), &ratio) in &ratio_at {
        if used.contains(&(first, second)) { continue }
        let mut length = 1;
        while ratio_at.get(&(first + length, second + length)).is_some_and(|next| same_ratio(*next, ratio)) {
            used.insert((first + length, second + length));
            length += 1;
        }
        if length < 2 { continue }
        let hits: Vec<(usize, usize)> = (0..length).flat_map(|k| (0..names.len()).map(move |column| (k, column))).filter(|(k, column)| matches!((at(*column, first + k), at(*column, second + k)), (Some(from), Some(to)) if same_ratio(to / from, ratio))).flat_map(|(k, column)| [(names[column], first + k), (names[column], second + k)]).collect();
        findings.push(copy(85.0, format!("第 {}–{} 行", second + 1, second + length), format!("第 {}–{} 行 = 第 {}–{} 行 × {}，{} 个单元格精确成立。实测数据不会整块按同一比例重复，像是由已有数据乘系数生成。", second + 1, second + length, first + 1, first + length, general(ratio, 6), hits.len() / 2), hits));
    }
    findings
}

/// One line of a table for `round_shifts`: a column read down or a row read across. Its cells are (the column's
/// place among the columns read, the row).
struct Line {
    cells: Vec<(usize, usize)>,
    name: String,
    row: Option<usize>,
}

/// Two columns, or two rows, that keep each other's decimals while the whole part moves by tens (197.2 → 167.2,
/// 165.5 → 155.5): copied, then the tens digit changed. At one or two decimals a shared decimal is common; one on
/// 70% of the cells, with every whole-number shift a multiple of ten, is not (after paperconan's
/// round_shift_shared_fraction, MIT). Long shared tails are the edited-tail check's.
fn round_shifts(columns: &[Column], rows: bool) -> Vec<Finding> {
    let names: Vec<usize> = measured(columns).into_iter().filter(|at| !sorted(&columns[*at].cells)).collect();
    let n_rows = names.iter().map(|at| columns[*at].cells.len()).max().unwrap_or(0);
    let grid: Vec<Vec<Option<Dec>>> = names.iter().map(|at| (0..n_rows).map(|i| columns[*at].cells.get(i).and_then(|cell| Dec::read(cell))).collect()).collect();
    let labels = row_labels(columns);
    let mut lines: Vec<Line> = (0..names.len()).map(|k| Line { cells: (0..n_rows).map(|i| (k, i)).collect(), name: columns[names[k]].name.clone(), row: None }).collect();
    if rows {
        lines.extend((0..n_rows).map(|i| Line { cells: (0..names.len()).map(|k| (k, i)).collect(), name: labels.get(i).filter(|label| !label.is_empty()).cloned().unwrap_or_else(|| format!("第 {} 行", i + 1)), row: Some(i) }));
    }
    // Two cells can only be a shift of each other with the same decimals: compare those first, cheaply.
    let fractions: Vec<Vec<Option<Exact>>> = lines.iter().map(|line| line.cells.iter().map(|(k, i)| grid[*k][*i].and_then(fraction)).collect()).collect();
    let text = |k: usize, i: usize| columns[names[k]].cells[i].as_str();
    let mut findings = vec![];
    for (x, left) in lines.iter().enumerate() {
        for (y, right) in lines.iter().enumerate().skip(x + 1) {
            if left.row.is_none() != right.row.is_none() || fractions[x].iter().zip(&fractions[y]).filter(|(f, g)| f.is_some() && f == g).count() < 5 { continue }
            // The cells that moved by tens: both cells, the first one's value and the step between them.
            let mut shifted: Vec<((usize, usize), (usize, usize), Dec, Dec)> = vec![];
            let (mut paired, mut broken) = (0, false);
            for (from, to) in left.cells.iter().zip(&right.cells) {
                let (Some(a), Some(b)) = (grid[from.0][from.1], grid[to.0][to.1]) else { continue };
                paired += 1;
                let Some(step) = apart(a, b).map(Dec::reduced) else { continue };
                if step.scale > 0 { continue }
                // A whole-number shift that is not tens: no pattern here.
                if step.digits % 10 != 0 {
                    broken = true;
                    break;
                }
                if !step.is_zero() && fraction(a).is_some() { shifted.push((*from, *to, a, step)) }
            }
            if broken || (shifted.len() as f64) < 5f64.max(0.7 * paired as f64) { continue }
            // One shared decimal is a grid; one shift throughout is the fixed-relation test's.
            if shifted.iter().filter_map(|(_, _, a, _)| fraction(*a)).collect::<HashSet<_>>().len() < 3 || shifted.iter().map(|(_, _, _, step)| (step.digits, step.scale)).collect::<HashSet<_>>().len() < 2 { continue }
            let (examples, lead) = if left.row.is_none() {
                (shifted.iter().take(3).map(|(from, to, _, _)| format!("第 {} 行 {} 与 {}", from.1 + 1, text(from.0, from.1), text(to.0, to.1))).collect::<Vec<_>>().join("、"), format!("{} 行两组", shifted.len()))
            } else {
                (shifted.iter().take(3).map(|(from, to, _, _)| format!("{} 列 {} 与 {}", columns[names[from.0]].name, text(from.0, from.1), text(to.0, to.1))).collect::<Vec<_>>().join("、"), format!("「{}」与「{}」两行有 {} 列", left.name, right.name, shifted.len()))
            };
            findings.push(copy(80.0, format!("{} ↔ {}", left.name, right.name), format!("{lead}小数部分完全相同、整数部分相差 10 的整数倍（{examples}）。一两位小数单个相同很常见，{paired} 个格子里 {} 个都只差整十而小数不变，像是复制后改了十位数。", shifted.len()), shifted.iter().flat_map(|(from, to, _, _)| [(names[from.0], from.1), (names[to.0], to.1)]).collect()));
        }
    }
    findings
}

// ---- columns against columns

/// Two columns in an exact fixed ratio over a stretch of rows but not the whole column. (A whole-column ratio is
/// usually a unit conversion; the fixed-relation test covers it.)
fn partial_ratios(columns: &[Column], names: &[usize], min_run: usize) -> Vec<Finding> {
    let values: Vec<Vec<Option<f64>>> = names.iter().map(|at| columns[*at].cells.iter().map(|cell| precise(cell)).collect()).collect();
    // A pair's ratios row by row, NaN where a row lacks a value: a pair's rows are walked only where these say a
    // run can be there, which for unrelated columns they never do.
    let quotients = |p: usize, q: usize| -> Vec<f64> { values[p].iter().zip(&values[q]).map(|pair| if let (Some(left), Some(right)) = pair { right / left } else { f64::NAN }).collect() };
    // A column that is another column times a constant everywhere is a unit conversion: an alias. Without
    // dropping it, every partial ratio on its twin would be reported twice.
    let mut aliases: HashSet<usize> = HashSet::new();
    for p in 0..names.len() {
        for q in p + 1..names.len() {
            if aliases.contains(&q) { continue }
            let ratios: Vec<f64> = quotients(p, q).into_iter().filter(|ratio| !ratio.is_nan()).collect();
            if ratios.len() >= min_run && ratios.iter().all(|ratio| same_ratio(*ratio, ratios[0])) { aliases.insert(q); }
        }
    }
    let kept: Vec<usize> = (0..names.len()).filter(|k| !aliases.contains(k)).collect();
    let mut findings = vec![];
    for (x, p) in kept.iter().enumerate() {
        for q in &kept[x + 1..] {
            let close = quotients(*p, *q);
            // Rows of one run are each within 1e-6 of its first, so neighbours are within 2.5e-6 of each other.
            let steps: Vec<bool> = close.windows(2).map(|pair| (pair[1] - pair[0]).abs() <= 2.5e-6 * pair[0].abs().max(pair[1].abs())).collect();
            // No `min_run` rows in a row share a ratio.
            if !close.iter().any(|ratio| ratio.is_infinite()) && !has_run(&steps, min_run - 1) { continue }
            let (left, right) = (&values[*p], &values[*q]);
            let ratios: Vec<Option<f64>> = left.iter().zip(right).map(|(l, r)| Some((*r)? / (*l)?).filter(|ratio| *ratio != 0.0)).collect();
            // The stretch with the most points: (points, where it starts, how long it is, its ratio).
            let mut best: (usize, usize, usize, Option<f64>) = (0, 0, 0, None);
            let mut start = 0;
            while start < ratios.len() {
                let mut end = start;
                if let Some(first) = ratios[start] {
                    while end + 1 < ratios.len() && ratios[end + 1].is_some_and(|next| same_ratio(next, first)) { end += 1 }
                }
                // One pair repeated (GO terms with the same counts share every statistic) is one point, not a run.
                let points = if ratios[start].is_some() { (start..=end).filter_map(|k| Some((left[k]?.to_bits(), right[k]?.to_bits()))).collect::<HashSet<_>>().len() } else { 0 };
                if points > best.0 { best = (points, start, end - start + 1, ratios[start]) }
                start = end + 1;
            }
            let (points, start, length, Some(ratio)) = best else { continue };
            let filled = ratios.iter().flatten().count();
            // Powers of ten are units, from either side: log10 of a float ratio of 10 can come out as 0.9999999999999999.
            let fraction = ratio.abs().log10().rem_euclid(1.0);
            if points >= min_run && length < filled && (ratio - 1.0).abs() > 1e-6 && fraction.min(1.0 - fraction) > 1e-6 {
                let (a, b) = (names[*p], names[*q]);
                findings.push(copy(80.0, format!("{} ↔ {}", columns[a].name, columns[b].name), format!("第 {}–{} 行 {} = {} × {}，其余行不成立。独立测量的两组不会在一段连续行里保持精确比例，像是按系数填充了这几行。", start + 1, start + length, columns[b].name, columns[a].name, general(ratio, 6)), (start..start + length).flat_map(|k| [(a, k), (b, k)]).collect()));
            }
        }
    }
    findings
}

/// Two columns a fixed difference apart over a stretch of rows but not the whole column (B = A − 0.3 for rows
/// 1–40, then apart): one filled from the other. Printed values subtract exactly, so equal differences come by
/// chance where the differences barely vary; a run counts once chance, judged from the differences outside it, is
/// under 1e-4 over every pair and start tried (after paperconan's partial_constant_offset, MIT).
///
/// Sorted data can keep long exact offsets too: the correction for a grid and for ties stands, and a match
/// between sorted columns is said to be one of ranks, not left out.
fn partial_offsets(columns: &[Column], names: &[usize], min_run: usize) -> Vec<Finding> {
    let exact: Vec<Vec<Option<Dec>>> = names.iter().map(|at| columns[*at].cells.iter().map(|cell| Dec::read(cell)).collect()).collect();
    // The exact differences are walked only where the same differences as floats can be equal: two exact
    // differences that are equal come out as floats within a few parts in 1e16 of the columns' largest value, and
    // this allows a thousand times that. Unrelated columns never pass.
    let floats: Vec<Vec<f64>> = names.iter().zip(&exact).map(|(at, values)| columns[*at].cells.iter().zip(values).map(|(cell, value)| value.and_then(|_| number(cell)).unwrap_or(f64::NAN)).collect()).collect();
    let largest: Vec<f64> = floats.iter().map(|values| values.iter().filter(|value| !value.is_nan()).fold(0.0, |most: f64, value| most.max(value.abs()))).collect();
    let gaps = |p: usize, q: usize| -> (Vec<f64>, f64) { (floats[p].iter().zip(&floats[q]).map(|(left, right)| right - left).collect(), 1e-12 * largest[p].max(largest[q])) };
    // A whole-column offset is the fixed-relation test's; without dropping the twin every run is reported twice.
    let mut aliases: HashSet<usize> = HashSet::new();
    for p in 0..names.len() {
        for q in p + 1..names.len() {
            let (close, slack) = gaps(p, q);
            let close: Vec<f64> = close.into_iter().filter(|gap| !gap.is_nan()).collect();
            if aliases.contains(&q) || close.len() < min_run || close.iter().copied().fold(f64::NEG_INFINITY, f64::max) - close.iter().copied().fold(f64::INFINITY, f64::min) > slack { continue }
            let diffs: Vec<Dec> = exact[p].iter().zip(&exact[q]).filter_map(|(left, right)| apart((*left)?, (*right)?)).map(Dec::reduced).collect();
            if diffs.len() >= min_run && diffs.iter().all(|diff| *diff == diffs[0]) { aliases.insert(q); }
        }
    }
    let kept: Vec<usize> = (0..names.len()).filter(|k| !aliases.contains(k)).collect();
    let tried = kept.len() * kept.len().saturating_sub(1) / 2;
    let own_grain = |k: usize| grain(&columns[names[k]].cells.iter().filter(|cell| number(cell).is_some()).cloned().collect::<Vec<_>>())(0.0);
    let mut findings = vec![];
    for (x, p) in kept.iter().enumerate() {
        for q in &kept[x + 1..] {
            let (close, slack) = gaps(*p, *q);
            // No `min_run` rows in a row share a difference.
            if !has_run(&close.windows(2).map(|pair| (pair[1] - pair[0]).abs() <= slack).collect::<Vec<_>>(), min_run - 1) { continue }
            let diffs: Vec<Option<Dec>> = exact[*p].iter().zip(&exact[*q]).map(|(left, right)| apart((*left)?, (*right)?)).collect();
            let (mut points, mut length, mut start, mut k) = (0, 0, 0, 0);
            while k < diffs.len() {
                let mut end = k;
                if let Some(first) = diffs[k] {
                    while end + 1 < diffs.len() && diffs[end + 1].is_some_and(|next| next.reduced() == first.reduced()) { end += 1 }
                }
                // One pair repeated is one point, not a run (see `partial_ratios`).
                let distinct = if diffs[k].is_some() { (k..=end).filter_map(|i| Some((as_set(exact[*p][i]?), as_set(exact[*q][i]?)))).collect::<HashSet<_>>().len() } else { 0 };
                if distinct > points { (points, length, start) = (distinct, end - k + 1, k) }
                k = end + 1;
            }
            // A zero difference is identical cells, reported as such.
            let Some(offset) = diffs.get(start).copied().flatten().filter(|offset| points >= min_run && !offset.is_zero()) else { continue };
            let outside: Vec<f64> = diffs.iter().enumerate().filter(|(i, _)| !(start..start + length).contains(i)).filter_map(|(_, diff)| diff.map(float)).collect();
            if outside.len() < 3 { continue }
            let spread = percentile(&outside, 0.9) - percentile(&outside, 0.1);
            let chance = if spread > 0.0 { (own_grain(*p).min(own_grain(*q)) / spread).min(1.0) } else { 1.0 };
            // Values on a coarser grid than they print (steps of 0.99) tie more often: take what ties outside.
            let mut met: HashMap<u64, usize> = HashMap::new();
            for diff in &outside { *met.entry((diff + 0.0).to_bits()).or_default() += 1 }
            let ties = met.values().map(|n| n * (n - 1)).sum::<usize>() as f64 / (outside.len() * (outside.len() - 1)) as f64;
            let chance = chance.max(ties);
            if tried as f64 * diffs.len() as f64 * chance.powi(points as i32 - 1) >= 1e-4 { continue }
            let (a, b) = (names[*p], names[*q]);
            let ranked = sorted(&columns[a].cells) || sorted(&columns[b].cells);
            let read = if ranked { "列中存在排序，同一差值的按秩对应不等于样本配对；需核对量化、排序和原始测量记录。" } else { "这些位置连续保持同一差值，需核对是否存在派生关系、共用样本或按差值填充。" };
            findings.push(copy(if ranked { 60.0 } else { 80.0 }, format!("{} ↔ {}", columns[a].name, columns[b].name), format!("第 {}–{} 行 {} = {} {} {}，其余行不成立。{read}", start + 1, start + length, columns[b].name, columns[a].name, if offset.digits > 0 { '+' } else { '−' }, magnitude(offset)), (start..start + length).flat_map(|k| [(a, k), (b, k)]).collect()));
        }
    }
    findings
}

// ---- a column alone, and values wherever they stand

/// A cell as an instrument's count: a whole number of a thousand or more.
fn count(text: &str) -> Option<i128> {
    number(text).filter(|value| value.abs() >= 1000.0 && (value - value.round()).abs() < 1e-6).map(|value| value.round() as i128)
}

/// Instrument counts whose last digit is random, except for a stretch that is all 0 (or all 0 or 5): two rounding
/// habits or two sources inside one group.
fn granularity_breaks(columns: &[Column]) -> Vec<Finding> {
    let mut findings = vec![];
    for (at, column) in columns.iter().enumerate() {
        let counts: Vec<(usize, i128)> = column.cells.iter().enumerate().filter_map(|(i, cell)| Some((i, count(cell)?))).collect();
        if counts.len() < 12 { continue }
        // The chance of such a run: 0.1^6, 0.2^8.
        for (step, needed) in [(10, 6), (5, 8)] {
            let flags: Vec<bool> = counts.iter().map(|(_, n)| n % step == 0).collect();
            let (mut best_len, mut best_start, mut run) = (0, 0, 0);
            for (k, flag) in flags.iter().enumerate() {
                run = if *flag { run + 1 } else { 0 };
                if run > best_len { (best_len, best_start) = (run, k + 1 - run) }
            }
            let outside: Vec<bool> = flags[..best_start].iter().chain(&flags[best_start + best_len..]).copied().collect();
            if best_len >= needed && outside.len() >= 4 && outside.iter().filter(|flag| **flag).count() as f64 <= 0.35 * outside.len() as f64 {
                let (first, last) = (counts[best_start].0 + 1, counts[best_start + best_len - 1].0 + 1);
                let digit = if step == 10 { "0" } else { "0 或 5" };
                findings.push(Finding::of("rounding", 65.0, column.name.clone(), format!("第 {first}–{last} 行（{best_len} 个值）末位全是 {digit}，其余 {} 个值没有这个规律。仪器读数的末位是随机的；同一组里一段取整、一段不取整，说明混着两种来源或处理方式，可能是不同批次拼接，也可能是改过的数值。", outside.len()), counts[best_start..best_start + best_len].iter().map(|(i, _)| (at, *i)).collect(), vec![]));
                break;
            }
        }
    }
    findings
}

/// For each column, in the table's order: the share of its large whole readings that are multiples of 5 and how
/// many such readings it has, or None for a column with fewer than ten.
pub fn granularity(columns: &[Column]) -> Vec<Option<(f64, usize)>> {
    columns.iter().map(|column| {
        let counts: Vec<i128> = column.cells.iter().filter_map(|cell| count(cell)).collect();
        (counts.len() >= 10).then(|| (counts.iter().filter(|n| *n % 5 == 0).count() as f64 / counts.len() as f64, counts.len()))
    }).collect()
}

/// How many values (up to `k`) sit nearest to `value` on either side, and how far away the last of them is.
fn nearest(ordered: &[f64], value: f64, k: usize) -> (usize, f64) {
    let (mut left, mut right) = (ordered.partition_point(|other| *other < value), ordered.partition_point(|other| *other <= value));
    let (mut found, mut gap) = (0, 0.0);
    // `left` is one past the next value below.
    while found < k && (left > 0 || right < ordered.len()) {
        if right >= ordered.len() || (left > 0 && value - ordered[left - 1] <= ordered[right] - value) {
            gap = value - ordered[left - 1];
            left -= 1;
        } else {
            gap = ordered[right] - value;
            right += 1;
        }
        found += 1;
    }
    (found, gap)
}

/// One cell `scattered_repeats` reads: where it stands, its words, its number, and how far apart two values can
/// really be there.
struct Reading<'a> {
    at: (usize, usize),
    text: &'a str,
    value: f64,
    step: f64,
}

/// Several different precise values each appearing twice or more, scattered over rows and columns (a panel
/// shuffled and pasted again): no row, column or pair of them repeats, so the aligned checks miss it. Judged
/// against chance: independent values meet on their printed grid as often as their ten nearest neighbours are
/// dense there, so columns on different scales are judged apart (after paperconan's block_value_duplication, MIT).
/// `skip` are the cells findings already name.
fn scattered_repeats(columns: &[Column], skip: &HashSet<(usize, usize)>) -> Vec<Finding> {
    // A column copied whole is the paired-column check's: only the first of the two is read.
    let mut kept: Vec<(usize, Vec<String>)> = vec![];
    let mut seen: HashSet<&[String]> = HashSet::new();
    for (at, column) in columns.iter().enumerate() {
        let filled = column.filled();
        if design(&column.name) || is_index(&filled) || lattice_step(&filled).is_some() || !seen.insert(column.cells.as_slice()) { continue }
        kept.push((at, filled));
    }
    // qPCR columns of three replicates are too short to show their log2 ladder; the table, one control, is not.
    let pooled = grain(&kept.iter().flat_map(|(_, filled)| filled.iter().cloned()).collect::<Vec<_>>());
    let mut cells: Vec<Reading> = vec![];
    for (at, filled) in &kept {
        let own = grain(filled);
        for (i, text) in columns[*at].cells.iter().enumerate() {
            let text = text.trim();
            let Some(value) = number(text) else { continue };
            // Two real decimals at least: whole numbers and 12.5 repeat by chance.
            if !skip.contains(&(*at, i)) && !text.to_lowercase().contains('e') && !small_ratio(text) && places(text.trim_end_matches('0')) >= 2 {
                cells.push(Reading { at: (*at, i), text, value, step: own(value).max(pooled(value)) });
            }
        }
    }
    let key = |value: f64| (value + 0.0).to_bits();
    let mut counts: HashMap<u64, usize> = HashMap::new();
    for cell in &cells { *counts.entry(key(cell.value)).or_default() += 1 }
    // A floor or fill value is a pile, not a scatter.
    if let Some(pile) = cells.iter().map(|cell| key(cell.value)).rev().max_by_key(|value| counts[value]).filter(|pile| counts[pile] as f64 > 0.25 * cells.len() as f64) {
        cells.retain(|cell| key(cell.value) != pile);
        counts.remove(&pile);
    }
    // Where each value stands, the values in the order they are first met.
    let mut order: Vec<u64> = vec![];
    let mut stands: HashMap<u64, Vec<(usize, usize)>> = HashMap::new();
    for cell in &cells {
        let at = stands.entry(key(cell.value)).or_default();
        if at.is_empty() { order.push(key(cell.value)) }
        at.push(cell.at);
    }
    let text = |column: usize, row: Option<usize>| row.and_then(|row| columns[column].cells.get(row)).map_or("", |cell| cell.as_str());
    // The same value in rows that hold the same input elsewhere (avg.exp 0, pct.exp 0 → one scaled value).
    let explained = |at: &[(usize, usize)]| {
        let rows: HashSet<usize> = at.iter().map(|(_, row)| *row).collect();
        let Some(first) = rows.iter().min().copied().filter(|_| rows.len() >= 2) else { return false };
        (0..columns.len()).filter(|column| !at.iter().any(|(own, _)| own == column)).any(|column| rows.iter().all(|row| text(column, Some(*row)) == text(column, Some(first))) && number(text(column, Some(first))).is_some())
    };
    // Repeated with its neighbour below or above: a block repeated down a column, the sequence check's.
    let in_block = |at: &[(usize, usize)]| {
        at.iter().any(|a| at.iter().any(|b| a != b && a.0 == b.0 && [a.1.checked_sub(1).zip(b.1.checked_sub(1)), Some((a.1 + 1, b.1 + 1))].into_iter().flatten().any(|(beside, other)| !text(a.0, Some(beside)).is_empty() && text(a.0, Some(beside)) == text(b.0, Some(other)))))
    };
    let repeated: Vec<u64> = order.iter().copied().filter(|value| stands[value].len() >= 2 && !explained(&stands[value]) && !in_block(&stands[value])).collect();
    let pairs: usize = repeated.iter().map(|value| counts[value] * (counts[value] - 1) / 2).sum();
    if cells.len() < 12 || repeated.len() < 2 || pairs < 2 { return vec![] }
    let mut ordered: Vec<f64> = cells.iter().map(|cell| cell.value).collect();
    ordered.sort_by(f64::total_cmp);
    let (mut expected, mut room) = (0.0, vec![]);
    for cell in &cells {
        let (found, gap) = nearest(&ordered, cell.value, 10);
        // Half of: neighbours per grid point here, for each cell.
        expected += found as f64 * cell.step / (4.0 * gap);
        room.push(2.0 * gap / cell.step / found as f64);
    }
    // Values crowd their grid: exact repeats come anyway, copied or not.
    room.sort_by(f64::total_cmp);
    if 0.5 * (room[(room.len() - 1) / 2] + room[room.len() / 2]) < 20.0 { return vec![] }
    let p = at_least(pairs, expected);
    if p >= 1e-4 { return vec![] }
    let named: HashSet<u64> = repeated.iter().copied().collect();
    let hits: Vec<(usize, usize)> = cells.iter().filter(|cell| named.contains(&key(cell.value))).map(|cell| cell.at).collect();
    // A value as its last cell writes it.
    let written: HashMap<u64, &str> = cells.iter().map(|cell| (key(cell.value), cell.text)).collect();
    // The most repeated first; of those repeated as often, the first met.
    let mut shown = repeated.clone();
    shown.sort_by_key(|value| std::cmp::Reverse(counts[value]));
    let examples = shown.iter().take(4).map(|value| format!("{}（{} 次）", written[value], counts[value])).collect::<Vec<_>>().join("、");
    vec![copy(if hits.len() as f64 >= 0.2 * cells.len() as f64 { 80.0 } else { 70.0 }, "散布的重复值".to_string(), format!("{} 个不同的高精度数值各出现 2 次以上，例如 {examples}，共 {pairs} 对完全相同，散在不同的行和列。按这些数的疏密，独立测量偶然相同的期望约 {} 对（p = {}），像是同一批数值打乱后重复使用。技术重复、共用对照会合理地重复，要看这些格子是否声称是独立样本。", repeated.len(), general(expected, 2), scientific(p, 1)), hits)]
}

// ---- tails

/// What a copy with its front edited keeps: the decimal places and the last `digits` digits of the number.
/// Zeros at the end are padding (100.00, 2500.0, 12.345000), not noise: the tail is read before them, and a
/// value with fewer digits than that has no tail to share.
pub fn tail_key(text: &str, digits: usize) -> Option<Tail> {
    if text.is_empty() { return None }
    let whole = text.trim_start_matches('-').replace('.', "");
    let core = whole.trim_end_matches('0');
    let length = core.chars().count();
    if length < digits { return None }
    Some((places(text), whole.chars().count() - length, core.chars().skip(length - digits).collect()))
}

/// Whether this many rows of two columns sharing a tail is more than chance gives. Independent readings share
/// `TAIL` digits once in 10^TAIL rows, or as often as the two columns' tails meet across different rows when
/// that is more (values on a hidden grid meet all the time). Two such rows are a lead in a table of twenty rows
/// and nothing in one of twenty thousand; the count is held to `BY_CHANCE` over every pair of columns tried.
fn tails_beat_chance(found: usize, left: &[Option<Tail>], right: &[Option<Tail>], tried: usize) -> bool {
    let rows: Vec<(&Tail, &Tail)> = left.iter().zip(right).filter_map(|(x, y)| Some((x.as_ref()?, y.as_ref()?))).collect();
    if rows.len() < 2 { return false }
    let (mut ours, mut theirs): (HashMap<&Tail, usize>, HashMap<&Tail, usize>) = Default::default();
    for (x, y) in &rows {
        *ours.entry(x).or_default() += 1;
        *theirs.entry(y).or_default() += 1;
    }
    let met = ours.iter().map(|(key, n)| n * theirs.get(key).copied().unwrap_or(0)).sum::<usize>() - rows.iter().filter(|(x, y)| x == y).count();
    let rate = 10f64.powi(-(TAIL as i32)).max(met as f64 / (rows.len() * (rows.len() - 1)) as f64);
    at_least(found, rows.len() as f64 * rate) * (tried.max(1) as f64) < BY_CHANCE
}

/// How often two tails from different rows of the table meet (never under 10^-TAIL), and how many rows hold three
/// tails or more: what the tails shared inside one row are held against.
fn row_tail_rate(rows: &[Vec<&Tail>]) -> (f64, usize) {
    let mut everywhere: HashMap<&Tail, usize> = HashMap::new();
    let (mut inside, mut cells) = (0, 0);
    for row in rows {
        let mut here: HashMap<&Tail, usize> = HashMap::new();
        for tail in row {
            *here.entry(tail).or_default() += 1;
            *everywhere.entry(tail).or_default() += 1;
        }
        inside += here.values().map(|n| n * (n - 1)).sum::<usize>();
        cells += row.len() * row.len().saturating_sub(1);
    }
    let total: usize = everywhere.values().sum();
    // Ordered pairs of cells in different rows.
    let apart = total * total.saturating_sub(1) - cells;
    let met = everywhere.values().map(|n| n * (n - 1)).sum::<usize>() - inside;
    (10f64.powi(-(TAIL as i32)).max(if apart > 0 { met as f64 / apart as f64 } else { 0.0 }), rows.iter().filter(|row| row.len() >= 3).count())
}

/// How many digits two values written with the same places share at their end.
pub fn shared_tail(a: &str, b: &str) -> usize {
    if places(a) != places(b) { return 0 }
    let digits = |text: &str| text.trim_start_matches('-').replace('.', "");
    digits(a).chars().rev().zip(digits(b).chars().rev()).take_while(|(x, y)| x == y).count()
}

// ---- runs and ratios

/// The longest stretch of indexes that follow one another, the first of them when two are as long.
pub fn longest_run(indices: &[usize]) -> Vec<usize> {
    let (mut best, mut current): (Vec<usize>, Vec<usize>) = (vec![], vec![]);
    for index in indices {
        if current.last().is_none_or(|last| last + 1 != *index) { current.clear() }
        current.push(*index);
        if current.len() > best.len() { best = current.clone() }
    }
    best
}

/// The longest stretch of consecutive values with the same successive ratio (to 1e-4), of `min_steps` steps or
/// more: the ratio, how many values, where the stretch starts. A missing value or a zero ends a stretch.
pub fn ratio_run(values: &[Option<f64>], min_steps: usize) -> Option<(f64, usize, usize)> {
    let live = |at: usize| values.get(at).copied().flatten().filter(|value| *value != 0.0);
    let mut best: Option<(f64, usize, usize)> = None;
    let mut start = 0;
    while start + 1 < values.len() {
        let (mut first, mut steps, mut end): (Option<f64>, usize, usize) = (None, 0, start);
        while let (Some(from), Some(to)) = (live(end), live(end + 1)) {
            let ratio = to / from;
            if first.is_some_and(|first| (ratio - first).abs() > 1e-4 * first.abs()) { break }
            if first.is_none() { first = Some(ratio) }
            steps += 1;
            end += 1;
        }
        if let Some(first) = first && steps >= min_steps && (first - 1.0).abs() > 1e-6 && best.is_none_or(|best| steps + 1 > best.1) { best = Some((first, steps + 1, start)) }
        start = end.max(start + 1);
    }
    best
}

/// Whether two ratios are one, to a part in a million.
pub fn same_ratio(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6 * a.abs().max(b.abs())
}

/// Whether `length` flags in a row are set.
fn has_run(flags: &[bool], length: usize) -> bool {
    let mut run = 0;
    length == 0 || flags.iter().any(|flag| {
        run = if *flag { run + 1 } else { 0 };
        run >= length
    })
}

// ---- numbers, exactly and as they are written

/// How many different numbers there are, 0 and −0 being one.
fn different(values: impl Iterator<Item = f64>) -> usize {
    values.map(|value| (value + 0.0).to_bits()).collect::<HashSet<_>>().len()
}

/// The number of ways to take `k` of `n`.
fn choose(n: usize, k: usize) -> f64 {
    if k > n { return 0.0 }
    (0..k).fold(1.0, |ways, i| ways * (n - i) as f64 / (i + 1) as f64)
}

/// The value that `share` (0 to 1) of the numbers lie under, between two of them where it falls between (numpy's
/// `percentile`, to the last bit).
fn percentile(values: &[f64], share: f64) -> f64 {
    let mut ordered = values.to_vec();
    ordered.sort_by(f64::total_cmp);
    let Some(last) = ordered.len().checked_sub(1) else { return f64::NAN };
    let at = last as f64 * share;
    let (low, part) = (at.floor() as usize, at - at.floor());
    let (a, b) = (ordered[low], ordered[(low + 1).min(last)]);
    if part >= 0.5 { b - (b - a) * (1.0 - part) } else { a + (b - a) * part }
}

/// The chance of `k` events or more where `mean` are expected (Poisson), with its digits kept far out in the
/// tail: `cells::poisson_at_least` is one minus the rest, which is nothing left once the chance is under 1e-16,
/// and a finding prints it.
fn at_least(k: usize, mean: f64) -> f64 {
    if k == 0 { return 1.0 }
    if mean.is_nan() || mean <= 0.0 { return 0.0 }
    let a = k as f64;
    if mean >= a + 1.0 { return poisson_at_least(k as i64, mean) }
    // The series of the incomplete gamma function's lower part, which is the chance itself.
    let (mut term, mut sum, mut n) = (1.0 / a, 1.0 / a, a);
    for _ in 0..1000 {
        n += 1.0;
        term *= mean / n;
        sum += term;
        if term < sum * 1e-16 { break }
    }
    (sum * (-mean + a * mean.ln() - ln_gamma(a)).exp()).clamp(0.0, 1.0)
}

/// `to` less `from`, with the places of the longer kept: 12.3456 − 12.6456 is −0.3000, as a person subtracting
/// the printed values writes it (`Dec::minus` drops the zeros).
fn apart(from: Dec, to: Dec) -> Option<Dec> {
    let scale = from.scale.max(to.scale);
    let lift = |dec: Dec| 10i128.checked_pow(scale - dec.scale).and_then(|by| dec.digits.checked_mul(by));
    Some(Dec { digits: lift(to)?.checked_sub(lift(from)?)?, scale })
}

/// The part of a printed value after its point, exactly; None for a whole number.
fn fraction(dec: Dec) -> Option<Exact> {
    let dec = dec.reduced();
    (dec.scale > 0).then(|| (dec.digits.abs() % 10i128.pow(dec.scale), dec.scale))
}

fn as_set(dec: Dec) -> Exact {
    let dec = dec.reduced();
    (dec.digits, dec.scale)
}

/// An exact number as the float nearest to it.
fn float(dec: Dec) -> f64 {
    format!("{}e-{}", dec.digits, dec.scale).parse().unwrap_or(f64::NAN)
}

/// An exact number without its sign, as Python's `Decimal` writes it: every place it has, zeros included
/// (0.3000), and a power of ten once it starts seven places or more after the point (3.0E-8).
fn magnitude(dec: Dec) -> String {
    let digits = dec.digits.unsigned_abs().to_string();
    let left = digits.len() as i64 - dec.scale as i64;
    if left <= -6 {
        format!("{}{}{}E{:+}", &digits[..1], if digits.len() > 1 { "." } else { "" }, &digits[1..], left - 1)
    } else if left <= 0 {
        format!("0.{}{digits}", "0".repeat(-left as usize))
    } else if dec.scale == 0 {
        digits
    } else {
        format!("{}.{}", &digits[..left as usize], &digits[left as usize..])
    }
}

/// A number as Python's `%.{digits}g` writes it: that many significant digits, the zeros at the end dropped, a
/// power of ten where the plain form would run long (`0.85`, `1.235`, `1.2e-05`).
pub fn general(value: f64, digits: usize) -> String {
    if !value.is_finite() { return if value.is_nan() { "nan" } else if value > 0.0 { "inf" } else { "-inf" }.to_string() }
    let digits = digits.max(1);
    let written = format!("{:.*e}", digits - 1, value);
    let (mantissa, power) = written.split_once('e').unwrap_or((&written, "0"));
    let power: i32 = power.parse().unwrap_or(0);
    let trimmed = |text: &str| if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.').to_string() } else { text.to_string() };
    if power < -4 || power >= digits as i32 { return format!("{}e{}{:02}", trimmed(mantissa), if power < 0 { '-' } else { '+' }, power.abs()) }
    trimmed(&format!("{:.*}", (digits as i32 - 1 - power) as usize, value))
}

/// A number as Python's `%.{decimals}e` writes it: the power of ten with its sign and two digits (`5.7e-69`,
/// `1.0e+02`).
pub fn scientific(value: f64, decimals: usize) -> String {
    let written = format!("{:.*e}", decimals, value);
    let Some((mantissa, power)) = written.split_once('e') else { return written };
    let power: i32 = power.parse().unwrap_or(0);
    format!("{mantissa}e{}{:02}", if power < 0 { '-' } else { '+' }, power.abs())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(columns: &[(&str, &[&str])]) -> Vec<Column> {
        columns.iter().map(|(name, cells)| Column::new(name, cells)).collect()
    }

    fn column(name: &str, cells: Vec<String>) -> Column {
        Column { name: name.to_string(), cells }
    }

    fn found(columns: &[Column]) -> Vec<Finding> {
        copied_values_test(columns, &Place::default(), &[]).findings
    }

    fn details(findings: &[Finding]) -> String {
        findings.iter().map(|finding| format!("{} {}", finding.target, finding.detail)).collect::<Vec<_>>().join(" ")
    }

    /// Numbers that look drawn, the same on every run.
    struct Draws(u64);

    impl Draws {
        fn unit(&mut self) -> f64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 11) as f64 / 9007199254740992.0
        }

        fn below(&mut self, n: usize) -> usize {
            (self.unit() * n as f64) as usize
        }

        fn normal(&mut self, mean: f64, sd: f64) -> f64 {
            let (u, v) = (self.unit().max(1e-300), self.unit());
            mean + sd * (-2.0 * u.ln()).sqrt() * (2.0 * std::f64::consts::PI * v).cos()
        }
    }

    #[test]
    fn one_pair_repeated_is_not_a_run_of_rows() {
        // GO terms with the same counts share zScore and pvalue: six rows of one pair, not six points on a line.
        let terms = table(&[
            ("zScore", &["2.25694750143", "2.71043151979", "4.40382339562", "3.74648610819", "2.28238592672", "3.29938082071", "4.06516499647", "4.06516499647", "4.06516499647", "4.06516499647", "4.06516499647", "4.06516499647", "3.43715389442", "2.47921674391", "4.20373145423", "2.34101605976", "3.17368457149", "3.55022054786"]),
            ("pvalue", &["0.0043632174021", "0.0059093058572", "0.0074045940942", "0.0095670458229", "0.0029135915211", "0.0065206173501", "0.0012134121064", "0.0012134121064", "0.0012134121064", "0.0012134121064", "0.0012134121064", "0.0012134121064", "0.0069925383670", "0.0029979354152", "0.0001147518267", "0.0097372567202", "0.0030541721079", "0.0032084614201"]),
        ]);
        assert!(!details(&found(&terms)).contains("其余行不成立"));
    }

    #[test]
    fn copied_values_are_judged_by_structure() {
        let groups = table(&[
            ("WT", &["253590.8061", "634883.7939", "100128.7228", "104478.6289", "95023.07657", "282746.2828", "204230.0202", "282746.2828", "204230.0202"]),
            // Rows 1–5 copied from WT.
            ("mutA", &["253590.8061", "634883.7939", "100128.7228", "104478.6289", "95023.07657", "311111.1234", "322222.4321", "279918.82", "202187.72"]),
            ("mutB", &["285694.5974", "545549.7737", "855015.301", "117215.5512", "412345.9981", "388881.1111", "377772.0101", "277119.6318", "200165.8428"]),
            ("mutC", &["205694.5974", "345549.7737", "655015.301", "123456.7891", "498765.4321", "344445.1818", "366667.2929", "274348.4355", "198164.1844"]),
            ("mutD", &["1.5", "2.5", "3.5", "4.5", "5.5", "6.5", "7.5", "271604.9511", "196182.5425"]),
        ]);
        let findings = found(&groups);
        assert_eq!(findings.iter().map(|finding| (finding.score, finding.target.as_str())).collect::<Vec<_>>(), vec![(85.0, "WT ↔ mutA"), (80.0, "mutB ↔ mutC"), (85.0, "第 8 行"), (85.0, "第 9 行"), (75.0, "WT")]);
        assert!(findings.iter().all(|finding| finding.kind == "copied_values" && finding.whole.is_empty()));
        assert_eq!(findings[0].detail, "第 1–5 行两组数值逐行完全相同（例如 253590.8061）。不同组的独立测量不会逐行相同，像是复制了同一组数据。");
        assert_eq!(findings[0].cells, (0..5).flat_map(|i| [(0, i), (1, i)]).collect::<Vec<_>>());
        assert_eq!(findings[1].detail, "3 行只差前面个别数字、末尾 8 位完全相同（例如 285694.5974 与 205694.5974）。末位是测量噪声，不同样本不会恰好相同，像是复制后改了数字。");
        assert_eq!(findings[1].cells, vec![(2, 0), (3, 0), (2, 1), (3, 1), (2, 2), (3, 2)]);
        // Row 8: 282746.2828 × 0.99^k across the groups.
        assert_eq!(findings[2].detail, "连续 5 个值依次是前一个的 0.99 倍。实测数据不会呈精确等比，像是按公式生成。");
        assert_eq!(findings[2].cells, (0..5).map(|column| (column, 7)).collect::<Vec<_>>());
        // WT repeats a sequence of two values.
        assert_eq!(findings[4].detail, "第 6–7 行与第 8–9 行完全相同（282746.2828、204230.0202）。");
        assert_eq!(findings[4].cells, vec![(0, 5), (0, 6), (0, 7), (0, 8)]);

        assert!(found(&table(&[("sorted", &["18.5", "17.6", "11.615", "11.615", "11.615", "11.615", "9.1"])])).is_empty());
        let dilution: Vec<Column> = (0..6).map(|k| column(&format!("c{k}"), vec![format!("{:.4}", 1000.123 * 0.5f64.powi(k)), format!("{:.4}", 1765.432 * 0.5f64.powi(k))])).collect();
        let checked = copied_values_test(&dilution, &Place::default(), &[]);
        assert!(checked.findings.is_empty());
        assert_eq!(checked.notes[0], "第 1 行连续 6 个值依次是前一个的 0.5 倍，像稀释梯度或标准曲线。");
    }

    #[test]
    fn adc_steps_and_long_tables_stay_quiet() {
        // Raw 16-bit instrument output (Nature 10.1038/s41586-026-10361-6, 5000 rows × 100 columns per sheet):
        // values on k × 3.0517578 meet by chance, and pairing every two rows or cells never ended.
        let mut draws = Draws(7);
        let rows = 3 * ROW_PAIRS;
        let wells: Vec<Column> = (0..20).map(|c| column(&format!("well {c}"), (0..rows).map(|_| general((draws.below(45) as f64 - 5.0) * 100.0 / 32768.0, 6)).collect())).collect();
        let checked = copied_values_test(&wells, &Place::default(), &[]);
        assert!(!checked.findings.iter().any(|finding| finding.kind == "copied_values"), "{:?}", checked.findings.first());
        assert!(checked.notes.iter().any(|note| note.contains(&format!("超过 {ROW_PAIRS} 行"))));
    }

    #[test]
    fn structured_numbers_are_not_flagged() {
        // CFU = count × 2500 / 3, and two plants whose scores plateau the same way.
        let thirds: Vec<String> = (60..84).map(|k| if k % 3 == 0 { (k * 2500 / 3).to_string() } else { format!("{:.1}", k as f64 * 2500.0 / 3.0) }).collect();
        assert_eq!(lattice_step(&thirds), Some(3));
        let scores = ["0", "0", "0.5", "1", "1.5", "2.5", "3", "3.5", "4", "4", "4", "4", "4", "4", "4"];
        let mut plants = table(&[
            ("dpi", &["6", "6", "6", "6", "7", "7", "7", "7", "14", "14", "14", "14", "21", "21", "21", "21"]),
            ("score_a", &scores),
            ("score_b", &scores),
            ("nodules", &["0", "1", "1", "2", "0", "3", "1", "2", "4", "0", "1", "2", "1", "0", "3", "1"]),
        ]);
        plants.insert(1, column("CFU", thirds));
        assert_eq!(found(&plants), vec![]);
    }

    #[test]
    fn a_unit_conversion_over_part_of_a_column_is_not_a_scaled_copy() {
        // The last six rows of b are a × 10: a unit, not a made-up factor. 64.74 / 6.474 is 9.999999999999998 as a
        // float, whose log10 falls just under 1: the power-of-ten exemption has to hold from that side too.
        let units = table(&[
            ("a", &["4.195", "8.492", "5.449", "2.921", "6.931", "6.395", "6.474", "4.711", "2.775", "6.128", "1.857", "6.538"]),
            ("b", &["6.083", "4.012", "7.388", "2.552", "4.124", "7.383", "64.74", "47.11", "27.75", "61.28", "18.57", "65.38"]),
        ]);
        assert_eq!(partial_ratios(&units, &[0, 1], 4), vec![]);
    }

    #[test]
    fn scaled_row_blocks_and_partial_ratios() {
        // Rows 6–8 generated as rows 1–3 × 0.85.
        let blocks = table(&[
            ("g0", &["236053.9", "203895.0", "292643.7", "378780.8", "371430.8", "200645.815", "173310.750", "248747.145"]),
            ("g1", &["344986.8", "284040.7", "297085.4", "233017.3", "326466.8", "293238.780", "241434.595", "252522.590"]),
            ("g2", &["202556.2", "297474.3", "388361.3", "204096.7", "223347.5", "172172.770", "252853.155", "330107.105"]),
            ("g3", &["370159.0", "345992.9", "221747.2", "263273.5", "231582.5", "314635.150", "294093.965", "188485.120"]),
        ]);
        let findings = found(&blocks);
        assert_eq!(findings.len(), 1);
        assert_eq!((findings[0].score, findings[0].target.as_str()), (85.0, "第 6–8 行"));
        assert_eq!(findings[0].detail, "第 6–8 行 = 第 1–3 行 × 0.85，12 个单元格精确成立。实测数据不会整块按同一比例重复，像是由已有数据乘系数生成。");
        assert_eq!(findings[0].cells, (0..3).flat_map(|k| (0..4).flat_map(move |column| [(column, k), (column, k + 5)])).collect::<Vec<_>>());

        // Rows 7–12 of b filled as a × 1.02, and a unit conversion over the whole column beside them.
        let filled = table(&[
            ("a", &["15.420612", "16.547232", "7.547865", "7.057177", "3.121563", "2.595110", "14.541793", "12.391325", "2.057800", "10.116148", "8.631853", "17.111601"]),
            ("b", &["14.639134", "12.439217", "11.495293", "19.032946", "19.746793", "7.423027", "14.832629", "12.639152", "2.098956", "10.318471", "8.804490", "17.453833"]),
            ("a_mg", &["15420.612", "16547.232", "7547.865", "7057.177", "3121.563", "2595.110", "14541.793", "12391.325", "2057.800", "10116.148", "8631.853", "17111.601"]),
        ]);
        let findings = found(&filled);
        assert_eq!(findings.len(), 1);
        assert_eq!((findings[0].score, findings[0].target.as_str()), (80.0, "a ↔ b"));
        assert_eq!(findings[0].detail, "第 7–12 行 b = a × 1.02，其余行不成立。独立测量的两组不会在一段连续行里保持精确比例，像是按系数填充了这几行。");
        assert_eq!(findings[0].cells, (6..12).flat_map(|k| [(0, k), (1, k)]).collect::<Vec<_>>());
    }

    #[test]
    fn scattered_repeats_ten_shifts_and_partial_offsets() {
        // Ten "replicates" per row that are five values each pasted twice, shuffled: no row, column or pair repeats.
        let panel = table(&[
            ("r0", &["35.722", "49.145", "89.169", "49.300", "55.575"]),
            ("r1", &["82.715", "68.713", "88.308", "28.293", "38.781"]),
            ("r2", &["82.450", "31.106", "34.431", "55.303", "31.196"]),
            ("r3", &["82.450", "97.677", "34.431", "28.293", "55.636"]),
            ("r4", &["14.854", "49.145", "88.308", "82.559", "81.989"]),
            ("r5", &["14.854", "31.106", "71.126", "55.303", "38.781"]),
            ("r6", &["35.722", "68.713", "89.169", "39.245", "31.196"]),
            ("r7", &["82.715", "97.677", "15.779", "49.300", "55.636"]),
            ("r8", &["56.379", "90.791", "71.126", "39.245", "55.575"]),
            ("r9", &["56.379", "90.791", "15.779", "82.559", "81.989"]),
        ]);
        let findings = found(&panel);
        assert_eq!(findings.iter().map(|finding| finding.target.as_str()).collect::<Vec<_>>(), vec!["散布的重复值"]);
        // The examples are the first four values met (49.300 is 49.3, one decimal, and not read); the reference
        // lists four in the order of its own set.
        assert_eq!(findings[0].detail, "24 个不同的高精度数值各出现 2 次以上，例如 35.722（2 次）、49.145（2 次）、89.169（2 次）、55.575（2 次），共 24 对完全相同，散在不同的行和列。按这些数的疏密，独立测量偶然相同的期望约 0.014 对（p = 5.7e-69），像是同一批数值打乱后重复使用。技术重复、共用对照会合理地重复，要看这些格子是否声称是独立样本。");
        assert_eq!((findings[0].score, findings[0].cells.len()), (80.0, 48));
        // qPCR 2^-ΔΔCt from two-decimal Ct values: repeats come from the log2 ladder, not from copying.
        let ddct = table(&[
            ("g0", &["1.04753612710", "1.18673679766", "1.12272142207"]),
            ("g1", &["0.66757415165", "0.57315609286", "0.60583633022"]),
            ("g2", &["0.30714674511", "0.34796159796", "0.34317110781"]),
            ("g3", &["0.19710004351", "0.21718554629", "0.20978740928"]),
            ("g4", &["0.10859277314", "0.12302300275", "0.11801155239"]),
            ("g5", &["0.06872600933", "0.06592639482", "0.07065816045"]),
        ]);
        assert_eq!(found(&ddct), vec![]);

        // 145.4 → 115.4: the decimals kept, the tens changed.
        let wt = ["145.4", "157.3", "153.1", "124.1", "176.9", "112.6", "114.8", "111.5", "179.2", "139.7"];
        let findings = found(&table(&[("WT", &wt), ("KO", &["115.4", "177.3", "143.1", "134.1", "206.9", "92.6", "124.8", "101.5", "179.2", "139.7"])]));
        assert_eq!(findings.len(), 1);
        assert_eq!((findings[0].score, findings[0].target.as_str()), (80.0, "WT ↔ KO"));
        assert_eq!(findings[0].detail, "8 行两组小数部分完全相同、整数部分相差 10 的整数倍（第 1 行 145.4 与 115.4、第 2 行 157.3 与 177.3、第 3 行 153.1 与 143.1）。一两位小数单个相同很常见，10 个格子里 8 个都只差整十而小数不变，像是复制后改了十位数。");
        assert_eq!(findings[0].cells, (0..8).flat_map(|i| [(0, i), (1, i)]).collect::<Vec<_>>());
        let honest = found(&table(&[("WT", &wt), ("KO", &["115.1", "177.3", "143.1", "134.5", "206.9", "92.5", "124.8", "100.8", "179.2", "139.7"])]));
        assert!(!details(&honest).contains("整十"));

        let filled = table(&[
            ("Control", &["25.6184", "41.9174", "25.2190", "38.5303", "34.5007", "47.6400", "49.6671", "38.9471", "42.3538", "16.1146", "38.5156", "43.9050"]),
            ("Lactate", &["26.0490", "32.1300", "29.1795", "48.3409", "22.6911", "26.0834", "49.3671", "38.6471", "42.0538", "15.8146", "38.2156", "43.6050"]),
        ]);
        let findings = found(&filled);
        assert_eq!(findings.len(), 1);
        assert_eq!((findings[0].score, findings[0].target.as_str()), (80.0, "Control ↔ Lactate"));
        assert_eq!(findings[0].detail, "第 7–12 行 Lactate = Control − 0.3000，其余行不成立。这些位置连续保持同一差值，需核对是否存在派生关系、共用样本或按差值填充。");
    }

    #[test]
    fn sideways_tables_row_copies_and_rounding_breaks() {
        // Instrument counts, a group to a row of the file: the first nine of WT Mock rounded to tens, the rest as read.
        let sideways = table(&[
            ("WT Mock", &["2000570", "1991400", "2534390", "4523260", "1120700", "1653670", "2989420", "4604220", "2592920", "5959031", "5420535", "4585337", "1646820", "1369586", "2801510", "1390270", "1722484", "5203907"]),
            ("mut Mock", &["3647040", "5901397", "4645496", "3212894", "3576008", "4083194", "5938071", "5530856", "5452595", "4134625", "5867710", "1343533", "1014748", "3784771", "5115826", "2033935", "3426975", "1307455"]),
            ("WT PGN", &["1909457", "4313617", "3585305", "1087113", "2061051", "2205936", "2043916", "5151447", "5437106", "4828958", "5745155", "4454142", "2582411", "2785111", "4733362", "2616070", "1340717", "4543751"]),
        ]);
        let place = Place { sideways: true, along: "BCDEFGHIJKLMNOPQRS".chars().map(|letter| letter.to_string()).collect(), across: vec!["1".to_string(), "2".to_string(), "3".to_string()] };
        let findings = copied_values_test(&sideways, &place, &[]).findings;
        assert_eq!(findings.iter().map(|finding| (finding.kind.as_str(), finding.target.as_str(), finding.score)).collect::<Vec<_>>(), vec![("rounding", "WT Mock", 65.0)]);
        assert_eq!(findings[0].detail, "第 1–9 行（9 个值）末位全是 0，其余 9 个值没有这个规律。仪器读数的末位是随机的；同一组里一段取整、一段不取整，说明混着两种来源或处理方式，可能是不同批次拼接，也可能是改过的数值。");
        assert_eq!(findings[0].cells, (0..9).map(|i| (0, i)).collect::<Vec<_>>());

        // 200 columns of honest readings: no break by chance.
        let mut draws = Draws(4);
        let noise: usize = (0..200).map(|_| found(&[column("x", (0..20).map(|_| (1_000_000 + draws.below(5_000_000)).to_string()).collect())]).len()).sum();
        assert_eq!(noise, 0);

        // Readings rounded to fives in one table and not in another: the shares the check across tables compares.
        let fives = table(&[
            ("WT Mock", &["3993770", "4726810", "4313765", "2693085", "5123300", "2435080", "1914100", "3250835", "1943965", "4307605", "5166515", "1655110", "5638560", "2332240", "3764075"]),
            ("mut Mock", &["1559405", "3494745", "5416715", "5510885", "2732965", "1631460", "3569705", "1889675", "2386710", "2520785", "3188150", "5295930", "2359650", "4381260", "1969570"]),
            ("few", &["1005", "2010", "3015"]),
        ]);
        let as_read = table(&[
            ("WT Mock", &["2678695", "5737363", "5870426", "1438879", "5226774", "1440977", "4555797", "3908322", "3063408", "1916942", "5646988", "4880398", "2973613", "4213135", "2113765"]),
            ("mut Mock", &["2802983", "3870589", "5842789", "1145039", "5613163", "1171508", "1455112", "2565565", "3057096", "3331847", "3782936", "2165212", "5765672", "4680146", "2478395"]),
        ]);
        assert_eq!(granularity(&fives), vec![Some((1.0, 15)), Some((1.0, 15)), None]);
        assert_eq!(granularity(&as_read), vec![Some((0.2, 15)), Some((2.0 / 15.0, 15))]);
        assert!(found(&fives).is_empty() && found(&as_read).is_empty());

        // 3h R108 copied from 1h R108.
        let grouped = table(&[
            ("column_1", &["1h", "", "3h", ""]),
            ("column_2", &["A17", "R108", "A17", "R108"]),
            ("Mock", &["0.004595", "0.003949", "0.005637", "0.003949"]),
            ("column_4", &["0.004741", "0.003257", "0.005667", "0.003257"]),
            ("column_5", &["0.004780", "0.003540", "0.005398", "0.003540"]),
        ]);
        let findings = found(&grouped);
        assert_eq!(findings.iter().map(|finding| finding.target.as_str()).collect::<Vec<_>>(), vec!["1h R108 ↔ 3h R108"]);
        assert_eq!(findings[0].detail, "「1h R108」与「3h R108」两行有 3 个值完全相同（0.003949、0.003257、0.003540）。不同条件或样本的测量不会整行一致，像是把一行复制到了另一行。");
        assert_eq!(findings[0].cells, vec![(2, 1), (2, 3), (3, 1), (3, 3), (4, 1), (4, 3)]);

        // Sorted columns tie by rank, not by copying: forty values each on steps of 0.99, largest first.
        let ranks: Vec<Column> = [("a", "aaa9999999888776666666665555444433333110"), ("b", "aaa9999888877776666555544443332211111110"), ("c", "aaaa999999988776665555444444443322211100"), ("d", "aaaa998877777666555544444333332222110000")]
            .iter().map(|(name, steps)| column(name, steps.chars().map(|step| format!("{:.2}", 10.0 + 0.99 * step.to_digit(16).unwrap_or(0) as f64)).collect())).collect();
        assert_eq!(ranks[0].cells[0], "19.90");
        assert_eq!(found(&ranks), vec![]);
    }

    #[test]
    fn trailing_zeros_are_not_a_shared_noisy_tail() {
        assert_eq!(found(&table(&[("A", &["100.00", "250.00", "13.57"]), ("B", &["200.00", "350.00", "24.68"]), ("C", &["300.00", "450.00", "35.79"])])), vec![]);
        assert_eq!(found(&table(&[("A", &["1500.0", "2500.0", "1234.5"]), ("B", &["3500.0", "4500.0", "2345.6"])])), vec![]);
        // The digits before the padding are still noise: a six-decimal export of 12.345 and 22.345.
        let findings = found(&table(&[("A", &["12.345000", "47.113000", "30.270000"]), ("B", &["22.345000", "57.113000", "81.956000"])]));
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].detail, "2 行只差前面个别数字、末尾 7 位完全相同（例如 12.345000 与 22.345000）。末位是测量噪声，不同样本不会恰好相同，像是复制后改了数字。");
        assert_eq!(findings[0].cells, vec![(0, 0), (1, 0), (0, 1), (1, 1)]);
    }

    #[test]
    fn shared_tails_have_to_beat_chance_for_the_size_of_the_table() {
        // Independent readings, five thousand rows of ten columns.
        let mut draws = Draws(1);
        let long: Vec<Column> = (0..10).map(|c| column(&format!("m{c}"), (0..5000).map(|_| format!("{:.4}", draws.normal(100.0, 15.0))).collect())).collect();
        let checked = copied_values_test(&long, &Place::default(), &["periodic"]);
        assert!(!checked.findings.iter().any(|finding| finding.detail.contains("末尾")), "{:?}", checked.findings.first());
        assert_eq!(checked.notes.last().map(String::as_str), Some("按设置跳过了周期噪声模板扫描。"));
        // The same two coincidences in a table of twenty rows are a lead: rows 4 and 12 of m1 are m0's, 30 more and 20 less.
        let small = table(&[
            ("m0", &["95.7086", "110.5110", "94.6983", "75.4288", "112.7919", "107.9673", "101.3824", "91.4207", "94.5622", "107.8039", "107.9016", "97.9738", "111.1155", "79.3752", "107.7545", "116.2421", "99.1180", "118.4605", "90.4419", "94.5331"]),
            ("m1", &["69.1685", "72.7251", "103.9808", "105.4288", "114.1902", "87.3213", "113.7026", "94.0315", "87.4330", "94.6565", "111.4516", "77.9738", "86.3963", "77.3737", "111.1324", "115.6637", "109.9659", "102.5016", "90.8738", "98.0919"]),
            ("m2", &["112.1795", "106.5678", "89.1189", "91.6125", "98.9320", "92.7421", "91.8080", "101.5818", "56.1008", "93.7147", "109.7732", "77.4900", "87.0170", "133.0944", "103.0048", "106.5538", "89.1194", "118.6898", "103.3329", "120.1533"]),
            ("m3", &["117.2112", "114.5227", "117.1010", "105.7795", "70.9047", "95.9648", "129.7529", "88.8244", "99.7717", "111.3898", "108.7598", "59.1247", "134.1215", "121.5547", "66.1293", "120.2401", "111.7209", "110.0940", "82.1562", "98.4661"]),
        ]);
        let findings = found(&small);
        assert_eq!(findings.len(), 1);
        assert_eq!((findings[0].target.as_str(), findings[0].score), ("m0 ↔ m1", 80.0));
        assert_eq!(findings[0].detail, "2 行只差前面个别数字、末尾 5 位完全相同（例如 75.4288 与 105.4288）。末位是测量噪声，不同样本不会恰好相同，像是复制后改了数字。");
        assert_eq!(findings[0].cells, vec![(0, 3), (1, 3), (0, 11), (1, 11)]);
        // Along a row: three groups keeping one tail.
        let row = table(&[("a", &["253.5906", "554.7558"]), ("b", &["653.5906", "776.8078"]), ("c", &["353.5906", "695.5794"]), ("d", &["411.2038", "490.8321"]), ("e", &["187.6642", "321.9012"])]);
        let findings = found(&row);
        assert_eq!(findings.len(), 1);
        assert_eq!((findings[0].target.as_str(), findings[0].score), ("第 1 行", 80.0));
        assert_eq!(findings[0].detail, "3 组的值末尾 4 位相同、前面不同（253.5906、353.5906、653.5906）。末位是测量噪声，不同样本不会恰好相同，像是复制后改了前面的数字。");
        assert_eq!(findings[0].cells, vec![(0, 0), (1, 0), (2, 0)]);
    }

    #[test]
    fn a_geometric_row_marks_its_run_and_a_repeat_does_not_overlap_itself() {
        // c2 to c6 climb × 1.2345.
        let climbing = table(&[("c0", &["31234.5", "79619.9"]), ("c1", &["44321.7", "32945.4"]), ("c2", &["10000.3", "58251.9"]), ("c3", &["12345.4", "72202.7"]), ("c4", &["15240.2", "67286.0"]), ("c5", &["18814.0", "83230.4"]), ("c6", &["23225.9", "78831.5"]), ("c7", &["55555.1", "83459.0"])]);
        let findings = found(&climbing);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].detail, "连续 5 个值依次是前一个的 1.235 倍。实测数据不会呈精确等比，像是按公式生成。");
        assert_eq!(findings[0].cells, (2..7).map(|column| (column, 0)).collect::<Vec<_>>());
        let findings = found(&table(&[("a", &["1.2345", "2.3456", "1.2345", "2.3456", "1.2345", "2.3456", "7.7771"])]));
        assert_eq!(findings.len(), 1);
        assert_eq!((findings[0].score, findings[0].target.as_str(), findings[0].detail.as_str()), (75.0, "a", "第 1–2 行与第 3–4 行完全相同（1.2345、2.3456）。"));
        assert_eq!(findings[0].cells, vec![(0, 0), (0, 1), (0, 2), (0, 3)]);
    }

    #[test]
    #[ignore = "needs runs.rs"]
    fn a_shifted_run_of_fractions_keeps_both_start_positions() {
        let shared = ["0.826086956522", "0.844660194175", "0.844827586207", "0.846846846847", "0.848214285714", "0.856", "0.869918699187", "0.870689655172", "0.875", "0.878787878788", "0.880341880342"];
        let years = vec![
            column("year_a", ["0.71", "0.73", "0.77", "0.81"].iter().chain(&shared).map(|cell| cell.to_string()).collect()),
            column("year_b", ["0.70", "0.74", "0.80"].iter().chain(&shared).chain(&["0.91"]).map(|cell| cell.to_string()).collect()),
        ];
        // The eleven values stand in rows 5–15 of one column and 4–14 of the other.
        let run: Vec<(usize, usize)> = (4..15).map(|i| (0, i)).chain((3..14).map(|i| (1, i))).collect();
        assert!(found(&years).iter().any(|finding| run.iter().all(|cell| finding.cells.contains(cell))));
    }

    #[test]
    fn new_runs_do_not_erase_a_repeat_of_seven_values_in_nine() {
        let both = table(&[
            ("EV", &["1.0048", "1.1377", "0.8647", "1.0505", "1.0769", "0.8626", "1.0529", "1.0487", "0.9013"]),
            ("LRR", &["1.0048", "1.1377", "0.9627", "1.0505", "1.0769", "0.8626", "1.0529", "1.0439", "0.9013"]),
        ]);
        let kept: Vec<(usize, usize)> = [0, 1].iter().flat_map(|column| [0, 1, 3, 4, 5, 6, 8].map(|i| (*column, i))).collect();
        let findings = found(&both);
        assert!(findings.iter().any(|finding| kept.iter().all(|cell| finding.cells.contains(cell))), "{findings:?}");
        assert_eq!(findings[0].detail, "7 个不同的高精度数值各出现 2 次以上，例如 1.0048（2 次）、1.1377（2 次）、1.0505（2 次）、1.0769（2 次），共 7 对完全相同，散在不同的行和列。按这些数的疏密，独立测量偶然相同的期望约 0.043 对（p = 5.4e-14），像是同一批数值打乱后重复使用。技术重复、共用对照会合理地重复，要看这些格子是否声称是独立样本。");
    }

    #[test]
    fn a_partial_offset_between_sorted_columns_is_said_to_be_of_ranks() {
        // Rows 9–20 of b are a's plus 0.03, both columns sorted.
        let sorted = table(&[
            ("a", &["4.68", "4.7", "4.72", "4.75", "5.04", "5.13", "5.41", "5.53", "5.61", "5.67", "5.69", "6.13", "6.56", "6.59", "6.88", "7.03", "7.39", "7.45", "7.73", "7.77", "8.13", "8.14", "8.14", "8.21", "8.27", "8.53", "8.67", "8.78", "8.78", "8.85"]),
            ("b", &["4.57", "4.68", "4.74", "4.75", "4.77", "5.17", "5.24", "5.25", "5.64", "5.7", "5.72", "6.16", "6.59", "6.62", "6.91", "7.06", "7.42", "7.48", "7.76", "7.8", "7.25", "7.69", "7.84", "7.88", "7.98", "8.04", "8.19", "8.21", "8.35", "8.94"]),
        ]);
        let findings: Vec<Finding> = found(&sorted).into_iter().filter(|finding| finding.detail.contains("+ 0.03")).collect();
        assert_eq!(findings.len(), 1);
        assert_eq!((findings[0].score, findings[0].target.as_str()), (60.0, "a ↔ b"));
        assert_eq!(findings[0].detail, "第 9–20 行 b = a + 0.03，其余行不成立。列中存在排序，同一差值的按秩对应不等于样本配对；需核对量化、排序和原始测量记录。");
        assert_eq!(findings[0].cells, (8..20).flat_map(|k| [(0, k), (1, k)]).collect::<Vec<_>>());
    }

    #[test]
    fn a_tail_is_read_before_the_zeros_at_the_end() {
        assert_eq!(tail_key("12.345000", TAIL), Some((6, 3, "2345".to_string())));
        assert_eq!(tail_key("-253.5906", TAIL), Some((4, 0, "5906".to_string())));
        assert_eq!(tail_key("0.902304738006", 6), Some((12, 0, "738006".to_string())));
        assert_eq!((tail_key("100.00", TAIL), tail_key("2500.0", TAIL), tail_key("", TAIL)), (None, None, None));
        assert_eq!((shared_tail("285694.5974", "205694.5974"), shared_tail("12.345000", "22.345000"), shared_tail("1.25", "1.250"), shared_tail("-7.25", "7.25")), (8, 7, 0, 3));
        let tail = |text: &str| tail_key(text, TAIL);
        // Two rows of two columns that keep a tail, among twenty rows and among twenty thousand.
        let (left, right): (Vec<_>, Vec<_>) = (0..20).map(|i| (tail(&format!("1{:02}.{:04}", i, 1234 + 7 * i)), tail(&format!("2{:02}.{:04}", i, if i < 2 { 1234 + 7 * i } else { 5001 + 13 * i })))).unzip();
        assert!(tails_beat_chance(2, &left, &right, 6) && !tails_beat_chance(1, &left, &right, 6) && !tails_beat_chance(2, &left[..1], &right[..1], 1));
        let (left, right): (Vec<_>, Vec<_>) = (0..20000).map(|i| (tail(&format!("{:.4}", 100.0 + i as f64 * 0.0137)), tail(&format!("{:.4}", 300.0 + ((i * 7919) % 20000) as f64 * 0.0137)))).unzip();
        assert!(!tails_beat_chance(2, &left, &right, 6));
        let (a, b, c) = ((4, 0, "5906".to_string()), (4, 0, "2038".to_string()), (4, 0, "6642".to_string()));
        assert_eq!(row_tail_rate(&[vec![&a, &a, &a, &b], vec![&b, &c], vec![&c, &a, &b]]), (14.0 / 52.0, 2));
        assert_eq!(row_tail_rate(&[]), (1e-4, 0));
    }

    #[test]
    fn runs_and_ratios_are_found_where_they_are_longest() {
        assert_eq!(longest_run(&[0, 1, 3, 4, 5, 9, 10, 11]), vec![3, 4, 5]);
        assert_eq!(longest_run(&[]), Vec::<usize>::new());
        let row = |values: &[f64]| values.iter().map(|value| (*value != -1.0).then_some(*value)).collect::<Vec<_>>();
        // Five values climbing × 2 from the third on; a missing value (−1 here) and a zero end a stretch.
        assert_eq!(ratio_run(&row(&[7.0, 3.0, 1.0, 2.0, 4.0, 8.0, 16.0, 5.0]), 4), Some((2.0, 5, 2)));
        assert_eq!(ratio_run(&row(&[1.0, 2.0, 4.0, -1.0, 8.0, 16.0, 32.0, 0.0, 64.0]), 2), Some((2.0, 3, 0)));
        assert_eq!(ratio_run(&row(&[1.0, 2.0, 4.0, 8.0]), 4), None);
        assert_eq!(ratio_run(&row(&[5.0, 5.0, 5.0, 5.0, 5.0, 5.0]), 4), None);
        assert!(same_ratio(0.85, 0.85000001) && !same_ratio(0.85, 0.8501) && same_ratio(-2.0, -2.0));
        assert!(has_run(&[false, true, true, true, false], 3) && !has_run(&[true, true, false, true, true], 3) && has_run(&[], 0) && !has_run(&[], 1));
        assert_eq!(nearest(&[1.0, 2.0, 2.0, 3.0, 7.0], 2.0, 2), (2, 1.0));
        assert_eq!(nearest(&[1.0, 2.0, 2.0, 3.0, 7.0], 2.0, 10), (3, 5.0));
        assert_eq!(nearest(&[2.0, 2.0], 2.0, 10), (0, 0.0));
    }

    #[test]
    fn numbers_are_written_as_the_reference_writes_them() {
        // Python: "%.6g" % 0.85, "%.4g" % 1.2345, …
        let general_cases = [(0.85, 6, "0.85"), (1.2345, 4, "1.234"), (0.5, 4, "0.5"), (1.23456e-5, 2, "1.2e-05"), (123456789.0, 6, "1.23457e+08"), (0.014, 2, "0.014"), (1000.0, 4, "1000"), (99999.5, 5, "1e+05"), (0.00012345, 6, "0.00012345"), (1e-5, 6, "1e-05"), (2.5, 1, "2"), (100.0, 2, "1e+02"), (0.0, 4, "0")];
        for (value, digits, written) in general_cases { assert_eq!(general(value, digits), written, "{value}") }
        for (value, written) in [(5.7e-69, "5.7e-69"), (123.456, "1.2e+02"), (1e-5, "1.0e-05"), (0.0, "0.0e+00"), (9.96e-5, "1.0e-04")] { assert_eq!(scientific(value, 1), written, "{value}") }
        // Python: str(abs(Decimal(b) - Decimal(a))).
        let between = |a: &str, b: &str| Dec::read(a).zip(Dec::read(b)).and_then(|(a, b)| apart(a, b)).map(magnitude);
        for (a, b, written) in [("12.6456", "12.3456", "0.3000"), ("5", "17", "12"), ("1.000000050", "1.000000020", "3.0E-8"), ("0.0000004", "0.0000001", "3E-7"), ("3.25", "3.250", "0.000"), ("0.00000100", "0.00000200", "0.00000100"), ("7.25", "107.5", "100.25")] {
            assert_eq!(between(a, b).as_deref(), Some(written), "{b} − {a}");
        }
        assert_eq!(Dec::read("12.3456").zip(Dec::read("12.6456")).and_then(|(a, b)| apart(a, b)).map(float), Some(0.3));
        assert_eq!((Dec::read("-12.50").and_then(fraction), Dec::read("7.25").and_then(fraction), Dec::read("30.00").and_then(fraction)), (Some((5, 1)), Some((25, 2)), None));
        // numpy: np.percentile(values, 90), np.percentile(values, 10).
        let values = [0.3, -1.2, 4.5, 2.25, 0.01, 7.75, 3.3, 9.1, -0.4, 5.55, 6.02];
        assert_eq!((percentile(&values, 0.9), percentile(&values, 0.1), percentile(&values[..4], 0.9), percentile(&values[..3], 0.1)), (7.75, -0.4, 3.825, -0.8999999999999999));
        assert_eq!((choose(5, 3), choose(10, 0), choose(3, 5), different([0.0, -0.0, 1.5, 1.5].into_iter())), (10.0, 1.0, 0.0, 2));
        // The Poisson tail summed with sixty digits: far out it keeps its digits, where one minus the rest has none.
        let near = |a: f64, b: f64| (a - b).abs() <= 1e-9 * b;
        for (k, mean, chance) in [(3, 0.5, 1.438767796697069e-2), (24, 0.014, 5.11128775060287e-69), (7, 0.043, 5.194134755045826e-14), (2, 0.002, 1.997335332267111e-6), (5, 12.0, 9.92399609318933e-1), (40, 3.0, 8.003095092521891e-31)] {
            assert!(near(at_least(k, mean), chance), "{k} of {mean}: {}", at_least(k, mean));
        }
        assert_eq!((at_least(0, 3.0), at_least(2, 0.0)), (1.0, 0.0));
    }
}
