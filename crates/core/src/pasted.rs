//! Long text pasted into a conversation: moderately long messages fold in the
//! chat view and expand on click, while very long pastes become local UTF-8
//! text files under `<library>/pasted/` so the assistant can inspect them with
//! `search_text_file` (grep) and `read_text_file` instead of filling its
//! context window.

use anyhow::{Context, Result, anyhow, bail};
use regex::RegexBuilder;
use serde_json::{Value, json};
use std::ops::Range;
use std::path::{Path, PathBuf};

/// Folder inside a library directory that holds local files made from very long pastes.
pub const FOLDER: &str = "pasted";

/// Threshold above which a user message collapses in the conversation view ("一般长").
pub const COLLAPSE_CHARS: usize = 300;
pub const COLLAPSE_LINES: usize = 6;
/// How much of a collapsed user message stays visible before clicking to expand.
pub const PREVIEW_CHARS: usize = 240;
pub const PREVIEW_LINES: usize = 5;

/// Threshold above which a pasted text turns into a local file ("很长").
pub const FILE_CHARS: usize = 4_000;
pub const FILE_LINES: usize = 120;

/// Largest local text file `read_text_file` / `search_text_file` will open (20 MB).
pub const MAX_FILE_BYTES: u64 = 20 * 1024 * 1024;
/// Largest Word file they open: its pictures make most of it, and only its text is read (#567).
pub const MAX_WORD_BYTES: u64 = 200 * 1024 * 1024;
/// Byte budget of one tool response, matching `read_table`.
const BUDGET: usize = 36_000;
/// Maximum characters shown per line in a grep hunk before windowing around the match.
const LINE_CLIP: usize = 500;
/// Cap for inline full-text preview in the desktop window so megabyte pastes stay responsive.
pub const DISPLAY_MAX_BYTES: usize = 200_000;

/// Character, line and UTF-8 byte counts of a piece of text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub chars: usize,
    pub lines: usize,
    pub bytes: usize,
}

/// Normalize CRLF / CR line endings to LF.
pub fn normalize(text: &str) -> String {
    if !text.contains('\r') { return text.to_string() }
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Count characters and lines of `text` without allocating, treating CRLF as one line break.
pub fn stats(text: &str) -> Stats {
    if text.is_empty() { return Stats::default() }
    let mut chars = 0usize;
    let mut iter = text.chars().peekable();
    while let Some(c) = iter.next() {
        if c == '\r' && iter.peek() == Some(&'\n') { continue }
        chars += 1;
    }
    let lines = line_count(text);
    Stats { chars, lines, bytes: text.len() }
}

/// Number of lines in `text` (handles LF, CRLF and lone CR; a trailing newline does not add an extra line).
fn line_count(text: &str) -> usize {
    if text.is_empty() { return 0 }
    let bytes = text.as_bytes();
    let mut count = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\r' {
            count += 1;
            if bytes.get(i + 1) == Some(&b'\n') { i += 2 } else { i += 1 }
        } else if bytes[i] == b'\n' {
            count += 1;
            i += 1;
        } else {
            i += 1;
        }
    }
    // If the text does not end with a line break, the last line was not yet counted.
    if !matches!(bytes.last(), Some(b'\n' | b'\r')) { count += 1 }
    count
}

/// Whether a user message in the conversation should start collapsed ("一般长").
pub fn should_collapse(text: &str) -> bool {
    let s = stats(text);
    s.chars > COLLAPSE_CHARS || s.lines > COLLAPSE_LINES
}

/// Whether pasted text is long enough to become a local text file ("很长").
pub fn is_very_long(text: &str) -> bool {
    let s = stats(text);
    s.chars > FILE_CHARS || s.lines > FILE_LINES
}

