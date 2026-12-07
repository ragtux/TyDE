//! `cargo run --release -p tyde-engine --example timings [root] [main] [file-to-edit]`: what the
//! engine costs on a project, the demo handbook by default. Prints cold and warm compile times
//! for both views, how many pages an edit changes, and render times for pages and bands.

use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tyde_engine::{Config, Engine, Snapshot, View, Views};

fn ms(d: Duration) -> String {
    format!("{:.1} ms", d.as_secs_f64() * 1e3)
}

fn median(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[v.len() / 2]
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = PathBuf::from(args.first().map_or("docs/tyde-demo", String::as_str))
        .canonicalize()
        .expect("the project root exists");
    let main = PathBuf::from(args.get(1).map_or("main.typ", String::as_str));
    let edit = root.join(args.get(2).map_or("chapters/02-line.typ", String::as_str));

    let start = Instant::now();
    let fonts = tyde_engine::Fonts::discover(true);
    println!("font discovery (system fonts): {}", ms(start.elapsed()));

    let mut config = Config::new(&root, &main);
    config.fonts = Some(fonts);
    config.views = Views::PAGE;
    config.focus = Some(edit.clone());
    let (tx, woken) = mpsc::channel();
    let engine = Engine::spawn(config, move || {
        let _ = tx.send(());
    })
    .unwrap();
    let wait = |view: View, revision: u64| -> Arc<Snapshot> {
        loop {
            if let Some(s) = engine.snapshot(view).filter(|s| s.revision == revision) {
                return s;
            }
            woken.recv().unwrap();
        }
    };

    let cold = wait(View::Page, 0);
    let document = cold.document.clone().expect("the project compiles");
    println!(
        "page: cold compile {} ({} pages)",
        ms(cold.duration),
        document.pages().len()
    );

    // Flow cold, after Page has warmed the shared sources.
    engine.set_views(Views::BOTH);
    let flow_cold = wait(View::Flow, 0);
    println!(
        "flow: first compile {} incl. block map (Page compiled before it)",
        ms(flow_cold.duration)
    );

    // Warm recompiles: one more character each time, both views.
    let original = std::fs::read_to_string(&edit).unwrap();
    // The end of the file's first paragraph, a third of the way into the handbook.
    let source = document
        .world()
        .source_at(&edit)
        .expect("the edited file is compiled");
    let at = tyde_flow::cut(&source)
        .into_iter()
        .find(|b| b.kind == tyde_flow::BlockKind::Paragraph)
        .map_or(original.len(), |b| b.range.end);
    let (mut page_warm, mut flow_warm, mut changed) = (Vec::new(), Vec::new(), Vec::new());
    let mut previous = document.clone();
    for revision in 1..=9u64 {
        let mut text = original.clone();
        text.insert_str(at, &"x".repeat(revision as usize));
        engine.set_text(&edit, text, revision);
        let page = wait(View::Page, revision);
        let flow = wait(View::Flow, revision);
        assert!(
            page.is_current() && flow.is_current(),
            "{:?}",
            page.diagnostics
        );
        page_warm.push(page.duration);
        flow_warm.push(flow.duration);
        let doc = page.document.clone().unwrap();
        let differ = doc
            .pages()
            .iter()
            .zip(previous.pages())
            .filter(|(a, b)| a.hash != b.hash)
            .count();
        changed.push(differ);
        previous = doc;
    }
    println!(
        "page: warm recompile after a one-character edit {} (median of 9), pages changed per edit {:?}",
        ms(median(page_warm)),
        changed
    );
    println!(
        "flow: warm recompile incl. block map {} (median of 9)",
        ms(median(flow_warm))
    );

    // Page only, so that a warm compile is not after the other view's.
    engine.set_views(Views::PAGE);
    let mut alone = Vec::new();
    for revision in 10..=18u64 {
        let mut text = original.clone();
        text.insert_str(at, &"y".repeat(revision as usize));
        engine.set_text(&edit, text, revision);
        let page = wait(View::Page, revision);
        assert!(page.is_current(), "{:?}", page.diagnostics);
        alone.push(page.duration);
    }
    println!(
        "page: warm recompile, Page view only {} (median of 9)",
        ms(median(alone))
    );

    let mut renders = Vec::new();
    for page in 0..previous.pages().len().min(9) {
        let start = Instant::now();
        let bitmap = previous.render_page(page, 2.0).unwrap();
        renders.push(start.elapsed());
        assert!(bitmap.width() > 0);
    }
    println!(
        "page: rasterise one A4 page at scale 2 (1191x1684): median {} over {} pages, max {}",
        ms(median(renders.clone())),
        renders.len(),
        ms(*renders.iter().max().unwrap())
    );

    let flow = wait(View::Flow, 9).document.clone().unwrap();
    if let Some(map) = flow.flow() {
        let page = flow.flow_pages()[0];
        let bands = map.bands(page);
        let start = Instant::now();
        for band in &bands {
            flow.render_band(page, band.y0, band.y1, 2.0).unwrap();
        }
        let all = start.elapsed();
        let start = Instant::now();
        let whole = flow.render_page(page, 2.0).unwrap();
        println!(
            "flow: {} bands of a {:.0} pt page at scale 2: {} in all, {} each; the whole page at once {} ({}x{})",
            bands.len(),
            flow.pages()[page].height,
            ms(all),
            ms(all / bands.len().max(1) as u32),
            ms(start.elapsed()),
            whole.width(),
            whole.height()
        );
        let start = Instant::now();
        flow.render_band(page, 1000.0, 1500.0, 2.0).unwrap();
        println!(
            "flow: one 500 pt band (a screenful) at scale 2: {}",
            ms(start.elapsed())
        );
    }

    // Band reuse in Flow: render every band of the edited file's page, type one character in
    // its first paragraph, and count the bands of the new document already in the cache.
    engine.set_views(Views::FLOW);
    let flow = wait(View::Flow, 18).document.clone().unwrap();
    let page = flow.flow_pages()[0];
    let bands = flow.flow().unwrap().bands(page);
    for band in &bands {
        while engine
            .band_image(&flow, page, band.y0, band.y1, 2.0)
            .is_none()
        {
            woken.recv().unwrap();
        }
    }
    let mut text = original.clone();
    text.insert_str(at, " and more");
    engine.set_text(&edit, text, 19);
    let edited = wait(View::Flow, 19).document.clone().unwrap();
    // Bands of a new document are cut and hashed on the render threads: wait for each, and
    // count those that came back as a bitmap rendered before the edit.
    let mut before = std::collections::HashSet::new();
    for band in &bands {
        if let Some(b) = engine.band_image(&flow, page, band.y0, band.y1, 2.0) {
            before.insert(b.id());
        }
    }
    let new_bands = edited.flow().unwrap().bands(page);
    let mut hits = 0;
    for band in &new_bands {
        let bitmap = loop {
            if let Some(b) = engine.band_image(&edited, page, band.y0, band.y1, 2.0) {
                break b;
            }
            woken.recv().unwrap();
        };
        hits += usize::from(before.contains(&bitmap.id()));
    }
    println!(
        "flow: after an edit in the first paragraph, {hits} of {} bands came from the cache",
        new_bands.len()
    );
}
