//! A compiled document as the views see it: immutable, shared, and self-sufficient.
//!
//! A [`Document`] carries the [`WorldSnapshot`] it was compiled from, so every question about it
//! (what source is under this point, where does this offset show) is answered against the source
//! text the document was built from, on any thread, while the engine is already compiling the next
//! edit. Answering against the live text instead would give offsets that are off by whatever was
//! typed since.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use tyde_flow::{FlowMap, PagePoint};
use tyde_world::{Diagnostic, PagedDocument, WorldSnapshot};
use typst::layout::{Abs, Frame, FrameItem, Point, Transform};
use typst::syntax::{LinkedNode, Side, Source, Span, SyntaxKind};

use crate::raster::{self, Bitmap};
use crate::View;

/// Size and content hash of one page.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageInfo {
    /// Width in points.
    pub width: f64,
    /// Height in points.
    pub height: f64,
    /// Hash of everything that is drawn on the page. Equal hashes mean equal pixels; a page whose
    /// hash did not change across an edit keeps its bitmap.
    pub hash: u128,
}

/// A place in a source file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourcePosition {
    /// Absolute path on disk (a package file lies in the package directory).
    pub path: PathBuf,
    /// Byte offset in that file's text as this document's compilation saw it.
    pub offset: usize,
}

/// Where a caret offset was typeset: a point on a glyph's baseline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Caret {
    /// Zero-based page index.
    pub page: usize,
    /// Points from the page's left edge: the pen position before the glyph at the offset (after
    /// the last glyph when the offset ends a line).
    pub x: f64,
    /// Points from the page's top: the baseline.
    pub y: f64,
    /// The font size in points; a caret reaches roughly from `y - 0.8 * size` to
    /// `y + 0.2 * size`.
    pub size: f64,
}

/// One successful compilation. See the module documentation.
pub struct Document {
    id: u64,
    view: View,
    revision: u64,
    document: PagedDocument,
    world: WorldSnapshot,
    pages: Vec<PageInfo>,
    focus: Option<PathBuf>,
    flow: Option<FlowMap>,
}

impl Document {
    pub(crate) fn new(
        view: View,
        revision: u64,
        document: PagedDocument,
        world: WorldSnapshot,
        focus: Option<&Path>,
    ) -> Self {
        let pages = document
            .pages()
            .iter()
            .map(|page| PageInfo {
                width: page.frame.width().to_pt(),
                height: page.frame.height().to_pt(),
                hash: typst::utils::hash128(&(&page.frame, &page.fill)),
            })
            .collect();
        let flow = match (view, focus) {
            (View::Flow, Some(path)) => world
                .source_at(path)
                .map(|source| tyde_flow::map_blocks(&world, &source, &document)),
            _ => None,
        };
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            view,
            revision,
            document,
            world,
            pages,
            focus: focus.map(Path::to_path_buf),
            flow,
        }
    }

    /// Unique within the process; a new compilation gives a new id.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The view this was compiled for: real pages, or Flow's endless page(s).
    pub fn view(&self) -> View {
        self.view
    }

    /// The source revision this document was compiled from.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The pages, in order. In Flow there is usually one, but a template that breaks pages from
    /// inside a show rule (a chapter opening on a new page) still makes several.
    pub fn pages(&self) -> &[PageInfo] {
        &self.pages
    }

    /// Flow only: the file cut into blocks, as of this compilation.
    pub fn focus(&self) -> Option<&Path> {
        self.focus.as_deref()
    }

    /// Flow only: the focus file's blocks located on the page(s). `None` in the Page view, and
    /// when the focus file is not part of the document (the main file does not include it).
    pub fn flow(&self) -> Option<&FlowMap> {
        self.flow.as_ref()
    }

    /// Flow only: the pages holding some block of the focus file in the flow, in order. When the
    /// focus file is a chapter, these are the pages to show; the rest belongs to other files.
    pub fn flow_pages(&self) -> Vec<usize> {
        let Some(map) = &self.flow else {
            return Vec::new();
        };
        let mut pages: Vec<usize> = map
            .blocks
            .iter()
            .flat_map(|b| b.regions.iter())
            .filter(|r| r.role == tyde_flow::Role::Flow)
            .map(|r| r.page)
            .collect();
        pages.sort_unstable();
        pages.dedup();
        pages
    }

    /// The sources and files the compilation read.
    pub fn world(&self) -> &WorldSnapshot {
        &self.world
    }

    /// The Typst document itself, for anything not covered here.
    pub fn typst(&self) -> &PagedDocument {
        &self.document
    }

    /// The source position behind a point on a page (click to source). `None` over empty space or
    /// a link to elsewhere.
    pub fn source_at(&self, at: PagePoint) -> Option<SourcePosition> {
        let (id, offset) = tyde_flow::jump_from_click(&self.world, &self.document, at)?;
        let path = self.world.path_of(id)?.to_path_buf();
        Some(SourcePosition { path, offset })
    }

    /// Where a byte offset of a file was typeset (source to page), to the glyph: one caret per
    /// place the text appears (a heading also shows in the outline). Empty when the offset is not
    /// in typeset text (markup, code, a definition); fall back to the block then. The offset is
    /// into the text this document was compiled from, see [`revision`](Self::revision).
    ///
    /// Finer than `typst_ide::jump_from_cursor`, which gives the start of the text node only.
    pub fn carets(&self, path: &Path, offset: usize) -> Vec<Caret> {
        let Some(source) = self.world.source_at(path) else {
            return Vec::new();
        };
        let Some((span, rel)) = text_at(&source, offset) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (page, p) in self.document.pages().iter().enumerate() {
            let mut found = Found::default();
            find_glyph(&p.frame, Transform::identity(), span, rel, &mut found);
            if let Some((point, size)) = found.inside.or(found.after) {
                out.push(Caret {
                    page,
                    x: point.x.to_pt(),
                    y: point.y.to_pt(),
                    size: size.to_pt(),
                });
            }
        }
        out
    }

    /// Renders a page on the calling thread, uncached. The engine's
    /// [`page_image`](crate::Engine::page_image) is the cached, non-blocking way.
    pub fn render_page(&self, page: usize, scale: f32) -> Option<Bitmap> {
        let page = self.document.pages().get(page)?;
        Some(raster::render(page, raster::clamp_scale(scale)))
    }

    /// Renders the band `y0..y1` (points from the page's top) of a page on the calling thread,
    /// uncached. The band is clamped to the page; `None` if nothing of it is left.
    pub fn render_band(&self, page: usize, y0: f64, y1: f64, scale: f32) -> Option<Bitmap> {
        let (page, y0, y1) = self.band(page, y0, y1)?;
        Some(raster::render(
            &raster::band_page(page, y0, y1),
            raster::clamp_scale(scale),
        ))
    }

    /// The page and the band clamped to it.
    pub(crate) fn band(
        &self,
        page: usize,
        y0: f64,
        y1: f64,
    ) -> Option<(&typst_layout::Page, f64, f64)> {
        let page = self.document.pages().get(page)?;
        let height = page.frame.height().to_pt();
        let (y0, y1) = (y0.max(0.0), y1.min(height));
        (y0.is_finite() && y1.is_finite() && y1 - y0 > 1e-3).then_some((page, y0, y1))
    }

    /// The document as PDF. Takes as long as a compilation; call it off the UI thread.
    pub fn pdf(&self) -> Result<Vec<u8>, Vec<Diagnostic>> {
        let options = typst_pdf::PdfOptions::default();
        typst_pdf::pdf(&self.document, &options).map_err(|errors| {
            errors
                .iter()
                .map(|d| Diagnostic::resolve(&self.world, d))
                .collect()
        })
    }
}

