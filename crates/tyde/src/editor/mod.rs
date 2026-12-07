//! The code editor: a [`Editor`] entity drawing a `tyde_text::Buffer` through its own
//! `tyde_text::Cursor`, coloured by `tyde-highlight`, with text input (IME and dead keys
//! included), soft wrap, the mouse, the clipboard, diagnostics and find.
//!
//! One component serves three places:
//!
//! - **Source mode** (`crate::centre::source`): the whole file, filling its parent and
//!   scrolling itself, with the line-number gutter. [`Editor::for_file`] with
//!   [`EditorOptions::source`].
//! - **Flow's open block**: a small editor confined to one block's byte range of the same
//!   buffer, as tall as its content, inside Flow's scrolling page. [`Editor::for_block`].
//! - **A one-line field** (the find bar, the Inspector's fields): its own text, no gutter,
//!   Enter and Escape reported as events. [`Editor::with_text`] with
//!   [`EditorOptions::single_line`].
//!
//! # Embedding a block editor (Flow)
//!
//! ```ignore
//! // Once, when a block opens. `range` is the block's byte range in the live buffer.
//! let editor = cx.new(|cx| Editor::for_block(file.clone(), workspace.clone(), range, cx));
//! let _events = cx.subscribe_in(&editor, window, |flow, editor, event, window, cx| match event {
//!     EditorEvent::Exit { edge: Edge::Up, x } => { /* open the block above, then */
//!         // above.update(cx, |e, cx| e.enter_from(Edge::Down, *x, window, cx)) }
//!     EditorEvent::Exit { edge: Edge::Down, x } => { /* the block below, enter_from(Edge::Up, x) */ }
//!     EditorEvent::Exit { edge: Edge::Left | Edge::Right, .. } => { /* the neighbour, caret at its end/start */ }
//!     EditorEvent::Join { edge, word } => { /* widen the window over the neighbour, then */
//!         // editor.update(cx, |e, cx| e.join(*edge, *word, cx)) }
//!     EditorEvent::Blurred => { /* close the block back into its typeset form */ }
//!     EditorEvent::Reveal { caret } => { /* scroll the page so `caret` (window coords) shows */ }
//!     _ => {}
//! });
//! editor.update(cx, |e, cx| { e.set_caret(offset, cx); e.focus(window, cx) });
//! // In render: just make it a child; it takes the parent's width and its own height.
//! div().w_full().child(editor.clone())
//! ```
//!
//! - **Height**: [`Height::Auto`] lays the editor out as tall as its rows at the width it is
//!   given (soft wrap included) plus `pad_y` above and below; it never scrolls itself and
//!   leaves the wheel to the parent. It still draws only the rows inside the window's
//!   content mask, so a long block in a scrolled page stays cheap.
//! - **The window** follows every edit (typing at either end grows it). Read it with
//!   [`Editor::window_range`]; move it with [`Editor::set_window`]. The caret cannot leave
//!   it: Up on the first row, Down on the last, Left at its start and Right at its end
//!   (without Shift) emit [`EditorEvent::Exit`] instead, with the caret's `x` from the
//!   text's left edge, so the neighbour can be entered at the same place with
//!   [`Editor::enter_from`].
//! - **Focus**: [`Editor::focus`] (or the [`Focusable`] handle). [`EditorEvent::Focused`] and
//!   [`EditorEvent::Blurred`] say when it comes and goes inside the window; the window
//!   losing activation (another application in front) is not a blur.
//! - **The caret**: [`Editor::set_caret`] / [`Editor::set_selection`] (byte offsets in the
//!   buffer, clamped into the window), [`Editor::selection`] to read it. Every move is
//!   written to the file's shared selection, so the status bar, the breadcrumb and the
//!   other views follow.
//! - A block editor does not follow the shared selection when another view moves it (it
//!   would be clamped into the block); the Source editor does
//!   ([`EditorOptions::follow_shared_selection`]).
//! - **Colours**: a block editor paints no background (the page's wash shows through) and
//!   no current-line band; set [`EditorOptions`] fields to change that.
//!
//! # The one-line field
//!
//! `cx.new(|cx| Editor::with_text("", EditorOptions::single_line(), cx))`, then `set_text`, `text`, `select_all`, and the
//! events [`EditorEvent::Changed`], [`EditorEvent::Submit`] (Enter; `shift` for
//! Shift+Enter) and [`EditorEvent::Cancel`] (Escape). Tab and Shift+Tab, Up and Down are
//! left to the parent (they propagate). Long text scrolls sideways.
//!
//! # Keys
//!
//! [`bind_keys`] binds them in the `"Editor"` key context, JetBrains/VS Code style on Linux;
//! the table is in `commands.rs`. Ctrl+S (save) stays the shell's.
//!
//! # How it draws
//!
//! `element.rs` lays out only the rows in view: the `tyde_text::WrapMap` holds every line's
//! row count (recomputed only for edited lines) with prefix sums, so a scroll offset finds
//! its first row in `O(log n)`; the visible lines are highlighted with one
//! `LineSpans::fill` and each visible row is shaped with `shape_line`, which gpui caches
//! from frame to frame by text and runs. Soft wrap breaks rows by display columns of the
//! monospace font (`tyde_text::wrap`); Up and Down move by visual rows, keeping the caret's
//! `x`. Without soft wrap long lines scroll sideways.

