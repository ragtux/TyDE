//! The geometry of the Page view, free of gpui: where each page lies on the desk at a zoom,
//! which pages a viewport shows, the zoom steps, and how offsets move between a compiled
//! document's text and the live buffer.
//!
//! Units: page sizes come in typographic points; everything on the desk is in logical
//! pixels. At 100 % a point is 96/72 logical pixels, the size a page has on paper on a
//! 96 dpi screen, as PDF viewers count it. `px_per_pt` is that times the zoom factor.

use std::ops::Range;
use tyde_text::{Bias, Edit};

/// Logical pixels per point at 100 %.
pub const PT_TO_PX: f32 = 96. / 72.;

/// The zooms ctrl-= and ctrl-- step through, as factors of 100 %.
pub const ZOOM_STEPS: &[f32] = &[
    0.1, 0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0,
];
pub const MIN_ZOOM: f32 = 0.1;
pub const MAX_ZOOM: f32 = 5.0;

/// How big the pages are drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zoom {
    /// The widest page fills the desk's width.
    FitWidth,
    /// The largest page fits the desk whole.
    FitPage,
    /// A factor of 100 % (1.0 is true size).
    Fixed(f32),
}

/// The space around and between the pages, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Margins {
    pub pad_x: f32,
    pub pad_y: f32,
    pub gap: f32,
}

impl Zoom {
    /// The factor of 100 % this zoom comes to for pages of `max_page` (the widest width and
    /// the tallest height, in points) on a desk of `viewport` logical pixels.
    pub fn factor(self, max_page: (f64, f64), viewport: (f32, f32), margins: Margins) -> f32 {
        let (w, h) = (max_page.0 as f32 * PT_TO_PX, max_page.1 as f32 * PT_TO_PX);
        let fit_width = if w > 0. {
            (viewport.0 - 2. * margins.pad_x) / w
        } else {
            1.
        };
        let factor = match self {
            Zoom::Fixed(f) => f,
            Zoom::FitWidth => fit_width,
            Zoom::FitPage => {
                let fit_height = if h > 0. {
                    (viewport.1 - 2. * margins.pad_y) / h
                } else {
                    1.
                };
                fit_width.min(fit_height)
            }
        };
        if factor.is_finite() {
            factor.clamp(MIN_ZOOM, MAX_ZOOM)
        } else {
            1.
        }
    }

    /// What the status bar shows.
    pub fn label(self, factor: f32) -> String {
        match self {
            Zoom::FitWidth => "Fit width".into(),
            Zoom::FitPage => "Fit page".into(),
            Zoom::Fixed(_) => format!("{}%", (factor * 100.).round()),
        }
    }
}

/// The next step above `factor`.
pub fn step_in(factor: f32) -> f32 {
    ZOOM_STEPS
        .iter()
        .copied()
        .find(|s| *s > factor * 1.01)
        .unwrap_or(MAX_ZOOM)
}

/// The next step below `factor`.
pub fn step_out(factor: f32) -> f32 {
    ZOOM_STEPS
        .iter()
        .rev()
        .copied()
        .find(|s| *s < factor / 1.01)
        .unwrap_or(MIN_ZOOM)
}

/// A rectangle on the desk, in logical pixels from the top left of all the content.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

/// Every page placed on the desk: centred, one under the other.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub px_per_pt: f32,
    pub pages: Vec<Rect>,
    /// The size of all the content, at least the viewport's width.
    pub width: f32,
    pub height: f32,
}

