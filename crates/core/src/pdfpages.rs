//! A new PDF out of pages of others (PDF 模式, #514): files joined, pages left out, turned or put in another
//! order, a file taken apart. One operation stands for all of them: `Sources::assemble` writes one file from a
//! list of picks, each a page of one source and how far it is turned; taking a file apart is the caller asking for
//! several. The sources are read and never written.
//!
//! A page is copied with what it reaches and nothing else, so a page left out leaves the file, its words and
//! pictures with it. What a kept page can reach a dropped one by is cut: a link to it (the link goes too), a bead
//! of an article, the field a form's box belongs to, an action, and the resources a file keeps once for all its
//! pages, of which a page brings only the pictures and patterns it names (`named`). What the page tree hands down
//! (`Resources`, `MediaBox`, `CropBox`, `Rotate`) is written on the page itself. A page picked twice is two pages
//! sharing what they draw, each with its own annotations.
//!
//! Left behind with the source's catalogue: bookmarks, forms (what a form's boxes show stays, as a picture of it),
//! the names of places. A link inside the file that went by such a name is written with the page itself. The layers
//! a source hides stay hidden (`layers`), or a page would show more than it did.
//!
//! The result is checked before it is given back (`check`): as many pages as picks, each the size it should be and
//! drawing the same glyphs, pictures and lines in the same places as its source. A protected file is refused: its
//! protection would not survive. An error is a sentence for the person.

use anyhow::{Context as _, Result, anyhow, bail};
use hayro_interpret::InterpreterCache;
use hayro_interpret::hayro_syntax::object::{self as hayro, MaybeRef, ObjectIdentifier};
use hayro_interpret::hayro_syntax::{LoadPdfError, Pdf, PdfVersion};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};

/// A page of the new file: page `page` (from 0) of the source `source`, turned `turn` quarter turns clockwise
/// on top of how the source shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Pick {
    pub source: usize,
    pub page: usize,
    pub turn: u8,
}

/// What a source is, once read: the size of each page as it is shown, in points.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub sizes: Vec<(f32, f32)>,
}

/// Whether a file can be taken in, and what its pages are.
pub fn look(data: &[u8]) -> Result<Look> {
    Ok(Look { sizes: Source::read(data.to_vec())?.sizes })
}

/// A source read for writing: its bytes as hayro draws them, its objects as lopdf writes them.
struct Source {
    data: Vec<u8>,
    doc: Document,
    pages: Vec<ObjectId>,
    sizes: Vec<(f32, f32)>,
}

impl Source {
    fn read(data: Vec<u8>) -> Result<Source> {
        const LOCKED: &str = "这个 PDF 带有密码或权限保护，另存一份会去掉它的保护。";
        let pdf = std::panic::catch_unwind(|| Pdf::new(data.clone())).unwrap_or(Err(LoadPdfError::Invalid)).map_err(|err| match err {
            LoadPdfError::Decryption(_) => anyhow!(LOCKED),
            LoadPdfError::Invalid => anyhow!("无法解析这个 PDF 的结构。"),
        })?;
        if protected(&data) { bail!(LOCKED) }
        let sizes: Vec<(f32, f32)> = pdf.pages().iter().map(|page| page.render_dimensions()).collect();
        if sizes.is_empty() { bail!("这个 PDF 里找不到页面。") }
        let doc = objects(&pdf);
        let pages: Vec<ObjectId> = doc.page_iter().collect();
        if pages.len() != sizes.len() { bail!("这个 PDF 的页面结构不完整，两种读法得到的页数不一样（{} 和 {}）。", pages.len(), sizes.len()) }
        Ok(Source { data, doc, pages, sizes })
    }
}

/// Whether a file that opens without a password is protected all the same (what may be done with it is restricted):
/// hayro reads such a file without saying so. The trailer that says it is never packed, so a file without the word has no
/// protection; one with it somewhere is asked of lopdf, which takes the protection off as it loads and keeps that it did.
fn protected(data: &[u8]) -> bool {
    if !data.windows(8).any(|word| word == b"/Encrypt") { return false }
    Document::load_mem(data).map_or(true, |doc| doc.trailer.get(b"Encrypt").is_ok() || doc.encryption_state.is_some())
}

/// What a file's pages are made of, as lopdf has it, read by hayro: the pages, the places it names and its layers, with
/// all they reach. lopdf's own reading counts the lines from the head of the file to every object, which takes half a
/// minute for a publisher's file of 50 MB and 100 000 objects (the structure tree of a tagged paper, not needed here).
fn objects(pdf: &Pdf) -> Document {
    let mut doc = Document::new();
    doc.version = match pdf.version() { PdfVersion::Pdf20 => "2.0", PdfVersion::Pdf17 => "1.7", PdfVersion::Pdf16 => "1.6", _ => "1.5" }.into();
    let mut waiting = vec![];
    let mut catalog = Dictionary::new();
    let root = pdf.xref().root_id();
    if let Some(dict) = pdf.xref().get::<hayro::dict::Dict<'_>>(root) {
        for (key, value) in dict.entries() {
            if [b"Pages".as_slice(), b"Dests", b"Names", b"OCProperties"].contains(&key.as_ref()) { catalog.set(key.as_ref().to_vec(), read(value, &mut waiting)) }
        }
    }
    // Of the names, only those of places: the rest are scripts and files attached.
    if let Ok(names) = catalog.get(b"Names").and_then(Object::as_reference) {
        waiting.retain(|id| *id != names);
        let names = pdf.xref().get::<hayro::dict::Dict<'_>>(ObjectIdentifier::new(names.0, names.1.into()));
        catalog.remove(b"Names");
        if let Some(places) = names.and_then(|names| names.get_raw::<hayro::Object<'_>>(b"Dests")) { catalog.set("Names", dictionary! {"Dests" => read(places, &mut waiting)}) }
    }
    let mut seen: HashSet<ObjectId> = HashSet::new();
    while let Some(id) = waiting.pop() {
        if !seen.insert(id) { continue }
        let Some(object) = pdf.xref().get::<hayro::Object<'_>>(ObjectIdentifier::new(id.0, id.1.into())) else { continue };
        let object = read(MaybeRef::NotRef(object), &mut waiting);
        doc.objects.insert(id, object);
    }
    doc.max_id = doc.objects.keys().map(|id| id.0).max().unwrap_or(0);
    let catalog = doc.add_object(catalog);
    doc.trailer.set("Root", catalog);
    let said = pdf.metadata();
    let info: Dictionary = [("Title", &said.title), ("Author", &said.author), ("Subject", &said.subject), ("Keywords", &said.keywords), ("Creator", &said.creator)].into_iter().filter_map(|(key, value)| Some((key, Object::string_literal(value.clone()?)))).collect();
    if !info.is_empty() { doc.trailer.set("Info", info) }
    doc
}

