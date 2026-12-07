//! The fixtures under `tests/fixtures`, cut and measured. Each test pins what was observed for
//! one category of document; `FINDINGS.md` discusses the results.

use std::path::Path;
use std::sync::{Arc, OnceLock};

use tyde_flow::{BlockKind, CutReport, FlowMap, Role};
use tyde_world::{Fonts, PageMode, PagedDocument, ProjectWorld, WorldOptions};

use BlockKind::*;

struct Flow {
    world: ProjectWorld,
    document: PagedDocument,
    map: FlowMap,
    report: CutReport,
    text: String,
}

fn fonts() -> Arc<Fonts> {
    static FONTS: OnceLock<Arc<Fonts>> = OnceLock::new();
    // Embedded fonts only, so that layout is the same everywhere.
    FONTS.get_or_init(|| Fonts::discover(false)).clone()
}

fn flow_in(name: &str, page_mode: PageMode) -> Flow {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let options = WorldOptions {
        page_mode,
        system_fonts: false,
        inputs: Vec::new(),
    };
    let mut world = ProjectWorld::with_fonts(&root, Path::new(name), options, fonts()).unwrap();
    let compiled = world.compile();
    assert!(!compiled.has_errors(), "{name}: {:?}", compiled.diagnostics);
    let document = compiled.document.unwrap();
    let source = world.main_source().unwrap();
    let map = tyde_flow::map_blocks(&world, &source, &document);
    let report = map.report();
    Flow {
        text: source.text().to_string(),
        world,
        document,
        map,
        report,
    }
}

fn flow(name: &str) -> Flow {
    flow_in(name, PageMode::EndlessForced)
}

impl Flow {
    fn kinds(&self) -> Vec<BlockKind> {
        self.map.blocks.iter().map(|b| b.kind()).collect()
    }

    /// The block whose source starts with `prefix`.
    fn block(&self, prefix: &str) -> &tyde_flow::Block {
        self.map
            .blocks
            .iter()
            .find(|b| self.text[b.range()].starts_with(prefix))
            .unwrap_or_else(|| panic!("no block starts with {prefix:?}"))
    }

    /// Every content item is owned by provenance, and the blocks stack without overlap in
    /// source order.
    fn assert_clean(&self) {
        let r = &self.report;
        assert_eq!(r.pages, 1);
        assert!(r.tiles, "{r:#?}");
        assert_eq!(r.unowned_content, 0, "{:#?}", self.map.unowned);
        assert_eq!(r.inferred_blocks, 0);
        assert_eq!(r.ambiguous_blocks, 0);
        // Definitions are the only blocks without output.
        for block in &self.map.blocks {
            assert_eq!(
                block.is_visible(),
                !block.kind().is_definition(),
                "block {} {:?}",
                block.index,
                &self.text[block.range()]
            );
        }
        self.assert_bands_tile();
    }

    fn assert_bands_tile(&self) {
        let bands = self.map.bands(0);
        assert_eq!(bands.first().unwrap().y0, 0.0);
        assert_eq!(bands.last().unwrap().y1, self.map.pages[0].height);
        for pair in bands.windows(2) {
            assert_eq!(pair[0].y1, pair[1].y0);
            assert!(pair[0].block < pair[1].block, "bands follow source order");
        }
        for band in &bands {
            let region = self.map.blocks[band.block].flow_region(0).unwrap();
            assert!(band.y0 <= region.rect.y0 + 2.0 && region.rect.y1 - 2.0 <= band.y1);
        }
    }
}

#[test]
fn prose() {
    let f = flow("prose.typ");
    assert_eq!(
        f.kinds(),
        [
            Heading, Paragraph, Paragraph, Heading, List, Enum, Terms, Heading, Paragraph, Raw,
            Paragraph
        ]
    );
    f.assert_clean();
    // The nested list is part of its parent's block, markers included (their spans are
    // detached; the list's tag owns them).
    let list = f.block("- Two tents");
    assert!(f.text[list.range()].ends_with("ten metres of the other kind"));
    assert!(list.via.tag >= 5);
}

