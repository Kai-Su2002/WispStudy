//! The keyboard shortcuts of the app (not the text field's editing keys,
//! which are fixed): their defaults, the changes kept in settings.json, and
//! how a key is shown. 设置 › 快捷键 records new keys (settings.rs).

use crate::i18n::t;
use gpui::*;
use std::collections::BTreeMap;

actions!(workspace, [ShowPalette, FocusSearch, AddPaper, ImportPdf, AskLibrary, ToggleDetail, ToggleSidebar, ToggleReading, ShowSettings, ShowHome, NewLibrary, ZoomIn, ZoomOut, ZoomFit, CopyPicked, PasteHere, FindCandidates, MoveUp, MoveDown, MoveLeft, MoveRight, MovePageUp, MovePageDown, MoveFirst, MoveLast, OpenSelected, TrashSelected, MarkUp, MarkDown, MarkLeft, MarkRight, MarkAll, RowMore, RowFewer, ColumnMore, ColumnFewer, DecideIncluded, DecideUncertain, DecideIrrelevant, DecidePending, TakeSuggestion, StarScreened, TranslateScreened, UndoDecision, UndoScreening, RedoPages, AskAssistant, TickSuggestion, StrikeOut, RemoveShown, UntickShown, StepDown, StepUp, PaperBack, PaperForward, OpenWriteFigures, ShelvePaper, SwitchWriteMode]);

/// Esc: puts away what is open, one thing a press (`Workspace::dismiss`; a PDF, a mind map and a text field hear it
/// first). `leave` says the press, with nothing left to put away in a library, goes back to 所有文献库: Esc carries it
/// while the shortcut `leave` is Esc, its own key carries it once changed.
#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = workspace, no_json)]
pub struct Dismiss {
    pub leave: bool,
}

/// The key of the shortcut `leave` by default, the one key a shortcut may have bare.
const ESCAPE: &str = "escape";

/// Z takes the last step on 筛选 back, and so does the platform's Undo, written as `pretty` writes it.
const UNDO_KEYS: &str = if cfg!(target_os = "macos") { "Z / ⌘Z" } else { "Z / Ctrl + Z" };

/// The keys of 筛选, fixed like the arrow keys: what each does is in `Workspace::screen_key`. Bare letters
/// and digits, so they are heard only while no text field has the keyboard.
pub const SCREEN_KEYS: [(&str, &str); 10] = [("Y / 1", "纳入"), ("U / 2", "不确定"), ("N / 3", "排除"), ("P / 0", "留待判断"), ("A", "采纳助手的建议"), (UNDO_KEYS, "撤销上一个判断或确认"), ("G", "让助手判断这一篇"), ("S", "加星标 / 取消星标"), ("T", "显示译文 / 显示原文"), ("Space / X", "确认建议、过标题：勾选 / 不勾选")];

pub struct Shortcut {
    pub id: &'static str,
    pub label: &'static str,
    /// Index into `GROUPS`.
    pub group: usize,
    /// `secondary` is ⌘ on macOS and Ctrl elsewhere.
    default: &'static str,
}

pub const GROUPS: [&str; 3] = ["应用", "文献库", "写作"];