/// An object as hayro reads it, as lopdf writes it; the objects it points at are to be read next.
fn read(value: MaybeRef<hayro::Object<'_>>, waiting: &mut Vec<ObjectId>) -> Object {
    let value = match value {
        MaybeRef::Ref(to) => {
            let id = (to.obj_number, to.gen_number as u16);
            waiting.push(id);
            return Object::Reference(id);
        }
        MaybeRef::NotRef(value) => value,
    };
    let dictionary = |dict: &hayro::dict::Dict<'_>, waiting: &mut Vec<ObjectId>| -> Dictionary { dict.entries().map(|(key, value)| (key.as_ref().to_vec(), read(value, waiting))).collect() };
    match value {
        hayro::Object::Null(_) => Object::Null,
        hayro::Object::Boolean(value) => Object::Boolean(value),
        hayro::Object::Number(value) if value.as_f64() == value.as_i64() as f64 => Object::Integer(value.as_i64()),
        hayro::Object::Number(value) => Object::Real(value.as_f32()),
        hayro::Object::String(value) => Object::string_literal(value.as_bytes()),
        hayro::Object::Name(value) => Object::Name(value.as_ref().to_vec()),
        hayro::Object::Dict(value) => Object::Dictionary(dictionary(&value, waiting)),
        hayro::Object::Array(value) => Object::Array(value.raw_iter().map(|item| read(item, waiting)).collect()),
        hayro::Object::Stream(value) => {
            let mut dict = dictionary(value.dict(), waiting);
            // Its length is said anew, not by an object of its own.
            dict.remove(b"Length");
            Object::Stream(Stream::new(dict, value.raw_data().into_owned()))
        }
    }
}

impl Source {
    /// The source with these pages of it turned, to hold the new file's against.
    fn turned(&self, picks: &[(usize, &Pick)], turn: u8) -> Result<Vec<u8>> {
        let mut doc = self.doc.clone();
        for (_, pick) in picks {
            let id = self.pages[pick.page];
            let rotate = turned(&self.doc, id, turn);
            doc.get_dictionary_mut(id)?.set("Rotate", rotate);
        }
        let mut bytes = vec![];
        doc.save_to(&mut bytes)?;
        Ok(bytes)
    }
}

/// The files a new one is made from, read once for however many are written.
pub struct Sources(Vec<Source>);

impl Sources {
    pub fn read(files: Vec<Vec<u8>>) -> Result<Sources> {
        Ok(Sources(files.into_iter().map(Source::read).collect::<Result<_>>()?))
    }

    /// The sizes of a source's pages: whether it is still the file that was looked at.
    pub fn sizes(&self, source: usize) -> &[(f32, f32)] {
        self.0.get(source).map_or(&[], |source| &source.sizes)
    }

    /// One PDF of these pages, in this order.
    pub fn assemble(&self, picks: &[Pick]) -> Result<Vec<u8>> {
        if picks.is_empty() { bail!("没有选中要导出的页面。") }
        if picks.iter().any(|pick| self.0.get(pick.source).is_none_or(|source| pick.page >= source.pages.len())) { bail!("要导出的页面不在文件里。") }
        let mut out = Document::new();
        out.version = self.0.iter().map(|source| source.doc.version.as_str()).filter(|version| version.len() == 3).chain(["1.5"]).max().unwrap_or("1.5").to_string();
        let tree = out.new_object_id();
        let ids: Vec<ObjectId> = picks.iter().map(|_| out.new_object_id()).collect();
        let mut layers = Layers::default();
        for (index, source) in self.0.iter().enumerate() {
            let mine: Vec<(ObjectId, &Pick)> = ids.iter().copied().zip(picks).filter(|(_, pick)| pick.source == index).collect();
            if mine.is_empty() { continue }
            let mut copier = Copier::new(source, &mut out, &mine);
            for (id, pick) in &mine { copier.page(*id, pick, tree) }
            let taken = copier.taken;
            layers.add(&source.doc, &taken);
        }
        out.objects.insert(tree, Object::Dictionary(dictionary! {"Type" => "Pages", "Kids" => ids.iter().map(|id| Object::Reference(*id)).collect::<Vec<_>>(), "Count" => ids.len() as i64}));
        let mut catalog = dictionary! {"Type" => "Catalog", "Pages" => tree};
        if let Some(layers) = layers.written() { catalog.set("OCProperties", layers) }
        let catalog = out.add_object(catalog);
        out.trailer.set("Root", catalog);
        // Made of one file, it is still that paper: its title and authors are said as the file said them.
        let first = picks[0].source;
        if picks.iter().all(|pick| pick.source == first) && let Some(info) = info(&self.0[first].doc) {
            let info = out.add_object(info);
            out.trailer.set("Info", info);
        }
        out.compress();
        let mut bytes = vec![];
        out.save_to(&mut bytes).context("无法写出新的 PDF")?;
        self.check(picks, &bytes)?;
        Ok(bytes)
    }

    /// Whether the new file shows what was picked: as many pages, each of its source's size (turned), drawing the
    /// same glyphs, pictures, fills and lines in the same places.
    fn check(&self, picks: &[Pick], bytes: &[u8]) -> Result<()> {
        const BROKEN: &str = "写出的文件和原来的页面对不上，没有保存。";
        let open = |data: &[u8]| std::panic::catch_unwind(|| Pdf::new(data.to_vec())).ok().and_then(Result::ok).ok_or_else(|| anyhow!(BROKEN));
        let made = open(bytes)?;
        if made.pages().len() != picks.len() { bail!(BROKEN) }
        let made_cache = InterpreterCache::new();
        for (index, source) in self.0.iter().enumerate() {
            // A page turned is held against its source turned the same way: the same glyphs stand upright in both.
            for turn in 0..4 {
                let mine: Vec<(usize, &Pick)> = picks.iter().enumerate().filter(|(_, pick)| pick.source == index && pick.turn % 4 == turn).collect();
                if mine.is_empty() { continue }
                let pdf = if turn == 0 { open(&source.data)? } else { open(&source.turned(&mine, turn)?)? };
                let cache = InterpreterCache::new();
                for (at, pick) in mine {
                    let (Some(old), Some(new)) = (pdf.pages().get(pick.page), made.pages().get(at)) else { bail!(BROKEN) };
                    let ((w, h), (nw, nh)) = (old.render_dimensions(), new.render_dimensions());
                    if (w - nw).abs() > 0.5 || (h - nh).abs() > 0.5 { bail!(BROKEN) }
                    if crate::pdftext::page_drawn(old, &cache) != crate::pdftext::page_drawn(new, &made_cache) { bail!(BROKEN) }
                }
            }
        }
        Ok(())
    }
}

/// What the page tree hands down to a page that does not say it itself.
fn inherited(doc: &Document, page: ObjectId, key: &[u8]) -> Option<Object> {
    let mut at = page;
    let mut seen = HashSet::new();
    while seen.insert(at) {
        let dict = doc.get_dictionary(at).ok()?;
        if let Ok(value) = dict.get(key) && !matches!(doc.dereference(value), Ok((_, Object::Null)) | Err(_)) { return Some(value.clone()) }
        at = dict.get(b"Parent").and_then(Object::as_reference).ok()?;
    }
    None
}

/// The `Rotate` of a page turned a number of quarters further.
fn turned(doc: &Document, page: ObjectId, turn: u8) -> i64 {
    let own = inherited(doc, page, b"Rotate").and_then(|value| doc.dereference(&value).ok().and_then(|(_, value)| value.as_float().ok())).unwrap_or(0.) as i64;
    (own / 90 * 90 + 90 * i64::from(turn)).rem_euclid(360)
}

/// The title, the authors and the rest a file says of itself, each a plain value.
fn info(doc: &Document) -> Option<Dictionary> {
    let (_, info) = doc.trailer.get(b"Info").ok().and_then(|info| doc.dereference(info).ok())?;
    let kept: Dictionary = info.as_dict().ok()?.iter().filter_map(|(key, value)| {
        let (_, value) = doc.dereference(value).ok()?;
        matches!(value, Object::String(..) | Object::Name(_)).then(|| (key.clone(), value.clone()))
    }).collect();
    (!kept.is_empty()).then_some(kept)
}