mod commands;
mod element;
mod find;
mod input;
pub mod layout;
mod pairs;
mod style;

pub use commands::bind_keys;

use crate::model::{FileEvent, OpenFile, Workspace, WorkspaceEvent};
use gpui::{
    App, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable, Pixels, SharedString,
    Subscription, Task, Window,
};
use std::ops::Range;
use std::time::Duration;
use tyde_engine::{Level, View};
use tyde_highlight::LineSpans;
use tyde_text::{Buffer, Cursor, Selection, TrackedRange, WrapMap};
use typst_syntax::Source;

/// How tall the editor is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Height {
    /// As tall as its parent; scrolls itself (the Source view).
    Fill,
    /// As tall as its rows; the parent scrolls (Flow's open block).
    Auto,
    /// One row, scrolling sideways (a field).
    SingleLine,
}

/// How an editor looks and behaves. Start from [`EditorOptions::source`],
/// [`EditorOptions::block`] or [`EditorOptions::single_line`].
#[derive(Clone, Debug)]
pub struct EditorOptions {
    pub height: Height,
    /// Line numbers, with the diagnostics' markers.
    pub gutter: bool,
    /// Long lines wrap at the editor's width; otherwise they scroll sideways.
    pub soft_wrap: bool,
    /// The band behind the caret's line.
    pub current_line: bool,
    /// Paint the paper behind the text (off: the parent's background shows).
    pub background: bool,
    /// Follow the file's shared selection when another view moves it.
    pub follow_shared_selection: bool,
    /// Space around the text, in logical pixels.
    pub pad_x: f32,
    pub pad_y: f32,
    pub font_size: f32,
    pub line_height: f32,
    /// Shown greyed while the text is empty.
    pub placeholder: Option<SharedString>,
}

impl EditorOptions {
    /// The Source view: full height, gutter, soft wrap, the current line.
    pub fn source() -> EditorOptions {
        use crate::theme::metrics as m;
        EditorOptions {
            height: Height::Fill,
            gutter: true,
            soft_wrap: true,
            current_line: true,
            background: true,
            follow_shared_selection: true,
            pad_x: m::SOURCE_PAD_X,
            pad_y: m::SOURCE_PAD_Y,
            font_size: m::SOURCE_FONT_SIZE,
            line_height: m::SOURCE_LINE_HEIGHT,
            placeholder: None,
        }
    }

    /// Flow's open block: as tall as its content, no gutter, transparent.
    pub fn block() -> EditorOptions {
        EditorOptions {
            height: Height::Auto,
            gutter: false,
            current_line: false,
            background: false,
            follow_shared_selection: false,
            pad_x: 0.,
            pad_y: 0.,
            ..EditorOptions::source()
        }
    }

    /// A one-line field in the interface's chrome.
    pub fn single_line() -> EditorOptions {
        use crate::theme::metrics as m;
        EditorOptions {
            height: Height::SingleLine,
            gutter: false,
            soft_wrap: false,
            current_line: false,
            background: false,
            follow_shared_selection: false,
            pad_x: 0.,
            pad_y: m::EDITOR_FIELD_PAD_Y,
            font_size: m::UI_MONO,
            line_height: m::EDITOR_FIELD_LINE_HEIGHT,
            placeholder: None,
        }
    }
}