/// What each one does is in `Workspace::shortcut` (commands.rs), but for bold, italic and underline, which the
/// manuscript's text field does itself (`TextInput::emphasize`, `TextInput::underline`).
pub const SHORTCUTS: [Shortcut; 24] = [
    Shortcut { id: "palette", label: "命令面板", group: 0, default: "secondary-k" },
    Shortcut { id: "settings", label: "打开设置", group: 0, default: "secondary-," },
    Shortcut { id: "home", label: "回到所有文献库", group: 0, default: "secondary-shift-h" },
    Shortcut { id: "leave", label: "一层层退出，最后回到所有文献库", group: 0, default: ESCAPE },
    Shortcut { id: "new-library", label: "新建文献库", group: 0, default: "secondary-shift-n" },
    Shortcut { id: "search", label: "搜索：文献库里搜文献，写作里搜稿件，PDF 里搜原文", group: 1, default: "secondary-f" },
    Shortcut { id: "add", label: "通过 DOI / PMID 添加文献", group: 1, default: "secondary-n" },
    Shortcut { id: "import-pdf", label: "导入 PDF 文件", group: 1, default: "secondary-o" },
    Shortcut { id: "shelve", label: "把正在读的 PDF 收进文献库", group: 1, default: "secondary-s" },
    Shortcut { id: "ask", label: "打开助手", group: 1, default: "secondary-l" },
    Shortcut { id: "detail", label: "展开 / 收起文献详情", group: 1, default: "secondary-e" },
    Shortcut { id: "sidebar", label: "显示 / 收起侧边栏", group: 1, default: "secondary-b" },
    Shortcut { id: "reading", label: "进入 / 退出阅读模式（写作里是稿件预览）", group: 1, default: "secondary-shift-f" },
    Shortcut { id: "zoom-in", label: "放大 PDF；没有 PDF 在眼前时放大界面文字", group: 1, default: "secondary-=" },
    Shortcut { id: "zoom-out", label: "缩小 PDF；没有 PDF 在眼前时缩小界面文字", group: 1, default: "secondary--" },
    Shortcut { id: "zoom-fit", label: "PDF 适应宽度；没有 PDF 在眼前时恢复默认文字大小", group: 1, default: "secondary-0" },
    Shortcut { id: "back", label: "后退：上一篇读过的文献", group: 1, default: "secondary-[" },
    Shortcut { id: "forward", label: "前进：后退之前的那篇文献", group: 1, default: "secondary-]" },
    Shortcut { id: "bold", label: "加粗", group: 2, default: "secondary-b" },
    Shortcut { id: "italic", label: "斜体", group: 2, default: "secondary-i" },
    Shortcut { id: "underline", label: "下划线", group: 2, default: "secondary-u" },
    Shortcut { id: "write-figures", label: "打开资料库，插入图片", group: 2, default: "secondary-shift-i" },
    Shortcut { id: "write-find", label: "查找候选句", group: 2, default: "secondary-enter" },
    Shortcut { id: "write-mode", label: "切换写作方式：自己写 / 助手写", group: 2, default: "secondary-shift-m" },
];

/// The shortcuts heard only while the manuscript's text has the keyboard. There they come before a shortcut of the
/// window on the same key (⌘B is the sidebar's elsewhere), so the two may share one.
fn in_manuscript(id: &str) -> bool {
    matches!(id, "bold" | "italic" | "underline")
}

/// The text field's own keys (input.rs): a shortcut on one of them would
/// never fire while typing, and would surprise when it did.
const EDITING: [&str; 6] = ["secondary-a", "secondary-c", "secondary-x", "secondary-v", "secondary-z", "secondary-shift-z"];
/// Moving a paper to the trash from the list.
const TRASH: &str = "secondary-backspace";

fn find(id: &str) -> Option<&'static Shortcut> {
    SHORTCUTS.iter().find(|s| s.id == id)
}

/// The key in force: the changed one (empty when removed), else the default.
pub fn key_of(id: &str, custom: &BTreeMap<String, String>) -> String {
    custom.get(id).cloned().unwrap_or_else(|| find(id).map_or(String::new(), |s| s.default.to_string()))
}

fn same(a: &str, b: &str) -> bool {
    match (Keystroke::parse(a), Keystroke::parse(b)) {
        (Ok(a), Ok(b)) => a.modifiers == b.modifiers && a.key == b.key,
        _ => false,
    }
}

pub fn is_default(id: &str, key: &str) -> bool {
    find(id).is_some_and(|s| same(s.default, key))
}

