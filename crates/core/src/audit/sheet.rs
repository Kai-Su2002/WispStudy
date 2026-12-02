//! A sheet's cells cut into the tables it holds. A source-data sheet is seldom one table: a title, a header, blocks
//! of replicates with blank rows and columns between them, a statistics table beside, another panel's data further
//! down. The statistics come out first (`stats::split_sheet`: derived numbers never reach the digit tests); what is
//! left comes apart between blank rows and columns (`candidate_blocks`), and the blocks are put together into
//! tables by rule (`rule_groups`): a blank row or column is not always a border.
//!
//! A `Table` is what the checks read: named columns of the cells' words, and where each value sits in the file
//! (`Place`), so a finding can say `C12` and not "the third value".

use super::cells::{Column, Place};
use super::stats::{self, Block, Groups};
use crate::table::{self, column_name};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;

/// Rows of a sheet read at most: a sheet longer than this is said to be cut.
pub const MAX_ROWS: usize = 200_000;

/// A row of a sheet that remembers where it sits in the file, through every cut: its row number from 1, and the
/// column (from 0) its first cell came from. An empty cell is "".
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub number: usize,
    pub column: usize,
    pub cells: Vec<String>,
}

impl Row {
    fn text(&self, at: usize) -> &str {
        self.cells.get(at).map_or("", |cell| cell.as_str())
    }

    fn any(&self) -> bool {
        self.cells.iter().any(|cell| !cell.is_empty())
    }
}

/// A rectangle of a grid: first row, end row, first column, end column, from 0, ends exclusive.
pub type Rect = (usize, usize, usize, usize);

/// One table of a file, as the checks read it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    /// The sheet's name, with the table's own after it when the sheet holds several.
    pub name: String,
    /// The table's own name, as its sheet titles it; may be empty.
    pub label: String,
    pub worksheet: String,
    /// Where it sits in the sheet: `A3:K21`, or several ranges.
    pub range: String,
    pub columns: Vec<Column>,
    pub place: Place,
    /// The replicates of each group, for recomputing the statistics tables.
    pub groups: Groups,
    /// The statistics tables that belong to it.
    pub stats: Vec<Block>,
}

/// A sheet as it stands: its name, its rows from the first (an empty row is an empty list), and whether rows past
/// `MAX_ROWS` were left unread.
pub struct Grid {
    pub name: String,
    pub rows: Vec<Vec<String>>,
    pub cut: bool,
}

/// Each sheet of a table file as it stands.
pub fn read_grids(path: &Path) -> Result<Vec<Grid>, String> {
    let book = table::open(path)?;
    let workbook = matches!(path.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref(), Some("xlsx" | "xlsm"));
    let stem = path.file_stem().map(|stem| stem.to_string_lossy().to_string()).unwrap_or_default();
    let mut grids = vec![];
    for (at, name) in book.sheets.iter().enumerate() {
        let sheet = book.sheet(at)?;
        let (mut rows, mut cut): (Vec<Vec<String>>, bool) = (vec![], false);
        sheet.rows(&mut |number, cells| {
            if number > MAX_ROWS {
                cut = true;
                return false;
            }
            // A row with nothing in it is passed over by the reader: it stands here, since a blank row parts tables.
            while rows.len() + 1 < number { rows.push(vec![]) }
            rows.push(cells.iter().map(|cell| cell_text(cell, workbook)).collect());
            true
        });
        grids.push(Grid { name: if name.is_empty() { stem.clone() } else { name.clone() }, rows, cut });
    }
    Ok(grids)
}

/// The tables of a file, sheet by sheet.
pub fn load(path: &Path) -> Result<Vec<Table>, String> {
    Ok(read_grids(path)?.into_iter().flat_map(|grid| tables_of(&grid.name, grid.rows)).collect())
}

