//! A view's caret on a shared [`Buffer`]: its selection, the column vertical
//! motion keeps, an optional window of the buffer it is confined to, and
//! every movement and editing command.
//!
//! The commands take the buffer as an argument rather than owning it, so the
//! Source editor and Flow's editor of one block can work on the same text,
//! each with a cursor of its own. Before every command a cursor catches up
//! with edits it did not make ([`Cursor::sync`]) by reading the buffer's
//! edit log, so another view's typing moves it along with the text.
//!
//! A *window* is the byte range Flow's embedded editor is given: the open
//! block. Motions stop at its edges, edits are cut to it, and it follows
//! every edit to the buffer, growing as the user types at either end of it.
//! The structure of the code (one selection, edits planned as byte ranges in
//! the current text, the selection to restore passed to the history) follows
//! scoria's `scoria-text`; the window is TyDE's own.

use crate::buffer::Buffer;
use crate::edit::{Bias, Edit};
use crate::history::EditKind;
use crate::selection::Selection;
use std::ops::Range;

/// Where a motion goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    /// One grapheme cluster left; a selection collapses to its start.
    Left,
    /// One grapheme cluster right; a selection collapses to its end.
    Right,
    WordLeft,
    WordRight,
    /// One line up, keeping the goal column.
    Up,
    Down,
    /// This many lines up, keeping the goal column (the view knows how
    /// many fit).
    PageUp(usize),
    PageDown(usize),
    /// Smart Home: the first non-blank character, or the line start when
    /// already there.
    Home,
    /// The line start, always.
    LineStart,
    /// The line end, before its `\n`.
    End,
    /// The start of the text (of the window, if there is one).
    DocStart,
    DocEnd,
}

/// What Copy and Cut put on the clipboard. Without a selection they take
/// the whole line, and Paste of such a clip goes in above the caret's line
/// rather than at the caret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clip {
    pub text: String,
    pub whole_line: bool,
}

/// One view's caret and selection on a [`Buffer`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cursor {
    selection: Selection,
    /// The display column Up and Down aim for, kept across a run of
    /// vertical motions.
    goal: Option<usize>,
    window: Option<Range<usize>>,
    /// The buffer revision the cursor has caught up with.
    revision: u64,
}

impl Cursor {
    /// A caret at the start of the buffer.
    pub fn new(buffer: &Buffer) -> Cursor {
        Cursor {
            selection: Selection::caret(0),
            goal: None,
            window: None,
            revision: buffer.revision(),
        }
    }

    /// A caret at the start of `window`, confined to it.
    pub fn with_window(buffer: &Buffer, window: Range<usize>) -> Cursor {
        let mut cursor = Cursor::new(buffer);
        cursor.set_window(buffer, Some(window));
        cursor.set_caret(buffer, 0);
        cursor
    }

    // ----- state --------------------------------------------------------------

    pub fn selection(&self) -> Selection {
        self.selection
    }

    /// The caret: the selection's moving end.
    pub fn head(&self) -> usize {
        self.selection.head
    }

    pub fn goal(&self) -> Option<usize> {
        self.goal
    }

    /// Sets the column Up and Down aim for, for a view that measures it
    /// itself.
    pub fn set_goal(&mut self, goal: Option<usize>) {
        self.goal = goal;
    }

    /// The window, as of the last sync.
    pub fn window(&self) -> Option<Range<usize>> {
        self.window.clone()
    }

    /// Confines the cursor to `window` (or frees it with `None`); the
    /// selection is clamped into it.
    pub fn set_window(&mut self, buffer: &Buffer, window: Option<Range<usize>>) {
        self.sync(buffer);
        self.window = window.map(|w| {
            let start = buffer.clamp(w.start);
            start..buffer.clamp(w.end).max(start)
        });
        self.clamp_selection(buffer);
    }

    /// The range the cursor may move and edit in: the window, or the whole
    /// text.
    pub fn bounds(&self, buffer: &Buffer) -> Range<usize> {
        match &self.window {
            Some(w) => {
                let end = w.end.min(buffer.len());
                w.start.min(end)..end
            }
            None => 0..buffer.len(),
        }
    }

