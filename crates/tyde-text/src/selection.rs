//! One selection: a fixed end (the anchor) and a moving one (the head, where
//! the caret is drawn). Equal ends are a bare caret.

use crate::edit::{Bias, Edit};
use std::ops::Range;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
}

impl Selection {
    pub fn new(anchor: usize, head: usize) -> Selection {
        Selection { anchor, head }
    }

    /// A bare caret at `offset`.
    pub fn caret(offset: usize) -> Selection {
        Selection::new(offset, offset)
    }

    pub fn start(&self) -> usize {
        self.anchor.min(self.head)
    }

    pub fn end(&self) -> usize {
        self.anchor.max(self.head)
    }

    pub fn range(&self) -> Range<usize> {
        self.start()..self.end()
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    /// The head is before the anchor (selected right to left).
    pub fn is_reversed(&self) -> bool {
        self.head < self.anchor
    }

    /// The selection after an edit made elsewhere: both ends follow the text
    /// after them, so another view's typing at the caret pushes it along.
    pub fn map(&self, edit: &Edit) -> Selection {
        Selection::new(
            edit.map(self.anchor, Bias::Right),
            edit.map(self.head, Bias::Right),
        )
    }
}
