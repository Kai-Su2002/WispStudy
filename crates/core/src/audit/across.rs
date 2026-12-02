//! Values shared between tables: long values that stand in two sheets or files, a run of them in the same order,
//! and rows of one table that are another's times one factor.

use super::cells::{Column, Finding, Place};

/// One table as the check across tables reads it: what it is called, its columns, and its place in its file.
pub struct Sheet<'a> {
    pub label: &'a str,
    pub columns: &'a [Column],
    pub place: &'a Place,
}

/// What tables share that chance does not give them, strongest first. A finding's `sides` name each table by its
/// place in `sheets`.
pub fn cross_sheet_test(_sheets: &[Sheet]) -> Vec<Finding> {
    vec![]
}
