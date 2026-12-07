//! The buffer: the text on a rope, its revision and the log of edits that
//! reached it, the undo history and the saved marker, and the file's own
//! line ending and byte order mark.
//!
//! Every offset is a byte offset into the text with `\n` line endings, the
//! currency of the other crates (Flow blocks, diagnostics and highlight spans
//! are all byte ranges of the file's text). A `\r\n` file is read as `\n` and
//! written back as `\r\n`, so no offset ever has to step over a `\r`. A file
//! mixing the two keeps each line's own ending; only line breaks the user
//! adds take the ending most of its lines use.
//!
//! The buffer holds no caret. Several views may share one (the Source editor
//! and Flow's embedded editor of one block), each with its own
//! [`Cursor`](crate::Cursor), which reads the edit log to follow what the
//! others did.

use crate::edit::Edit;
use crate::history::{Change, EditKind, History};
use crate::indent::Indent;
use crate::selection::Selection;
use ropey::Rope;
use std::borrow::Cow;
use std::collections::VecDeque;
use std::io;
use std::ops::Range;
use std::path::Path;
use std::time::Duration;
use unicode_segmentation::{GraphemeCursor, GraphemeIncomplete, UnicodeSegmentation};

/// How many edits the log keeps for views and parsers that catch up late.
/// One further behind is told to start over from the whole text.
const LOG_CAPACITY: usize = 4096;

/// A position as line and byte column, both zero-based.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Point {
    pub line: usize,
    /// Bytes from the start of the line.
    pub column: usize,
}

impl Point {
    pub fn new(line: usize, column: usize) -> Point {
        Point { line, column }
    }
}

/// The line ending a file is written with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineEnding {
    #[default]
    Lf,
    CrLf,
}

impl LineEnding {
    /// The ending most of `raw`'s lines use: a single stray `\r\n` in a Unix
    /// file must not turn every line on the next save. A file without line
    /// breaks is `Lf`.
    pub fn detect(raw: &str) -> LineEnding {
        let breaks = raw.matches('\n').count();
        let crlf = raw.matches("\r\n").count();
        if crlf * 2 > breaks {
            LineEnding::CrLf
        } else {
            LineEnding::Lf
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            LineEnding::Lf => "\n",
            LineEnding::CrLf => "\r\n",
        }
    }
}

/// For a file (without its byte order mark) that mixes `\r\n` and `\n` line
/// endings: whether each line ends with `\r\n` (the last, without a break,
/// `false`). `None` when it does not mix them.
fn crlf_lines(raw: &str) -> Option<Vec<bool>> {
    let breaks = raw.matches('\n').count();
    let crlf = raw.matches("\r\n").count();
    if crlf == 0 || crlf == breaks {
        return None;
    }
    let mut lines: Vec<bool> = raw.split('\n').map(|l| l.ends_with('\r')).collect();
    // The last line has no break; a `\r` ending it is its own text.
    if let Some(last) = lines.last_mut() {
        *last = false;
    }
    Some(lines)
}

/// `text` with every `\r\n` made `\n` (a lone `\r` stays): how text from a
/// file or the clipboard enters the buffer.
pub fn normalise_line_endings(text: &str) -> Cow<'_, str> {
    if text.contains("\r\n") {
        text.replace("\r\n", "\n").into()
    } else {
        text.into()
    }
}

/// What a character is to the word motions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CharClass {
    /// Spaces, tabs, line breaks.
    Blank,
    /// Letters, digits, `_`, and a `-` between two of them (Typst
    /// identifiers are kebab-case: `#set-page` is one word).
    Word,
    /// Everything else.
    Punct,
}

impl CharClass {
    pub fn of(c: char) -> CharClass {
        if c.is_whitespace() {
            CharClass::Blank
        } else if c.is_alphanumeric() || c == '_' {
            CharClass::Word
        } else {
            CharClass::Punct
        }
    }
}

/// The text of one open file and everything about it that is not a view's.
#[derive(Clone, Debug)]
pub struct Buffer {
    rope: Rope,
    /// Bumped once per applied [`Edit`], undo and redo included.
    revision: u64,
    /// The last edits, each with the revision it produced.
    log: VecDeque<(u64, Edit)>,
    /// The revision before the oldest edit in `log`: callers at or after it
    /// can be told everything since.
    log_floor: u64,
    history: History,
    line_ending: LineEnding,
    /// For a file mixing `\r\n` and `\n`: whether each line ends with
    /// `\r\n`, kept in step with the edits so lines not edited are written
    /// back as they were. `None` when every line uses `line_ending`.
    crlf_lines: Option<Vec<bool>>,
    bom: bool,
    /// How this document indents; every indenting command reads it.
    pub indent: Indent,
}

impl Default for Buffer {
    fn default() -> Self {
        Buffer::new("")
    }
}

impl Buffer {
    /// A buffer holding a file's text: a leading byte order mark is taken
    /// off and `\r\n` endings become `\n`, both remembered for
    /// [`Buffer::file_text`]. The indentation is detected from the text,
    /// Typst's two spaces when it has none.
    pub fn new(raw: &str) -> Buffer {
        let (bom, body) = match raw.strip_prefix('\u{feff}') {
            Some(rest) => (true, rest),
            None => (false, raw),
        };
        let text = normalise_line_endings(body);
        Buffer {
            rope: Rope::from_str(&text),
            revision: 0,
            log: VecDeque::new(),
            log_floor: 0,
            history: History::default(),
            line_ending: LineEnding::detect(body),
            crlf_lines: crlf_lines(body),
            bom,
            indent: Indent::detect(&text).unwrap_or_default(),
        }
    }

