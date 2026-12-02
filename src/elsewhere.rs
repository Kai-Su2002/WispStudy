//! The PDFs other libraries hold of papers this one has without (`wisp_core::elsewhere`). After the library is read,
//! the papers new to it that have no PDF are looked for in the other libraries on the shelf, off the main thread; what
//! is found is offered over the list (全部文献, until the person says 不用; 缺 PDF, always) and in a paper's PDF tab.
//! Nothing is taken without that click, and nothing is sent anywhere.

use crate::app::{Cmd, Library, Workspace};
use crate::i18n::t;
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::collections::{HashMap, HashSet};
use wisp_core::elsewhere::{self, Elsewhere, lacking};
use wisp_core::filter::View;
use wisp_core::libraries;
use wisp_core::store::Store;

/// The libraries named in the offer; the others are counted.
const NAMED: usize = 2;
/// How much of a library's name a button or a line says.
const NAME_SHOWN: usize = 18;

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// Bring the PDFs of the papers the list offers.
    TakeOffered,
    /// Bring one paper's.
    Take(String),
    /// Look on the network for the open full texts of the papers on show that no other library holds.
    FindRest,
    /// 不用: the list does not offer these again.
    Decline,
}

/// What other libraries hold for the open one.
#[derive(Default)]
pub struct Found {
    /// By paper here. One that has a PDF by now is passed over where this is read.
    held: HashMap<String, Elsewhere>,
    /// The papers looked for already, as they were then: one whose number or title changed is looked for again.
    asked: HashSet<(String, String, String, String)>,
    /// The library was read again since the papers without a PDF were last gone through (`Library::reload`).
    pub(crate) stale: bool,
    looking: bool,
    /// The papers whose PDFs are being brought.
    taking: Vec<String>,
}

impl Found {
    pub(crate) fn holds(&self, paper: &str) -> bool {
        self.held.contains_key(paper)
    }
}

impl Library {
    /// The papers the list offers a PDF from another library for, in its order: of those on show under 缺 PDF; in
    /// 全部文献 of the whole list, less those the person said 不用 to, and not while it is narrowed.
    fn offered(&self) -> Vec<&Elsewhere> {
        let declined = match self.filters.view {
            View::NoPdf => false,
            View::All if self.filters.active() == 0 && self.filters.search.trim().is_empty() => true,
            _ => return vec![],
        };
        if self.elsewhere.held.is_empty() { return vec![] }
        let papers = self.shown.iter().map(|&at| &self.papers[at]);
        papers.filter(|paper| lacking(paper)).filter_map(|paper| self.elsewhere.held.get(&paper.id)).filter(|one| !(declined && self.info.pdfs_declined.contains(&one.paper))).collect()
    }

    /// Of the papers on show without a PDF, those to be looked for on the network: they have a number, and no other library holds their PDF.
    pub(crate) fn only_online(&self) -> impl Iterator<Item = &wisp_core::model::Paper> {
        self.shown.iter().map(|&at| &self.papers[at]).filter(|paper| lacking(paper) && wisp_core::openaccess::lookable(paper) && !self.elsewhere.holds(&paper.id))
    }
}

fn short(name: &str) -> String {
    if name.chars().count() <= NAME_SHOWN { return name.into() }
    format!("{}…", name.chars().take(NAME_SHOWN - 1).collect::<String>().trim_end())
}

/// 「根毛」8 篇、「单细胞」3 篇等 4 个文献库: the libraries that hold the most first, two of them named.
fn held_by(counts: &[(String, usize)]) -> String {
    let named: Vec<String> = counts.iter().take(NAMED).map(|(name, count)| if counts.len() == 1 { tf!("「{}」", "“{}”", short(name)) } else { tf!("「{}」{count} 篇", "“{}” ({count})", short(name)) }).collect();
    let named = named.join(if crate::i18n::is_english() { ", " } else { "、" });
    if counts.len() <= NAMED { return named }
    tf!("{named}等 {} 个文献库", "{named} and {} more", if crate::i18n::is_english() { counts.len() - NAMED } else { counts.len() })
}

impl Workspace {
    fn library_name(&self, id: &str) -> String {
        self.libraries.iter().find(|info| info.id == id).map(|info| info.name.clone()).unwrap_or_default()
    }

