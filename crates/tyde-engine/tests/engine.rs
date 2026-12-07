//! The engine against small projects written to a scratch directory and against the demo
//! handbook. Nothing here depends on timing: every wait is for a condition (a snapshot of a given
//! revision, an exact bitmap), signalled through the wake callback, with a generous deadline that
//! only a hung engine reaches.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use tyde_engine::{
    Bitmap, Config, Document, Engine, Fonts, Level, PagePoint, Snapshot, View, Views,
};

const DEADLINE: Duration = Duration::from_secs(120);

fn fonts() -> Arc<Fonts> {
    static FONTS: OnceLock<Arc<Fonts>> = OnceLock::new();
    // Embedded fonts only, so that layout is the same everywhere.
    FONTS.get_or_init(|| Fonts::discover(false)).clone()
}

/// A fresh project directory holding the given files.
fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("tyde-engine-{name}"));
    let _ = fs::remove_dir_all(&dir);
    for (path, text) in files {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    dir.canonicalize().unwrap()
}

fn demo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/tyde-demo")
        .canonicalize()
        .unwrap()
}

struct Probe {
    engine: Engine,
    woken: Receiver<()>,
}

fn start(root: &Path, main: &str, views: Views, focus: Option<&str>) -> Probe {
    let mut config = Config::new(root, main);
    config.views = views;
    config.focus = focus.map(PathBuf::from);
    config.fonts = Some(fonts());
    config.system_fonts = false;
    let (tx, woken) = mpsc::channel();
    let engine = Engine::spawn(config, move || {
        let _ = tx.send(());
    })
    .unwrap();
    Probe { engine, woken }
}

impl Probe {
    /// Waits until `check` returns something, re-checking whenever the engine wakes.
    fn until<T>(&self, mut check: impl FnMut() -> Option<T>) -> T {
        let deadline = Instant::now() + DEADLINE;
        loop {
            if let Some(found) = check() {
                return found;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "the engine did not deliver in time");
            // Woken by every snapshot and bitmap; polled too, for conditions nothing announces
            // (the engine falling idle).
            let _ = self.woken.recv_timeout(left.min(Duration::from_millis(20)));
        }
    }

    /// The snapshot of `view` compiled from `revision`.
    fn snapshot(&self, view: View, revision: u64) -> Arc<Snapshot> {
        self.until(|| {
            self.engine
                .snapshot(view)
                .filter(|s| s.revision == revision)
        })
    }

    fn page(&self, document: &Arc<Document>, page: usize, scale: f32) -> Arc<Bitmap> {
        self.until(|| {
            self.engine
                .page_image(document, page, scale)
                .filter(|r| r.exact)
                .map(|r| r.bitmap)
        })
    }

    fn band(&self, document: &Arc<Document>, page: usize, y0: f64, y1: f64) -> Arc<Bitmap> {
        self.until(|| self.engine.band_image(document, page, y0, y1, 2.0))
    }
}

const MAIN: &str =
    "#set page(width: 300pt, height: 200pt)\n\nFirst page.\n\n#pagebreak()\n\nSecond page.\n";

#[test]
fn an_edit_gives_a_new_snapshot_with_its_revision() {
    let dir = project("edit", &[("main.typ", MAIN)]);
    let main = dir.join("main.typ");
    let probe = start(&dir, "main.typ", Views::PAGE, None);

    let first = probe.snapshot(View::Page, 0);
    assert!(first.is_current());
    assert!(first.diagnostics.is_empty(), "{:?}", first.diagnostics);
    let document = first.document.clone().unwrap();
    assert_eq!(document.pages().len(), 2);
    assert_eq!(document.pages()[0].width, 300.0);
    assert_eq!(document.view(), View::Page);

    probe
        .engine
        .set_text(&main, MAIN.replace("#pagebreak()", ""), 7);
    let edited = probe.snapshot(View::Page, 7);
    assert!(edited.is_current());
    let document = edited.document.clone().unwrap();
    assert_eq!(document.revision(), 7);
    assert_eq!(document.pages().len(), 1);

    // Dropping the buffer goes back to the disk.
    probe.engine.clear_text(&main, 8);
    let reverted = probe.snapshot(View::Page, 8);
    assert_eq!(reverted.document.as_ref().unwrap().pages().len(), 2);
}

