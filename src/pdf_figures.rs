//! 图片, the owner's side: the bar's mark that shows and hides the column of the file's figures (`pdf/gallery.rs`),
//! and keeping in 图片库 what the column hands over (`PdfEvent::KeepFigures`). A figure kept from there is kept
//! as a hand-cut one is, with its paper, file, page, box, number and legend, so that both are the same thing
//! afterwards; its picture is drawn as a figure for a question is (`pdf::page_pieces`), off the main thread.
//!
//! And 反馈: a report of what was found in the file (`wisp_core::figreport`), the PDF byte for byte with the boxes
//! as data and what the person marked wrong, written where they choose, for an issue. The app sends nothing.

use crate::app::{Cmd, Pick, Workspace};
use crate::i18n::t;
use crate::pdf::PdfView;
use gpui::*;
use std::path::PathBuf;
use std::sync::Arc;
use wisp_core::figref::Keep;
use wisp_core::figure::{self, Figure};

impl Workspace {
    /// 图片 on the PDF's bar: the column of the file's figures, at the right of the pages, or away again.
    pub(crate) fn toggle_pdf_figures(&mut self, cx: &mut Context<Self>) {
        let Some(pdf) = self.lib.as_ref().and_then(|lib| lib.pdf.clone()) else { return };
        // 分屏 自由: the two viewers of the file become one first, so the column stands right of both halves.
        self.join_for_map(&pdf, cx);
        if !pdf.update(cx, |pdf, cx| pdf.toggle_figures(cx)) { self.say(t("已经有三栏了：先关掉一栏，或在某一栏的标签里选「显示图片」。"), cx) }
    }

    /// Keep the figures a viewer's column handed over, those the library does not hold by then; the toast says how
    /// many were kept and how many it held already. The viewer hears when it is done, kept or not.
    pub(crate) fn keep_pdf_figures(&mut self, view: &Entity<PdfView>, keeps: Vec<Keep>, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_ref() else { return };
        let (paper_id, resource_id, path) = {
            let view = view.read(cx);
            (view.paper_id().to_string(), view.resource_id().to_string(), view.path().to_path_buf())
        };
        let library = lib.info.id.clone();
        // Each page drawn once, in the file's order, with the figures on it.
        let mut pages: Vec<(usize, Vec<Keep>)> = vec![];
        for keep in keeps {
            match pages.iter_mut().find(|(page, _)| *page == keep.page) {
                Some((_, on)) => on.push(keep),
                None => pages.push((keep.page, vec![keep])),
            }
        }
        let view = view.downgrade();
        let drawing = cx.background_executor().spawn(async move {
            pages.into_iter().flat_map(|(page, keeps)| {
                let rects: Vec<[f32; 4]> = keeps.iter().map(|keep| keep.bbox).collect();
                keeps.into_iter().zip(crate::pdf::page_pieces(&path, page - 1, &rects)).collect::<Vec<_>>()
            }).collect::<Vec<(Keep, Option<Vec<u8>>)>>()
        });
        cx.spawn(async move |this, cx| {
            let drawn = drawing.await;
            let _ = this.update(cx, |this, cx| {
                let done = |cx: &mut Context<Self>| { let _ = view.update(cx, |view, cx| view.gallery_kept(cx)); };
                // Left meanwhile: nothing is kept in another library.
                if this.lib.as_ref().is_none_or(|lib| lib.info.id != library) { return done(cx) }
                let (mut kept, mut held, failed) = (0, 0, drawn.iter().filter(|(_, png)| png.is_none()).count());
                let pictures: Vec<(Keep, Arc<Vec<u8>>)> = drawn.into_iter().filter_map(|(keep, png)| Some((keep, Arc::new(png?)))).collect();
                let ok = this.change(cx, |lib| {
                    let mut figures = lib.store.list_figures()?;
                    for (keep, png) in &pictures {
                        // Kept meanwhile, by hand or from another view of the file: not twice.
                        if figure::holding(&figures, &resource_id, keep.page, keep.bbox).is_some() {
                            held += 1;
                            continue;
                        }
                        let mut figure = Figure { paper_id: paper_id.clone(), resource_id: resource_id.clone(), page: keep.page, bbox: Some(keep.bbox), label: keep.label.clone(), legend: keep.legend.clone(), ..Default::default() };
                        lib.store.add_figure(&mut figure, png)?;
                        figures.push(figure);
                        kept += 1;
                    }
                    Ok(())
                });
                done(cx);
                if !ok { return }
                let mut said = if held > 0 { tf!("已收藏 {kept} 张图到图片库，{held} 张已在图片库里，没有再收。", "Kept {kept} figures in the figure library; {held} were there already and were skipped.") } else { tf!("已收藏 {kept} 张图到图片库。", "Kept {kept} figures in the figure library.") };
                if failed > 0 { said.push_str(&tf!("{failed} 张画不出来，没有收。", " {failed} could not be drawn and were not kept.")) }
                this.say(said, cx);
            });
        })
        .detach();
    }

