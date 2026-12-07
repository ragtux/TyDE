//! The platform's text input: typed characters, dead keys and IME composition.
//!
//! The platform speaks UTF-16 offsets into the whole text; the buffer speaks bytes. The
//! rope converts both ways in `O(log n)`, so a long file costs nothing per keystroke.
//! Text being composed (*marked*) is inserted into the buffer as it changes, underlined,
//! and replaced by the committed text: the shape every gpui editor on this commit uses
//! (weep's and scoria's).

use super::Editor;
use gpui::{
    point, size, Bounds, Context, EntityInputHandler, Pixels, Point, UTF16Selection, Window,
};
use std::ops::Range;
use tyde_text::{Buffer, Selection};

fn to_utf16(buffer: &Buffer, offset: usize) -> usize {
    let rope = buffer.rope();
    rope.char_to_utf16_cu(rope.byte_to_char(offset.min(buffer.len())))
}

fn from_utf16(buffer: &Buffer, offset: usize) -> usize {
    let rope = buffer.rope();
    let offset = offset.min(rope.len_utf16_cu());
    rope.char_to_byte(rope.utf16_cu_to_char(offset))
}

fn range_from_utf16(buffer: &Buffer, range: &Range<usize>) -> Range<usize> {
    from_utf16(buffer, range.start)..from_utf16(buffer, range.end)
}

fn range_to_utf16(buffer: &Buffer, range: &Range<usize>) -> Range<usize> {
    to_utf16(buffer, range.start)..to_utf16(buffer, range.end)
}

impl EntityInputHandler for Editor {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let buffer = self.buffer(cx);
        let range = range_from_utf16(buffer, &range_utf16);
        adjusted_range.replace(range_to_utf16(buffer, &range));
        Some(buffer.slice(range).into_owned())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let buffer = self.buffer(cx);
        let mut cursor = self.cursor.clone();
        cursor.sync(buffer);
        let sel = cursor.selection();
        Some(UTF16Selection {
            range: range_to_utf16(buffer, &sel.range()),
            reversed: sel.is_reversed(),
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        let buffer = self.buffer(cx);
        self.marked.as_ref().map(|r| range_to_utf16(buffer, r))
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = {
            let buffer = self.buffer(cx);
            range_utf16
                .as_ref()
                .map(|r| range_from_utf16(buffer, r))
                .or_else(|| self.marked.clone())
        };
        self.marked = None;
        let text = self.field_text(text);
        match range {
            // A composition committed, or the platform replacing a range it chose.
            Some(range) => {
                self.run(cx, |c, b| {
                    c.set_selection(b, Selection::new(range.start, range.end));
                    c.insert(b, &text)
                });
            }
            None => self.type_text(&text, cx),
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = {
            let buffer = self.buffer(cx);
            range_utf16
                .as_ref()
                .map(|r| range_from_utf16(buffer, r))
                .or_else(|| self.marked.clone())
                .unwrap_or_else(|| {
                    let mut cursor = self.cursor.clone();
                    cursor.sync(buffer);
                    cursor.selection().range()
                })
        };
        let text = self.field_text(new_text);
        self.run(cx, |c, b| {
            c.set_selection(b, Selection::new(range.start, range.end));
            c.insert(b, &text)
        });
        let start = range.start;
        self.marked = (!text.is_empty()).then(|| start..start + text.len());
        if let Some(sel) = new_selected_range {
            // UTF-16 offsets into the composed text.
            let in_text = |u: usize| {
                let mut units = 0;
                for (i, ch) in text.char_indices() {
                    if units >= u {
                        return i;
                    }
                    units += ch.len_utf16();
                }
                text.len()
            };
            let (a, h) = (start + in_text(sel.start), start + in_text(sel.end));
            self.run(cx, |c, b| c.set_selection(b, Selection::new(a, h)));
            self.marked = (!text.is_empty()).then(|| start..start + text.len());
        }
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let shown = self.shown.as_ref()?;
        let (text_x, top0, lh) = (
            shown.text_x0 - gpui::px(self.scroll_x),
            shown.bounds.top() + gpui::px(self.options.pad_y - self.scroll_y),
            shown.line_height,
        );
        let top0 = match self.options.height {
            super::Height::Fill => top0,
            super::Height::Auto => shown.bounds.top() + gpui::px(self.options.pad_y),
            super::Height::SingleLine => shown.bounds.top() + (shown.bounds.size.height - lh) / 2.,
        };
        let start = from_utf16(self.buffer(cx), range_utf16.start);
        let (row, x) = self.row_x(start, window, cx);
        Some(Bounds::new(
            point(text_x + x, top0 + lh * row as f32),
            size(shown_width(lh), lh),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        let offset = self.offset_at(point, window, cx);
        Some(to_utf16(self.buffer(cx), offset))
    }
}

/// A caret-wide box, for the input method to put its window beside.
fn shown_width(line_height: Pixels) -> Pixels {
    (line_height / 8.).max(gpui::px(2.))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_offsets_round_trip() {
        // "a" 1 byte/1 unit, "é" 2/1, "𝄞" 4/2, "漢" 3/1.
        let b = Buffer::new("aé𝄞漢\nx");
        assert_eq!(to_utf16(&b, 0), 0);
        assert_eq!(to_utf16(&b, 1), 1);
        assert_eq!(to_utf16(&b, 3), 2);
        assert_eq!(to_utf16(&b, 7), 4);
        assert_eq!(to_utf16(&b, 10), 5);
        for byte in [0, 1, 3, 7, 10, 11, 12] {
            assert_eq!(from_utf16(&b, to_utf16(&b, byte)), byte);
        }
        assert_eq!(from_utf16(&b, 999), b.len());
    }
}