/// A cell's words as they are compared: spaces of every kind made one, and a workbook's number written with
/// twelve significant digits at most (a spreadsheet's arithmetic leaves noise past them: 254999.999999999).
pub fn cell_text(raw: &str, workbook: bool) -> String {
    let text = raw.replace(['\u{a0}', '\u{3000}'], " ").split_whitespace().collect::<Vec<_>>().join(" ");
    if !workbook || !text.contains('.') || text.contains(['e', 'E']) { return text }
    let digits = text.trim_start_matches('-').replace('.', "");
    if digits.trim_start_matches('0').len() <= 12 || !digits.bytes().all(|b| b.is_ascii_digit()) { return text }
    let Ok(value) = text.parse::<f64>() else { return text };
    if value.fract() == 0.0 && value.abs() < 1e15 { return format!("{value:.0}") }
    // As `%.12g` writes it.
    let written = format!("{value:.11e}");
    let Some((mantissa, power)) = written.split_once('e').and_then(|(mantissa, power)| Some((mantissa, power.parse::<i32>().ok()?))) else { return text };
    if !(-4..12).contains(&power) { return format!("{}e{power}", mantissa.trim_end_matches('0').trim_end_matches('.')) }
    let fixed = format!("{value:.*}", (11 - power).max(0) as usize);
    if fixed.contains('.') { fixed.trim_end_matches('0').trim_end_matches('.').to_string() } else { fixed }
}

/// Whether a cell reads as a number at all (a sentinel past any measurement is still one here: this asks what is
/// a label and what is not).
pub fn is_number(text: &str) -> bool {
    text.trim().parse::<f64>().is_ok_and(f64::is_finite)
}

/// One grid cut into the tables it holds.
///
/// Statistics blocks (Prism's Tukey tables, t-test results) are cut out first and kept for their own checks. What
/// is left comes apart into blocks between blank rows and columns, and `rule_groups` says which blocks make one
/// table. Titles, notes and the labels left around the statistics hold no number and make no table. Within a
/// table, tables stacked with their header row repeated (one per gene) still come apart, and a statistics block
/// labelled with a table's name ("OsCATA") goes to that table.
pub fn tables_of(name: &str, rows: Vec<Vec<String>>) -> Vec<Table> {
    let numbered: Vec<Row> = rows.into_iter().enumerate().map(|(at, cells)| Row { number: at + 1, column: 0, cells }).collect();
    let (grid, mut blocks) = stats::split_sheet(numbered);
    let rects = candidate_blocks(&grid);
    // Each table under its own name: the corner of a stacked table's header, else the title over the whole.
    let mut parts: Vec<(String, Vec<Row>)> = vec![];
    for table in grouped(&grid, &blocks, &rects) {
        let title = title(&table, false);
        for (label, part) in stacked_tables(table) {
            parts.push((if label.is_empty() { title.clone() } else { label }, part));
        }
    }
    let named: Vec<String> = parts.iter().enumerate().map(|(k, (label, _))| if label.is_empty() { (k + 1).to_string() } else { label.clone() }).collect();
    let labels: Vec<String> = named.iter().enumerate().map(|(k, label)| if named.iter().filter(|other| *other == label).count() == 1 { label.clone() } else { format!("{label} ({})", k + 1) }).collect();
    let several = parts.len() > 1;
    let mut tables: Vec<Table> = vec![];
    // What each table is known by to a labelled statistics block, and the row its title or header stands on.
    let (mut keys, mut tops): (Vec<HashSet<String>>, Vec<usize>) = (vec![], vec![]);
    for (label, (own, part)) in labels.iter().zip(&parts) {
        let (columns, place) = rows_to_table(part);
        keys.push([norm(own), norm(&title(part, true))].into_iter().filter(|key| !key.is_empty()).collect());
        tops.push(part.iter().find(|row| row.any()).map_or(0, |row| row.number));
        tables.push(Table { name: if several { format!("{name} · {label}") } else { name.to_string() }, label: own.clone(), worksheet: name.to_string(), range: extent(part, &grid), groups: stats::raw_groups(part), columns, place, stats: vec![] });
    }
    // Statistics only, no raw data: they still get checked against themselves.
    if tables.is_empty() {
        tables.push(Table { name: name.to_string(), worksheet: name.to_string(), ..Default::default() });
        keys.push(HashSet::new());
        tops.push(0);
    }
    let data: Vec<usize> = (0..tables.len()).filter(|at| !tables[*at].columns.is_empty()).collect();
    for block in blocks.iter_mut() {
        let category = norm(&block.category);
        // Labelled: its own table or none, never a neighbour with the same columns and other numbers.
        let owner = if !category.is_empty() {
            (0..tables.len()).rev().find(|at| keys[*at].contains(&category)).or(if data.len() == 1 { Some(data[0]) } else { None })
        } else if data.len() == 1 {
            Some(data[0])
        } else if data.is_empty() {
            Some(0)
        } else {
            above(&data, &tops, &block.at)
        };
        // It cannot be told which table it belongs to.
        if owner.is_none() { block.ambiguous = true }
        tables[owner.unwrap_or(0)].stats.push(block.clone());
    }
    tables.into_iter().filter(|table| !table.columns.is_empty() || !table.stats.is_empty()).collect()
}

