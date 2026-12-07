//! The geometry of the Flow view, free of gpui: which blocks open together, where each piece
//! of the typeset page and each source frame lies on the desk, and which blocks an open
//! editor's window covers after the document was compiled again.
//!
//! **Units.** What opens at once is a *unit*: a block of the [`FlowMap`] that was typeset
//! into the flow, or a run of neighbouring blocks that drew nothing there (set, show and let
//! rules, imports, comments: one *chip* per run), or a single block whose output was all
//! laid out elsewhere (a floating figure; its own chip, so that its source stays reachable).
//!
//! **The plan** of a document ([`Plan`]): the pages Flow shows, each cut top to bottom into
//! [`Item`]s: the bands of `FlowMap::bands` (a block's slice of the page), with every chip
//! put in where the next typeset unit after it in the source begins.
//!
//! **The layout** ([`Layout`]) stacks those pages on the desk at a zoom, every band as tall
//! as it is typeset, every chip a fixed strip, and the open units' items replaced by one
//! piece for the editor, as tall as it was last measured.
//!
//! Units: page geometry in points, the desk in logical pixels (see `page::layout`).

use std::ops::Range;
use tyde_flow::{BlockKind, FlowMap, Role};

pub(super) use crate::centre::page::layout::{
    back, clamp_scroll, reveal, step_in, step_out, Margins, Zoom, MAX_ZOOM, MIN_ZOOM, PT_TO_PX,
};

/// Bitmaps taller than this many pixels are asked for as several bands.
pub const BAND_PIXELS: f64 = 1024.;

/// What opens at once; see the module documentation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    /// Indices into `FlowMap::blocks`.
    pub blocks: Range<usize>,
    /// The source range, from the first block's start to the last one's end, in the text
    /// the map was made from.
    pub range: Range<usize>,
    /// Drawn as a chip (nothing of it in the flow).
    pub chip: bool,
    /// Every block of it is a definition (set, show, let, import, comment).
    pub definitions: bool,
    /// An `#include`: what it typesets is another file's, so it stays on the page while
    /// its line is open, the editor above it.
    pub include: bool,
}

/// The units of a map, in source order.
pub fn units(map: &FlowMap) -> Vec<Unit> {
    let mut out: Vec<Unit> = Vec::new();
    for (i, block) in map.blocks.iter().enumerate() {
        let in_flow = block.regions.iter().any(|r| r.role == Role::Flow);
        let definition = block.kind().is_definition()
            || (!block.is_visible() && block.kind() != BlockKind::Include);
        let range = block.range();
        if !in_flow && definition {
            if let Some(last) = out.last_mut() {
                if last.chip && last.definitions && last.blocks.end == i {
                    last.blocks.end = i + 1;
                    last.range.end = range.end.max(last.range.end);
                    continue;
                }
            }
        }
        out.push(Unit {
            blocks: i..i + 1,
            range,
            chip: !in_flow,
            definitions: !in_flow && definition,
            include: block.kind() == BlockKind::Include,
        });
    }
    out
}

/// The unit whose range holds `offset` (ends included); between two units the one after it,
/// past the last the last one.
pub fn unit_at(units: &[Unit], offset: usize) -> Option<usize> {
    let after = units.partition_point(|u| u.range.end < offset);
    if after < units.len() {
        Some(after)
    } else {
        units.len().checked_sub(1)
    }
}

/// The units a window (in the map's text) covers: those it overlaps, or for an empty window
/// the one it touches.
pub fn covered(units: &[Unit], window: &Range<usize>) -> Vec<usize> {
    units
        .iter()
        .enumerate()
        .filter(|(_, u)| {
            if window.is_empty() {
                u.range.start <= window.start && window.start <= u.range.end
            } else {
                u.range.start < window.end && u.range.end > window.start
                    || (u.range.is_empty() && window.contains(&u.range.start))
            }
        })
        .map(|(i, _)| i)
        .collect()
}