/// Why `key` cannot become the shortcut `id`, if it cannot.
pub fn refusal(id: &str, key: &str, custom: &BTreeMap<String, String>) -> Option<String> {
    let Ok(stroke) = Keystroke::parse(key) else { return Some(t("没有认出这个按键。").into()) };
    let m = stroke.modifiers;
    // Going back out of a library is Esc's own last step, so Esc is the one bare key it may have back.
    if id == "leave" && same(ESCAPE, key) { return None }
    let function_key = stroke.key.len() > 1 && stroke.key.starts_with('f') && stroke.key[1..].parse::<u8>().is_ok();
    if !(m.control || m.alt || m.platform || function_key) {
        return Some(if cfg!(target_os = "macos") { t("快捷键需要带上 ⌘、⌃ 或 ⌥，或者使用 F1–F12。").into() } else { t("快捷键需要带上 Ctrl 或 Alt，或者使用 F1–F12。").into() });
    }
    if EDITING.iter().any(|e| same(e, key)) { return Some(tf!("{} 用于文本编辑（全选、复制、剪切、粘贴、撤销、重做），不能改作他用。", "{} is reserved for text editing (select all, copy, cut, paste, undo and redo).", pretty(key))) }
    if same(TRASH, key) { return Some(tf!("{} 用于把选中的文献移到回收站，不能改作他用。", "{} is reserved for moving selected papers to trash.", pretty(key))) }
    SHORTCUTS.iter().find(|s| s.id != id && in_manuscript(s.id) == in_manuscript(id) && same(&key_of(s.id, custom), key)).map(|other| tf!("{} 已用于「{}」。先修改或移除那个快捷键。", "{} is already used for “{}”. Change or remove that shortcut first.", pretty(key), t(other.label)))
}

/// The keys in force, for a view that is drawn while the workspace cannot be read (a paper's own window).
struct InForce(BTreeMap<String, String>);
impl Global for InForce {}

/// How the key of a shortcut in force is shown; empty when it has none.
pub fn shown(id: &str, cx: &App) -> String {
    cx.try_global::<InForce>().map(|keys| pretty(&key_of(id, &keys.0))).unwrap_or_default()
}

