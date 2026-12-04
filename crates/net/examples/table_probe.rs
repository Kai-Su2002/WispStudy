//! What each tool of the window's table weighs: its name, description and schema as a request carries them, by this
//! project's estimate (`compact::tokens`), for a library's conversation and one of the home page, with the group each
//! is in (`tools::GROUPS`) and what the table the window sends with nothing named comes to (`tools::table`). Nothing is
//! sent anywhere; a service's own count is `cache_probe`'s (`--tools none` against the others).
//!
//!     cargo run -p wisp_net --example table_probe [-- --groups]
//!
//! `--groups` prints the groups alone, each with its weight.

use serde_json::json;
use wisp_core::compact;
use wisp_core::tools::{self, ToolDef};

/// A tool as a request carries it (the chat completions' shape; the other two weigh about the same).
fn weight(tool: &ToolDef) -> usize {
    compact::tokens(&json!({"type": "function", "function": {"name": tool.name, "description": tool.description, "parameters": tool.input_schema}}))
}

fn main() {
    let groups_only = std::env::args().any(|word| word == "--groups");
    for (kind, catalog) in [("library", tools::library_catalog()), ("home page", tools::draft_catalog())] {
        let all: usize = catalog.iter().map(weight).sum();
        let sent = tools::table(&catalog, &[], "");
        println!("== {kind}: {} tools, {all} tokens; the window's table with nothing named: {} tools, {} tokens", catalog.len(), sent.len(), sent.iter().map(weight).sum::<usize>());
        if groups_only {
            for group in tools::GROUPS {
                let held: Vec<&ToolDef> = catalog.iter().filter(|tool| group.tools.contains(&tool.name)).collect();
                println!("{:>6}  {} ({}): {} tools", held.iter().map(|tool| weight(tool)).sum::<usize>(), group.key, group.title, held.len());
            }
            continue;
        }
        let mut rows: Vec<(usize, &ToolDef)> = catalog.iter().map(|tool| (weight(tool), tool)).collect();
        rows.sort_by_key(|(weight, _)| std::cmp::Reverse(*weight));
        println!("{:>6} {:>6} {:>6}  {:<10} tool", "all", "words", "schema", "group");
        for (all, tool) in rows {
            let group = tools::group_of(tool.name).map_or("-", |group| group.key);
            println!("{all:>6} {:>6} {:>6}  {group:<10} {}{}", compact::text_tokens(tool.description), compact::tokens(&tool.input_schema), tool.name, if tool.writes { " (writes)" } else { "" });
        }
    }
}