#[test]
fn math() {
    let f = flow("math.typ");
    assert_eq!(
        f.kinds(),
        [
            Heading, Paragraph, Equation, Paragraph, Equation, Paragraph, SetRule, Equation,
            Equation
        ]
    );
    f.assert_clean();
    assert_eq!(f.block("$ E =").source.label.as_deref(), Some("energy"));
    // A display equation written inside a paragraph, without blank lines, stays in its block.
    let damped = f.block("With damping");
    assert!(f.text[damped.range()].contains("$ dot.double(x)"));
    assert!(damped.flow_region(0).unwrap().rect.height() > 40.0);
}

#[test]
fn figures_and_tables() {
    let f = flow("figures.typ");
    assert_eq!(
        f.kinds(),
        [Heading, Paragraph, Figure, Paragraph, Figure, Paragraph, Table, Image, Paragraph]
    );
    f.assert_clean();
    assert_eq!(
        f.block("#figure(\n  image").source.label.as_deref(),
        Some("fig-setup")
    );
    // The caption's "Figure 1:" has a detached span and still lands in the figure.
    assert!(f.block("#figure(\n  image").via.tag >= 1);
}

#[test]
fn component_from_another_file() {
    let f = flow("components.typ");
    assert_eq!(
        f.kinds(),
        [Import, Heading, Paragraph, Call, Paragraph, Call, Call, Paragraph]
    );
    f.assert_clean();
    for prefix in [
        "#callout(title: \"Warning\"",
        "#callout[",
        "#callout(title: \"Checklist\"",
    ] {
        let callout = f.block(prefix);
        assert_eq!(callout.source.callee.as_deref(), Some("callout"));
        // The box, its accent bar and its title are drawn by components/callout.typ; the block
        // adopts them because everything else in their frame is its own.
        assert_eq!(callout.via.scope, 3);
        let rect = callout.flow_region(0).unwrap().rect;
        assert!(
            rect.width() > 450.0,
            "the region is the whole box: {rect:?}"
        );
    }
    // The inline badge's background belongs to the paragraph it sits in.
    assert!(f.block("Ordinary text").via.tag >= 1);
}

#[test]
fn set_and_show_rules() {
    let f = flow("rules.typ");
    assert_eq!(
        f.kinds(),
        [
            SetRule, SetRule, SetRule, ShowRule, ShowRule, ShowRule, ShowRule, Heading, Paragraph,
            Heading, SetRule, Paragraph, ShowRule, Call, Heading, Paragraph
        ]
    );
    f.assert_clean();
    // A show rule wraps level-1 headings in a full-width block. The fill carries the span of
    // the show rule; the heading's tag gives it to the heading.
    let heading = f.block("= Restyled");
    assert!(heading.flow_region(0).unwrap().rect.width() > 450.0);
    assert!(heading.via.tag >= 1);
    // Likewise the rule under level-2 headings and the box a text show rule puts around a word.
    assert!(f.block("== Underlined").via.tag >= 1);
    assert!(f.block("A paragraph under").via.tag >= 1);
}

#[test]
fn generated_content() {
    let f = flow("generated.typ");
    assert_eq!(
        f.kinds(),
        [
            Let, Let, Heading, Code, Paragraph, Code, Let, Call, Paragraph, Call, Code, Call,
            Paragraph
        ]
    );
    let r = &f.report;
    assert!(r.tiles, "{r:#?}");
    assert_eq!(r.unowned_content, 0);
    f.assert_bands_tile();

    // Five cards from one `for`; every item carries a span inside `#let card`, so nothing ties
    // them to the loop but their place between its neighbours.
    let cards = f.block("#for (n, sq)");
    assert!(cards.inferred && !cards.ambiguous);
    assert_eq!(cards.via.order, cards.regions[0].items);
    assert!(cards.flow_region(0).unwrap().rect.height() > 140.0);

    // Same for a paragraph made entirely by a function defined in the main file …
    assert!(f.block("#greet(\"Ada\")").inferred);
    // … whereas one that also holds text of its own adopts the generated part.
    let grace = f.block("#greet(\"Grace\")");
    assert!(!grace.inferred && grace.via.scope > 0 && grace.via.direct > 0);

    // Loops and code blocks whose content is written inline are owned directly.
    for prefix in ["#for word", "#lorem(40)", "#{", "#grid("] {
        let block = f.block(prefix);
        assert!(block.is_visible() && !block.inferred, "{prefix}");
    }
    assert_eq!(r.inferred_blocks, 2);
}

