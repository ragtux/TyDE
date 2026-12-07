//! `ProjectWorld` against small projects written to a scratch directory.

use std::fs;
use std::path::{Path, PathBuf};

use tyde_world::{Level, PageMode, ProjectWorld, WorldOptions};

/// A fresh project directory holding the given files.
fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("tyde-world-{name}"));
    let _ = fs::remove_dir_all(&dir);
    for (path, text) in files {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    dir
}

fn options(page_mode: PageMode) -> WorldOptions {
    // Embedded fonts only: the same result on every machine.
    WorldOptions {
        page_mode,
        system_fonts: false,
        inputs: Vec::new(),
    }
}

#[test]
fn compiles_from_disk() {
    let dir = project("disk", &[("main.typ", "= Hello\n\nWorld.")]);
    let mut world =
        ProjectWorld::new(&dir, Path::new("main.typ"), options(PageMode::Paged)).unwrap();
    let compiled = world.compile();
    assert!(
        compiled.diagnostics.is_empty(),
        "{:?}",
        compiled.diagnostics
    );
    assert_eq!(compiled.document.unwrap().pages().len(), 1);
}

#[test]
fn overrides_shadow_the_disk_and_can_be_lifted() {
    let dir = project("override", &[("main.typ", "Saved text.")]);
    let main = dir.join("main.typ");
    let mut world = ProjectWorld::new(&dir, &main, options(PageMode::Paged)).unwrap();
    assert!(world.compile().document.is_some());

    // An unsaved buffer with an error in it.
    assert!(world.set_override(&main, "Unsaved #unknown-function()"));
    let broken = world.compile();
    assert!(broken.document.is_none());
    assert!(broken.has_errors());
    let error = broken
        .diagnostics
        .iter()
        .find(|d| d.level == Level::Error)
        .unwrap();
    assert_eq!(error.file.as_deref(), Some("main.typ"));
    assert_eq!(error.range, Some(9..25));
    assert_eq!(
        world.main_source().unwrap().text(),
        "Unsaved #unknown-function()"
    );

    // The file on disk was never touched, and lifting the override returns to it.
    assert_eq!(fs::read_to_string(&main).unwrap(), "Saved text.");
    world.clear_override(&main);
    assert!(world.compile().document.is_some());
    assert_eq!(world.main_source().unwrap().text(), "Saved text.");

    // Paths outside the project cannot be overridden.
    assert!(!world.set_override(Path::new("/elsewhere/x.typ"), ""));
}

#[test]
fn sources_are_edited_in_place_between_compilations() {
    let text = "= Title\n\nFirst paragraph.\n\nSecond paragraph.";
    let dir = project("inplace", &[("main.typ", text)]);
    let main = dir.join("main.typ");
    let mut world = ProjectWorld::new(&dir, &main, options(PageMode::Paged)).unwrap();
    world.compile();
    let before = world.main_source().unwrap();
    let heading = before.root().children().next().unwrap().span();

    world.set_override(&main, text.replace("Second", "Third"));
    world.compile();
    let after = world.main_source().unwrap();
    assert_eq!(after.text(), text.replace("Second", "Third"));
    // An in-place edit renumbers only around the change: the untouched heading keeps its span,
    // which is what lets comemo reuse its layout. A freshly parsed source would too, by
    // accident of deterministic numbering, so also check that the span still resolves.
    assert_eq!(after.root().children().next().unwrap().span(), heading);
    assert_eq!(after.range(heading_number(heading), None), Some(0..7));
}

fn heading_number(span: typst::syntax::Span) -> typst::syntax::SpanNumber {
    match span.get() {
        typst::syntax::SpanKind::Number { num, .. } => num,
        other => panic!("unexpected span {other:?}"),
    }
}

#[test]
fn disk_changes_are_picked_up() {
    let dir = project(
        "reload",
        &[("main.typ", "#include \"part.typ\""), ("part.typ", "One.")],
    );
    let mut world =
        ProjectWorld::new(&dir, Path::new("main.typ"), options(PageMode::Paged)).unwrap();
    assert!(world.compile().document.is_some());
    let deps = world.dependencies();
    assert_eq!(
        deps,
        vec![
            dir.canonicalize().unwrap().join("main.typ"),
            dir.canonicalize().unwrap().join("part.typ")
        ]
    );

    fs::write(dir.join("part.typ"), "#broken(").unwrap();
    let compiled = world.compile();
    assert!(compiled.has_errors());
    assert_eq!(compiled.diagnostics[0].file.as_deref(), Some("part.typ"));
}

const PAGED_DOC: &str = "\
#set page(paper: \"a6\", margin: 1cm)
#lorem(300)
#pagebreak()
#lorem(300)
";

