//! Turning pages and horizontal bands of pages into bitmaps.
//!
//! typst-render draws a whole [`Page`] and has no notion of a viewport, and Flow's endless page can
//! be thousands of points tall. A band is therefore drawn as a page of its own: a frame the size of
//! the band holding only those items of the original page that can reach into it, shifted up by
//! the band's top. Soft groups (the page body, paragraph lines) carry no meaning for drawing beyond
//! their offset, so they are flattened away and their surviving items are positioned relative to
//! the band directly. That makes the band's frame, and so its hash, depend only on what is drawn
//! inside the band and not on where the band sits on the page: when an edit pushes the rest of the
//! page down, the bands below that did not change look the same and their bitmaps are reused.
//! Positions in the band and its height are snapped to 1/1024 pt for this, so that the rounding
//! of `(y + d) - (y0 + d)` against `y - y0` does not make equal bands hash differently.
//!
//! Hard groups (boxes, blocks, headings) are kept as groups, as are clipped and transformed ones,
//! because they matter for gradients and clipping; hard and clipped groups are culled inside too.
//! The test whether an item reaches into a band is conservative: text counts from two font sizes
//! above its baseline to one below, and beyond that by its glyphs' bounding boxes (stretched
//! delimiters and big operators reach much further); shapes by their stroked bounding box, groups
//! with a rotation or scale by the bounding box of their transformed frame plus a margin.
//!
//! One deviation from drawing the whole page: a gradient set relative to the page itself (rather
//! than to a box) is drawn relative to the band. It is rare and confined to page backgrounds.

use std::sync::atomic::{AtomicU64, Ordering};

use typst::foundations::Content;
use typst::layout::{Abs, Frame, FrameItem, GroupItem, Point, Ratio, Sides, Size};
use typst::utils::Scalar;
use typst_layout::Page;

/// A rendered page or band: 8-bit BGRA, straight (not premultiplied) alpha, rows top to bottom,
/// tightly packed (stride `4 * width` bytes). This is the layout a gpui `RenderImage` holds.
pub struct Bitmap {
    width: u32,
    height: u32,
    scale: f32,
    bgra: Vec<u8>,
    id: u64,
}

impl Bitmap {
    /// Width in pixels: the width in points times the scale, rounded, at least 1.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Height in pixels: the height in points times the scale, rounded, at least 1.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Pixels per point this was rendered at.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// The pixels, `4 * width * height` bytes, see [`Bitmap`].
    pub fn bgra(&self) -> &[u8] {
        &self.bgra
    }

    /// A number unique to this bitmap within the process, for keying a texture cache: two
    /// bitmaps with the same id have the same pixels.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Memory held by the pixels.
    pub fn byte_len(&self) -> usize {
        self.bgra.len()
    }

    /// The colour at a pixel as straight-alpha BGRA.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let at = 4 * (y as usize * self.width as usize + x as usize);
        [
            self.bgra[at],
            self.bgra[at + 1],
            self.bgra[at + 2],
            self.bgra[at + 3],
        ]
    }

    /// Whether every pixel has the same colour (a blank page or band).
    pub fn is_uniform(&self) -> bool {
        let first = &self.bgra[..4];
        self.bgra.chunks_exact(4).all(|p| p == first)
    }

    fn from_rgba_premultiplied(width: u32, height: u32, scale: f32, mut data: Vec<u8>) -> Self {
        for px in data.chunks_exact_mut(4) {
            let a = px[3];
            match a {
                255 => px.swap(0, 2),
                0 => px[..3].fill(0),
                _ => {
                    let un = |c: u8| ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
                    let (r, g, b) = (un(px[0]), un(px[1]), un(px[2]));
                    px[0] = b;
                    px[1] = g;
                    px[2] = r;
                }
            }
        }
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            width,
            height,
            scale,
            bgra: data,
            id: NEXT.fetch_add(1, Ordering::Relaxed),
        }
    }
}

impl std::fmt::Debug for Bitmap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bitmap")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("scale", &self.scale)
            .field("id", &self.id)
            .finish()
    }
}

/// Valid scales: positive and small enough that a page stays a sane size.
pub(crate) fn clamp_scale(scale: f32) -> f32 {
    if scale.is_finite() {
        scale.clamp(0.01, 16.0)
    } else {
        1.0
    }
}

/// Renders a page at `scale` pixels per point.
pub(crate) fn render(page: &Page, scale: f32) -> Bitmap {
    let options = typst_render::RenderOptions {
        pixel_per_pt: Scalar::new(scale as f64),
        render_bleed: false,
    };
    let pixmap = typst_render::render(page, &options);
    let (width, height) = (pixmap.width(), pixmap.height());
    Bitmap::from_rgba_premultiplied(width, height, scale, pixmap.take())
}

/// The band `y0..y1` (points, already clamped to the page) of a page as a page of its own, see the
/// module documentation.
pub(crate) fn band_page(page: &Page, y0: f64, y1: f64) -> Page {
    let height = snap(Abs::pt(y1 - y0));
    let mut frame = Frame::hard(Size::new(page.frame.width(), height));
    cull_into(
        &mut frame,
        &page.frame,
        Point::with_y(Abs::pt(-y0)),
        Abs::zero(),
        height,
    );
    Page {
        frame,
        bleed: Sides::splat(Abs::zero()),
        fill: page.fill.clone(),
        numbering: None,
        supplement: Content::empty(),
        number: page.number,
    }
}

/// Rounds to 1/1024 pt, far below a device pixel.
fn snap(v: Abs) -> Abs {
    Abs::pt((v.to_pt() * 1024.0).round() / 1024.0)
}