    /// Catches up with edits made to the buffer since the cursor last saw
    /// it: the selection and the window move with the text. When the buffer
    /// no longer remembers them both are only clamped.
    pub fn sync(&mut self, buffer: &Buffer) {
        if self.revision == buffer.revision() {
            return;
        }
        if let Some(edits) = buffer.edits_since(self.revision) {
            for edit in edits {
                self.selection = self.selection.map(edit);
                if let Some(w) = &mut self.window {
                    *w = edit.map_range(w.clone());
                }
            }
        }
        self.revision = buffer.revision();
        self.clamp_selection(buffer);
    }

    fn clamp_selection(&mut self, buffer: &Buffer) {
        if let Some(w) = &mut self.window {
            let start = buffer.clamp(w.start);
            *w = start..buffer.clamp(w.end).max(start);
        }
        let b = self.bounds(buffer);
        let clamp = |at: usize| buffer.clamp(at).clamp(b.start, b.end);
        self.selection = Selection::new(clamp(self.selection.anchor), clamp(self.selection.head));
    }

    fn clamp_to(&self, buffer: &Buffer, offset: usize) -> usize {
        let b = self.bounds(buffer);
        buffer.clamp(offset).clamp(b.start, b.end)
    }

    /// `range` cut to the bounds.
    fn clip(&self, buffer: &Buffer, range: Range<usize>) -> Range<usize> {
        let b = self.bounds(buffer);
        let start = range.start.clamp(b.start, b.end);
        start..range.end.clamp(start, b.end)
    }

    // ----- placing the selection ----------------------------------------------

    /// Sets the selection, clamped to the bounds and to character
    /// boundaries.
    pub fn set_selection(&mut self, buffer: &Buffer, selection: Selection) {
        self.sync(buffer);
        self.selection = Selection::new(
            self.clamp_to(buffer, selection.anchor),
            self.clamp_to(buffer, selection.head),
        );
        self.goal = None;
    }

    /// A bare caret at `offset` (a click).
    pub fn set_caret(&mut self, buffer: &Buffer, offset: usize) {
        self.set_selection(buffer, Selection::caret(offset));
    }

    /// Moves the head to `offset`, keeping the anchor (Shift+click, a drag).
    pub fn extend_to(&mut self, buffer: &Buffer, offset: usize) {
        self.sync(buffer);
        self.selection.head = self.clamp_to(buffer, offset);
        self.goal = None;
    }

    /// Moves the caret, or with `extend` its head only.
    pub fn motion(&mut self, buffer: &Buffer, motion: Motion, extend: bool) {
        self.sync(buffer);
        let b = self.bounds(buffer);
        let sel = self.selection;
        let head = sel.head;
        let line = buffer.line_of(head);
        let mut goal = None;
        let target = match motion {
            Motion::Left if !extend && !sel.is_empty() => sel.start(),
            Motion::Right if !extend && !sel.is_empty() => sel.end(),
            Motion::Left => buffer.prev_grapheme(head),
            Motion::Right => buffer.next_grapheme(head),
            Motion::WordLeft => buffer.word_left(head),
            Motion::WordRight => buffer.word_right(head),
            Motion::Up | Motion::Down | Motion::PageUp(_) | Motion::PageDown(_) => {
                let column = self.goal.unwrap_or_else(|| buffer.column(head));
                goal = Some(column);
                let first = buffer.line_of(b.start);
                let last = buffer.line_of(b.end);
                let target_line = match motion {
                    Motion::Up => line.checked_sub(1),
                    Motion::PageUp(n) => line.checked_sub(n.max(1)),
                    Motion::Down => Some(line + 1),
                    Motion::PageDown(n) => Some(line + n.max(1)),
                    _ => unreachable!(),
                };
                match target_line {
                    Some(l) if l < first => b.start,
                    None => b.start,
                    Some(l) if l > last => b.end,
                    Some(l) => buffer.offset_at_column(l, column),
                }
            }
            Motion::Home => {
                let first = buffer.leading_whitespace(line).end.max(b.start);
                if head == first {
                    buffer.line_start(line)
                } else {
                    first
                }
            }
            Motion::LineStart => buffer.line_start(line),
            Motion::End => buffer.line_end(line),
            Motion::DocStart => b.start,
            Motion::DocEnd => b.end,
        };
        let target = self.clamp_to(buffer, target);
        if extend {
            self.selection.head = target;
        } else {
            self.selection = Selection::caret(target);
        }
        self.goal = goal;
    }