#[test]
fn page_modes() {
    let dir = project("modes", &[("main.typ", PAGED_DOC)]);
    let pages = |mode| {
        let mut world = ProjectWorld::new(&dir, Path::new("main.typ"), options(mode)).unwrap();
        let compiled = world.compile();
        assert!(!compiled.has_errors(), "{:?}", compiled.diagnostics);
        let doc = compiled.document.unwrap();
        (
            doc.pages().len(),
            doc.pages()[0].frame.width().to_mm().round(),
        )
    };

    let (paged, width) = pages(PageMode::Paged);
    assert!(
        paged >= 3,
        "the document sets A6 and breaks manually: {paged} pages"
    );
    assert_eq!(width, 105.0);

    // The document's own `set page(paper: ..)` beats a default of `height: auto`.
    assert_eq!(pages(PageMode::EndlessDefault).0, paged);

    // Enforced: one page, still A6 wide.
    assert_eq!(pages(PageMode::EndlessForced), (1, 105.0));
}

#[test]
fn endless_default_applies_when_the_document_is_silent() {
    let dir = project("silent", &[("main.typ", "#lorem(2000)")]);
    let pages = |mode| {
        let mut world = ProjectWorld::new(&dir, Path::new("main.typ"), options(mode)).unwrap();
        world.compile().document.unwrap().pages().len()
    };
    assert!(pages(PageMode::Paged) > 1);
    assert_eq!(pages(PageMode::EndlessDefault), 1);
    assert_eq!(pages(PageMode::EndlessForced), 1);
}

#[test]
fn flow_input_is_visible_to_the_document() {
    let text = "#assert(sys.inputs.at(\"tyde-flow\", default: none) == \"true\")\nBody.";
    let dir = project("inputs", &[("main.typ", text)]);
    let ok = |mode| {
        let mut world = ProjectWorld::new(&dir, Path::new("main.typ"), options(mode)).unwrap();
        !world.compile().has_errors()
    };
    assert!(!ok(PageMode::Paged));
    assert!(ok(PageMode::EndlessDefault));
    assert!(ok(PageMode::EndlessForced));
}

#[test]
fn switching_page_mode_on_a_live_world() {
    let dir = project("switch", &[("main.typ", PAGED_DOC)]);
    let mut world =
        ProjectWorld::new(&dir, Path::new("main.typ"), options(PageMode::Paged)).unwrap();
    assert!(world.compile().document.unwrap().pages().len() > 1);
    world.set_page_mode(PageMode::EndlessForced);
    assert_eq!(world.compile().document.unwrap().pages().len(), 1);
}

#[test]
fn missing_package_is_a_diagnostic_not_a_download() {
    let text = "#import \"@preview/tyde-does-not-exist:0.0.1\": x\nBody.";
    let dir = project("package", &[("main.typ", text)]);
    let mut world =
        ProjectWorld::new(&dir, Path::new("main.typ"), options(PageMode::Paged)).unwrap();
    let compiled = world.compile();
    assert!(compiled.has_errors());
    assert!(
        compiled.diagnostics[0].message.contains("package"),
        "{:?}",
        compiled.diagnostics
    );
}

#[test]
fn a_snapshot_keeps_the_sources_of_its_compilation() {
    use typst::World;

    let dir = project(
        "snapshot",
        &[
            ("main.typ", "#include \"chapter.typ\"\n#image(\"dot.svg\")"),
            ("chapter.typ", "Before."),
            (
                "dot.svg",
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><rect width="4" height="4"/></svg>"#,
            ),
        ],
    );
    let chapter = dir.join("chapter.typ");
    let mut world =
        ProjectWorld::new(&dir, Path::new("main.typ"), options(PageMode::Paged)).unwrap();
    assert!(world.compile().document.is_some());
    let snapshot = world.snapshot();

    world.set_override(&chapter, "After.");
    assert!(world.compile().document.is_some());

    let id = snapshot.file_id(Path::new("chapter.typ")).unwrap();
    assert_eq!(snapshot.source(id).unwrap().text(), "Before.");
    assert_eq!(snapshot.source_at(&chapter).unwrap().text(), "Before.");
    assert_eq!(world.snapshot().source(id).unwrap().text(), "After.");
    assert_eq!(
        snapshot.path_of(id),
        Some(chapter.canonicalize().unwrap().as_path())
    );
    // Every file read is listed by its path on disk.
    let mut read: Vec<&Path> = snapshot.paths().collect();
    read.sort();
    let names: Vec<_> = read.iter().filter_map(|p| p.file_name()).collect();
    assert_eq!(names, ["chapter.typ", "dot.svg", "main.typ"]);
    // Files that are not sources are kept as bytes.
    let svg = snapshot.file_id(Path::new("dot.svg")).unwrap();
    assert!(snapshot.file(svg).is_ok());
    assert!(snapshot.source(svg).is_err());
    // What the compilation never read is not there.
    let other = snapshot.file_id(Path::new("other.typ")).unwrap();
    assert!(snapshot.source(other).is_err());
}

#[test]
fn snapshots_are_send_and_sync() {
    fn check<T: Send + Sync + Clone>() {}
    check::<tyde_world::WorldSnapshot>();
}