#[test]
fn a_failed_compile_keeps_the_last_good_document() {
    let dir = project("failed", &[("main.typ", MAIN)]);
    let main = dir.join("main.typ");
    let probe = start(&dir, "main.typ", Views::PAGE, None);
    probe.snapshot(View::Page, 0);

    probe.engine.set_text(&main, "Good text.", 1);
    let good = probe.snapshot(View::Page, 1);
    let good_document = good.document.clone().unwrap();

    let broken_text = "Good text. #unknown-function()";
    probe.engine.set_text(&main, broken_text, 2);
    let broken = probe.snapshot(View::Page, 2);
    assert!(broken.has_errors());
    assert!(!broken.is_current());
    let error = broken
        .diagnostics
        .iter()
        .find(|d| d.level == Level::Error)
        .unwrap();
    assert_eq!(error.file.as_deref(), Some("main.typ"));
    let range = error.range.clone().unwrap();
    assert_eq!(&broken_text[range], "unknown-function");
    // The view keeps showing what compiled last.
    let kept = broken.document.as_ref().unwrap();
    assert!(Arc::ptr_eq(kept, &good_document));
    assert_eq!(kept.revision(), 1);

    probe.engine.set_text(&main, "Fixed.", 3);
    assert!(probe.snapshot(View::Page, 3).is_current());
}

#[test]
fn edits_sent_in_a_burst_end_in_the_last_text() {
    let dir = project("burst", &[("main.typ", "Start.")]);
    let main = dir.join("main.typ");
    let probe = start(&dir, "main.typ", Views::PAGE, None);
    probe.snapshot(View::Page, 0);
    let mut text = String::from("Typed:");
    for revision in 1..=50 {
        text.push_str(" x");
        probe.engine.set_text(&main, text.clone(), revision);
    }
    let last = probe.snapshot(View::Page, 50);
    assert!(last.is_current());
    let document = last.document.as_ref().unwrap();
    assert_eq!(
        document
            .world()
            .source_at(Path::new("main.typ"))
            .unwrap()
            .text(),
        text
    );
    probe.until(|| (!probe.engine.is_busy()).then_some(()));
}

#[test]
fn pages_render_at_the_requested_scale_and_survive_unrelated_edits() {
    let dir = project("render", &[("main.typ", MAIN)]);
    let main = dir.join("main.typ");
    let probe = start(&dir, "main.typ", Views::PAGE, None);
    let document = probe.snapshot(View::Page, 0).document.clone().unwrap();

    let page = probe.page(&document, 0, 2.0);
    assert_eq!((page.width(), page.height()), (600, 400));
    assert_eq!(page.bgra().len(), 600 * 400 * 4);
    assert!(!page.is_uniform(), "the page has text on it");
    // White paper, opaque.
    assert_eq!(page.pixel(0, 0), [255, 255, 255, 255]);
    let half = probe.page(&document, 0, 1.5);
    assert_eq!((half.width(), half.height()), (450, 300));

    // Asking again is a cache hit.
    let again = probe.engine.page_image(&document, 0, 2.0).unwrap();
    assert!(again.exact);
    assert_eq!(again.bitmap.id(), page.id());

    // An edit on the second page leaves the first page's hash, and so its bitmap, alone.
    probe.engine.set_text(
        &main,
        MAIN.replace("Second page.", "Second page, edited."),
        1,
    );
    let edited = probe.snapshot(View::Page, 1).document.clone().unwrap();
    assert_eq!(edited.pages()[0].hash, document.pages()[0].hash);
    assert_ne!(edited.pages()[1].hash, document.pages()[1].hash);
    let reused = probe.engine.page_image(&edited, 0, 2.0).unwrap();
    assert!(reused.exact);
    assert_eq!(reused.bitmap.id(), page.id());

    // The second page was never rendered for the old document: no stand-in, then the real one.
    let second = probe.page(&edited, 1, 2.0);
    assert!(!second.is_uniform());

    // Out of range.
    assert!(probe.engine.page_image(&edited, 9, 2.0).is_none());
}