/// Replace every key binding: the text field's, Esc, and the shortcuts as changed by `custom`.
pub fn rebuild(custom: &BTreeMap<String, String>, cx: &mut App) {
    cx.set_global(InForce(custom.clone()));
    cx.clear_key_bindings();
    crate::input::bind_keys(cx);
    let context = Some("Workspace");
    // Copying what is selected in a PDF or in an answer: the text fields have the same key for their own selection.
    // Esc goes back out of the library at its last step while `leave` is Esc; a key of its own for `leave` does all
    // Esc does, layer by layer, and that last step too (it is Esc's action, so a PDF or a field hears it first as well).
    let leave = key_of("leave", custom);
    let esc_leaves = same(&leave, ESCAPE);
    let mut bindings = vec![KeyBinding::new(ESCAPE, Dismiss { leave: esc_leaves }, context), KeyBinding::new("secondary-c", crate::pdf::CopySelection, Some("PdfView")), KeyBinding::new("secondary-c", CopyPicked, context)];
    // Pasting over the list of papers what the clipboard holds of identifiers, addresses or a reference file's text
    // (`Workspace::paste_to_add`): a text field with the keyboard has the same key for itself.
    bindings.push(KeyBinding::new("secondary-v", PasteHere, context));
    // A mark chosen on a PDF page is removed with Delete or Backspace; with none chosen the key goes on (`TrashSelected`).
    bindings.extend(["delete", "backspace"].map(|key| KeyBinding::new(key, crate::pdf::RemoveChosen, Some("PdfView"))));
    // A change of the marks on a PDF is taken back and done again with the text field's keys; a field writing a note
    // or a text box is deeper and keeps them. Ctrl+Y as well off macOS, where it is the habit; no field has it.
    bindings.extend([KeyBinding::new("secondary-z", crate::pdf::UndoMark, Some("PdfView")), KeyBinding::new("secondary-shift-z", crate::pdf::RedoMark, Some("PdfView"))]);
    if !cfg!(target_os = "macos") { bindings.push(KeyBinding::new("ctrl-y", crate::pdf::RedoMark, Some("PdfView && !TextInput"))) }
    // Moving in the list of papers and in an open menu: fixed keys, as the text field's are. A text field
    // with the keyboard hears its own arrows, Enter and Delete first.
    bindings.extend([
        KeyBinding::new("up", MoveUp, context),
        KeyBinding::new("down", MoveDown, context),
        KeyBinding::new("left", MoveLeft, context),
        KeyBinding::new("right", MoveRight, context),
        KeyBinding::new("pageup", MovePageUp, context),
        KeyBinding::new("pagedown", MovePageDown, context),
        KeyBinding::new("home", MoveFirst, context),
        KeyBinding::new("end", MoveLast, context),
        KeyBinding::new("shift-up", MarkUp, context),
        KeyBinding::new("shift-down", MarkDown, context),
        KeyBinding::new("secondary-a", MarkAll, context),
        KeyBinding::new("enter", OpenSelected, context),
        KeyBinding::new("delete", TrashSelected, context),
        KeyBinding::new(TRASH, TrashSelected, context),
    ]);
    // Screening: a decision is one key. Not while typing: a letter there is a letter.
    let screening = Some("Workspace && !TextInput");
    for key in ["y", "1"] { bindings.push(KeyBinding::new(key, DecideIncluded, screening)) }
    for key in ["u", "2"] { bindings.push(KeyBinding::new(key, DecideUncertain, screening)) }
    for key in ["n", "3"] { bindings.push(KeyBinding::new(key, DecideIrrelevant, screening)) }
    for key in ["p", "0"] { bindings.push(KeyBinding::new(key, DecidePending, screening)) }
    bindings.extend([KeyBinding::new("space", TickSuggestion, screening), KeyBinding::new("x", StrikeOut, screening)]);
    // What is picked in the column beside the conversation (`audit_desk.rs`); anywhere else the key goes on.
    bindings.extend([KeyBinding::new("backspace", UntickShown, Some("Workspace && !TextInput && !PdfView && !MindMap")), KeyBinding::new("delete", RemoveShown, Some("Workspace && !TextInput && !PdfView && !MindMap"))]);
    bindings.extend([KeyBinding::new("shift-left", MarkLeft, Some("Workspace && !TextInput && !PdfView && !MindMap")), KeyBinding::new("shift-right", MarkRight, Some("Workspace && !TextInput && !PdfView && !MindMap"))]);
    let column = Some("Workspace && !TextInput && !PdfView && !MindMap");
    bindings.extend([KeyBinding::new("alt-down", RowMore, column), KeyBinding::new("alt-up", RowFewer, column), KeyBinding::new("alt-right", ColumnMore, column), KeyBinding::new("alt-left", ColumnFewer, column)]);
    // A list gone through without the arrows, where one is (`audit_desk.rs`); anywhere else the key goes on.
    bindings.extend([KeyBinding::new("j", StepDown, screening), KeyBinding::new("k", StepUp, screening)]);
    bindings.extend([KeyBinding::new("a", TakeSuggestion, screening), KeyBinding::new("s", StarScreened, screening), KeyBinding::new("t", TranslateScreened, screening), KeyBinding::new("z", UndoDecision, screening), KeyBinding::new("g", AskAssistant, screening)]);
    // ⌘Z / Ctrl+Z as well, everywhere else than where Undo means something already: a text field, a PDF's marks
    // (deeper, so theirs anyway) and a mind map, which hears the key itself and would never get it after an action.
    // Off the 筛选 page the workspace lets it go on (`Workspace::undo_key`).
    bindings.push(KeyBinding::new("secondary-z", UndoScreening, Some("Workspace && !TextInput && !PdfView && !MindMap")));
    // And done again, for the pages of PDF 模式 (`pdf_mode.rs`); anywhere else the workspace lets the key go on.
    bindings.push(KeyBinding::new("secondary-shift-z", RedoPages, Some("Workspace && !TextInput && !PdfView && !MindMap")));
    if !cfg!(target_os = "macos") { bindings.push(KeyBinding::new("ctrl-y", RedoPages, Some("Workspace && !TextInput && !PdfView && !MindMap"))) }
    for shortcut in &SHORTCUTS {
        let key = key_of(shortcut.id, custom);
        // A key from a hand-edited settings.json may not parse; `KeyBinding::new` would panic on it.
        if key.is_empty() || Keystroke::parse(&key).is_err() { continue }
        bindings.push(match shortcut.id {
            "leave" if esc_leaves => continue,
            "leave" => KeyBinding::new(&key, Dismiss { leave: true }, context),
            "palette" => KeyBinding::new(&key, ShowPalette, context),
            "settings" => KeyBinding::new(&key, ShowSettings, context),
            "home" => KeyBinding::new(&key, ShowHome, context),
            "new-library" => KeyBinding::new(&key, NewLibrary, context),
            "search" => KeyBinding::new(&key, FocusSearch, context),
            "add" => KeyBinding::new(&key, AddPaper, context),
            "import-pdf" => KeyBinding::new(&key, ImportPdf, context),
            "shelve" => KeyBinding::new(&key, ShelvePaper, context),
            "ask" => KeyBinding::new(&key, AskLibrary, context),
            "sidebar" => KeyBinding::new(&key, ToggleSidebar, context),
            "reading" => KeyBinding::new(&key, ToggleReading, context),
            "zoom-in" => KeyBinding::new(&key, ZoomIn, context),
            "zoom-out" => KeyBinding::new(&key, ZoomOut, context),
            "zoom-fit" => KeyBinding::new(&key, ZoomFit, context),
            "write-find" => KeyBinding::new(&key, FindCandidates, context),
            "write-figures" => KeyBinding::new(&key, OpenWriteFigures, context),
            "write-mode" => KeyBinding::new(&key, SwitchWriteMode, context),
            // Heard in the manuscript's field, deeper than the workspace: before a window shortcut on the same key.
            "bold" => KeyBinding::new(&key, crate::input::Bold, Some("Markdown")),
            "italic" => KeyBinding::new(&key, crate::input::Italic, Some("Markdown")),
            "underline" => KeyBinding::new(&key, crate::input::Underline, Some("Markdown")),
            "back" => KeyBinding::new(&key, PaperBack, context),
            "forward" => KeyBinding::new(&key, PaperForward, context),
            _ => KeyBinding::new(&key, ToggleDetail, context),
        });
    }
    // A paper's own window (reader.rs) has the PDF's sizes too.
    for (id, binding) in [("zoom-in", 0), ("zoom-out", 1), ("zoom-fit", 2)] {
        let key = key_of(id, custom);
        if key.is_empty() || Keystroke::parse(&key).is_err() { continue }
        bindings.push(match binding { 0 => KeyBinding::new(&key, ZoomIn, Some("Reader")), 1 => KeyBinding::new(&key, ZoomOut, Some("Reader")), _ => KeyBinding::new(&key, ZoomFit, Some("Reader")) });
    }
    // The same key in a PDF with the keyboard looks in the file: the deeper context is heard first. A paper's own
    // window has nothing else to look in, so there the key is the file's wherever the keyboard is.
    let search = key_of("search", custom);
    if !search.is_empty() && Keystroke::parse(&search).is_ok() { bindings.extend(["PdfView", "Reader"].map(|context| KeyBinding::new(&search, crate::pdf::FindInPdf, Some(context)))) }
    bindings.extend(crate::background::bindings());
    cx.bind_keys(bindings);
}

