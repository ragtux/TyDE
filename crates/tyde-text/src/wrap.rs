//! Soft wrap: a buffer's lines cut into visual rows by display columns.
//!
//! The editor draws in a monospace font, so a row's width is its column count times the
//! font's advance; wide characters (CJK, most emoji) take two columns and a tab runs to
//! the next multiple of the tab width. Rows break after a space when the line has one in
//! reach, otherwise between two grapheme clusters; spaces that run past the edge hang
//! there rather than start a row of their own, as in every prose editor.
//!
//! [`WrapMap`] keeps the row count of every line shown, with prefix sums so a pixel `y`
//! finds its line in `O(log n)`, and follows edits by recomputing only the lines they
//! touched. [`row_starts`] gives the rows of one line, for the lines in view.
//!
//! What is shown can be a *window* of the buffer (Flow's open block): only its lines, the
//! first and the last cut to it. Everything here takes those bounds.

use crate::Buffer;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// The columns a grapheme cluster takes at display column `col` (tabs depend on it).
pub fn grapheme_columns(grapheme: &str, col: usize, tab: usize) -> usize {
    if grapheme == "\t" {
        let tab = tab.max(1);
        tab - col % tab
    } else {
        // A lone combining mark or a control character still takes a cell, so the caret
        // can sit on either side of it.
        grapheme.width().clamp(1, 2)
    }
}

/// The display columns of `text`, starting at column `col`.
pub fn text_columns(text: &str, col: usize, tab: usize) -> usize {
    text.graphemes(true)
        .fold(col, |c, g| c + grapheme_columns(g, c, tab))
        - col
}

/// Where the rows of one line start, as byte offsets into `text` (the first is always 0),
/// for rows `cols` columns wide; `cols == 0` means no wrapping. `start_col` is the
/// display column `text` starts at (non-zero when a window cuts the line).
pub fn wrap_line(text: &str, start_col: usize, cols: usize, tab: usize) -> Vec<usize> {
    let mut starts = vec![0];
    if cols == 0 || (text.len() <= cols && !text.contains('\t')) {
        // Every grapheme takes at least as many bytes as columns, tabs aside.
        return starts;
    }
    let mut col = start_col; // the line's column, for tab stops
    let mut row_start = 0;
    let mut row_width = 0;
    // The latest place a row may start: just after a space.
    let mut opportunity: Option<(usize, usize)> = None; // (byte, row width before it)
    for (i, g) in text.grapheme_indices(true) {
        let w = grapheme_columns(g, col, tab);
        let is_space = g == " " || g == "\t";
        if !is_space && row_width + w > cols && i > row_start {
            match opportunity.filter(|&(at, _)| at > row_start) {
                Some((at, before)) => {
                    starts.push(at);
                    row_start = at;
                    row_width -= before;
                }
                None => {
                    starts.push(i);
                    row_start = i;
                    row_width = 0;
                }
            }
            opportunity = None;
        }
        row_width += w;
        col += w;
        if is_space {
            opportunity = Some((i + g.len(), row_width));
        }
    }
    starts
}

/// The part of `line` that is shown when only `bounds` of the buffer is: the line's text,
/// cut to the bounds.
pub fn segment(buffer: &Buffer, line: usize, bounds: &Range<usize>) -> Range<usize> {
    let r = buffer.line_range(line);
    let start = r.start.clamp(bounds.start, bounds.end);
    start..r.end.clamp(start, bounds.end)
}

/// The rows of `line` as absolute byte offsets where each starts.
pub fn row_starts(
    buffer: &Buffer,
    line: usize,
    bounds: &Range<usize>,
    cols: usize,
    tab: usize,
) -> Vec<usize> {
    let seg = segment(buffer, line, bounds);
    let text = buffer.slice(seg.clone());
    let start_col = if seg.start > buffer.line_start(line) {
        let before = buffer.slice(buffer.line_start(line)..seg.start);
        text_columns(&before, 0, tab)
    } else {
        0
    };
    wrap_line(&text, start_col, cols, tab)
        .into_iter()
        .map(|o| seg.start + o)
        .collect()
}

