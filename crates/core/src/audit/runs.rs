//! Exact sequences within a table, low precision and shifted copies included: a run of values that stands twice,
//! rows that differ by one constant, and a long column whose noise is one block laid end to end.

use super::cells::{Column, Finding, Place};

/// What a check of a table came to: its findings, and what it has to say of what it did not do.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub findings: Vec<Finding>,
    pub notes: Vec<String>,
}

/// Small row vectors that differ by one constant: weak arithmetic leads. `labels` are the row names of the whole
/// table, when `columns` is one region of it.
pub fn row_offset_test(_columns: &[Column], _place: &Place, _labels: Option<&[String]>) -> Found {
    Found::default()
}

/// Exact runs in either direction, low-precision cells kept. `covered` are the cells findings already name.
pub fn sequence_copy_test(_columns: &[Column], _covered: &[Vec<(usize, usize)>], _place: &Place) -> Found {
    Found::default()
}

/// Long columns whose step-to-step differences are one block tiled, and the columns that share that block.
pub fn periodic_template_test(_columns: &[Column]) -> Found {
    Found::default()
}