    /// Reads a UTF-8 file. Other encodings fail with `InvalidData`.
    pub fn open(path: &Path) -> io::Result<Buffer> {
        let bytes = std::fs::read(path)?;
        let raw =
            String::from_utf8(bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        Ok(Buffer::new(&raw))
    }

    /// Writes [`Buffer::file_text`] to `path` ([`write_atomically`]) and marks the buffer
    /// saved.
    pub fn save(&mut self, path: &Path) -> io::Result<()> {
        write_atomically(path, self.file_text().as_bytes())?;
        self.mark_saved();
        Ok(())
    }

    /// The bytes to write: the text with the file's line endings and byte
    /// order mark put back. In a file that mixes `\r\n` and `\n` each line
    /// keeps the ending it was read with; a line break added since takes
    /// [`Buffer::line_ending`], the one most lines used.
    pub fn file_text(&self) -> String {
        let text = self.text();
        let mut out = String::with_capacity(text.len() + 3);
        if self.bom {
            out.push('\u{feff}');
        }
        match (&self.crlf_lines, self.line_ending) {
            (Some(crlf), _) => {
                for (i, line) in text.split('\n').enumerate() {
                    if i > 0 {
                        out.push_str(if crlf[i - 1] { "\r\n" } else { "\n" });
                    }
                    out.push_str(line);
                }
            }
            (None, LineEnding::Lf) => out.push_str(&text),
            (None, LineEnding::CrLf) => out.push_str(&text.replace('\n', "\r\n")),
        }
        out
    }

    /// The ending new line breaks are written with: the file's, or the one most of its lines
    /// use when it mixes them.
    pub fn line_ending(&self) -> LineEnding {
        self.line_ending
    }

    /// Writes every line with `ending` from now on, a mixed file's included.
    pub fn set_line_ending(&mut self, ending: LineEnding) {
        self.line_ending = ending;
        self.crlf_lines = None;
    }

    /// Whether the file mixes `\r\n` and `\n` line endings, which
    /// [`Buffer::file_text`] keeps line by line.
    pub fn has_mixed_line_endings(&self) -> bool {
        self.crlf_lines
            .as_ref()
            .is_some_and(|crlf| crlf.contains(&true) && crlf.contains(&false))
    }

    pub fn has_bom(&self) -> bool {
        self.bom
    }

    pub fn set_bom(&mut self, bom: bool) {
        self.bom = bom;
    }

    /// Takes in what the file holds now (it changed on disk) as one undo
    /// step, replacing only the span between what the two texts share at
    /// either end so carets and tracked ranges outside it stay put. The
    /// file's line ending and byte order mark are adopted and the buffer is
    /// left clean.
    pub fn reload(&mut self, raw: &str) {
        let fresh = Buffer::new(raw);
        self.set_text(&fresh.text());
        self.line_ending = fresh.line_ending;
        self.crlf_lines = fresh.crlf_lines;
        self.bom = fresh.bom;
        self.mark_saved();
    }

    /// Replaces the whole text with `text` (`\n` endings) as one undo step,
    /// touching only the span that differs. False when nothing did.
    pub fn set_text(&mut self, text: &str) -> bool {
        let old = self.text();
        let (a, b) = (old.as_bytes(), text.as_bytes());
        let mut start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
        while !old.is_char_boundary(start) || !text.is_char_boundary(start) {
            start -= 1;
        }
        let room = a.len().min(b.len()) - start;
        let mut tail = a
            .iter()
            .rev()
            .zip(b.iter().rev())
            .take(room)
            .take_while(|(x, y)| x == y)
            .count();
        while !old.is_char_boundary(a.len() - tail) || !text.is_char_boundary(b.len() - tail) {
            tail -= 1;
        }
        let range = start..a.len() - tail;
        let new = &text[start..b.len() - tail];
        self.transact(vec![(range, new.to_string())], EditKind::Other, None, None)
    }

    // ----- the text -----------------------------------------------------------

    /// The whole text, `\n` line endings: what the compiler and the
    /// highlighter are given.
    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    pub fn rope(&self) -> &Rope {
        &self.rope
    }

    /// The length in bytes.
    pub fn len(&self) -> usize {
        self.rope.len_bytes()
    }

    pub fn is_empty(&self) -> bool {
        self.rope.len_bytes() == 0
    }

    /// The text of a byte range.
    pub fn slice(&self, range: Range<usize>) -> Cow<'_, str> {
        self.rope.byte_slice(range).into()
    }

    /// The character starting at byte `offset`.
    pub fn char_at(&self, offset: usize) -> Option<char> {
        if offset >= self.len() {
            return None;
        }
        Some(self.rope.char(self.rope.byte_to_char(offset)))
    }

    /// The character ending at byte `offset`.
    pub fn char_before(&self, offset: usize) -> Option<char> {
        let offset = offset.min(self.len());
        if offset == 0 {
            return None;
        }
        Some(self.rope.char(self.rope.byte_to_char(offset) - 1))
    }