/// The row count of every line shown, kept in step with the buffer.
#[derive(Clone, Debug, Default)]
pub struct WrapMap {
    cols: usize,
    tab: usize,
    bounds: Range<usize>,
    /// Whether `bounds` was the whole text at the last sync: only then do the rows hold every
    /// line, whole, for an edit to be spliced into.
    whole: bool,
    revision: Option<u64>,
    first_line: usize,
    /// Rows of each shown line, from `first_line`.
    rows: Vec<u32>,
    /// `tops[i]` is the first row of shown line `i`; one more entry than `rows`.
    tops: Vec<u32>,
}

impl WrapMap {
    pub fn new() -> WrapMap {
        WrapMap::default()
    }

    /// Brings the map up to the buffer, for `bounds` shown in rows `cols` wide (0: no
    /// wrapping) with tabs `tab` wide. Recomputes only the lines edited since the last
    /// call when it can.
    pub fn sync(&mut self, buffer: &Buffer, bounds: Range<usize>, cols: usize, tab: usize) {
        let whole = bounds == (0..buffer.len());
        let same_shape = self.cols == cols && self.tab == tab;
        let first = buffer.line_of(bounds.start);
        let last = buffer.line_of(bounds.end);
        if same_shape && self.revision == Some(buffer.revision()) && self.bounds == bounds {
            return;
        }
        let incremental = same_shape
            && whole
            && self.whole
            && self.revision.is_some()
            && self.splice(buffer, cols, tab);
        if !incremental {
            self.first_line = first;
            self.rows = (first..=last)
                .map(|l| row_count(buffer, l, &bounds, cols, tab))
                .collect();
        }
        self.cols = cols;
        self.tab = tab;
        self.bounds = bounds;
        self.whole = whole;
        self.revision = Some(buffer.revision());
        self.tops.clear();
        self.tops.reserve(self.rows.len() + 1);
        let mut top = 0u32;
        self.tops.push(0);
        for r in &self.rows {
            top += r;
            self.tops.push(top);
        }
    }

    /// Recomputes the lines the edits since the last sync touched, the rows holding every line
    /// of the text as it was then. False, with the rows left for a full recompute, when it
    /// cannot tell which those are or the counts do not add up.
    fn splice(&mut self, buffer: &Buffer, cols: usize, tab: usize) -> bool {
        let Some(revision) = self.revision else {
            return false;
        };
        let Some(edits) = buffer.edits_since(revision) else {
            return false;
        };
        let mut dirty: Option<Range<usize>> = None;
        for edit in edits {
            let new = edit.new_range();
            dirty = Some(match dirty {
                Some(d) => {
                    let d = edit.map_range(d);
                    d.start.min(new.start)..d.end.max(new.end)
                }
                None => new,
            });
        }
        let Some(dirty) = dirty else {
            return true;
        };
        let bounds = 0..buffer.len();
        let a = buffer.line_of(dirty.start);
        let b = buffer.line_of(dirty.end);
        let new_count = buffer.line_count();
        let old_count = self.rows.len();
        let suffix = new_count - 1 - b;
        let Some(old_b_end) = old_count.checked_sub(suffix) else {
            return false;
        };
        if old_b_end < a || a > old_count {
            return false;
        }
        let middle: Vec<u32> = (a..=b)
            .map(|l| row_count(buffer, l, &bounds, cols, tab))
            .collect();
        self.rows.splice(a..old_b_end, middle);
        // Holds when the rows held every line; if not, the caller recomputes them all.
        self.rows.len() == new_count
    }

    /// The first buffer line shown.
    pub fn first_line(&self) -> usize {
        self.first_line
    }

    /// How many buffer lines are shown.
    pub fn line_count(&self) -> usize {
        self.rows.len()
    }

    /// The buffer lines shown.
    pub fn lines(&self) -> Range<usize> {
        self.first_line..self.first_line + self.rows.len()
    }

    /// All rows.
    pub fn row_count(&self) -> usize {
        self.tops.last().copied().unwrap_or(0) as usize
    }