#[test]
fn floats_and_footnotes() {
    let f = flow("floats.typ");
    assert_eq!(
        f.kinds(),
        [Heading, Paragraph, Figure, Paragraph, Figure, Paragraph, Call, Paragraph]
    );
    let r = &f.report;
    assert!(r.tiles, "{r:#?}");
    assert_eq!(r.displaced_regions, 5);
    // The rule above the footnotes is page furniture with a detached span.
    assert_eq!((r.unowned_content, r.unowned_artifacts), (0, 1));

    let heading_top = f.block("= Floats").flow_region(0).unwrap().rect.y0;
    let last_bottom = f.block("Last paragraph").flow_region(0).unwrap().rect.y1;

    // On an endless page `placement: top` means the top of the whole document: the first
    // figure sits above the heading, the second below the last paragraph. Neither has a place
    // in the flow, only an anchor between its neighbours.
    let top = f.block("#figure(\n  rect(width: 80%");
    let bottom = f.block("#figure(\n  rect(width: 60%");
    for figure in [top, bottom] {
        assert!(figure.flow_region(0).is_none());
        assert_eq!(figure.regions.len(), 1);
        assert_eq!(figure.regions[0].role, Role::Displaced);
    }
    assert!(top.regions[0].rect.y1 < heading_top);
    assert!(bottom.regions[0].rect.y0 > last_bottom);
    let before = f
        .block("The first paragraph")
        .flow_region(0)
        .unwrap()
        .rect
        .y1;
    let after = f
        .block("The second paragraph")
        .flow_region(0)
        .unwrap()
        .rect
        .y1;
    let anchor = top.anchor.unwrap().y;
    assert!(
        before < anchor && anchor < after,
        "{before} < {anchor} < {after}"
    );

    // Footnote text belongs to the paragraph that cites it, as a second, displaced region at
    // the end of the page.
    for prefix in ["The first paragraph", "A third paragraph"] {
        let par = f.block(prefix);
        assert_eq!(par.regions.len(), 2);
        assert_eq!(par.regions[1].role, Role::Displaced);
        assert!(par.regions[1].rect.y0 > bottom.regions[0].rect.y1);
    }

    // `place` without float: out of flow, wherever it was put.
    assert_eq!(f.block("#place(").regions[0].role, Role::Displaced);
}

#[test]
fn outline_bibliography_counters() {
    let f = flow("refs.typ");
    assert_eq!(
        f.kinds(),
        [
            SetRule,
            Outline,
            Heading,
            Paragraph,
            Heading,
            Paragraph,
            Heading,
            Paragraph,
            Let,
            Call,
            Paragraph,
            Heading,
            Paragraph,
            Bibliography
        ]
    );
    let r = &f.report;
    assert!(r.tiles, "{r:#?}");
    assert_eq!(r.unowned_content, 0);
    assert_eq!(r.inferred_blocks, 0);

    // Outline entries quote the headings, and their glyphs carry the headings' spans. The
    // outline's tag keeps them in the outline block rather than scattering them.
    let outline = f.block("#outline()");
    assert!(outline.via.tag > 100);
    assert!(outline.flow_region(0).unwrap().rect.height() > 80.0);
    let intro = f.block("= Introduction");
    assert!(intro.flow_region(0).unwrap().rect.y0 > outline.flow_region(0).unwrap().rect.y1);
    assert_eq!(intro.source.label.as_deref(), Some("intro"));

    // `#note-counter.step()` produces nothing and is the one non-definition block without
    // output.
    assert!(!f.block("#note-counter.step()").is_visible());
    assert!(f.block("#bibliography").is_visible());
}

