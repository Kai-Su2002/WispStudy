//! Fill a data folder with two sample libraries, for trying the app out:
//!
//!     cargo run -p wisp_core --example seed -- <data folder> [--screening] [a.pdf] [more.pdf …] [--supplement s1.pdf …]
//!
//! The first PDF is attached to the first paper of the first library; any
//! further ones become papers of the second library, each with its PDF as
//! full text, so 写作 has sentences to show. PDFs after `--supplement` are
//! the first paper's attachments S1, S2, … The first paper of the second
//! library gets three figures, methods (one linked to the first of them) and introductions.
//! Both libraries get conversations (with the library and with a paper), and the home side one of its own, so
//! 历史, 最近对话 and their searches have something to show; 「位置编码」 is said once, in the middle of a long one.
//! `--screening` adds a third library halfway through its screening.

use wisp_core::annotation::{Kind, TextStyle};
use wisp_core::figure::Figure;
use wisp_core::libraries;
use wisp_core::excerpt::{self, Excerpt};
use wisp_core::model::{FieldDef, FieldKind, Paper};
use wisp_core::store::Store;

fn main() -> anyhow::Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let supplements: Vec<std::path::PathBuf> = match args.iter().position(|a| a == "--supplement") {
        Some(at) => args.split_off(at).into_iter().skip(1).map(std::path::PathBuf::from).collect(),
        None => vec![],
    };
    let screening = args.iter().any(|a| a == "--screening");
    args.retain(|a| a != "--screening");
    let mut args = args.into_iter();
    let root = std::path::PathBuf::from(args.next().expect("usage: seed <data folder> [a.pdf]"));
    let pdf = args.next().map(std::path::PathBuf::from);
    let more: Vec<std::path::PathBuf> = args.map(std::path::PathBuf::from).collect();
    std::fs::create_dir_all(&root)?;

    let llm = libraries::create(&root, "大语言模型", "Transformer 架构、预训练语言模型及其评测方法；关注注意力机制的改进与长上下文建模。", "violet")?;
    let mut store = Store::open(&llm.dir)?;
    let mut method = FieldDef { name: "方法".into(), kind: FieldKind::Tags, options: vec!["Transformer".into(), "RNN".into(), "预训练".into()], in_table: true, ..Default::default() };
    store.save_field(&mut method)?;
    let mut level = FieldDef { name: "重要程度".into(), kind: FieldKind::Select, options: vec!["必读".into(), "参考".into(), "了解".into()], in_table: true, ..Default::default() };
    store.save_field(&mut level)?;
    let papers = [
        ("Attention Is All You Need", "Vaswani, Ashish; Shazeer, Noam; Parmar, Niki; Uszkoreit, Jakob; Jones, Llion; Gomez, Aidan N.; Kaiser, Lukasz; Polosukhin, Illia", 2017, "Advances in Neural Information Processing Systems", "10.48550/arxiv.1706.03762", "The dominant sequence transduction models are based on complex recurrent or convolutional neural networks that include an encoder and a decoder. We propose a new simple network architecture, the Transformer, based solely on attention mechanisms, dispensing with recurrence and convolutions entirely.", "preprint", vec!["注意力", "架构"], "Transformer", "必读", "read"),
        ("BERT: Pre-training of Deep Bidirectional Transformers for Language Understanding", "Devlin, Jacob; Chang, Ming-Wei; Lee, Kenton; Toutanova, Kristina", 2019, "NAACL-HLT", "10.18653/v1/n19-1423", "We introduce a new language representation model called BERT, which stands for Bidirectional Encoder Representations from Transformers.", "published", vec!["预训练"], "Transformer, 预训练", "必读", "skimmed"),
        ("Long Short-Term Memory", "Hochreiter, Sepp; Schmidhuber, Jürgen", 1997, "Neural Computation", "10.1162/neco.1997.9.8.1735", "Learning to store information over extended time intervals by recurrent backpropagation takes a very long time, mostly because of insufficient, decaying error backflow.", "published", vec!["架构"], "RNN", "参考", "unread"),
        ("Language Models are Few-Shot Learners", "Brown, Tom B.; Mann, Benjamin; Ryder, Nick; Subbiah, Melanie", 2020, "Advances in Neural Information Processing Systems", "", "We show that scaling up language models greatly improves task-agnostic, few-shot performance.", "published", vec!["预训练", "评测"], "Transformer, 预训练", "", "unread"),
        ("一篇只有题目的条目：等待补全信息", "", 0, "", "", "", "", vec![], "", "", "unread"),
    ];
    let mut first = None;
    for (i, (title, authors, year, journal, doi, abstract_text, status, tags, methods, importance, reading)) in papers.into_iter().enumerate() {
        let mut paper = Paper { title: title.into(), authors: authors.into(), year: (year > 0).then_some(year), journal: journal.into(), doi: doi.into(), abstract_text: abstract_text.into(), publication_status: status.into(), tags: tags.into_iter().map(String::from).collect(), reading: reading.into(), starred: i == 0, source: "示例数据".into(), ..Default::default() };
        if !methods.is_empty() { paper.fields.insert(method.id.clone(), methods.split(", ").map(String::from).collect()); }
        if !importance.is_empty() { paper.fields.insert(level.id.clone(), vec![importance.into()]); }
        if i == 0 {
            paper.notes = "编码器和解码器都只用注意力，训练可以并行。\n位置编码用的是正弦函数。".into();
            paper.decide("included", "奠基性工作");
        }
        // Spread the added dates out so "newest first" has an order.
        paper.added_at = format!("2026-11-{:02}T08:00:00.000Z", 10 - i);
        let added = store.add_paper(paper)?;
        if i == 0 { first = Some(added.id) }
    }
    if let (Some(id), Some(pdf)) = (first.as_ref(), pdf) {
        let file = store.import_file(id, &pdf, "fulltext")?;
        let text = wisp_core::fulltext::file_pages(&pdf);
        store.save_fulltext_pages(&file.id, &text)?;
        // Reading marks, for 全库查找 to find: the first long sentence of the first page highlighted with a note,
        // a sticky note there, a text box on the last page.
        let sentence = text.ok().and_then(|pages| pages.first()?.split(". ").map(str::trim).find(|s| s.len() >= 40).map(String::from));
        if let (Some(pages), Some(sentence)) = (wisp_core::pdftext::file_marks(std::fs::read(&pdf)?), sentence) {
            let glyphs: Vec<String> = pages[0].iter().map(|m| m.text.clone()).collect();
            let Some((range, _)) = wisp_core::fulltext::find_quote(&glyphs, &[], &sentence) else { anyhow::bail!("the first sentence is not among the page's glyphs") };
            let stretch = &pages[0][range];
            let highlight = store.add_pdf_annotation(id, &file.id, 1, Kind::Highlight, &wisp_core::pdftext::marks_text(stretch), &wisp_core::pdftext::mark_boxes(stretch))?;
            store.update_pdf_annotation_note(&file.id, &highlight.id, "回头核对这一句和方法部分是否一致")?;
            store.add_pdf_shape(id, &file.id, 1, Kind::Note, [72., 90., 72., 90.], "这一页的数据要和图 2 对照")?;
            store.add_pdf_text(id, &file.id, pages.len(), [72., 72., 300., 110.], "比较两种激素的作用", &TextStyle::default())?;
        }
    }
    if let Some(id) = &first {
        for path in &supplements { store.import_file(id, path, "supplement")?; }
    }

    seed_conversation(&mut store, "", &[
        ("Transformer 为什么能取代 RNN？", "主要有三点。\n\n1. **并行**：自注意力一次看到整个序列，训练不必一步步展开。\n2. **长程依赖**：任意两个位置之间只隔一层注意力。\n3. **可扩展**：层数和宽度加上去，效果跟着涨。"),
        ("自注意力的计算量怎么算？", "序列长为 n、维度为 d 时，每层是 O(n²·d)。句子不长时比循环层便宜，长文档就成了瓶颈，后来的稀疏注意力、线性注意力都是冲着这一项去的。"),
        ("没有循环，它怎么知道词的先后？", "靠**位置编码**：把每个位置映射成一个向量，加到词向量上。原文用不同频率的正弦和余弦函数，这样相对位置可以表示成线性变换；后来的模型多改成可学习的位置向量或旋转位置编码。"),
        ("预训练语言模型是怎么接上去的？", "BERT 只用编码器，做掩码语言模型；GPT 只用解码器，做自回归。两条路线都先在大语料上预训练，再在下游任务上微调或直接提示。"),
        ("评测方法有哪些要注意的？", "三件事：基准是否已经被训练语料覆盖，指标是否对应真实任务，以及不同提示词之间的方差有多大。只报一个最好的数字是不够的。"),
        ("长上下文建模现在有哪些路线？", "大致四条。\n\n- **稀疏注意力**：只算局部窗口加少量全局位置，Longformer、BigBird 是这一类。\n- **线性注意力**：用核近似把 n² 降到 n，Performer、Linformer。\n- **检索增强**：不把全文塞进上下文，先检索再读，代价是多一个可能出错的环节。\n- **直接加长窗口**：靠更好的工程和训练把窗口做到几十万词元，效果最直接，也最贵。\n\n它们并不互斥，实际系统里常常是后两条一起用。"),
        ("这些路线各自的短处是什么？", "稀疏注意力要事先决定谁看谁，结构一旦定死，跨段的依赖就可能看不到。\n\n线性注意力在理论上漂亮，但近似误差在长序列上会累积，很多任务上不如原始注意力。\n\n检索增强的上限取决于检索：没检出来的段落，模型再强也读不到。\n\n直接加长窗口的问题是成本，以及窗口中段的内容容易被忽略。"),
        ("帮我列一个阅读顺序。", "1. 先读 *Attention Is All You Need*，把编码器、解码器和多头注意力弄清楚。\n2. 再读 BERT 和 GPT-3 两篇，看预训练的两条路线。\n3. 然后挑一篇稀疏注意力和一篇检索增强的文章对照着读。\n4. 最后回到评测：找一篇专门讨论基准污染的文章。\n\n每一步读完，可以回到这里问我这篇和前一篇的差别。"),
        ("LSTM 那篇还有必要读吗？", "有。它解释了为什么循环网络难以记住长距离的信息，以及门控是怎么缓解的；读过它，才明白 Transformer 省掉的是什么、换来的又是什么。不必逐式推导，读前三节和实验就够了。"),
    ])?;
    if let Some(id) = &first {
        seed_conversation(&mut store, id, &[("这篇文献的主要贡献是什么？", "提出了只用注意力机制的 Transformer 架构，在机器翻译上超过了当时最好的循环和卷积模型，训练时间也短得多。"), ("多头注意力有什么用？", "让模型同时从不同的表示子空间看同一句话：有的头盯着句法关系，有的头盯着指代。")])?;
    }

    let roots = libraries::create(&root, "植物根尖单细胞", "根尖分生组织的单细胞转录组研究：细胞类型图谱、发育轨迹和干细胞微环境。", "green")?;
    let mut store = Store::open(&roots.dir)?;
    for (index, path) in more.iter().enumerate() {
        let pages = wisp_core::fulltext::file_pages(path);
        // The title is the first heading of some length; a file that gives no text keeps its name.
        let stem = path.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let title = pages.as_ref().ok().and_then(|pages| wisp_core::structure::blocks(pages).into_iter().find(|b| b.heading && b.text.split_whitespace().count() >= 6 && !b.text.to_lowercase().contains("open access"))).map_or(stem.clone(), |b| b.text);
        let record = |title: String| Paper { title, year: Some(2020 + (index % 6) as i32), source: "示例数据".into(), ..Default::default() };
        // Two files with the same first heading are still two papers.
        let paper = store.add_paper(record(title)).or_else(|_| store.add_paper(record(stem)))?;
        let file = store.import_file(&paper.id, path, "fulltext")?;
        store.save_fulltext_pages(&file.id, &pages)?;
    }
    // With PDFs of its own the library needs no sample record (one of them may be this very paper).
    if more.is_empty() { store.add_paper(Paper { title: "A single-cell RNA sequencing profiles the developmental landscape of Arabidopsis root".into(), authors: "Zhang, Tian-Qi; Xu, Zhou-Geng; Shang, Guan-Dong; Wang, Jia-Wei".into(), year: Some(2019), journal: "Molecular Plant".into(), doi: "10.1016/j.molp.2019.04.004".into(), ..Default::default() })?; }
    // 方法库: two methods of its first paper, one linked to the blot it gave, and one written down by hand;
    // 导言库: two ways papers lead into their question.
    if let Some(paper) = store.list_papers()?.into_iter().next_back() {
        let mut blot = Figure { paper_id: paper.id.clone(), page: 6, label: "Fig. 3".into(), legend: "Western blot of WOX5-GFP in root tips after auxin treatment; actin as the loading control.".into(), tags: vec!["western blot".into()], ..Default::default() };
        store.add_figure(&mut blot, &blot_picture()?)?;
        // Two more of other shapes, so that 图片库 has a list to leaf through: a wide chart and a tall one.
        for (label, page, legend, tag, size) in [("Fig. 1", 3, "Number of cells in each cluster of the root atlas, ordered by developmental stage.", "柱状图", (900, 300)), ("Fig. 5", 8, "Expression of marker genes along the pseudotime of the epidermal lineage.", "柱状图", (320, 760))] {
            let mut chart = Figure { paper_id: paper.id.clone(), page, label: label.into(), legend: legend.into(), tags: vec![tag.into()], ..Default::default() };
            store.add_figure(&mut chart, &bars_picture(size)?)?;
        }
        let methods = [
            ("Western blot", 9, "Total proteins were extracted from 5-day-old root tips, separated by 10% SDS-PAGE and transferred to PVDF membranes (90 min, 100 V). Membranes were blocked in 5% milk and incubated with anti-GFP (1:2000) overnight at 4 °C.", "转膜我们改成 60 min，条带一样清楚；一抗 1:5000 也够。", vec!["蛋白", "western blot"], true),
            ("根尖原生质体分离", 4, "Root tips (0.5 cm) were digested in 1.5% cellulase R10 and 0.4% macerozyme R10 for 2 h at 22 °C with gentle shaking, filtered through a 40 μm strainer and washed twice.", "酶解超过 2 h 细胞活力下降，单细胞测序前控制在 1.5 h。", vec!["单细胞", "原生质体"], false),
        ];
        for (name, page, text, notes, tags, linked) in methods {
            let mut method = Excerpt { paper_id: paper.id.clone(), page, name: name.into(), text: text.into(), notes: notes.into(), tags: tags.into_iter().map(String::from).collect(), ..Default::default() };
            store.add_excerpt(&mut method)?;
            if linked { store.set_excerpt_figures(&method.id, std::slice::from_ref(&blot.id))? }
        }
        let intros = [
            ("从组织的复杂性切入", 1, "The root is a complex organ composed of many cell types, each arising from stem cells in the meristem. How these cell types are specified, and in which order, has been inferred mostly from a handful of marker genes.", "先讲器官由很多细胞类型组成，再说以前只靠少数标记基因：空白一句话就点出来了。", vec!["空白", "单细胞"]),
            ("从技术的局限切入", 2, "Bulk RNA-seq averages over thousands of cells and hides the transitions between states. Single-cell RNA sequencing now makes it possible to follow these transitions directly, yet a developmental atlas of the Arabidopsis root at this resolution is still missing.", "用旧方法的局限引出新方法，最后落到「还没有图谱」，正好接上本文的目的。", vec!["方法局限", "空白"]),
        ];
        for (name, page, text, notes, tags) in intros {
            let mut intro = Excerpt { kind: excerpt::INTRO.into(), paper_id: paper.id.clone(), page, name: name.into(), text: text.into(), notes: notes.into(), tags: tags.into_iter().map(String::from).collect(), ..Default::default() };
            store.add_excerpt(&mut intro)?;
        }
        let mut own = Excerpt { name: "qPCR 引物验证".into(), text: "每对引物做 5 个梯度的标准曲线，扩增效率在 90%–110% 之间才用。".into(), tags: vec!["qPCR".into()], ..Default::default() };
        store.add_excerpt(&mut own)?;
    }
    seed_conversation(&mut store, "", &[("根尖里一共分出了多少种细胞类型？", "按已发表的几套图谱，大致是表皮（根毛和非根毛细胞）、皮层、内皮层、中柱鞘、木质部、韧皮部、根冠和静止中心这几类，每类下面还能按发育阶段再分。"), ("静止中心的细胞怎么认出来？", "数量很少，要靠 *WOX5* 这样的标记基因；有的数据集里它们和周围的干细胞聚在一起，需要单独再聚一次类。")])?;
    // One of the home side's own: a conversation not yet made a library.
    let own = libraries::create_draft(&root, "帮我调研根毛发育的调控网络")?;
    seed_conversation(&mut Store::open(&own.dir)?, "", &[("帮我调研根毛发育的调控网络", "可以从三条线入手：决定细胞命运的 WER–GL2 通路，启动根毛的 RHD6 及其下游的 RSL4，以及生长素和乙烯对它们的调节。需要的话，我去检索近五年的综述。")])?;
    if screening { seed_screening(&root)? }
    println!("seeded {}", root.display());
    Ok(())
}