/// After a compilation: the window an editor over `window` (caret at `caret`, both in the
/// map's text) should have, and the units it shows. `None` when it covers no unit (keep it
/// as it is).
///
/// One unit covered: the window widens to all of it. Several (typing split a paragraph, or
/// pasted a few): the one holding the caret stays open alone; with the caret between them,
/// all of them.
pub fn rewindow(
    units: &[Unit],
    window: &Range<usize>,
    caret: usize,
) -> Option<(Range<usize>, Vec<usize>)> {
    let cov = covered(units, window);
    let (first, last) = (*cov.first()?, *cov.last()?);
    if cov.len() > 1 {
        if let Some(&u) = cov
            .iter()
            .find(|&&u| units[u].range.start <= caret && caret <= units[u].range.end)
        {
            return Some((units[u].range.clone(), vec![u]));
        }
    }
    let start = window.start.min(units[first].range.start);
    let end = window.end.max(units[last].range.end);
    Some((start..end, cov))
}

/// A piece of a page in the plan, top to bottom.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// The slice `y0..y1` (points) of the page, given to `block` of `unit`.
    Band {
        unit: usize,
        block: usize,
        y0: f64,
        y1: f64,
    },
    /// A unit that drew nothing in the flow.
    Chip { unit: usize },
}

impl Item {
    pub fn unit(&self) -> usize {
        match self {
            Item::Band { unit, .. } | Item::Chip { unit } => *unit,
        }
    }
}

/// A page Flow shows.
#[derive(Clone, Debug, PartialEq)]
pub struct PlanPage {
    /// The page's index in the document; `None` for the blank sheet that holds the chips of
    /// a file with nothing typeset.
    pub page: Option<usize>,
    pub width: f64,
    pub height: f64,
    /// The text column (`x0..x1` in points), where the source frames and chips line up.
    pub column: (f64, f64),
    pub items: Vec<Item>,
}

/// A document cut into what Flow draws; see the module documentation.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub units: Vec<Unit>,
    /// The unit of each block.
    pub unit_of: Vec<usize>,
    pub pages: Vec<PlanPage>,
}

impl Plan {
    /// The plan of `map` shown on `pages` (index, width, height), in order.
    pub fn new(map: &FlowMap, pages: &[(usize, f64, f64)]) -> Plan {
        let units = units(map);
        let mut unit_of = vec![0; map.blocks.len()];
        for (u, unit) in units.iter().enumerate() {
            for b in unit.blocks.clone() {
                unit_of[b] = u;
            }
        }
        let mut out: Vec<PlanPage> = pages
            .iter()
            .map(|&(page, width, height)| {
                let mut items: Vec<Item> = map
                    .bands(page)
                    .into_iter()
                    .map(|b| Item::Band {
                        unit: unit_of[b.block],
                        block: b.block,
                        y0: b.y0,
                        y1: b.y1,
                    })
                    .collect();
                crop(map, page, height, &mut items);
                PlanPage {
                    page: Some(page),
                    width,
                    height,
                    column: column(map, page, width),
                    items,
                }
            })
            .collect();
        if out.is_empty() {
            let (width, height) = map
                .pages
                .first()
                .map_or((595.28, 0.), |p| (p.width, p.height.min(0.)));
            out.push(PlanPage {
                page: None,
                width,
                height,
                column: (width * 0.12, width * 0.88),
                items: Vec::new(),
            });
        }

        // Where each typeset unit first shows.
        let mut first: Vec<Option<(usize, usize)>> = vec![None; units.len()];
        for (p, page) in out.iter().enumerate() {
            for (i, item) in page.items.iter().enumerate() {
                let slot = &mut first[item.unit()];
                if slot.is_none() {
                    *slot = Some((p, i));
                }
            }
        }
        // Each chip goes before the next unit that shows, else at the very end.
        let mut inserts: Vec<(usize, usize, usize)> = Vec::new();
        let mut next: Option<(usize, usize)> = None;
        for u in (0..units.len()).rev() {
            if units[u].chip {
                let at = next.unwrap_or_else(|| {
                    let last = out.len() - 1;
                    (last, out[last].items.len())
                });
                inserts.push((at.0, at.1, u));
            } else if let Some(at) = first[u] {
                next = Some(match next {
                    Some(n) if n < at => n,
                    _ => at,
                });
            }
        }
        // Back to front, so that indices stay good; chips at one place keep source order.
        inserts.sort_by_key(|&(p, i, u)| std::cmp::Reverse((p, i, u)));
        for (p, i, unit) in inserts {
            out[p].items.insert(i, Item::Chip { unit });
        }
        Plan {
            units,
            unit_of,
            pages: out,
        }
    }