#[test]
fn a_changed_page_shows_its_old_bitmap_until_the_new_one_is_ready() {
    let dir = project("stand-in", &[("main.typ", MAIN)]);
    let main = dir.join("main.typ");
    let probe = start(&dir, "main.typ", Views::PAGE, None);
    let document = probe.snapshot(View::Page, 0).document.clone().unwrap();
    let old = probe.page(&document, 0, 2.0);

    probe
        .engine
        .set_text(&main, MAIN.replace("First page.", "First page, edited."), 1);
    let edited = probe.snapshot(View::Page, 1).document.clone().unwrap();
    let first = probe.engine.page_image(&edited, 0, 2.0).unwrap();
    // Either the stand-in or, if a render thread was quick, the new page; never nothing.
    if !first.exact {
        assert_eq!(first.bitmap.id(), old.id());
    }
    let new = probe.page(&edited, 0, 2.0);
    assert_ne!(new.id(), old.id());
}

const FLOW: &str = "#set page(width: 300pt, height: 200pt)\n\n= Flow\n\nFirst paragraph of the flow.\n\nSecond paragraph of the flow.\n\nThird paragraph of the flow.\n\nLast paragraph of the flow.\n";

/// The flow region of the block whose source starts with `prefix`.
fn region(document: &Document, prefix: &str) -> (usize, f64, f64) {
    let map = document.flow().expect("a flow map");
    let source = document
        .world()
        .source_at(document.focus().unwrap())
        .unwrap();
    let block = map
        .blocks
        .iter()
        .find(|b| source.text()[b.range()].starts_with(prefix))
        .unwrap();
    let r = block.regions.first().unwrap();
    (r.page, r.rect.y0, r.rect.y1)
}

#[test]
fn flow_bands_render_at_their_size_and_match_the_page() {
    let dir = project("bands", &[("main.typ", FLOW)]);
    let probe = start(&dir, "main.typ", Views::FLOW, None);
    let snapshot = probe.snapshot(View::Flow, 0);
    assert!(probe.engine.snapshot(View::Page).is_none(), "not wanted");
    let document = snapshot.document.clone().unwrap();
    assert_eq!(document.view(), View::Flow);
    let map = document.flow().unwrap();
    assert!(map.report().tiles, "{:#?}", map.report());
    assert_eq!(document.pages().len(), 1);
    let height = document.pages()[0].height;
    assert!(height < 200.0, "one endless page, as tall as its content");

    let band = probe.band(&document, 0, 20.0, 70.0);
    assert_eq!((band.width(), band.height()), (600, 100));
    assert!(!band.is_uniform());

    // The band's pixels are the page's, rows 40..140 at scale 2, up to antialiasing.
    let page = document.render_page(0, 2.0).unwrap();
    let (mut differing, mut most) = (0, 0);
    for y in 0..band.height() {
        for x in 0..band.width() {
            let (a, b) = (band.pixel(x, y), page.pixel(x, y + 40));
            let diff = (0..4).map(|i| a[i].abs_diff(b[i])).max().unwrap();
            most = most.max(diff);
            if diff > 0 {
                differing += 1;
            }
        }
    }
    assert!(most <= 2, "{differing} pixels differ, by up to {most}");

    // Clamped to the page; nothing left is nothing.
    let tail = document
        .render_band(0, height - 10.0, height + 500.0, 1.0)
        .unwrap();
    assert_eq!(tail.height(), 10);
    assert!(document
        .render_band(0, height + 1.0, height + 9.0, 1.0)
        .is_none());
}