/// Byte cutoff for the collapsed preview of `text`, returning `None` when `text` does not need collapsing.
/// Ranges in `keep_whole` (such as `@` mention labels) are never cut in the middle.
pub fn collapse_cut(text: &str, keep_whole: &[Range<usize>]) -> Option<usize> {
    if !should_collapse(text) { return None }
    let mut chars = 0usize;
    let mut breaks = 0usize;
    let mut cut = text.len();
    for (at, c) in text.char_indices() {
        if c == '\n' {
            breaks += 1;
            if breaks >= PREVIEW_LINES {
                cut = at;
                break;
            }
        }
        chars += 1;
        if chars > PREVIEW_CHARS {
            cut = at;
            break;
        }
    }
    // Avoid splitting an accented mention span in half.
    for range in keep_whole {
        if range.start < cut && cut < range.end {
            cut = if range.start > 0 { range.start } else { range.end };
            break;
        }
    }
    let trimmed = text[..cut].trim_end_matches([' ', '\t', '\r', '\n']).len();
    // Do not trim inside a kept range, and never collapse down to empty if there was content before `cut`.
    let inside_kept = keep_whole.iter().any(|r| r.start < trimmed && trimmed < r.end);
    if trimmed > 0 && !inside_kept { cut = trimmed }
    (cut < text.len()).then_some(cut)
}

/// First non-empty trimmed line of `text`, truncated to at most `max_chars` characters.
pub fn headline(text: &str, max_chars: usize) -> String {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("");
    if line.chars().count() <= max_chars { line.to_string() } else { format!("{}…", line.chars().take(max_chars).collect::<String>()) }
}

/// Short opening preview of `text` (at most `max_lines` lines and `max_chars` characters), for prompts and tooltips.
pub fn snippet(text: &str, max_lines: usize, max_chars: usize) -> String {
    let clean = normalize(text);
    let mut out = String::new();
    let mut used = 0usize;
    let mut cut = false;
    for (idx, line) in clean.lines().enumerate() {
        if idx >= max_lines {
            cut = true;
            break;
        }
        if idx > 0 {
            if used + 1 > max_chars {
                cut = true;
                break;
            }
            out.push('\n');
            used += 1;
        }
        let room = max_chars.saturating_sub(used);
        if line.chars().count() > room {
            out.extend(line.chars().take(room));
            cut = true;
            break;
        }
        out.push_str(line);
        used += line.chars().count();
    }
    let out = out.trim_end().to_string();
    if cut { format!("{out}\n…") } else { out }
}

/// Slice `text` for safe UI display up to `DISPLAY_MAX_BYTES`; returns `(shown, was_clipped)`.
pub fn clip_for_display(text: &str) -> (&str, bool) {
    if text.len() <= DISPLAY_MAX_BYTES { return (text, false) }
    let cut = text.floor_char_boundary(DISPLAY_MAX_BYTES);
    (&text[..cut], true)
}

/// The file name and the folder holding it in a path written on any system: `/` and `\` both separate,
/// so a path a library kept on Windows reads the same on macOS and the other way round.
fn name_and_folder(entry: &str) -> (&str, Option<&str>) {
    let mut parts = entry.trim().rsplit(['/', '\\']);
    (parts.next().unwrap_or_default(), parts.next())
}

/// Whether a path entry in `Said::User::files` refers to a pasted text file made by Wisp Study.
pub fn is_pasted_file(entry: &str) -> bool {
    let (name, folder) = name_and_folder(entry);
    let txt = name.rsplit_once('.').is_some_and(|(stem, ext)| !stem.is_empty() && ext.eq_ignore_ascii_case("txt"));
    txt && folder == Some(FOLDER)
}

/// Resolve a pasted or local file entry against `library_dir`.
/// Relative entries resolve under `library_dir`. A pasted file not found where the entry says, such as an
/// absolute path into the `pasted/` folder of the library's old place (on this computer or another, whatever
/// its system), falls back to `library_dir/pasted/<name>`.
pub fn resolve(library_dir: &Path, entry: &str) -> PathBuf {
    let trimmed = entry.trim();
    let path = Path::new(trimmed);
    // On Windows `/old/lib/pasted/x.txt` (a path from macOS or Linux) counts as relative, and joining it
    // keeps only the drive of `library_dir`: it is no path under the library, so it is checked like any other.
    let given = if path.is_relative() { library_dir.join(path) } else { path.to_path_buf() };
    if given.exists() || !is_pasted_file(trimmed) { return given }
    let local = library_dir.join(FOLDER).join(name_and_folder(trimmed).0);
    if local.exists() { local } else { given }
}

