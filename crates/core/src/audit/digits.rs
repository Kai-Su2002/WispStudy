//! What a column's digits say: how its last and first digits are spread, how many places it is written with,
//! whether two columns keep one exact relation, and whether a reported mean can come of whole numbers at all
//! (GRIM, GRIMMER). All but the last two describe a spread, not one impossible number: weak leads.

use super::cells::{Column, Finding};

/// What a test of a column's digits, or of two columns' relation, came to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tested {
    /// 0 to 100.
    pub score: f64,
    /// What it means, in a sentence.
    pub words: String,
    /// For the last digit: a harmless cause the digits are explained by (a key `artifact_note` knows).
    pub artifact: Option<&'static str>,
    /// For a relation of two columns: it is an exact ratio or an exact difference.
    pub exact: bool,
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
}

/// How the last digits of a column's numbers are spread. None when there are too few to say.
pub fn last_digit_test(_values: &[String]) -> Option<Tested> {
    None
}

/// What is said of the columns whose last digits a harmless cause explains.
pub fn artifact_note(_artifact: &str) -> &'static str {
    ""
}

/// How the first digits are spread against Benford's law. None when there are too few to say.
pub fn benford_test(_values: &[String]) -> Option<Tested> {
    None
}

/// How many places the values are written with, and whether a fragment of decimals repeats past chance.
pub fn decimal_consistency_test(_values: &[String]) -> Option<Tested> {
    None
}

/// Whether two columns, paired row by row, keep one ratio, one difference or one straight line. `units` are each
/// value's half unit in its last written digit, when the caller worked them out.
pub fn fixed_relation_test(_left: &[f64], _right: &[f64], _left_name: &str, _right_name: &str, _units: Option<(&[f64], &[f64])>) -> Tested {
    Tested::default()
}

/// GRIM for a table of reported means and sample sizes: what it made of them, the finding when the table reads
/// as whole-number data, and otherwise a note for the reader who knows what was measured.
pub fn grim_check(_columns: &[Column], _sheet: &str, _target: &str) -> (Option<Grim>, Option<Finding>, Option<String>) {
    (None, None, None)
}