    /// Selects everything within the bounds.
    pub fn select_all(&mut self, buffer: &Buffer) {
        self.sync(buffer);
        let b = self.bounds(buffer);
        self.selection = Selection::new(b.start, b.end);
        self.goal = None;
    }

    /// Selects the word at the caret, if nothing is selected yet.
    pub fn select_word(&mut self, buffer: &Buffer) {
        self.sync(buffer);
        if self.selection.is_empty() {
            let at = self.selection.head;
            self.select_word_at(buffer, at);
        }
    }

    /// A double click: selects the word at `offset` and returns it, for
    /// [`Cursor::extend_by_word`] while the button stays down.
    pub fn select_word_at(&mut self, buffer: &Buffer, offset: usize) -> Range<usize> {
        self.sync(buffer);
        let word = self.clip(buffer, buffer.word_at(self.clamp_to(buffer, offset)));
        self.selection = Selection::new(word.start, word.end);
        self.goal = None;
        word
    }

    /// A drag after a double click on `word`: the selection grows by whole
    /// words towards `offset`, `word` always inside it.
    pub fn extend_by_word(&mut self, buffer: &Buffer, word: Range<usize>, offset: usize) {
        self.sync(buffer);
        let there = self.clip(buffer, buffer.word_at(self.clamp_to(buffer, offset)));
        self.selection = if there.start < word.start {
            Selection::new(word.end, there.start)
        } else {
            Selection::new(word.start, there.end.max(word.end))
        };
        self.goal = None;
    }

    /// Selects the caret's line whole, `\n` included; again, the next line
    /// too.
    pub fn select_line(&mut self, buffer: &Buffer) {
        self.sync(buffer);
        let sel = self.selection.range();
        let lines = buffer.lines_of(sel.clone());
        let whole = whole_lines(buffer, lines.clone());
        let range = if !self.selection.is_empty() && sel == whole {
            whole_lines(buffer, lines.start..lines.end + 1)
        } else {
            whole
        };
        let range = self.clip(buffer, range);
        self.selection = Selection::new(range.start, range.end);
        self.goal = None;
    }

    /// A triple click: the line at `offset`, whole.
    pub fn select_line_at(&mut self, buffer: &Buffer, offset: usize) {
        self.set_caret(buffer, offset);
        self.select_line(buffer);
    }

    /// The selected text.
    pub fn selected_text(&self, buffer: &Buffer) -> String {
        buffer.slice(self.selection.range()).into_owned()
    }

    // ----- editing ------------------------------------------------------------

    /// Applies `edits` (ranges in the current text, already cut to the
    /// bounds) as one undo step and puts the selection at `after` (in the
    /// text the edits leave).
    fn commit(
        &mut self,
        buffer: &mut Buffer,
        edits: Vec<(Range<usize>, String)>,
        kind: EditKind,
        after: Selection,
    ) -> bool {
        let revision = buffer.revision();
        if !buffer.transact(edits, kind, Some(self.selection), Some(after)) {
            return false;
        }
        if let (Some(w), Some(edits)) = (&mut self.window, buffer.edits_since(revision)) {
            for edit in edits {
                *w = edit.map_range(w.clone());
            }
        }
        self.revision = buffer.revision();
        self.selection = after;
        self.goal = None;
        self.clamp_selection(buffer);
        true
    }

    /// Replaces the selection with `text` and leaves the caret after it.
    fn replace_selection(&mut self, buffer: &mut Buffer, text: &str, kind: EditKind) -> bool {
        let range = self.clip(buffer, self.selection.range());
        let caret = range.start + text.len();
        self.commit(
            buffer,
            vec![(range, text.to_string())],
            kind,
            Selection::caret(caret),
        )
    }

    /// Deletes `range` (cut to the bounds), the caret left where it was.
    fn delete_range(&mut self, buffer: &mut Buffer, range: Range<usize>, kind: EditKind) -> bool {
        let range = self.clip(buffer, range);
        if range.is_empty() {
            return false;
        }
        let at = range.start;
        self.commit(
            buffer,
            vec![(range, String::new())],
            kind,
            Selection::caret(at),
        )
    }

    /// Replaces `range` with `text` as a step of its own, leaving the caret
    /// after the new text: what a completion or a snippet applies.
    pub fn replace(&mut self, buffer: &mut Buffer, range: Range<usize>, text: &str) -> bool {
        self.sync(buffer);
        let text = crate::normalise_line_endings(text);
        let range = self.clip(buffer, buffer.clamp(range.start)..buffer.clamp(range.end));
        let caret = range.start + text.len();
        self.commit(
            buffer,
            vec![(range, text.into_owned())],
            EditKind::Other,
            Selection::caret(caret),
        )
    }