#[test]
fn template_by_show_rule() {
    let f = flow("template.typ");
    assert_eq!(
        f.kinds(),
        [Import, ShowRule, Heading, Paragraph, Heading, List, Equation, Heading, Paragraph]
    );
    let r = &f.report;
    // The body stays ordinary top-level markup: `#show: template` is one statement, not a node
    // around the rest of the file.
    assert!(r.tiles, "{r:#?}");
    assert_eq!(r.unowned_content, 0);
    f.assert_bands_tile();
    // Title and author are written on the show line and drawn by the template above the body;
    // they come back to that line.
    let show = f.block("#show: article");
    assert_eq!(show.via.definition, 2);
    assert!(
        show.flow_region(0).unwrap().rect.y1 < f.block("= First").flow_region(0).unwrap().rect.y0
    );
}

#[test]
fn template_that_owns_the_page() {
    // Enforced endless page: the template's A5 height and the manual page break are gone.
    let f = flow("template-paged.typ");
    let r = &f.report;
    assert_eq!(r.pages, 1);
    assert!(r.tiles, "{r:#?}");
    assert!((f.map.pages[0].width - 419.5).abs() < 0.1, "still A5 wide");
    // Header text and floated title are the show line's; the page number has no span at all.
    let show = f.block("#show: journal");
    assert_eq!(
        show.regions
            .iter()
            .filter(|r| r.role == Role::Artifact)
            .count(),
        1
    );
    assert_eq!(
        show.regions
            .iter()
            .filter(|r| r.role == Role::Displaced)
            .count(),
        1
    );
    assert_eq!((r.unowned_content, r.unowned_artifacts), (0, 1));
    assert!(!f.block("#pagebreak()").is_visible());
    // Two columns cannot balance on a page without height: everything is in the first.
    let widest = f
        .map
        .blocks
        .iter()
        .filter_map(|b| b.flow_region(0))
        .map(|r| r.rect.x1);
    assert!(widest.fold(0.0, f64::max) < f.map.pages[0].width / 2.0);

    // Asking nicely is not enough: the template's `set page(paper: ..)` wins over a default.
    let polite = flow_in("template-paged.typ", PageMode::EndlessDefault);
    assert_eq!(polite.report.pages, 2);

    // On real pages the cut still assigns every item, but a block that continues in the next
    // column gets one rectangle around both parts, which overlaps its neighbours.
    let paged = flow_in("template-paged.typ", PageMode::Paged);
    assert_eq!(paged.report.pages, 2);
    assert_eq!(paged.report.unowned_content, 0);
    assert!(!paged.report.tiles);
    assert!(!paged.report.overlaps.is_empty());
}

#[test]
fn template_that_wraps_the_body() {
    let f = flow("template-framed.typ");
    assert_eq!(
        f.kinds(),
        [Import, ShowRule, Heading, Paragraph, List, Paragraph]
    );
    let r = &f.report;
    // The blocks inside the frame are found as usual …
    assert!(r.overlaps.is_empty() && r.disorders.is_empty());
    assert_eq!(r.visible_blocks, 4);
    // … but the frame itself was drawn by the template around all of them: no block's.
    assert_eq!(r.unowned_content, 1);
    assert_eq!(
        f.map.unowned[0].file.as_deref(),
        Some("templates/article.typ")
    );
    assert!(!r.tiles);
}

#[test]
fn body_passed_as_an_argument() {
    let f = flow("wrapped.typ");
    // The limit of a top-level cut: the whole document is one call.
    assert_eq!(f.kinds(), [Import, Call]);
    assert_eq!(f.report.visible_blocks, 1);
    assert!(f.map.blocks[1].flow_region(0).unwrap().rect.height() > 200.0);
}

#[test]
fn included_files() {
    let f = flow("multi.typ");
    assert_eq!(
        f.kinds(),
        [SetRule, Paragraph, Include, Paragraph, Include, Heading, Paragraph]
    );
    f.assert_clean();
    let one = f.block("#include \"chapters/one.typ\"");
    let two = f.block("#include \"chapters/two.typ\"");
    assert_eq!(one.source.include.as_deref(), Some("chapters/one.typ"));
    // Everything the included file produced is one block of the including file.
    assert!(one.via.include > 0 && one.via.direct == 0);
    assert!(two.via.include > 0);
    assert!(one.flow_region(0).unwrap().rect.height() > 50.0);
}