    /// Where `unit` first shows: page slot and item index.
    pub fn place_of(&self, unit: usize) -> Option<(usize, usize)> {
        self.pages.iter().enumerate().find_map(|(p, page)| {
            page.items
                .iter()
                .position(|i| i.unit() == unit)
                .map(|i| (p, i))
        })
    }
}

/// Above or below the file's own content, this much (points) of a page is taken to be
/// another file's: a chapter that does not start on a page of its own.
const CROP_BEYOND: f64 = 160.;
/// The margin left above and below the file's content when a page is cropped.
const CROP_MARGIN: f64 = 36.;

/// Cuts the first and last band of a page back to the file's own content when far more of
/// the page lies beyond it than a page margin: what is there belongs to the files typeset
/// before and after this one (`FlowMap::bands` reaches the page's edges).
fn crop(map: &FlowMap, page: usize, height: f64, items: &mut [Item]) {
    let mut top = f64::INFINITY;
    let mut bottom = f64::NEG_INFINITY;
    for r in map
        .blocks
        .iter()
        .flat_map(|b| b.regions.iter())
        .filter(|r| r.page == page && r.role == Role::Flow)
    {
        top = top.min(r.rect.y0);
        bottom = bottom.max(r.rect.y1);
    }
    if !top.is_finite() {
        return;
    }
    if top > CROP_BEYOND {
        if let Some(Item::Band { y0, y1, .. }) = items.first_mut() {
            *y0 = (top - CROP_MARGIN).min(*y1);
        }
    }
    if height - bottom > CROP_BEYOND {
        if let Some(Item::Band { y0, y1, .. }) = items.last_mut() {
            *y1 = (bottom + CROP_MARGIN).max(*y0);
        }
    }
}

/// The text column of a page: the horizontal extent of what flows on it.
fn column(map: &FlowMap, page: usize, width: f64) -> (f64, f64) {
    let mut x0 = f64::INFINITY;
    let mut x1 = f64::NEG_INFINITY;
    for r in map
        .blocks
        .iter()
        .flat_map(|b| b.regions.iter())
        .filter(|r| r.page == page && r.role == Role::Flow)
    {
        x0 = x0.min(r.rect.x0);
        x1 = x1.max(r.rect.x1);
    }
    if x0.is_finite() && x1 > x0 {
        // Regions hug their glyphs: a page of short lines (or a ragged one) does not reach
        // the right margin. That margin is taken to mirror the left one, unless the text goes
        // further (margins that differ by side): the column then ends at the widest line.
        let x0 = x0.max(0.);
        let mirrored = width - x0;
        (x0, mirrored.max(x1).min(width))
    } else {
        (width * 0.12, width * 0.88)
    }
}

/// Which units are open, and where the editor goes when none of their items is in the plan.
#[derive(Clone, Debug, PartialEq)]
pub struct Opening {
    pub units: Vec<usize>,
    /// Page slot and item index of the plan.
    pub fallback: (usize, usize),
}

/// What a piece of the desk is.
#[derive(Clone, Debug, PartialEq)]
pub enum PieceKind {
    /// A typeset band, see [`Item::Band`].
    Band {
        unit: usize,
        block: usize,
        y0: f64,
        y1: f64,
    },
    Chip {
        unit: usize,
    },
    /// The open units' source frame.
    Editor,
    /// Where an open unit's typesetting continues on a later page than the frame's: a slim
    /// strip that says so, in place of the bands taken out.
    Continued,
}

/// A piece placed on the desk.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub kind: PieceKind,
    /// Index into [`Layout::sheets`].
    pub sheet: usize,
    /// Top and height in logical pixels on the desk.
    pub y: f32,
    pub h: f32,
}

/// A page placed on the desk.
#[derive(Clone, Debug, PartialEq)]
pub struct Sheet {
    /// Index into [`Plan::pages`].
    pub slot: usize,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Its pieces, a range of [`Layout::pieces`].
    pub pieces: Range<usize>,
}

/// Sizes the layout needs besides the plan.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sizes {
    pub px_per_pt: f32,
    pub viewport_width: f32,
    pub margins: Margins,
    /// A chip's strip.
    pub chip: f32,
    /// The editor's piece, as last measured.
    pub editor: f32,
}

