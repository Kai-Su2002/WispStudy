//! How many tokens the models on offer take in, so that nobody has to look it up and set it: a table of the makers' own
//! models (`contexts.tsv`), written from models.dev by the `contexts` example of `wisp_net` and shipped with the
//! program. Nothing is asked over the network for it. `compact::window` reads it for a model whose window the settings
//! leave to it; what a service itself says of its limit when it refuses a request goes before it (`told`).

use serde_json::Value;

const TABLE: &str = include_str!("contexts.tsv");

/// The services of models.dev the table is made from: those who make the models, each before the ones that only run
/// them (a name is taken from the first that has it).
const MAKERS: [&str; 15] = ["openai", "anthropic", "google", "xai", "deepseek", "moonshotai", "zhipuai", "zai", "minimax", "xiaomi", "stepfun", "mistral", "alibaba-cn", "alibaba", "volcengine"];

/// A window below this is no model a conversation is held with.
const LEAST: usize = 16_000;

/// A model's name as the table has it. Relays put the maker before it (`openai/gpt-4o`, `us.anthropic.claude-…`) and
/// say the same version with a dot or a dash (`claude-opus-5.5`); what comes after a colon or an at is the kind offered
/// or a date (`:free`, `@20251001`), read as one more part of the name.
fn plain(model: &str) -> String {
    let name = model.trim().to_lowercase();
    let name = name.rsplit('/').next().unwrap_or_default();
    let name = name.rsplit_once("anthropic.").map_or(name, |(_, rest)| rest);
    name.replace(['.', ':', '@', '_', ' '], "-")
}

/// Whether what a name has after a known one leaves it the same model: a date, or words of its own (`-2025-11-20`,
/// `-latest`, `-thinking`), and not the next number of its version, since a 5.4 says nothing of a 5.
fn same_model(rest: &str) -> bool {
    let Some(rest) = rest.strip_prefix('-') else { return rest.is_empty() };
    let first = rest.split('-').next().unwrap_or_default();
    !(first.len() < 4 && first.chars().all(|c| c.is_ascii_digit()))
}

/// The window the table has for a model: of the names it begins with, the longest.
pub fn known(model: &str) -> Option<usize> {
    let model = plain(model);
    let rows = TABLE.lines().filter(|line| !line.starts_with('#')).filter_map(|line| line.split_once('\t'));
    rows.filter(|(name, _)| model.strip_prefix(name).is_some_and(same_model)).max_by_key(|(name, _)| name.len()).and_then(|(_, window)| window.trim().parse().ok())
}

/// Whether a service runs where the person set it up, on this machine or one beside it: a model there has the window it
/// was started with, whatever it was made for, and may cut what is longer without a word. A model nobody can run at home
/// (`hosted`) is behind a relay even there.
pub fn at_home(base_url: &str) -> bool {
    let rest = base_url.trim().split_once("://").map_or(base_url.trim(), |(_, rest)| rest);
    let host = rest.split(['/', '?']).next().unwrap_or_default().to_lowercase();
    if host.starts_with("[::1]") { return true }
    let host = host.split(':').next().unwrap_or_default();
    if host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local") { return true }
    host.parse::<std::net::Ipv4Addr>().is_ok_and(|ip| ip.is_loopback() || ip.is_private() || ip.is_unspecified())
}

/// Whether a model is only to be had from its maker's service: its weights were never given out.
pub fn hosted(model: &str) -> bool {
    let model = plain(model);
    ["claude-", "gemini-", "grok-", "gpt-"].iter().any(|maker| model.starts_with(maker)) && !model.starts_with("gpt-oss")
}

/// The window a service names where it refuses a request as too long (`compact::context_exceeded`). Each has its own
/// sentence, with other numbers in it: what was sent, an error's code. Only the number after the words that announce the
/// limit is taken, and only one that could be a window.
pub fn told(error: &str) -> Option<usize> {
    const BEFORE: [&str; 14] = [
        "maximum context length is", "maximum context length of", "maximum prompt length is", "context window of", "context length of", "available context size", "maximum number of tokens allowed", "model token limit", "exceeds the limit of",
        "input length should be [1,", "context limit of", "tokens >", "上下文长度为", "上下文窗口为",
    ];
    let error = error.to_lowercase();
    BEFORE.iter().find_map(|words| {
        let rest = &error[error.find(words)? + words.len()..];
        // Nothing but a bracket, a colon or a space stands between the words and their number.
        let rest = rest.trim_start_matches([' ', '(', ':', '：', '=']);
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == ',').filter(char::is_ascii_digit).collect();
        digits.parse().ok().filter(|window| (4_000..=20_000_000).contains(window))
    })
}