/// Copies the picked pages of one source, with what they reach, into the new file.
struct Copier<'a> {
    source: &'a Source,
    out: &'a mut Document,
    /// The source's pages: where each stands in the new file first, or that it does not.
    pages: HashMap<ObjectId, Option<ObjectId>>,
    /// The objects copied, by what they are in the source.
    taken: HashMap<ObjectId, ObjectId>,
    /// Those given a place in the new file and not written yet.
    waiting: Vec<(ObjectId, ObjectId)>,
    /// The places the source names, for the links that go by a name; read when the first such link is met.
    places: Option<HashMap<Vec<u8>, Object>>,
    /// The annotations of every page of the source: one is copied with its page and no other way.
    annotations: HashSet<ObjectId>,
}

/// The annotations of one page, by what they are in the source: each copy of a page has its own.
type Own = HashMap<ObjectId, ObjectId>;

impl<'a> Copier<'a> {
    fn new(source: &'a Source, out: &'a mut Document, mine: &[(ObjectId, &Pick)]) -> Copier<'a> {
        let mut pages: HashMap<ObjectId, Option<ObjectId>> = source.pages.iter().map(|id| (*id, None)).collect();
        for (id, pick) in mine {
            if let Some(place) = pages.get_mut(&source.pages[pick.page]) { place.get_or_insert(*id); }
        }
        let annotations = source.pages.iter().flat_map(|page| annotation_ids(&source.doc, *page)).collect();
        Copier { source, out, pages, taken: HashMap::new(), waiting: vec![], places: None, annotations }
    }

    fn page(&mut self, id: ObjectId, pick: &Pick, tree: ObjectId) {
        let doc = &self.source.doc;
        let old = self.source.pages[pick.page];
        let Ok(dict) = doc.get_dictionary(old) else { return };
        let none = Own::new();
        let mut page = Dictionary::new();
        for (key, value) in dict.iter() {
            // Where the page stood, the article's bead on it, its place in the structure tree (none is brought), what
            // opening it does; the annotations are copied each in its own right below.
            if [b"Parent".as_slice(), b"B", b"StructParents", b"AA", b"Annots", b"Resources", b"MediaBox", b"CropBox", b"Rotate"].contains(&key.as_slice()) { continue }
            let value = self.copied(value, &none);
            page.set(key.clone(), value);
        }
        for key in [b"MediaBox".as_slice(), b"CropBox"] {
            if let Some(value) = inherited(doc, old, key) {
                let value = self.copied(&value, &none);
                page.set(key, value);
            }
        }
        let rotate = turned(doc, old, pick.turn);
        if rotate != 0 { page.set("Rotate", rotate) }
        if let Some(resources) = inherited(doc, old, b"Resources") {
            let resources = self.resources(&resources, dict.get(b"Contents").ok());
            page.set("Resources", resources);
        }
        page.set("Type", "Page");
        page.set("Parent", tree);
        let annotations = self.page_annotations(old, id);
        if !annotations.is_empty() { page.set("Annots", annotations) }
        self.out.objects.insert(id, Object::Dictionary(page));
        self.settle();
    }

    /// Write the objects given a place since: each may give others one.
    fn settle(&mut self) {
        let none = Own::new();
        while let Some((old, new)) = self.waiting.pop() {
            let value = self.source.doc.objects.get(&old).map_or(Object::Null, |value| self.copied(value, &none));
            self.out.objects.insert(new, value);
        }
    }

    /// An object as it stands in the new file: what it points at gets a place there, except a page left out, an
    /// annotation of one, and the trees a file is held together by.
    fn copied(&mut self, value: &Object, own: &Own) -> Object {
        match value {
            Object::Reference(id) => self.reference(*id, own),
            Object::Array(items) => Object::Array(items.iter().map(|item| self.copied(item, own)).collect()),
            Object::Dictionary(dict) => Object::Dictionary(self.dictionary(dict, own)),
            Object::Stream(stream) => {
                let mut copy = stream.clone();
                let mut dict = stream.dict.clone();
                let resources = dict.remove(b"Resources");
                copy.dict = self.dictionary(&dict, own);
                // A drawing within a page may name the list the whole file shares.
                if let Some(resources) = resources { copy.dict.set("Resources", self.resources(&resources, Some(value))) }
                copy.dict.set("Length", copy.content.len() as i64);
                Object::Stream(copy)
            }
            plain => plain.clone(),
        }
    }

    fn dictionary(&mut self, dict: &Dictionary, own: &Own) -> Dictionary {
        // A drawing's place in the structure tree, which is not brought.
        dict.iter().filter(|(key, _)| !matches!(key.as_slice(), b"StructParent" | b"StructParents")).map(|(key, value)| (key.clone(), self.copied(value, own))).collect()
    }

    fn reference(&mut self, id: ObjectId, own: &Own) -> Object {
        if let Some(id) = own.get(&id) { return Object::Reference(*id) }
        if let Some(page) = self.pages.get(&id) { return page.map_or(Object::Null, Object::Reference) }
        if let Some(id) = self.taken.get(&id) { return Object::Reference(*id) }
        let Some(target) = self.source.doc.objects.get(&id) else { return Object::Null };
        if self.annotations.contains(&id) { return Object::Null }
        if target.type_name().is_ok_and(|kind| [b"Pages".as_slice(), b"Catalog", b"StructTreeRoot", b"StructElem", b"Outlines", b"Thread", b"Bead"].contains(&kind)) { return Object::Null }
        let new = self.out.new_object_id();
        self.taken.insert(id, new);
        self.waiting.push((id, new));
        Object::Reference(new)
    }

    /// A page's resources, of the pictures and patterns only those named by what the page draws: a file may keep one
    /// list for all its pages, and with it the pictures of those left out.
    fn resources(&mut self, resources: &Object, contents: Option<&Object>) -> Object {
        let doc = &self.source.doc;
        let none = Own::new();
        let Ok((_, Object::Dictionary(dict))) = doc.dereference(resources) else { return self.copied(resources, &none) };
        let lists: Vec<(&[u8], &Dictionary)> = [b"XObject".as_slice(), b"Pattern"].into_iter().filter_map(|key| Some((key, doc.dereference(dict.get(key).ok()?).ok()?.1.as_dict().ok()?))).collect();
        let used = named(doc, contents, &lists);
        // Everything is used, or what is used cannot be read: the list as it is, shared with the pages that have the same.
        let Some(used) = used.filter(|used| lists.iter().any(|(_, list)| list.iter().any(|(name, _)| !used.contains(name)))) else { return self.copied(resources, &none) };
        let mut kept = Dictionary::new();
        for (key, value) in dict.iter() {
            let value = match lists.iter().find(|(list, _)| *list == key.as_slice()) {
                Some((_, list)) => Object::Dictionary(list.iter().filter(|(name, _)| used.contains(*name)).map(|(name, value)| (name.clone(), self.copied(value, &none))).collect()),
                None => self.copied(value, &none),
            };
            kept.set(key.clone(), value);
        }
        Object::Dictionary(kept)
    }

    /// The annotations of a page, without the links to pages left out.
    fn page_annotations(&mut self, old: ObjectId, page: ObjectId) -> Vec<Object> {
        let doc = &self.source.doc;
        let listed = doc.get_dictionary(old).ok().and_then(|dict| dict.get(b"Annots").ok()).and_then(|list| doc.dereference(list).ok()).and_then(|(_, list)| list.as_array().ok());
        let Some(listed) = listed else { return vec![] };
        // Each has its place before any is written: one may point at another (a note and its window, a reply).
        let mut kept: Vec<(Dictionary, ObjectId, bool)> = vec![];
        let mut own = Own::new();
        let mut windows = vec![];
        for item in listed {
            let Ok((id, Object::Dictionary(dict))) = doc.dereference(item) else { continue };
            if id.is_some_and(|id| own.contains_key(&id)) { continue }
            let Some(dict) = self.annotation(dict) else { continue };
            let new = self.out.new_object_id();
            if let Some(id) = id { own.insert(id, new); }
            if let Ok(window) = dict.get(b"Popup").and_then(Object::as_reference) { windows.push(window) }
            kept.push((dict, new, true));
        }
        // A note's window the page does not list itself.
        for window in windows {
            if own.contains_key(&window) { continue }
            let Ok(dict) = doc.get_dictionary(window) else { continue };
            let Some(dict) = self.annotation(dict) else { continue };
            let new = self.out.new_object_id();
            own.insert(window, new);
            kept.push((dict, new, false));
        }
        let mut out = vec![];
        for (dict, new, on_page) in kept {
            let mut copy = self.dictionary(&dict, &own);
            copy.set("P", page);
            self.out.objects.insert(new, Object::Dictionary(copy));
            if on_page { out.push(Object::Reference(new)) }
        }
        out
    }

    /// An annotation without what leads out of its page: none when it is a link to a page left out, or to nowhere.
    fn annotation(&mut self, dict: &Dictionary) -> Option<Dictionary> {
        let doc = &self.source.doc;
        let mut copy = dict.clone();
        for key in [b"P".as_slice(), b"AA"] { copy.remove(key); }
        let kind = dict.get(b"Subtype").and_then(Object::as_name).unwrap_or_default();
        if kind == b"Widget" {
            // A form's box says the rest in the field it belongs to, which holds the boxes of other pages as well:
            // what it says is written on the box, and the form is left behind.
            let mut above = dict.get(b"Parent").and_then(Object::as_reference).ok();
            let mut seen = HashSet::new();
            while let Some(id) = above.filter(|id| seen.insert(*id)) {
                let Ok(field) = doc.get_dictionary(id) else { break };
                for key in [b"FT".as_slice(), b"V", b"Ff", b"DA", b"Q", b"MaxLen"] {
                    if !copy.has(key) && let Ok(value) = field.get(key) { copy.set(key, value.clone()) }
                }
                above = field.get(b"Parent").and_then(Object::as_reference).ok();
            }
            for key in [b"Parent".as_slice(), b"Kids"] { copy.remove(key); }
        }
        let action = dict.get(b"A").ok().and_then(|action| doc.dereference(action).ok()).and_then(|(_, action)| action.as_dict().ok());
        let does = action.and_then(|action| action.get(b"S").and_then(Object::as_name).ok()).unwrap_or_default();
        let goes = match does {
            b"GoTo" => action.and_then(|action| action.get(b"D").ok()),
            _ => dict.get(b"Dest").ok(),
        };
        copy.remove(b"Dest");
        // To an address, another file, the next page: as it is, without what would be done after it. Anything else
        // (a script, a form sent off) speaks of the form or the file left behind.
        if !matches!(does, b"URI" | b"GoToR" | b"Launch" | b"Named") {
            copy.remove(b"A");
        } else if let Some(action) = action {
            let mut action = action.clone();
            action.remove(b"Next");
            copy.set("A", action);
        }
        match goes.map(|goes| self.place(goes)) {
            Some(Some(place)) => copy.set("Dest", place),
            // A link to a page left out, or to a place that is nowhere: nothing to click.
            Some(None) if kind == b"Link" => return None,
            None if kind == b"Link" && !copy.has(b"A") => return None,
            _ => {}
        }
        Some(copy)
    }

    /// Where a link goes, as the page itself (a reference into the source) and the place on it; none when that page is left out.
    fn place(&mut self, goes: &Object) -> Option<Object> {
        let doc = &self.source.doc;
        let (_, goes) = doc.dereference(goes).ok()?;
        let named = match goes {
            Object::Name(name) | Object::String(name, _) => {
                let places = self.places.get_or_insert_with(|| places(doc));
                Some(places.get(name)?.clone())
            }
            _ => None,
        };
        let mut place = named.as_ref().unwrap_or(goes).as_array().ok()?.clone();
        // Some writers give the page's number where the page is meant.
        let page = match place.first()? {
            Object::Reference(id) => *id,
            Object::Integer(number) => *self.source.pages.get(usize::try_from(*number).ok()?)?,
            _ => return None,
        };
        self.pages.get(&page).copied().flatten()?;
        place[0] = Object::Reference(page);
        Some(Object::Array(place))
    }
}