/// A conversation as the window keeps one: what was asked and answered, with the library (`about` empty) or a paper.
fn seed_conversation(store: &mut Store, about: &str, said: &[(&str, &str)]) -> anyhow::Result<()> {
    use wisp_core::ai::{Said, Transcript};
    let items = said.iter().flat_map(|(question, answer)| [Said::User { text: question.to_string(), images: vec![], files: vec![], prompt: String::new() }, Said::Answer { text: answer.to_string() }]).collect();
    let mut conversation = wisp_core::store::Conversation { paper_id: about.into(), transcript: Transcript { items, ..Default::default() }, ..Default::default() };
    store.save_conversation(&mut conversation)?;
    Ok(())
}

/// A third library halfway through its screening (`--screening`), for 筛选's 归纳 and a search set beside the
/// decisions: a saved search whose run brought seventy records into the inbox, of which ten were taken in (one
/// group's single-cell work on the root), sixteen judged irrelevant (reviews and work on other organs), four left
/// as 不确定, and forty still wait, some of each sort among them.
fn seed_screening(root: &std::path::Path) -> anyhow::Result<()> {
    let info = libraries::create(root, "根的单细胞图谱", "拟南芥等植物根的单细胞转录组研究。", "green")?;
    let mut store = Store::open(&info.dir)?;
    let mut search = wisp_core::store::SavedSearch { kind: "pubmed".into(), name: "根 单细胞（宽）".into(), query: "root AND (\"single cell\" OR atlas OR development)".into(), max_results: 2000, enabled: true, ..Default::default() };
    store.save_search(&mut search)?;
    let groups = ["Benfey PN; Shahan R; Hsu CW", "Benfey PN; Shahan R; Nolan TM", "Ohler U; Benfey PN; Shahan R", "Wang JW; Zhang TQ; Xu ZG"];
    let others = ["Smith J; Müller K", "Tanaka H; Sato Y", "García M; López A", "Brown T; Jones L", "Li N; Chen Y", "Kumar S; Patel R"];
    let subjects = ["the Arabidopsis root", "lateral root primordia", "the root stem cell niche", "root hair cells", "the maize root tip", "rice root meristems", "the root endodermis", "phloem development in the root"];
    let mut records = vec![];
    for n in 0..70usize {
        // Of every seven: three single-cell studies of the root, two reviews, two of other organs or methods.
        let (title, authors, journal, text) = match n % 7 {
            0 | 3 | 5 => (
                format!("A single-cell RNA-seq atlas of {}, sample {}", subjects[n % subjects.len()], n + 1),
                groups[n % groups.len()].to_string(),
                if n % 2 == 0 { "Developmental Cell" } else { "The Plant Cell" },
                format!("We profiled {} cells from {} by single-cell RNA sequencing and reconstructed developmental trajectories of each cell type. scRNA-seq resolves cell identities along the root.", 5000 + n * 137, subjects[n % subjects.len()]),
            ),
            1 | 4 => (
                format!("Root development and hormone signalling: a review, part {}", n + 1),
                others[n % others.len()].to_string(),
                "Trends in Plant Science",
                "This review summarises recent advances in auxin and cytokinin signalling during root development and outlines open questions for the field.".to_string(),
            ),
            _ => (
                format!("Bulk transcriptome analysis of {} under drought, line {}", ["leaf", "stem", "flower", "seed"][n % 4], n + 1),
                others[(n + 3) % others.len()].to_string(),
                "Plant Physiology",
                "RNA-seq of whole organs under drought stress identified differentially expressed genes and enriched pathways.".to_string(),
            ),
        };
        records.push(Paper { title, authors, journal: journal.into(), year: Some(2016 + (n % 9) as i32), pmid: format!("{}", 30_000_000 + n), abstract_text: text, ..Default::default() });
    }
    let found = wisp_core::sources::Found { total: Some(70), papers: records, ..Default::default() };
    let (_, result) = store.import_batch(&search.id, "PubMed：root AND (\"single cell\" OR atlas OR development)", found, 2000, true)?;
    // The first thirty were looked at: what they are decided the way a person going by the titles would.
    for (n, paper) in result.added.iter().take(30).enumerate() {
        let mut paper = store.get_paper(&paper.id)?;
        match n % 7 {
            0 | 3 | 5 if n == 21 || n == 28 => paper.decide("uncertain", "只有摘要，看不出取样的组织"),
            0 | 3 | 5 => paper.decide("included", ""),
            1 if n == 8 || n == 15 => paper.decide("uncertain", "综述，但可能有用"),
            1 | 4 => paper.decide("irrelevant", "综述"),
            _ => paper.decide("irrelevant", "不是根，也不是单细胞"),
        }
        store.save_paper(&mut paper)?;
    }
    Ok(())
}