/// The rows of each table the rules make of the blocks, in reading order. Words beside numbers or statistics are
/// titles and labels, no table; a sheet of words alone (a primer list) is one.
fn grouped(grid: &[Row], blocks: &[Block], rects: &[Rect]) -> Vec<Vec<Row>> {
    let mut groups = rule_groups(grid, rects);
    let taken: HashSet<usize> = groups.iter().flatten().copied().collect();
    // A block no group took keeps to itself.
    groups.extend((0..rects.len()).filter(|at| !taken.contains(at)).map(|at| vec![at]));
    let mut groups: Vec<Vec<Rect>> = groups.into_iter().map(|ids| ids.into_iter().map(|at| rects[at]).collect()).collect();
    groups.sort_by_key(|group: &Vec<Rect>| group.iter().map(|rect| (rect.0, rect.2)).min());
    let built: Vec<Vec<Row>> = groups.iter().map(|group| assemble(grid, group)).collect();
    let numeric: Vec<Vec<Row>> = built.iter().filter(|table| has_numbers(&slices(table))).cloned().collect();
    if !numeric.is_empty() { numeric } else if blocks.is_empty() { built } else { vec![] }
}

fn slices(rows: &[Row]) -> Vec<&[String]> {
    rows.iter().map(|row| row.cells.as_slice()).collect()
}

/// A part of the grid as rows of cells, a row shorter than the part cut where it ends.
fn piece(grid: &[Row], rect: Rect) -> Vec<&[String]> {
    let (r0, r1, c0, c1) = rect;
    grid[r0..r1.min(grid.len())].iter().map(|row| &row.cells[c0.min(row.cells.len())..c1.min(row.cells.len())]).collect()
}

fn filled(grid: &[Row]) -> Vec<Vec<bool>> {
    let width = grid.iter().map(|row| row.cells.len()).max().unwrap_or(0);
    grid.iter().map(|row| (0..width).map(|c| !row.text(c).is_empty()).collect()).collect()
}

/// Consecutive stretches: 2, 3, 4, 8, 9 are (2, 5) and (8, 10).
fn runs(indices: impl Iterator<Item = usize>) -> Vec<(usize, usize)> {
    let mut runs: Vec<(usize, usize)> = vec![];
    for index in indices {
        match runs.last_mut() {
            Some(last) if last.1 == index => last.1 = index + 1,
            _ => runs.push((index, index + 1)),
        }
    }
    runs
}

/// Neighbouring runs joined into one piece unless `apart` (the piece so far, the next run) says a new table starts.
fn merge(runs: &[(usize, usize)], apart: impl Fn((usize, usize), (usize, usize)) -> bool) -> Vec<(usize, usize)> {
    let mut pieces = vec![runs[0]];
    for run in &runs[1..] {
        let last = pieces.len() - 1;
        if apart(pieces[last], *run) { pieces.push(*run) } else { pieces[last].1 = run.1 }
    }
    pieces
}

/// Every block of cells between blank rows and blank columns, cut down again and again (an XY-cut), in reading
/// order. Finer than the tables: a header parted from its data by a blank row is two blocks.
pub fn candidate_blocks(grid: &[Row]) -> Vec<Rect> {
    fn cut(filled: &[Vec<bool>], rect: Rect, out: &mut Vec<Rect>) {
        let (r0, r1, c0, c1) = rect;
        let rows = runs((r0..r1).filter(|r| filled[*r][c0..c1].iter().any(|cell| *cell)));
        let columns = runs((c0..c1).filter(|c| (r0..r1).any(|r| filled[r][*c])));
        if rows.is_empty() { return }
        if rows.len() > 1 {
            for (a, b) in rows { cut(filled, (a, b, c0, c1), out) }
        } else if columns.len() > 1 {
            for (a, b) in columns { cut(filled, (rows[0].0, rows[0].1, a, b), out) }
        } else {
            out.push((rows[0].0, rows[0].1, columns[0].0, columns[0].1));
        }
    }
    let filled = filled(grid);
    let mut out = vec![];
    cut(&filled, (0, grid.len(), 0, filled.first().map_or(0, |row| row.len())), &mut out);
    out
}

