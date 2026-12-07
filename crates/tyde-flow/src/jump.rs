//! Thin wrappers over `typst_ide`'s click/cursor jumps, for comparison with the block map and
//! for placing the caret inside a block once Flow knows which block was hit.

use std::num::NonZeroUsize;

use typst::diag::FileResult;
use typst::foundations::{Bytes, Datetime, Duration};
use typst::introspection::PagedPosition;
use typst::layout::{Abs, Point};
use typst::syntax::{FileId, Source};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, World};
use typst_ide::{IdeWorld, Jump};
use typst_layout::PagedDocument;

/// A point on a page, in points from the page's top-left corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PagePoint {
    /// Zero-based page index.
    pub page: usize,
    pub x: f64,
    pub y: f64,
}

/// The source position behind a point of the rendered document: file and byte offset.
/// `None` where there is nothing under the point (whitespace, or a link to elsewhere).
pub fn jump_from_click(
    world: &dyn World,
    document: &PagedDocument,
    at: PagePoint,
) -> Option<(FileId, usize)> {
    let position = PagedPosition {
        page: NonZeroUsize::new(at.page + 1)?,
        point: Point::new(Abs::pt(at.x), Abs::pt(at.y)),
    };
    match typst_ide::jump_from_click(&Ide(world), document, &position)? {
        Jump::File(id, offset) => Some((id, offset)),
        _ => None,
    }
}

/// Where the text at a cursor position was typeset. Empty unless the cursor touches a text node
/// whose glyphs made it into the document.
pub fn jump_from_cursor(
    document: &PagedDocument,
    source: &Source,
    cursor: usize,
) -> Vec<PagePoint> {
    typst_ide::jump_from_cursor(document, source, cursor)
        .into_iter()
        .map(|p| PagePoint {
            page: p.page.get() - 1,
            x: p.point.x.to_pt(),
            y: p.point.y.to_pt(),
        })
        .collect()
}

/// Lends any `World` the `IdeWorld` interface `typst_ide` asks for.
struct Ide<'a>(&'a dyn World);

impl World for Ide<'_> {
    fn library(&self) -> &LazyHash<Library> {
        self.0.library()
    }
    fn book(&self) -> &LazyHash<FontBook> {
        self.0.book()
    }
    fn main(&self) -> FileId {
        self.0.main()
    }
    fn source(&self, id: FileId) -> FileResult<Source> {
        self.0.source(id)
    }
    fn file(&self, id: FileId) -> FileResult<Bytes> {
        self.0.file(id)
    }
    fn font(&self, index: usize) -> Option<Font> {
        self.0.font(index)
    }
    fn today(&self, offset: Option<Duration>) -> Option<Datetime> {
        self.0.today(offset)
    }
}

impl IdeWorld for Ide<'_> {
    fn upcast(&self) -> &dyn World {
        self.0
    }
}

/// How often `typst_ide`'s click jump and the block map name the same block.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ClickAgreement {
    /// Points probed, on a regular grid over every page.
    pub samples: usize,
    /// Points where the click jump resolved to an offset in the main file.
    pub hits: usize,
    /// Hits where the offset lies in a block that has a region containing the point.
    pub agree: usize,
    /// Hits where the offset lies in some block, but none of its regions contains the point.
    pub disagree: usize,
    /// Hits whose offset lies in no block, or in a definition (the click landed on something a
    /// `let`/`show` body drew).
    pub in_definition: usize,
}

/// Probes every page on a grid of `step` points and compares, point by point, the block that
/// `typst_ide::jump_from_click` leads to with the blocks whose regions cover the point.
pub fn click_agreement(
    world: &dyn World,
    document: &PagedDocument,
    map: &crate::FlowMap,
    step: f64,
) -> ClickAgreement {
    let main = world.main();
    let mut out = ClickAgreement {
        samples: 0,
        hits: 0,
        agree: 0,
        disagree: 0,
        in_definition: 0,
    };
    for (page, size) in map.pages.iter().enumerate() {
        let mut y = step / 2.0;
        while y < size.height {
            let mut x = step / 2.0;
            while x < size.width {
                out.samples += 1;
                let jump = jump_from_click(world, document, PagePoint { page, x, y });
                if let Some((_, offset)) = jump.filter(|(file, _)| *file == main) {
                    out.hits += 1;
                    let block = map
                        .blocks
                        .iter()
                        .find(|b| b.source.range.start <= offset && offset <= b.source.range.end);
                    match block {
                        Some(b) if b.source.kind.is_definition() => out.in_definition += 1,
                        None => out.in_definition += 1,
                        Some(b) => {
                            let covered = b.regions.iter().any(|r| {
                                r.page == page
                                    && r.rect.x0 - 1.0 <= x
                                    && x <= r.rect.x1 + 1.0
                                    && r.rect.y0 - 1.0 <= y
                                    && y <= r.rect.y1 + 1.0
                            });
                            if covered {
                                out.agree += 1;
                            } else {
                                out.disagree += 1;
                            }
                        }
                    }
                }
                x += step;
            }
            y += step;
        }
    }
    out
}
