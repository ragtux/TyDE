//! One open file's text and the place in it, free of gpui: the [`Buffer`], a Typst
//! [`Source`] kept in step with it, and the selection every view shares.
//!
//! The buffer is the truth. The `Source` is the parsed copy the highlighter,
//! `tyde_flow::cut` and `tyde_highlight::context_at` read; it is brought up to date after
//! every change by replaying the buffer's edit log through `Source::edit`, which reparses
//! only what changed. The shared selection is where the user is in the file, whichever
//! view put it there: switching from Source to Flow to Page keeps it, and the breadcrumb,
//! the status bar and the Inspector read it. Edits made through one path move it along
//! with the text, as they move every `Cursor`.
//!
//! `crate::model::OpenFile` wraps this in a gpui entity that tells the views.

use std::cell::Cell;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use tyde_text::{Buffer, Cursor, Selection};
use typst_syntax::Source;

/// What a change did, so the entity knows what to announce.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Change {
    /// The text changed (the `Source` has already followed).
    pub edited: bool,
    /// The shared selection changed.
    pub moved: bool,
}

impl Change {
    pub fn any(self) -> bool {
        self.edited || self.moved
    }
}

pub struct FileText {
    path: PathBuf,
    buffer: Buffer,
    source: Source,
    /// The buffer revision `source` and `selection` reflect.
    synced: u64,
    selection: Selection,
    /// The word count and the revision it was counted at.
    words: Cell<Option<(u64, usize)>>,
    /// The file's modification time when the buffer last matched it (read, saved,
    /// reloaded): a different one on disk means someone else wrote it.
    disk: Option<SystemTime>,
}

/// The modification time of `path`, if it can be read.
pub fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

impl FileText {
    /// Reads `path` (UTF-8; other encodings fail with `InvalidData`).
    pub fn open(path: &Path) -> io::Result<FileText> {
        let disk = modified(path);
        let mut text = FileText::new(path, Buffer::open(path)?);
        text.disk = disk;
        Ok(text)
    }

    pub fn new(path: &Path, buffer: Buffer) -> FileText {
        FileText {
            path: path.to_path_buf(),
            source: Source::detached(buffer.text()),
            synced: buffer.revision(),
            selection: Selection::caret(0),
            words: Cell::new(None),
            disk: None,
            buffer,
        }
    }

    /// The file's absolute path, symlinks resolved: the same path the engine's
    /// `SourcePosition`s and `Document::focus` carry.
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn file_name(&self) -> String {
        crate::session::name_of(&self.path)
    }

    pub fn buffer(&self) -> &Buffer {
        &self.buffer
    }

    /// The parsed text, always at the buffer's revision.
    pub fn source(&self) -> &Source {
        &self.source
    }

    pub fn revision(&self) -> u64 {
        self.buffer.revision()
    }

    pub fn is_dirty(&self) -> bool {
        self.buffer.is_dirty()
    }

    /// The shared selection, in the current text.
    pub fn selection(&self) -> Selection {
        self.selection
    }

    /// The caret (the selection's head) as the status bar counts: line and display
    /// column, both from 1.
    pub fn caret_line_column(&self) -> (usize, usize) {
        let head = self.selection.head;
        (self.buffer.line_of(head) + 1, self.buffer.column(head) + 1)
    }

    /// Words of the text (`crate::session::count_words`), counted once per revision.
    pub fn words(&self) -> usize {
        let revision = self.buffer.revision();
        match self.words.get() {
            Some((at, n)) if at == revision => n,
            _ => {
                let n = crate::session::count_words(&self.buffer.text());
                self.words.set(Some((revision, n)));
                n
            }
        }
    }

    /// Runs `f` on the buffer, then brings the `Source` and the shared selection up to date
    /// with whatever it did. The selection follows the text as another view's caret would;
    /// to place it as part of the change use [`FileText::change_with`].
    pub fn change<R>(&mut self, f: impl FnOnce(&mut Buffer) -> R) -> (R, Change) {
        let before = self.selection;
        let result = f(&mut self.buffer);
        let edited = self.sync();
        let change = Change {
            edited,
            moved: self.selection != before,
        };
        (result, change)
    }

    /// Runs an editing command of a view's `Cursor`: the cursor first catches up with the
    /// text, and afterwards its selection becomes the shared one.
    pub fn change_with<R>(
        &mut self,
        cursor: &mut Cursor,
        f: impl FnOnce(&mut Cursor, &mut Buffer) -> R,
    ) -> (R, Change) {
        let before = self.selection;
        cursor.sync(&self.buffer);
        let result = f(cursor, &mut self.buffer);
        let edited = self.sync();
        cursor.sync(&self.buffer);
        self.selection = cursor.selection();
        let change = Change {
            edited,
            moved: self.selection != before,
        };
        (result, change)
    }

    /// Places the shared selection, clamped to the text and to character boundaries. True
    /// when it moved.
    pub fn set_selection(&mut self, selection: Selection) -> bool {
        let clamped = Selection::new(
            self.buffer.clamp(selection.anchor),
            self.buffer.clamp(selection.head),
        );
        let moved = clamped != self.selection;
        self.selection = clamped;
        moved
    }

    /// Writes the buffer to its file, keeping the file's line ending, and marks it saved.
    pub fn save(&mut self) -> io::Result<()> {
        self.buffer.save(&self.path)?;
        self.disk = modified(&self.path);
        Ok(())
    }

    /// Whether the file on disk was written by someone else since the buffer last matched
    /// it. False when it cannot be read (gone, or never read from disk).
    pub fn changed_on_disk(&self) -> bool {
        match modified(&self.path) {
            Some(now) => self.disk != Some(now),
            None => false,
        }
    }

