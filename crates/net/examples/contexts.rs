//! Write the table of how many tokens each model takes in anew (`crates/core/src/contexts.tsv`, `wisp_core::contexts`)
//! from models.dev. Run before a release, and when a preset gets a model the table has not:
//!
//!     cargo run -p wisp_net --example contexts            # writes the table
//!     cargo run -p wisp_net --example contexts -- --dry   # only says what would change

use std::collections::BTreeSet;
use std::path::Path;

fn main() -> Result<(), String> {
    let list = serde_json::from_str(&wisp_net::get_text("https://models.dev/api.json")?).map_err(|err| format!("models.dev: {err}"))?;
    let table = wisp_core::contexts::table(&list)?;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/src/contexts.tsv");
    let before = std::fs::read_to_string(&path).unwrap_or_default();
    let (old, new): (BTreeSet<&str>, BTreeSet<&str>) = (before.lines().collect(), table.lines().collect());
    for line in old.difference(&new) { println!("- {line}") }
    for line in new.difference(&old) { println!("+ {line}") }
    println!("{} models", table.lines().filter(|line| !line.starts_with('#')).count());
    if !std::env::args().any(|arg| arg == "--dry") { std::fs::write(&path, table).map_err(|err| format!("{}: {err}", path.display()))? }
    Ok(())
}
