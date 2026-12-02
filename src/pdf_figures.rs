//! 图片, the owner's side: the bar's mark that shows and hides the column of the file's figures (`pdf/gallery.rs`),
//! and keeping in 图片库 what the column hands over (`PdfEvent::KeepFigures`). A figure kept from there is kept
//! as a hand-cut one is, with its paper, file, page, box, number and legend, so that both are the same thing
//! afterwards; its picture is drawn as a figure for a question is (`pdf::page_pieces`), off the main thread.

use crate::app::Workspace;
use crate::i18n::t;
use crate::pdf::PdfView;
use gpui::*;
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
}