/// The annotations of a page that are objects of their own.
fn annotation_ids(doc: &Document, page: ObjectId) -> Vec<ObjectId> {
    doc.get_dictionary(page).ok().and_then(|dict| dict.get(b"Annots").ok()).and_then(|list| doc.dereference(list).ok()).and_then(|(_, list)| list.as_array().ok()).map(|list| list.iter().filter_map(|item| item.as_reference().ok()).collect()).unwrap_or_default()
}

/// The places a file names: the dictionary of the first versions, and the tree of names since.
fn places(doc: &Document) -> HashMap<Vec<u8>, Object> {
    let mut out = HashMap::new();
    let Ok(catalog) = doc.catalog() else { return out };
    let mut keep = |name: &[u8], value: &Object| {
        let Ok((_, value)) = doc.dereference(value) else { return };
        // The place itself, or a dictionary with it under `D`.
        let place = match value {
            Object::Dictionary(dict) => dict.get(b"D").ok().and_then(|place| doc.dereference(place).ok()).map(|(_, place)| place),
            value => Some(value),
        };
        if let Some(place @ Object::Array(_)) = place { out.entry(name.to_vec()).or_insert_with(|| place.clone()); }
    };
    fn dict<'a>(doc: &'a Document, value: &'a Object) -> Option<&'a Dictionary> {
        doc.dereference(value).ok()?.1.as_dict().ok()
    }
    let dict = |value| dict(doc, value);
    if let Some(old) = catalog.get(b"Dests").ok().and_then(dict) {
        for (name, value) in old.iter() { keep(name, value) }
    }
    let mut seen = HashSet::new();
    let mut waiting: Vec<&Object> = catalog.get(b"Names").ok().and_then(dict).and_then(|names| names.get(b"Dests").ok()).into_iter().collect();
    while let Some(node) = waiting.pop() {
        if let Object::Reference(id) = node && !seen.insert(*id) { continue }
        let Some(node) = dict(node) else { continue };
        let list = |key: &[u8]| node.get(key).ok().and_then(|list| doc.dereference(list).ok()).and_then(|(_, list)| list.as_array().ok());
        if let Some(names) = list(b"Names") {
            for pair in names.as_chunks::<2>().0 {
                if let Ok((_, Object::String(name, _))) = doc.dereference(&pair[0]) { keep(name, &pair[1]) }
            }
        }
        if let Some(kids) = list(b"Kids") { waiting.extend(kids) }
    }
    out
}