/// Candidate blocks grouped into tables: for each table, the places of its blocks in `rects`.
///
/// A blank row or column is not always a border: a table may leave one between its title, header and data,
/// between groups of replicates, or between WT and KO (a spacer column). Those stay one table, so the copy and
/// ratio checks still compare across the groups. It is a new table below when a header row (labels over the
/// numbers) opens it; a new table beside when the two sides' headers sit on different rows, or each has a title
/// of its own above it.
fn rule_groups(grid: &[Row], rects: &[Rect]) -> Vec<Vec<usize>> {
    fn tables(grid: &[Row], filled: &[Vec<bool>], rect: Rect, out: &mut Vec<Rect>) {
        let (r0, r1, c0, c1) = rect;
        let rows = runs((r0..r1).filter(|r| filled[*r][c0..c1].iter().any(|cell| *cell)));
        let columns = runs((c0..c1).filter(|c| (r0..r1).any(|r| filled[r][*c])));
        if rows.is_empty() { return }
        let pieces = merge(&rows, |over, under| has_numbers(&piece(grid, (over.0, over.1, c0, c1))) && header_row(&piece(grid, (under.0, under.1, c0, c1))).is_some());
        if pieces.len() > 1 {
            for (a, b) in pieces { tables(grid, filled, (a, b, c0, c1), out) }
            return;
        }
        let pieces = merge(&columns, |left, right| {
            // With nothing to tell by, the two stay together, as a spacer column would be.
            let (Some(a), Some(b)) = (header_row(&piece(grid, (r0, r1, left.0, left.1))), header_row(&piece(grid, (r0, r1, right.0, right.1)))) else { return false };
            let titled = |side: (usize, usize), header: usize| has_text(&piece(grid, (r0, r0 + header, side.0, side.1)));
            a != b || (titled(left, a) && titled(right, b))
        });
        if pieces.len() > 1 {
            for (a, b) in pieces { tables(grid, filled, (r0, r1, a, b), out) }
            return;
        }
        out.push((rows[0].0, rows[rows.len() - 1].1, columns[0].0, columns[columns.len() - 1].1));
    }
    let filled = filled(grid);
    let mut found = vec![];
    tables(grid, &filled, (0, grid.len(), 0, filled.first().map_or(0, |row| row.len())), &mut found);
    found.into_iter().map(|(r0, r1, c0, c1)| (0..rects.len()).filter(|at| {
        let (a, b, c, d) = rects[*at];
        r0 <= a && b <= r1 && c0 <= c && d <= c1
    }).collect::<Vec<usize>>()).filter(|ids| !ids.is_empty()).collect()
}

/// The rows of one table made of these blocks; cells of other blocks in between stay out.
fn assemble(grid: &[Row], rects: &[Rect]) -> Vec<Row> {
    let (r0, r1) = (rects.iter().map(|rect| rect.0).min().unwrap_or(0), rects.iter().map(|rect| rect.1).max().unwrap_or(0));
    let (c0, c1) = (rects.iter().map(|rect| rect.2).min().unwrap_or(0), rects.iter().map(|rect| rect.3).max().unwrap_or(0));
    (r0..r1).map(|r| Row {
        number: grid[r].number,
        column: c0,
        cells: (c0..c1).map(|c| if rects.iter().any(|(a, b, c2, d)| *a <= r && r < *b && *c2 <= c && c < *d) { grid[r].text(c).to_string() } else { String::new() }).collect(),
    }).collect()
}

