//! Measuring a cut, and turning it into bands.

use serde::Serialize;

use crate::map::{FlowMap, Role};

/// Two blocks whose flow regions share vertical space on a page.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Overlap {
    pub page: usize,
    pub first: usize,
    pub second: usize,
    /// Shared height in points.
    pub by: f64,
    /// The two regions do not overlap horizontally (columns, a grid): they sit next to each
    /// other rather than on top of each other.
    pub side_by_side: bool,
}

/// A block whose flow region starts above that of a block earlier in the source.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Disorder {
    pub page: usize,
    pub earlier: usize,
    pub later: usize,
}

/// How well the blocks of a [`FlowMap`] partition the document.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CutReport {
    pub pages: usize,
    pub blocks: usize,
    pub visible_blocks: usize,
    /// Blocks holding items assigned by frame order rather than provenance.
    pub inferred_blocks: usize,
    pub ambiguous_blocks: usize,
    pub items: usize,
    /// Items owned by a block; foreign items (see [`FlowMap::foreign`]) are neither owned nor
    /// unowned.
    pub owned_items: usize,
    /// Unowned items that are page furniture.
    pub unowned_artifacts: usize,
    /// Unowned items that are content.
    pub unowned_content: usize,
    pub displaced_regions: usize,
    pub overlaps: Vec<Overlap>,
    pub disorders: Vec<Disorder>,
    /// Largest vertical distance between consecutive flow regions on a page, in points.
    pub max_gap: f64,
    /// Every content item is owned, and flow regions neither overlap nor run against source
    /// order: the blocks can be stacked as bands.
    pub tiles: bool,
}

/// A horizontal slice of a page given to one block. The bands of a page tile it top to bottom.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Band {
    pub block: usize,
    pub y0: f64,
    pub y1: f64,
}

/// Vertical overlap below this many points is not counted: descenders and tight leading make
/// neighbouring line boxes touch.
const TOLERANCE: f64 = 2.0;

impl FlowMap {
    /// The block whose source range contains `offset`, or failing that the nearest one before.
    pub fn block_at_offset(&self, offset: usize) -> Option<usize> {
        let i = self
            .blocks
            .partition_point(|b| b.source.range.start <= offset);
        i.checked_sub(1)
    }

    /// The block whose band on `page` contains `y`.
    pub fn block_at_y(&self, page: usize, y: f64) -> Option<usize> {
        self.bands(page)
            .into_iter()
            .find(|b| b.y0 <= y && y < b.y1)
            .map(|b| b.block)
    }

    /// Flow regions of a page as (block, y0, y1, x0, x1), top to bottom.
    fn flow(&self, page: usize) -> Vec<(usize, f64, f64, f64, f64)> {
        let mut flow: Vec<_> = self
            .blocks
            .iter()
            .flat_map(|b| {
                b.regions
                    .iter()
                    .filter(move |r| r.page == page && r.role == Role::Flow)
                    .map(move |r| (b.index, r.rect.y0, r.rect.y1, r.rect.x0, r.rect.x1))
            })
            .collect();
        flow.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        flow
    }

    /// Bands for a page: each block's flow region extended to meet its neighbours halfway, the
    /// first reaching the top of the page and the last its bottom. Meaningful when
    /// [`CutReport::tiles`] holds; with overlaps, a band is cut short where the next begins.
    pub fn bands(&self, page: usize) -> Vec<Band> {
        let Some(size) = self.pages.get(page) else {
            return Vec::new();
        };
        let flow = self.flow(page);
        let mut bands: Vec<Band> = Vec::with_capacity(flow.len());
        for (i, &(block, _, y1, ..)) in flow.iter().enumerate() {
            let top = match bands.last() {
                Some(prev) => prev.y1,
                None => 0.0,
            };
            let bottom = match flow.get(i + 1) {
                Some(&(_, next_y0, ..)) => ((y1 + next_y0) / 2.0).clamp(top, size.height),
                None => size.height,
            };
            bands.push(Band {
                block,
                y0: top,
                y1: bottom,
            });
        }
        bands
    }

    /// Measures the cut.
    pub fn report(&self) -> CutReport {
        let mut overlaps = Vec::new();
        let mut disorders = Vec::new();
        let mut max_gap: f64 = 0.0;

        for page in 0..self.pages.len() {
            let flow = self.flow(page);
            for (i, a) in flow.iter().enumerate() {
                for b in &flow[i + 1..] {
                    if b.1 >= a.2 - TOLERANCE {
                        // Sorted by top edge, but an earlier tall region may still reach
                        // further down than this one, so keep scanning.
                        continue;
                    }
                    let by = a.2.min(b.2) - b.1;
                    if by > TOLERANCE {
                        let (first, second) = if a.0 < b.0 { (a.0, b.0) } else { (b.0, a.0) };
                        overlaps.push(Overlap {
                            page,
                            first,
                            second,
                            by,
                            side_by_side: a.4 <= b.3 || b.4 <= a.3,
                        });
                    }
                }
            }
            let mut reach = f64::NEG_INFINITY;
            for pair in flow.windows(2) {
                reach = reach.max(pair[0].2);
                max_gap = max_gap.max(pair[1].1 - reach);
                if pair[1].0 < pair[0].0 {
                    disorders.push(Disorder {
                        page,
                        earlier: pair[1].0,
                        later: pair[0].0,
                    });
                }
            }
        }

        let unowned_artifacts = self.unowned.iter().filter(|u| u.artifact).count();
        let unowned_content = self.unowned.len() - unowned_artifacts;
        CutReport {
            pages: self.pages.len(),
            blocks: self.blocks.len(),
            visible_blocks: self.blocks.iter().filter(|b| b.is_visible()).count(),
            inferred_blocks: self.blocks.iter().filter(|b| b.inferred).count(),
            ambiguous_blocks: self.blocks.iter().filter(|b| b.ambiguous).count(),
            items: self.items,
            owned_items: self.items - self.unowned.len() - self.foreign,
            unowned_artifacts,
            unowned_content,
            displaced_regions: self
                .blocks
                .iter()
                .flat_map(|b| &b.regions)
                .filter(|r| r.role == Role::Displaced)
                .count(),
            tiles: overlaps.is_empty() && disorders.is_empty() && unowned_content == 0,
            overlaps,
            disorders,
            max_gap,
        }
    }
}