/// Antialiasing reaches a little beyond an item's geometry, in points.
const MARGIN: f64 = 1.0;

/// Text whose baseline is further than this many font sizes from a band is taken not to reach
/// it, whatever its glyphs: no glyph of a font is that tall.
const NEAR: f64 = 16.0;

/// Whether any glyph of `text` (its baseline at `baseline`) reaches into the band by its
/// outline's bounding box. Text is culled by a generous guess first (two font sizes above the
/// baseline, one below); this is for what goes further: stretched delimiters around a tall
/// matrix, big operators, stacked accents. A glyph without an outline (a bitmap) counts by the
/// font's ascender and descender.
fn text_reaches(
    text: &typst::text::TextItem,
    baseline: Abs,
    reaches: &impl Fn(Abs, Abs) -> bool,
) -> bool {
    let font = &text.font;
    let face = font.ttf();
    let upem = font.units_per_em();
    let metrics = font.metrics();
    let mut pen = 0.0;
    for glyph in &text.glyphs {
        let lift = pen + glyph.y_offset.get();
        pen += glyph.y_advance.get();
        let (low, high) = match face.glyph_bounding_box(ttf_parser::GlyphId(glyph.id)) {
            Some(b) => (b.y_min as f64 / upem, b.y_max as f64 / upem),
            None => (metrics.descender.get(), metrics.ascender.get()),
        };
        // Em units, y up, to points on the page, y down.
        let top = baseline - text.size * (lift + high);
        let bottom = baseline - text.size * (lift + low);
        if reaches(top, bottom) {
            return true;
        }
    }
    false
}

/// Copies into `out` the items of `frame`, placed with its origin at `offset` in `out`, that may
/// draw into `lo..hi` (in `out`'s coordinates), flattening soft untransformed groups.
fn cull_into(out: &mut Frame, frame: &Frame, offset: Point, lo: Abs, hi: Abs) {
    let margin = Abs::pt(MARGIN);
    let reaches = |top: Abs, bottom: Abs| bottom >= lo - margin && top <= hi + margin;
    for (pos, item) in frame.items() {
        let at = Point::new(snap(offset.x + pos.x), snap(offset.y + pos.y));
        match item {
            FrameItem::Group(group) => {
                let t = group.transform;
                let translation = t.sx == Ratio::one()
                    && t.sy == Ratio::one()
                    && t.kx.is_zero()
                    && t.ky.is_zero();
                if !translation {
                    // Rotated or scaled: keep it whole if its transformed frame comes near.
                    let size = group.frame.size();
                    let ys = [
                        Point::zero(),
                        Point::with_x(size.x),
                        Point::with_y(size.y),
                        Point::new(size.x, size.y),
                    ]
                    .map(|p| p.transform(t).y);
                    let top = ys.iter().copied().fold(Abs::inf(), Abs::min);
                    let bottom = ys.iter().copied().fold(-Abs::inf(), Abs::max);
                    let slack = Abs::pt(50.0);
                    if reaches(at.y + top - slack, at.y + bottom + slack) {
                        out.push(at, item.clone());
                    }
                    continue;
                }
                let origin = at + Point::new(t.tx, t.ty);
                if group.frame.kind().is_soft() && group.clip.is_none() {
                    cull_into(out, &group.frame, origin, lo, hi);
                    continue;
                }
                if group.clip.is_some() && !reaches(origin.y, origin.y + group.frame.height()) {
                    continue;
                }
                let mut inner = Frame::new(group.frame.size(), group.frame.kind());
                if group.frame.has_baseline() {
                    inner.set_baseline(group.frame.baseline());
                }
                cull_into(
                    &mut inner,
                    &group.frame,
                    Point::zero(),
                    lo - origin.y,
                    hi - origin.y,
                );
                if !inner.is_empty() {
                    out.push(
                        at,
                        FrameItem::Group(GroupItem {
                            frame: inner,
                            transform: group.transform,
                            clip: group.clip.clone(),
                            label: None,
                            parent: None,
                        }),
                    );
                }
            }
            FrameItem::Text(text) => {
                // Most text reaches no further than this; a tall glyph (a stretched bracket, a
                // big operator) is measured, if it is anywhere near.
                if reaches(at.y - text.size * 2.0, at.y + text.size)
                    || (reaches(at.y - text.size * NEAR, at.y + text.size * NEAR)
                        && text_reaches(text, at.y, &reaches))
                {
                    out.push(at, item.clone());
                }
            }
            FrameItem::Shape(shape, _) => {
                let bbox = shape.bbox(true);
                if reaches(at.y + bbox.min.y, at.y + bbox.max.y) {
                    out.push(at, item.clone());
                }
            }
            FrameItem::Image(_, size, _) => {
                if reaches(at.y, at.y + size.y) {
                    out.push(at, item.clone());
                }
            }
            // Neither is drawn.
            FrameItem::Link(..) | FrameItem::Tag(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn premultiplied_rgba_becomes_straight_bgra() {
        let data = vec![
            10, 20, 30, 255, // opaque: swapped
            0, 0, 0, 0, // transparent
            50, 25, 0, 128, // half: demultiplied
        ];
        let bitmap = Bitmap::from_rgba_premultiplied(3, 1, 1.0, data);
        assert_eq!(bitmap.pixel(0, 0), [30, 20, 10, 255]);
        assert_eq!(bitmap.pixel(1, 0), [0, 0, 0, 0]);
        assert_eq!(bitmap.pixel(2, 0), [0, 50, 100, 128]);
    }
}