    /// Before a library is drawn: the papers without a PDF that were not looked for yet are, once the library was read
    /// again. Nothing is asked of a database here.
    pub(crate) fn tend_elsewhere(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut().filter(|lib| lib.elsewhere.stale && !lib.elsewhere.looking) else { return };
        lib.elsewhere.stale = false;
        let asked = &mut lib.elsewhere.asked;
        let wanted: Vec<_> = lib.papers.iter().filter(|paper| lacking(paper) && asked.insert((paper.id.clone(), paper.doi.clone(), paper.pmid.clone(), paper.title.clone()))).cloned().collect();
        if wanted.is_empty() { return }
        let here = lib.info.id.clone();
        let shelf: Vec<_> = libraries::shelf(&self.libraries, &self.settings.library_order).into_iter().filter(|info| info.id != here).cloned().collect();
        if shelf.is_empty() { return }
        lib.elsewhere.looking = true;
        let work = cx.background_executor().spawn({
            let here = here.clone();
            async move { (elsewhere::pdfs(&shelf, &here, &wanted), wanted) }
        });
        cx.spawn(async move |this, cx| {
            let (found, wanted) = work.await;
            this.update(cx, |this, cx| {
                this.in_library(&here, cx, |this, cx| {
                    let Some(lib) = this.lib.as_mut() else { return };
                    lib.elsewhere.looking = false;
                    for paper in &wanted { lib.elsewhere.held.remove(&paper.id); }
                    lib.elsewhere.held.extend(found.into_iter().map(|one| (one.paper.clone(), one)));
                    cx.notify();
                });
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn run_elsewhere(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        match what {
            Do::TakeOffered => {
                let wanted = lib.offered().into_iter().cloned().collect();
                self.take_elsewhere(wanted, cx);
            }
            Do::Take(id) => {
                let wanted = lib.elsewhere.held.get(&id).cloned().into_iter().collect();
                self.take_elsewhere(wanted, cx);
            }
            Do::FindRest => {
                let rest: Vec<String> = lib.only_online().map(|paper| paper.id.clone()).collect();
                self.run(Cmd::FindPdfsOf(rest), window, cx);
            }
            Do::Decline => {
                let declined: Vec<String> = lib.offered().into_iter().map(|one| one.paper.clone()).collect();
                lib.info.pdfs_declined.extend(declined);
                match libraries::save(&lib.info) {
                    Ok(()) => self.say(t("这几篇不再提示。要用时在「缺 PDF」里还能放过来。"), cx),
                    Err(err) => self.fail(format!("{err:#}"), cx),
                }
            }
        }
        cx.notify();
    }

    /// Bring the PDFs `wanted` here, on connections of their own: another disk has them written anew, which takes a while.
    fn take_elsewhere(&mut self, wanted: Vec<Elsewhere>, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut().filter(|lib| lib.elsewhere.taking.is_empty()) else { return };
        if wanted.is_empty() { return }
        lib.elsewhere.taking = wanted.iter().map(|one| one.paper.clone()).collect();
        let info = lib.info.clone();
        let from: HashMap<String, std::path::PathBuf> = self.libraries.iter().map(|info| (info.id.clone(), info.dir.clone())).collect();
        let (dir, papers) = (info.dir.clone(), wanted.clone());
        let work = cx.background_executor().spawn(async move {
            let mut stores: HashMap<String, Store> = HashMap::new();
            let mut here = Store::open(&dir)?;
            let mut taken = 0;
            let mut failed: Vec<(String, String)> = vec![];
            for one in &papers {
                let brought = (|| -> anyhow::Result<bool> {
                    if !stores.contains_key(&one.library) {
                        let dir = from.get(&one.library).ok_or_else(|| anyhow::anyhow!("那个文献库已经不在书架上。"))?;
                        stores.insert(one.library.clone(), Store::open(dir)?);
                    }
                    here.take_pdf(&one.paper, &stores[&one.library], &one.file)
                })();
                match brought {
                    Ok(brought) => taken += usize::from(brought),
                    Err(err) => failed.push((one.paper.clone(), format!("{err:#}"))),
                }
            }
            anyhow::Ok((taken, failed))
        });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            this.update(cx, |this, cx| {
                this.in_library(&info.id, cx, |this, cx| {
                    let Some(lib) = this.lib.as_mut() else { return };
                    lib.elsewhere.taking.clear();
                    // One that could not be brought is not offered over and over.
                    for (paper, _) in done.iter().flat_map(|(_, failed)| failed) { lib.elsewhere.held.remove(paper); }
                    let _ = lib.reload();
                    lib.texts_changed();
                    if lib.selected.as_ref().is_some_and(|id| wanted.iter().any(|one| one.paper == *id)) { lib.close_pdf() }
                    if !this.away { this.ensure_pdf(cx) }
                    // A PDF that had not been read there is read here.
                    this.extract_missing(cx);
                });
                match done {
                    Err(err) => this.fail(format!("{err:#}"), cx),
                    Ok((taken, failed)) => {
                        let brought = tn!("{n} 篇的 PDF 已放到「{}」。", "PDFs brought to “{}”: {n}.", taken, "paper", info.name);
                        match failed.first() {
                            None if taken > 0 => this.say(brought, cx),
                            None => {}
                            Some((_, why)) => {
                                let lost = tn!("{n} 篇没有放成：{}", "Not brought: {n}. {}", failed.len(), "paper", crate::i18n::phrase(why));
                                this.fail(if taken > 0 { format!("{brought}{}{lost}", if crate::i18n::is_english() { " " } else { "" }) } else { lost }, cx)
                            }
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// The offer over the list, as the one for open full texts stands there.
    pub(crate) fn render_pdf_offer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let lib = self.lib.as_ref()?;
        let offered = lib.offered();
        if offered.is_empty() { return None }
        let count = offered.len();
        let mut counts: Vec<(&str, usize)> = vec![];
        for one in &offered {
            match counts.iter_mut().find(|(id, _)| *id == one.library) {
                Some((_, count)) => *count += 1,
                None => counts.push((&one.library, 1)),
            }
        }
        counts.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        let counts: Vec<(String, usize)> = counts.into_iter().map(|(id, count)| (self.library_name(id), count)).collect();
        let by = held_by(&counts);
        let taking = !lib.elsewhere.taking.is_empty();
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(10.))
                .px(px(16.))
                .py(px(8.))
                .border_b_1()
                .border_color(Theme::line())
                .bg(Theme::accent_soft())
                .child(div().flex_1().min_w_0().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).child(tn!("有 {n} 篇缺的 PDF，别的文献库里已经有了：{by}。这里也放一份？在同一块磁盘上不多占空间。", "Other libraries already have the PDFs of {n} here: {by}. Put them here too? On the same disk they take no extra space.", count, "paper")))
                .when(lib.filters.view != View::NoPdf && !taking, |d| d.child(ui::ghost_button("elsewhere-decline", None, Some(t("不用").into())).h(text_px(30.)).flex_none().tooltip(ui::tip(t("这几篇不再提示；「缺 PDF」里还能放过来"))).on_click(self.on(Cmd::Elsewhere(Do::Decline), cx))))
                .child(if taking {
                    ui::primary_button("elsewhere-take", t("正在放…")).h(text_px(30.)).flex_none().opacity(0.5)
                } else {
                    ui::primary_button("elsewhere-take", tf!("放 {count} 篇 PDF 到这里", "Put {count} here")).h(text_px(30.)).flex_none().tooltip(ui::tip(t("只带正文 PDF 和读出的文字；标注和笔记留在原来的文献库"))).on_click(self.on(Cmd::Elsewhere(Do::TakeOffered), cx))
                })
                .into_any_element(),
        )
    }

    /// The library that holds the PDF of a paper without one here, and whether it is being brought: for the PDF tab.
    pub(crate) fn pdf_elsewhere(&self, paper: &str) -> Option<(String, bool)> {
        let lib = self.lib.as_ref()?;
        let held = lib.elsewhere.held.get(paper)?;
        Some((short(&self.library_name(&held.library)), lib.elsewhere.taking.iter().any(|id| id == paper)))
    }
}

#[cfg(test)]
mod tests {
    use super::{held_by, short};

    #[test]
    fn the_offer_names_two_libraries_and_counts_the_rest() {
        let of = |counts: &[(&str, usize)]| held_by(&counts.iter().map(|(name, count)| (name.to_string(), *count)).collect::<Vec<_>>());
        assert_eq!(of(&[("根毛", 8)]), "「根毛」");
        assert_eq!(of(&[("根毛", 8), ("单细胞", 3)]), "「根毛」8 篇、「单细胞」3 篇");
        assert_eq!(of(&[("根毛", 8), ("单细胞", 3), ("叶", 1), ("花", 1)]), "「根毛」8 篇、「单细胞」3 篇等 4 个文献库");
        assert_eq!(short("一个名字长得在一行里放不下的文献库它的名字"), "一个名字长得在一行里放不下的文献库…");
    }
}