    /// Types `text` over the selection. Consecutive typing at a bare caret
    /// is one undo step; text with a line break, or typed over a selection,
    /// is a step of its own.
    pub fn insert(&mut self, buffer: &mut Buffer, text: &str) -> bool {
        self.sync(buffer);
        let text = crate::normalise_line_endings(text);
        let kind = if self.selection.is_empty() && !text.contains('\n') {
            EditKind::Typing
        } else {
            EditKind::Other
        };
        self.replace_selection(buffer, &text, kind)
    }

    /// Pastes `clip`: a whole line goes in above the caret's line (when
    /// nothing is selected), anything else over the selection.
    pub fn paste(&mut self, buffer: &mut Buffer, clip: &Clip) -> bool {
        self.sync(buffer);
        let text = crate::normalise_line_endings(&clip.text);
        if clip.whole_line && self.selection.is_empty() {
            let at = buffer.line_start(buffer.line_of(self.selection.head));
            let at = self.clamp_to(buffer, at);
            let caret = self.selection.head + text.len();
            return self.commit(
                buffer,
                vec![(at..at, text.into_owned())],
                EditKind::Other,
                Selection::caret(caret),
            );
        }
        self.replace_selection(buffer, &text, EditKind::Other)
    }

    /// The selection, or without one the caret's whole line.
    pub fn copy(&mut self, buffer: &Buffer) -> Clip {
        self.sync(buffer);
        if !self.selection.is_empty() {
            return Clip {
                text: self.selected_text(buffer),
                whole_line: false,
            };
        }
        let lines = buffer.lines_of(self.selection.range());
        let range = self.clip(buffer, whole_lines(buffer, lines));
        let mut text = buffer.slice(range).into_owned();
        if !text.ends_with('\n') {
            text.push('\n');
        }
        Clip {
            text,
            whole_line: true,
        }
    }

    /// [`Cursor::copy`], then the selection or the line is deleted.
    pub fn cut(&mut self, buffer: &mut Buffer) -> Clip {
        let clip = self.copy(buffer);
        if clip.whole_line {
            self.delete_line(buffer);
        } else {
            let range = self.selection.range();
            self.delete_range(buffer, range, EditKind::Other);
        }
        clip
    }

    /// Enter: a line break, the new line indented as the caret's line, one
    /// level deeper after an opening bracket; between a bracket pair the
    /// closer goes on a line of its own. Blanks before the caret are taken
    /// off the line it leaves.
    pub fn newline(&mut self, buffer: &mut Buffer) -> bool {
        self.sync(buffer);
        let sel = self.clip(buffer, self.selection.range());
        let line = buffer.line_of(sel.start);
        let line_start = buffer.line_start(line);
        let ws = buffer.leading_whitespace(line);
        let indent = buffer
            .slice(ws.start..ws.end.min(sel.start).max(ws.start))
            .into_owned();
        let before = buffer.slice(line_start..sel.start);
        let kept = before.trim_end_matches([' ', '\t']);
        // Blanks before the caret go, unless they are the indentation the
        // new line takes over.
        let start = if kept.is_empty() {
            line_start
        } else {
            line_start + kept.len()
        };
        let range = self.clip(buffer, start..sel.end);
        let unit = buffer.indent.unit();
        let closer = match kept.chars().last() {
            Some('{') => Some('}'),
            Some('[') => Some(']'),
            Some('(') => Some(')'),
            _ => None,
        };
        let mut text = format!("\n{indent}");
        let caret;
        match closer {
            Some(close) if buffer.char_at(sel.end) == Some(close) => {
                text.push_str(&unit);
                caret = range.start + text.len();
                text.push('\n');
                text.push_str(&indent);
            }
            Some(_) => {
                text.push_str(&unit);
                caret = range.start + text.len();
            }
            None => caret = range.start + text.len(),
        }
        self.commit(
            buffer,
            vec![(range, text)],
            EditKind::Other,
            Selection::caret(caret),
        )
    }