/// Tall glyphs (stretched delimiters, big operators, a large sized glyph) reach far above and
/// below their baseline: a band cut anywhere through them must still draw their part of it.
#[test]
fn bands_cut_through_tall_glyphs_match_the_page() {
    const TALL: &str = "#set page(width: 300pt, height: 400pt)\n\nSome text above.\n\n$ lr(( mat(1; 2; 3; 4; 5; 6) )) integral_0^1 sum_(k=0)^n x^k dif x $\n\n#text(size: 60pt)[Ågy]\n\nSome text below.\n";
    let dir = project("tall", &[("main.typ", TALL)]);
    let probe = start(&dir, "main.typ", Views::FLOW, None);
    let document = probe.snapshot(View::Flow, 0).document.clone().unwrap();
    let height = document.pages()[0].height;
    let page = document.render_page(0, 2.0).unwrap();
    let mut worst = (0, 0.0);
    let mut y0 = 2.0;
    while y0 + 6.0 < height {
        let band = document.render_band(0, y0, y0 + 6.0, 2.0).unwrap();
        let top = (y0 * 2.0).round() as u32;
        let mut most = 0;
        for y in 0..band.height().min(page.height().saturating_sub(top)) {
            for x in 0..band.width() {
                let (a, b) = (band.pixel(x, y), page.pixel(x, y + top));
                most = most.max((0..4).map(|i| a[i].abs_diff(b[i])).max().unwrap());
            }
        }
        if most > worst.0 {
            worst = (most, y0);
        }
        y0 += 3.0;
    }
    // A large outline drawn from another origin antialiases a few levels differently; a
    // glyph left out of a band is missing ink, a difference of 200 and more.
    assert!(
        worst.0 <= 100,
        "a band at {} pt differs by {}",
        worst.1,
        worst.0
    );
}

#[test]
fn a_band_that_only_moved_is_not_rendered_again() {
    let dir = project("moved", &[("main.typ", FLOW)]);
    let main = dir.join("main.typ");
    let probe = start(&dir, "main.typ", Views::FLOW, None);
    let document = probe.snapshot(View::Flow, 0).document.clone().unwrap();
    let (page, y0, y1) = region(&document, "Last paragraph");
    let before = probe.band(&document, page, y0 - 2.0, y1 + 2.0);

    // A new paragraph near the top pushes the last one down.
    probe.engine.set_text(
        &main,
        FLOW.replace("= Flow\n", "= Flow\n\nA paragraph that was not there.\n"),
        1,
    );
    let edited = probe.snapshot(View::Flow, 1).document.clone().unwrap();
    let (page, moved_y0, moved_y1) = region(&edited, "Last paragraph");
    assert!(moved_y0 > y0 + 5.0, "{moved_y0} vs {y0}");
    // The band of the new document is cut and hashed off the asking thread, then found in
    // the cache: the very bitmap rendered before, not a new one.
    let after = probe.band(&edited, page, moved_y0 - 2.0, moved_y1 + 2.0);
    assert_eq!(after.id(), before.id());
}

#[test]
fn flow_of_an_included_chapter() {
    let dir = project(
        "chapter",
        &[
            (
                "main.typ",
                "#set page(width: 300pt, height: 200pt)\n#outline()\n#include \"one.typ\"\n#include \"two.typ\"\n\nClosing words of the main file.\n",
            ),
            (
                "one.typ",
                "= One\n\nThe first chapter's paragraph.\n\nAnother paragraph of chapter one.\n",
            ),
            ("two.typ", "= Two\n\nThe second chapter's paragraph.\n"),
        ],
    );
    let probe = start(&dir, "main.typ", Views::FLOW, Some("two.typ"));
    let document = probe.snapshot(View::Flow, 0).document.clone().unwrap();
    assert_eq!(document.focus(), Some(dir.join("two.typ").as_path()));
    let map = document.flow().unwrap();
    let report = map.report();
    // Only chapter two's blocks; the outline entry quoting its heading, chapter one and the main
    // file's own text are set aside rather than claimed or reported missing.
    assert_eq!(map.blocks.len(), 2);
    assert!(report.tiles, "{report:#?}");
    assert_eq!(report.unowned_content, 0);
    assert!(map.foreign > 0);
    for block in &map.blocks {
        assert_eq!(block.regions.len(), 1, "{block:#?}");
    }
    let (_, heading_y0, _) = region(&document, "= Two");
    let (_, para_y0, _) = region(&document, "The second");
    assert!(heading_y0 < para_y0);
    assert_eq!(document.flow_pages(), vec![0]);

    // Switching the focus re-maps without any text change.
    probe.engine.set_focus(dir.join("one.typ"));
    let one = probe.until(|| {
        probe
            .engine
            .snapshot(View::Flow)
            .and_then(|s| s.document.clone())
            .filter(|d| d.focus() == Some(dir.join("one.typ").as_path()))
    });
    assert_eq!(one.flow().unwrap().blocks.len(), 3);
    assert!(one.flow().unwrap().report().tiles);
    // A file the document does not include has no map.
    fs::write(dir.join("loose.typ"), "Loose.").unwrap();
    probe.engine.set_focus(dir.join("loose.typ"));
    let loose = probe.until(|| {
        probe
            .engine
            .snapshot(View::Flow)
            .and_then(|s| s.document.clone())
            .filter(|d| d.focus() == Some(dir.join("loose.typ").as_path()))
    });
    assert!(loose.flow().is_none());
}