/// Where a table sits in its sheet: `A3:K21`, or several ranges when another table's rows run between its own
/// (two tables laid out in turns): one box around both would claim the other's cells.
fn extent(rows: &[Row], grid: &[Row]) -> String {
    let offset = rows.first().map_or(0, |row| row.column);
    // For each row number, the columns this table fills in it.
    let held: Vec<(usize, Vec<usize>)> = rows.iter().map(|row| (row.number, (0..row.cells.len()).filter(|c| !row.cells[*c].is_empty()).map(|c| offset + c).collect::<Vec<usize>>())).filter(|(_, columns)| !columns.is_empty()).collect();
    if held.is_empty() { return String::new() }
    let low = held.iter().flat_map(|(_, columns)| columns.iter().copied()).min().unwrap_or(0);
    let high = held.iter().flat_map(|(_, columns)| columns.iter().copied()).max().unwrap_or(0);
    // Some other table's cells in the rows between (blank rows inside a table are not).
    let foreign = |after: usize, before: usize| (after + 1..before).any(|number| grid.get(number - 1).is_some_and(|row| (low..=high).any(|c| !row.text(c).is_empty())));
    let mut stretches: Vec<(usize, usize)> = vec![(held[0].0, held[0].0)];
    for (number, _) in &held[1..] {
        let last = stretches.len() - 1;
        if foreign(stretches[last].1, *number) { stretches.push((*number, *number)) } else { stretches[last].1 = *number }
    }
    stretches.iter().map(|(first, last)| {
        let columns: Vec<usize> = held.iter().filter(|(number, _)| first <= number && number <= last).flat_map(|(_, columns)| columns.iter().copied()).collect();
        format!("{}{first}:{}{last}", column_name(columns.iter().copied().min().unwrap_or(0)), column_name(columns.iter().copied().max().unwrap_or(0)))
    }).collect::<Vec<_>>().join(", ")
}

/// The label row right above the first row of numbers, when it names at least half of their columns.
fn header_row(rows: &[&[String]]) -> Option<usize> {
    let first = rows.iter().position(|row| row.iter().any(|cell| is_number(cell)))?;
    let over = (0..first).rev().find(|k| rows[*k].iter().any(|cell| !cell.is_empty()))?;
    let numeric: Vec<usize> = (0..rows[first].len()).filter(|k| is_number(&rows[first][*k])).collect();
    let named = numeric.iter().filter(|k| rows[over].get(**k).is_some_and(|cell| !cell.is_empty())).count();
    (2 * named >= numeric.len()).then_some(over)
}

/// A table's name: a first row holding a single label ("Figure 2a"), else (or with `corner`, always) the corner
/// cell of its header ("OsCATA"), which is how stacked tables name themselves.
fn title(rows: &[Row], corner: bool) -> String {
    let filled: Vec<&String> = rows.iter().find(|row| row.any()).map(|row| row.cells.iter().filter(|cell| !cell.is_empty()).collect()).unwrap_or_default();
    if let [only] = filled[..] && !is_number(only) && !corner { return only.clone() }
    let cells = slices(rows);
    let found = header_row(&cells).and_then(|header| cells[header].iter().find(|cell| !cell.is_empty()).cloned()).unwrap_or_default();
    if is_number(&found) { String::new() } else { found }
}

/// The table a statistics block belongs to: the one whose top (title or header row) is closest above it or level
/// with it (Prism puts the test beside the header), if only one is.
fn above(tables: &[usize], tops: &[usize], at: &str) -> Option<usize> {
    let row: usize = at.chars().filter(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0);
    let top = tables.iter().map(|table| tops[*table]).filter(|top| *top <= row).max()?;
    let chosen: Vec<usize> = tables.iter().copied().filter(|table| tops[*table] == top).collect();
    if let [one] = chosen[..] { Some(one) } else { None }
}

fn has_numbers(rows: &[&[String]]) -> bool {
    rows.iter().any(|row| row.iter().any(|cell| is_number(cell)))
}

fn has_text(rows: &[&[String]]) -> bool {
    rows.iter().any(|row| row.iter().any(|cell| !cell.is_empty()))
}

/// What stands in a cell for "nothing was measured".
const PLACEHOLDERS: [&str; 11] = ["-", "—", "–", "na", "n/a", "nan", "nd", "n.d.", "none", "null", "/"];