    /// Backspace: the selection, or the grapheme cluster before the caret;
    /// in an indentation of spaces, back to the previous indent stop.
    pub fn backspace(&mut self, buffer: &mut Buffer) -> bool {
        self.sync(buffer);
        let sel = self.selection;
        if !sel.is_empty() {
            return self.delete_range(buffer, sel.range(), EditKind::Other);
        }
        let head = sel.head;
        let line_start = buffer.line_start(buffer.line_of(head));
        let before = buffer.slice(line_start..head);
        let width = buffer.indent.width.max(1);
        let start =
            if !buffer.indent.use_tabs && !before.is_empty() && before.bytes().all(|b| b == b' ') {
                let col = before.len();
                line_start + (col - 1) / width * width
            } else {
                buffer.prev_grapheme(head)
            };
        self.delete_range(buffer, start..head, EditKind::Backspace)
    }

    /// Delete: the selection, or the grapheme cluster after the caret.
    pub fn delete(&mut self, buffer: &mut Buffer) -> bool {
        self.sync(buffer);
        let sel = self.selection;
        if !sel.is_empty() {
            return self.delete_range(buffer, sel.range(), EditKind::Other);
        }
        let end = buffer.next_grapheme(sel.head);
        self.delete_range(buffer, sel.head..end, EditKind::Delete)
    }

    /// Ctrl+Backspace: the selection, or back to where Ctrl+Left would go.
    pub fn delete_word_left(&mut self, buffer: &mut Buffer) -> bool {
        self.sync(buffer);
        let sel = self.selection;
        let range = if sel.is_empty() {
            buffer.word_left(sel.head)..sel.head
        } else {
            sel.range()
        };
        self.delete_range(buffer, range, EditKind::Other)
    }

    /// Ctrl+Delete: the selection, or on to where Ctrl+Right would go.
    pub fn delete_word_right(&mut self, buffer: &mut Buffer) -> bool {
        self.sync(buffer);
        let sel = self.selection;
        let range = if sel.is_empty() {
            sel.head..buffer.word_right(sel.head)
        } else {
            sel.range()
        };
        self.delete_range(buffer, range, EditKind::Other)
    }

    /// The lines the selection touches, less any that reach outside the
    /// bounds (a window that starts or ends mid-line keeps those lines'
    /// starts out of reach).
    fn lines_in_bounds(&self, buffer: &Buffer) -> Range<usize> {
        let b = self.bounds(buffer);
        let lines = buffer.lines_of(self.selection.range());
        let mut first = lines.start;
        if buffer.line_start(first) < b.start {
            first += 1;
        }
        first..lines.end.max(first)
    }

    /// Edits every line of the selection at once and keeps the selection on
    /// the same text, its start leaning left so a selection from a line
    /// start takes in what is inserted there.
    fn edit_lines(&mut self, buffer: &mut Buffer, edits: Vec<(Range<usize>, String)>) -> bool {
        let sel = self.selection;
        let as_edits: Vec<Edit> = edits
            .iter()
            .map(|(r, t)| Edit::new(r.clone(), t.clone()))
            .collect();
        let map = |at: usize, bias: Bias| {
            as_edits
                .iter()
                .rev()
                .fold(at, |at, edit| edit.map(at, bias))
        };
        let after = if sel.is_empty() {
            Selection::caret(map(sel.head, Bias::Right))
        } else {
            let (start, end) = (map(sel.start(), Bias::Left), map(sel.end(), Bias::Right));
            if sel.is_reversed() {
                Selection::new(end, start)
            } else {
                Selection::new(start, end)
            }
        };
        self.commit(buffer, edits, EditKind::Other, after)
    }

    /// Tab: with a selection, indents its lines by one level; at a bare
    /// caret, inserts spaces to the next indent stop (or a tab).
    pub fn indent(&mut self, buffer: &mut Buffer) -> bool {
        self.sync(buffer);
        if self.selection.is_empty() {
            let indent = buffer.indent;
            let text = if indent.use_tabs {
                "\t".to_string()
            } else {
                let width = indent.width.max(1);
                let col = buffer.column(self.selection.head);
                " ".repeat(width - col % width)
            };
            return self.replace_selection(buffer, &text, EditKind::Typing);
        }
        let unit = buffer.indent.unit();
        let edits = self
            .lines_in_bounds(buffer)
            .filter(|&l| !buffer.line_range(l).is_empty())
            .map(|l| {
                let at = buffer.line_start(l);
                (at..at, unit.clone())
            })
            .collect();
        self.edit_lines(buffer, edits)
    }