impl std::fmt::Debug for Document {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Document")
            .field("id", &self.id)
            .field("view", &self.view)
            .field("revision", &self.revision)
            .field("pages", &self.pages.len())
            .field("focus", &self.focus)
            .finish_non_exhaustive()
    }
}

/// The text node at a cursor and the cursor's offset into it.
fn text_at(source: &Source, cursor: usize) -> Option<(Span, usize)> {
    let is_text =
        |node: &LinkedNode| matches!(node.kind(), SyntaxKind::Text | SyntaxKind::MathText);
    let root = LinkedNode::new(source.root());
    let node = root
        .leaf_at(cursor, Side::Before)
        .filter(is_text)
        .or_else(|| root.leaf_at(cursor, Side::After).filter(is_text))?;
    Some((node.span(), cursor.saturating_sub(node.offset())))
}

/// The first glyph of a page that holds the offset, or failing that the first one that ends at it.
#[derive(Default)]
struct Found {
    inside: Option<(Point, Abs)>,
    after: Option<(Point, Abs)>,
}

fn find_glyph(frame: &Frame, ts: Transform, span: Span, rel: usize, found: &mut Found) {
    for (pos, item) in frame.items() {
        if found.inside.is_some() {
            return;
        }
        match item {
            FrameItem::Group(group) => {
                let ts = ts
                    .pre_concat(Transform::translate(pos.x, pos.y))
                    .pre_concat(group.transform);
                find_glyph(&group.frame, ts, span, rel, found);
            }
            FrameItem::Text(text) => {
                let mut x = Abs::zero();
                for glyph in &text.glyphs {
                    let advance = glyph.x_advance.at(text.size);
                    if glyph.span.0 == span {
                        let start = glyph.span.1 as usize;
                        let len = glyph.range.len().max(1);
                        let at =
                            |dx: Abs| (Point::new(pos.x + x + dx, pos.y).transform(ts), text.size);
                        if (start..start + len).contains(&rel) {
                            // Inside a ligature: share its advance out evenly.
                            found.inside = Some(at(advance * ((rel - start) as f64 / len as f64)));
                            return;
                        }
                        if start + len == rel && found.after.is_none() {
                            found.after = Some(at(advance));
                        }
                    }
                    x += advance;
                }
            }
            _ => {}
        }
    }
}