/// Everything on the desk; see the module documentation.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub px_per_pt: f32,
    pub sheets: Vec<Sheet>,
    pub pieces: Vec<Piece>,
    pub width: f32,
    pub height: f32,
}

impl Layout {
    pub fn new(plan: &Plan, open: Option<&Opening>, sizes: Sizes) -> Layout {
        let ppp = sizes.px_per_pt;
        let m = sizes.margins;
        let widest = plan
            .pages
            .iter()
            .map(|p| p.width as f32 * ppp)
            .fold(0., f32::max);
        let width = sizes.viewport_width.max(widest + 2. * m.pad_x);
        let is_open = |u: usize| open.is_some_and(|o| o.units.contains(&u));
        // Where the editor stands: before the first item of an open unit or, when there is
        // none, at the fallback (clamped into the plan).
        let shown = plan
            .pages
            .iter()
            .any(|p| p.items.iter().any(|i| is_open(i.unit())));
        let fallback = open.filter(|_| !shown).map(|o| {
            let slot = o.fallback.0.min(plan.pages.len().saturating_sub(1));
            let len = plan.pages.get(slot).map_or(0, |p| p.items.len());
            (slot, o.fallback.1.min(len))
        });
        let mut editor_placed = false;
        let mut sheets = Vec::with_capacity(plan.pages.len());
        let mut pieces = Vec::new();
        let mut y = m.pad_y;
        for (slot, page) in plan.pages.iter().enumerate() {
            let w = page.width as f32 * ppp;
            let top = y.round();
            let start = pieces.len();
            let mut at = top;
            let sheet = sheets.len();
            let mut push = |kind: PieceKind, h: f32, pieces: &mut Vec<Piece>| {
                pieces.push(Piece {
                    kind,
                    sheet,
                    y: at,
                    h,
                });
                at += h;
            };
            for (i, item) in page.items.iter().enumerate() {
                let here = if shown {
                    is_open(item.unit())
                } else {
                    fallback == Some((slot, i))
                };
                if here && !editor_placed {
                    editor_placed = true;
                    push(PieceKind::Editor, sizes.editor, &mut pieces);
                }
                if is_open(item.unit()) && !plan.units[item.unit()].include {
                    // A block running over onto this page from the frame's page: one strip in
                    // place of its bands here, so that the page does not start mid-air.
                    let editor_here = pieces[start..]
                        .iter()
                        .any(|p| matches!(p.kind, PieceKind::Editor | PieceKind::Continued));
                    if editor_placed && !editor_here {
                        push(PieceKind::Continued, sizes.chip, &mut pieces);
                    }
                    continue;
                }
                match *item {
                    Item::Band {
                        unit,
                        block,
                        y0,
                        y1,
                    } => {
                        let h = (y1 as f32 * ppp).round() - (y0 as f32 * ppp).round();
                        push(
                            PieceKind::Band {
                                unit,
                                block,
                                y0,
                                y1,
                            },
                            h.max(0.),
                            &mut pieces,
                        );
                    }
                    Item::Chip { unit } => push(PieceKind::Chip { unit }, sizes.chip, &mut pieces),
                }
            }
            if !editor_placed && fallback == Some((slot, page.items.len())) {
                editor_placed = true;
                push(PieceKind::Editor, sizes.editor, &mut pieces);
            }
            // A page with nothing on it (an empty file) is still a strip to click.
            let h = (at - top).max(if page.items.is_empty() {
                sizes.chip
            } else {
                0.
            });
            sheets.push(Sheet {
                slot,
                x: ((width - w) / 2.).round(),
                y: top,
                w,
                h,
                pieces: start..pieces.len(),
            });
            y = top + h + m.gap;
        }
        let height = if sheets.is_empty() {
            2. * m.pad_y
        } else {
            y - m.gap + m.pad_y
        };
        Layout {
            px_per_pt: ppp,
            sheets,
            pieces,
            width,
            height,
        }
    }

    /// The pieces any part of which lies between `top` and `bottom`.
    pub fn visible(&self, top: f32, bottom: f32) -> Range<usize> {
        let start = self.pieces.partition_point(|p| p.y + p.h <= top);
        let end = self.pieces.partition_point(|p| p.y < bottom);
        start..end.max(start)
    }