    /// Shift+Tab: takes one level of indentation off the selection's lines
    /// (the caret's line without a selection).
    pub fn outdent(&mut self, buffer: &mut Buffer) -> bool {
        self.sync(buffer);
        let width = buffer.indent.width.max(1);
        let edits = self
            .lines_in_bounds(buffer)
            .filter_map(|l| {
                let ws = buffer.leading_whitespace(l);
                let text = buffer.slice(ws.clone());
                let mut col = 0;
                let mut n = 0;
                for b in text.bytes() {
                    if col >= width {
                        break;
                    }
                    col = if b == b'\t' {
                        (col / width + 1) * width
                    } else {
                        col + 1
                    };
                    n += 1;
                }
                let range = self.clip(buffer, ws.start..ws.start + n);
                (!range.is_empty()).then(|| (range, String::new()))
            })
            .collect();
        self.edit_lines(buffer, edits)
    }

    /// Toggles a `//` comment on the selection's lines: removed when every
    /// non-blank one has it, otherwise added to all of them at their
    /// smallest indentation.
    pub fn toggle_comment(&mut self, buffer: &mut Buffer) -> bool {
        self.sync(buffer);
        let b = self.bounds(buffer);
        let lines: Vec<usize> = self
            .lines_in_bounds(buffer)
            .filter(|&l| !buffer.is_blank_line(l) && buffer.line_end(l) <= b.end)
            .collect();
        if lines.is_empty() {
            return false;
        }
        let commented = lines.iter().all(|&l| {
            let ws = buffer.leading_whitespace(l);
            buffer.slice(ws.end..buffer.line_end(l)).starts_with("//")
        });
        let edits = if commented {
            lines
                .iter()
                .map(|&l| {
                    let at = buffer.leading_whitespace(l).end;
                    let space = buffer.char_at(at + 2) == Some(' ');
                    (at..at + 2 + usize::from(space), String::new())
                })
                .collect()
        } else {
            let depth = lines
                .iter()
                .map(|&l| buffer.leading_whitespace(l).len())
                .min()
                .unwrap_or(0);
            lines
                .iter()
                .map(|&l| {
                    let at = buffer.line_start(l) + depth;
                    (at..at, "// ".to_string())
                })
                .collect()
        };
        self.edit_lines(buffer, edits)
    }

    /// Deletes the selection's lines whole; the caret goes to the line that
    /// takes their place, at the same column. The line break after the lines
    /// goes with them, or the one before when there is none after (or it is
    /// outside the bounds); with neither in bounds only the lines' text goes.
    pub fn delete_line(&mut self, buffer: &mut Buffer) -> bool {
        self.sync(buffer);
        let lines = buffer.lines_of(self.selection.range());
        let column = buffer.column(self.selection.head);
        let text = buffer.line_start(lines.start)..buffer.line_end(lines.end - 1);
        let mut options = Vec::new();
        if lines.end < buffer.line_count() {
            // With the break after: the next line moves up.
            let range = text.start..buffer.line_start(lines.end);
            let next = buffer.offset_at_column(lines.end, column);
            options.push((range.clone(), range.start + (next - range.end)));
        }
        if lines.start > 0 {
            // With the break before: the caret goes up a line.
            let prev = lines.start - 1;
            let range = buffer.line_end(prev)..text.end;
            options.push((range, buffer.offset_at_column(prev, column)));
        }
        let (range, caret) = options
            .into_iter()
            .find(|(range, _)| self.clip(buffer, range.clone()) == *range)
            .unwrap_or_else(|| {
                let range = self.clip(buffer, text);
                let at = range.start;
                (range, at)
            });
        if range.is_empty() {
            return false;
        }
        self.commit(
            buffer,
            vec![(range, String::new())],
            EditKind::Other,
            Selection::caret(caret),
        )
    }