/// A saved pasted text file inside a library folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stored {
    /// Library-relative path using `/` (e.g. `pasted/paste-173...-a1b2c3d4.txt`), portable across moves and exports.
    pub relative: String,
    /// Absolute path on disk where the file was written.
    pub path: PathBuf,
    pub stats: Stats,
}

/// Write `text` as a UTF-8 file under `<library_dir>/pasted/` and return its relative and absolute paths.
pub fn save(library_dir: &Path, text: &str) -> Result<Stored> {
    let normalized = normalize(text);
    let folder = library_dir.join(FOLDER);
    std::fs::create_dir_all(&folder).with_context(|| format!("无法创建文件夹 {}", folder.display()))?;
    let name = format!("{}.txt", crate::model::new_id("paste"));
    let relative = format!("{FOLDER}/{name}");
    let path = folder.join(&name);
    std::fs::write(&path, normalized.as_bytes()).with_context(|| format!("无法保存粘贴文本 {}", path.display()))?;
    Ok(Stored { relative, path, stats: stats(&normalized) })
}

/// Read a stored pasted text file back from disk.
pub fn read_stored(library_dir: &Path, entry: &str) -> Result<String> {
    let path = resolve(library_dir, entry);
    let bytes = std::fs::read(&path).with_context(|| format!("无法读取文件 {}", path.display()))?;
    decode_bytes(&bytes)
}

/// Information about one pasted text file handed to the model in a question note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteEntry {
    pub path: String,
    pub chars: usize,
    pub lines: usize,
    pub preview: String,
}

/// Prompt note attached to a question carrying pasted text file(s), telling the model where they are
/// and to inspect them with `search_text_file` (grep) and `read_text_file` instead of asking for full text.
pub fn note(entries: &[NoteEntry], alone: bool) -> String {
    let list: Vec<String> = entries
        .iter()
        .map(|entry| {
            let preview = entry.preview.lines().map(|line| format!("  {line}")).collect::<Vec<_>>().join("\n");
            if preview.is_empty() {
                format!("- 路径：{}（共 {} 字，{} 行）", entry.path, entry.chars, entry.lines)
            } else {
                format!("- 路径：{}（共 {} 字，{} 行）\n  开头预览：\n{}", entry.path, entry.chars, entry.lines, preview)
            }
        })
        .collect();
    let tail = if alone {
        "用户没有附带额外提问：先用 read_text_file 或 search_text_file 快速了解这份文件的内容并概括要点，再问用户需要你怎样处理。"
    } else {
        "只读取回答用户问题所需的部分，不要把整份超长文件全部读入上下文。"
    };
    format!(
        "用户随这个问题粘贴了很长的文本内容，已自动保存为本地文本文件以避免占满上下文：\n{}\n请不要让用户重新粘贴全文。需要按关键词、报错、条款或正则表达式定位内容时，优先用 search_text_file（类似 grep，返回行号与上下文行）；需要连续阅读某一段时，用 read_text_file（按 from 和 lines 分段读取；单行超长时可用 charOffset 和 maxChars）。{tail}",
        list.join("\n")
    )
}

// ---- local text file loading, line-range reading, and grep search (for agent tools)

/// Decode bytes of a text file (UTF-8, UTF-16 with BOM, or GB18030 fallback), rejecting binary files.
fn decode_bytes(bytes: &[u8]) -> Result<String> {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let (decoded, _, _) = encoding_rs::UTF_16LE.decode(&bytes[2..]);
        return Ok(normalize(&decoded));
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let (decoded, _, _) = encoding_rs::UTF_16BE.decode(&bytes[2..]);
        return Ok(normalize(&decoded));
    }
    let body = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    if body.iter().take(8192).any(|&b| b == 0) {
        bail!("这个文件像是二进制文件，不是纯文本，无法按文本读取。");
    }
    match std::str::from_utf8(body) {
        Ok(text) => Ok(normalize(text)),
        Err(_) => {
            let (decoded, _, _) = encoding_rs::GB18030.decode(body);
            Ok(normalize(&decoded))
        }
    }
}