impl Layout {
    /// Lays out pages of `sizes` (points) at `px_per_pt` on a desk `viewport_width` wide.
    pub fn new(
        sizes: impl IntoIterator<Item = (f64, f64)>,
        px_per_pt: f32,
        viewport_width: f32,
        margins: Margins,
    ) -> Layout {
        let sizes: Vec<(f32, f32)> = sizes
            .into_iter()
            .map(|(w, h)| (w as f32 * px_per_pt, h as f32 * px_per_pt))
            .collect();
        let widest = sizes.iter().map(|s| s.0).fold(0., f32::max);
        let width = viewport_width.max(widest + 2. * margins.pad_x);
        let mut y = margins.pad_y;
        let pages = sizes
            .iter()
            .map(|&(w, h)| {
                let rect = Rect {
                    x: ((width - w) / 2.).round(),
                    y: y.round(),
                    w,
                    h,
                };
                y += h + margins.gap;
                rect
            })
            .collect::<Vec<_>>();
        let height = if pages.is_empty() {
            2. * margins.pad_y
        } else {
            y - margins.gap + margins.pad_y
        };
        Layout {
            px_per_pt,
            pages,
            width,
            height,
        }
    }

    /// The pages any part of which lies between `top` and `bottom`.
    pub fn visible(&self, top: f32, bottom: f32) -> Range<usize> {
        let start = self.pages.partition_point(|p| p.bottom() <= top);
        let end = self.pages.partition_point(|p| p.y < bottom);
        start..end.max(start)
    }

    /// The page under a desk point and the point on it in points.
    pub fn page_at(&self, x: f32, y: f32) -> Option<(usize, f64, f64)> {
        let i = self.pages.partition_point(|p| p.bottom() <= y);
        let page = self.pages.get(i)?;
        page.contains(x, y).then(|| {
            (
                i,
                ((x - page.x) / self.px_per_pt) as f64,
                ((y - page.y) / self.px_per_pt) as f64,
            )
        })
    }

    /// A desk point as something that survives a change of zoom: the page at or above it,
    /// and the distance from that page's top left in points (negative in the margin above
    /// the first page). The horizontal part is from the centre of the content.
    pub fn anchor(&self, x: f32, y: f32) -> Anchor {
        let i = self.pages.partition_point(|p| p.y <= y).saturating_sub(1);
        let top = self.pages.get(i).map_or(0., |p| p.y);
        Anchor {
            page: i,
            dy: (y - top) / self.px_per_pt,
            dx: (x - self.width / 2.) / self.px_per_pt,
        }
    }

    /// Where an [`Anchor`] lies in this layout.
    pub fn place(&self, anchor: Anchor) -> (f32, f32) {
        let top = self.pages.get(anchor.page).map_or(0., |p| p.y);
        (
            self.width / 2. + anchor.dx * self.px_per_pt,
            top + anchor.dy * self.px_per_pt,
        )
    }

    /// A rectangle of a page in points, on the desk.
    pub fn on_desk(&self, page: usize, x0: f64, y0: f64, x1: f64, y1: f64) -> Option<Rect> {
        let p = self.pages.get(page)?;
        let s = self.px_per_pt as f64;
        Some(Rect {
            x: p.x + (x0 * s) as f32,
            y: p.y + (y0 * s) as f32,
            w: ((x1 - x0) * s) as f32,
            h: ((y1 - y0) * s) as f32,
        })
    }

    /// The page holding most of the band `top..bottom`: the one the status bar names.
    pub fn current_page(&self, top: f32, bottom: f32) -> Option<usize> {
        self.visible(top, bottom).max_by(|a, b| {
            let shown = |i: &usize| {
                let p = &self.pages[*i];
                p.bottom().min(bottom) - p.y.max(top)
            };
            shown(a).total_cmp(&shown(b))
        })
    }
}

/// See [`Layout::anchor`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    pub page: usize,
    pub dy: f32,
    pub dx: f32,
}

/// The scroll offset kept within the content: `0..=content - viewport`.
pub fn clamp_scroll(scroll: f32, content: f32, viewport: f32) -> f32 {
    scroll.min(content - viewport).max(0.)
}