    /// Duplicates the selection after itself and selects the copy; without
    /// a selection, the caret's line goes in again below it, the caret
    /// following into the copy.
    pub fn duplicate(&mut self, buffer: &mut Buffer) -> bool {
        self.sync(buffer);
        let sel = self.selection;
        if !sel.is_empty() {
            let range = self.clip(buffer, sel.range());
            let text = buffer.slice(range.clone()).into_owned();
            let copy = range.end..range.end + text.len();
            let after = if sel.is_reversed() {
                Selection::new(copy.end, copy.start)
            } else {
                Selection::new(copy.start, copy.end)
            };
            return self.commit(
                buffer,
                vec![(range.end..range.end, text)],
                EditKind::Other,
                after,
            );
        }
        let lines = buffer.lines_of(sel.range());
        let block = self.clip(
            buffer,
            buffer.line_start(lines.start)..buffer.line_end(lines.end - 1),
        );
        let text = format!("\n{}", buffer.slice(block.clone()));
        let caret = sel.head + text.len();
        self.commit(
            buffer,
            vec![(block.end..block.end, text)],
            EditKind::Other,
            Selection::caret(caret),
        )
    }

    /// Alt+Up: swaps the selection's lines with the line above them. False
    /// at the top, or when that line is outside the bounds.
    pub fn move_lines_up(&mut self, buffer: &mut Buffer) -> bool {
        self.sync(buffer);
        let lines = buffer.lines_of(self.selection.range());
        if lines.start == 0 {
            return false;
        }
        let above = lines.start - 1;
        let range = buffer.line_start(above)..buffer.line_end(lines.end - 1);
        if self.clip(buffer, range.clone()) != range {
            return false;
        }
        let moved = buffer.line_start(lines.start)..range.end;
        let text = format!("{}\n{}", buffer.slice(moved.clone()), buffer.line(above));
        let shift = moved.start - range.start;
        // The moved lines' offsets, and the line start after them where a
        // selection of whole lines ends, go up; nothing else moves.
        let map = |at: usize| {
            if (moved.start..=moved.end + 1).contains(&at) {
                at - shift
            } else {
                at
            }
        };
        let sel = self.selection;
        let after = Selection::new(map(sel.anchor), map(sel.head));
        self.commit(buffer, vec![(range, text)], EditKind::Other, after)
    }

    /// Alt+Down: swaps the selection's lines with the line below them.
    pub fn move_lines_down(&mut self, buffer: &mut Buffer) -> bool {
        self.sync(buffer);
        let lines = buffer.lines_of(self.selection.range());
        if lines.end >= buffer.line_count() {
            return false;
        }
        let below = lines.end;
        let range = buffer.line_start(lines.start)..buffer.line_end(below);
        if self.clip(buffer, range.clone()) != range {
            return false;
        }
        let moved = range.start..buffer.line_end(lines.end - 1);
        let text = format!("{}\n{}", buffer.line(below), buffer.slice(moved.clone()));
        let shift = buffer.line_range(below).len() + 1;
        let map = |at: usize| {
            if (moved.start..=moved.end + 1).contains(&at) {
                at + shift
            } else {
                at
            }
        };
        let sel = self.selection;
        let after = Selection::new(map(sel.anchor), map(sel.head));
        self.commit(buffer, vec![(range, text)], EditKind::Other, after)
    }

    /// Undoes the buffer's last step and restores the selection it started
    /// from. False when there was nothing to undo.
    pub fn undo(&mut self, buffer: &mut Buffer) -> bool {
        self.sync(buffer);
        let revision = buffer.revision();
        let Some(selection) = buffer.undo() else {
            return false;
        };
        self.restore(buffer, revision, selection);
        true
    }

    /// Redoes the last undone step and restores the selection it left.
    pub fn redo(&mut self, buffer: &mut Buffer) -> bool {
        self.sync(buffer);
        let revision = buffer.revision();
        let Some(selection) = buffer.redo() else {
            return false;
        };
        self.restore(buffer, revision, selection);
        true
    }

    fn restore(&mut self, buffer: &Buffer, revision: u64, selection: Selection) {
        if let (Some(w), Some(edits)) = (&mut self.window, buffer.edits_since(revision)) {
            for edit in edits {
                *w = edit.map_range(w.clone());
            }
        }
        self.revision = buffer.revision();
        self.selection = selection;
        self.goal = None;
        self.clamp_selection(buffer);
    }
}

/// `lines` whole, with the line break after the last one (the text's end
/// for the last line).
fn whole_lines(buffer: &Buffer, lines: Range<usize>) -> Range<usize> {
    let start = buffer.line_start(lines.start);
    let end = if lines.end < buffer.line_count() {
        buffer.line_start(lines.end)
    } else {
        buffer.len()
    };
    start..end
}

#[cfg(test)]
mod tests;
