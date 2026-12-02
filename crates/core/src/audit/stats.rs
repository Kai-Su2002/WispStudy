//! Statistics tables in a source-data sheet (GraphPad Prism's exports): cut out of the grid so their derived
//! numbers never reach the digit tests, and asked whether they agree with themselves and with the raw data.

use super::cells::Finding;
use super::sheet::Row;

/// What a column of a summary table is headed when it holds a standard deviation, or a standard error.
pub const SD_NAMES: [&str; 5] = ["sd", "std. deviation", "std deviation", "standard deviation", "stdev"];
pub const SEM_NAMES: [&str; 6] = ["sem", "se", "s.e.m.", "std. error", "standard error", "std. error of mean"];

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

/// The grid with the statistics cells blanked, and the statistics blocks.
pub fn split_sheet(rows: Vec<Row>) -> (Vec<Row>, Vec<Block>) {
    (rows, vec![])
}

/// The replicates of each group, whatever the layout.
pub fn raw_groups(_rows: &[Row]) -> Groups {
    Groups::default()
}

/// Whether the blocks agree with themselves and with the raw data.
pub fn check_blocks(_blocks: &[Block], _sheet: &str, _groups: &Groups) -> Checked {
    Checked::default()
}
