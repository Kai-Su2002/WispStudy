//! PDF 模式's engine on files of one's own, for a PDF that comes out wrong or is refused:
//!
//!     cargo run --release -p wisp_core --example pdfpages -- <folder to write in> a.pdf b.pdf … [--pack]
//!
//! Of each file a copy without its second page and with its first turned a quarter (`a.pdf`), and the first two pages
//! of all of them as one file (`joined.pdf`), each a new file. Says what each took and weighs, or why not. `--pack`
//! makes the large pictures smaller, as 导出时压缩图片 does. The files named are only read. Open the results with
//! another reader to see that they are whole.

use std::path::PathBuf;
use std::time::Instant;
use wisp_core::pdfpages::{Pick, Sources, packed, write_beside};

fn main() {
    let (mut args, pack) = (std::env::args().skip(1).collect::<Vec<_>>(), std::env::args().any(|arg| arg == "--pack"));
    args.retain(|arg| arg != "--pack");
    let Some((folder, files)) = args.split_first().filter(|(_, files)| !files.is_empty()) else { return println!("usage: pdfpages <folder> <a.pdf>… [--pack]") };
    let folder = PathBuf::from(folder);
    std::fs::create_dir_all(&folder).expect("the folder to write in");
    let keep = |stem: &str, made: anyhow::Result<Vec<u8>>, before: usize, from: Instant| match made {
        Ok(bytes) => {
            let (bytes, how) = if pack { packed(bytes) } else { (bytes, wisp_core::pdfpages::Packed::Same) };
            let path = write_beside(&folder, stem, &bytes).expect("written");
            println!("{:>6.1}s {:>8.2} → {:>8.2} MB {how:?} {}", from.elapsed().as_secs_f32(), before as f64 / 1e6, bytes.len() as f64 / 1e6, path.display());
        }
        Err(err) => println!("FAILED {stem}: {err:#}"),
    };
    let mut whole = vec![];
    for file in files {
        let (path, from) = (PathBuf::from(file), Instant::now());
        let stem = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
        let Ok(data) = std::fs::read(&path) else { println!("cannot read {file}"); continue };
        match Sources::read(vec![data.clone()]) {
            Ok(source) => {
                let count = source.sizes(0).len();
                let picks: Vec<Pick> = (0..count).filter(|page| *page != 1).map(|page| Pick { source: 0, page, turn: u8::from(page == 0) }).collect();
                keep(&stem, source.assemble(&picks), data.len(), from);
                whole.push(data);
            }
            Err(err) => println!("REFUSED {stem}: {err:#}"),
        }
    }
    let (from, before) = (Instant::now(), whole.iter().map(Vec::len).sum());
    let Ok(sources) = Sources::read(whole) else { return };
    let picks: Vec<Pick> = (0..).map_while(|source| Some((source, sources.sizes(source).len())).filter(|(_, count)| *count > 0)).flat_map(|(source, count)| (0..count.min(2)).map(move |page| Pick { source, page, turn: 0 })).collect();
    keep("joined", sources.assemble(&picks), before, from);
}
