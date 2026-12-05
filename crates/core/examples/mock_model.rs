//! A stand-in for a model service, for trying the assistant's tool loop
//! without an API key:
//!
//!     cargo run -p wisp_core --example mock_model -- 8787 [milliseconds] [window]
//!
//! Point a profile at it (协议 Anthropic, 地址 http://127.0.0.1:8787, any
//! key and model). It speaks the Claude Messages streaming format and always
//! plays the same parts. Asked for search queries by the guide (a request
//! without tools), it proposes two for PubMed. Asked to screen a paper, it
//! decides by one word; asked what a paper's custom fields should hold
//! (提取), it answers every field by its kind (a Select field's first
//! option, a Tags field's first usual value) and quotes the start of the
//! abstract; for a paper whose text says "Few-Shot" it gives a Select answer
//! that is none of the options and a quotation the paper does not hold;
//! asked by 写作 for the papers a text can cite (配引用) it hands each sentence back as its search words and then takes the first paper found for every sentence,
//! asked to translate, it hands the text back marked as translated. In a chat, asked a question, it calls `list_papers` and
//! `library_status`; given their results, it answers and cites the first
//! paper the search returned, saying how many pictures came with the
//! conversation (a question containing 「试试长回答」 adds a dozen
//! paragraphs, a list and a table; one containing 「试试画图」 adds Mermaid diagrams (one a timeline wider than the column), the last of them wrong); one containing 「试试公式」 adds formulas, alone and among words, one wider than the column and one KaTeX cannot read. A question containing 「试试撤销」 makes it call
//! `undo_import` instead, a tool the window asks the person about first;
//! one containing 「试试连接器」 makes it call the first tool of a connector
//! (a name with `__`) that the request offers;
//! one containing 「试试运行代码」 makes it call `execute_code` with a few lines of Python, when the request
//! offers that tool (the plugin is switched on);
//! one containing 「试试整理」 makes it call `organise_papers` for the first
//! two papers, whose changes the window lists before it asks; one containing
//! 「建成一个文献库」 (the home page's start 从 Word 建文献库) calls `import_docx_references`
//! on the Word file it came with, without the network, and then `offer_action` with a card of 建成文献库; a question containing
//! 「试试卡片」 ends in a card of 去筛选, 查找开放全文 and a reply labelled by its whole sentence, which wraps. In the
//! conversation that writes a manuscript (助手写) it calls `edit_section`
//! and puts a paragraph citing the first paper at the end of the section on
//! show; asked there to 「试试大纲」, it calls `set_outline` with three sections,
//! and asked to 「试试整节」 it calls `write_section` with one sentence for the
//! whole of the section on show (a section with words would lose most of them:
//! what the window asks about even there).
//! Asked to review a section of the manuscript (批注), it proposes a change
//! to the first sentence, remarks on the start of the second paragraph, and
//! makes one remark on words the manuscript does not have, which is dropped.
//! Asked about a sentence of a version (讨论本句), it streams an answer with the
//! sentence written anew, one word changed, between `<rewrite>` tags; asked
//! why (「为什么」, "why"), an answer in words alone.
//! Asked to work on a paragraph of the manuscript (写作), it streams the
//! paragraph back in pieces with a few words changed (a translation is
//! marked as one), so the result card and its marks can be watched.
//! Asked for a picture (生图) through any of the three interfaces (the
//! Images API, Gemini's own, chat completions), it draws one of the shape
//! asked for, coloured by the description, and answers the way that
//! interface does; a description containing 「试试失败」 is refused. Asked
//! the way a model that judges is asked (a System One request: a state
//! and questions), it answers every choice question with probabilities: for
//! a screening it is sure of a paper that mentions Arabidopsis, torn about
//! one that mentions a root, and sure the rest have nothing to do with it.
//! Sent a file to read (文字识别, `POST /v1/tools/ocr`: a form with a `purpose`), it answers as DeepSeek's OCR
//! does, line breaks first: a page for every page the file says it has (two at the least), written as the
//! service writes one (Markdown headings, units as formulas, a table as HTML, a paragraph cut in two); a file
//! whose name contains `fail` gets the failure that comes with 200.
//!
//! Requests are answered side by side, each after the given number of
//! milliseconds (none by default), so a run of several screening requests
//! can be watched. Every request is printed with its model and thinking
//! setting, which shows what each task was sent with. Given a window, a chat's request of more tokens than that
//! (`compact::tokens`) is refused as Claude refuses one, as a relay does that allows less than the model takes in.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

/// The request body, whichever way its length is announced.
fn body(stream: &mut TcpStream) -> String {
    let mut received = vec![];
    let mut buffer = [0u8; 8192];
    loop {
        let n = stream.read(&mut buffer).unwrap_or(0);
        received.extend_from_slice(&buffer[..n]);
        let text = String::from_utf8_lossy(&received).to_string();
        if let Some(end) = text.find("\r\n\r\n") {
            let head = text[..end].to_lowercase();
            let length: usize = head.lines().find_map(|l| l.strip_prefix("content-length:").and_then(|v| v.trim().parse().ok())).unwrap_or(0);
            let done = if head.contains("transfer-encoding: chunked") { text.ends_with("0\r\n\r\n") } else { received.len() >= end + 4 + length };
            if done { return text[end + 4..].to_string() }
        }
        if n == 0 { return text }
    }
}

/// A text as a JSON string.
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

fn event(value: &str) -> String {
    format!("data: {value}\n\n")
}

/// The label of the first paper in the tool results, as the app wrote it: `\"label\":\"P1\"`.
fn first_label(body: &str) -> String {
    let marker = "\\\"label\\\":\\\"";
    body.find(marker).map(|at| body[at + marker.len()..].chars().take_while(|c| c.is_ascii_alphanumeric()).collect()).unwrap_or_else(|| "P1".into())
}

/// The string, object or number after `"name":` in the request, as it was sent.
fn sent(request: &str, name: &str) -> String {
    let Some(at) = request.find(&format!("\"{name}\":")) else { return "-".into() };
    let rest = &request[at + name.len() + 3..];
    let end = if rest.starts_with('{') { rest.find('}').map_or(rest.len(), |end| end + 1) } else { rest.find([',', '}']).unwrap_or(rest.len()) };
    rest[..end].to_string()
}