    /// The first row of buffer line `line` (clamped to the lines shown).
    pub fn top(&self, line: usize) -> usize {
        let i = line.saturating_sub(self.first_line).min(self.rows.len());
        self.tops.get(i).copied().unwrap_or(0) as usize
    }

    /// The rows of buffer line `line`.
    pub fn rows_of(&self, line: usize) -> usize {
        line.checked_sub(self.first_line)
            .and_then(|i| self.rows.get(i))
            .copied()
            .unwrap_or(1) as usize
    }

    /// The buffer line holding visual row `row` and the row's index within it; rows past
    /// the end give the last line's last row.
    pub fn line_at(&self, row: usize) -> (usize, usize) {
        if self.rows.is_empty() {
            return (self.first_line, 0);
        }
        let row = row.min(self.row_count().saturating_sub(1)) as u32;
        // The last line whose top is at or before `row`.
        let i = self.tops.partition_point(|&t| t <= row) - 1;
        let i = i.min(self.rows.len() - 1);
        (self.first_line + i, (row - self.tops[i]) as usize)
    }
}

fn row_count(buffer: &Buffer, line: usize, bounds: &Range<usize>, cols: usize, tab: usize) -> u32 {
    if cols == 0 {
        return 1;
    }
    let seg = segment(buffer, line, bounds);
    if seg.len() <= cols {
        let text = buffer.slice(seg.clone());
        if !text.contains('\t') {
            return 1;
        }
    }
    row_starts(buffer, line, bounds, cols, tab).len() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(text: &str, cols: usize) -> Vec<&str> {
        let starts = wrap_line(text, 0, cols, 4);
        starts
            .iter()
            .enumerate()
            .map(|(i, &s)| &text[s..starts.get(i + 1).copied().unwrap_or(text.len())])
            .collect()
    }

    #[test]
    fn rows_break_after_spaces() {
        assert_eq!(rows("one two three", 8), ["one two ", "three"]);
        assert_eq!(rows("one two three", 7), ["one two ", "three"]);
        assert_eq!(rows("one two three", 6), ["one ", "two ", "three"]);
        assert_eq!(rows("short", 10), ["short"]);
        assert_eq!(rows("", 10), [""]);
        // No wrapping at all.
        assert_eq!(rows("one two three", 0), ["one two three"]);
    }

    #[test]
    fn a_word_longer_than_a_row_breaks_inside() {
        assert_eq!(rows("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(rows("ab abcdefgh", 4), ["ab ", "abcd", "efgh"]);
    }

    #[test]
    fn spaces_hang_past_the_edge() {
        assert_eq!(rows("abcd    efgh", 4), ["abcd    ", "efgh"]);
    }

    #[test]
    fn wide_characters_take_two_columns() {
        // Each of these is 2 columns: three fit in 6, not in 5.
        assert_eq!(rows("漢字漢字", 6), ["漢字漢", "字"]);
        assert_eq!(rows("漢字漢字", 5), ["漢字", "漢字"]);
        // A combining sequence stays whole and takes one column.
        let e = "e\u{301}";
        let text = format!("{e}{e}{e}");
        assert_eq!(rows(&text, 2), [format!("{e}{e}"), e.to_string()]);
    }

    #[test]
    fn tabs_run_to_the_next_stop() {
        assert_eq!(text_columns("\tx", 0, 4), 5);
        assert_eq!(text_columns("ab\tx", 0, 4), 5);
        assert_eq!(text_columns("\t", 2, 4), 2);
        assert_eq!(rows("a\tb\tc", 6), ["a\tb\t", "c"]);
    }

    fn sum(map: &WrapMap) -> usize {
        map.lines().map(|l| map.rows_of(l)).sum()
    }

    #[test]
    fn the_map_finds_rows_and_lines() {
        let b = Buffer::new("one two three\nfour\nfive six seven eight\n");
        let mut map = WrapMap::new();
        map.sync(&b, 0..b.len(), 8, 4);
        assert_eq!(map.lines(), 0..4);
        // 2 + 1 + 3 + 1 (the empty last line).
        assert_eq!(map.row_count(), 7);
        assert_eq!(map.top(2), 3);
        assert_eq!(map.line_at(0), (0, 0));
        assert_eq!(map.line_at(1), (0, 1));
        assert_eq!(map.line_at(2), (1, 0));
        assert_eq!(map.line_at(5), (2, 2));
        assert_eq!(map.line_at(6), (3, 0));
        assert_eq!(map.line_at(99), (3, 0));
        assert_eq!(sum(&map), 7);
    }

    #[test]
    fn the_map_follows_edits_line_by_line() {
        let mut b = Buffer::new("aaa\nbbb bbb bbb\nccc\nddd\n");
        let mut map = WrapMap::new();
        map.sync(&b, 0..b.len(), 8, 4);
        assert_eq!(map.row_count(), 6);
        let check = |b: &Buffer, map: &WrapMap| {
            let mut fresh = WrapMap::new();
            fresh.sync(b, 0..b.len(), 8, 4);
            assert_eq!(map.rows, fresh.rows, "{:?}", b.text());
            assert_eq!(map.row_count(), fresh.row_count());
        };
        b.edit(4..4, "xx xx xx ");
        map.sync(&b, 0..b.len(), 8, 4);
        check(&b, &map);
        b.edit(0..3, "a\nb\nc c c c c c c");
        map.sync(&b, 0..b.len(), 8, 4);
        check(&b, &map);
        // Several edits between syncs, lines joined.
        let end = b.len();
        b.edit(end - 4..end, "");
        b.edit(1..6, "");
        b.edit(0..0, "new line one two three\n");
        map.sync(&b, 0..b.len(), 8, 4);
        check(&b, &map);
        b.undo();
        b.undo();
        map.sync(&b, 0..b.len(), 8, 4);
        check(&b, &map);
        // Everything gone.
        let end = b.len();
        b.edit(0..end, "");
        map.sync(&b, 0..b.len(), 8, 4);
        check(&b, &map);
        assert_eq!(map.row_count(), 1);
    }

    #[test]
    fn a_window_shows_only_its_lines() {
        let b = Buffer::new("zero\none two three four\ntwo\nthree\n");
        let start = b.line_start(1) + 4; // "two three four"
        let end = b.line_end(2);
        let mut map = WrapMap::new();
        map.sync(&b, start..end, 6, 4);
        assert_eq!(map.lines(), 1..3);
        assert_eq!(
            row_starts(&b, 1, &(start..end), 6, 4),
            vec![start, start + 4, start + 10]
        );
        assert_eq!(map.row_count(), 4);
        assert_eq!(segment(&b, 1, &(start..end)), start..b.line_end(1));
        assert_eq!(segment(&b, 2, &(start..end)), b.line_range(2));
    }

    #[test]
    fn a_window_is_not_reused_as_whole_lines() {
        let mut b = Buffer::new("aaaa bbbb cccc dddd\nx");
        let mut map = WrapMap::new();
        map.sync(&b, 0..8, 6, 4);
        assert_eq!(map.rows, [2]);
        b.edit(21..21, "y");
        map.sync(&b, 0..b.len(), 6, 4);
        let mut fresh = WrapMap::new();
        fresh.sync(&b, 0..b.len(), 6, 4);
        assert_eq!(fresh.rows, [4, 1]);
        assert_eq!(map.rows, fresh.rows);
        assert_eq!(map.row_count(), fresh.row_count());
    }

    #[test]
    fn a_window_from_the_start_then_the_whole_text_after_edits() {
        // A window ending mid-text, then edits inside and outside it, then the whole text.
        let mut b = Buffer::new("one two three\nfour five six seven\neight\nnine ten\n");
        let mut map = WrapMap::new();
        let mid = b.line_end(1);
        map.sync(&b, 0..mid, 6, 4);
        b.edit(b.len()..b.len(), "eleven twelve thirteen\n");
        b.edit(0..0, "zero zero\n");
        map.sync(&b, 0..b.len(), 6, 4);
        let mut fresh = WrapMap::new();
        fresh.sync(&b, 0..b.len(), 6, 4);
        assert_eq!(map.rows, fresh.rows);
    }
}
