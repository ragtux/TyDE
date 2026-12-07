//! The undo history: steps of edits, each with the selection to restore on
//! either side, and the rules for when a new edit joins the step before it.
//!
//! Grouping follows scoria's `scoria-text`: a run of typing (or of
//! Backspaces, or of Deletes) is one step as long as each edit starts where
//! the last one left the caret and comes within [`GROUP_INTERVAL`] of it.
//! Anything else (a paste, a line command, an edit made without a caret)
//! is a step of its own.
//!
//! The saved marker is the id of the step on top of the undo stack when the
//! buffer was saved, so undoing back to it (or redoing forward to it) makes
//! the buffer clean again without comparing any text. Saving seals that
//! step, so typing straight after a save starts a new one.

use crate::selection::Selection;
use std::time::{Duration, Instant};

/// Typing within this of the previous keystroke joins its undo step.
pub const GROUP_INTERVAL: Duration = Duration::from_millis(1000);

/// What kind of edit a step is, for grouping.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKind {
    /// Text typed at the caret.
    Typing,
    /// Backspace at a bare caret.
    Backspace,
    /// Delete at a bare caret.
    Delete,
    /// Everything else; never joins another step.
    Other,
}

/// One replacement as recorded: at `at`, `old` became `new`. Kept with both
/// texts so it can be applied either way.
#[derive(Clone, Debug)]
pub(crate) struct Change {
    pub at: usize,
    pub old: String,
    pub new: String,
    /// In a file mixing line endings, whether each line break in `old` and
    /// in `new` was `\r\n`, so undo and redo put back the very ones.
    pub old_crlf: Option<Vec<bool>>,
    pub new_crlf: Option<Vec<bool>>,
}

/// Changes undone and redone together, in the order they were applied.
#[derive(Clone, Debug)]
pub(crate) struct Step {
    pub id: u64,
    pub changes: Vec<Change>,
    pub before: Option<Selection>,
    pub after: Option<Selection>,
    pub kind: EditKind,
    pub at: Instant,
    /// Nothing may join this step any more (it was saved, or the caller
    /// asked for a break).
    pub sealed: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct History {
    pub undo: Vec<Step>,
    pub redo: Vec<Step>,
    next_id: u64,
    /// The id of the top undo step when last saved; 0 is the empty stack.
    saved: u64,
    pub interval: Duration,
}

impl Default for History {
    fn default() -> Self {
        History {
            undo: Vec::new(),
            redo: Vec::new(),
            next_id: 1,
            saved: 0,
            interval: GROUP_INTERVAL,
        }
    }
}

impl History {
    fn top_id(&self) -> u64 {
        self.undo.last().map_or(0, |s| s.id)
    }

    pub fn is_dirty(&self) -> bool {
        self.top_id() != self.saved
    }

    pub fn mark_saved(&mut self) {
        self.saved = self.top_id();
        self.seal();
    }

    /// No state of the history matches the file any more (it was deleted): dirty until
    /// saved, whatever is undone.
    pub fn mark_unsaved(&mut self) {
        self.saved = u64::MAX;
    }

    pub fn seal(&mut self) {
        if let Some(top) = self.undo.last_mut() {
            top.sealed = true;
        }
    }

    /// Records a step that was just applied, joining it to the previous one
    /// when the grouping rules allow.
    pub fn record(
        &mut self,
        changes: Vec<Change>,
        kind: EditKind,
        before: Option<Selection>,
        after: Option<Selection>,
    ) {
        let now = Instant::now();
        self.redo.clear();
        if kind != EditKind::Other && before.is_some() {
            if let Some(top) = self.undo.last_mut() {
                if !top.sealed
                    && top.kind == kind
                    && top.after == before
                    && now.duration_since(top.at) <= self.interval
                {
                    top.changes.extend(changes);
                    top.after = after;
                    top.at = now;
                    return;
                }
            }
        }
        let id = self.next_id;
        self.next_id += 1;
        self.undo.push(Step {
            id,
            changes,
            before,
            after,
            kind,
            at: now,
            sealed: false,
        });
    }
}