/// The scroll offset that shows `y0..y1` with `margin` around it: unchanged when it already
/// does, else the band centred (or its top shown, when it is taller than the viewport).
pub fn reveal(scroll: f32, viewport: f32, y0: f32, y1: f32, margin: f32) -> f32 {
    if y0 >= scroll + margin && y1 <= scroll + viewport - margin {
        return scroll;
    }
    if y1 - y0 > viewport - 2. * margin {
        y0 - margin
    } else {
        (y0 + y1) / 2. - viewport / 2.
    }
}

/// Bitmaps taller than this many pixels are drawn in bands; see [`bands`].
pub const BAND_PIXELS: f32 = 1024.;

/// Whether a page of `w × h` points is better drawn in bands at `scale` pixels per point:
/// above this many pixels a whole-page bitmap costs too much memory and time.
pub fn use_bands(w: f64, h: f64, scale: f32) -> bool {
    let s = scale as f64;
    w * s * h * s > 8.0e6
}

/// The bands (`y0..y1` in points) of a page `height` points tall that overlap
/// `top..bottom` (points), on a fixed grid for `scale` so that each band is the same
/// request, and so the same cached bitmap, from frame to frame.
pub fn bands(height: f64, scale: f32, top: f64, bottom: f64) -> Vec<(f64, f64)> {
    let step = (BAND_PIXELS / scale.max(0.01)) as f64;
    let first = (top.max(0.) / step).floor() as usize;
    let mut out = Vec::new();
    let mut i = first;
    loop {
        let y0 = i as f64 * step;
        if y0 >= bottom.min(height) {
            break;
        }
        out.push((y0, (y0 + step).min(height)));
        i += 1;
    }
    out
}

/// `offset` in the text after `edits` (oldest first, each in the text the ones before left).
pub fn forward(offset: usize, edits: &[Edit]) -> usize {
    edits.iter().fold(offset, |o, e| e.map(o, Bias::Right))
}