    /// Whether the file was on disk when last read or saved and is gone now (deleted or
    /// moved away by another program).
    pub fn gone_from_disk(&self) -> bool {
        self.disk.is_some() && !self.path.exists()
    }

    /// The file is gone: the buffer is all that is left of it, so it counts as unsaved (the
    /// quit guard asks, Ctrl+S writes it back), and it is not reported gone again.
    pub fn forget_disk(&mut self) {
        self.disk = None;
        self.buffer.mark_unsaved();
    }

    /// Takes in what the file holds now as one undo step (`Buffer::reload`), leaving the
    /// buffer clean; the source and the selection follow as after any change.
    pub fn reload(&mut self) -> io::Result<Change> {
        let disk = modified(&self.path);
        let bytes = std::fs::read(&self.path)?;
        let raw =
            String::from_utf8(bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let (_, change) = self.change(|buffer| buffer.reload(&raw));
        self.disk = disk;
        Ok(change)
    }

    /// Replays the edits since the last sync into the source and the selection. True when
    /// there were any.
    fn sync(&mut self) -> bool {
        let revision = self.buffer.revision();
        if revision == self.synced {
            return false;
        }
        match self.buffer.edits_since(self.synced) {
            Some(edits) => {
                for edit in edits {
                    self.source.edit(edit.range.clone(), &edit.text);
                    self.selection = self.selection.map(edit);
                }
            }
            // The log no longer reaches back: start over from the whole text.
            None => {
                self.source.replace(&self.buffer.text());
            }
        }
        self.synced = revision;
        self.selection = Selection::new(
            self.buffer.clamp(self.selection.anchor),
            self.buffer.clamp(self.selection.head),
        );
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tyde_text::Motion;

    fn file(text: &str) -> FileText {
        FileText::new(Path::new("/p/a.typ"), Buffer::new(text))
    }

    #[test]
    fn the_source_follows_every_change() {
        let mut f = file("= Title\n\nSome *bold* text.\n");
        let ((), change) = f.change(|b| {
            b.edit(0..1, "==");
            b.edit(9..9, "New ");
        });
        assert!(change.edited);
        assert_eq!(f.source().text(), f.buffer().text());
        assert_eq!(f.source().text(), "== Title\nNew \nSome *bold* text.\n");
        f.change(|b| b.undo());
        f.change(|b| b.undo());
        assert_eq!(f.source().text(), "= Title\n\nSome *bold* text.\n");
        // The tree is the text's: a reparse from scratch agrees.
        assert_eq!(
            format!("{:?}", f.source().root()),
            format!("{:?}", Source::detached(f.buffer().text()).root())
        );
        let ((), nothing) = f.change(|_| ());
        assert!(!nothing.any());
    }

    #[test]
    fn the_shared_selection_follows_edits_made_elsewhere() {
        let mut f = file("abc def");
        assert!(f.set_selection(Selection::caret(4)));
        let (_, change) = f.change(|b| b.edit(0..0, "xx"));
        assert!(change.edited && change.moved);
        assert_eq!(f.selection(), Selection::caret(6));
        f.change(|b| b.edit(0..9, ""));
        assert_eq!(f.selection(), Selection::caret(0));
        assert!(!f.set_selection(Selection::caret(99)) || f.selection().head == 0);
    }

    #[test]
    fn a_cursor_command_places_the_shared_selection() {
        let mut f = file("one\ntwo\n");
        let mut cursor = Cursor::new(f.buffer());
        let (_, change) = f.change_with(&mut cursor, |c, b| c.motion(b, Motion::Down, false));
        assert!(change.moved && !change.edited);
        assert_eq!(f.caret_line_column(), (2, 1));
        let (_, change) = f.change_with(&mut cursor, |c, b| c.insert(b, "é"));
        assert!(change.edited);
        assert_eq!(f.buffer().text(), "one\nétwo\n");
        assert_eq!(f.caret_line_column(), (2, 2));
        assert!(f.is_dirty());
        assert_eq!(f.source().text(), "one\nétwo\n");
    }

    #[test]
    fn words_are_counted_once_per_revision() {
        let mut f = file("two words");
        assert_eq!(f.words(), 2);
        f.change(|b| b.edit(9..9, " and three"));
        assert_eq!(f.words(), 4);
    }

    #[test]
    fn a_change_on_disk_is_noticed_and_reloaded() {
        let dir = std::env::temp_dir().join(format!("tyde-text-disk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.typ");
        std::fs::write(&path, "one two\n").unwrap();
        let mut f = FileText::open(&path).unwrap();
        f.set_selection(Selection::caret(4));
        assert!(!f.changed_on_disk());
        // Another program writes the file (a second later, so the time surely differs).
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(2);
        std::fs::write(&path, "zero one two\n").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(later)
            .unwrap();
        assert!(f.changed_on_disk());
        let change = f.reload().unwrap();
        assert!(change.edited);
        assert_eq!(f.source().text(), "zero one two\n");
        assert!(!f.is_dirty());
        assert!(!f.changed_on_disk());
        // The caret stayed on `two`.
        assert_eq!(f.selection(), Selection::caret(9));
        // One undo step takes the reload back.
        f.change(|b| b.undo());
        assert_eq!(f.buffer().text(), "one two\n");
        // Our own save is not someone else's change.
        f.save().unwrap();
        assert!(!f.changed_on_disk());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn saving_keeps_the_line_ending_and_cleans_the_buffer() {
        let dir = std::env::temp_dir().join(format!("tyde-text-save-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.typ");
        std::fs::write(&path, "one\r\ntwo\r\n").unwrap();
        let mut f = FileText::open(&path).unwrap();
        f.change(|b| b.edit(0..3, "ONE"));
        assert!(f.is_dirty());
        f.save().unwrap();
        assert!(!f.is_dirty());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "ONE\r\ntwo\r\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