/// A picture like a western blot: six lanes, a band that grows lane by lane over a loading control.
fn blot_picture() -> anyhow::Result<Vec<u8>> {
    let picture = image::RgbImage::from_fn(480, 240, |x, y| {
        let lane = ((x as f32 - 40.) / 80.).round().clamp(0., 5.);
        let (dx, strength) = ((x as f32 - (40. + lane * 80.)) / 30., 0.25 + lane * 0.14);
        let band = |at: f32, depth: f32| depth * (-(dx.powi(4)) - ((y as f32 - at) / 9.).powi(2)).exp();
        let ink = (band(80., strength) + band(170., 0.7)).min(1.);
        let grey = (245. - ink * 215.) as u8;
        image::Rgb([grey, grey, grey])
    });
    let mut bytes = vec![];
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 90).encode_image(&picture)?;
    Ok(bytes)
}

/// A picture like a chart of bars of a width and a height: bars that rise from a base line, one after another.
fn bars_picture((width, height): (u32, u32)) -> anyhow::Result<Vec<u8>> {
    let picture = image::RgbImage::from_fn(width, height, |x, y| {
        let (bar, within) = ((x.saturating_sub(30)) / 40, (x.saturating_sub(30)) % 40);
        let top = height as f32 * (0.75 - 0.6 * ((bar as f32 * 0.9).sin() * 0.5 + 0.5));
        let base = height - 30;
        if x < 30 || y > base || within > 26 || (y as f32) < top { image::Rgb([250, 250, 248]) } else { image::Rgb([70, 110 + (bar % 3) as u8 * 30, 160]) }
    });
    let mut bytes = vec![];
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 90).encode_image(&picture)?;
    Ok(bytes)
}