    /// `offset` brought into the text and back to a character boundary.
    pub fn clamp(&self, offset: usize) -> usize {
        let offset = offset.min(self.len());
        self.rope.char_to_byte(self.rope.byte_to_char(offset))
    }

    // ----- lines --------------------------------------------------------------

    /// The number of lines, counting the empty one after a final `\n`.
    pub fn line_count(&self) -> usize {
        self.rope.len_lines()
    }

    fn last_line(&self) -> usize {
        self.line_count() - 1
    }

    /// The byte where `line` starts (the last line's for one past the end).
    pub fn line_start(&self, line: usize) -> usize {
        self.rope.line_to_byte(line.min(self.last_line()))
    }

    /// The byte where `line`'s text ends, before its `\n`.
    pub fn line_end(&self, line: usize) -> usize {
        let line = line.min(self.last_line());
        if line < self.last_line() {
            self.rope.line_to_byte(line + 1) - 1
        } else {
            self.len()
        }
    }

    /// `line`'s text as a byte range, without its `\n`.
    pub fn line_range(&self, line: usize) -> Range<usize> {
        self.line_start(line)..self.line_end(line)
    }

    /// `line`'s text without its `\n`, borrowed when the rope holds it in
    /// one piece.
    pub fn line(&self, line: usize) -> Cow<'_, str> {
        self.slice(self.line_range(line))
    }

    /// The line `offset` is on.
    pub fn line_of(&self, offset: usize) -> usize {
        self.rope.byte_to_line(offset.min(self.len()))
    }

    pub fn point(&self, offset: usize) -> Point {
        let offset = offset.min(self.len());
        let line = self.line_of(offset);
        Point::new(line, offset - self.line_start(line))
    }

    /// The offset of `point`, the line clamped to the text and the column to
    /// the line (and back to a character boundary).
    pub fn offset(&self, point: Point) -> usize {
        let range = self.line_range(point.line);
        self.clamp((range.start + point.column).min(range.end))
    }

    /// The lines a byte range touches. A range that ends at a line start
    /// (having taken the `\n` before it) does not touch that line, unless
    /// it is empty.
    pub fn lines_of(&self, range: Range<usize>) -> Range<usize> {
        let first = self.line_of(range.start);
        let mut last = self.line_of(range.end);
        if last > first && range.end == self.line_start(last) {
            last -= 1;
        }
        first..last + 1
    }

    /// The leading spaces and tabs of `line`, as a byte range.
    pub fn leading_whitespace(&self, line: usize) -> Range<usize> {
        let start = self.line_start(line);
        let n = self
            .line(line)
            .bytes()
            .take_while(|b| *b == b' ' || *b == b'\t')
            .count();
        start..start + n
    }

    /// Whether `line` holds nothing but spaces and tabs.
    pub fn is_blank_line(&self, line: usize) -> bool {
        self.leading_whitespace(line).end == self.line_end(line)
    }

    /// The display column of `offset` on its line: grapheme clusters count
    /// one, tabs run to the next multiple of the indent width. This is the
    /// column vertical motion keeps; a view with wide glyphs may keep its own.
    pub fn column(&self, offset: usize) -> usize {
        let offset = self.clamp(offset);
        let line = self.line_of(offset);
        let rel = offset - self.line_start(line);
        let mut col = 0;
        for (i, g) in self.line(line).grapheme_indices(true) {
            if i >= rel {
                break;
            }
            col = self.advance(col, g);
        }
        col
    }

    /// The offset on `line` at display column `column`, or the last grapheme
    /// boundary before it (the line's end when the line is shorter).
    pub fn offset_at_column(&self, line: usize, column: usize) -> usize {
        let start = self.line_start(line);
        let text = self.line(line);
        let mut col = 0;
        for (i, g) in text.grapheme_indices(true) {
            let next = self.advance(col, g);
            if next > column {
                return start + i;
            }
            col = next;
        }
        start + text.len()
    }

    fn advance(&self, col: usize, grapheme: &str) -> usize {
        if grapheme == "\t" {
            let tab = self.indent.width.max(1);
            (col / tab + 1) * tab
        } else {
            col + 1
        }
    }

    // ----- graphemes and words ------------------------------------------------

    /// The start of the grapheme cluster before `offset` (0 at the start).
    pub fn prev_grapheme(&self, offset: usize) -> usize {
        let offset = self.clamp(offset);
        if offset == 0 {
            return 0;
        }
        // Stepping across the rope's chunks, after ropey's
        // `examples/graphemes_step.rs`.
        let (mut chunk, mut chunk_start, _, _) = self.rope.chunk_at_byte(offset);
        let mut cursor = GraphemeCursor::new(offset, self.len(), true);
        loop {
            match cursor.prev_boundary(chunk, chunk_start) {
                Ok(None) => return 0,
                Ok(Some(at)) => return at,
                Err(GraphemeIncomplete::PrevChunk) => {
                    let (c, s, _, _) = self.rope.chunk_at_byte(chunk_start - 1);
                    chunk = c;
                    chunk_start = s;
                }
                Err(GraphemeIncomplete::PreContext(at)) => {
                    let (c, s, _, _) = self.rope.chunk_at_byte(at - 1);
                    cursor.provide_context(c, s);
                }
                Err(_) => unreachable!("prev_boundary asks only for earlier text"),
            }
        }
    }

    /// The end of the grapheme cluster at `offset` (the text's length at
    /// the end).
    pub fn next_grapheme(&self, offset: usize) -> usize {
        let offset = self.clamp(offset);
        if offset >= self.len() {
            return self.len();
        }
        let (mut chunk, mut chunk_start, _, _) = self.rope.chunk_at_byte(offset);
        let mut cursor = GraphemeCursor::new(offset, self.len(), true);
        loop {
            match cursor.next_boundary(chunk, chunk_start) {
                Ok(None) => return self.len(),
                Ok(Some(at)) => return at,
                Err(GraphemeIncomplete::NextChunk) => {
                    chunk_start += chunk.len();
                    chunk = self.rope.chunk_at_byte(chunk_start).0;
                }
                Err(GraphemeIncomplete::PreContext(at)) => {
                    let (c, s, _, _) = self.rope.chunk_at_byte(at - 1);
                    cursor.provide_context(c, s);
                }
                Err(_) => unreachable!("next_boundary asks only for neighbouring text"),
            }
        }
    }

    /// The class of the character at `offset`, `None` at the end.
    pub fn class_at(&self, offset: usize) -> Option<CharClass> {
        let c = self.char_at(offset)?;
        if c == '-' {
            let word = |c: Option<char>| c.is_some_and(|c| CharClass::of(c) == CharClass::Word);
            if word(self.char_before(offset)) && word(self.char_at(offset + 1)) {
                return Some(CharClass::Word);
            }
        }
        Some(CharClass::of(c))
    }

    /// The class of the grapheme cluster ending at `offset`, taken from its
    /// first character so a combining accent belongs to its letter.
    fn class_before(&self, offset: usize) -> Option<CharClass> {
        (offset > 0)
            .then(|| self.class_at(self.prev_grapheme(offset)))
            .flatten()
    }

    /// Where Ctrl+Left goes: over blanks, then over one run of a class,
    /// never past the line start; from the line start, to the end of the
    /// line before.
    pub fn word_left(&self, offset: usize) -> usize {
        let offset = self.clamp(offset);
        let floor = self.line_start(self.line_of(offset));
        if offset == floor {
            return self.prev_grapheme(offset);
        }
        let mut at = offset;
        while at > floor && self.class_before(at) == Some(CharClass::Blank) {
            at = self.prev_grapheme(at);
        }
        let class = self.class_before(at);
        while at > floor && self.class_before(at) == class {
            at = self.prev_grapheme(at);
        }
        at
    }

    /// Where Ctrl+Right goes: over blanks, then over one run of a class,
    /// never past the line end; from the line end, to the next line's start.
    pub fn word_right(&self, offset: usize) -> usize {
        let offset = self.clamp(offset);
        let ceiling = self.line_end(self.line_of(offset));
        if offset == ceiling {
            return self.next_grapheme(offset);
        }
        let mut at = offset;
        while at < ceiling && self.class_at(at) == Some(CharClass::Blank) {
            at = self.next_grapheme(at);
        }
        let class = self.class_at(at);
        while at < ceiling && self.class_at(at) == class {
            at = self.next_grapheme(at);
        }
        at
    }

    /// The word a double click at `offset` selects: the run of one class
    /// the offset is in or just after (a word preferred over what is beside
    /// it), within the line. Empty on an empty line.
    pub fn word_at(&self, offset: usize) -> Range<usize> {
        let offset = self.clamp(offset);
        let line = self.line_range(self.line_of(offset));
        let after = (offset < line.end).then(|| self.class_at(offset)).flatten();
        let before = (offset > line.start)
            .then(|| self.class_before(offset))
            .flatten();
        let class = match (before, after) {
            (_, Some(CharClass::Word)) | (Some(CharClass::Word), _) => CharClass::Word,
            (_, Some(c)) if c != CharClass::Blank => c,
            (Some(c), _) if c != CharClass::Blank => c,
            (_, Some(c)) | (Some(c), None) => c,
            (None, None) => return offset..offset,
        };
        let mut start = offset;
        while start > line.start && self.class_before(start) == Some(class) {
            start = self.prev_grapheme(start);
        }
        let mut end = offset;
        while end < line.end && self.class_at(end) == Some(class) {
            end = self.next_grapheme(end);
        }
        start..end
    }

    // ----- revisions and the edit log -----------------------------------------

    /// Bumped once per applied edit; never goes back, not even on undo.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Every edit applied after `revision`, oldest first, each range in the
    /// text the ones before it left: replay them through
    /// `typst_syntax::Source::edit` or [`Edit::map`]. `None` when the log no
    /// longer reaches back that far (start over from [`Buffer::text`]).
    pub fn edits_since(&self, revision: u64) -> Option<impl Iterator<Item = &Edit> + '_> {
        if revision < self.log_floor {
            return None;
        }
        let skip = self.log.partition_point(|(r, _)| *r <= revision);
        Some(self.log.iter().skip(skip).map(|(_, e)| e))
    }

    /// Applies one replacement and logs it, returning the text it replaced.
    /// In a file mixing line endings `breaks` gives whether each line break
    /// in `text` is `\r\n` (the usual ending when `None`), and it returns as
    /// well whether each break of the replaced text was, and each of
    /// `text`'s now is.
    fn apply_with_endings(
        &mut self,
        range: Range<usize>,
        text: &str,
        breaks: Option<&[bool]>,
    ) -> (String, Option<Vec<bool>>, Option<Vec<bool>>) {
        assert!(
            range.start <= range.end && range.end <= self.len(),
            "edit {range:?} outside a text of {} bytes",
            self.len()
        );
        assert!(
            self.clamp(range.start) == range.start && self.clamp(range.end) == range.end,
            "edit {range:?} splits a character"
        );
        let old = self.slice(range.clone()).into_owned();
        let mut endings = (None, None);
        if let Some(crlf) = &mut self.crlf_lines {
            // The breaks of lines `a..b` go and the edit's own come in; the
            // break ending line `b` stays, now ending the edit's last line.
            let a = self.rope.byte_to_line(range.start);
            let b = self.rope.byte_to_line(range.end);
            let added = text.matches('\n').count();
            let new: Vec<bool> = match breaks {
                Some(given) if given.len() == added => given.to_vec(),
                _ => vec![self.line_ending == LineEnding::CrLf; added],
            };
            let removed: Vec<bool> = crlf.splice(a..b, new.iter().copied()).collect();
            endings = (Some(removed), Some(new));
        }
        let start = self.rope.byte_to_char(range.start);
        let end = self.rope.byte_to_char(range.end);
        self.rope.remove(start..end);
        self.rope.insert(start, text);
        self.revision += 1;
        if self.log.len() == LOG_CAPACITY {
            if let Some((r, _)) = self.log.pop_front() {
                self.log_floor = r;
            }
        }
        self.log.push_back((self.revision, Edit::new(range, text)));
        (old, endings.0, endings.1)
    }

    // ----- editing and the history --------------------------------------------

    /// Replaces `range` with `text` as an undo step of its own, made without
    /// a caret (a formatter, a quick fix, an Inspector field). `\r\n` in
    /// `text` becomes `\n`. Returns where the new text lies.
    pub fn edit(&mut self, range: Range<usize>, text: &str) -> Range<usize> {
        let text = normalise_line_endings(text);
        let new = range.start..range.start + text.len();
        self.transact(
            vec![(range, text.into_owned())],
            EditKind::Other,
            None,
            None,
        );
        new
    }

    /// Applies several replacements as one undo step. The ranges are in the
    /// text as it is now and must not overlap (two may meet; an insertion
    /// at a replacement's start goes before it); they are applied back to
    /// front so each one's range is still right when its turn comes.
    /// `before` and `after` are the selections an undo and a redo restore,
    /// `after` in the text as the edits leave it. Text should use `\n`
    /// endings. False when there was nothing to do.
    pub fn transact(
        &mut self,
        mut edits: Vec<(Range<usize>, String)>,
        kind: EditKind,
        before: Option<Selection>,
        after: Option<Selection>,
    ) -> bool {
        edits.retain(|(range, text)| !(range.is_empty() && text.is_empty()));
        if edits.is_empty() {
            return false;
        }
        edits.sort_by_key(|(range, _)| (range.start, range.end));
        assert!(
            edits.windows(2).all(|w| w[0].0.end <= w[1].0.start),
            "overlapping edits in one step"
        );
        let mut changes = Vec::with_capacity(edits.len());
        for (range, text) in edits.into_iter().rev() {
            let at = range.start;
            let (old, old_crlf, new_crlf) = self.apply_with_endings(range, &text, None);
            changes.push(Change {
                at,
                old,
                new: text,
                old_crlf,
                new_crlf,
            });
        }
        self.history.record(changes, kind, before, after);
        true
    }

    /// Takes back the last step and returns the selection to restore: the
    /// one it started from, or a caret after the restored text when it was
    /// made without one. `None` when there is nothing to undo.
    pub fn undo(&mut self) -> Option<Selection> {
        let step = self.history.undo.pop()?;
        for c in step.changes.iter().rev() {
            self.apply_with_endings(c.at..c.at + c.new.len(), &c.old, c.old_crlf.as_deref());
        }
        let first = &step.changes[0];
        let selection = step
            .before
            .unwrap_or(Selection::caret(first.at + first.old.len()));
        self.history.redo.push(step);
        self.history.seal();
        Some(selection)
    }

    /// Makes the last undone step again and returns the selection it left.
    /// `None` when there is nothing to redo.
    pub fn redo(&mut self) -> Option<Selection> {
        let mut step = self.history.redo.pop()?;
        for c in &step.changes {
            self.apply_with_endings(c.at..c.at + c.old.len(), &c.new, c.new_crlf.as_deref());
        }
        let last = step.changes.last().expect("a step has changes");
        let selection = step
            .after
            .unwrap_or(Selection::caret(last.at + last.new.len()));
        step.sealed = true;
        self.history.undo.push(step);
        Some(selection)
    }

    pub fn can_undo(&self) -> bool {
        !self.history.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.history.redo.is_empty()
    }

    /// Ends the current undo step: whatever comes next starts a new one.
    /// Views call it when the caret is moved by hand.
    pub fn break_undo_group(&mut self) {
        self.history.seal();
    }

    /// How long a pause still lets typing join the step before it
    /// ([`GROUP_INTERVAL`](crate::GROUP_INTERVAL) by default).
    pub fn set_group_interval(&mut self, interval: Duration) {
        self.history.interval = interval;
    }

    /// Whether the text differs from the last save (or the load), decided by
    /// the history: undoing back to the saved state makes it clean again.
    pub fn is_dirty(&self) -> bool {
        self.history.is_dirty()
    }

    /// Records the current state as saved.
    pub fn mark_saved(&mut self) {
        self.history.mark_saved();
    }

    /// The file is gone from disk: the buffer counts as unsaved until it is written again.
    pub fn mark_unsaved(&mut self) {
        self.history.mark_unsaved();
    }
}