/// A PNG of the given size: a soft gradient with rings on it, its colours taken from `seed`.
fn png(width: u32, height: u32, seed: u32) -> Vec<u8> {
    let tint = |shift: u32| 96. + ((seed >> shift) & 0x7f) as f32;
    let (red, green, blue) = (tint(0), tint(7), tint(14));
    let mut raw = Vec::with_capacity((width * height * 3 + height) as usize);
    for y in 0..height {
        raw.push(0);
        for x in 0..width {
            let (fx, fy) = (x as f32 / width as f32, y as f32 / height as f32);
            let ring = (((fx - 0.5).hypot(fy - 0.5) * 18.).sin() * 0.5 + 0.5) * 0.25 + 0.75;
            for (channel, slope) in [(red, fx), (green, fy), (blue, 1. - fx)] {
                raw.push(((channel * (0.6 + 0.4 * slope) + 40.) * ring).min(255.) as u8);
            }
        }
    }
    let mut packer = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    packer.write_all(&raw).unwrap();
    let packed = packer.finish().unwrap();
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        out.extend((data.len() as u32).to_be_bytes());
        let mut crc = flate2::Crc::new();
        crc.update(kind);
        crc.update(data);
        out.extend(kind);
        out.extend(data);
        out.extend(crc.sum().to_be_bytes());
    };
    let mut header = vec![];
    header.extend(width.to_be_bytes());
    header.extend(height.to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    chunk(b"IHDR", &header);
    chunk(b"IDAT", &packed);
    chunk(b"IEND", &[]);
    out
}