/// The names written in what a page draws (`/Im1 Do`, `/P0 scn`), and in what the drawings among them do that have no
/// resources of their own and so use the page's. More names than are used may be found (a string that looks like one),
/// never fewer; none at all when a stream cannot be unpacked, and then nothing may be left out.
fn named(doc: &Document, contents: Option<&Object>, lists: &[(&[u8], &Dictionary)]) -> Option<HashSet<Vec<u8>>> {
    let mut used = HashSet::new();
    let Some(contents) = contents else { return Some(used) };
    let (_, contents) = doc.dereference(contents).ok()?;
    let mut streams: Vec<&Object> = match contents {
        Object::Array(parts) => parts.iter().filter_map(|part| doc.dereference(part).ok()).map(|(_, part)| part).collect(),
        one => vec![one],
    };
    let mut read: HashSet<(usize, &[u8])> = HashSet::new();
    while let Some(stream) = streams.pop() {
        match stream {
            Object::Stream(stream) => names(&stream.get_plain_content().ok()?, &mut used),
            Object::Null => {}
            _ => return None,
        }
        for (of, (_, list)) in lists.iter().enumerate() {
            for (name, value) in list.iter() {
                if !used.contains(name) || !read.insert((of, name)) { continue }
                let Ok((_, target @ Object::Stream(drawing))) = doc.dereference(value) else { continue };
                let picture = drawing.dict.get(b"Subtype").and_then(Object::as_name).is_ok_and(|kind| kind == b"Image");
                if !picture && !drawing.dict.has(b"Resources") { streams.push(target) }
            }
        }
    }
    Some(used)
}

/// Every `/name` in a content stream, `#20` read as the byte it stands for.
fn names(content: &[u8], into: &mut HashSet<Vec<u8>>) {
    let ends = |byte: u8| byte.is_ascii_whitespace() || byte == 0 || b"()<>[]{}/%".contains(&byte);
    let mut at = 0;
    while let Some(found) = content[at..].iter().position(|byte| *byte == b'/') {
        at += found + 1;
        let mut name = vec![];
        while at < content.len() && !ends(content[at]) {
            let hex = |at: usize| content.get(at).and_then(|byte| (*byte as char).to_digit(16));
            if content[at] == b'#' && let (Some(high), Some(low)) = (hex(at + 1), hex(at + 2)) {
                name.push((high * 16 + low) as u8);
                at += 3;
            } else {
                name.push(content[at]);
                at += 1;
            }
        }
        if !name.is_empty() { into.insert(name); }
    }
}

/// The layers of the sources that came along, and those of them a source does not show.
#[derive(Default)]
struct Layers {
    all: Vec<Object>,
    off: Vec<Object>,
}

impl Layers {
    fn add(&mut self, doc: &Document, taken: &HashMap<ObjectId, ObjectId>) {
        let dict = |value: &Object| doc.dereference(value).ok().and_then(|(_, value)| value.as_dict().ok()).cloned();
        let Some(layers) = doc.catalog().ok().and_then(|catalog| catalog.get(b"OCProperties").ok()).and_then(dict) else { return };
        let Some(shown) = layers.get(b"D").ok().and_then(dict) else { return };
        let list = |dict: &Dictionary, key: &[u8]| -> Vec<ObjectId> {
            dict.get(key).ok().and_then(|list| doc.dereference(list).ok()).and_then(|(_, list)| list.as_array().ok()).map(|list| list.iter().filter_map(|item| item.as_reference().ok()).collect()).unwrap_or_default()
        };
        let hidden_first = shown.get(b"BaseState").and_then(Object::as_name).is_ok_and(|state| state == b"OFF");
        let (on, off) = (list(&shown, b"ON"), list(&shown, b"OFF"));
        for layer in list(&layers, b"OCGs") {
            let Some(new) = taken.get(&layer) else { continue };
            self.all.push(Object::Reference(*new));
            if off.contains(&layer) || hidden_first && !on.contains(&layer) { self.off.push(Object::Reference(*new)) }
        }
    }

    fn written(self) -> Option<Dictionary> {
        if self.all.is_empty() { return None }
        Some(dictionary! {"OCGs" => self.all.clone(), "D" => dictionary! {"Order" => self.all, "OFF" => self.off}})
    }
}

/// What came of making a new file smaller (`shrink`).
#[derive(Debug, PartialEq)]
pub enum Packed {
    /// The smaller one is what is kept.
    Smaller,
    /// Less than a tenth would have gone: the file as it was put together is kept.
    Same,
    /// It could not be done, for this reason: the same.
    Failed(String),
}

/// A file put together, its large pictures made smaller where that pays (导出时压缩图片).
pub fn packed(bytes: Vec<u8>) -> (Vec<u8>, Packed) {
    let shrink = || -> Result<crate::shrink::Shrunk> {
        let pdf = Pdf::new(bytes.clone()).map_err(|_| anyhow!("无法解析这个 PDF 的结构。"))?;
        let small = crate::shrink::shrink_read(&mut objects(&pdf), &bytes, pdf.pages().len())?;
        if Pdf::new(small.bytes.clone()).map_or(0, |small| small.pages().len()) != pdf.pages().len() { bail!("压缩后的文件和原文件读起来不一样，没有保存。") }
        Ok(small)
    };
    match std::panic::catch_unwind(shrink) {
        Ok(Ok(small)) if small.worth() => (small.bytes, Packed::Smaller),
        Ok(Ok(_)) => (bytes, Packed::Same),
        Ok(Err(err)) => (bytes, Packed::Failed(format!("{err:#}"))),
        Err(_) => (bytes, Packed::Failed("压缩时出了错。".into())),
    }
}

// ---- the sequence of pages the window shows

/// The places (from 0) typed as 「3-5, 9」 among `count` pages; a range may be written backwards or left open
/// (「8-」), and a number past the end counts for nothing. None when something typed is no place.
pub fn positions(text: &str, count: usize) -> Option<BTreeSet<usize>> {
    let mut out = BTreeSet::new();
    for part in text.split(|c: char| c.is_whitespace() || ",，、;；".contains(c)).filter(|part| !part.is_empty()) {
        let number = |text: &str| text.parse::<usize>().ok().filter(|n| *n > 0);
        let (from, to) = match part.split_once(['-', '–', '—', '~', '～']) {
            Some((from, "")) => (number(from)?, count),
            Some(("", to)) => (1, number(to)?),
            Some((from, to)) => (number(from)?, number(to)?),
            None => (number(part)?, number(part)?),
        };
        out.extend(from.min(to) - 1..from.max(to).min(count));
    }
    Some(out)
}

/// The sequence with the chosen places moved, in their order, to stand before what is at `to` now (`len` is the end),
/// and where they stand then.
pub fn moved<T: Copy>(sequence: &[T], chosen: &BTreeSet<usize>, to: usize) -> (Vec<T>, Range<usize>) {
    let held: Vec<T> = chosen.iter().filter_map(|at| sequence.get(*at).copied()).collect();
    let mut out: Vec<T> = sequence.iter().enumerate().filter(|(at, _)| !chosen.contains(at)).map(|(_, one)| *one).collect();
    let at = to.min(sequence.len()) - chosen.iter().filter(|chosen| **chosen < to.min(sequence.len())).count();
    let end = at + held.len();
    out.splice(at..at, held);
    (out, at..end)
}

/// The sequence taken apart: every `every` pages a file.
pub fn split(picks: &[Pick], every: usize) -> Vec<Vec<Pick>> {
    picks.chunks(every.max(1)).map(<[Pick]>::to_vec).collect()
}

/// Each source's remaining pages, in the order they stand, by source: those with none left out.
pub fn by_source(picks: &[Pick]) -> Vec<(usize, Vec<Pick>)> {
    let sources: BTreeSet<usize> = picks.iter().map(|pick| pick.source).collect();
    sources.into_iter().map(|source| (source, picks.iter().filter(|pick| pick.source == source).copied().collect())).collect()
}