/// A side of the editor's window the caret tried to leave by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Up,
    Down,
    Left,
    Right,
}

/// What an [`Editor`] tells whoever holds it.
#[derive(Clone, Debug, PartialEq)]
pub enum EditorEvent {
    /// The text changed through this editor.
    Changed,
    /// The editor took the keyboard.
    Focused,
    /// The editor lost the keyboard.
    Blurred,
    /// The caret tried to leave the window at `edge`; `x` is the caret's x from the text's
    /// left edge (keep it to enter the neighbour at the same place).
    Exit { edge: Edge, x: Pixels },
    /// Backspace at the window's start (`edge == Left`) or Delete at its end (`Right`), with
    /// text beyond it: the edit would join the open block to its neighbour. The parent widens
    /// the window over the neighbour ([`Editor::set_window`]) and calls [`Editor::join`]
    /// to make the edit; nothing was changed yet. `word`: Ctrl+Backspace or Ctrl+Delete.
    Join { edge: Edge, word: bool },
    /// Enter in a one-line field (`shift`: Shift+Enter).
    Submit { shift: bool },
    /// Escape in a one-line field.
    Cancel,
    /// An auto-height editor's caret should be scrolled into view by its parent: the
    /// caret's row in window coordinates, as last painted.
    Reveal { caret: Bounds<Pixels> },
}

/// What the editor edits: a file shared with the other views, or text of its own.
enum Text {
    File(Entity<OpenFile>),
    Own(Box<Buffer>),
}

/// A compiler diagnostic on the live text.
struct Diagnostic {
    range: TrackedRange,
    level: Level,
    message: String,
}

/// What a mouse drag selects by.
#[derive(Clone, Debug)]
enum Drag {
    Char,
    Word(Range<usize>),
    /// Whole lines, from this line.
    Line(usize),
}

pub struct Editor {
    text: Text,
    workspace: Option<Entity<Workspace>>,
    cursor: Cursor,
    options: EditorOptions,
    focus: FocusHandle,

    // ---- view state ------------------------------------------------------------
    scroll_y: f32,
    scroll_x: f32,
    wrap: WrapMap,
    spans: LineSpans,
    /// The x Up and Down keep, from the text's left edge.
    goal_x: Option<Pixels>,
    /// IME composition in progress, as a byte range of the buffer.
    marked: Option<Range<usize>>,
    /// Scroll the caret into view at the next layout.
    reveal: bool,
    caret_visible: bool,
    blink_epoch: usize,
    _blink: Option<Task<()>>,
    drag: Option<Drag>,
    mouse: Option<gpui::Point<Pixels>>,
    _autoscroll: Option<Task<()>>,
    diagnostics: Vec<Diagnostic>,
    /// The engine revision the diagnostics came from.
    diagnostics_from: Option<(u64, usize)>,
    hover: Option<(gpui::Point<Pixels>, Level, SharedString)>,
    find: Option<find::Find>,
    /// The last layout, for the mouse and the input method.
    shown: Option<element::Shown>,
    subscriptions: Vec<Subscription>,
    focus_subscriptions: Vec<Subscription>,
}

impl EventEmitter<EditorEvent> for Editor {}

impl Focusable for Editor {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Editor {
    fn new(text: Text, options: EditorOptions, cx: &mut Context<Self>) -> Editor {
        let cursor = match &text {
            Text::File(file) => Cursor::new(file.read(cx).buffer()),
            Text::Own(buffer) => Cursor::new(buffer),
        };
        Editor {
            text,
            workspace: None,
            cursor,
            options,
            focus: cx.focus_handle(),
            scroll_y: 0.,
            scroll_x: 0.,
            wrap: WrapMap::new(),
            spans: LineSpans::new(),
            goal_x: None,
            marked: None,
            reveal: false,
            caret_visible: true,
            blink_epoch: 0,
            _blink: None,
            drag: None,
            mouse: None,
            _autoscroll: None,
            diagnostics: Vec::new(),
            diagnostics_from: None,
            hover: None,
            find: None,
            shown: None,
            subscriptions: Vec::new(),
            focus_subscriptions: Vec::new(),
        }
    }