#[test]
fn clicks_and_cursors_resolve_against_the_compiled_text() {
    let dir = project(
        "jump",
        &[
            (
                "main.typ",
                "#set page(width: 300pt, height: 200pt)\n#include \"chapter.typ\"\n",
            ),
            ("chapter.typ", "Some words in the chapter.\n"),
        ],
    );
    let chapter = dir.join("chapter.typ");
    let probe = start(&dir, "main.typ", Views::PAGE, None);
    let document = probe.snapshot(View::Page, 0).document.clone().unwrap();

    let text = "Some words in the chapter.";
    let start = text.find("words").unwrap();
    let carets = document.carets(&chapter, start);
    assert_eq!(carets.len(), 1, "{carets:?}");
    let caret = carets[0];
    assert_eq!(caret.page, 0);
    assert!(caret.size > 5.0);
    // Two characters further is further right on the same baseline.
    let later = document.carets(&chapter, start + 2)[0];
    assert_eq!(later.y, caret.y);
    assert!(later.x > caret.x + 2.0, "{later:?} vs {caret:?}");
    // The end of the text is a caret position too.
    assert_eq!(document.carets(&chapter, text.len()).len(), 1);

    // Clicking into the "o" of "words" leads back to it.
    let hit = document
        .source_at(PagePoint {
            page: 0,
            x: caret.x + 0.5 * (later.x - caret.x) + 1.0,
            y: caret.y - 2.0,
        })
        .unwrap();
    assert_eq!(hit.path, chapter);
    assert_eq!(hit.offset, start + 1, "{hit:?}");
    // Nothing under the margin.
    assert!(document
        .source_at(PagePoint {
            page: 0,
            x: 2.0,
            y: 2.0
        })
        .is_none());

    // After an edit the old document still answers for its own text.
    probe
        .engine
        .set_text(&chapter, "Inserted. Some words in the chapter.\n", 1);
    probe.snapshot(View::Page, 1);
    assert_eq!(document.carets(&chapter, start), carets);
}

#[test]
fn views_compile_only_when_wanted() {
    let dir = project("views", &[("main.typ", MAIN)]);
    let main = dir.join("main.typ");
    let probe = start(&dir, "main.typ", Views::NONE, None);
    probe
        .engine
        .set_text(&main, "Typed while nothing is visible.", 1);
    probe.until(|| (!probe.engine.is_busy()).then_some(()));
    assert!(probe.engine.snapshot(View::Page).is_none());
    assert!(probe.engine.snapshot(View::Flow).is_none());

    probe.engine.set_views(Views::FLOW);
    probe.snapshot(View::Flow, 1);
    assert!(probe.engine.snapshot(View::Page).is_none());

    probe.engine.set_views(Views::BOTH);
    let page = probe.snapshot(View::Page, 1);
    assert!(page.is_current());
}