/// `offset` of the text after `edits`, taken back to the text before them. An offset inside
/// inserted text goes to where the insertion was made.
pub fn back(offset: usize, edits: &[Edit]) -> usize {
    edits.iter().rev().fold(offset, |o, e| {
        let new_end = e.range.start + e.text.len();
        if o <= e.range.start {
            o
        } else if o >= new_end {
            o - e.text.len() + e.range.len()
        } else {
            e.range.start
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: Margins = Margins {
        pad_x: 24.,
        pad_y: 28.,
        gap: 20.,
    };
    const A4: (f64, f64) = (595.28, 841.89);

    #[test]
    fn steps_go_up_and_down_from_anywhere() {
        assert_eq!(step_in(1.0), 1.1);
        assert_eq!(step_out(1.0), 0.9);
        assert_eq!(step_in(1.17), 1.25);
        assert_eq!(step_out(1.17), 1.1);
        assert_eq!(step_in(MAX_ZOOM), MAX_ZOOM);
        assert_eq!(step_out(MIN_ZOOM), MIN_ZOOM);
    }

    #[test]
    fn fit_width_fills_the_desk_and_fit_page_shows_the_whole_page() {
        let f = Zoom::FitWidth.factor(A4, (800., 600.), M);
        let w = A4.0 as f32 * PT_TO_PX * f;
        assert!((w - (800. - 48.)).abs() < 0.01);
        let f = Zoom::FitPage.factor(A4, (800., 600.), M);
        let h = A4.1 as f32 * PT_TO_PX * f;
        assert!((h - (600. - 56.)).abs() < 0.01);
        assert_eq!(Zoom::Fixed(9.).factor(A4, (800., 600.), M), MAX_ZOOM);
        assert_eq!(Zoom::FitWidth.label(1.3), "Fit width");
        assert_eq!(Zoom::Fixed(1.25).label(1.25), "125%");
    }

    #[test]
    fn pages_stack_centred_with_gaps() {
        let l = Layout::new([A4, A4, (300., 200.)], 1., 1000., M);
        assert_eq!(l.pages[0].y, 28.);
        assert_eq!(l.pages[1].y, (28. + 841.89 + 20_f32).round());
        assert_eq!(l.pages[2].x, 350.);
        assert!((l.height - (28. + 841.89 * 2. + 200. + 40. + 28.)).abs() < 0.01);
        // Wider than the viewport: the content widens, the margin stays.
        let l = Layout::new([A4], 2., 600., M);
        assert!((l.width - (1190.56 + 48.)).abs() < 0.01);
        assert_eq!(l.pages[0].x, 24.);
    }

    #[test]
    fn visible_pages_and_hits() {
        let l = Layout::new(vec![(100., 100.); 1000], 1., 200., M);
        // Page i spans 28 + 120 i .. 128 + 120 i.
        assert_eq!(l.visible(0., 27.), 0..0);
        assert_eq!(l.visible(0., 400.), 0..4);
        assert_eq!(l.visible(129., 140.), 1..1);
        assert_eq!(l.visible(129., 150.), 1..2);
        assert_eq!(l.visible(1e9, 2e9), 1000..1000);
        assert_eq!(l.page_at(60., 158.), Some((1, 10., 10.)));
        assert_eq!(l.page_at(60., 140.), None);
        assert_eq!(l.page_at(10., 158.), None);
        assert_eq!(l.current_page(100., 260.), Some(1));
    }

    #[test]
    fn an_anchor_stays_on_the_same_spot_of_the_page() {
        let a = Layout::new(vec![A4; 10], 1., 900., M);
        let b = Layout::new(vec![A4; 10], 2.5, 900., M);
        let (x, y) = (500., a.pages[3].y + 100.);
        let anchor = a.anchor(x, y);
        assert_eq!(anchor.page, 3);
        let (bx, by) = b.place(anchor);
        assert!((by - (b.pages[3].y + 250.)).abs() < 0.01);
        assert!((bx - (b.width / 2. + 50. * 2.5)).abs() < 0.01);
        // Above the first page.
        let anchor = a.anchor(0., 10.);
        assert_eq!(anchor.page, 0);
        assert!(anchor.dy < 0.);
    }

    #[test]
    fn scrolling_is_clamped_and_reveals_only_when_needed() {
        assert_eq!(clamp_scroll(-5., 1000., 300.), 0.);
        assert_eq!(clamp_scroll(900., 1000., 300.), 700.);
        assert_eq!(clamp_scroll(50., 200., 300.), 0.);
        assert_eq!(reveal(100., 300., 150., 160., 20.), 100.);
        assert_eq!(reveal(100., 300., 1000., 1010., 20.), 855.);
        assert_eq!(reveal(100., 300., 1000., 2000., 20.), 980.);
    }

    #[test]
    fn bands_tile_the_visible_part_on_a_fixed_grid() {
        // 1024 px at scale 8 is 128 pt.
        let b = bands(841.89, 8., 300., 500.);
        assert_eq!(b, vec![(256., 384.), (384., 512.)]);
        let b = bands(841.89, 8., 700., 2000.);
        assert_eq!(b.last(), Some(&(768., 841.89)));
        assert!(bands(841.89, 8., 900., 1000.).is_empty());
        assert!(use_bands(A4.0, A4.1, 6.));
        assert!(!use_bands(A4.0, A4.1, 2.));
    }

    #[test]
    fn offsets_move_through_edits_both_ways() {
        // "hello world" -> insert "big " at 6 -> delete "hello " (0..6).
        let edits = vec![Edit::new(6..6, "big "), Edit::new(0..6, "")];
        // "world" starts at 6 before, at 4 after.
        assert_eq!(forward(6, &edits), 4);
        assert_eq!(back(4, &edits), 6);
        // Inside the inserted text: back to the insertion point.
        assert_eq!(back(1, &edits), 6);
        assert_eq!(back(0, &edits), 0);
        assert_eq!(forward(11, &edits), 9);
        assert_eq!(back(9, &edits), 11);
        assert_eq!(forward(3, &[]), 3);
    }
}