/// The answer to a request for a picture, as its interface gives it; `None` for a request that asks for words.
fn picture(request: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(request).ok()?;
    let (images, gemini, chat) = (value["prompt"].is_string(), value["generationConfig"]["responseModalities"].is_array(), value["modalities"].is_array());
    if !images && !gemini && !chat { return None }
    let prompt = value["prompt"].as_str().or(value["contents"][0]["parts"][0]["text"].as_str()).or(value["messages"][0]["content"].as_str()).unwrap_or("");
    println!("picture: model {} for {:?}", value["model"].as_str().unwrap_or("(in the address)"), prompt.chars().take(40).collect::<String>());
    if prompt.contains("试试失败") {
        let body = r#"{"error":{"message":"（假模型）这个描述画不了。"}}"#;
        return Some(format!("HTTP/1.1 400 Bad Request\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()));
    }
    let shape = value["size"].as_str().map(|size| size.split_once('x').map_or((1., 1.), |(w, h)| (w.parse().unwrap_or(1.), h.parse().unwrap_or(1.)))).or_else(|| {
        let ratio = value["generationConfig"]["imageConfig"]["aspectRatio"].as_str().or(value["image_config"]["aspect_ratio"].as_str())?;
        ratio.split_once(':').map(|(w, h)| (w.parse().unwrap_or(1.), h.parse().unwrap_or(1.)))
    });
    let (w, h): (f32, f32) = shape.unwrap_or((1., 1.));
    let (width, height) = if w > h { (720, (720. * h / w) as u32) } else { ((720. * w / h) as u32, 720) };
    let seed = prompt.bytes().fold(2166136261u32, |hash, byte| (hash ^ byte as u32).wrapping_mul(16777619));
    let data = wisp_core::ai::base64(&png(width, height, seed));
    let body = if images {
        serde_json::json!({"created": 0, "data": [{"b64_json": data}]})
    } else if gemini {
        serde_json::json!({"candidates": [{"content": {"role": "model", "parts": [{"text": "（假模型）画好了。"}, {"inlineData": {"mimeType": "image/png", "data": data}}]}}]})
    } else {
        serde_json::json!({"choices": [{"message": {"role": "assistant", "content": "（假模型）画好了。", "images": [{"type": "image_url", "image_url": {"url": format!("data:image/png;base64,{data}")}}]}}]})
    }
    .to_string();
    Some(format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()))
}

/// The answer to a request for speech (朗读, `POST /v1/tools/tts`): a soft tone in 16-bit PCM at 24 kHz, a
/// twentieth of a second per character, its pitch by the voice; `None` for any other request.
fn speech(request: &str) -> Option<String> {
    // Only the body is at hand: a request for speech is known by its voice and its format.
    let value: serde_json::Value = serde_json::from_str(request).ok()?;
    if value.get("voice_id").is_none() || value["format"] != "pcm" { return None }
    let text = value["text"].as_str().unwrap_or("");
    println!("speech: voice {} for {:?}", value["voice_id"].as_str().unwrap_or("(none)"), text.chars().take(160).collect::<String>());
    if text.contains("试试失败") {
        let body = r#"{"error":{"message":"Content Exists Risk"}}"#;
        return Some(format!("HTTP/1.1 400 Bad Request\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()));
    }
    let pitch = if value["voice_id"] == "tide" { 220. } else { 330. };
    let samples = (text.chars().count() * 1200).min(24_000 * 60);
    // Latin-1 so each byte stays one char of the reply; written back as bytes by `answer`.
    let sound: String = (0..samples).flat_map(|n| (((n as f32 * pitch * std::f32::consts::TAU / 24_000.).sin() * 3000.) as i16).to_le_bytes()).map(char::from).collect();
    Some(format!("HTTP/1.1 200 OK\r\ncontent-type: application/octet-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{sound}", samples * 2))
}

/// The answer to a file sent to be read (文字识别, `POST /v1/tools/ocr`); `None` for any other request.
fn recognition(request: &str) -> Option<String> {
    // Only the body is at hand: a file to read is a form that names a purpose.
    if !request.starts_with("--") || !request.contains("name=\"purpose\"") { return None }
    let name = request.split("filename=\"").nth(1).and_then(|rest| rest.split('"').next()).unwrap_or("");
    // A page object says `/Type /Page`, or `/Type/Page` as a file written anew (lopdf: pages sent again) has it.
    let pages = request.match_indices("/Type").filter(|(at, _)| { let rest = request[at + 5..].trim_start(); rest.starts_with("/Page") && !rest.starts_with("/Pages") }).count().max(2);
    println!("ocr: {name}, {pages} pages, {} bytes", request.len());
    let body = if name.contains("fail") {
        "\n\n{\"error\": {\"message\": \"OCR did not finish in time\", \"type\": \"gateway_timeout_error\", \"param\": null, \"code\": \"gateway_timeout_error\"}}".to_string()
    } else {
        // As the service writes a page (seen with a real key): Markdown headings, every figure with a unit a formula, a table as HTML.
        let first = "# A scanned paper\\n\\nA. Author and B. Author\\n\\n## Abstract\\n\\nRoot hairs were $2.4$ times longer on $10\\\\ \\\\mu\\\\text{M}$ phosphate.\\n\\n### 1. Introduction\\n\\nRoot hairs lengthen under low phosphate, as the mock engine reads off this page. Earlier work measured the same response in seedlings, and the timing of that response has rarely been followed in single\\n\\nseedlings over several days.\\n\\n### 2. Methods\\n\\nSeedlings were grown on plates at $22\\\\ ^\\\\circ\\\\text{C}$ for seven days and imaged every hour.\\n\\n<table border=1><tr><td>Medium</td><td>Length (μm)</td></tr><tr><td>1 mM phosphate</td><td>312 ± 28</td></tr></table>";
        let listed: Vec<String> = (0..pages).map(|index| format!("{{\"index\": {index}, \"text\": \"{}\", \"finish_reason\": \"stop\"}}", if index == 0 { first.to_string() } else { format!("### 3. Results\\n\\nPage {} of the scan shows that root hairs were longer in every replicate.", index + 1) })).collect();
        format!("\n\n{{\"id\": \"ocr-mock\", \"object\": \"ocr.result\", \"created\": 0, \"purpose\": \"text_recognition\", \"page_count\": {pages}, \"pages\": [{}], \"usage\": {{\"input_tokens\": 0, \"output_tokens\": 0, \"total_tokens\": 0}}}}", listed.join(", "))
    };
    Some(format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()))
}

/// The answer to a System One request (a state and typed questions); `None` for any other request.
fn judgement(request: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(request).ok()?;
    let questions = value["questions"].as_object()?;
    // What is judged is the paper; the topic it is judged against is said beside it.
    let state = if value["state"]["paper"].is_object() { value["state"]["paper"].to_string() } else { value["state"].to_string() };
    println!("judge: model {} with {} question(s)", value["model"].as_str().unwrap_or(""), questions.len());
    let mut answers = serde_json::Map::new();
    for (name, question) in questions {
        let options: Vec<String> = question["criteria"].as_object().map(|options| options.keys().cloned().collect()).unwrap_or_default();
        let answer = match question["type"].as_str().unwrap_or("") {
            "choice" => {
                // The shares for include and irrelevant; any other set of options gets its first.
                let shares = if state.contains("rabidopsis") { [0.94, 0.06] } else if state.to_lowercase().contains("root") { [0.45, 0.55] } else { [0.05, 0.95] };
                let share = |option: &str, at: usize| match option { "include" => shares[0], "irrelevant" => shares[1], _ => if at == 0 { 0.9 } else { 0.1 / (options.len().max(2) - 1) as f64 } };
                let probabilities: serde_json::Map<String, serde_json::Value> = options.iter().enumerate().map(|(at, option)| (option.clone(), serde_json::json!(share(option, at)))).collect();
                let (choice, top) = options.iter().enumerate().map(|(at, option)| (option.clone(), share(option, at))).fold((String::new(), -1.), |best, next| if next.1 > best.1 { next } else { best });
                // Sure when one answer has nearly all of it, as the real one's confidence is.
                serde_json::json!({"type": "choice", "choice": choice, "confidence": ((top - 0.5) / 0.5f64).max(0.05), "probabilities": probabilities})
            }
            "noul" => serde_json::json!({"type": "noul", "noul": if state.contains("rabidopsis") { 0.95 } else { 0.1 }}),
            _ => serde_json::json!({"type": "score", "score": 1.0, "confidence": 0.5, "legend": {}, "probabilities": {}}),
        };
        answers.insert(name.clone(), answer);
    }
    let body = serde_json::json!({"model": "jev-mock", "answers": answers, "usage": {"input_tokens": state.len() / 4, "output_tokens": 1}}).to_string();
    Some(format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()))
}

/// What 探索 is answered: ideas with queries Europe PMC has records for, each named apart from those there are; of
/// an idea's hits the first, with words of its abstract as the sentence, and (when asked) an idea it opens.
fn exploring(request: &str) -> String {
    let asked: serde_json::Value = serde_json::from_str(request).unwrap_or_default();
    let last = &asked["messages"].as_array().and_then(|messages| messages.last()).map(|message| message["content"].clone()).unwrap_or_default();
    let prompt = last.as_str().map(String::from).unwrap_or_else(|| last.as_array().into_iter().flatten().filter_map(|block| block["text"].as_str()).collect::<Vec<_>>().join("\n"));
    const QUERIES: [&str; 5] = ["root hair AND auxin", "soil compaction AND root", "cell wall AND root growth", "drought AND root architecture", "nitrate AND lateral root"];
    let idea = |title: String, n: usize| serde_json::json!({"title": title, "statement": "（假模型）用现成的材料做一组对照，预期看到差别。", "queries": [{"source": "europepmc", "query": QUERIES[n % QUERIES.len()]}]});
    // How many ideas there are already, by the list the question gives: a new one is named past them.
    let have = prompt.matches("\n- ").count();
    if prompt.contains("就这个方向提出") {
        let wanted = prompt.split("提出 ").nth(1).and_then(|rest| rest.split(' ').next()).and_then(|n| n.parse::<usize>().ok()).unwrap_or(4);
        return serde_json::json!({"ideas": (0..wanted).map(|n| idea(format!("假思路 {}", n + 1), n)).collect::<Vec<_>>()}).to_string();
    }
    if prompt.contains("再提出 1 个研究思路") { return serde_json::json!({"ideas": [idea(format!("另起的假思路 {}", have + 1), have)]}).to_string() }
    if prompt.contains("为这个思路写检索式") { return serde_json::json!({"queries": [{"source": "europepmc", "query": QUERIES[have % QUERIES.len()]}]}).to_string() }
    if prompt.contains("的全文") { return serde_json::json!({"open": [], "evidence": [], "children": [], "status": "alive", "verdict": "（假模型）全文没有做这个思路。"}).to_string() }
    // The first hit's abstract is the line after its title: its first words are the sentence.
    let quote: String = prompt.split("\n[1] ").nth(1).and_then(|rest| rest.lines().nth(1)).map(|line| line.split(' ').take(8).collect::<Vec<_>>().join(" ")).unwrap_or_default();
    let children = if prompt.contains("children") { vec![serde_json::json!({"title": format!("引出的假思路 {}", have + 1), "statement": "（假模型）换一种材料再做一次。", "from": 1, "quote": quote, "reach": if have.is_multiple_of(3) { "far" } else { "near" }, "queries": [{"source": "europepmc", "query": QUERIES[have % QUERIES.len()]}]})] } else { vec![] };
    serde_json::json!({"papers": [{"n": 1, "role": "gap", "quote": quote, "note": "（假模型）文中说这一点还没有人看过。"}], "status": "alive", "verdict": "（假模型）还值得做，见 [1]。", "children": children}).to_string()
}

fn main() {
    let port = std::env::args().nth(1).unwrap_or_else(|| "8787".into());
    let delay: u64 = std::env::args().nth(2).and_then(|ms| ms.parse().ok()).unwrap_or(0);
    let window: usize = std::env::args().nth(3).and_then(|tokens| tokens.parse().ok()).unwrap_or(usize::MAX);
    let listener = TcpListener::bind(format!("127.0.0.1:{port}")).expect("bind");
    println!("mock model on http://127.0.0.1:{port}");
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        std::thread::spawn(move || answer(stream, delay, window));
    }
}

