//! [`OpenFile`]: one file's [`FileText`] as a gpui entity, with the events views listen to.
//!
//! Every change to the text or the shared selection goes through the methods here, so
//! that one place announces it: [`FileEvent::Edited`] after a text change (the workspace
//! sends the text to the engine on it), [`FileEvent::Moved`] after the selection moved,
//! [`FileEvent::Saved`] after a save. Each also notifies the entity's observers.

use super::text::{Change, FileText};
use gpui::{Context, EventEmitter};
use std::ops::Deref;
use tyde_text::{Buffer, Cursor, Selection};

/// What happened to an [`OpenFile`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileEvent {
    /// The text changed; the buffer is now at `revision` and `source()` agrees with it.
    Edited { revision: u64 },
    /// The shared selection moved (also sent alongside `Edited` when an edit moved it).
    Moved,
    /// The buffer was written to disk and is clean.
    Saved,
}

/// An open file. Read it through [`FileText`]'s methods (it derefs to one); change it
/// through [`OpenFile::edit`], [`OpenFile::edit_with`] and [`OpenFile::set_selection`].
pub struct OpenFile {
    text: FileText,
}

impl EventEmitter<FileEvent> for OpenFile {}

impl Deref for OpenFile {
    type Target = FileText;

    fn deref(&self) -> &FileText {
        &self.text
    }
}

impl OpenFile {
    pub fn new(text: FileText) -> OpenFile {
        OpenFile { text }
    }

    /// Changes the buffer without a caret (an Inspector field, a quick fix, a formatter):
    /// `f` edits it, the source follows and the shared selection moves with the text.
    pub fn edit<R>(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Buffer) -> R) -> R {
        let (result, change) = self.text.change(f);
        self.announce(change, cx);
        result
    }

    /// Runs a command of a view's own `Cursor` (typing, a motion, undo): the cursor first
    /// catches up with edits made elsewhere, and its selection afterwards becomes the shared
    /// one. A motion that edits nothing still goes through here, so the place is shared.
    pub fn edit_with<R>(
        &mut self,
        cursor: &mut Cursor,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Cursor, &mut Buffer) -> R,
    ) -> R {
        let (result, change) = self.text.change_with(cursor, f);
        self.announce(change, cx);
        result
    }

    /// Places the shared selection (a click in Page, a block chosen in the outline).
    pub fn set_selection(&mut self, selection: Selection, cx: &mut Context<Self>) {
        let moved = self.text.set_selection(selection);
        self.announce(
            Change {
                edited: false,
                moved,
            },
            cx,
        );
    }

    /// Takes in what the file holds on disk now (another program wrote it), as one undo
    /// step; announced like any edit, so the engine and every view follow. Called by
    /// `Workspace::check_disk` for a clean buffer. True when the text changed.
    pub(super) fn reload(&mut self, cx: &mut Context<Self>) -> std::io::Result<bool> {
        let change = self.text.reload()?;
        self.announce(change, cx);
        if change.edited {
            cx.emit(FileEvent::Saved);
        }
        Ok(change.edited)
    }

    /// The file was deleted on disk: see [`FileText::forget_disk`].
    pub(super) fn forget_disk(&mut self, cx: &mut Context<Self>) {
        self.text.forget_disk();
        cx.notify();
    }

    /// Writes the file. Called by `Workspace::save`, which also tells the engine.
    pub(super) fn save(&mut self, cx: &mut Context<Self>) -> std::io::Result<()> {
        self.text.save()?;
        cx.emit(FileEvent::Saved);
        cx.notify();
        Ok(())
    }

    fn announce(&mut self, change: Change, cx: &mut Context<Self>) {
        if change.edited {
            cx.emit(FileEvent::Edited {
                revision: self.text.revision(),
            });
        }
        if change.moved {
            cx.emit(FileEvent::Moved);
        }
        if change.any() {
            cx.notify();
        }
    }
}