#[test]
fn pdf_export_writes_the_current_text() {
    let dir = project("pdf", &[("main.typ", MAIN)]);
    let main = dir.join("main.typ");
    // Page is not even wanted: the export compiles it anyway.
    let probe = start(&dir, "main.typ", Views::NONE, None);
    probe.engine.set_text(&main, "Exported text.", 4);
    let out = dir.join("out.pdf");
    let (tx, rx) = mpsc::channel();
    probe.engine.export_pdf(&out, move |result| {
        let _ = tx.send(result);
    });
    let exported = rx.recv_timeout(DEADLINE).unwrap().unwrap();
    assert_eq!(exported.revision, 4);
    assert_eq!(exported.path, out);
    let bytes = fs::read(&out).unwrap();
    assert!(bytes.starts_with(b"%PDF"));
    assert_eq!(bytes.len(), exported.bytes);

    // Broken text: nothing is written, the errors come back.
    probe.engine.set_text(&main, "#broken(", 5);
    let (tx, rx) = mpsc::channel();
    probe
        .engine
        .export_pdf(dir.join("broken.pdf"), move |result| {
            let _ = tx.send(result);
        });
    let error = rx.recv_timeout(DEADLINE).unwrap().unwrap_err();
    assert!(matches!(error, tyde_engine::ExportError::Compile(ref d) if !d.is_empty()));
    assert!(!dir.join("broken.pdf").exists());
}

#[test]
fn spawn_checks_its_paths() {
    let dir = project("paths", &[("main.typ", "Hi.")]);
    assert!(Engine::spawn(Config::new(&dir, "missing.typ"), || {}).is_err());
    assert!(Engine::spawn(Config::new(dir.join("nowhere"), "main.typ"), || {}).is_err());
    let outside = project("outside", &[("other.typ", "Hi.")]);
    assert!(Engine::spawn(Config::new(&dir, outside.join("other.typ")), || {}).is_err());
}

// --- The demo handbook --------------------------------------------------------------------------

#[test]
fn demo_pages_render() {
    let probe = start(&demo(), "main.typ", Views::PAGE, None);
    let snapshot = probe.snapshot(View::Page, 0);
    assert!(!snapshot.has_errors(), "{:?}", snapshot.diagnostics);
    let document = snapshot.document.clone().unwrap();
    assert!(document.pages().len() > 10);
    // A4.
    let first = document.pages()[0];
    assert!((first.width - 595.28).abs() < 0.01 && (first.height - 841.89).abs() < 0.01);
    let bitmap = probe.page(&document, 1, 2.0);
    assert_eq!((bitmap.width(), bitmap.height()), (1191, 1684));
    assert!(!bitmap.is_uniform());
}

#[test]
fn demo_flow_of_a_chapter() {
    let demo = demo();
    let chapter = demo.join("chapters/01-paper.typ");
    let probe = start(
        &demo,
        "main.typ",
        Views::FLOW,
        Some("chapters/01-paper.typ"),
    );
    let document = probe.snapshot(View::Flow, 0).document.clone().unwrap();
    let map = document.flow().unwrap();
    let report = map.report();
    assert!(report.tiles, "{report:#?}");
    assert_eq!(report.unowned_content, 0);
    // The chapter has one page of the endless document to itself, and only its blocks are on it.
    let pages = document.flow_pages();
    assert_eq!(pages.len(), 1);
    let page = pages[0];
    for block in map.blocks.iter().filter(|b| b.is_visible()) {
        assert!(block.regions.iter().all(|r| r.page == page), "{block:#?}");
    }

    // Every band of the chapter renders; a tall page is never drawn whole.
    let bands = map.bands(page);
    assert!(bands.len() > 20);
    for band in bands.iter().take(5) {
        let bitmap = probe.band(&document, page, band.y0, band.y1);
        assert_eq!(bitmap.width(), 1191);
        assert_eq!(
            bitmap.height(),
            ((band.y1 - band.y0) * 2.0).round().max(1.0) as u32
        );
    }

    // Editing the chapter moves the snapshot on, and the map follows the new text.
    let text = fs::read_to_string(&chapter).unwrap();
    let edited = text.replacen("Every page begins", "Every single page begins", 1);
    probe.engine.set_text(&chapter, edited.clone(), 1);
    let document = probe.snapshot(View::Flow, 1).document.clone().unwrap();
    let source = document.world().source_at(&chapter).unwrap();
    assert_eq!(source.text(), edited);
    assert!(document.flow().unwrap().report().tiles);
}