#[test]
fn an_included_file_mapped_on_its_own() {
    // The main file compiles; the chapter is what is cut into blocks.
    let f = flow("multi.typ");
    let one = f
        .world
        .file_id(Path::new("chapters/one.typ"))
        .and_then(|id| typst::World::source(&f.world, id).ok())
        .unwrap();
    let map = tyde_flow::map_blocks(&f.world, &one, &f.document);
    let r = map.report();
    let kinds: Vec<BlockKind> = map.blocks.iter().map(|b| b.kind()).collect();
    assert_eq!(kinds, [Heading, Paragraph, List]);
    // The main file's own paragraphs and chapter two are set aside, not reported missing.
    assert!(r.tiles, "{r:#?}");
    assert_eq!(r.unowned_content, 0);
    assert!(map.foreign > 0);
    assert_eq!(r.owned_items + map.foreign + map.unowned.len(), r.items);
    // The chapter sits inside the region its include block has in the main file's map.
    let include = f
        .block("#include \"chapters/one.typ\"")
        .flow_region(0)
        .unwrap()
        .rect;
    for block in &map.blocks {
        let rect = block.flow_region(0).unwrap().rect;
        assert!(include.y0 - 1.0 <= rect.y0 && rect.y1 <= include.y1 + 1.0);
    }
}

/// Maps `chapter` (a path under the fixtures) against the document of the main file `main`.
fn map_chapter(main: &str, chapter: &str) -> (Flow, tyde_flow::FlowMap) {
    let f = flow(main);
    let source = f
        .world
        .file_id(Path::new(chapter))
        .and_then(|id| typst::World::source(&f.world, id).ok())
        .unwrap();
    let map = tyde_flow::map_blocks(&f.world, &source, &f.document);
    (f, map)
}

/// The chapter's blocks are all there and own their content; the rest is set aside.
fn assert_chapter_one(map: &tyde_flow::FlowMap) {
    let r = map.report();
    let kinds: Vec<BlockKind> = map.blocks.iter().map(|b| b.kind()).collect();
    assert_eq!(kinds, [Heading, Paragraph, List]);
    for block in &map.blocks {
        assert!(block.is_visible(), "{r:#?}");
    }
    assert_eq!(r.unowned_content, 0, "{r:#?}");
    // Nothing of the other files is dealt to the chapter's blocks by order.
    assert_eq!(r.inferred_blocks, 0, "{r:#?}");
    assert!(map.foreign > 0);
    assert_eq!(r.owned_items + map.foreign + map.unowned.len(), r.items);
}

#[test]
fn an_included_file_wrapped_in_a_call_mapped_on_its_own() {
    // `#quote[#include ..]`: the quote's tag encloses every item of the chapter.
    let (_, map) = map_chapter("wrapped-include.typ", "chapters/one.typ");
    assert_chapter_one(&map);
    // Chapter two, in `#box[..]` with words of the main file.
    let (_, map) = map_chapter("wrapped-include.typ", "chapters/two.typ");
    let kinds: Vec<BlockKind> = map.blocks.iter().map(|b| b.kind()).collect();
    assert_eq!(kinds, [Heading, Paragraph, Equation]);
    assert!(map.blocks.iter().all(|b| b.is_visible()));
}

#[test]
fn a_file_included_two_levels_down_mapped_on_its_own() {
    // The main file includes a part, which includes the chapter (in a block) and another.
    let (_, map) = map_chapter("nested-include.typ", "chapters/one.typ");
    assert_chapter_one(&map);
}

