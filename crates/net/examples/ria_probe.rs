//! What 图片分析 makes of a paper's figures, without a window: `cargo run --release -p wisp_net --example
//! ria_probe -- FILE.pdf [PICTURE.png …] --out DIR [--find] [--panels] [--signs]`. The files are read for their figures, each figure
//! proposes its panels, and the panels are compared as the window does it (`--find` stops before comparing).
//! It prints every figure with its panels (the box, whether it is compared, and the numbers that was decided
//! by; with `--signs` those of `drawn` too), every lead, and what it cost in time; into DIR go each figure's picture,
//! `sheet-N.png` with the panels framed on it (green: compared, orange: a unit of the one around it, blue: left out as a plot, grey: too small or empty), a picture for each lead,
//! `ria.json`, the record a library would keep, and with `--panels` every compared panel as `panel-<id>.png`.

use image::{Rgb, RgbImage};
use std::path::PathBuf;
use std::time::Instant;
use wisp_core::audit::pictures::{self, Picturing, Progress, Source};
use wisp_net::pictured;

fn frame(picture: &mut RgbImage, [x0, y0, x1, y1]: [usize; 4], colour: Rgb<u8>) {
    let (w, h) = (picture.width() as usize, picture.height() as usize);
    for t in 0..4 {
        for x in x0..x1.min(w) { for y in [y0 + t, y1.saturating_sub(1 + t)] { if y < h { picture.put_pixel(x as u32, y as u32, colour) } } }
        for y in y0..y1.min(h) { for x in [x0 + t, x1.saturating_sub(1 + t)] { if x < w { picture.put_pixel(x as u32, y as u32, colour) } } }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mut files, mut out, mut only_find) = (vec![], PathBuf::from("ria-out"), false);
    let mut at = 0;
    while at < args.len() {
        match args[at].as_str() {
            "--out" => {
                at += 1;
                out = PathBuf::from(args.get(at).cloned().unwrap_or_default());
            }
            "--find" => only_find = true,
            "--panels" | "--signs" => {}
            file => files.push(PathBuf::from(file)),
        }
        at += 1;
    }
    if files.is_empty() { return eprintln!("ria_probe FILE.pdf [PICTURE.png …] --out DIR [--find]") }
    let named: Vec<(PathBuf, Source)> = files.iter().map(|path| (path.clone(), Source { name: path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default(), from: path.display().to_string(), ..Default::default() })).collect();
    let started = Instant::now();
    let (sources, figures) = match pictured::find(&named, &out, "", &mut |at, of, name| eprintln!("读 {name}（{} / {of}）", at + 1)) {
        Ok(found) => found,
        Err(error) => return eprintln!("!!! {error}"),
    };
    for source in &sources { println!("{}：{} 页{}", source.name, source.pages, if source.error.is_empty() { String::new() } else { format!("，{}", source.error) }) }
    let mut run = Picturing::new(&sources[0].name.clone(), sources.clone());
    run.found(sources, figures);
    println!("找图 {:.1} 秒：{} 张图，{} 个子图，{} 个参与比对\n", started.elapsed().as_secs_f32(), run.figures.len(), run.counts().0, run.counts().1);
    for (n, figure) in run.figures.iter().enumerate() {
        println!("图 {}  {}  {}×{}  {}", n + 1, run.figure_name(figure.id), figure.w, figure.h, figure.picture);
        let Ok(mut picture) = pictured::open(&out.join(&figure.picture)) else { continue };
        let tones = pictured::tones(&picture);
        for panel in run.panels_of(figure.id) {
            let (flat, coloured) = pictures::plot_numbers(&tones.cut(panel.rect));
            println!("    {}{:>3} {:?} {}  平整浅底 {flat:.2}  彩色 {coloured:.2}  {}", if panel.of > 0 { "  └ " } else { "" }, panel.id, panel.rect, if panel.left { "☐" } else { "☑" }, panel.why);
            if args.iter().any(|arg| arg == "--signs") { println!("        {:.2?}", wisp_core::audit::drawn::Signs::of(&tones.cut(panel.rect))) }
            frame(&mut picture, panel.rect, if !panel.left { if panel.of > 0 { Rgb([240, 120, 0]) } else { Rgb([20, 170, 60]) } } else if panel.why == pictures::PLOT { Rgb([40, 90, 230]) } else { Rgb([150, 150, 150]) });
        }
        let by = (1400.0 / picture.width().max(picture.height()) as f32).min(1.0);
        let small = image::imageops::resize(&picture, (picture.width() as f32 * by) as u32, (picture.height() as f32 * by) as u32, image::imageops::FilterType::Triangle);
        let _ = small.save(out.join(format!("sheet-{}.png", n + 1)));
    }
    // Each compared panel as a file of its own, for another program to compare the same pixels.
    if args.iter().any(|arg| arg == "--panels") {
        for figure in &run.figures {
            let Ok(picture) = pictured::open(&out.join(&figure.picture)) else { continue };
            for panel in run.panels_of(figure.id).filter(|panel| !panel.left) {
                let [x0, y0, x1, y1] = panel.rect.map(|v| v as u32);
                let _ = image::imageops::crop_imm(&picture, x0, y0, x1 - x0, y1 - y0).to_image().save(out.join(format!("panel-{:04}.png", panel.id)));
            }
        }
    }
    if only_find { return }
    let started = Instant::now();
    let mut last = Instant::now();
    // What an earlier run compared is measured again.
    let _ = std::fs::remove_file(out.join("compared.json"));
    let came = pictured::compare(&run, &out, "probe", false, &|| false, &mut |progress, finds| {
        if last.elapsed().as_secs() >= 5 {
            last = Instant::now();
            match progress {
                Progress::Ready(done, of) => eprintln!("找特征点 {done} / {of}"),
                Progress::Paged(done, of) => eprintln!("同一页 {done} / {of}，找到 {}", finds.leads().len()),
                Progress::Compared(done, of) => eprintln!("比对 {done} / {of}，找到 {}；{:.1} 秒，做了 {:.0}%", finds.leads().len(), started.elapsed().as_secs_f32(), finds.worked() * 100.0),
                Progress::Traced(done, of) => eprintln!("单图痕迹 {done} / {of}"),
            }
        }
    });
    if let Ok(came) = came { run.finish(came) }
    println!("\n比对 {:.1} 秒", started.elapsed().as_secs_f32());
    for check in &run.checks { println!("  · {check}") }
    for lead in &run.leads { println!("{}  {}", run.lead_in_words(lead), lead.evidence) }
    if let Ok(body) = serde_json::to_string_pretty(&run) { let _ = std::fs::write(out.join("ria.json"), body); }
}