/// The table's text out of models.dev's list (`https://models.dev/api.json`): the makers' models that answer in words and
/// can call tools, each with what it takes in (a service that keeps part of its window for the answer says so as `input`).
pub fn table(list: &Value) -> Result<String, String> {
    let mut rows: Vec<(String, usize)> = vec![];
    for maker in MAKERS {
        let models = list[maker]["models"].as_object().ok_or_else(|| format!("no models of {maker}"))?;
        for (name, model) in models {
            // With a maker before its name it is another's, run there.
            if name.contains('/') || model["tool_call"] != true { continue }
            let number = |key: &str| model["limit"][key].as_u64().filter(|n| *n > 0).map(|n| n as usize);
            let Some(window) = number("context") else { continue };
            let window = number("input").map_or(window, |input| input.min(window));
            let name = plain(name);
            if window >= LEAST && !rows.iter().any(|(had, _)| *had == name) { rows.push((name, window)) }
        }
    }
    rows.sort();
    let head = "# How many tokens a model takes in, by its name in lower case with dashes for dots.\n# Written by `cargo run -p wisp_net --example contexts` from https://models.dev/api.json; see contexts.rs.\n";
    Ok(rows.into_iter().fold(head.to_string(), |text, (name, window)| text + &format!("{name}\t{window}\n")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_model_is_known_by_the_names_it_goes_by() {
        for (model, window) in [
            ("gpt-4o", Some(128_000)),
            ("gpt-4o-2024-11-20", Some(128_000)),
            ("openai/GPT-5.6-sol", Some(922_000)),
            ("claude-opus-5-5", Some(1_000_000)),
            ("anthropic/claude-opus-5.5:thinking", Some(1_000_000)),
            ("us.anthropic.claude-haiku-4-5-20251001-v1:0", Some(200_000)),
            ("claude-haiku-4-5@20251001", Some(200_000)),
            ("deepseek-v4-pro", Some(1_048_576)),
            ("glm-5.1", Some(202_752)),
            ("glm-5-3-flash-260828", Some(1_000_000)),
            ("kimi-k2.6", Some(262_144)),
            // Another version than those in the table, and names that only look like one of them.
            ("glm-5.99", None),
            ("gpt-4oh", None),
            ("local-model", None),
            ("", None),
        ] {
            assert_eq!(known(model), window, "{model}");
        }
    }

    #[test]
    fn every_model_a_service_starts_with_is_known() {
        for preset in &crate::provider::PRESETS {
            for model in preset.models { assert!(known(model).is_some(), "{model}: run the `contexts` example of wisp_net") }
        }
    }

    #[test]
    fn a_service_at_home_is_told_from_one_far_away() {
        for url in ["http://localhost:11434/v1", "127.0.0.1:8080", "http://192.168.1.4:1234/v1", "http://10.0.0.2", "http://[::1]:11434/v1", "http://studio.local:1234/v1", "http://0.0.0.0:8000"] {
            assert!(at_home(url), "{url}");
        }
        for url in ["https://api.openai.com/v1", "https://localhost.example.com", "https://8.8.8.8/v1", "https://10.example.com", ""] {
            assert!(!at_home(url), "{url}");
        }
        assert!(hosted("claude/claude-haiku-5-5") && hosted("codex/gpt-6.1-sol"));
        assert!(!hosted("openai/gpt-oss-120b") && !hosted("qwen3:8b") && !hosted("deepseek-flash"));
    }

    #[test]
    fn a_refusal_says_the_window() {
        for (error, window) in [
            ("This model's maximum context length is 131072 tokens. However, you requested 140000 tokens", Some(131_072)),
            ("prompt is too long: 213042 tokens > 200000 maximum", Some(200_000)),
            ("The input token count (1200000) exceeds the maximum number of tokens allowed (1048576).", Some(1_048_576)),
            ("Your request exceeded model token limit: 262144 (requested: 300000)", Some(262_144)),
            ("Range of input length should be [1, 129024]", Some(129_024)),
            ("the request exceeds the available context size (8192 tokens), try increasing it", Some(8_192)),
            ("This model's maximum prompt length is 131,072 but the request contains 537812 tokens.", Some(131_072)),
            // No limit is named: what was sent, or an error's code, is none.
            ("Your input exceeds the context window of this model.", None),
            ("invalid params, context window exceeds limit (2013)", None),
            ("Input is too long for requested model. 140000 tokens", None),
        ] {
            assert_eq!(told(error), window, "{error}");
            assert!(crate::compact::context_exceeded(error), "{error}");
        }
    }

    #[test]
    fn the_table_is_the_makers_models() {
        let mut list = json!({});
        for maker in MAKERS { list[maker] = json!({ "models": {} }) }
        assert!(table(&json!({})).is_err());
        list["openai"]["models"] = json!({
            "gpt-5.9": { "tool_call": true, "limit": { "context": 400_000, "input": 272_000 } },
            "embed": { "tool_call": false, "limit": { "context": 64_000 } },
            "small": { "tool_call": true, "limit": { "context": 8_000 } },
        });
        list["alibaba"]["models"] = json!({
            "gpt-5.9": { "tool_call": true, "limit": { "context": 100_000 } },
            "kimi/kimi-k9": { "tool_call": true, "limit": { "context": 100_000 } },
        });
        let text = table(&list).unwrap();
        assert_eq!(text.lines().filter(|line| !line.starts_with('#')).collect::<Vec<_>>(), ["gpt-5-9\t272000"]);
    }
}