    /// The piece under a desk point, if the point is on a sheet.
    pub fn piece_at(&self, x: f32, y: f32) -> Option<usize> {
        let i = self.pieces.partition_point(|p| p.y + p.h <= y);
        let piece = self.pieces.get(i)?;
        let sheet = &self.sheets[piece.sheet];
        (piece.y <= y && x >= sheet.x && x < sheet.x + sheet.w).then_some(i)
    }

    /// A desk point on a band as a point of its page, in points.
    pub fn on_page(&self, piece: &Piece, x: f32, y: f32) -> Option<(f64, f64)> {
        let PieceKind::Band { y0, .. } = piece.kind else {
            return None;
        };
        let sheet = &self.sheets[piece.sheet];
        let ppp = self.px_per_pt as f64;
        Some(((x - sheet.x) as f64 / ppp, y0 + (y - piece.y) as f64 / ppp))
    }

    /// The editor's piece.
    pub fn editor(&self) -> Option<&Piece> {
        self.pieces
            .iter()
            .find(|p| matches!(p.kind, PieceKind::Editor))
    }

    /// The first piece of `unit`.
    pub fn first_of(&self, unit: usize) -> Option<&Piece> {
        self.pieces.iter().find(|p| match p.kind {
            PieceKind::Band { unit: u, .. } | PieceKind::Chip { unit: u } => u == unit,
            PieceKind::Editor | PieceKind::Continued => false,
        })
    }
}