    /// An editor of `file`, starting at the file's shared selection. `workspace` supplies
    /// the diagnostics.
    pub fn for_file(
        file: Entity<OpenFile>,
        workspace: Entity<Workspace>,
        options: EditorOptions,
        cx: &mut Context<Self>,
    ) -> Editor {
        let mut editor = Editor::new(Text::File(file.clone()), options, cx);
        editor.workspace = Some(workspace.clone());
        editor
            .subscriptions
            .push(cx.subscribe(&workspace, |e, _, event, cx| {
                if let WorkspaceEvent::Compiled(_) = event {
                    e.refresh_diagnostics(cx);
                    cx.notify();
                }
            }));
        editor.attach(file, cx);
        editor
    }

    /// Flow's editor of one block: `window` is the block's byte range in `file`'s buffer;
    /// the caret starts at its start. See the module docs.
    pub fn for_block(
        file: Entity<OpenFile>,
        workspace: Entity<Workspace>,
        window: Range<usize>,
        cx: &mut Context<Self>,
    ) -> Editor {
        let mut editor = Editor::for_file(file, workspace, EditorOptions::block(), cx);
        editor.set_window(Some(window), cx);
        let start = editor.cursor.bounds(editor.buffer(cx)).start;
        editor.set_caret(start, cx);
        editor
    }

    /// An editor of text of its own (not a file), plain, uncoloured.
    pub fn with_text(text: &str, options: EditorOptions, cx: &mut Context<Self>) -> Editor {
        Editor::new(Text::Own(Box::new(Buffer::new(text))), options, cx)
    }

    /// Shows another file (the Source view's file changed). The caret goes to that file's
    /// shared selection.
    pub fn set_file(&mut self, file: Entity<OpenFile>, cx: &mut Context<Self>) {
        if matches!(&self.text, Text::File(f) if *f == file) {
            return;
        }
        self.text = Text::File(file.clone());
        self.cursor = Cursor::new(file.read(cx).buffer());
        self.wrap = WrapMap::new();
        self.scroll_y = 0.;
        self.scroll_x = 0.;
        self.marked = None;
        self.find_reset();
        // Keep the workspace subscription (the first), drop the old file's.
        self.subscriptions
            .truncate(usize::from(self.workspace.is_some()));
        self.attach(file, cx);
        cx.notify();
    }

    fn attach(&mut self, file: Entity<OpenFile>, cx: &mut Context<Self>) {
        self.subscriptions
            .push(cx.subscribe(&file, |e, file, event, cx| {
                match event {
                    FileEvent::Moved if e.options.follow_shared_selection => {
                        let shared = file.read(cx).selection();
                        if shared != e.cursor.selection() {
                            e.adopt_shared_selection(cx);
                        }
                    }
                    FileEvent::Edited { .. } => e.find_stale(),
                    _ => {}
                }
                cx.notify();
            }));
        if self.options.follow_shared_selection {
            let shared = file.read(cx).selection();
            let buffer = file.read(cx).buffer();
            self.cursor.set_selection(buffer, shared);
            self.reveal = true;
        }
        // The old file's ranges mean nothing in this one, even if the new ones cannot be
        // placed yet.
        self.diagnostics.clear();
        self.diagnostics_from = None;
        self.refresh_diagnostics(cx);
    }

    // ---- reading -----------------------------------------------------------------

    /// The buffer edited.
    pub fn buffer<'a>(&'a self, cx: &'a App) -> &'a Buffer {
        match &self.text {
            Text::File(file) => file.read(cx).buffer(),
            Text::Own(buffer) => buffer,
        }
    }

    /// The parsed text, for a file's editor.
    fn source<'a>(&'a self, cx: &'a App) -> Option<&'a Source> {
        match &self.text {
            Text::File(file) => Some(file.read(cx).source()),
            Text::Own(_) => None,
        }
    }

    /// The whole text.
    pub fn text(&self, cx: &App) -> String {
        self.buffer(cx).text()
    }

    /// The selection, as of the editor's last command (byte offsets in the buffer).
    pub fn selection(&self) -> Selection {
        self.cursor.selection()
    }

    /// The window the editor is confined to, brought up to the latest edits.
    pub fn window_range(&self, cx: &App) -> Option<Range<usize>> {
        let mut cursor = self.cursor.clone();
        cursor.sync(self.buffer(cx));
        cursor.window()
    }