/// Open and decode a local text file for `read_text_file` or `search_text_file`.
fn load_text_file(library_dir: &Path, raw_path: &str) -> Result<(PathBuf, String)> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() { bail!("请给出 path（本地文本文件的路径）。") }
    let path = resolve(library_dir, trimmed);
    let meta = std::fs::metadata(&path).with_context(|| format!("找不到文件：{}", path.display()))?;
    if !meta.is_file() { bail!("这不是一个普通文件：{}", path.display()) }
    let extension = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    // A Word file is read as its text (`wordxml::lines`): a paper's supplement often is one (#567).
    if extension == "docx" {
        if meta.len() > MAX_WORD_BYTES { bail!("Word 文件过大（{:.1} MB，上限 {} MB），读不了。", meta.len() as f64 / (1024.0 * 1024.0), MAX_WORD_BYTES / (1024 * 1024)) }
        let bytes = std::fs::read(&path).with_context(|| format!("无法读取文件 {}", path.display()))?;
        return Ok((path, crate::wordxml::lines(&bytes)?.join("\n")));
    }
    if extension == "doc" { bail!("旧的 Word .doc 文件读不了，只能读 .docx：请用户在 Word 里另存为 .docx 再挂到文献上。") }
    if meta.len() > MAX_FILE_BYTES {
        bail!("文件过大（{:.1} MB，上限 {} MB），无法直接作为文本读取。", meta.len() as f64 / (1024.0 * 1024.0), MAX_FILE_BYTES / (1024 * 1024));
    }
    let bytes = std::fs::read(&path).with_context(|| format!("无法读取文件 {}", path.display()))?;
    let text = decode_bytes(&bytes)?;
    Ok((path, text))
}

/// Clip a single long line to at most `max_chars` characters, centered around `focus` (byte range inside `line`) if given.
fn clip_line(line: &str, focus: Option<Range<usize>>, max_chars: usize) -> String {
    let total = line.chars().count();
    if total <= max_chars { return line.to_string() }
    let Some(range) = focus else {
        return format!("{}…", line.chars().take(max_chars).collect::<String>());
    };
    let start_char = line[..range.start.min(line.len())].chars().count();
    let match_chars = line[range.start.min(line.len())..range.end.min(line.len())].chars().count().max(1);
    let half = max_chars.saturating_sub(match_chars) / 2;
    let win_start = start_char.saturating_sub(half).min(total.saturating_sub(max_chars));
    let win_end = (win_start + max_chars).min(total);
    let slice: String = line.chars().skip(win_start).take(win_end - win_start).collect();
    let left = if win_start > 0 { "…" } else { "" };
    let right = if win_end < total { "…" } else { "" };
    format!("{left}{slice}{right}")
}