    /// 图片's 反馈: the report of what was found in the file a viewer shows, written where the person chooses (or to
    /// `to`, the debug step's path, without asking), off the main thread. The toast says where it is, that it holds the
    /// whole PDF, whether it is too large for GitHub, and has the two next steps: the file in the file manager, and
    /// the project's page for a new issue.
    pub(crate) fn write_figure_report(&mut self, view: &Entity<PdfView>, to: Option<PathBuf>, cx: &mut Context<Self>) {
        let Some(found) = view.read(cx).figure_report() else { return self.say(t("这篇 PDF 里的图还没读完，读完再生成反馈文件。"), cx) };
        // The file under the name the person knows it by (its title, as the PDF's bar shows it), not the one it is stored under.
        let resource = view.read(cx).resource_id().to_string();
        let title = self.lib.as_ref().and_then(|lib| lib.files.iter().find(|file| file.id == resource)).map(|file| file.title.clone()).unwrap_or_default();
        let stem = wisp_core::archive::file_stem(&std::path::Path::new(&title).file_stem().map(|stem| stem.to_string_lossy().to_string()).unwrap_or_default(), "paper");
        let name = format!("{stem}.pdf");
        let offered = tf!("{stem}（图片提取反馈）.zip", "{stem} (figure report).zip");
        let directory = dirs::document_dir().or_else(dirs::home_dir).unwrap_or_else(|| self.root.clone());
        let picked = to.is_none().then(|| self.pick_new_path(Pick::FigureReport, &directory, &offered, cx));
        cx.spawn(async move |this, cx| {
            let mut path = match (picked, to) {
                (Some(picked), _) => match picked.await { Ok(Ok(Some(path))) => path, _ => return },
                (None, Some(to)) => to,
                (None, None) => return,
            };
            if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
                let mut named = path.into_os_string();
                named.push(".zip");
                path = PathBuf::from(named);
            }
            let target = path.clone();
            let written = cx.background_executor().spawn(async move {
                let pdf = std::fs::read(&found.path).map_err(|err| format!("{}：{err}", found.path.display()))?;
                // What the file sets its text in is read from it again, as the viewer's worker read it.
                let frame = wisp_core::figref::file_frame(pdf.clone(), crate::pdf::FIGURE_PAGES);
                let report = wisp_core::figreport::Report { app: env!("CARGO_PKG_VERSION"), name: &name, index: &found.index, sizes: &found.sizes, frame, shown: &found.shown, own: &found.own };
                let zip = wisp_core::figreport::zip(&report, &pdf);
                std::fs::write(&target, &zip).map_err(|err| format!("{}：{err}", target.display()))?;
                Ok::<u64, String>(zip.len() as u64)
            }).await;
            this.update(cx, |this, cx| match written {
                Ok(size) => {
                    let megabytes = |bytes: u64| bytes as f64 / 1024. / 1024.;
                    let mut said = tf!("已生成反馈文件 {}（{:.1} MB）。里面有整篇 PDF，能不能公开发由你判断。", "Wrote the report {} ({:.1} MB). It holds the whole PDF: whether it may be posted in public is yours to judge.", path.display(), megabytes(size));
                    if size > wisp_core::figreport::ATTACH_MOST { said.push_str(&tf!("它比 GitHub 附件的上限 25 MB 大 {:.1} MB，附不上去，可以换个地方分享再贴链接。", " It is {:.1} MB over GitHub's 25 MB limit for attachments: share it elsewhere and link to it.", megabytes(size - wisp_core::figreport::ATTACH_MOST))) }
                    this.say_with_two(said, (crate::ui::reveal_label().into(), Cmd::RevealPath(path.clone())), (t("新建 issue").into(), Cmd::OpenUrl(format!("{}/issues/new", wisp_core::update::PROJECT_URL))), cx);
                }
                Err(err) => this.fail(tf!("没有生成反馈文件：{err}", "The report was not written: {err}"), cx),
            })
            .ok();
        })
        .detach();
    }
}