/// Tables stacked in one block with their header row repeated (one per gene), each under the corner cell of its
/// header. One table is given back as it is, under no name.
fn stacked_tables(rows: Vec<Row>) -> Vec<(String, Vec<Row>)> {
    let (mut starts, mut seen_data, mut first): (Vec<usize>, bool, HashSet<&str>) = (vec![], false, HashSet::new());
    for (index, row) in rows.iter().enumerate() {
        let filled: Vec<&str> = row.cells.iter().map(|cell| cell.as_str()).filter(|cell| !cell.is_empty() && !PLACEHOLDERS.contains(&cell.to_lowercase().as_str())).collect();
        if filled.is_empty() { continue }
        let labels: HashSet<&str> = filled.iter().copied().filter(|cell| !is_number(cell)).collect();
        if filled.len() >= 2 && labels.len() * 2 >= filled.len() {
            if starts.is_empty() {
                starts.push(index);
                first = labels;
            } else if seen_data && labels.intersection(&first).count() * 2 >= first.len() {
                // The header row repeats: a new stacked table.
                starts.push(index);
                seen_data = false;
            }
        } else if labels.len() < filled.len() {
            seen_data = true;
        }
    }
    if starts.len() <= 1 { return vec![(String::new(), rows)] }
    let ends: Vec<usize> = starts[1..].iter().copied().chain([rows.len()]).collect();
    // Title rows stay with the first table.
    starts.iter().zip(ends).enumerate().map(|(k, (start, end))| (rows[*start].text(0).to_string(), rows[if k == 0 { 0 } else { *start }..end].to_vec())).collect()
}

fn norm(text: &str) -> String {
    text.split_whitespace().collect::<String>().to_lowercase()
}

/// The named columns of a table's rows.
pub fn rows_to_columns(rows: &[Row]) -> Vec<Column> {
    rows_to_table(rows).0
}

/// Named columns of the cells' words, and where each value sits in the file. A table stored a group per row
/// ("WT Mock | 2531040 | 1831810 …") is read with each labelled row as a column, and its place says so.
pub fn rows_to_table(rows: &[Row]) -> (Vec<Column>, Place) {
    let rows: Vec<&Row> = rows.iter().filter(|row| row.any()).collect();
    if rows.len() < 2 { return (vec![], Place::default()) }
    // A table beside another starts further right in the file.
    let offset = rows[0].column;
    let header_index = header_index(&rows);
    if let Some((columns, numbers)) = row_groups(&rows, header_index) {
        let width = columns.iter().map(|column| column.cells.len()).max().unwrap_or(0);
        return (columns, Place { sideways: true, along: (0..width).map(|k| column_name(offset + k + 1)).collect(), across: numbers.iter().map(|number| number.to_string()).collect() });
    }
    let (header, header_end) = column_headers(&rows, header_index);
    let mut seen: HashMap<String, usize> = HashMap::new();
    let names: Vec<String> = header.into_iter().map(|name| {
        let count = seen.entry(name.clone()).or_insert(0);
        *count += 1;
        if *count == 1 { name } else { format!("{name}_{count}") }
    }).collect();
    let body = &rows[header_end + 1..];
    let (mut columns, mut across) = (vec![], vec![]);
    for (k, name) in names.into_iter().enumerate() {
        let cells: Vec<String> = body.iter().map(|row| row.text(k).to_string()).collect();
        if cells.iter().all(|cell| cell.is_empty()) { continue }
        columns.push(Column { name, cells });
        across.push(column_name(offset + k));
    }
    (columns, Place { sideways: false, along: body.iter().map(|row| row.number.to_string()).collect(), across })
}

/// A sparse group header joined with an explicit replicate row under it, without taking data for a header. A
/// blank group cell takes its left neighbour's name only along a run of replicate labels; numbers and other words
/// never become a second header. The names, and the last row of the header.
fn column_headers(rows: &[&Row], index: usize) -> (Vec<String>, usize) {
    static REPLICATE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(?:r|rep(?:licate)?[._ -]*|重复[._ -]*|重复样本[._ -]*)\d+$").unwrap());
    let parent = &rows[index].cells;
    let header: Vec<String> = parent.iter().enumerate().map(|(k, cell)| header_cell(cell, k)).collect();
    let Some(child) = rows.get(index + 1).map(|row| &row.cells) else { return (header, index) };
    let named: Vec<&String> = child.iter().filter(|cell| !cell.is_empty()).collect();
    if named.len() < 2 || !named.iter().all(|cell| REPLICATE.is_match(cell)) { return (header, index) }
    let top = |k: usize| parent.get(k).map_or("", |cell| cell.as_str());
    // A real upper tier names at least one group and leaves room for its repeats.
    if !child.iter().enumerate().any(|(k, cell)| !cell.is_empty() && !top(k).is_empty()) { return (header, index) }
    if !child.iter().enumerate().any(|(k, cell)| !cell.is_empty() && top(k).is_empty()) { return (header, index) }
    let mut group = String::new();
    let mut joined = vec![];
    for k in 0..parent.len().max(child.len()) {
        let sub = child.get(k).map_or("", |cell| cell.as_str());
        if sub.is_empty() {
            // A spacer or a time column ends the group before it.
            group.clear();
            joined.push(header_cell(top(k), k));
            continue;
        }
        if !top(k).is_empty() { group = top(k).to_string() }
        if group.is_empty() || is_number(&group) { return (header, index) }
        joined.push(format!("{group} · {sub}"));
    }
    (joined, index + 1)
}

