//! The editor's layout arithmetic, free of gpui: which rows are in view, how far to scroll
//! to show the caret, and a row's text as drawn (tabs expanded) with the way back to the
//! buffer's bytes. Sizes are plain `f32` logical pixels.

use std::ops::Range;
use tyde_text::wrap::grapheme_columns;
use unicode_segmentation::UnicodeSegmentation;

/// The rows a viewport `top..top + height` (relative to the first row's top) shows, of
/// `rows` rows each `line_height` tall; one row of overdraw at each end is not needed as
/// partly visible rows are included.
pub fn visible_rows(top: f32, height: f32, line_height: f32, rows: usize) -> Range<usize> {
    if rows == 0 || line_height <= 0. || height <= 0. {
        return 0..0;
    }
    let first = (top / line_height).floor().max(0.) as usize;
    let last = ((top + height) / line_height).ceil().max(0.) as usize;
    first.min(rows)..last.min(rows)
}

/// The scroll offset that shows the span `start..end` in a viewport `view` tall now
/// scrolled to `scroll`, keeping `margin` around it when there is room; unchanged when it
/// is already in view.
pub fn scroll_to_show(scroll: f32, start: f32, end: f32, view: f32, margin: f32) -> f32 {
    let margin = margin.min(((view - (end - start)) / 2.).max(0.));
    if start - margin < scroll {
        (start - margin).max(0.)
    } else if end + margin > scroll + view {
        (end + margin - view).max(0.)
    } else {
        scroll
    }
}

/// The furthest a content `content` tall scrolls in a viewport `view` tall.
pub fn max_scroll(content: f32, view: f32) -> f32 {
    (content - view).max(0.)
}

/// A row's text as it is shaped: tabs become spaces up to the next stop. Indices into
/// [`RowText::text`] are *display* bytes; [`RowText::to_display`] and
/// [`RowText::to_byte`] convert from and to bytes of the row in the buffer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RowText {
    pub text: String,
    /// Each tab: its byte in the row and how many spaces it became.
    tabs: Vec<(usize, usize)>,
}

impl RowText {
    /// `raw` (no line break in it) starting at display column `start_col` of its line.
    pub fn new(raw: &str, start_col: usize, tab: usize) -> RowText {
        if !raw.contains('\t') {
            return RowText {
                text: raw.to_string(),
                tabs: Vec::new(),
            };
        }
        let mut text = String::with_capacity(raw.len() + 8);
        let mut tabs = Vec::new();
        let mut col = start_col;
        for (i, g) in raw.grapheme_indices(true) {
            let w = grapheme_columns(g, col, tab);
            if g == "\t" {
                tabs.push((i, w));
                text.extend(std::iter::repeat_n(' ', w));
            } else {
                text.push_str(g);
            }
            col += w;
        }
        RowText { text, tabs }
    }

    /// The display index of byte `byte` of the row.
    /// Whether byte `byte` of the row starts a character (a run may be cut there).
    pub fn is_boundary(&self, byte: usize) -> bool {
        self.text.is_char_boundary(self.to_display(byte))
    }

    pub fn to_display(&self, byte: usize) -> usize {
        let mut extra = 0;
        for &(at, w) in &self.tabs {
            if at >= byte {
                break;
            }
            extra += w - 1;
        }
        byte + extra
    }

    /// The byte of the row at display index `display`; inside a tab's spaces, the tab's
    /// nearer edge.
    pub fn to_byte(&self, display: usize) -> usize {
        let mut extra = 0;
        for &(at, w) in &self.tabs {
            let start = at + extra;
            if display <= start {
                break;
            }
            if display < start + w {
                return if display - start <= w / 2 { at } else { at + 1 };
            }
            extra += w - 1;
        }
        display - extra
    }
}

/// Which row of a line holds `offset`, the line's rows starting at `starts` (absolute,
/// ascending): the last row starting at or before it. At a soft break the caret belongs to
/// the row the break starts.
pub fn row_of(starts: &[usize], offset: usize) -> usize {
    starts
        .partition_point(|&s| s <= offset)
        .saturating_sub(1)
        .min(starts.len().saturating_sub(1))
}

/// The bytes of row `row` of a line whose rows start at `starts` and whose shown text ends
/// at `end`.
pub fn row_range(starts: &[usize], row: usize, end: usize) -> Range<usize> {
    let start = starts.get(row).copied().unwrap_or(end);
    start..starts.get(row + 1).copied().unwrap_or(end)
}

/// The width in digits of the gutter's numbers for `lines` lines (at least two).
pub fn gutter_digits(lines: usize) -> usize {
    lines.max(1).to_string().len().max(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_in_view() {
        assert_eq!(visible_rows(0., 100., 20., 100), 0..5);
        assert_eq!(visible_rows(10., 100., 20., 100), 0..6);
        assert_eq!(visible_rows(1990., 100., 20., 100), 99..100);
        assert_eq!(visible_rows(0., 100., 20., 3), 0..3);
        assert_eq!(visible_rows(-50., 100., 20., 10), 0..3);
        assert_eq!(visible_rows(0., 0., 20., 10), 0..0);
    }

    #[test]
    fn scrolling_to_the_caret() {
        // In view: nothing moves.
        assert_eq!(scroll_to_show(0., 40., 60., 200., 20.), 0.);
        // Below: the view follows, the margin kept.
        assert_eq!(scroll_to_show(0., 300., 320., 200., 20.), 140.);
        // Above.
        assert_eq!(scroll_to_show(500., 300., 320., 200., 20.), 280.);
        // Never above the top.
        assert_eq!(scroll_to_show(500., 10., 30., 200., 20.), 0.);
        // A view too small for the margins still shows the span.
        assert_eq!(scroll_to_show(0., 100., 120., 30., 20.), 95.);
        assert_eq!(max_scroll(100., 300.), 0.);
        assert_eq!(max_scroll(500., 300.), 200.);
    }

    #[test]
    fn tabs_expand_and_map_back() {
        let r = RowText::new("a\tb", 0, 4);
        assert_eq!(r.text, "a   b");
        assert_eq!(r.to_display(0), 0);
        assert_eq!(r.to_display(1), 1);
        assert_eq!(r.to_display(2), 4);
        assert_eq!(r.to_display(3), 5);
        assert_eq!(r.to_byte(4), 2);
        assert_eq!(r.to_byte(5), 3);
        assert_eq!(r.to_byte(1), 1);
        // Inside the tab's spaces: the nearer edge.
        assert_eq!(r.to_byte(2), 1);
        assert_eq!(r.to_byte(3), 2);
        // A row starting mid-line keeps the line's tab stops.
        assert_eq!(RowText::new("\tx", 2, 4).text, "  x");
        let plain = RowText::new("héllo", 0, 4);
        assert_eq!(plain.to_display(3), 3);
        assert_eq!(plain.to_byte(3), 3);
    }

    #[test]
    fn the_row_of_an_offset() {
        let starts = [10, 18, 25];
        assert_eq!(row_of(&starts, 10), 0);
        assert_eq!(row_of(&starts, 17), 0);
        assert_eq!(row_of(&starts, 18), 1);
        assert_eq!(row_of(&starts, 30), 2);
        assert_eq!(row_of(&starts, 3), 0);
        assert_eq!(row_range(&starts, 1, 30), 18..25);
        assert_eq!(row_range(&starts, 2, 30), 25..30);
        assert_eq!(gutter_digits(5), 2);
        assert_eq!(gutter_digits(20_000), 5);
    }
}