/// Write a result under a name of its own in `folder`: 「name.pdf」, or 「name 2.pdf」 where that is taken. No file that is
/// there is written over.
pub fn write_beside(folder: &Path, stem: &str, bytes: &[u8]) -> Result<PathBuf> {
    let mut number = 1;
    let path = loop {
        let path = folder.join(if number == 1 { format!("{stem}.pdf") } else { format!("{stem} {number}.pdf") });
        if path.symlink_metadata().is_err() { break path }
        number += 1;
    };
    write(&path, bytes)?;
    Ok(path)
}

/// Write a result, under another name beside it first, so that a failure leaves no half of a file.
pub fn write(target: &Path, bytes: &[u8]) -> Result<()> {
    let name = target.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_else(|| "export.pdf".into());
    let part = target.with_file_name(format!(".{name}.part"));
    let saved = std::fs::write(&part, bytes).and_then(|_| std::fs::rename(&part, target));
    if let Err(err) = saved {
        let _ = std::fs::remove_file(&part);
        return Err(anyhow!("无法写入 {}：{err}", target.display()));
    }
    Ok(())
}

/// Whether `target` is one of the files put in: a result is never written over a source.
pub fn is_source(target: &Path, sources: &[PathBuf]) -> bool {
    let Ok(target) = target.canonicalize() else { return false };
    sources.iter().any(|source| source.canonicalize().is_ok_and(|source| source == target))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::StringFormat;

    /// A file being made: pages of one line of text each, what they share kept on the page tree.
    struct Draft {
        doc: Document,
        pages: Vec<ObjectId>,
        shared: ObjectId,
    }

    fn line(words: &str) -> Stream {
        Stream::new(Dictionary::new(), format!("BT /F1 12 Tf 72 720 Td ({words}) Tj ET").into_bytes())
    }

    impl Draft {
        /// The pages say these words; size, resources and turn are inherited.
        fn new(words: &[&str], rotate: i64) -> Draft {
            let mut doc = Document::with_version("1.5");
            let tree = doc.new_object_id();
            let font = doc.add_object(dictionary! {"Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica"});
            let shared = doc.add_object(dictionary! {"Font" => dictionary! {"F1" => font}});
            let pages: Vec<ObjectId> = words.iter().map(|words| {
                let content = doc.add_object(line(words));
                doc.add_object(dictionary! {"Type" => "Page", "Parent" => tree, "Contents" => content})
            }).collect();
            doc.objects.insert(tree, Object::Dictionary(dictionary! {
                "Type" => "Pages", "Kids" => pages.iter().map(|id| Object::Reference(*id)).collect::<Vec<_>>(), "Count" => pages.len() as i64,
                "MediaBox" => vec![0.into(), 0.into(), 400.into(), 800.into()], "Resources" => shared, "Rotate" => rotate,
            }));
            let catalog = doc.add_object(dictionary! {"Type" => "Catalog", "Pages" => tree});
            doc.trailer.set("Root", catalog);
            Draft { doc, pages, shared }
        }

        fn set(&mut self, page: usize, key: &str, value: impl Into<Object>) {
            let id = self.pages[page];
            self.doc.get_dictionary_mut(id).unwrap().set(key, value);
        }

        fn annotate(&mut self, page: usize, annotations: Vec<Dictionary>) -> Vec<ObjectId> {
            let ids: Vec<ObjectId> = annotations.into_iter().map(|one| self.doc.add_object(one)).collect();
            self.set(page, "Annots", ids.iter().map(|id| Object::Reference(*id)).collect::<Vec<_>>());
            ids
        }

        fn bytes(&self) -> Vec<u8> {
            let mut bytes = vec![];
            self.doc.clone().save_to(&mut bytes).unwrap();
            bytes
        }
    }

    fn picks(of: &[(usize, usize, u8)]) -> Vec<Pick> {
        of.iter().map(|&(source, page, turn)| Pick { source, page, turn }).collect()
    }

    fn made(files: &[&Draft], of: &[(usize, usize, u8)]) -> Vec<u8> {
        Sources::read(files.iter().map(|file| file.bytes()).collect()).unwrap().assemble(&picks(of)).unwrap()
    }

    fn said(bytes: &[u8]) -> Vec<String> {
        crate::pdftext::pages(bytes.to_vec()).unwrap().into_iter().map(|page| page.trim().to_string()).collect()
    }

    /// Whether the words are anywhere in the file, its streams unpacked: not only not shown.
    fn holds(bytes: &[u8], words: &str) -> bool {
        let mut doc = Document::load_mem(bytes).unwrap();
        doc.decompress();
        fn within(object: &Object, words: &[u8]) -> bool {
            let has = |bytes: &[u8]| bytes.windows(words.len()).any(|part| part == words);
            match object {
                Object::String(text, _) => has(text),
                Object::Array(items) => items.iter().any(|item| within(item, words)),
                Object::Dictionary(dict) => dict.iter().any(|(_, value)| within(value, words)),
                Object::Stream(stream) => has(&stream.content) || stream.dict.iter().any(|(_, value)| within(value, words)),
                _ => false,
            }
        }
        doc.objects.values().any(|object| within(object, words.as_bytes()))
    }

    fn page(bytes: &[u8], at: usize) -> (Document, Dictionary) {
        let doc = Document::load_mem(bytes).unwrap();
        let id = doc.page_iter().nth(at).unwrap();
        let dict = doc.get_dictionary(id).unwrap().clone();
        (doc, dict)
    }

    fn annotations(bytes: &[u8], at: usize) -> Vec<Dictionary> {
        let (doc, page) = page(bytes, at);
        let Ok(list) = page.get(b"Annots").and_then(Object::as_array) else { return vec![] };
        list.iter().map(|one| doc.dereference(one).unwrap().1.as_dict().unwrap().clone()).collect()
    }

    #[test]
    fn files_are_joined_in_the_order_picked() {
        let (a, b) = (Draft::new(&["Root one", "Root two"], 0), Draft::new(&["Shoot one", "Shoot two", "Shoot three"], 0));
        let bytes = made(&[&a, &b], &[(0, 0, 0), (1, 2, 0), (0, 1, 0), (1, 0, 0), (0, 0, 0)]);
        assert_eq!(said(&bytes), ["Root one", "Shoot three", "Root two", "Shoot one", "Root one"]);
        // A page picked twice is two pages.
        let doc = Document::load_mem(&bytes).unwrap();
        assert_eq!(doc.page_iter().collect::<HashSet<_>>().len(), 5);
    }

    #[test]
    fn what_the_tree_hands_down_is_written_on_the_page() {
        let mut draft = Draft::new(&["Upright", "Own turn"], 90);
        draft.set(1, "Rotate", 180);
        draft.set(1, "CropBox", vec![10.into(), 20.into(), 310.into(), 620.into()]);
        let bytes = made(&[&draft], &[(0, 0, 0), (0, 1, 0)]);
        let (_, first) = page(&bytes, 0);
        assert_eq!(first.get(b"Rotate").unwrap().as_i64().unwrap(), 90);
        assert_eq!(first.get(b"MediaBox").unwrap().as_array().unwrap().len(), 4);
        assert!(first.has(b"Resources") && !first.has(b"CropBox"));
        let (_, second) = page(&bytes, 1);
        assert_eq!(second.get(b"Rotate").unwrap().as_i64().unwrap(), 180);
        assert_eq!(look(&bytes).unwrap().sizes, [(800., 400.), (300., 600.)]);
    }

    #[test]
    fn a_turn_is_added_to_the_pages_own() {
        let draft = Draft::new(&["Sideways"], 270);
        for (turn, rotate) in [(0, 270), (1, 0), (2, 90), (3, 180)] {
            let bytes = made(&[&draft], &[(0, 0, turn)]);
            let found = page(&bytes, 0).1.get(b"Rotate").map_or(0, |value| value.as_i64().unwrap());
            assert_eq!(found, rotate);
        }
    }

    #[test]
    fn a_page_left_out_leaves_the_file() {
        let mut draft = Draft::new(&["Kept one", "Xylophone", "Kept two"], 0);
        let (kept, gone) = (draft.pages[0], draft.pages[1]);
        let last = draft.pages[2];
        // Everything a kept page can reach a dropped one by: a link to it, by itself, through an action and by name; a bead
        // of an article; a form's field with a box on each page; a note answering one over there.
        let box_there = draft.doc.add_object(dictionary! {"Type" => "Annot", "Subtype" => "Widget", "P" => gone, "Rect" => vec![0.into(), 0.into(), 9.into(), 9.into()]});
        let box_here = draft.doc.new_object_id();
        let field = draft.doc.add_object(dictionary! {"FT" => "Tx", "T" => Object::string_literal("name"), "V" => Object::string_literal("Filled in"), "Kids" => vec![box_there.into(), box_here.into()]});
        draft.doc.get_dictionary_mut(box_there).unwrap().set("Parent", field);
        draft.set(1, "Annots", vec![box_there.into()]);
        draft.doc.objects.insert(box_here, Object::Dictionary(dictionary! {"Type" => "Annot", "Subtype" => "Widget", "P" => kept, "Parent" => field, "AA" => dictionary! {"K" => dictionary! {"S" => "GoTo", "D" => vec![gone.into(), "Fit".into()]}}}));
        let link = |goes: Dictionary| { let mut link = dictionary! {"Type" => "Annot", "Subtype" => "Link", "Rect" => vec![0.into(), 0.into(), 9.into(), 9.into()]}; link.extend(&goes); link };
        let place = |page: ObjectId| Object::Array(vec![page.into(), "Fit".into()]);
        let mut ids = draft.annotate(0, vec![
            link(dictionary! {"Dest" => place(gone)}),
            link(dictionary! {"A" => dictionary! {"S" => "GoTo", "D" => place(gone)}}),
            link(dictionary! {"Dest" => Object::string_literal("there")}),
            link(dictionary! {"Dest" => Object::string_literal("nowhere")}),
            link(dictionary! {"Dest" => place(last)}),
            link(dictionary! {"A" => dictionary! {"S" => "GoTo", "D" => Object::string_literal("here")}}),
            link(dictionary! {"A" => dictionary! {"S" => "URI", "URI" => Object::string_literal("https://example.org"), "Next" => dictionary! {"S" => "GoTo", "D" => place(gone)}}}),
        ]);
        ids.push(box_here);
        draft.set(0, "Annots", ids.iter().map(|id| Object::Reference(*id)).collect::<Vec<_>>());
        let bead = draft.doc.add_object(dictionary! {"Type" => "Bead", "P" => gone});
        draft.set(0, "B", vec![bead.into()]);
        let named = draft.doc.add_object(dictionary! {"Names" => vec![Object::string_literal("here"), dictionary! {"D" => place(last)}.into(), Object::string_literal("there"), place(gone)]});
        let names = draft.doc.add_object(dictionary! {"Dests" => dictionary! {"Kids" => vec![named.into()]}});
        let outline = draft.doc.add_object(dictionary! {"Type" => "Outlines", "Title" => Object::string_literal("Xylophone")});
        let catalog = draft.doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
        let catalog = draft.doc.get_dictionary_mut(catalog).unwrap();
        catalog.set("Names", names);
        catalog.set("Outlines", outline);
        assert!(holds(&draft.bytes(), "Xylophone"));
        let bytes = made(&[&draft], &[(0, 0, 0), (0, 2, 0)]);
        assert_eq!(said(&bytes), ["Kept one", "Kept two"]);
        assert!(!holds(&bytes, "Xylophone"));
        // The links that still lead somewhere do, the named one to the page itself; the form's box is there without its form.
        let doc = Document::load_mem(&bytes).unwrap();
        let second = doc.page_iter().nth(1).unwrap();
        let left = annotations(&bytes, 0);
        assert_eq!(left.len(), 4);
        for link in &left[..2] { assert_eq!(link.get(b"Dest").unwrap().as_array().unwrap()[0].as_reference().unwrap(), second) }
        let address = left[2].get(b"A").unwrap().as_dict().unwrap();
        assert!(address.has(b"URI") && !address.has(b"Next"));
        assert!(!left[3].has(b"Parent") && !left[3].has(b"AA"));
        assert_eq!(left[3].get(b"V").unwrap().as_str().unwrap(), b"Filled in");
    }

    #[test]
    fn a_picture_only_a_page_left_out_draws_goes_with_it() {
        let mut draft = Draft::new(&["One", "Two"], 0);
        // One list of drawings for the whole file: a page's own words stand in a drawing, and one drawing uses another
        // through the page's list.
        let form = |words: &str| Stream::new(dictionary! {"Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), 400.into(), 800.into()]}, words.as_bytes().to_vec());
        let outer = draft.doc.add_object(form("q /In#6eer Do Q"));
        let inner = draft.doc.add_object(form("BT /F1 12 Tf 72 500 Td (Nested words) Tj ET"));
        let other = draft.doc.add_object(form("BT /F1 12 Tf 72 500 Td (Xylophone) Tj ET"));
        let shared = draft.shared;
        draft.doc.get_dictionary_mut(shared).unwrap().set("XObject", dictionary! {"Outer" => outer, "Inner" => inner, "Other" => other});
        // A drawing of its own that names the same list.
        let naming = draft.doc.add_object(form("q /Inner Do Q"));
        if let Ok(stream) = draft.doc.get_object_mut(naming).and_then(Object::as_stream_mut) { stream.dict.set("Resources", shared) }
        draft.doc.get_dictionary_mut(shared).unwrap().get_mut(b"XObject").unwrap().as_dict_mut().unwrap().set("Naming", naming);
        let one = draft.doc.add_object(Stream::new(Dictionary::new(), b"/Outer Do q 1 0 0 1 0 -50 cm /Naming Do Q".to_vec()));
        let two = draft.doc.add_object(Stream::new(Dictionary::new(), b"/Other Do".to_vec()));
        draft.set(0, "Contents", one);
        draft.set(1, "Contents", two);
        let bytes = made(&[&draft], &[(0, 0, 0)]);
        assert!(said(&bytes)[0].contains("Nested words"));
        assert!(!holds(&bytes, "Xylophone"));
        // With both pages kept, both are whole.
        assert!(said(&made(&[&draft], &[(0, 1, 0), (0, 0, 0)]))[0].contains("Xylophone"));
    }

    #[test]
    fn a_page_picked_twice_has_its_own_notes() {
        let mut draft = Draft::new(&["One"], 0);
        let ids = draft.annotate(0, vec![dictionary! {"Type" => "Annot", "Subtype" => "Text", "Contents" => Object::string_literal("See"), "Rect" => vec![0.into(), 0.into(), 9.into(), 9.into()]}]);
        let window = draft.doc.add_object(dictionary! {"Type" => "Annot", "Subtype" => "Popup", "Parent" => ids[0]});
        draft.doc.get_dictionary_mut(ids[0]).unwrap().set("Popup", window);
        let bytes = made(&[&draft], &[(0, 0, 0), (0, 0, 0)]);
        let doc = Document::load_mem(&bytes).unwrap();
        let pages: Vec<ObjectId> = doc.page_iter().collect();
        let mut windows = HashSet::new();
        for (at, id) in pages.iter().enumerate() {
            let notes = annotations(&bytes, at);
            assert_eq!(notes.len(), 1);
            assert_eq!(notes[0].get(b"P").unwrap().as_reference().unwrap(), *id);
            let window = notes[0].get(b"Popup").unwrap().as_reference().unwrap();
            assert_eq!(doc.get_dictionary(window).unwrap().get(b"P").unwrap().as_reference().unwrap(), *id);
            windows.insert(window);
        }
        assert_eq!(windows.len(), 2);
    }

    #[test]
    fn a_layer_a_source_hides_stays_hidden() {
        let mut draft = Draft::new(&["One", "Two"], 0);
        let layer = |doc: &mut Document, name: &str| doc.add_object(dictionary! {"Type" => "OCG", "Name" => Object::string_literal(name)});
        let (seen, hidden, elsewhere) = (layer(&mut draft.doc, "Seen"), layer(&mut draft.doc, "Hidden"), layer(&mut draft.doc, "Elsewhere"));
        let mut resources = draft.doc.get_dictionary(draft.shared).unwrap().clone();
        resources.set("Properties", dictionary! {"A" => seen, "B" => hidden});
        draft.set(0, "Resources", resources);
        let catalog = draft.doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
        draft.doc.get_dictionary_mut(catalog).unwrap().set("OCProperties", dictionary! {"OCGs" => vec![seen.into(), hidden.into(), elsewhere.into()], "D" => dictionary! {"OFF" => vec![hidden.into()]}});
        let doc = Document::load_mem(&made(&[&draft], &[(0, 0, 0)])).unwrap();
        let layers = doc.catalog().unwrap().get(b"OCProperties").unwrap().as_dict().unwrap().clone();
        assert_eq!(layers.get(b"OCGs").unwrap().as_array().unwrap().len(), 2);
        let off = layers.get(b"D").unwrap().as_dict().unwrap().get(b"OFF").unwrap().as_array().unwrap().clone();
        assert_eq!(off.len(), 1);
        assert_eq!(doc.get_dictionary(off[0].as_reference().unwrap()).unwrap().get(b"Name").unwrap().as_str().unwrap(), b"Hidden");
    }

    #[test]
    fn a_paper_keeps_its_title_and_a_joined_file_has_none() {
        let mut draft = Draft::new(&["One", "Two"], 0);
        let info = draft.doc.add_object(dictionary! {"Title" => Object::String(b"Roots".to_vec(), StringFormat::Literal)});
        draft.doc.trailer.set("Info", info);
        let title = |bytes: &[u8]| super::info(&Document::load_mem(bytes).unwrap()).map(|info| info.get(b"Title").unwrap().as_str().unwrap().to_vec());
        assert_eq!(title(&made(&[&draft], &[(0, 1, 0)])), Some(b"Roots".to_vec()));
        assert_eq!(title(&made(&[&draft, &Draft::new(&["Other"], 0)], &[(0, 1, 0), (1, 0, 0)])), None);
    }

    #[test]
    fn what_is_not_a_pdf_or_is_protected_is_refused() {
        assert!(look(b"not a pdf").unwrap_err().to_string().contains("无法解析"));
        let draft = Draft::new(&["One"], 0);
        assert!(Sources::read(vec![draft.bytes()]).unwrap().assemble(&[]).is_err());
        assert!(Sources::read(vec![draft.bytes()]).unwrap().assemble(&picks(&[(0, 1, 0)])).is_err());
        // Protected as a program does it, with no password to open it, and with one: either is refused as protected.
        for password in ["", "open sesame"] {
            let mut doc = Document::load_mem(&draft.bytes()).unwrap();
            doc.trailer.set("ID", vec![Object::string_literal("0123456789abcdef"), Object::string_literal("0123456789abcdef")]);
            let version = lopdf::EncryptionVersion::V2 { document: &doc, owner_password: "owner", user_password: password, key_length: 128, permissions: lopdf::Permissions::all() };
            let state = lopdf::EncryptionState::try_from(version).unwrap();
            doc.encrypt(&state).unwrap();
            let mut bytes = vec![];
            doc.save_to(&mut bytes).unwrap();
            let refused = look(&bytes).unwrap_err().to_string();
            assert!(refused.contains("保护"), "{password:?}: {refused}");
        }
    }

    #[test]
    fn a_heavy_picture_is_packed_and_a_light_file_is_kept() {
        let heavy = Sources::read(vec![crate::shrink::tests::paper(4800, 3600, true, false)]).unwrap().assemble(&picks(&[(0, 0, 0)])).unwrap();
        let before = heavy.len();
        let (bytes, how) = packed(heavy);
        assert!(how == Packed::Smaller && bytes.len() * 2 < before);
        let light = made(&[&Draft::new(&["One"], 0)], &[(0, 0, 0)]);
        assert_eq!(packed(light.clone()), (light, Packed::Same));
    }

    #[test]
    fn places_typed_by_number() {
        let typed = |text: &str| positions(text, 10).map(|places| places.into_iter().collect::<Vec<_>>());
        assert_eq!(typed("3-5, 9"), Some(vec![2, 3, 4, 8]));
        assert_eq!(typed("5-3，1、1"), Some(vec![0, 2, 3, 4]));
        assert_eq!(typed("8- 40"), Some(vec![7, 8, 9]));
        assert_eq!(typed("-2"), Some(vec![0, 1]));
        assert_eq!(typed(""), Some(vec![]));
        assert_eq!((typed("3-x"), typed("0"), typed("two")), (None, None, None));
    }

    #[test]
    fn places_moved_and_a_sequence_taken_apart() {
        let sequence = ['a', 'b', 'c', 'd', 'e', 'f'];
        let go = |chosen: &[usize], to| moved(&sequence, &chosen.iter().copied().collect(), to);
        let text = |(out, place): (Vec<char>, Range<usize>)| (out.into_iter().collect::<String>(), place);
        assert_eq!(text(go(&[1, 3], 6)), ("acefbd".into(), 4..6));
        assert_eq!(text(go(&[4, 5], 0)), ("efabcd".into(), 0..2));
        assert_eq!(text(go(&[1, 3], 3)), ("acbdef".into(), 2..4));
        // Put down where they are, nothing moves.
        assert_eq!(text(go(&[2], 2)), ("abcdef".into(), 2..3));
        assert_eq!(text(go(&[2], 3)), ("abcdef".into(), 2..3));
        let all = picks(&[(1, 0, 0), (0, 0, 0), (1, 1, 0), (0, 1, 0), (0, 2, 0)]);
        assert_eq!(split(&all, 2).iter().map(Vec::len).collect::<Vec<_>>(), [2, 2, 1]);
        assert_eq!(by_source(&all).into_iter().map(|(source, picks)| (source, picks.len())).collect::<Vec<_>>(), [(0, 3), (1, 2)]);
    }

    #[test]
    fn a_result_never_takes_a_name_that_is_there() {
        let dir = std::env::temp_dir().join(format!("wisp-pdfpages-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let names: Vec<String> = (0..3).map(|_| write_beside(&dir, "综述_1", b"x").unwrap().file_name().unwrap().to_string_lossy().to_string()).collect();
        assert_eq!(names, ["综述_1.pdf", "综述_1 2.pdf", "综述_1 3.pdf"]);
        assert!(is_source(&dir.join("综述_1.pdf"), &[dir.join(".").join("综述_1.pdf")]) && !is_source(&dir.join("new.pdf"), &[dir.join("综述_1.pdf")]));
        assert!(write(&dir.join("missing").join("x.pdf"), b"x").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
