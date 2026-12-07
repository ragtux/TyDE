//! Walking page frames: collecting their leaves with the context needed to find each one's
//! source block, and dumping them for inspection.

use std::collections::HashMap;
use std::fmt::Write;

use serde::Serialize;
use typst::introspection::{Location, Tag};
use typst::layout::{Abs, Frame, FrameItem, Point, Transform};
use typst::syntax::Span;
use typst::text::TextItem;
use typst::{World, WorldExt};
use typst_layout::PagedDocument;

/// A human-readable dump of every page's frame tree with resolved spans. For debugging.
pub fn dump_frames(world: &dyn World, document: &PagedDocument) -> String {
    let mut out = String::new();
    for (i, page) in document.pages().iter().enumerate() {
        let _ = writeln!(out, "page {} {:?}", i + 1, page.frame.size());
        dump_frame(world, &page.frame, 1, &mut out);
    }
    out
}

fn show_span(world: &dyn World, span: Span) -> String {
    match span.id() {
        None => "detached".into(),
        Some(id) => match world.range(span) {
            Some(r) => format!("{}:{}..{}", id.vpath().get_without_slash(), r.start, r.end),
            None => format!("{}:?", id.vpath().get_without_slash()),
        },
    }
}

fn dump_frame(world: &dyn World, frame: &Frame, depth: usize, out: &mut String) {
    let pad = "  ".repeat(depth);
    for (pos, item) in frame.items() {
        let at = format!("({:.1},{:.1})", pos.x.to_pt(), pos.y.to_pt());
        match item {
            FrameItem::Group(g) => {
                let _ = writeln!(
                    out,
                    "{pad}group {at} {:.1}x{:.1} kind={:?}{}{}{}",
                    g.frame.width().to_pt(),
                    g.frame.height().to_pt(),
                    g.frame.kind(),
                    if g.transform.is_identity() {
                        ""
                    } else {
                        " transformed"
                    },
                    if g.clip.is_some() { " clip" } else { "" },
                    match &g.parent {
                        Some(p) => format!(" parent={:?}", p.location),
                        None => String::new(),
                    },
                );
                dump_frame(world, &g.frame, depth + 1, out);
            }
            FrameItem::Text(t) => {
                let mut spans: Vec<String> = Vec::new();
                for g in &t.glyphs {
                    let s = format!("{}+{}", show_span(world, g.span.0), g.span.1);
                    let base = show_span(world, g.span.0);
                    if spans.last().map(|l: &String| l.starts_with(&base)) != Some(true) {
                        spans.push(s);
                    }
                }
                let _ = writeln!(out, "{pad}text {at} {:?} [{}]", t.text, spans.join(", "));
            }
            FrameItem::Shape(_, span) => {
                let _ = writeln!(out, "{pad}shape {at} [{}]", show_span(world, *span));
            }
            FrameItem::Image(_, size, span) => {
                let _ = writeln!(
                    out,
                    "{pad}image {at} {:.1}x{:.1} [{}]",
                    size.x.to_pt(),
                    size.y.to_pt(),
                    show_span(world, *span)
                );
            }
            FrameItem::Link(..) => {
                let _ = writeln!(out, "{pad}link {at}");
            }
            FrameItem::Tag(Tag::Start(elem, flags)) => {
                let _ = writeln!(
                    out,
                    "{pad}tag start {} {:?} [{}]{}",
                    elem.elem().name(),
                    elem.location().unwrap(),
                    show_span(world, elem.span()),
                    if flags.introspectable {
                        " introspectable"
                    } else {
                        ""
                    },
                );
            }
            FrameItem::Tag(Tag::End(loc, ..)) => {
                let _ = writeln!(out, "{pad}tag end {loc:?}");
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Collection
// ---------------------------------------------------------------------------------------------

/// An axis-aligned rectangle in page coordinates, in points, y down.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Rect {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl Rect {
    pub fn union(self, other: Rect) -> Rect {
        Rect {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }

    pub fn width(self) -> f64 {
        self.x1 - self.x0
    }

    pub fn height(self) -> f64 {
        self.y1 - self.y0
    }

    fn is_finite(self) -> bool {
        [self.x0, self.y0, self.x1, self.y1]
            .iter()
            .all(|v| v.is_finite())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ItemKind {
    Text,
    Shape,
    Image,
}

/// A leaf of the frame tree: a run of glyphs sharing one span, a shape or an image.
pub(crate) struct Item {
    pub page: usize,
    pub rect: Rect,
    pub kind: ItemKind,
    pub span: Span,
    /// Byte offset into the span's node (text only).
    pub offset: u16,
    /// Innermost open tag.
    pub tag: Option<usize>,
    /// Enclosing group.
    pub group: usize,
    /// The glyphs' text, for reporting.
    pub text: Option<String>,
}

/// An introspection tag that was open while items were emitted. Tags nest by time, not by
/// frame: one may open in one frame and close in another.
pub(crate) struct TagInfo {
    pub name: &'static str,
    pub span: Span,
    pub parent: Option<usize>,
    /// Where the tag sits: page index and y in points. For an element that is laid out
    /// elsewhere (a float), this is still its place in the flow.
    pub page: usize,
    pub y: f64,
    /// Stands for the logical parent of a group that is laid out away from it (a float, a
    /// footnote entry).
    pub displaced: bool,
}

pub(crate) struct GroupInfo {
    /// `None` for a page's root frame.
    pub parent: Option<usize>,
    pub displaced: bool,
}

pub(crate) struct Collected {
    pub items: Vec<Item>,
    pub tags: Vec<TagInfo>,
    pub groups: Vec<GroupInfo>,
}

struct Walker<'a> {
    out: Collected,
    open: Vec<(Option<Location>, usize)>,
    starts: &'a HashMap<Location, (&'static str, Span)>,
    page: usize,
}

pub(crate) fn collect(document: &PagedDocument) -> Collected {
    // A displaced group can precede its parent's tag in frame order (a float at the top of the
    // page), so every tag's span is needed up front.
    let mut starts = HashMap::new();
    for page in document.pages() {
        gather_starts(&page.frame, &mut starts);
    }

    let mut walker = Walker {
        out: Collected {
            items: Vec::new(),
            tags: Vec::new(),
            groups: Vec::new(),
        },
        open: Vec::new(),
        starts: &starts,
        page: 0,
    };
    for (i, page) in document.pages().iter().enumerate() {
        walker.page = i;
        walker.out.groups.push(GroupInfo {
            parent: None,
            displaced: false,
        });
        let root = walker.out.groups.len() - 1;
        walker.frame(&page.frame, Transform::identity(), root);
    }
    walker.out
}

fn gather_starts(frame: &Frame, starts: &mut HashMap<Location, (&'static str, Span)>) {
    for (_, item) in frame.items() {
        match item {
            FrameItem::Group(g) => gather_starts(&g.frame, starts),
            FrameItem::Tag(Tag::Start(elem, _)) => {
                if let Some(loc) = elem.location() {
                    starts.insert(loc, (elem.elem().name(), elem.span()));
                }
            }
            _ => {}
        }
    }
}

impl Walker<'_> {
    fn frame(&mut self, frame: &Frame, ts: Transform, group: usize) {
        for (pos, item) in frame.items() {
            let here = ts.pre_concat(Transform::translate(pos.x, pos.y));
            match item {
                FrameItem::Group(g) => {
                    let ts = here.pre_concat(g.transform);
                    self.out.groups.push(GroupInfo {
                        parent: Some(group),
                        displaced: g.parent.is_some(),
                    });
                    let id = self.out.groups.len() - 1;
                    match &g.parent {
                        Some(parent) => {
                            // Inside, only the logical parent counts as context, not whatever
                            // happens to be open where the group was physically placed.
                            let saved = std::mem::take(&mut self.open);
                            let (name, span) = self
                                .starts
                                .get(&parent.location)
                                .copied()
                                .unwrap_or(("displaced", Span::detached()));
                            self.out.tags.push(TagInfo {
                                name,
                                span,
                                parent: None,
                                page: self.page,
                                y: Point::zero().transform(ts).y.to_pt(),
                                displaced: true,
                            });
                            self.open.push((None, self.out.tags.len() - 1));
                            self.frame(&g.frame, ts, id);
                            self.open = saved;
                        }
                        None => self.frame(&g.frame, ts, id),
                    }
                }
                FrameItem::Text(text) => self.text(text, here, group),
                FrameItem::Shape(shape, span) => {
                    let b = shape.bbox(true);
                    self.push(ItemKind::Shape, here, b.min, b.max, *span, 0, group, None);
                }
                FrameItem::Image(_, size, span) => {
                    let max = Point::new(size.x, size.y);
                    self.push(
                        ItemKind::Image,
                        here,
                        Point::zero(),
                        max,
                        *span,
                        0,
                        group,
                        None,
                    );
                }
                FrameItem::Link(..) => {}
                FrameItem::Tag(Tag::Start(elem, _)) => {
                    self.out.tags.push(TagInfo {
                        name: elem.elem().name(),
                        span: elem.span(),
                        parent: self.open.last().map(|(_, id)| *id),
                        page: self.page,
                        y: Point::zero().transform(here).y.to_pt(),
                        displaced: false,
                    });
                    self.open.push((elem.location(), self.out.tags.len() - 1));
                }
                FrameItem::Tag(Tag::End(loc, ..)) => {
                    if let Some(i) = self.open.iter().rposition(|(l, _)| *l == Some(*loc)) {
                        self.open.remove(i);
                    }
                }
            }
        }
    }

    /// Splits a text item into runs of glyphs that share a span.
    fn text(&mut self, text: &TextItem, ts: Transform, group: usize) {
        let metrics = text.font.metrics();
        let top = -metrics.ascender.at(text.size);
        let bottom = -metrics.descender.at(text.size);

        let mut x = Abs::zero();
        let mut i = 0;
        while i < text.glyphs.len() {
            let first = &text.glyphs[i];
            let start_x = x;
            let mut j = i;
            while j < text.glyphs.len() && text.glyphs[j].span.0 == first.span.0 {
                x += text.glyphs[j].x_advance.at(text.size);
                j += 1;
            }
            let bytes = usize::from(first.range.start)..usize::from(text.glyphs[j - 1].range.end);
            // Glyph ranges follow visual order, which for RTL runs is reversed.
            let excerpt = text
                .text
                .get(bytes.start.min(bytes.end)..bytes.end.max(bytes.start))
                .unwrap_or(text.text.as_str())
                .to_string();
            self.push(
                ItemKind::Text,
                ts,
                Point::new(start_x, top),
                Point::new(x, bottom),
                first.span.0,
                first.span.1,
                group,
                Some(excerpt),
            );
            i = j;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        kind: ItemKind,
        ts: Transform,
        min: Point,
        max: Point,
        span: Span,
        offset: u16,
        group: usize,
        text: Option<String>,
    ) {
        let corners =
            [min, Point::new(max.x, min.y), max, Point::new(min.x, max.y)].map(|p| p.transform(ts));
        let xs = corners.map(|p| p.x.to_pt());
        let ys = corners.map(|p| p.y.to_pt());
        let rect = Rect {
            x0: xs.iter().copied().fold(f64::INFINITY, f64::min),
            y0: ys.iter().copied().fold(f64::INFINITY, f64::min),
            x1: xs.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            y1: ys.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        };
        if !rect.is_finite() {
            return;
        }
        self.out.items.push(Item {
            page: self.page,
            rect,
            kind,
            span,
            offset,
            tag: self.open.last().map(|(_, id)| *id),
            group,
            text,
        });
    }
}