/// Paginated line/character reader for `read_text_file`.
pub fn read_file(library_dir: &Path, raw_path: &str, from: usize, max_lines: usize, char_offset: usize, max_chars: usize) -> Result<Value> {
    let (path, text) = load_text_file(library_dir, raw_path)?;
    let total_chars = text.chars().count();
    let lines: Vec<&str> = text.lines().collect();
    let total_lines = lines.len();
    let path_str = path.display().to_string();
    if total_lines == 0 {
        return Ok(json!({
            "path": path_str,
            "totalLines": 0,
            "totalChars": 0,
            "from": 1,
            "to": 0,
            "linesRead": 0,
            "text": "",
            "note": "这个文件是空的。"
        }));
    }
    let from = from.max(1);
    if from > total_lines { bail!("这个文件只有 {total_lines} 行，无法从第 {from} 行开始读。") }
    let max_lines = max_lines.clamp(1, 500);
    let max_chars = max_chars.clamp(200, 30_000);

    let first_line = lines[from - 1];
    let first_chars = first_line.chars().count();
    // Single-line slice mode: when `charOffset` is given or the very first requested line exceeds `maxChars`.
    if char_offset > 0 || first_chars > max_chars {
        if char_offset >= first_chars && first_chars > 0 {
            bail!("第 {from} 行只有 {first_chars} 个字符，无法从 charOffset {char_offset} 开始读。");
        }
        let take = max_chars.min(first_chars.saturating_sub(char_offset));
        let slice: String = first_line.chars().skip(char_offset).take(take).collect();
        let next_offset = char_offset + take;
        let mut out = json!({
            "path": path_str,
            "totalLines": total_lines,
            "totalChars": total_chars,
            "from": from,
            "to": from,
            "linesRead": 1,
            "charOffset": char_offset,
            "lineChars": first_chars,
            "text": format!("{from}: {slice}"),
        });
        if next_offset < first_chars {
            out["nextCharOffset"] = json!(next_offset);
            out["note"] = json!(format!("第 {from} 行很长（共 {first_chars} 字），本次读到第 {next_offset} 字；继续读本行请带 from: {from}, charOffset: {next_offset}。"));
        } else if from < total_lines {
            out["next"] = json!(from + 1);
            out["note"] = json!(format!("第 {from} 行已读完，还有后续行：带 from: {} 再读一次。", from + 1));
        }
        return Ok(out);
    }

    let mut out_lines = Vec::new();
    let mut used_chars = 0usize;
    let mut used_bytes = 0usize;
    let mut last_line = from - 1;
    let mut next_line: Option<usize> = None;

    for (offset, line) in lines.iter().enumerate().skip(from - 1) {
        let line_no = offset + 1;
        let formatted = format!("{line_no}: {line}");
        let lc = line.chars().count() + 1;
        let lb = formatted.len() + 1;
        if out_lines.len() >= max_lines || (!out_lines.is_empty() && (used_chars + lc > max_chars || used_bytes + lb > BUDGET)) {
            next_line = Some(line_no);
            break;
        }
        used_chars += lc;
        used_bytes += lb;
        last_line = line_no;
        out_lines.push(formatted);
    }

    let mut out = json!({
        "path": path_str,
        "totalLines": total_lines,
        "totalChars": total_chars,
        "from": from,
        "to": last_line,
        "linesRead": out_lines.len(),
        "text": out_lines.join("\n"),
    });
    if let Some(next) = next_line {
        out["next"] = json!(next);
        out["note"] = json!(format!("还有行没有读（共 {total_lines} 行）：带 from: {next} 再读一次。"));
    }
    Ok(out)
}

