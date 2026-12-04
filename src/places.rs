//! Where the person last chose a file or a folder, by what it was chosen for (#459). The system's panel opens there
//! the next time: a panel to open had been wherever the last panel of any kind was left, a panel to save in 文稿
//! every time. Kept in the settings as whole paths (`Settings::places`), so 从 Zotero 导入 can also offer the
//! database itself again. Every panel the window opens goes through `pick_paths` or `pick_new_path`.

use crate::app::Workspace;
use gpui::*;
use std::path::{Path, PathBuf};

/// What a panel is opened for: each has a place of its own. Two that are one place to the person are one of these:
/// a library's file goes out and comes in at the same folder, and so do a manuscript's package and its Word file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pick {
    /// Zotero's database, `zotero.sqlite`.
    Zotero,
    /// Files of references (BibTeX, RIS, …) taken in.
    References,
    /// PDFs taken in as papers, and the folders of them.
    Pdfs,
    PdfFolders,
    /// A file added to a paper, or put in the place of one.
    Attachment,
    /// A library as one `.wispstudy` file, out and in.
    LibraryFile,
    /// The list of papers as a file for another program.
    Export,
    /// A manuscript as a file, out (Word, Markdown, its translation) and in.
    Manuscript,
    /// A manuscript's 往返包, out and in.
    Package,
    /// Pictures put into a manuscript.
    Picture,
    /// A figure of 图片库 saved as a file.
    Figure,
    /// A note saved as Markdown.
    Note,
    /// A paper's podcast, its sound or its script.
    Podcast,
    /// The translation of a paper's full text, as Word or Markdown.
    Translation,
    /// PDFs put together on PDF 模式's page, and where the results go.
    PdfPages,
    PdfPagesOut,
    /// A PDF written with its marks in it.
    AnnotatedPdf,
    /// The slides the assistant made.
    Slides,
    /// Files handed to the assistant.
    ChatFile,
    /// A citation style, `.csl`.
    CiteStyle,
    /// A skill, as a file or a folder.
    Skill,
    /// The folder a library is shared in.
    Share,
    /// The folder that holds every library (设置 › 通用).
    DataFolder,
    /// A report of the figures found in a PDF, for an issue (图片's 反馈).
    FigureReport,
    /// The panels framed in figures, as data to train on.
    Frames,
}

impl Pick {
    /// The word it is kept under in `Settings::places`; never changed, or a place is forgotten.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Pick::Zotero => "zotero",
            Pick::References => "references",
            Pick::Pdfs => "pdfs",
            Pick::PdfFolders => "pdfFolders",
            Pick::Attachment => "attachment",
            Pick::LibraryFile => "libraryFile",
            Pick::Export => "export",
            Pick::Manuscript => "manuscript",
            Pick::Package => "package",
            Pick::Picture => "picture",
            Pick::Figure => "figure",
            Pick::Note => "note",
            Pick::Podcast => "podcast",
            Pick::Translation => "translation",
            Pick::PdfPages => "pdfPages",
            Pick::PdfPagesOut => "pdfPagesOut",
            Pick::AnnotatedPdf => "annotatedPdf",
            Pick::Slides => "slides",
            Pick::ChatFile => "chatFile",
            Pick::CiteStyle => "citeStyle",
            Pick::Skill => "skill",
            Pick::Share => "share",
            Pick::DataFolder => "dataFolder",
            Pick::FigureReport => "figureReport",
            Pick::Frames => "frames",
        }
    }
}

/// What a panel lets be chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Choose {
    File,
    Files,
    Folder,
    Folders,
}

/// What a panel comes back with, as the system's own does: nothing chosen is `Ok(Ok(None))`, a panel that could not
/// be opened `Ok(Err(…))`, one that never answered `Err(…)`.
pub(crate) type Picked<T> = Task<Result<anyhow::Result<Option<T>>, String>>;

impl Workspace {
    /// The system's panel for files or folders there are, opened where the last choice for `pick` was made; before
    /// there was one, where the system has it. `extensions` are the kinds of file it lets be chosen (macOS only).
    pub(crate) fn pick_paths(&self, pick: Pick, choose: Choose, prompt: &str, extensions: Option<Vec<SharedString>>, cx: &mut Context<Self>) -> Picked<Vec<PathBuf>> {
        let folders = matches!(choose, Choose::Folder | Choose::Folders);
        let picked = cx.prompt_for_paths(PathPromptOptions { files: !folders, directories: folders, multiple: matches!(choose, Choose::Files | Choose::Folders), prompt: Some(SharedString::from(prompt.to_string())), extensions, directory: self.settings.place_folder(pick.key()) });
        cx.spawn(async move |this, cx| {
            let result = picked.await.map_err(|gone| gone.to_string());
            if let Ok(Ok(Some(paths))) = &result && let Some(first) = paths.first() {
                this.update(cx, |this, cx| this.remember_place(pick, first, cx)).ok();
            }
            result
        })
    }

    /// The system's panel for a file to be written, `name` offered, opened where the last one for `pick` was written;
    /// before there was one, in `first`.
    pub(crate) fn pick_new_path(&self, pick: Pick, first: &Path, name: &str, cx: &mut Context<Self>) -> Picked<PathBuf> {
        let directory = self.settings.place_folder(pick.key()).unwrap_or_else(|| first.to_path_buf());
        let picked = cx.prompt_for_new_path(&directory, Some(name));
        cx.spawn(async move |this, cx| {
            let result = picked.await.map_err(|gone| gone.to_string());
            if let Ok(Ok(Some(path))) = &result {
                this.update(cx, |this, cx| this.remember_place(pick, path, cx)).ok();
            }
            result
        })
    }

    /// The same panel for a file that belongs beside another: opened in `folder` whatever was chosen before, and
    /// nothing is remembered of it.
    pub(crate) fn pick_new_path_in(&self, folder: &Path, name: &str, cx: &mut Context<Self>) -> Picked<PathBuf> {
        let picked = cx.prompt_for_new_path(folder, Some(name));
        cx.spawn(async move |_, _| picked.await.map_err(|gone| gone.to_string()))
    }

    /// `path` was chosen for `pick`: the settings are written when that is news.
    pub(crate) fn remember_place(&mut self, pick: Pick, path: &Path, cx: &mut Context<Self>) {
        if self.settings.remember_place(pick.key(), path) { self.save_settings(cx) }
    }
}

#[cfg(test)]
mod tests {
    use super::Pick;

    #[test]
    fn every_pick_has_a_word_of_its_own() {
        let all = [Pick::Zotero, Pick::References, Pick::Pdfs, Pick::PdfFolders, Pick::Attachment, Pick::LibraryFile, Pick::Export, Pick::Manuscript, Pick::Package, Pick::Picture, Pick::Figure, Pick::Note, Pick::Podcast, Pick::Translation, Pick::PdfPages, Pick::PdfPagesOut, Pick::AnnotatedPdf, Pick::Slides, Pick::ChatFile, Pick::CiteStyle, Pick::Skill, Pick::Share, Pick::DataFolder, Pick::FigureReport, Pick::Frames];
        let mut keys: Vec<&str> = all.iter().map(|pick| pick.key()).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), all.len());
    }
}