fn answer(mut stream: TcpStream, delay: u64, window: usize) {
    {
        let request = body(&mut stream);
        if let Some(reply) = speech(&request) {
            std::thread::sleep(std::time::Duration::from_millis(delay));
            // The sound's bytes went into chars one for one; they go out as those bytes again.
            let (head, sound) = reply.split_once("\r\n\r\n").unwrap_or((&reply, ""));
            let mut bytes = format!("{head}\r\n\r\n").into_bytes();
            bytes.extend(sound.chars().map(|c| c as u32 as u8));
            let _ = stream.write_all(&bytes);
            return;
        }
        if let Some(reply) = recognition(&request).or_else(|| judgement(&request)).or_else(|| picture(&request)) {
            std::thread::sleep(std::time::Duration::from_millis(delay));
            let _ = stream.write_all(reply.as_bytes());
            return;
        }
        let kind = if request.contains("图片库助手") { "figure" } else if request.contains("文献检索助手") { "search words for citations" } else if request.contains("只能从给出的候选里选") { "papers to cite" } else if request.contains("核对引用出处") { "passages cited" } else if request.contains("审稿助手") { "review of a section" } else if request.contains("学术写作助手") { "write" } else if request.contains("文献筛选助手") { "screen" } else if request.contains("文献信息提取助手") { "extract" } else if request.contains("写作检索词助手") { "search words" } else if request.contains("翻译助手") { "translate" } else if request.contains("\"tools\"") { "chat" } else { "queries" };
        println!("{kind}: model {} thinking {} output_config {}", sent(&request, "model"), sent(&request, "thinking"), sent(&request, "output_config"));
        std::thread::sleep(std::time::Duration::from_millis(delay));
        if kind == "chat" && window < usize::MAX {
            let held = serde_json::from_str(&request).map_or(0, |request| wisp_core::compact::tokens(&request));
            println!("  {held} tokens of {window}");
            if held > window {
                let body = format!(r#"{{"type":"error","error":{{"type":"invalid_request_error","message":"prompt is too long: {held} tokens > {window} maximum"}}}}"#);
                let _ = stream.write_all(format!("HTTP/1.1 400 Bad Request\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).as_bytes());
                return;
            }
        }
        // The last message decides the step: tool results get the answer, a question gets the calls.
        let answered = request.rfind("\"tool_result\"").is_some_and(|at| request.rfind("\"role\":\"user\"").is_some_and(|user| user < at));
        let mut events = String::new();
        if request.contains("图片库助手") {
            // The figure library asking about a picture: a legend with its number, tags, or a reading of it.
            let reply = if request.contains("只输出标签") { "示意图, 流程图, 配色" } else if request.contains("解读") { "（假模型的解读）这张图用流程示意说明方法的步骤，配色克制，可以借鉴它的排版。" } else { "Fig. 9\n\n（假模型的图注）A schematic of the method. a, Steps. b, Setup." };
            events.push_str(&event(r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#));
            events.push_str(&event(&format!(r#"{{"type":"content_block_delta","index":0,"delta":{{"type":"text_delta","text":{}}}}}"#, quoted(reply).replace('\n', "\\n"))));
            events.push_str(&event(r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"}}"#));
        } else if request.contains("文献检索助手") || request.contains("只能从给出的候选里选") {
            // 配引用. Asked for search words, it hands each numbered sentence back as its own words (it knows no other language);
            // asked which of the papers found bear the sentences out, it takes the first candidate of every sentence that has one
            // (for a sentence containing 「试试转述」 it says that candidate only restates it).
            let value: serde_json::Value = serde_json::from_str(&request).unwrap_or_default();
            let message = value["messages"][0]["content"].as_str().unwrap_or("").to_string();
            let reply = if request.contains("文献检索助手") {
                message
            } else {
                let mut chosen = vec![];
                for part in message.split("\n句 ").skip(1) {
                    let number: usize = part.chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0);
                    let key: String = part.split("\n  - [").nth(1).unwrap_or("").chars().take_while(|c| *c != ']').collect();
                    if number == 0 || key.is_empty() { continue }
                    let sentence = part.lines().next().unwrap_or("");
                    chosen.push(if sentence.contains("试试转述") { serde_json::json!({"sentence": number, "restates": [key]}) } else { serde_json::json!({"sentence": number, "cite": [{"key": key, "role": "source", "why": "（假模型）它的原句说的是这件事。"}]}) });
                }
                serde_json::Value::Array(chosen).to_string()
            };
            events.push_str(&event(r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#));
            events.push_str(&event(&format!(r#"{{"type":"content_block_delta","index":0,"delta":{{"type":"text_delta","text":{}}}}}"#, serde_json::Value::String(reply))));
            events.push_str(&event(r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"}}"#));
        } else if request.contains("核对引用出处") {
            // 出处. Asked which sentence of a paper each citation rests on, it takes the first one offered;
            // for a citing sentence that says 「试试没有」 it finds none.
            let value: serde_json::Value = serde_json::from_str(&request).unwrap_or_default();
            let message = value["messages"][0]["content"].as_str().unwrap_or("").to_string();
            let mut chosen = vec![];
            for part in message.split("\n引用 ").skip(1) {
                let number: usize = part.chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0);
                if number == 0 || !part.contains("\n所引文献：") { continue }
                let none = part.lines().next().unwrap_or("").contains("试试没有");
                chosen.push(if none { serde_json::json!({"cite": number, "passage": 0, "why": "（假模型）给出的原文说的都是别的事。"}) } else { serde_json::json!({"cite": number, "passage": 1, "why": "（假模型）这句原文说的是这件事。"}) });
            }
            let reply = serde_json::Value::Array(chosen).to_string();
            events.push_str(&event(r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#));
            events.push_str(&event(&format!(r#"{{"type":"content_block_delta","index":0,"delta":{{"type":"text_delta","text":{}}}}}"#, serde_json::Value::String(reply))));
            events.push_str(&event(r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"}}"#));
        } else if request.contains("审稿助手") {
            // A review of a section of the manuscript (批注): it proposes a change to the first sentence, and remarks on the start of the second paragraph.
            let value: serde_json::Value = serde_json::from_str(&request).unwrap_or_default();
            let message = value["messages"][0]["content"].as_str().unwrap_or("").to_string();
            let text = message.split("\n稿件：\n").nth(1).unwrap_or("").trim();
            let mut paragraphs = text.lines().map(str::trim).filter(|line| !line.is_empty());
            let first = paragraphs.next().unwrap_or("");
            let sentence: String = first.char_indices().find(|(_, c)| ['.', '。', '；', ';'].contains(c)).map_or(first, |(at, c)| &first[..at + c.len_utf8()]).to_string();
            let mut remarks = vec![serde_json::json!({"quote": sentence, "comment": "（假模型）这一句可以更具体，补了半句。", "replacement": format!("{sentence}（假模型补充的内容）")})];
            if let Some(second) = paragraphs.next() { remarks.push(serde_json::json!({"quote": second.chars().take(10).collect::<String>(), "comment": "（假模型）这里需要一条引用。", "replacement": ""})) }
            remarks.push(serde_json::json!({"quote": "a sentence the manuscript does not have", "comment": "（假模型）引的原文不在稿件里。", "replacement": ""}));
            events.push_str(&event(r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#));
            events.push_str(&event(&format!(r#"{{"type":"content_block_delta","index":0,"delta":{{"type":"text_delta","text":{}}}}}"#, quoted(&serde_json::Value::Array(remarks).to_string()))));
            events.push_str(&event(r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"}}"#));
        } else if request.contains("翻译的审校搭档") {
            // 讨论本句: the sentence talked over is the last one a turn named. Asked why (「为什么」, "why"), it answers in
            // words alone; asked anything else, it also writes the sentence anew with one word changed, in pieces.
            let value: serde_json::Value = serde_json::from_str(&request).unwrap_or_default();
            let turns: Vec<String> = value["messages"].as_array().map(|all| all.iter().filter(|m| m["role"] == "user").filter_map(|m| m["content"].as_str().map(str::to_string)).collect()).unwrap_or_default();
            let sentence = turns.iter().rev().find_map(|turn| turn.split("的译句】\n").nth(1).map(|rest| rest.split("\n\n").next().unwrap_or("").trim().to_string())).unwrap_or_default();
            let asked = turns.last().cloned().unwrap_or_default();
            let words = asked.rsplit("\n\n").find(|part| !part.starts_with("(Reply")).unwrap_or("").to_string();
            let reply = if words.contains("为什么") || words.to_lowercase().contains("why") {
                "（假模型）这样译没有问题，不用改：原句的意思都在，**术语**也照术语表写了。".to_string()
            } else {
                let anew = if sentence.contains(" and ") { sentence.replacen(" and ", " as well as ", 1) } else { format!("Indeed, {sentence}") };
                format!("（假模型）可以把一处连接词换掉，读起来更顺：\n\n<rewrite>{anew}</rewrite>\n\n别的地方没有动。")
            };
            events.push_str(&event(r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#));
            let chars: Vec<char> = reply.chars().collect();
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n");
            let _ = stream.write_all(events.as_bytes());
            for piece in chars.chunks(12) {
                let piece: String = piece.iter().collect();
                let _ = stream.write_all(event(&format!(r#"{{"type":"content_block_delta","index":0,"delta":{{"type":"text_delta","text":{}}}}}"#, quoted(&piece).replace('\n', "\\n"))).as_bytes());
                let _ = stream.flush();
                std::thread::sleep(std::time::Duration::from_millis(60));
            }
            let _ = stream.write_all(event(r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"}}"#).as_bytes());
            return;
        } else if request.contains("学术写作助手") {
            // The paragraph is the message's last block; the rewrite marks itself as one.
            let value: serde_json::Value = serde_json::from_str(&request).unwrap_or_default();
            let message = value["messages"][0]["content"].as_str().unwrap_or("").to_string();
            let paragraph = message.rsplit("\n\n").next().unwrap_or("").trim().trim_start_matches("要改写的段落：\n").to_string();
            let reply = if message.contains("译成") { format!("(mock translation) {paragraph}") } else { paragraph.replacen(" is ", " remains ", 1).replacen(" very ", " ", 1) + " (mock edit)" };
            events.push_str(&event(r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#));
            let mut sent = 0;
            let chars: Vec<char> = reply.chars().collect();
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n");
            let _ = stream.write_all(events.as_bytes());
            while sent < chars.len() {
                let piece: String = chars[sent..(sent + 12).min(chars.len())].iter().collect();
                sent += 12;
                let _ = stream.write_all(event(&format!(r#"{{"type":"content_block_delta","index":0,"delta":{{"type":"text_delta","text":{}}}}}"#, quoted(&piece))).as_bytes());
                let _ = stream.flush();
                std::thread::sleep(std::time::Duration::from_millis(60));
            }
            let _ = stream.write_all(event(r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"}}"#).as_bytes());
            return;
        } else if request.contains("文献筛选方法的顾问") {
            // 归纳: the goal written anew and three groups of words, two of them against.
            let reply = r#"{"criteria": "只收对植物的根做单细胞或单核转录组测序的原始研究；综述不收，只做整体（bulk）转录组或研究其他器官的也不收。", "why": "（假模型）已纳入的都是根的单细胞图谱，排除的是综述和其他器官的整体转录组。", "rules": [{"words": ["single-cell", "scRNA-seq", "single cell RNA sequencing"], "keeps": true, "why": "核心方法的几种写法"}, {"words": ["review", "summarises"], "keeps": false, "why": "综述不收"}, {"words": ["bulk transcriptome", "whole organs"], "keeps": false, "why": "不是单细胞"}]}"#;
            events.push_str(&event(r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#));
            events.push_str(&event(&format!(r#"{{"type":"content_block_delta","index":0,"delta":{{"type":"text_delta","text":{}}}}}"#, quoted(reply))));
            events.push_str(&event(r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"}}"#));
        } else if request.contains("文献筛选助手") {
            // A screening request: the verdict turns on one word, and the excerpt is the start of the abstract.
            let quote: String = request.split("摘要：").nth(1).map(|rest| rest.chars().take_while(|c| *c != '\\' && *c != '"').take(90).collect()).unwrap_or_default();
            let (verdict, reason, confidence) = if request.contains("rabidopsis") { ("include", "（假模型）文中提到拟南芥，按主题收录。", 0.9) } else if quote.is_empty() { ("uncertain", "（假模型）没有摘要可读。", 0.3) } else { ("irrelevant", "（假模型）文中没有提到拟南芥。", 0.7) };
            let reply = format!(r#"{{"verdict": "{verdict}", "reason": "{reason}", "excerpt": "{}", "confidence": {confidence}}}"#, quote.trim());
            events.push_str(&event(r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#));
            events.push_str(&event(&format!(r#"{{"type":"content_block_delta","index":0,"delta":{{"type":"text_delta","text":{}}}}}"#, quoted(&reply))));
            events.push_str(&event(r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"}}"#));
        } else if request.contains("文献信息提取助手") {
            // 提取: one answer per field asked about, read off the line that names it (`F2 方法（单选） 选项：a | b`).
            let value: serde_json::Value = serde_json::from_str(&request).unwrap_or_default();
            let message = value["messages"][0]["content"].as_str().unwrap_or("").to_string();
            let quote: String = message.split("摘要：").nth(1).map(|rest| rest.chars().take_while(|c| *c != '\n').take(90).collect()).unwrap_or_default();
            let odd = message.contains("Few-Shot");
            let mut reply = serde_json::Map::new();
            for line in message.lines().take_while(|line| !line.starts_with("## 文献")) {
                let Some((number, rest)) = line.split_once(' ').filter(|(number, _)| number.starts_with('F') && number[1..].parse::<usize>().is_ok()) else { continue };
                let name = rest.split('（').next().unwrap_or("");
                let answer = if rest.contains("（单选）") {
                    let first = rest.split("选项：").nth(1).and_then(|options| options.split(" | ").next()).unwrap_or("").trim();
                    if odd { serde_json::json!("其他方法") } else { serde_json::json!(first) }
                } else if rest.contains("（多值）") {
                    let usual = rest.split("常用取值：").nth(1).and_then(|values| values.split('、').next()).unwrap_or("Arabidopsis thaliana").trim();
                    if odd { serde_json::json!(["Homo sapiens", "Mus musculus"]) } else { serde_json::json!([usual]) }
                } else {
                    serde_json::json!(format!("（假模型）{name}：这篇文献的发现写在摘要的第一句里。"))
                };
                let excerpt = if odd && rest.contains("（文本）") { "This sentence is not in the paper." } else { quote.trim() };
                reply.insert(number.to_string(), serde_json::json!({"value": answer, "excerpt": excerpt}));
            }
            events.push_str(&event(r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#));
            events.push_str(&event(&serde_json::json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": serde_json::Value::Object(reply).to_string()}}).to_string()));
            events.push_str(&event(r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"}}"#));
        } else if request.contains("为一个方向找值得做的研究思路") {
            // 探索 (`explore::SYSTEM`): the first ideas, one more, an idea's queries, its abstracts read, a full text read.
            events.push_str(&event(r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#));
            events.push_str(&event(&format!(r#"{{"type":"content_block_delta","index":0,"delta":{{"type":"text_delta","text":{}}}}}"#, quoted(&exploring(&request)))));
            events.push_str(&event(r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"}}"#));
        } else if request.contains("写作检索词助手") {
            // 写作 asking for groups of search words: five, whatever was written, two kinds of them twice, as models give them.
            events.push_str(&event(r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#));
            events.push_str(&event(&format!(r#"{{"type":"content_block_delta","index":0,"delta":{{"type":"text_delta","text":{}}}}}"#, quoted("内容：root soil compaction cell\n内容：penetration resistance root elongation\n论述：remains unclear little is known poorly understood\n说法：mechanical impedance hard soil\n说法：soil strength bulk density").replace('\n', "\\n"))));
            events.push_str(&event(r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"}}"#));
        } else if request.contains("翻译助手") {
            // A translation request: the start of the text comes back, marked as translated.
            let source: String = request.rsplit("\"content\":\"").next().map(|rest| rest.chars().take_while(|c| *c != '\\' && *c != '"').take(60).collect()).unwrap_or_default();
            events.push_str(&event(r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#));
            events.push_str(&event(&format!(r#"{{"type":"content_block_delta","index":0,"delta":{{"type":"text_delta","text":{}}}}}"#, quoted(&format!("（假模型的译文）{}", source.trim())))));
            events.push_str(&event(r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"}}"#));
        } else if !request.contains("\"tools\"") {
            // A request without tools is the guide asking for search queries: two for PubMed, as JSON in the text.
            let reply = r#"[{"source": "pubmed", "query": "(\"single cell\"[Title/Abstract] OR \"single-cell\"[Title/Abstract]) AND root[Title/Abstract] AND Arabidopsis[Title/Abstract]", "why": "宽：单细胞加根加拟南芥，可能带进只是顺带提到根的文章"}, {"source": "pubmed", "query": "\"single cell\"[Title] AND root[Title] AND (atlas OR \"stem cell niche\")", "why": "聚焦：题目里同时有单细胞和根，并限定图谱或干细胞微环境"}]"#;
            events.push_str(&event(r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#));
            events.push_str(&event(&format!(r#"{{"type":"content_block_delta","index":0,"delta":{{"type":"text_delta","text":{}}}}}"#, quoted(reply))));
            events.push_str(&event(r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"}}"#));
        } else if answered && ["建成一个文献库", "试试卡片"].iter().filter_map(|asked| request.rfind(asked)).max().is_some_and(|asked| request.rfind("toolu_offer").is_none_or(|offered| offered < asked)) {
            // Once the step is done, a card under the answer: in a conversation not yet a library, 建成文献库; in a library, a page and its full texts. Then the answer.
            let card = if request.rfind("试试卡片") < request.rfind("建成一个文献库") {
                r#"{"text": "（假模型）参考文献已经收进这次对话。建成文献库后，它会出现在首页。", "actions": [{"kind": "promote_library"}, {"kind": "reply", "label": "先找全文", "text": "先为这些文献找开放全文。"}]}"#
            } else {
                r#"{"text": "（假模型）文献都在库里了，下一步可以筛选，或者先找全文。", "actions": [{"kind": "open_page", "page": "screen", "label": "去筛选"}, {"kind": "find_pdfs"}, {"kind": "reply", "text": "把这几条主线的关键文献收进这次对话，并顺便补上近两年的综述、预印本和植物多倍体单细胞整合的工作，导入前在窗口里确认。"}]}"#
            };
            events.push_str(&event(r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#));
            events.push_str(&event(r#"{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"toolu_offer","name":"offer_action","input":{}}}"#));
            events.push_str(&event(&format!(r#"{{"type":"content_block_delta","index":1,"delta":{{"type":"input_json_delta","partial_json":{}}}}}"#, quoted(card))));
            events.push_str(&event(r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"}}"#));
        } else if answered {
            let label = first_label(&request);
            events.push_str(&event(r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#));
            let pictures = request.matches("\"type\":\"image\"").count();
            let seen = if pictures > 0 { format!("收到 {pictures} 张图片。") } else { String::new() };
            for piece in ["（假模型）我查了文献库的概况和匹配的文献。", &seen, &format!("最相关的一篇是 [{label}]。"), "这段话只用来演示工具调用的显示和引用的跳转。"] {
                events.push_str(&event(&format!(r#"{{"type":"content_block_delta","index":0,"delta":{{"type":"text_delta","text":"{piece}"}}}}"#)));
            }
            // A long answer, for what is done with a part of one: paragraphs, a list and a table, longer than a window.
            if request.contains("试试长回答") {
                let mut long = String::from("\n\n## 分段说明\n\n");
                for n in 1..=8 { long.push_str(&format!("第 {n} 段。根尖分生组织的单细胞图谱把细胞按发育轨迹排开，干细胞微环境里的静止中心细胞表达 WOX5，周围的初始细胞按层分化；这一段只是用来把回答拉长，好看清选中一句之后旁边出现的操作。\n\n")); }
                long.push_str("- 第一条：表皮与根毛细胞\n- 第二条：皮层与内皮层\n- 第三条：中柱与维管\n\n| 细胞类型 | 标记基因 | 平台 |\n|---|---|---|\n| 静止中心 | WOX5 | 10x |\n| 根毛 | COBL9 | Drop-seq |\n\n");
                for n in 9..=12 { long.push_str(&format!("第 {n} 段。最后几段同样只为长度：一段回答读到这里，回答下面的按钮早已在可见区域之外。\n\n")); }
                events.push_str(&event(&format!(r#"{{"type":"content_block_delta","index":0,"delta":{{"type":"text_delta","text":{}}}}}"#, quoted(&long).replace('\n', "\\n"))));
            }
            // Diagrams, for how an answer draws them: one of authors, one of counts, and one Mermaid cannot read.
            if request.contains("试试画图") {
                let drawn = "\n\n这些作者之间的合作：\n\n```mermaid\ngraph LR\n  A[\"张伟 (中科院遗传所)\"] -->|共同通讯 3 篇| B[李娜]\n  A --> C[Dolf Weijers]\n  B --> D[王芳]\n  C -->|合作| D\n  subgraph 瓦赫宁根大学\n    C\n    E[Ben Scheres]\n  end\n  E -.-> A\n  D ==> F((单细胞图谱))\n```\n\n按年份：\n\n```mermaid\npie title 文献按年份\n  \"2021\" : 4\n  \"2022\" : 9\n  \"2023\" : 14\n```\n\n师承与任职（比栏宽的一张）：\n\n```mermaid\ntimeline\n  title 师承与任职时间线\n  2010–2014 : 南京大学 学士\n  2014–2019 : OIST 博士 · Satoh 与 Economo\n  2019–2022 : UW 博后 · Eichler 实验室\n  2022–2024 : 中科院遗传所 副研究员\n  2024–2026 : 中科院遗传所 研究员 · 课题组长\n  2026– : 单细胞图谱项目 首席\n```\n\n写错的一张：\n\n```mermaid\ngraph LR\n  A --> \n  ][ what\n```\n\n图后面的一段文字。";
                events.push_str(&event(&format!(r#"{{"type":"content_block_delta","index":0,"delta":{{"type":"text_delta","text":{}}}}}"#, quoted(drawn).replace('\n', "\\n"))));
            }
            // Formulas, for how an answer sets them (issue 537): standing alone, among words, with Chinese in them, over
            // lines, one wider than the column and one KaTeX cannot read.
            if request.contains("试试公式") {
                let set = "\n\n### 第二步：写出 p（不化简）\n\n实验测的「结合比例」就是 FB 态的概率（只有它带配体），其中 $E_f$ 是折叠能、$E_b$ 是结合能，$\\Delta G = -RT\\ln K$：\n\n$$\np = \\frac{e^{-(E_f+E_b)}}{1 + e^{-E_f} + e^{-(E_f+E_b)}}\n$$\n\n分母三项依次是 U、F、FB 的权重。分子分母同乘 $e^{E_f+E_b}$：\n\n$$p = \\frac{1}{e^{E_f+E_b} + e^{E_b} + 1} = \\frac{1}{1 + e^{E_b}\\left(1 + e^{E_f}\\right)}$$\n\n\\[\n\\text{结合比例} = \\frac{[\\mathrm{FB}]}{[\\mathrm{U}] + [\\mathrm{F}] + [\\mathrm{FB}]}\n\\]\n\n$$\n\\begin{aligned} \\hat{\\beta} &= (X^\\top X)^{-1} X^\\top y \\\\ &= \\arg\\min_{\\beta} \\sum_{i=1}^{n} \\left(y_i - x_i^\\top \\beta\\right)^2 \\end{aligned}\n$$\n\n$$\nP(x_1, x_2, \\ldots, x_n) = \\prod_{i=1}^{n} P(x_i \\mid x_1, \\ldots, x_{i-1}) = P(x_1)\\,P(x_2 \\mid x_1)\\,P(x_3 \\mid x_1, x_2) \\cdots P(x_n \\mid x_1, \\ldots, x_{n-1})\n$$\n\n$$\n\\foo{x} + 1\n$$\n\n价格是 $5 到 $10，与公式无关。";
                events.push_str(&event(&format!(r#"{{"type":"content_block_delta","index":0,"delta":{{"type":"text_delta","text":{}}}}}"#, quoted(set).replace('\n', "\\n"))));
            }
            // Citations in a table, two in one pair of brackets, one with a quoted sentence and one the conversation does not
            // have: for the card under the citation the pointer rests on.
            if request.contains("试试引用卡片") {
                let cited = "\n\n| 标签 | 年份 | 说法 |\n|---|---|---|\n| [P1] | 2017 | 只用注意力 |\n| [P2, P3] | 2019 / 1997 | 预训练与循环网络 |\n| [P4] | 2020 | 少样本 |\n\n原文里的一句 [P1 p.1 \"The dominant sequence transduction models are based on complex recurrent networks.\"]，和一篇不在对话里的 [P99]。";
                events.push_str(&event(&format!(r#"{{"type":"content_block_delta","index":0,"delta":{{"type":"text_delta","text":{}}}}}"#, quoted(cited).replace('\n', "\\n"))));
            }
            events.push_str(&event(r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"}}"#));
        } else if let Some(note) = request.rfind("【写作模式】").filter(|at| request.rfind("\"role\":\"user\"").is_some_and(|user| user < *at)) {
            // The conversation that writes a manuscript (助手写): a new outline when asked to try one, else a paragraph at the end of the section on show.
            let said = &request[note..];
            // What was asked this time stands before the note, after the last question's start.
            let asked = &request[request.rfind("\"role\":\"user\"").unwrap_or(0)..note];
            let (outline, whole) = (asked.contains("试试大纲"), asked.contains("试试整节"));
            let args = if outline {
                r#"{"title": "假模型拟的题目", "sections": [{"name": "研究背景", "kind": "introduction"}, {"name": "主要进展"}, {"name": "展望", "kind": "discussion"}]}"#.to_string()
            } else {
                // `2. S-… · Introduction · 导言 · 未写 ← 右边正显示这一节`: the id on the line that says so, else the first of the outline.
                let line = said.find("右边正显示").map_or(said, |at| &said[..at]);
                let id: String = if said.contains("右边正显示") { line.rfind("S-") } else { line.find("S-") }.map(|at| line[at..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect()).unwrap_or_default();
                if whole { format!(r#"{{"section": "{id}", "text": "（假模型）整节只剩这一句。"}}"#) } else { format!(r#"{{"section": "{id}", "edits": [{{"old": "", "new": "（假模型）这是助手写进稿件的一段，引了文献库里的第一篇 [P1]。"}}]}}"#) }
            };
            events.push_str(&event(r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#));
            events.push_str(&event(r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"我来动笔。"}}"#));
            events.push_str(&event(&format!(r#"{{"type":"content_block_start","index":1,"content_block":{{"type":"tool_use","id":"toolu_5","name":"{}","input":{{}}}}}}"#, if outline { "set_outline" } else if whole { "write_section" } else { "edit_section" })));
            events.push_str(&event(&format!(r#"{{"type":"content_block_delta","index":1,"delta":{{"type":"input_json_delta","partial_json":{}}}}}"#, quoted(&args))));
            events.push_str(&event(r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"}}"#));
        } else if let Some(path) = request.rfind("建成一个文献库").filter(|at| request.rfind("\"role\":\"user\"").is_some_and(|user| user < *at)).and_then(|_| {
            // 从 Word 建文献库 on the home page: the Word file the question came with, as its note names it.
            let open = "（本机路径）：\\n- ";
            request.rfind(open).and_then(|at| request[at + open.len()..].split("\\n").next()).map(str::to_string)
        }) {
            events.push_str(&event(r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#));
            events.push_str(&event(r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"我把参考文献表里的文献收进来。"}}"#));
            events.push_str(&event(r#"{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"toolu_6","name":"import_docx_references","input":{}}}"#));
            events.push_str(&event(&format!(r#"{{"type":"content_block_delta","index":1,"delta":{{"type":"input_json_delta","partial_json":{}}}}}"#, quoted(&format!(r#"{{"path": "{path}", "lookup": false}}"#)))));
            events.push_str(&event(r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"}}"#));
        } else if request.rfind("试试撤销").is_some_and(|at| request.rfind("\"role\":\"user\"").is_some_and(|user| user < at)) {
            // A tool that takes papers out of the library: the window asks the person before it runs.
            events.push_str(&event(r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#));
            events.push_str(&event(r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"我来撤销那次导入。"}}"#));
            events.push_str(&event(r#"{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"toolu_3","name":"undo_import","input":{}}}"#));
            events.push_str(&event(r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"id\": \"B-demo\"}"}}"#));
            events.push_str(&event(r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"}}"#));
        } else if let Some(tool) = request.rfind("试试连接器").filter(|at| request.rfind("\"role\":\"user\"").is_some_and(|user| user < *at)).and_then(|_| request.split("\"name\":\"").skip(1).filter_map(|rest| rest.split('"').next()).find(|name| name.contains("__"))) {
            // A connector's tool (the first one offered): the window asks first unless the server says it only reads.
            events.push_str(&event(r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#));
            events.push_str(&event(r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"我用连接器试一下。"}}"#));
            events.push_str(&event(&format!(r#"{{"type":"content_block_start","index":1,"content_block":{{"type":"tool_use","id":"toolu_5","name":"{tool}","input":{{}}}}}}"#)));
            events.push_str(&event(r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"text\": \"来自假模型\"}"}}"#));
            events.push_str(&event(r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"}}"#));
        } else if request.contains("\"name\":\"execute_code\"") && request.rfind("试试运行代码").is_some_and(|at| request.rfind("\"role\":\"user\"").is_some_and(|user| user < at)) {
            // The plugin that runs code, when it is switched on: the window shows the code and asks before every run.
            events.push_str(&event(r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#));
            events.push_str(&event(r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"我写一段代码算一下。"}}"#));
            events.push_str(&event(r#"{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"toolu_7","name":"execute_code","input":{}}}"#));
            events.push_str(&event(&format!(r#"{{"type":"content_block_delta","index":1,"delta":{{"type":"input_json_delta","partial_json":{}}}}}"#, quoted(r#"{"language": "python", "code": "import statistics\n\nyears = [2019, 2021, 2021, 2024]\nfor year in sorted(set(years)):\n    print(year, years.count(year))\nprint('中位数', statistics.median(years))"}"#))));
            events.push_str(&event(r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"}}"#));
        } else if request.rfind("试试整理").is_some_and(|at| request.rfind("\"role\":\"user\"").is_some_and(|user| user < at)) {
            // A tool that changes papers the library holds: the window lists what it would change and asks first.
            events.push_str(&event(r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#));
            events.push_str(&event(r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"我来给这两篇加上标签。"}}"#));
            events.push_str(&event(r#"{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"toolu_4","name":"organise_papers","input":{}}}"#));
            events.push_str(&event(r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"changes\": [{\"id\": \"P1\", \"addTags\": [\"假模型加的\"], \"starred\": true}, {\"id\": \"P2\", \"reading\": \"skimmed\", \"note\": \"方法部分可以借鉴。\"}]}"}}"#));
            events.push_str(&event(r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"}}"#));
        } else {
            events.push_str(&event(r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#));
            events.push_str(&event(r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"我先看看文献库里有什么。"}}"#));
            events.push_str(&event(r#"{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"toolu_1","name":"library_status","input":{}}}"#));
            events.push_str(&event(r#"{"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"toolu_2","name":"list_papers","input":{}}}"#));
            events.push_str(&event(r#"{"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{\"limit\": 3, \"sort\": \"year-desc\"}"}}"#));
            events.push_str(&event(r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"}}"#));
        }
        let _ = stream.write_all(format!("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{events}").as_bytes());
    }
}