/// Keyword or regex grep over a local text file for `search_text_file`, returning merged context hunks.
#[allow(clippy::too_many_arguments)]
pub fn search_file(library_dir: &Path, raw_path: &str, query: &str, is_regex: bool, case_sensitive: bool, context: usize, limit: usize, from: usize) -> Result<Value> {
    if query.is_empty() { bail!("请给出要检索的关键词或正则表达式（query）。") }
    let (path, text) = load_text_file(library_dir, raw_path)?;
    let pattern = if is_regex { query.to_string() } else { regex::escape(query) };
    let re = RegexBuilder::new(&pattern)
        .case_insensitive(!case_sensitive)
        .size_limit(1 << 20)
        .build()
        .map_err(|err| anyhow!("正则表达式无效：{err}"))?;

    let total_chars = text.chars().count();
    let lines: Vec<&str> = text.lines().collect();
    let total_lines = lines.len();
    let path_str = path.display().to_string();
    let context = context.min(10);
    let limit = limit.clamp(1, 100);
    let from = from.max(1);
    if total_lines == 0 || from > total_lines {
        return Ok(json!({
            "path": path_str,
            "totalLines": total_lines,
            "totalChars": total_chars,
            "matches": 0,
            "shown": 0,
            "hunks": [],
            "note": if total_lines == 0 { "这个文件是空的。".to_string() } else { format!("这个文件只有 {total_lines} 行，从第 {from} 行起没有内容。") }
        }));
    }

    // Collect all matching lines from `from` onward; keep first `limit` matches with their first byte span for smart clipping.
    let mut total_matches = 0usize;
    let mut hits: Vec<(usize, Range<usize>)> = Vec::new();
    let mut overflow_line: Option<usize> = None;
    for (idx, line) in lines.iter().enumerate().skip(from - 1) {
        if let Some(m) = re.find(line) {
            total_matches += 1;
            if hits.len() < limit {
                hits.push((idx, m.start()..m.end()));
            } else if overflow_line.is_none() {
                overflow_line = Some(idx + 1);
            }
        }
    }

    if total_matches == 0 {
        return Ok(json!({
            "path": path_str,
            "totalLines": total_lines,
            "totalChars": total_chars,
            "matches": 0,
            "shown": 0,
            "hunks": [],
            "note": format!("文件里没有找到匹配「{query}」的行；可以换个关键词、缩写，或把 regex 设为 true 放宽匹配。")
        }));
    }

    // Group hits whose context windows overlap or touch so context lines are never repeated.
    struct Group {
        start: usize,
        end: usize,
        matched: Vec<(usize, Range<usize>)>,
    }
    let mut groups: Vec<Group> = Vec::new();
    for (idx, span) in hits {
        let start = idx.saturating_sub(context);
        let end = (idx + context).min(total_lines - 1);
        if let Some(last) = groups.last_mut().filter(|g| start <= g.end + 1) {
            last.end = last.end.max(end);
            last.matched.push((idx, span));
        } else {
            groups.push(Group { start, end, matched: vec![(idx, span)] });
        }
    }

    let mut hunks: Vec<Value> = Vec::new();
    let mut shown_matches = 0usize;
    let mut used_bytes = 0usize;
    let mut next_line = overflow_line;

    for group in groups {
        let mut rendered = Vec::with_capacity(group.end - group.start + 1);
        for (idx, line) in lines.iter().enumerate().take(group.end + 1).skip(group.start) {
            let line_no = idx + 1;
            if let Some((_, span)) = group.matched.iter().find(|(m, _)| *m == idx) {
                rendered.push(format!("{line_no}*: {}", clip_line(line, Some(span.clone()), LINE_CLIP)));
            } else {
                rendered.push(format!("{line_no}: {}", clip_line(line, None, LINE_CLIP)));
            }
        }
        let text_block = rendered.join("\n");
        let size = text_block.len() + 64;
        if !hunks.is_empty() && used_bytes + size > BUDGET {
            next_line = Some(group.matched[0].0 + 1);
            break;
        }
        used_bytes += size;
        shown_matches += group.matched.len();
        let matched_lines: Vec<usize> = group.matched.iter().map(|(idx, _)| idx + 1).collect();
        hunks.push(json!({
            "from": group.start + 1,
            "to": group.end + 1,
            "matchedLines": matched_lines,
            "text": text_block,
        }));
    }

    let mut out = json!({
        "path": path_str,
        "totalLines": total_lines,
        "totalChars": total_chars,
        "matches": total_matches,
        "shown": shown_matches,
        "hunks": hunks,
    });
    if let Some(next) = next_line {
        out["next"] = json!(next);
        out["note"] = json!(format!("共找到 {total_matches} 处命中，本次显示了 {shown_matches} 处；看后面的命中请带 from: {next} 再检索一次，或改用更具体的关键词。"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("wisp-pasted-{tag}-{}", crate::model::new_id("t")));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn thresholds_distinguish_short_moderate_and_very_long() {
        assert!(!should_collapse("短问题"));
        assert!(!should_collapse(&"字".repeat(COLLAPSE_CHARS)));
        assert!(should_collapse(&"字".repeat(COLLAPSE_CHARS + 1)));

        let six_lines = (1..=COLLAPSE_LINES).map(|n| format!("line {n}")).collect::<Vec<_>>().join("\n");
        assert!(!should_collapse(&six_lines));
        assert!(!should_collapse(&format!("{six_lines}\n")));
        let seven_lines = format!("{six_lines}\nline 7");
        assert!(should_collapse(&seven_lines));
        assert!(should_collapse(&seven_lines.replace('\n', "\r\n")));

        assert!(!is_very_long(&"字".repeat(FILE_CHARS)));
        assert!(is_very_long(&"字".repeat(FILE_CHARS + 1)));
        let lines_120 = (1..=FILE_LINES).map(|n| format!("L{n}")).collect::<Vec<_>>().join("\n");
        assert!(!is_very_long(&lines_120));
        assert!(is_very_long(&format!("{lines_120}\nL121")));
    }

    #[test]
    fn collapse_cut_respects_boundaries_and_kept_ranges() {
        assert_eq!(collapse_cut("短文本", &[]), None);

        let many_lines = (1..=10).map(|n| format!("第 {n} 行内容")).collect::<Vec<_>>().join("\n");
        let cut = collapse_cut(&many_lines, &[]).unwrap();
        assert_eq!(many_lines[..cut].lines().count(), PREVIEW_LINES);
        assert!(many_lines[..cut].ends_with("第 5 行内容"));

        // A mention straddling PREVIEW_CHARS is never cut in half.
        let prefix = "a".repeat(PREVIEW_CHARS - 3);
        let mention = "Zhang 等 2024";
        let full = format!("{prefix}{mention}{}", "b".repeat(120));
        let range = prefix.len()..(prefix.len() + mention.len());
        let cut = collapse_cut(&full, std::slice::from_ref(&range)).unwrap();
        assert!(cut <= range.start || cut >= range.end);
    }

    #[test]
    fn save_read_and_resolve_moved_pasted_file() {
        let dir = temp_dir("save");
        let body = "第一行\r\n第二行\r\n第三行";
        let stored = save(&dir, body).unwrap();
        assert!(stored.relative.starts_with("pasted/paste-"));
        assert!(stored.relative.ends_with(".txt"));
        assert!(is_pasted_file(&stored.relative));
        assert!(is_pasted_file(&stored.path.display().to_string()));
        assert_eq!(stored.stats.lines, 3);
        assert_eq!(read_stored(&dir, &stored.relative).unwrap(), "第一行\n第二行\n第三行");

        assert_eq!(resolve(&dir, &stored.path.display().to_string()), stored.path);

        // A library copied elsewhere: a path into the `pasted/` of its old place, as macOS / Linux or Windows wrote
        // it, falls back to the new library's `pasted/` on every system (on Windows the first has no drive and
        // counts as relative; elsewhere the second has no `/` and counts as one relative name).
        let name = stored.path.file_name().unwrap().to_str().unwrap();
        for old in [format!("/nonexistent-old-root/lib/pasted/{name}"), format!(r"C:\nonexistent-old-root\lib\pasted\{name}"), format!(r"pasted\{name}")] {
            assert!(is_pasted_file(&old), "{old}");
            assert_eq!(resolve(&dir, &old), stored.path, "{old}");
        }
        // A pasted file that is nowhere stays where the entry says; other files are not looked for in `pasted/`.
        assert!(!resolve(&dir, "/nonexistent-old-root/lib/pasted/paste-gone.txt").exists());
        assert_eq!(resolve(&dir, "notes/a.txt"), dir.join("notes/a.txt"));
        assert!(!is_pasted_file(&format!("/old/lib/other/{name}")));
        assert!(!is_pasted_file("pasted/notes.md"));
        assert!(!is_pasted_file("pasted/.txt"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn search_file_supports_literal_regex_context_merge_and_pagination() {
        let dir = temp_dir("grep");
        let content = [
            "alpha line 1",
            "beta ERROR: disk full",
            "gamma error: timeout",
            "delta ok",
            "epsilon ok",
            "zeta ok",
            "eta Error: connection reset",
        ]
        .join("\n");
        let stored = save(&dir, &content).unwrap();

        // Case-insensitive literal search merges overlapping contexts of lines 2 and 3 into one hunk.
        let res = search_file(&dir, &stored.relative, "error", false, false, 1, 30, 1).unwrap();
        assert_eq!(res["matches"], 3);
        assert_eq!(res["shown"], 3);
        let hunks = res["hunks"].as_array().unwrap();
        assert_eq!(hunks.len(), 2);
        assert_eq!(hunks[0]["matchedLines"], json!([2, 3]));
        assert_eq!(hunks[0]["from"], 1);
        assert_eq!(hunks[0]["to"], 4);
        assert!(hunks[0]["text"].as_str().unwrap().contains("2*: beta ERROR: disk full"));
        assert_eq!(hunks[1]["matchedLines"], json!([7]));

        // Case-sensitive search only matches uppercase ERROR.
        let cs = search_file(&dir, &stored.relative, "ERROR", false, true, 0, 30, 1).unwrap();
        assert_eq!(cs["matches"], 1);

        // Regex search + pagination with limit=1.
        let rx = search_file(&dir, &stored.relative, r"error:\s+\w+", true, false, 0, 1, 1).unwrap();
        assert_eq!(rx["matches"], 3);
        assert_eq!(rx["shown"], 1);
        assert_eq!(rx["next"], 3);
        let page2 = search_file(&dir, &stored.relative, r"error:\s+\w+", true, false, 0, 10, 3).unwrap();
        assert_eq!(page2["matches"], 2);
        assert!(page2.get("next").is_none());

        // Invalid regex gives a clear Chinese error.
        assert!(search_file(&dir, &stored.relative, "[unclosed", true, false, 0, 10, 1).unwrap_err().to_string().contains("正则"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn read_file_paginates_lines_and_handles_ultra_long_single_line() {
        let dir = temp_dir("read");
        let many = (1..=15).map(|n| format!("line-{n}")).collect::<Vec<_>>().join("\n");
        let stored = save(&dir, &many).unwrap();
        let page1 = read_file(&dir, &stored.relative, 1, 5, 0, 12_000).unwrap();
        assert_eq!(page1["totalLines"], 15);
        assert_eq!(page1["from"], 1);
        assert_eq!(page1["to"], 5);
        assert_eq!(page1["next"], 6);
        assert!(page1["text"].as_str().unwrap().contains("1: line-1"));
        assert!(page1["text"].as_str().unwrap().contains("5: line-5"));

        // Single huge line slices by charOffset and reports nextCharOffset.
        let huge = format!("{}TARGET{}", "x".repeat(500), "y".repeat(500));
        let stored_huge = save(&dir, &huge).unwrap();
        let slice1 = read_file(&dir, &stored_huge.relative, 1, 10, 0, 300).unwrap();
        assert_eq!(slice1["nextCharOffset"], 300);
        let slice2 = read_file(&dir, &stored_huge.relative, 1, 10, 300, 300).unwrap();
        assert!(slice2["text"].as_str().unwrap().contains("TARGET"));
        assert_eq!(slice2["nextCharOffset"], 600);

        // Grep on huge single line clips around TARGET instead of dumping all 1006 chars.
        let grep = search_file(&dir, &stored_huge.relative, "TARGET", false, false, 0, 10, 1).unwrap();
        let line_text = grep["hunks"][0]["text"].as_str().unwrap();
        assert!(line_text.contains("TARGET") && line_text.chars().count() < 600);

        // Rejects binary file.
        let bin = dir.join("blob.bin");
        std::fs::write(&bin, [0u8, 1, 2, 3, 0, 255]).unwrap();
        assert!(read_file(&dir, &bin.display().to_string(), 1, 10, 0, 1000).unwrap_err().to_string().contains("二进制"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn note_guides_model_to_grep_and_read_text_file() {
        let entries = vec![NoteEntry { path: "/tmp/lib/pasted/paste-1.txt".into(), chars: 12000, lines: 240, preview: "first line\nsecond line".into() }];
        let with_words = note(&entries, false);
        assert!(with_words.contains("search_text_file") && with_words.contains("read_text_file") && with_words.contains("12000"));
        let alone = note(&entries, true);
        assert!(alone.contains("没有附带额外提问"));
    }
}