/// Writes `bytes` to `path` so that the file is either the old one or the new one, never a
/// truncated mix: a crash or a full disk in the middle of `std::fs::write` (which truncates
/// first) would lose the user's text. The bytes go to a temporary file beside the target,
/// are synced, and the temporary file is renamed over the target. A symbolic link is written
/// through (its target is replaced, the link kept), and an existing file keeps its
/// permissions.
pub fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write as _;
    let target = match std::fs::canonicalize(path) {
        Ok(target) => target,
        Err(e) if e.kind() == io::ErrorKind::NotFound => path.to_path_buf(),
        Err(e) => return Err(e),
    };
    let dir = match target.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => std::path::PathBuf::from("."),
    };
    let name = target
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a file path"))?;
    let temp = dir.join(format!(
        ".{}.{}.tyde-save",
        name.to_string_lossy(),
        std::process::id()
    ));
    let written = (|| {
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(bytes)?;
        if let Ok(meta) = std::fs::metadata(&target) {
            file.set_permissions(meta.permissions())?;
        }
        file.sync_all()?;
        std::fs::rename(&temp, &target)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written?;
    // The rename itself is durable once the directory is synced (best effort: not every
    // platform can open a directory).
    if let Ok(d) = std::fs::File::open(&dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("tyde-text-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn saving_replaces_the_file_whole_and_leaves_nothing_behind() {
        let dir = scratch("atomic");
        let path = dir.join("a.typ");
        std::fs::write(&path, "old text that is longer than the new one\r\n").unwrap();
        let mut buf = Buffer::open(&path).unwrap();
        buf.set_text("new\n");
        buf.save(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new\r\n");
        assert!(!buf.is_dirty());
        let names: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
        assert_eq!(names.len(), 1, "no temporary file is left");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn saving_writes_through_a_link_and_keeps_permissions() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = scratch("link");
        let real = dir.join("real.typ");
        let link = dir.join("link.typ");
        std::fs::write(&real, "a\n").unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o640)).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let mut buf = Buffer::open(&link).unwrap();
        buf.set_text("b\n");
        buf.save(&link).unwrap();
        assert!(std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "b\n");
        let mode = std::fs::metadata(&real).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o640);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_buffer_marked_unsaved_stays_dirty_until_saved() {
        let mut buf = Buffer::new("a");
        assert!(!buf.is_dirty());
        buf.mark_unsaved();
        assert!(buf.is_dirty());
        buf.mark_saved();
        assert!(!buf.is_dirty());
    }

    #[test]
    fn lines_break_at_lf_only() {
        let buf = Buffer::new("a\u{2028}b\rc\u{85}d\ne");
        assert_eq!(buf.line_count(), 2);
        assert_eq!(buf.line(0), "a\u{2028}b\rc\u{85}d");
        assert_eq!(buf.line(1), "e");
    }

    #[test]
    fn line_access_and_points() {
        let buf = Buffer::new("ab\nçd\n\nlast");
        assert_eq!(buf.line_count(), 4);
        assert_eq!(buf.line_range(1), 3..6);
        assert_eq!(buf.line(1), "çd");
        assert_eq!(buf.line(2), "");
        assert_eq!(buf.line_range(3), 8..12);
        assert_eq!(buf.point(5), Point::new(1, 2));
        assert_eq!(buf.point(12), Point::new(3, 4));
        assert_eq!(buf.offset(Point::new(1, 2)), 5);
        // Columns clamp to the line, and back to a character boundary.
        assert_eq!(buf.offset(Point::new(1, 99)), 6);
        assert_eq!(buf.offset(Point::new(1, 1)), 3);
        assert_eq!(buf.offset(Point::new(99, 0)), 8);
        assert_eq!(buf.line_of(2), 0);
        assert_eq!(buf.line_of(3), 1);
        assert_eq!(buf.line_of(999), 3);
        assert_eq!(buf.lines_of(0..3), 0..1);
        assert_eq!(buf.lines_of(0..4), 0..2);
        assert_eq!(buf.lines_of(3..3), 1..2);
    }

    #[test]
    fn a_final_newline_makes_an_empty_last_line() {
        let buf = Buffer::new("a\n");
        assert_eq!(buf.line_count(), 2);
        assert_eq!(buf.line_range(1), 2..2);
        let empty = Buffer::new("");
        assert_eq!(empty.line_count(), 1);
        assert_eq!(empty.line_range(0), 0..0);
    }

    #[test]
    fn crlf_and_bom_survive_a_round_trip() {
        let raw = "\u{feff}= Title\r\n\r\nBody\r\n";
        let buf = Buffer::new(raw);
        assert_eq!(buf.text(), "= Title\n\nBody\n");
        assert_eq!(buf.line_ending(), LineEnding::CrLf);
        assert!(buf.has_bom());
        assert_eq!(buf.file_text(), raw);
        assert_eq!(Buffer::new("a\nb\r\nc\n").line_ending(), LineEnding::Lf);
        assert_eq!(Buffer::new("a\nb\r\nc\r\n").line_ending(), LineEnding::CrLf);
    }

    #[test]
    fn a_mixed_file_keeps_the_endings_of_the_lines_not_edited() {
        // Three `\r\n`, two `\n`: `\r\n` is the majority, given to new line breaks.
        let raw = "a\r\nb\nc\r\nd\ne\r\n";
        let mut buf = Buffer::new(raw);
        assert!(buf.has_mixed_line_endings());
        assert_eq!(buf.line_ending(), LineEnding::CrLf);
        assert_eq!(buf.text(), "a\nb\nc\nd\ne\n");
        assert_eq!(buf.file_text(), raw);
        buf.edit(2..3, "bx");
        assert_eq!(buf.file_text(), "a\r\nbx\nc\r\nd\ne\r\n");
        // A break typed at the end of `d`: the new one is `\r\n`, `d`'s own `\n` ends `new`.
        buf.edit(8..8, "\nnew");
        assert_eq!(buf.file_text(), "a\r\nbx\nc\r\nd\r\nnew\ne\r\n");
        // Two lines joined: the second's break stays.
        buf.edit(4..5, "");
        assert_eq!(buf.file_text(), "a\r\nbxc\r\nd\r\nnew\ne\r\n");
        while buf.undo().is_some() {}
        assert_eq!(buf.file_text(), raw);
        // Reloading adopts the file's endings line by line.
        buf.reload("x\ny\r\n");
        assert!(buf.has_mixed_line_endings());
        assert_eq!(buf.file_text(), "x\ny\r\n");
        // Choosing an ending writes every line with it.
        buf.set_line_ending(LineEnding::Lf);
        assert!(!buf.has_mixed_line_endings());
        assert_eq!(buf.file_text(), "x\ny\n");
        assert!(!Buffer::new("a\r\nb\r\n").has_mixed_line_endings());
        assert!(!Buffer::new("a\nb\n").has_mixed_line_endings());
    }

    #[test]
    fn crlf_edits_are_written_back_with_crlf() {
        let mut buf = Buffer::new("a\r\nb\r\n");
        buf.edit(1..1, "x\r\ny");
        assert_eq!(buf.text(), "ax\ny\nb\n");
        assert_eq!(buf.file_text(), "ax\r\ny\r\nb\r\n");
    }

    #[test]
    fn graphemes_step_whole() {
        // e + combining acute, a family emoji (ZWJ sequence), a flag.
        let text = "e\u{301}👨‍👩‍👧🇫🇷x";
        let buf = Buffer::new(text);
        let mut stops = vec![0];
        let mut at = 0;
        while at < buf.len() {
            at = buf.next_grapheme(at);
            stops.push(at);
        }
        assert_eq!(stops, vec![0, 3, 21, 29, 30]);
        let mut back = vec![buf.len()];
        let mut at = buf.len();
        while at > 0 {
            at = buf.prev_grapheme(at);
            back.push(at);
        }
        stops.reverse();
        assert_eq!(back, stops);
    }

    #[test]
    fn graphemes_across_rope_chunks() {
        // Long enough that the rope splits it into several chunks.
        let unit = "a\u{301}🇫🇷";
        let text = unit.repeat(2000);
        let buf = Buffer::new(&text);
        assert!(buf.rope().chunks().count() > 1);
        let mut at = 0;
        let mut n = 0;
        while at < buf.len() {
            at = buf.next_grapheme(at);
            n += 1;
        }
        assert_eq!(n, 4000);
        while at > 0 {
            at = buf.prev_grapheme(at);
            n -= 1;
        }
        assert_eq!(n, 0);
    }

    #[test]
    fn words_stay_on_their_line() {
        let buf = Buffer::new("#set-page(width: 10cm)\n  next_one");
        assert_eq!(buf.word_right(0), 1);
        assert_eq!(buf.word_right(1), 9);
        assert_eq!(buf.word_right(9), 10);
        assert_eq!(buf.word_right(22), 23);
        assert_eq!(buf.word_right(23), 33);
        assert_eq!(buf.word_left(33), 25);
        assert_eq!(buf.word_left(25), 23);
        assert_eq!(buf.word_left(23), 22);
        assert_eq!(buf.word_left(9), 1);
        assert_eq!(buf.word_at(4), 1..9);
        assert_eq!(buf.word_at(9), 1..9);
        assert_eq!(buf.word_at(25), 25..33);
        assert_eq!(buf.word_at(24), 23..25);
        // A hyphen with a blank beside it is punctuation.
        let buf = Buffer::new("a - b");
        assert_eq!(buf.word_at(2), 2..3);
    }

    #[test]
    fn a_combining_accent_belongs_to_its_word() {
        let buf = Buffer::new("cafe\u{301} au");
        assert_eq!(buf.word_right(0), 6);
        assert_eq!(buf.word_at(2), 0..6);
    }

    #[test]
    fn display_columns_expand_tabs_and_count_graphemes() {
        let mut buf = Buffer::new("\tab\ne\u{301}x");
        buf.indent = Indent::spaces(4);
        assert_eq!(buf.column(1), 4);
        assert_eq!(buf.column(2), 5);
        assert_eq!(buf.offset_at_column(0, 2), 0);
        assert_eq!(buf.offset_at_column(0, 5), 2);
        assert_eq!(buf.offset_at_column(0, 50), 3);
        assert_eq!(buf.column(7), 1);
        assert_eq!(buf.offset_at_column(1, 1), 7);
    }

    #[test]
    fn the_log_reports_edits_in_order() {
        let mut buf = Buffer::new("hello");
        let r0 = buf.revision();
        buf.edit(5..5, " world");
        buf.edit(0..1, "J");
        let edits: Vec<_> = buf.edits_since(r0).unwrap().cloned().collect();
        assert_eq!(edits, vec![Edit::new(5..5, " world"), Edit::new(0..1, "J")]);
        assert_eq!(buf.edits_since(buf.revision()).unwrap().count(), 0);
        // Replaying them onto the old text gives the new one.
        let mut text = String::from("hello");
        for e in &edits {
            text.replace_range(e.range.clone(), &e.text);
        }
        assert_eq!(text, buf.text());
    }

    #[test]
    fn a_step_of_several_edits_is_logged_back_to_front() {
        let mut buf = Buffer::new("aaa bbb");
        let r0 = buf.revision();
        buf.transact(
            vec![(0..3, "x".into()), (4..7, "yy".into())],
            EditKind::Other,
            None,
            None,
        );
        assert_eq!(buf.text(), "x yy");
        let mut text = String::from("aaa bbb");
        for e in buf.edits_since(r0).unwrap() {
            text.replace_range(e.range.clone(), &e.text);
        }
        assert_eq!(text, "x yy");
    }

    #[test]
    fn an_old_revision_falls_off_the_log() {
        let mut buf = Buffer::new("");
        for _ in 0..LOG_CAPACITY + 10 {
            buf.edit(0..0, "a");
        }
        assert!(buf.edits_since(0).is_none());
        assert!(buf.edits_since(9).is_none());
        assert_eq!(buf.edits_since(10).unwrap().count(), LOG_CAPACITY);
    }

    #[test]
    fn undo_redo_round_trip_and_the_dirty_flag() {
        let mut buf = Buffer::new("one two");
        assert!(!buf.is_dirty());
        buf.edit(3..7, "");
        buf.edit(0..0, "> ");
        assert_eq!(buf.text(), "> one");
        assert!(buf.is_dirty());
        assert_eq!(buf.undo(), Some(Selection::caret(0)));
        assert_eq!(buf.undo(), Some(Selection::caret(7)));
        assert_eq!(buf.text(), "one two");
        assert!(!buf.is_dirty());
        assert_eq!(buf.undo(), None);
        assert_eq!(buf.redo(), Some(Selection::caret(3)));
        buf.mark_saved();
        assert!(!buf.is_dirty());
        buf.redo();
        assert!(buf.is_dirty());
        buf.undo();
        assert!(!buf.is_dirty());
        // Back past the save, a new edit drops the redo side and the saved
        // state with it: nothing makes the buffer clean again but a save.
        buf.undo();
        assert!(buf.is_dirty());
        buf.edit(0..0, "x");
        assert!(!buf.can_redo());
        assert!(buf.is_dirty());
        buf.undo();
        assert!(buf.is_dirty());
    }

    #[test]
    fn reload_keeps_the_shared_ends_and_leaves_the_buffer_clean() {
        let mut buf = Buffer::new("alpha\nbeta\ngamma\n");
        buf.edit(0..0, "x");
        let r = buf.revision();
        buf.reload("xalpha\nBETA\ngamma\r\n");
        assert_eq!(buf.text(), "xalpha\nBETA\ngamma\n");
        assert!(!buf.is_dirty());
        assert_eq!(buf.line_ending(), LineEnding::Lf);
        let edits: Vec<_> = buf.edits_since(r).unwrap().cloned().collect();
        assert_eq!(edits, vec![Edit::new(7..11, "BETA")]);
        // The reload is a step of its own.
        buf.undo();
        assert_eq!(buf.text(), "xalpha\nbeta\ngamma\n");
    }

    #[test]
    fn edits_at_the_ends_of_the_text() {
        let mut buf = Buffer::new("mid");
        buf.edit(0..0, "<");
        buf.edit(4..4, ">");
        assert_eq!(buf.text(), "<mid>");
        buf.edit(0..5, "");
        assert!(buf.is_empty());
        assert_eq!(buf.line_count(), 1);
        buf.undo();
        buf.undo();
        buf.undo();
        assert_eq!(buf.text(), "mid");
    }

    #[test]
    #[should_panic(expected = "splits a character")]
    fn an_edit_inside_a_character_is_refused() {
        let mut buf = Buffer::new("é");
        buf.edit(1..1, "x");
    }

    #[test]
    fn save_and_open() {
        let dir = std::env::temp_dir().join(format!("tyde-text-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("doc.typ");
        std::fs::write(&path, "a\r\nb\r\n").unwrap();
        let mut buf = Buffer::open(&path).unwrap();
        buf.edit(0..0, "z");
        assert!(buf.is_dirty());
        buf.save(&path).unwrap();
        assert!(!buf.is_dirty());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "za\r\nb\r\n");
        std::fs::write(&path, [0xff, 0xfe]).unwrap();
        assert_eq!(
            Buffer::open(&path).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