/// A table stored sideways: every row is a group, so the would-be header row is numbers. Each labelled row is
/// read as one column; with it, the row's number in the file.
fn row_groups(rows: &[&Row], header_index: usize) -> Option<(Vec<Column>, Vec<usize>)> {
    let filled: Vec<&String> = rows[header_index].cells.iter().skip(1).filter(|cell| !cell.is_empty()).collect();
    if filled.is_empty() || filled.iter().filter(|cell| is_number(cell)).count() * 2 <= filled.len() { return None }
    let labelled: Vec<&&Row> = rows.iter().filter(|row| !row.text(0).is_empty() && !is_number(row.text(0)) && row.cells.iter().skip(1).filter(|cell| is_number(cell)).count() >= 2).collect();
    if labelled.len() < 2 { return None }
    let (mut columns, mut numbers): (Vec<Column>, Vec<usize>) = (vec![], vec![]);
    for row in labelled {
        let mut name = row.text(0).to_string();
        while columns.iter().any(|column| column.name == name) { name.push_str("_2") }
        columns.push(Column { name, cells: row.cells[1..].to_vec() });
        numbers.push(row.number);
    }
    Some((columns, numbers))
}

/// The first row that looks like labels rather than a title line.
fn header_index(rows: &[&Row]) -> usize {
    rows.iter().take(5).position(|row| {
        let filled: Vec<&String> = row.cells.iter().filter(|cell| !cell.is_empty()).collect();
        filled.len() >= 2 && filled.iter().filter(|cell| is_number(cell)).count() * 2 <= filled.len()
    }).unwrap_or(0)
}