    /// The caret's row in window coordinates, as last painted.
    pub fn caret_bounds(&self) -> Option<Bounds<Pixels>> {
        self.shown.as_ref().and_then(|s| s.caret)
    }

    // ---- placing -------------------------------------------------------------------

    /// Gives the editor the keyboard.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.focus.focus(window, cx);
    }

    /// Confines the editor to `window` of the buffer (`None`: the whole text).
    pub fn set_window(&mut self, window: Option<Range<usize>>, cx: &mut Context<Self>) {
        let Editor { text, cursor, .. } = self;
        let buffer = match text {
            Text::File(file) => file.read(cx).buffer(),
            Text::Own(buffer) => &**buffer,
        };
        cursor.set_window(buffer, window);
        self.wrap = WrapMap::new();
        cx.notify();
    }

    /// A bare caret at `offset`, scrolled into view.
    pub fn set_caret(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.set_selection(Selection::caret(offset), cx);
    }

    /// Places the selection (clamped into the window), scrolled into view.
    pub fn set_selection(&mut self, selection: Selection, cx: &mut Context<Self>) {
        self.run(cx, |c, b| {
            b.break_undo_group();
            c.set_selection(b, selection)
        });
    }

    /// Takes the caret from the file's shared selection (another view moved it, or the
    /// mode changed) and scrolls to it.
    pub fn adopt_shared_selection(&mut self, cx: &mut Context<Self>) {
        let Text::File(file) = &self.text else {
            return;
        };
        let file = file.read(cx);
        self.cursor.set_selection(file.buffer(), file.selection());
        self.goal_x = None;
        self.reveal = true;
        cx.notify();
    }

    /// Asks for the caret to be scrolled into view at the next frame.
    pub fn request_reveal(&mut self, cx: &mut Context<Self>) {
        self.reveal = true;
        cx.notify();
    }