#[test]
fn inference_limits() {
    let f = flow("limits.typ");
    let r = &f.report;
    assert_eq!(r.unowned_content, 0);
    assert!(r.overlaps.is_empty() && r.disorders.is_empty(), "{r:#?}");
    let height = |prefix: &str| f.block(prefix).flow_region(0).map(|r| r.rect.height());

    // Calls that are handed nothing from the main file are placed by frame order, with the
    // name of the `let` their items' spans point into as the tie-breaker.
    let dividers: Vec<_> = f
        .map
        .blocks
        .iter()
        .filter(|b| f.text[b.range()] == *"#divider()")
        .collect();
    assert_eq!(dividers.len(), 5);
    for divider in &dividers {
        assert!(divider.inferred && !divider.ambiguous);
        assert_eq!(divider.regions[0].items, 1, "one line each");
    }
    // One call, two callouts: both go to it, not one to the divider after it.
    let notes = f.block("#two-notes()");
    assert!(notes.inferred && !notes.ambiguous);
    assert!(height("#two-notes()").unwrap() > 100.0);
    // Blocks without output do not take their neighbour's.
    assert!(!f.block("#v(6pt)").is_visible());
    assert!(!f.block("#silent()").is_visible());

    // Where it breaks: `rule-twice` draws two lines and `rule-once` one, all three through
    // `divider`, which neither call names. Dealt out in order, the second line goes to the
    // wrong call. The blocks are flagged so that Flow can fall back (e.g. merge them).
    let (twice, once) = (f.block("#rule-twice()"), f.block("#rule-once()"));
    assert!(twice.ambiguous && once.ambiguous);
    assert_eq!(
        (twice.regions[0].items, once.regions[0].items),
        (1, 2),
        "wrong, and known"
    );
    assert_eq!(r.ambiguous_blocks, 2);

    // Side-by-side cells and transformed content are single blocks with sane extents.
    assert!(height("#grid(").unwrap() > 20.0);
    assert!(height("#rotate(").unwrap() > 12.0);
}

#[test]
fn clicks_and_cursors_agree_with_blocks() {
    for name in [
        "prose.typ",
        "figures.typ",
        "components.typ",
        "floats.typ",
        "multi.typ",
    ] {
        let f = flow(name);
        let clicks = tyde_flow::click_agreement(&f.world, &f.document, &f.map, 6.0);
        assert!(clicks.hits > 100, "{name}: {clicks:?}");
        assert_eq!(clicks.agree, clicks.hits, "{name}: {clicks:?}");
    }

    // Source to document: the caret in a paragraph lands inside that paragraph's region.
    let f = flow("prose.typ");
    let source = f.world.main_source().unwrap();
    let offset = f.text.find("We unloaded").unwrap() + 3;
    let block = &f.map.blocks[f.map.block_at_offset(offset).unwrap()];
    assert_eq!(block.kind(), Paragraph);
    let points = tyde_flow::jump_from_cursor(&f.document, &source, offset);
    assert_eq!(points.len(), 1);
    let rect = block.flow_region(0).unwrap().rect;
    assert!(rect.y0 <= points[0].y && points[0].y <= rect.y1 + 1.0);
    assert_eq!(f.map.block_at_y(0, points[0].y - 2.0), Some(block.index));
}

#[test]
fn blocks_survive_an_edit() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let options = WorldOptions {
        page_mode: PageMode::EndlessForced,
        system_fonts: false,
        inputs: vec![],
    };
    let mut world =
        ProjectWorld::with_fonts(&root, Path::new("prose.typ"), options, fonts()).unwrap();
    let first = world.compile().document.unwrap();
    let source = world.main_source().unwrap();
    let before = tyde_flow::map_blocks(&world, &source, &first);

    // Type a word into the second paragraph, as an unsaved edit.
    let text = source.text().replace("We unloaded", "We slowly unloaded");
    world.set_override(&root.join("prose.typ"), text);
    let second = world.compile().document.unwrap();
    let source = world.main_source().unwrap();
    let after = tyde_flow::map_blocks(&world, &source, &second);

    assert_eq!(before.blocks.len(), after.blocks.len());
    for (a, b) in before.blocks.iter().zip(&after.blocks) {
        assert_eq!(a.kind(), b.kind());
        let shift = if a.index > 2 { 7 } else { 0 };
        assert_eq!(a.range().start + shift, b.range().start);
    }
    assert!(after.report().tiles);
}