fn header_cell(cell: &str, index: usize) -> String {
    if cell.is_empty() { format!("column_{}", index + 1) } else { cell.to_string() }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn grid(rows: &[&[&str]]) -> Vec<Vec<String>> {
        rows.iter().map(|row| row.iter().map(|cell| cell.to_string()).collect()).collect()
    }

    fn names(table: &Table) -> Vec<&str> {
        table.columns.iter().map(|column| column.name.as_str()).collect()
    }

    #[test]
    fn a_workbook_number_is_written_with_twelve_digits() {
        assert_eq!(cell_text("254999.999999999", true), "255000");
        assert_eq!(cell_text("0.333333333333333", true), "0.333333333333");
        assert_eq!(cell_text("0.30000000000000004", true), "0.3");
        assert_eq!(cell_text("12.5", true), "12.5");
        assert_eq!(cell_text("0.333333333333333", false), "0.333333333333333");
        assert_eq!(cell_text("R108\u{a0}H2O+Rs  x", true), "R108 H2O+Rs x");
        assert_eq!(cell_text("123456789012345", true), "123456789012345");
        assert_eq!(cell_text("0.0000123456789012345", true), "1.23456789012e-5");
    }

    #[test]
    fn a_plain_table_keeps_its_place_in_the_file() {
        let tables = tables_of("Fig1", grid(&[&["Figure 1a"], &["Sample", "WT", "KO"], &["a", "1.25", "2.50"], &["b", "1.75", "3.50"], &["c", "", "4.25"]]));
        assert_eq!(tables.len(), 1);
        let table = &tables[0];
        assert_eq!((table.name.as_str(), table.label.as_str(), table.range.as_str()), ("Fig1", "Figure 1a", "A1:C5"));
        assert_eq!(names(table), vec!["Sample", "WT", "KO"]);
        assert_eq!(table.columns[1].cells, vec!["1.25", "1.75", ""]);
        assert_eq!(table.place, Place { sideways: false, along: vec!["3".into(), "4".into(), "5".into()], across: vec!["A".into(), "B".into(), "C".into()] });
        assert_eq!(table.place.cell(&table.columns, 2, 2), "C5");
    }

    #[test]
    fn tables_laid_apart_come_apart_and_a_spacer_does_not_part_one() {
        // Two tables one under the other, each opened by a header row; a blank column inside the first is a spacer.
        let tables = tables_of("S1", grid(&[
            &["Gene", "WT", "", "KO"],
            &["a", "1.1", "", "2.1"],
            &["b", "1.2", "", "2.2"],
            &[],
            &["Line", "Height", "Width"],
            &["x", "10.5", "3.5"],
            &["y", "11.5", "4.5"],
        ]));
        assert_eq!(tables.len(), 2);
        assert_eq!((names(&tables[0]), tables[0].range.as_str()), (vec!["Gene", "WT", "KO"], "A1:D3"));
        assert_eq!((names(&tables[1]), tables[1].range.as_str(), tables[1].name.as_str()), (vec!["Line", "Height", "Width"], "A5:C7", "S1 · Line"));
        assert_eq!(tables[1].place.along, vec!["6", "7"]);
        // Two tables side by side, each under a title of its own.
        let beside = tables_of("S2", grid(&[
            &["Panel a", "", "", "Panel b"],
            &["Gene", "WT", "", "Line", "KO"],
            &["a", "1.1", "", "x", "5.1"],
            &["b", "1.2", "", "y", "5.2"],
        ]));
        assert_eq!(beside.len(), 2);
        assert_eq!((beside[0].label.as_str(), beside[1].label.as_str()), ("Panel a", "Panel b"));
        assert_eq!(beside[1].place.across, vec!["D", "E"]);
    }

    #[test]
    fn a_table_stored_a_group_per_row_is_read_sideways() {
        let tables = tables_of("S3", grid(&[&["", "1", "2", "3"], &["WT Mock", "2531040", "1831810", "2203300"], &["WT flg22", "931040", "831810", "1203300"]]));
        let table = &tables[0];
        assert!(table.place.sideways);
        assert_eq!(names(table), vec!["WT Mock", "WT flg22"]);
        assert_eq!(table.columns[0].cells, vec!["2531040", "1831810", "2203300"]);
        assert_eq!((table.place.along.clone(), table.place.across.clone()), (vec!["B".to_string(), "C".into(), "D".into()], vec!["2".to_string(), "3".into()]));
        assert_eq!(table.place.cell(&table.columns, 1, 2), "D3");
    }

    #[test]
    fn replicate_rows_and_repeated_headers_are_understood() {
        // A group header over replicate labels.
        let tables = tables_of("S4", grid(&[&["Time", "WT", "", "KO", ""], &["", "rep1", "rep2", "rep1", "rep2"], &["1", "1.5", "1.6", "2.5", "2.6"], &["2", "1.7", "1.8", "2.7", "2.8"]]));
        assert_eq!(names(&tables[0]), vec!["Time", "WT · rep1", "WT · rep2", "KO · rep1", "KO · rep2"]);
        assert_eq!(tables[0].place.along, vec!["3", "4"]);
        // The same header twice: two tables, each named by its corner.
        let stacked = tables_of("S5", grid(&[&["OsA", "r1", "r2"], &["WT", "1.5", "1.6"], &["KO", "2.5", "2.6"], &["OsB", "r1", "r2"], &["WT", "3.5", "3.6"], &["KO", "4.5", "4.6"]]));
        assert_eq!(stacked.iter().map(|table| table.name.as_str()).collect::<Vec<_>>(), vec!["S5 · OsA", "S5 · OsB"]);
        assert_eq!(stacked[1].place.along, vec!["5", "6"]);
        // Two columns of one name are told apart.
        let twice = tables_of("S6", grid(&[&["x", "WT", "WT"], &["a", "1.5", "1.6"], &["b", "2.5", "2.6"]]));
        assert_eq!(names(&twice[0]), vec!["x", "WT", "WT_2"]);
    }

    #[test]
    fn words_alone_make_a_table_only_when_nothing_else_does() {
        assert_eq!(tables_of("Primers", grid(&[&["Name", "Sequence"], &["F1", "ACGT"], &["R1", "TGCA"]])).len(), 1);
        // A note under a table of numbers is no table.
        let tables = tables_of("S7", grid(&[&["Gene", "WT"], &["a", "1.5"], &["b", "2.5"], &[], &["Values are means of three plants."]]));
        assert_eq!(tables.len(), 1);
        assert!(tables_of("Empty", vec![]).is_empty());
    }
}