/// The bitmaps (`y0..y1` in points) a band `y0..y1` is drawn from at `scale` pixels per
/// point, those overlapping `from..to`: steps of at most [`BAND_PIXELS`] counted from the
/// band's top, so that a band that only moved asks for the same content again.
pub fn sub_bands(y0: f64, y1: f64, scale: f32, from: f64, to: f64) -> Vec<(usize, f64, f64)> {
    let step = BAND_PIXELS / (scale as f64).max(0.01);
    let mut out = Vec::new();
    let first = ((from - y0).max(0.) / step).floor() as usize;
    let mut k = first;
    loop {
        let a = y0 + k as f64 * step;
        if a >= y1 || a >= to {
            break;
        }
        out.push((k, a, (a + step).min(y1)));
        k += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use tyde_flow::{Block, PageSize, Rect, Region, SourceBlock, Via};

    fn block(
        index: usize,
        kind: BlockKind,
        range: Range<usize>,
        flow: Option<(f64, f64)>,
    ) -> Block {
        Block {
            index,
            source: SourceBlock {
                kind,
                range,
                callee: None,
                include: None,
                defines: None,
                label: None,
            },
            regions: flow
                .map(|(y0, y1)| Region {
                    page: 0,
                    role: Role::Flow,
                    rect: Rect {
                        x0: 50.,
                        y0,
                        x1: 400.,
                        y1,
                    },
                    items: 1,
                })
                .into_iter()
                .collect(),
            anchor: None,
            via: Via::default(),
            inferred: false,
            ambiguous: false,
        }
    }

    /// import, set | heading | paragraph | let | paragraph
    fn map() -> FlowMap {
        FlowMap {
            pages: vec![PageSize {
                width: 500.,
                height: 300.,
            }],
            blocks: vec![
                block(0, BlockKind::Import, 0..10, None),
                block(1, BlockKind::SetRule, 11..20, None),
                block(2, BlockKind::Heading, 22..30, Some((20., 40.))),
                block(3, BlockKind::Paragraph, 32..80, Some((50., 100.))),
                block(4, BlockKind::Let, 82..90, None),
                block(5, BlockKind::Paragraph, 92..120, Some((110., 160.))),
            ],
            unowned: Vec::new(),
            items: 0,
            foreign: 0,
        }
    }

    #[test]
    fn definitions_run_together_into_chips() {
        let u = units(&map());
        assert_eq!(u.len(), 5);
        assert_eq!(u[0].blocks, 0..2);
        assert_eq!(u[0].range, 0..20);
        assert!(u[0].chip && u[0].definitions);
        assert!(!u[1].chip);
        assert_eq!(u[3].blocks, 4..5);
        assert_eq!(unit_at(&u, 0), Some(0));
        assert_eq!(unit_at(&u, 21), Some(1));
        assert_eq!(unit_at(&u, 80), Some(2));
        assert_eq!(unit_at(&u, 81), Some(3));
        assert_eq!(unit_at(&u, 500), Some(4));
    }

    #[test]
    fn chips_stand_before_the_next_typeset_unit() {
        let plan = Plan::new(&map(), &[(0, 500., 300.)]);
        let kinds: Vec<_> = plan.pages[0]
            .items
            .iter()
            .map(|i| match i {
                Item::Band { unit, .. } => format!("b{unit}"),
                Item::Chip { unit } => format!("c{unit}"),
            })
            .collect();
        assert_eq!(kinds, ["c0", "b1", "b2", "c3", "b4"]);
        assert_eq!(plan.pages[0].column, (50., 450.));
        assert_eq!(plan.place_of(3), Some((0, 3)));
    }

    #[test]
    fn a_page_shared_with_other_files_is_cropped_to_this_ones() {
        let mut m = map();
        for b in &mut m.blocks {
            for r in &mut b.regions {
                r.rect.y0 += 400.;
                r.rect.y1 += 400.;
            }
        }
        m.pages[0].height = 1000.;
        let plan = Plan::new(&m, &[(0, 500., 1000.)]);
        let bands: Vec<(f64, f64)> = plan.pages[0]
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Band { y0, y1, .. } => Some((*y0, *y1)),
                _ => None,
            })
            .collect();
        assert_eq!(bands.first().map(|b| b.0), Some(420. - CROP_MARGIN));
        assert_eq!(bands.last().map(|b| b.1), Some(560. + CROP_MARGIN));
        // An ordinary page keeps its margins.
        let plan = Plan::new(&map(), &[(0, 500., 300.)]);
        assert!(matches!(plan.pages[0].items[1], Item::Band { y0, .. } if y0 == 0.));
    }

    #[test]
    fn a_file_without_output_gets_a_blank_sheet_of_chips() {
        let mut m = map();
        m.blocks.truncate(2);
        let plan = Plan::new(&m, &[]);
        assert_eq!(plan.pages.len(), 1);
        assert_eq!(plan.pages[0].page, None);
        assert_eq!(plan.pages[0].items, vec![Item::Chip { unit: 0 }]);
    }

    fn sizes(editor: f32) -> Sizes {
        Sizes {
            px_per_pt: 2.,
            viewport_width: 800.,
            margins: Margins {
                pad_x: 24.,
                pad_y: 28.,
                gap: 20.,
            },
            chip: 26.,
            editor,
        }
    }

    #[test]
    fn the_editor_replaces_the_open_units_bands() {
        let plan = Plan::new(&map(), &[(0, 500., 300.)]);
        let closed = Layout::new(&plan, None, sizes(0.));
        // c0 26, band of the heading 0..45 pt = 90 px, ...
        assert_eq!(closed.pieces[0].h, 26.);
        assert_eq!(closed.pieces[1].y, 28. + 26.);
        assert_eq!(closed.pieces[1].h, 90.);
        let total: f32 = closed.pieces.iter().map(|p| p.h).sum();
        assert_eq!(closed.sheets[0].h, total);
        assert_eq!(closed.height, 28. + total + 28.);

        let open = Opening {
            units: vec![2],
            fallback: (0, 2),
        };
        let l = Layout::new(&plan, Some(&open), sizes(120.));
        assert_eq!(l.pieces.len(), closed.pieces.len());
        assert_eq!(l.pieces[2].kind, PieceKind::Editor);
        assert_eq!(l.pieces[2].y, closed.pieces[2].y);
        assert_eq!(l.pieces[2].h, 120.);
        let shift = 120. - closed.pieces[2].h;
        assert_eq!(l.pieces[3].y, closed.pieces[3].y + shift);
        assert_eq!(l.editor().map(|p| p.y), Some(closed.pieces[2].y));

        // An include's line opens above what it typesets, which stays.
        let mut with_include = plan.clone();
        with_include.units[2].include = true;
        let l = Layout::new(&with_include, Some(&open), sizes(40.));
        assert_eq!(l.pieces.len(), closed.pieces.len() + 1);
        assert_eq!(l.pieces[2].kind, PieceKind::Editor);
        assert_eq!(l.pieces[3].kind, closed.pieces[2].kind);

        // Open units not in the plan any more: the editor stands at the fallback.
        let gone = Opening {
            units: vec![99],
            fallback: (0, 1),
        };
        let l = Layout::new(&plan, Some(&gone), sizes(50.));
        assert_eq!(l.pieces[1].kind, PieceKind::Editor);
        assert_eq!(l.pieces.len(), closed.pieces.len() + 1);
        let past = Opening {
            units: vec![],
            fallback: (7, 99),
        };
        let l = Layout::new(&plan, Some(&past), sizes(50.));
        assert_eq!(l.pieces.last().map(|p| &p.kind), Some(&PieceKind::Editor));
    }

    #[test]
    fn a_block_over_two_pages_opens_on_the_first_and_leaves_a_strip_on_the_second() {
        let mut m = map();
        // The paragraph (block 3) runs on onto a second page.
        m.pages.push(PageSize {
            width: 500.,
            height: 300.,
        });
        m.blocks[3].regions.push(Region {
            page: 1,
            role: Role::Flow,
            rect: Rect {
                x0: 50.,
                y0: 20.,
                x1: 400.,
                y1: 60.,
            },
            items: 1,
        });
        m.blocks[5].regions[0].page = 1;
        let plan = Plan::new(&m, &[(0, 500., 300.), (1, 500., 300.)]);
        let open = Opening {
            units: vec![2],
            fallback: (0, 2),
        };
        let l = Layout::new(&plan, Some(&open), sizes(80.));
        let kinds = |sheet: usize| -> Vec<&PieceKind> {
            l.pieces[l.sheets[sheet].pieces.clone()]
                .iter()
                .map(|p| &p.kind)
                .collect()
        };
        assert!(kinds(0).contains(&&PieceKind::Editor));
        assert!(!kinds(0).contains(&&PieceKind::Continued));
        let second = kinds(1);
        assert_eq!(second.first(), Some(&&PieceKind::Continued));
        assert_eq!(
            second
                .iter()
                .filter(|k| matches!(k, PieceKind::Band { unit: 2, .. }))
                .count(),
            0
        );
    }

    #[test]
    fn hits_and_visibility() {
        let plan = Plan::new(&map(), &[(0, 500., 300.)]);
        let l = Layout::new(&plan, None, sizes(0.));
        let sheet = &l.sheets[0];
        assert_eq!(sheet.w, 1000.);
        let p = l.piece_at(sheet.x + 10., l.pieces[2].y + 5.).unwrap();
        assert_eq!(p, 2);
        let (x, y) = l
            .on_page(&l.pieces[2], sheet.x + 100., l.pieces[2].y + 10.)
            .unwrap();
        assert_eq!(x, 50.);
        let PieceKind::Band { y0, .. } = l.pieces[2].kind else {
            panic!()
        };
        assert_eq!(y, y0 + 5.);
        assert_eq!(l.piece_at(sheet.x - 1., l.pieces[2].y + 5.), None);
        assert_eq!(l.piece_at(sheet.x + 1., 1.), None);
        assert_eq!(l.visible(0., 28.), 0..0);
        assert_eq!(l.visible(0., 60.), 0..2);
        assert_eq!(l.first_of(3).map(|p| p.h), Some(26.));
    }

    #[test]
    fn the_window_follows_the_blocks_after_a_compilation() {
        let u = units(&map());
        // Inside one paragraph: it widens to all of it.
        assert_eq!(rewindow(&u, &(40..50), 45), Some((32..80, vec![2])));
        // Typing split it: the caret's half stays open.
        assert_eq!(rewindow(&u, &(32..120), 100), Some((92..120, vec![4])));
        // The caret between the two: both.
        assert_eq!(rewindow(&u, &(32..120), 81), Some((32..120, vec![2, 3, 4])));
        // Nothing covered: keep.
        assert_eq!(rewindow(&[], &(3..4), 3), None);
        // An empty window touching a unit.
        assert_eq!(covered(&u, &(20..20)), vec![0]);
    }

    #[test]
    fn sub_bands_count_from_the_band_top() {
        // 1024 px at scale 4 is 256 pt.
        let s = sub_bands(100., 700., 4., 0., 1e9);
        assert_eq!(s, vec![(0, 100., 356.), (1, 356., 612.), (2, 612., 700.)]);
        let s = sub_bands(100., 700., 4., 400., 500.);
        assert_eq!(s, vec![(1, 356., 612.)]);
    }
}
