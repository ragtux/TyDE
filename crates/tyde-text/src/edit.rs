//! An edit as the rest of TyDE wants to hear about it: a byte range of the
//! text before the edit and the text that replaced it.
//!
//! That is exactly the pair `typst_syntax::Source::edit(range, text)` takes,
//! so the highlighter and the compiler can reparse incrementally by replaying
//! [`Buffer::edits_since`](crate::Buffer::edits_since) in order. The same
//! pair moves any offset another crate holds (a Flow block's range, a
//! diagnostic, a highlight span) through the edit, with a [`Bias`] saying
//! which side of an insertion at that very offset it stays on.

use std::ops::Range;

/// One replacement: the bytes `range` of the text as it was became `text`.
///
/// When several edits are reported together each one's range is in the text
/// left by the ones before it, so they apply one after another, never all
/// against the original.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
}

/// Which way an offset leans when text is inserted exactly where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Bias {
    /// It stays before the inserted text.
    Left,
    /// It moves past the inserted text.
    #[default]
    Right,
}

impl Edit {
    pub fn new(range: Range<usize>, text: impl Into<String>) -> Edit {
        Edit {
            range,
            text: text.into(),
        }
    }

    /// Where the inserted text lies once the edit is applied.
    pub fn new_range(&self) -> Range<usize> {
        self.range.start..self.range.start + self.text.len()
    }

    /// How much longer the text became (negative when it shrank).
    pub fn delta(&self) -> isize {
        self.text.len() as isize - self.range.len() as isize
    }

    /// Where `offset` lands after this edit.
    ///
    /// Before the range it stays, after it it shifts by [`Edit::delta`]. At
    /// the start of a pure insertion, and strictly inside a replaced range,
    /// `bias` decides between the start and the end of the new text; at the
    /// end of a replaced range it follows the text after it to the new end.
    pub fn map(&self, offset: usize, bias: Bias) -> usize {
        let Range { start, end } = self.range;
        let new_end = start + self.text.len();
        if offset < start || (offset == start && start < end) {
            offset
        } else if offset > end {
            offset - self.range.len() + self.text.len()
        } else if offset == end && start < end {
            new_end
        } else {
            // At a pure insertion, or inside the replaced range.
            match bias {
                Bias::Left => start,
                Bias::Right => new_end,
            }
        }
    }

    /// `range` after this edit, its start leaning left and its end right, so
    /// text typed at either end of it is taken in.
    pub fn map_range(&self, range: Range<usize>) -> Range<usize> {
        let start = self.map(range.start, Bias::Left);
        let end = self.map(range.end, Bias::Right).max(start);
        start..end
    }
}

/// A byte range that follows the edits made to a buffer after it was taken:
/// the block a Flow editor has open, a find match, anything another view
/// must keep pointing at the same text.
///
/// Both ends are inclusive of insertions (the start leans left, the end
/// right), so typing at either edge of the range grows it. A range whose
/// text is deleted outright collapses to where the text was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackedRange {
    range: Range<usize>,
    revision: u64,
}

impl TrackedRange {
    /// `range` as it is at the buffer's current revision.
    pub fn new(buffer: &crate::Buffer, range: Range<usize>) -> TrackedRange {
        TrackedRange {
            range: buffer.clamp(range.start)..buffer.clamp(range.end),
            revision: buffer.revision(),
        }
    }

    /// `range` in the text of an earlier `revision` (a compiler diagnostic, a
    /// Flow block of an older compilation), brought up to the buffer's current
    /// text. `None` when the buffer no longer remembers that far back.
    pub fn since(
        buffer: &crate::Buffer,
        range: Range<usize>,
        revision: u64,
    ) -> Option<TrackedRange> {
        if revision > buffer.revision() {
            return None;
        }
        let mut tracked = TrackedRange { range, revision };
        tracked.update(buffer).then_some(tracked)
    }

    /// The range as of the last [`TrackedRange::update`].
    pub fn range(&self) -> Range<usize> {
        self.range.clone()
    }

    /// The buffer revision the range was last brought up to.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Brings the range through the edits made since it was last updated.
    /// False when the buffer no longer remembers them all, in which case the
    /// range is only clamped to the text and the caller should find it
    /// afresh.
    pub fn update(&mut self, buffer: &crate::Buffer) -> bool {
        let tracked = match buffer.edits_since(self.revision) {
            Some(edits) => {
                for edit in edits {
                    self.range = edit.map_range(self.range.clone());
                }
                true
            }
            None => {
                self.range = buffer.clamp(self.range.start)..buffer.clamp(self.range.end);
                false
            }
        };
        self.revision = buffer.revision();
        tracked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_before_after_and_at_an_insertion() {
        let insert = Edit::new(5..5, "abc");
        assert_eq!(insert.map(4, Bias::Right), 4);
        assert_eq!(insert.map(5, Bias::Left), 5);
        assert_eq!(insert.map(5, Bias::Right), 8);
        assert_eq!(insert.map(6, Bias::Left), 9);
    }

    #[test]
    fn map_through_a_replacement() {
        // "0123456789", 3..6 replaced with "xy".
        let edit = Edit::new(3..6, "xy");
        assert_eq!(edit.map(3, Bias::Right), 3);
        assert_eq!(edit.map(4, Bias::Left), 3);
        assert_eq!(edit.map(4, Bias::Right), 5);
        assert_eq!(edit.map(6, Bias::Left), 5);
        assert_eq!(edit.map(9, Bias::Left), 8);
        assert_eq!(edit.delta(), -1);
        assert_eq!(edit.new_range(), 3..5);
    }

    #[test]
    fn a_range_takes_in_text_typed_at_either_end() {
        assert_eq!(Edit::new(2..2, "a").map_range(2..5), 2..6);
        assert_eq!(Edit::new(5..5, "a").map_range(2..5), 2..6);
        assert_eq!(Edit::new(0..1, "").map_range(2..5), 1..4);
        // Deleted outright, it collapses where the text was.
        assert_eq!(Edit::new(1..8, "").map_range(2..5), 1..1);
    }

    #[test]
    fn a_range_of_an_older_revision_is_brought_up_to_date() {
        let mut b = crate::Buffer::new("let x = oops");
        let compiled = b.revision();
        b.edit(0..0, "// note\n");
        let r = TrackedRange::since(&b, 8..12, compiled).unwrap();
        assert_eq!(r.range(), 16..20);
        assert_eq!(&b.text()[r.range()], "oops");
        assert_eq!(r.revision(), b.revision());
        assert!(TrackedRange::since(&b, 0..1, b.revision() + 1).is_none());
    }
}
