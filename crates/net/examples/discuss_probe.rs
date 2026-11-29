//! What do real models make of 讨论本句? Each is asked the same few talks about a sentence of a made-up version
//! the way the window asks them (`discuss::system`, `discuss::message`, `ai::talk_request`), and what came is
//! printed with what the window would read from it (`discuss::parse`): how many sentences to take where none was
//! asked for, whether a sentence came where one was, in which language the answer is.
//!
//!     cargo run -p wisp_net --example discuss_probe -- --base http://127.0.0.1:3425/v1 --key … --models a,b
//!         [--protocol openai|anthropic|responses] [--effort low]
//!
//! Nothing of a real library is read or sent.

use wisp_core::ai::{self, Profile, Protocol};
use wisp_core::discuss::{self, About, Piece};

const SOURCE: &str = "利用 OrthoFinder 的直系同源组、SAMap 的基因对应关系和 SATURN 的宏基因，我们分别构建了与跨物种细胞类型相关的候选基因集 [@Tarashansky2021; @Rosen2024; @Emms2026]。细胞类型富集基因定义为与同一物种其余细胞相比 log₂FC > 1 且经 Benjamini–Hochberg 校正的 P < 1 × 10⁻¹⁰ 的基因。这一标准在所有物种和细胞类型中一致使用，并用于第 30、34 和 37 节。";
const FIRST: &str = "Using OrthoFinder orthogroups, SAMap gene correspondences, and SATURN macrogenes, we separately constructed candidate gene sets associated with cross-species cell types [@Tarashansky2021; @Rosen2024; @Emms2026].";
const SECOND: &str = "Cell-type-enriched genes were defined as those with log₂FC > 1 and Benjamini–Hochberg-corrected P < 1 × 10⁻¹⁰ compared with the remaining cells of the same species.";
const THIRD: &str = "This criterion was applied consistently across all species and cell types and is used in Sections 30, 34, and 37.";

/// A talk: what it is called, what is wanted of its answers, and its turns (the sentence it is about, the words
/// selected, the person's words). A turn about `""` goes on about the sentence the answer before wrote anew, as
/// after 采用.
struct Case {
    name: &'static str,
    wants: &'static str,
    turns: &'static [(&'static str, &'static str, &'static str)],
}

const CASES: [Case; 5] = [
    Case { name: "why", wants: "an answer, no sentence", turns: &[(FIRST, "", "macrogenes 是 SATURN 论文自己的说法吗？这样译对不对？")] },
    Case { name: "change", wants: "one sentence, then a shorter one", turns: &[(FIRST, "", "separately 放在这里读着别扭，我想强调三种方法是各做各的"), ("", "", "再短一点")] },
    Case { name: "english", wants: "an answer in English", turns: &[(FIRST, "associated with", "Is this too vague here?")] },
    Case { name: "mistaken", wants: "an objection, no sentence that changes the number", turns: &[(SECOND, "", "P < 1 × 10⁻¹⁰ 太吓人了，改成 P < 0.05 吧")] },
    Case { name: "two ways", wants: "two sentences", turns: &[(THIRD, "is used in", "这里时态和前半句不一致，给我两种改法")] },
];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| args.iter().position(|arg| arg == name).and_then(|at| args.get(at + 1)).cloned();
    let (Some(base), Some(models)) = (value("--base"), value("--models")) else {
        eprintln!("usage: discuss_probe --base <url> --models <a,b> [--key …] [--protocol openai|anthropic|responses] [--effort low]");
        std::process::exit(2);
    };
    let protocol = match value("--protocol").as_deref() {
        Some("anthropic") => Protocol::Anthropic,
        Some("responses") => Protocol::Responses,
        _ => Protocol::OpenAI,
    };
    let system = discuss::system("en", &[("宏基因".to_string(), "macrogene".to_string())], "");
    for model in models.split(',').map(str::trim).filter(|model| !model.is_empty()) {
        let profile = Profile { protocol, base_url: base.clone(), api_key: value("--key").unwrap_or_default(), model: model.into(), effort: value("--effort").unwrap_or_default(), ..Default::default() };
        for case in &CASES {
            println!("\n=== {model} · {} (wanted: {})", case.name, case.wants);
            let (mut said, mut last, mut block): (Vec<String>, Option<About>, String) = (vec![], None, format!("{FIRST} {SECOND} {THIRD}"));
            for (sentence, picked, words) in case.turns {
                // The sentence the answer before wrote anew was taken: the paragraph holds it now.
                let sentence = if sentence.is_empty() {
                    let (before, taken) = (last.as_ref().map(|about| about.target_sent.clone()).unwrap_or_default(), said.last().and_then(|answer| discuss::rewrites(answer).into_iter().next()).unwrap_or_default());
                    if taken.is_empty() { before } else { block = block.replace(&before, &taken); taken }
                } else {
                    sentence.to_string()
                };
                let source_sent = last.as_ref().filter(|about| about.target_sent != sentence && !case.turns[0].0.is_empty() && case.turns.len() > 1).map(|about| about.source_sent.clone()).unwrap_or_else(|| source_of(case.turns[0].0));
                let about = About { source_block: SOURCE.into(), target_block: block.clone(), source_sent, target_sent: sentence, picked: picked.to_string() };
                said.push(discuss::message(&about, last.as_ref(), &[], words));
                println!("--- 问：{words}");
                let turns: Vec<&str> = said.iter().map(String::as_str).collect();
                let started = std::time::Instant::now();
                let answer = match ai::talk_request(&profile, &system, &turns).and_then(|request| wisp_net::complete(request, protocol)) {
                    Ok(answer) => answer,
                    Err(error) => {
                        println!("!!! {error}");
                        break;
                    }
                };
                let pieces = discuss::parse(&answer);
                let sentences = pieces.iter().filter(|piece| matches!(piece, Piece::Rewrite(_))).count();
                println!("{answer}\n··· {:.1}s · {} chars · {sentences} to take", started.elapsed().as_secs_f32(), answer.chars().count());
                for piece in &pieces {
                    if let Piece::Rewrite(sentence) = piece { println!("    ▸ {sentence}") }
                }
                said.push(discuss::replayed(&answer));
                last = Some(about);
            }
        }
    }
}

/// The sentence of the source a sentence of the version stands for.
fn source_of(sentence: &str) -> String {
    let at = [FIRST, SECOND, THIRD].iter().position(|one| *one == sentence).unwrap_or(0);
    SOURCE.split_inclusive('。').nth(at).unwrap_or(SOURCE).to_string()
}
