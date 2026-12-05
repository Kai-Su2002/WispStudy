//! What the hands expect of a list: the arrow keys move in the papers on
//! show (and in an open menu), Enter opens, Delete moves to the trash; and a
//! right click opens a menu of what can be done with the thing under it.

use crate::i18n::t;
use crate::app::{Cmd, Library, MenuItem, MenuKind, Page, Tab, Talk, Workspace};
use gpui::*;
use wisp_core::model::READINGS;

/// A key that moves: in an open menu, else in the list of papers on show.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Nav {
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    First,
    Last,
    /// Enter.
    Open,
    /// Delete, or ⌘⌫ / Ctrl+Backspace.
    Trash,
    /// Shift with an arrow: the marked stretch reaches a row further. ⌘A / Ctrl+A: every paper on show.
    MarkUp,
    MarkDown,
    MarkAll,
    /// Shift with ← and →, heard only where there is something to move sideways (`Workspace::picture_moves`).
    MarkLeft,
    MarkRight,
}

impl Workspace {
    /// What a right click on something does: the menu of `kind`, where the pointer is.
    pub fn on_context(&self, kind: MenuKind, cx: &mut Context<Self>) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
            // The innermost thing under the pointer answers; what it lies in stays quiet.
            cx.stop_propagation();
            this.open_menu(kind.clone(), event.position, cx);
        })
    }

    /// A right click on a row of the list: on one of several marked papers, the menu for all of them;
    /// on any other, that paper's own (and the marking ends).
    pub fn on_paper_context(&self, id: String, cx: &mut Context<Self>) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            let Some(lib) = this.lib.as_mut() else { return };
            let kind = if lib.marked.len() > 1 && lib.marked.contains(&id) {
                // In the order of the list, whatever order they were marked in.
                MenuKind::Papers(lib.shown.iter().map(|&i| lib.papers[i].id.clone()).filter(|id| lib.marked.contains(id)).collect())
            } else {
                if !lib.marked.contains(&id) { lib.marked.clear() }
                MenuKind::Paper(id.clone())
            };
            this.open_menu(kind, event.position, cx);
        })
    }

    /// A click on a button inside a row that answers clicks itself: the button's command, not the row's.
    pub fn on_alone(&self, cmd: Cmd, cx: &mut Context<Self>) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, _: &ClickEvent, window, cx| {
            cx.stop_propagation();
            this.run(cmd.clone(), window, cx);
        })
    }

    /// A right click on a row of the trash: on one of several chosen papers, the menu for all of them;
    /// on any other, that paper's own (and the choice ends).
    pub fn on_trashed_context(&self, id: String, cx: &mut Context<Self>) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            let Some(lib) = this.lib.as_mut() else { return };
            let kind = if lib.trash_chosen.len() > 1 && lib.trash_chosen.contains(&id) {
                MenuKind::TrashedMany(lib.trash_chosen_ids())
            } else {
                if !lib.trash_chosen.contains(&id) { (lib.trash_chosen, lib.trash_anchor) = (vec![], None) }
                MenuKind::Trashed(id.clone())
            };
            this.open_menu(kind, event.position, cx);
        })
    }

    /// A click on a row of the trash, or on its box. Alone it chooses that paper only; ⌘ / Ctrl, or the
    /// box, adds it to the chosen ones or takes it out; Shift chooses every paper from where the choosing started.
    pub fn choose_trashed(&mut self, id: &str, toggle: bool, stretch: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let ids: Vec<String> = lib.trash.iter().map(|entry| entry.paper.id.clone()).collect();
        let place = |id: &str| ids.iter().position(|other| other == id);
        if stretch {
            let from = lib.trash_anchor.clone().filter(|id| place(id).is_some()).unwrap_or_else(|| id.to_string());
            let (Some(a), Some(b)) = (place(&from), place(id)) else { return };
            lib.trash_chosen = ids[a.min(b)..=a.max(b)].to_vec();
            lib.trash_anchor = Some(from);
        } else {
            if toggle {
                match lib.trash_chosen.iter().position(|other| other == id) {
                    Some(at) => { lib.trash_chosen.remove(at); }
                    None => lib.trash_chosen.push(id.to_string()),
                }
            } else {
                lib.trash_chosen = vec![id.to_string()];
            }
            lib.trash_anchor = Some(id.to_string());
        }
        // The keyboard stays with the page, for ⌘A, Delete and Esc.
        window.focus(&self.focus);
        cx.notify();
    }

    /// ⌘A and Delete on the trash page: every paper chosen; the chosen ones deleted for good, after asking.
    fn trash_nav(&mut self, nav: Nav, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        match nav {
            Nav::MarkAll => self.run(Cmd::ChooseAllTrash(true), window, cx),
            Nav::Trash if !lib.trash_chosen.is_empty() => self.run(Cmd::AskDeletePapers(lib.trash_chosen_ids()), window, cx),
            _ => {}
        }
        cx.notify();
    }

    /// A click on a row with a key held. ⌘ / Ctrl: the paper joins the marked ones or leaves them
    /// (the paper on show is the first of them). Shift: every paper from where the marking started to this one.
    pub fn mark(&mut self, id: &str, stretch: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let ids: Vec<String> = lib.shown.iter().map(|&i| lib.papers[i].id.clone()).collect();
        let place = |id: &str| ids.iter().position(|other| other == id);
        if stretch {
            let from = lib.anchor.clone().or(lib.selected.clone()).filter(|id| place(id).is_some()).unwrap_or_else(|| id.to_string());
            let (Some(a), Some(b)) = (place(&from), place(id)) else { return };
            lib.marked = ids[a.min(b)..=a.max(b)].to_vec();
            (lib.anchor, lib.cursor) = (Some(from), Some(id.to_string()));
        } else {
            if lib.marked.is_empty() && let Some(shown) = lib.selected.clone().filter(|shown| shown != id) { lib.marked.push(shown) }
            match lib.marked.iter().position(|other| other == id) {
                Some(at) => { lib.marked.remove(at); }
                None => lib.marked.push(id.to_string()),
            }
            (lib.anchor, lib.cursor) = (Some(id.to_string()), None);
        }
        // Several papers have no panel of one; the keyboard stays with the list.
        if lib.marked.len() > 1 { self.select(None, window, cx) }
        window.focus(&self.focus);
        cx.notify();
    }

    /// What is done with several papers at once.
    pub(crate) fn run_batch(&mut self, cmd: Cmd, window: &mut Window, cx: &mut Context<Self>) {
        // Each paper read, changed and written; the list is read again once.
        let each = |this: &mut Self, ids: &[String], cx: &mut Context<Self>, edit: &dyn Fn(&mut wisp_core::model::Paper)| {
            this.change(cx, |lib| {
                for id in ids {
                    let mut paper = lib.store.get_paper(id)?;
                    edit(&mut paper);
                    lib.store.save_paper(&mut paper)?;
                }
                Ok(())
            })
        };
        match cmd {
            Cmd::AskPapers(ids) => {
                // A conversation of its own: what was being asked before is kept in the history.
                self.run(Cmd::NewChat(Talk::Library), window, cx);
                if let Some(lib) = self.lib.as_mut() { lib.asked = ids }
                self.run(Cmd::SetPage(Page::Ask), window, cx);
            }
            Cmd::StarPapers(ids, starred) => {
                each(self, &ids, cx, &|paper| paper.starred = starred);
            }
            Cmd::ReadPapers(ids, value) => {
                each(self, &ids, cx, &|paper| paper.reading = value.clone());
            }
            Cmd::FindPdfsOf(ids) => {
                for id in ids { self.fetch_start(Some(id), cx) }
            }
            Cmd::AskTrashPapers(ids) => {
                self.modal_error.clear();
                self.modal = Some(crate::app::Modal::Confirm { title: tf!("把 {} 篇文献移到回收站？", "Move {} papers to trash?", ids.len()), message: t("它们的笔记、词条和 PDF 都留着，可以在回收站里恢复。").into(), action: t("移到回收站").into(), cmd: Cmd::TrashPapers(ids) });
            }
            Cmd::TrashPapers(ids) => {
                self.modal = None;
                let done = self.change(cx, |lib| {
                    for id in &ids { lib.store.trash_paper(id)? }
                    Ok(())
                });
                if done { self.say(tf!("已把 {} 篇文献移到回收站。", "Moved {} papers to trash.", ids.len()), cx) }
                window.focus(&self.focus);
            }
            _ => {}
        }
    }

    /// The items of a right-click menu, and the ones a line is drawn above.
    pub(crate) fn context_menu(&self, kind: &MenuKind) -> (Vec<MenuItem>, Vec<usize>) {
        let item = |label: &str, cmd: Cmd| MenuItem { label: label.to_string().into(), checked: false, note: None, cmd };
        let (mut items, mut breaks) = (vec![], vec![]);
        let Some(lib) = &self.lib else { return (items, breaks) };
        match kind {
            MenuKind::Paper(id) => {
                let Some(p) = lib.paper(id) else { return (items, breaks) };
                let pdf = lib.pdf_file(id);
                if pdf.is_some() { items.push(item(t("打开 PDF"), Cmd::OpenPaper(id.clone(), Tab::Pdf))) }
                // Its PDF in a window of its own, the library's window left free (#194).
                if pdf.is_some() { items.push(item(t("在新窗口中阅读"), Cmd::PaperWindow(id.clone()))) }
                items.push(item(t("查看信息"), Cmd::OpenPaper(id.clone(), Tab::Info)));
                items.push(item(t("就这篇提问"), Cmd::OpenPaper(id.clone(), Tab::Ask)));
                items.push(item(t("从这篇出发探索…"), Cmd::Explore(crate::explore::Do::Start(vec![id.clone()]))));
                // Beside another paper on show: this one in a pane of its own, to read the two side by side (#194).
                if lib.pins.iter().any(|pin| &pin.paper == id) {
                    items.push(item(t("关掉旁边这一栏"), Cmd::ClosePane(id.clone())));
                } else if pdf.is_some() && lib.selected.as_ref().is_some_and(|shown| shown != id) && lib.pins.len() < crate::app::MAX_PINS {
                    items.push(item(t("放在旁边一栏对照"), Cmd::PanePaper(id.clone())));
                }

                breaks.push(items.len());
                items.push(item(if p.starred { t("取消收藏") } else { t("收藏") }, Cmd::ToggleStar(id.clone())));
                for (value, label) in READINGS {
                    let label = t(label);
                    items.push(MenuItem { label: tf!("标为{label}", "Mark as {label}").into(), checked: p.reading == value, note: None, cmd: Cmd::SetReading(id.clone(), value.into()) });
                }
                // The dialog of several papers marked, for this one (#412): where it stands in that menu.
                items.push(item(t("管理标签…"), Cmd::TagPapers(vec![id.clone()])));

                breaks.push(items.len());
                items.push(item(t("编辑题目、信息与词条…"), Cmd::EditPaper(id.clone())));
                if p.doi.is_empty() && p.pmid.is_empty() { items.push(item(t("按题目补全…"), Cmd::CompletePaper(id.clone()))) } else { items.push(item(if p.doi.is_empty() { t("按 PMID 补全…") } else { t("按 DOI 补全…") }, Cmd::CompleteById(id.clone()))) }
                items.push(item(if pdf.is_some() { t("再添加一个文件…") } else { t("添加 PDF 或附件…") }, Cmd::AttachPdf(id.clone())));
                // A supplement taken in on its own: its file under the paper it belongs to.
                if self.can_file(std::slice::from_ref(id)) { items.push(item(t("归入已有文献…"), Cmd::AskFileInto(vec![id.clone()]))) }
                if pdf.is_none() && wisp_core::openaccess::lookable(p) { items.push(item(t("查找开放全文"), Cmd::FindPdfs(Some(id.clone())))) }
                if !p.doi.is_empty() { items.push(item(t("核对撤稿"), Cmd::Retractions(crate::retractions::Do::Check(vec![id.clone()])))) }
                if !lib.fields.is_empty() { items.push(item(t("让助手填写词条…"), Cmd::Extract(crate::extract::Do::Open(Some(vec![id.clone()]))))) }

                breaks.push(items.len());
                items.push(item(t("复制题目"), Cmd::CopyText(p.title.clone())));
                if !p.doi.is_empty() { items.push(item(t("复制 DOI"), Cmd::CopyText(p.doi.clone()))) }
                items.push(item(t("复制 BibTeX"), Cmd::CopyText(wisp_core::export::bibtex(&[p]))));
                if !p.link().is_empty() { items.push(item(t("打开网页"), Cmd::OpenLink(id.clone()))) }
                if let Some(file) = pdf { items.push(item(reveal_label(), Cmd::RevealFile(file.id.clone()))) }

                breaks.push(items.len());
                // The one PDF read in a conversation of its own goes by the name its button has.
                if self.shelvable().as_deref() == Some(id.as_str()) {
                    items.push(item(t("收进文献库…"), Cmd::Shelve(crate::shelve::Do::Ask)));
                } else if !self.move_targets().is_empty() {
                    items.push(item(t("移到文献库…"), Cmd::AskMovePapers(vec![id.clone()])));
                    items.push(item(t("复制到文献库…"), Cmd::AskCopyPapers(vec![id.clone()])));
                }
                items.push(MenuItem { label: t("移到回收站").into(), checked: false, note: Some(crate::shortcuts::pretty("secondary-backspace").into()), cmd: Cmd::TrashPaper(id.clone()) });
            }
            // The 信息 tab's ⋯ (detail.rs): the paper's filing and removing, by the names and notes of the menu above.
            MenuKind::PaperMore(id) => {
                if lib.paper(id).is_none() { return (items, breaks) }
                if self.can_file(std::slice::from_ref(id)) { items.push(item(t("归入已有文献…"), Cmd::AskFileInto(vec![id.clone()]))) }
                // The one PDF read in a conversation of its own goes by the name its button has.
                if self.shelvable().as_deref() == Some(id.as_str()) {
                    items.push(item(t("收进文献库…"), Cmd::Shelve(crate::shelve::Do::Ask)));
                } else if !self.move_targets().is_empty() {
                    items.push(item(t("移到文献库…"), Cmd::AskMovePapers(vec![id.clone()])));
                    items.push(item(t("复制到文献库…"), Cmd::AskCopyPapers(vec![id.clone()])));
                }
                if !items.is_empty() { breaks.push(items.len()) }
                items.push(MenuItem { label: t("移到回收站").into(), checked: false, note: Some(crate::shortcuts::pretty("secondary-backspace").into()), cmd: Cmd::TrashPaper(id.clone()) });
            }
            MenuKind::Papers(ids) => {
                let papers: Vec<&wisp_core::model::Paper> = ids.iter().filter_map(|id| lib.paper(id)).collect();
                if papers.is_empty() { return (items, breaks) }
                let count = papers.len();
                items.push(item(&tf!("就这 {count} 篇提问", "Ask about these {count} papers"), Cmd::AskPapers(ids.clone())));
                if count <= wisp_core::explore::MOST_FROM { items.push(item(&tf!("从这 {count} 篇出发探索…", "Explore from these {count} papers…"), Cmd::Explore(crate::explore::Do::Start(ids.clone())))) }
                items.push(item(&tf!("这 {count} 篇的引文图", "Citation graph of these {count} papers"), Cmd::CiteGraph(crate::cite_graph::Do::Of(ids.clone()))));

                breaks.push(items.len());
                let starred = papers.iter().all(|p| p.starred);
                items.push(item(if starred { t("取消收藏") } else { t("收藏") }, Cmd::StarPapers(ids.clone(), !starred)));
                for (value, label) in READINGS {
                    let label = t(label);
                    items.push(MenuItem { label: tf!("标为{label}", "Mark as {label}").into(), checked: papers.iter().all(|p| p.reading == value), note: None, cmd: Cmd::ReadPapers(ids.clone(), value.into()) });
                }
                items.push(item(t("管理标签…"), Cmd::TagPapers(ids.clone())));
                if self.can_file(ids) { items.push(item(t("归入已有文献…"), Cmd::AskFileInto(ids.clone()))) }
                // Those without a PDF that have a number to be looked up by.
                let lacking: Vec<String> = papers.iter().filter(|p| lib.pdf_file(&p.id).is_none() && wisp_core::openaccess::lookable(p)).map(|p| p.id.clone()).collect();
                if !lacking.is_empty() { items.push(MenuItem { label: t("查找开放全文").into(), checked: false, note: Some(tf!("{} 篇缺 PDF", "{} missing PDFs", lacking.len()).into()), cmd: Cmd::FindPdfsOf(lacking) }) }
                // Those without an abstract or a number: their records looked up, and a table to go over (批量补全).
                let wanting: Vec<String> = papers.iter().filter(|p| crate::complete_many::wanting(p)).map(|p| p.id.clone()).collect();
                if !wanting.is_empty() { items.push(MenuItem { label: t("补全题录").into(), checked: false, note: Some(tf!("{} 篇缺摘要或编号", "{} missing abstract or ID", wanting.len()).into()), cmd: Cmd::CompleteMany(crate::complete_many::Do::Start(wanting)) }) }
                if papers.iter().any(|p| !p.doi.is_empty()) { items.push(item(t("核对撤稿"), Cmd::Retractions(crate::retractions::Do::Check(ids.clone())))) }

                breaks.push(items.len());
                items.push(item(t("批量翻译标题"), Cmd::TranslatePapers(ids.clone(), wisp_core::translation::Field::Title)));
                items.push(item(t("批量翻译摘要"), Cmd::TranslatePapers(ids.clone(), wisp_core::translation::Field::Abstract)));
                items.push(item(t("让助手填写词条…"), Cmd::Extract(crate::extract::Do::Open(Some(ids.clone())))));

                breaks.push(items.len());
                items.push(item(t("复制题目"), Cmd::CopyText(papers.iter().map(|p| p.title.as_str()).collect::<Vec<_>>().join("\n"))));
                items.push(item(t("复制 BibTeX"), Cmd::CopyText(wisp_core::export::bibtex(&papers))));

                breaks.push(items.len());
                if !self.move_targets().is_empty() {
                    items.push(item(&tn!("把 {n} 篇移到文献库…", "Move {n} to library…", count, "paper"), Cmd::AskMovePapers(ids.clone())));
                    items.push(item(&tn!("把 {n} 篇复制到文献库…", "Copy {n} to library…", count, "paper"), Cmd::AskCopyPapers(ids.clone())));
                }
                items.push(MenuItem { label: tf!("把 {count} 篇移到回收站…", "Move {count} papers to trash…").into(), checked: false, note: Some(crate::shortcuts::pretty("secondary-backspace").into()), cmd: Cmd::AskTrashPapers(ids.clone()) });
            }
            MenuKind::Trashed(id) => {
                items.push(item(t("恢复"), Cmd::RestorePaper(id.clone())));
                items.push(item(t("彻底删除…"), Cmd::AskDeletePaper(id.clone())));
            }
            MenuKind::TrashedMany(ids) => {
                let count = ids.len();
                items.push(item(&tf!("恢复 {count} 篇", "Restore {count} papers"), Cmd::RestorePapers(ids.clone())));
                items.push(item(&tf!("彻底删除 {count} 篇…", "Delete {count} papers permanently…"), Cmd::AskDeletePapers(ids.clone())));
            }
            MenuKind::File(id) => {
                let Some(file) = lib.files.iter().find(|f| f.id == *id) else { return (items, breaks) };
                // A wrong file put right where it is: another in its place, and what it is noted down (#359).
                items.push(item(t("换成另一个文件…"), Cmd::SwapFile(id.clone())));
                items.push(item(if file.note.is_empty() { t("添加备注…") } else { t("编辑备注…") }, Cmd::EditFileNote(id.clone())));
                breaks.push(items.len());
                items.push(item(t("用系统应用打开"), Cmd::OpenFile(id.clone())));
                items.push(item(reveal_label(), Cmd::RevealFile(id.clone())));
                items.push(item(t("复制文件名"), Cmd::CopyText(file.title.clone())));
                if file.kind == "fulltext" { items.push(item(t("重新读取文字"), Cmd::RereadFile(id.clone()))) }
                if file.format == "pdf" && !lib.shrinking.contains(id) && !lib.shrunk.contains(id) && !lib.no_smaller.contains(id) { items.push(item(t("压缩 PDF"), Cmd::CompressFile(id.clone()))) }
                if file.format == "pdf" { items.push(item(t("导出带标注的 PDF…"), Cmd::ExportMarkedPdf(id.clone()))) }
                breaks.push(items.len());
                items.push(item(t("移除附件"), Cmd::RemoveFile(id.clone())));
            }
            MenuKind::Tag(tag) => {
                // What a plain click, a ⌘ / Ctrl-click and an ⌥ / Alt-click on the row do, by name.
                let f = &lib.filters;
                let listed = lib.page == Page::Papers;
                if listed && f.excluded(tag) {
                    items.push(item(t("取消排除"), Cmd::ExcludeTag(tag.clone())));
                } else {
                    let only = listed && f.tags.len() == 1 && f.chosen(tag);
                    items.push(item(if only { t("不再只看这个标签") } else { t("只看这个标签") }, Cmd::ClickTag(tag.clone(), false)));
                    if listed && !f.tags.is_empty() && !only { items.push(MenuItem { label: (if f.chosen(tag) { t("不再要求这个标签") } else { t("同时要有这个标签") }).into(), checked: false, note: Some(held_click(false).into()), cmd: Cmd::ClickTag(tag.clone(), true) }) }
                    items.push(MenuItem { label: t("排除此标签").into(), checked: false, note: Some(held_click(true).into()), cmd: Cmd::ExcludeTag(tag.clone()) });
                }
                breaks.push(items.len());
                // To the very top of its branch, again too: a few of them are put in order by taking them there one after another.
                let (look, key) = (&lib.info.tag_look, wisp_core::filter::branch_key(tag));
                if look.place(&key) != Some(0) { items.push(item(if look.pinned(tag) { t("移到最前") } else { t("置顶") }, Cmd::TagList(crate::tag_list::Do::Pin(tag.clone(), true)))) }
                if look.pinned(tag) { items.push(item(t("取消置顶"), Cmd::TagList(crate::tag_list::Do::Pin(tag.clone(), false)))) }
                items.push(item(t("重命名…"), Cmd::RenameTag(tag.clone())));
                items.push(item(t("复制标签名"), Cmd::CopyText(tag.clone())));
                breaks.push(items.len());
                items.push(item(t("去掉这个标签…"), Cmd::AskRemoveTag(tag.clone())));
            }
            MenuKind::Conversation(paper, id) => {
                items.push(item(t("接着问下去"), Cmd::OpenChat(*paper, id.clone())));
                items.push(item(t("重命名…"), Cmd::AskRenameChat(*paper, id.clone())));
                breaks.push(items.len());
                items.push(item(t("删除这次对话…"), Cmd::AskRemoveChat(*paper, id.clone())));
            }
            MenuKind::Text(text) => {
                // Words of 讨论本句 selected: they can go before the next question (`write_discuss.rs`).
                if self.discuss_picked() && self.picked.as_ref().is_some_and(|picked| picked.text.as_ref() == text.as_str()) { items.push(item(t("引用追问"), Cmd::Translate(crate::write_translate::Do::DiscussQuote))) }
                if self.picked.as_ref().is_some_and(|picked| picked.text.as_ref() == text.as_str() && !picked.chosen().is_empty()) { items.push(MenuItem { label: t("复制").into(), checked: false, note: Some(crate::shortcuts::pretty("secondary-c").into()), cmd: Cmd::CopySelected }) }
                items.push(item(t("复制全部"), Cmd::CopyText(text.clone())));
            }
            MenuKind::ReadPiece(section, piece, facing) => {
                // What is selected there: the same actions by the same names as beside it.
                if lib.writing.read.pick.as_ref().is_some_and(|pick| pick.section == *section && pick.piece == *piece && pick.facing == *facing && pick.selects()) {
                    if lib.writing.translate.editing.is_some() && self.translate_shown().is_some() { items.push(item(t("引用追问"), Cmd::Translate(crate::write_translate::Do::DiscussQuote))) }
                    if self.agent_beside() { items.push(item(t("引用到对话"), Cmd::Agent(crate::write_agent::Do::Quote(crate::write_agent::Source::Read)))) }
                    items.push(item(t("批注"), Cmd::Read(crate::write_read::Do::Comment)));
                    items.push(MenuItem { label: t("复制").into(), checked: false, note: Some(crate::shortcuts::pretty("secondary-c").into()), cmd: Cmd::Read(crate::write_read::Do::Copy) });
                    items.push(item(t("编辑这里"), Cmd::Read(crate::write_read::Do::Edit)));
                    breaks.push(items.len());
                }
                items.push(item(t("编辑这一节"), Cmd::WriteSection(section.clone())));
                items.push(item(t("复制全文"), Cmd::ExportManuscript(crate::manuscripts::ManuscriptExport::Copy)));
            }
            MenuKind::Answer(paper, text) => {
                if lib.chat(*paper).picked_text().is_some_and(|picked| !picked.is_empty()) {
                    items.push(item(t("引用追问"), Cmd::QuotePicked(*paper)));
                    items.push(MenuItem { label: t("复制").into(), checked: false, note: Some(crate::shortcuts::pretty("secondary-c").into()), cmd: Cmd::CopyPicked(*paper) });
                    breaks.push(items.len());
                }
                items.push(item(t("复制整段回答"), Cmd::CopyText(text.clone())));
                // `/review` starts a review's record by itself; a conversation that began otherwise can be made one here.
                if *paper == Talk::Library && !lib.library_chat.id.is_empty() && lib.library_chat.review.is_none() && !lib.library_chat.busy {
                    breaks.push(items.len());
                    items.push(item(t("把这次对话作为综述来写"), Cmd::StartReview));
                }
            }
            _ => {}
        }
        (items, breaks)
    }

    /// An arrow key, Enter or Delete that no text field took.
    pub fn nav(&mut self, nav: Nav, window: &mut Window, cx: &mut Context<Self>) {
        // An open menu has the keys: up and down along its items, Enter takes one.
        if let Some(menu) = self.menu.as_mut() {
            let count = menu.items.len();
            match nav {
                Nav::Down => menu.active = Some(menu.active.map_or(0, |at| (at + 1) % count)),
                Nav::Up => menu.active = Some(menu.active.map_or(count - 1, |at| (at + count - 1) % count)),
                Nav::First => menu.active = Some(0),
                Nav::Last => menu.active = Some(count - 1),
                Nav::Open => {
                    if let Some(cmd) = menu.active.and_then(|at| menu.items.get(at)).map(|item| item.cmd.clone()) { self.run(cmd, window, cx) }
                }
                _ => {}
            }
            return cx.notify();
        }
        // A game of the researcher's has them all (`play.rs`).
        if self.play_nav(nav, window, cx) { return }
        // The list of citation styles, in its dialog or on 设置 › 写作.
        if self.style_nav(nav, window, cx) { return }
        if self.move_nav(nav, window, cx) { return }
        // A figure's or a passage's dialog over its page: left and right go to the ones beside it.
        if self.leaf_nav(nav, window, cx) { return }
        if self.modal.is_some() || self.settings_view.is_some() { return }
        if self.pdf_mode_shown() { return self.pdf_mode_nav(nav, cx) }
        // The column beside the conversation has them while it is open (`audit_desk.rs`), all but the two that turn the pages of a PDF beside it, and those too while a panel is picked.
        let beside = self.audit_has_page();
        if beside && (self.audit_choosing_tables() || self.picture_moves() || !matches!(nav, Nav::Left | Nav::Right)) { return self.audit_nav(nav, cx) }
        let Some(lib) = self.lib.as_ref() else { return };
        // A PDF on show: left and right turn its pages.
        let detail = lib.selected.is_some() && !matches!(lib.page, Page::Trash | Page::Sources | Page::Guide);
        if matches!(nav, Nav::Left | Nav::Right) && detail && (lib.tab == Tab::Pdf || (lib.tab == Tab::Ask && lib.split && self.detail_width(window) >= crate::detail::SPLIT_MIN)) && let Some(pdf) = lib.pdf.clone() {
            return pdf.update(cx, |pdf, cx| {
                let page = pdf.current_page();
                pdf.go_to(if nav == Nav::Left { page.saturating_sub(1).max(1) } else { page + 1 }, cx);
            });
        }
        // 逐篇 and 确认 have their own places to move between.
        if lib.page == Page::Screen && lib.screen.mode != crate::app::ScreenMode::Batch { return self.screen_nav(nav, window, cx) }
        // 提取 moves along its rows.
        if lib.page == Page::Extract { return self.extract_nav(nav, window, cx) }
        if lib.page == Page::Trash { return self.trash_nav(nav, window, cx) }
        // The places found in the whole library, in the list's place.
        if lib.page == Page::Papers && lib.finding.open { return self.find_nav(nav, window, cx) }
        // 引文图 is no list: there is no next paper to go to.
        if lib.page == Page::Papers && lib.graph.open { return }
        // The papers in the order the page shows them.
        let ids: Vec<String> = match lib.page {
            Page::Papers => lib.shown.iter().map(|&i| lib.papers[i].id.clone()).collect(),
            Page::Screen => lib.screen_view().0.iter().map(|p| p.id.clone()).collect(),
            _ => return,
        };
        let listed = lib.page == Page::Papers;
        let place = |id: &Option<String>| id.as_deref().and_then(|id| ids.iter().position(|other| other == id));
        // Marking with the keyboard, in the list of papers.
        if matches!(nav, Nav::MarkUp | Nav::MarkDown | Nav::MarkAll) {
            if !listed || ids.is_empty() { return }
            let from = place(&lib.anchor).or(place(&lib.selected)).unwrap_or(0);
            let (from, to) = match nav {
                Nav::MarkAll => (0, ids.len() - 1),
                Nav::MarkUp => (from, place(&lib.cursor).unwrap_or(from).saturating_sub(1)),
                _ => (from, (place(&lib.cursor).unwrap_or(from) + 1).min(ids.len() - 1)),
            };
            if nav != Nav::MarkAll { lib.table_scroll.scroll_to_item(lib.row_of(to), if nav == Nav::MarkDown { ScrollStrategy::Bottom } else { ScrollStrategy::Top }) }
            let marked = ids[from.min(to)..=from.max(to)].to_vec();
            let (anchor, cursor) = (ids[from].clone(), ids[to].clone());
            if marked.len() > 1 { self.select(None, window, cx) }
            if let Some(lib) = self.lib.as_mut() { (lib.marked, lib.anchor, lib.cursor) = (marked, Some(anchor), Some(cursor)) }
            return cx.notify();
        }
        // Several marked: Delete is for all of them, after asking.
        if nav == Nav::Trash && listed && lib.marked.len() > 1 {
            let marked = ids.iter().filter(|id| lib.marked.contains(id)).cloned().collect();
            return self.run(Cmd::AskTrashPapers(marked), window, cx);
        }
        // Where the keys go on from: the paper on show, else where the marking reached.
        let at = place(&lib.selected).or(place(&lib.cursor)).or(place(&lib.anchor));
        match nav {
            Nav::Open => {
                // As a double click does: the paper's PDF, when it has one.
                if let Some(id) = place(&lib.selected).map(|at| ids[at].clone()).filter(|id| lib.pdf_file(id).is_some()) { self.run(Cmd::OpenPaper(id, Tab::Pdf), window, cx) }
                return;
            }
            Nav::Trash => {
                if listed && let Some(at) = place(&lib.selected) { self.run(Cmd::TrashPaper(ids[at].clone()), window, cx) }
                return;
            }
            _ => {}
        }
        if ids.is_empty() { return }
        let last = ids.len() - 1;
        // A screenful of rows, less one so that the eye keeps its place.
        let row = self.row_height(self.asking(window));
        let screenful = (((f32::from(window.viewport_size().height) - 190.) / row).floor() as usize).max(2) - 1;
        let to = match (nav, at) {
            (Nav::First, _) => 0,
            (Nav::Last, _) => last,
            (Nav::Up, None) => last,
            (_, None) => 0,
            (Nav::Up, Some(at)) => at.saturating_sub(1),
            (Nav::Down, Some(at)) => (at + 1).min(last),
            (Nav::PageUp | Nav::Left, Some(at)) => at.saturating_sub(screenful),
            (_, Some(at)) => (at + screenful).min(last),
        };
        if Some(to) == at && lib.selected.is_some() { return }
        // Only as far as brings the row into view: at the bottom going down, at the top going up.
        if listed { lib.table_scroll.scroll_to_item(lib.row_of(to), if at.is_some_and(|at| to > at) { ScrollStrategy::Bottom } else { ScrollStrategy::Top }) }
        self.select(Some(ids[to].clone()), window, cx);
        if let Some(lib) = self.lib.as_mut() { (lib.anchor, lib.cursor) = (Some(ids[to].clone()), None) }
    }
}

fn reveal_label() -> &'static str {
    if cfg!(target_os = "macos") { t("在访达中显示") } else { t("在文件夹中显示") }
}

impl Library {
    /// The papers chosen in the trash, in the trash's order whatever order they were chosen in.
    pub fn trash_chosen_ids(&self) -> Vec<String> {
        self.trash.iter().map(|entry| entry.paper.id.clone()).filter(|id| self.trash_chosen.contains(id)).collect()
    }
}

/// A click with the key that adds a tag to the chosen ones (⌘ / Ctrl), or with the one that excludes it (⌥ / Alt).
pub(crate) fn held_click(exclude: bool) -> String {
    let key = match (cfg!(target_os = "macos"), exclude) {
        (true, false) => "⌘",
        (true, true) => "⌥",
        (false, false) => "Ctrl",
        (false, true) => "Alt",
    };
    tf!("{key} 点击", "{key}-click")
}