    /// Replaces the whole text of a one-line field (or any editor of its own text); the
    /// caret goes to the end. Does nothing to a file's editor.
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if let Text::Own(buffer) = &mut self.text {
            let text = if self.options.height == Height::SingleLine {
                text.replace('\n', " ")
            } else {
                text.to_string()
            };
            buffer.set_text(&text);
            let end = buffer.len();
            self.cursor.set_caret(buffer, end);
            self.reveal = true;
            cx.emit(EditorEvent::Changed);
            cx.notify();
        }
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.run(cx, |c, b| c.select_all(b));
    }

    /// Enters the editor from a neighbour: from above (`edge == Up`: the caret comes in on
    /// the first row) or below (`Down`: the last row) at `x` from the text's left edge, or
    /// at the start (`Left`) or end (`Right`). Focus it too.
    pub fn enter_from(
        &mut self,
        edge: Edge,
        x: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let bounds = self.cursor.bounds(self.buffer(cx));
        let offset = match edge {
            Edge::Left => bounds.start,
            Edge::Right => bounds.end,
            Edge::Up | Edge::Down => {
                self.sync_wrap(cx);
                let row = match edge {
                    Edge::Up => 0,
                    _ => self.wrap.row_count().saturating_sub(1),
                };
                self.offset_in_row(row, x, window, cx)
            }
        };
        self.set_caret(offset, cx);
        self.goal_x = matches!(edge, Edge::Up | Edge::Down).then_some(x);
        self.focus(window, cx);
    }

    // ---- editing -------------------------------------------------------------------

    /// Runs a command of the cursor on the buffer: through the file (so the source, the
    /// engine and the shared selection follow) or on the editor's own text. Then the caret
    /// shows, steady, and is scrolled into view.
    fn run<R>(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Cursor, &mut Buffer) -> R,
    ) -> R {
        let before = self.buffer(cx).revision();
        let Editor { text, cursor, .. } = self;
        let result = match text {
            Text::File(file) => {
                let file = file.clone();
                file.update(cx, |file, cx| file.edit_with(cursor, cx, f))
            }
            Text::Own(buffer) => {
                cursor.sync(buffer);
                f(cursor, buffer)
            }
        };
        if self.buffer(cx).revision() != before {
            self.marked = None;
            cx.emit(EditorEvent::Changed);
        }
        self.goal_x = None;
        self.hover = None;
        self.reveal = true;
        self.pause_blink(cx);
        cx.notify();
        result
    }

    // ---- the caret's blink ------------------------------------------------------------

    /// Shows the caret steadily, then blinks again after a pause.
    fn pause_blink(&mut self, cx: &mut Context<Self>) {
        self.caret_visible = true;
        self.blink_epoch += 1;
        // Scripted runs (screenshots) keep a steady caret.
        if std::env::var_os("TYDE_PROBE").is_some() {
            self._blink = None;
            return;
        }
        let epoch = self.blink_epoch;
        self._blink = Some(cx.spawn(async move |this, cx| {
            let interval = Duration::from_millis(crate::theme::metrics::EDITOR_BLINK_MS);
            loop {
                cx.background_executor().timer(interval).await;
                let alive = this.update(cx, |e, cx| {
                    if e.blink_epoch != epoch {
                        return false;
                    }
                    e.caret_visible = !e.caret_visible;
                    cx.notify();
                    true
                });
                if !matches!(alive, Ok(true)) {
                    break;
                }
            }
        }));
    }

    fn stop_blink(&mut self) {
        self.blink_epoch += 1;
        self._blink = None;
        self.caret_visible = true;
    }

    /// Hooks up the focus events, once a window is at hand.
    fn watch_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus_subscriptions.is_empty() {
            return;
        }
        let focus = self.focus.clone();
        self.focus_subscriptions
            .push(cx.on_focus(&focus, window, |e, _, cx| {
                e.pause_blink(cx);
                cx.emit(EditorEvent::Focused);
                cx.notify();
            }));
        self.focus_subscriptions
            .push(cx.on_blur(&focus, window, |e, window, cx| {
                e.stop_blink();
                e.drag = None;
                e.hover = None;
                // gpui blurs everything when the window is deactivated (another application
                // came to the front); the keyboard comes back to the editor when the window
                // does. That is not the user leaving the editor: Flow would close its block.
                if window.is_window_active() {
                    cx.emit(EditorEvent::Blurred);
                }
                cx.notify();
            }));
    }

    // ---- diagnostics --------------------------------------------------------------------

    /// Takes the diagnostics of the latest compilation that fall in this file, moved onto
    /// the live text.
    fn refresh_diagnostics(&mut self, cx: &mut Context<Self>) {
        let (Text::File(file), Some(workspace)) = (&self.text, &self.workspace) else {
            return;
        };
        let ws = workspace.read(cx);
        // The newer of the two: only the mode's view compiles, so the other one may be
        // stale (Flow mode compiles no pages).
        let Some(snapshot) = [ws.snapshot(View::Page), ws.snapshot(View::Flow)]
            .into_iter()
            .flatten()
            .max_by_key(|s| s.revision)
            .cloned()
        else {
            self.diagnostics.clear();
            return;
        };
        let key = (snapshot.revision, snapshot.diagnostics.len());
        if self.diagnostics_from == Some(key) {
            return;
        }
        let Some(root) = ws.target().map(|t| t.root.clone()) else {
            return;
        };
        let file = file.read(cx);
        let path = file.path();
        let buffer = file.buffer();
        let Some(revision) = ws.buffer_revision(path, snapshot.revision) else {
            // Too old to place; the next compilation will do.
            return;
        };
        self.diagnostics = snapshot
            .diagnostics
            .iter()
            .filter(|d| d.file.as_ref().is_some_and(|f| root.join(f) == path))
            .filter_map(|d| {
                let range = d.range.clone()?;
                Some(Diagnostic {
                    range: TrackedRange::since(buffer, range, revision)?,
                    level: d.level,
                    message: d.message.clone(),
                })
            })
            .collect();
        self.diagnostics_from = Some(key);
    }

    /// The diagnostics on the live text, errors last (so they win where they overlap).
    fn live_diagnostics(&mut self, cx: &App) -> Vec<(Range<usize>, Level)> {
        let Text::File(file) = &self.text else {
            return Vec::new();
        };
        let buffer = file.read(cx).buffer();
        let mut out: Vec<(Range<usize>, Level)> = self
            .diagnostics
            .iter_mut()
            .map(|d| {
                d.range.update(buffer);
                (d.range.range(), d.level)
            })
            .collect();
        out.sort_by_key(|(_, level)| *level == Level::Error);
        out
    }
}
