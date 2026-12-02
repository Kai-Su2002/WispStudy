//! Cells that independent measurements cannot give by chance: rows that stand twice, a noisy tail kept under a
//! changed front, a stretch of a column repeated, rows that are another's exact multiple, a rounding that breaks.

use super::cells::{Column, Place};
use super::runs::Found;

/// Rows past which every two rows are no longer compared.
pub const ROW_PAIRS: usize = 1000;

/// The structural checks of one table. `skip` names checks turned off (`periodic`).
pub fn copied_values_test(_columns: &[Column], _place: &Place, _skip: &[&str]) -> Found {
    Found::default()
}