/// A key as people read it: `Ctrl + Shift + H`, or `⇧⌘H` on macOS.
pub fn pretty(key: &str) -> String {
    let Ok(stroke) = Keystroke::parse(key) else { return key.to_string() };
    let m = stroke.modifiers;
    let name = match stroke.key.as_str() {
        ESCAPE => "Esc".to_string(),
        "space" => "Space".to_string(),
        "enter" => "Enter".to_string(),
        "backspace" => if cfg!(target_os = "macos") { "⌫" } else { "Backspace" }.to_string(),
        "delete" => if cfg!(target_os = "macos") { "⌦" } else { "Delete" }.to_string(),
        "tab" => "Tab".to_string(),
        "up" => "↑".to_string(),
        "down" => "↓".to_string(),
        "left" => "←".to_string(),
        "right" => "→".to_string(),
        "pageup" => "Page Up".to_string(),
        "pagedown" => "Page Down".to_string(),
        "home" => "Home".to_string(),
        "end" => "End".to_string(),
        other => other.to_uppercase(),
    };
    if cfg!(target_os = "macos") {
        let mut text = String::new();
        for (on, symbol) in [(m.control, "⌃"), (m.alt, "⌥"), (m.shift, "⇧"), (m.platform, "⌘")] {
            if on { text.push_str(symbol) }
        }
        text + &name
    } else {
        let mut parts = vec![];
        for (on, word) in [(m.control, "Ctrl"), (m.alt, "Alt"), (m.shift, "Shift"), (m.platform, if cfg!(target_os = "windows") { "Win" } else { "Super" })] {
            if on { parts.push(word.to_string()) }
        }
        parts.push(name);
        parts.join(" + ")
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring in gpui's own `test` attribute.
    use super::{SHORTCUTS, is_default, key_of, pretty, refusal, same};
    use std::collections::BTreeMap;

    #[test]
    fn keys() {
        let mut custom = BTreeMap::new();
        assert!(same(&key_of("search", &custom), "secondary-f") && is_default("search", if cfg!(target_os = "macos") { "cmd-f" } else { "ctrl-f" }));
        assert_eq!(refusal("search", "alt-f", &custom), None);
        // Bare keys, editing keys and keys in use are refused; a function key is fine.
        assert!(refusal("search", "f", &custom).is_some() && refusal("search", "shift-f", &custom).is_some());
        assert!(refusal("search", "secondary-c", &custom).unwrap().contains("文本编辑"));
        assert!(refusal("search", "secondary-n", &custom).unwrap().contains("通过 DOI / PMID 添加文献"));
        assert_eq!(refusal("search", "f3", &custom), None);
        // Esc is refused everywhere but as the key that leaves a library, whose default it is.
        assert!(refusal("search", "escape", &custom).is_some() && refusal("leave", "escape", &custom).is_none());
        assert!(refusal("leave", "f2", &custom).is_none() && refusal("leave", "q", &custom).is_some());
        // Its own key is no conflict; a removed shortcut frees its key.
        assert_eq!(refusal("search", "secondary-f", &custom), None);
        custom.insert("add".to_string(), String::new());
        assert_eq!((key_of("add", &custom), refusal("search", "secondary-n", &custom)), (String::new(), None));
        // Every default is distinct and acceptable.
        for s in &SHORTCUTS {
            assert_eq!(refusal(s.id, s.default, &BTreeMap::new()), None, "{}", s.id);
        }
        // Bold and italic share keys with the window's shortcuts, not with each other.
        assert_eq!(refusal("bold", "secondary-f", &custom), None);
        assert!(refusal("bold", "secondary-i", &custom).unwrap().contains("斜体"));
        assert!(refusal("search", "secondary-shift-i", &custom).unwrap().contains("资料库"));
        if !cfg!(target_os = "macos") {
            assert_eq!((pretty("ctrl-shift-h"), pretty("secondary-,"), pretty("f3")), ("Ctrl + Shift + H".to_string(), "Ctrl + ,".to_string(), "F3".to_string()));
        }
    }
}
