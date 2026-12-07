//! Flow mode: the focus file typeset as it will print, every block editable in place.
//!
//! **What shows.** The pages of the Flow snapshot that hold the open file's blocks
//! (`Document::flow_pages`; one endless page unless the theme breaks pages), stacked on the
//! desk as white sheets, painted from band bitmaps (`Engine::band_image`), one per block's
//! slice of the page (`FlowMap::bands`), so that a block an edit did not change is a cache hit
//! even when it moved. Only bands in view are asked for; a band not rendered yet shows the
//! last image it had, so typing never blanks the page. The view scrolls by itself and zooms
//! with Page's keys and steps.
//!
//! **The open block.** The block holding the caret opens into its Typst source in place: the
//! band is taken out and the embedded [`Editor`] stands there in an accent frame whose header
//! names the block (the component and its file, as in the mockup), everything below moving
//! down by the difference. The open block's own typesetting is hidden, as in the mockup and in
//! scoria's Live Preview: the neighbours reflow live underneath while it is edited. Clicking a
//! typeset block opens it with the caret at the clicked glyph (`Document::source_at`); arrows
//! leaving the editor's first or last row open the previous or next block at the same x;
//! Backspace at its start and Delete at its end join it to its neighbour, which comes into the
//! editor with it (the window widens over it before the edit is made); Escape closes it and leaves a ring around it. The editor writes the shared selection, so the
//! outline, the breadcrumb and the Inspector follow; a selection moved elsewhere by another
//! view closes the block and scrolls to the new place.
//!
//! **Blocks that draw nothing** (set, show and let rules, imports, comments) are slim chips
//! between the typeset blocks, one per run of them, that open like any block, so every byte of
//! the file stays reachable. So is a block typeset away from its place (a float).
//!
//! **While editing**, each edit recompiles. After a compilation the editor's window (a byte
//! range that follows edits) is matched against the new blocks (`layout::rewindow`): it widens
//! to whole blocks, and when typing split the block (Enter, then text) the half with the caret
//! stays open. The scroll is anchored on the open block, so it does not move under the caret
//! as the page reflows. An undo that lands in another block opens that block.
//!
//! **Errors**: the last good typesetting stays, the editor squiggles the error, the frame says
//! what it is, and a strip at the top lists the errors.
//!
//! **Outside a TyDE project** Flow is off (CLAUDE.md: Flow and the Inspector switch on inside a
//! project): the desk offers "Set up as project", Source and Page. A file the document does not
//! typeset (a component, the theme) offers Source and Page.
//!
//! The geometry is in [`layout`] (no gpui, tested); drawing in `paint.rs`.

mod layout;
mod paint;

use self::layout::{back, Layout, Margins, Opening, Plan, Zoom, PT_TO_PX};
use super::CentreView;
use crate::editor::{Edge, Editor, EditorEvent};
use crate::model::{FileEvent, Images, OpenFile, Workspace, WorkspaceEvent};
use crate::session::Mode;
use crate::theme::metrics as m;
use gpui::{
    actions, App, AppContext as _, Bounds, Context, Entity, EntityInputHandler, FocusHandle,
    Focusable, KeyBinding, KeyDownEvent, MouseDownEvent, Pixels, ScrollWheelEvent, SharedString,
    Subscription, Task, Window,
};
use std::cell::Cell;
use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use tyde_engine::{Bitmap, Document, PagePoint, Snapshot, View};
use tyde_flow::BlockKind;
use tyde_text::{Edit, TrackedRange};

actions!(
    flow_view,
    [
        ZoomIn, ZoomOut, ActualSize, FitWidth, ScrollUp, ScrollDown, PageUp, PageDown, Top, Bottom,
        OpenBlock, CloseBlock,
    ]
);

/// The key context of the Flow view's root.
pub const FLOW_CONTEXT: &str = "FlowView";

pub fn bind_keys(cx: &mut App) {
    let flow = Some(FLOW_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("ctrl-=", ZoomIn, flow),
        KeyBinding::new("ctrl-+", ZoomIn, flow),
        KeyBinding::new("ctrl-shift-=", ZoomIn, flow),
        KeyBinding::new("ctrl--", ZoomOut, flow),
        KeyBinding::new("ctrl-0", ActualSize, flow),
        KeyBinding::new("ctrl-9", FitWidth, flow),
        KeyBinding::new("up", ScrollUp, flow),
        KeyBinding::new("down", ScrollDown, flow),
        KeyBinding::new("pageup", PageUp, flow),
        KeyBinding::new("pagedown", PageDown, flow),
        KeyBinding::new("home", Top, flow),
        KeyBinding::new("ctrl-home", Top, flow),
        KeyBinding::new("end", Bottom, flow),
        KeyBinding::new("ctrl-end", Bottom, flow),
        KeyBinding::new("enter", OpenBlock, flow),
        // The editor leaves Escape to its parent when it has nothing to close.
        KeyBinding::new("escape", CloseBlock, flow),
    ]);
}

/// How long the zoom must rest before bitmaps are asked for at its scale.
const SETTLE: Duration = Duration::from_millis(180);
/// Logical pixels an arrow key scrolls.
const ARROW_STEP: f32 = 48.;
/// A wheel "line" in logical pixels.
const WHEEL_LINE: f32 = 40.;
/// Bands this far outside the viewport (in viewports) are rendered ahead of time.
const PREFETCH: f32 = 0.5;
/// The strip a chip stands in.
const CHIP_HEIGHT: f32 = 30.;
/// Space above and below the source frame.
const FRAME_MARGIN: f32 = 10.;
/// How far the frame reaches past the text column on each side (the mockup's 14 px).
const FRAME_OUTSET: f32 = 14.;
/// Space kept around the caret when scrolling to it.
const REVEAL_MARGIN: f32 = 48.;

const MARGINS: Margins = Margins {
    pad_x: m::DESK_PAD_X,
    pad_y: m::DESK_PAD_Y,
    gap: m::PAGE_GAP,
};

/// `TYDE_FLOW_TIMING` set: what the view's own work costs goes to stderr.
fn timing() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("TYDE_FLOW_TIMING").is_some())
}

/// The plan of one document.
struct Planned {
    document: u64,
    plan: Rc<Plan>,
}

/// The block (or blocks) open in the editor.
struct Open {
    editor: Entity<Editor>,
    /// The units it shows and where it stands, in the plan of `plan_doc`.
    opening: Opening,
    plan_doc: u64,
    /// The buffer revision of the last undo check (see `FlowView::changed`).
    mark: u64,
    _events: Subscription,
}

/// What the last frame drew, for the mouse.
struct Shown {
    document: Arc<Document>,
    plan: Rc<Plan>,
    layout: Rc<Layout>,
}

/// Where the caret goes in a block being opened.
#[derive(Clone, Copy, Debug)]
enum Enter {
    /// At this offset of the live text.
    At(usize),
    /// From a neighbour: see `Editor::enter_from`.
    Edge(Edge, Pixels),
}

/// A drag of the scroll bar's thumb.
#[derive(Clone, Copy)]
struct ThumbDrag {
    start_mouse: f32,
    start_scroll: f32,
}

/// A band bitmap's place, for keeping its last image until the new one is in.
type BandSlot = (usize, usize, usize);

pub struct FlowView {
    workspace: Entity<Workspace>,
    file: Option<Entity<OpenFile>>,
    focus: FocusHandle,
    zoom: Zoom,
    scroll_x: f32,
    scroll_y: f32,
    /// The viewport as last painted, in window coordinates.
    viewport: Rc<Cell<Option<Bounds<Pixels>>>>,
    images: Images,
    /// The scale bitmaps are asked at; lags behind the zoom while it changes.
    settled_scale: f32,
    settle: Option<(f32, Task<()>)>,
    planned: Option<Planned>,
    open: Option<Open>,
    /// The editor's piece as last measured (frame and margins).
    editor_height: Rc<Cell<f32>>,
    /// The last image drawn in each band slot.
    bands: HashMap<BandSlot, Arc<Bitmap>>,
    shown: Option<Shown>,
    /// Scroll to the caret's block at the next frame.
    reveal: bool,
    /// The open editor's top on the desk and the document it was laid out with: when a new
    /// document moves it, the scroll moves with it.
    anchor: Option<(u64, f32)>,
    /// Keep the caret at this height in the viewport at its next reveal (the open window
    /// changed under it).
    hold_caret: Option<f32>,
    /// A file opened by a click here: open its caret's block once its blocks are in.
    pending: Option<PathBuf>,
    drag: Option<ThumbDrag>,
    /// The pixels per point of the last frame: a fit zoom that changes with the window (a
    /// panel shown or hidden) scales the scroll with it, so the view stays where it was.
    last_ppp: f32,
    _workspace_events: Subscription,
    _file_events: Vec<Subscription>,
}

impl CentreView for FlowView {
    fn new(workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self {
        let events = cx.subscribe(
            &workspace,
            |this, _, event: &WorkspaceEvent, cx| match event {
                WorkspaceEvent::Compiled(View::Flow) => {
                    this.rewindow(cx);
                    cx.notify();
                }
                WorkspaceEvent::Woke => cx.notify(),
                WorkspaceEvent::ModeChanged if this.workspace.read(cx).mode() == Mode::Flow => {
                    this.reveal = true;
                    cx.notify();
                }
                WorkspaceEvent::IndexChanged => cx.notify(),
                _ => {}
            },
        );
        FlowView {
            workspace,
            file: None,
            focus: cx.focus_handle(),
            zoom: Zoom::FitWidth,
            scroll_x: 0.,
            scroll_y: 0.,
            viewport: Rc::new(Cell::new(None)),
            images: Images::default(),
            settled_scale: 0.,
            settle: None,
            planned: None,
            open: None,
            editor_height: Rc::new(Cell::new(0.)),
            bands: HashMap::new(),
            shown: None,
            reveal: true,
            anchor: None,
            hold_caret: None,
            pending: None,
            drag: None,
            last_ppp: 0.,
            _workspace_events: events,
            _file_events: Vec::new(),
        }
    }

    fn set_file(&mut self, file: Option<Entity<OpenFile>>, cx: &mut Context<Self>) {
        if file == self.file {
            return;
        }
        self._file_events = match &file {
            Some(file) => vec![cx.subscribe(file, |this, file, event: &FileEvent, cx| {
                match event {
                    FileEvent::Moved => this.moved(&file, cx),
                    FileEvent::Edited { .. } | FileEvent::Saved => {}
                }
                cx.notify();
            })],
            None => Vec::new(),
        };
        let path = file.as_ref().map(|f| f.read(cx).path().to_path_buf());
        if self.pending.is_some() && self.pending != path {
            self.pending = None;
        }
        self.open = None;
        self.planned = None;
        self.shown = None;
        self.bands.clear();
        self.anchor = None;
        self.scroll_x = 0.;
        self.scroll_y = 0.;
        self.reveal = true;
        self.file = file;
        cx.notify();
    }

    fn zoom_label(&self) -> Option<SharedString> {
        Some(self.zoom.label(self.factor_hint()).into())
    }
}

impl Focusable for FlowView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// The state of the Flow snapshot for the open file.
enum State {
    /// No document yet, or one with another focus (the file was just opened).
    Compiling,
    /// No document, and the first compilation failed.
    Failed(Arc<Snapshot>),
    /// The document does not typeset this file.
    NotInDocument,
    Ready(Arc<Snapshot>, Arc<Document>),
}

impl FlowView {
    fn state(&self, cx: &App) -> State {
        let Some(file) = &self.file else {
            return State::Compiling;
        };
        let path = file.read(cx).path();
        let Some(snapshot) = self.workspace.read(cx).snapshot(View::Flow).cloned() else {
            return State::Compiling;
        };
        let Some(document) = snapshot.document.clone() else {
            return if snapshot.has_errors() {
                State::Failed(snapshot)
            } else {
                State::Compiling
            };
        };
        if document.focus() != Some(path) {
            return State::Compiling;
        }
        // A file the document does not reach, or one it only imports (a component, the
        // theme): nothing of it is typeset, though it has blocks.
        let typeset = |map: &tyde_flow::FlowMap| {
            map.blocks.is_empty()
                || map
                    .blocks
                    .iter()
                    .any(|b| b.regions.iter().any(|r| r.role == tyde_flow::Role::Flow))
        };
        if !document.flow().is_some_and(typeset) {
            return State::NotInDocument;
        }
        State::Ready(snapshot, document)
    }

    /// The plan of `document`, made once per document.
    fn plan(&mut self, document: &Document) -> Option<Rc<Plan>> {
        if let Some(p) = &self.planned {
            if p.document == document.id() {
                return Some(p.plan.clone());
            }
        }
        let map = document.flow()?;
        let pages: Vec<(usize, f64, f64)> = document
            .flow_pages()
            .into_iter()
            .filter_map(|i| document.pages().get(i).map(|p| (i, p.width, p.height)))
            .collect();
        let started = std::time::Instant::now();
        let plan = Rc::new(Plan::new(map, &pages));
        if timing() {
            eprintln!(
                "flow: plan of {} blocks, {} pages in {:.2} ms",
                map.blocks.len(),
                pages.len(),
                started.elapsed().as_secs_f64() * 1e3
            );
        }
        self.planned = Some(Planned {
            document: document.id(),
            plan: plan.clone(),
        });
        Some(plan)
    }

    /// The document and its plan, when the snapshot is usable.
    fn current(&mut self, cx: &App) -> Option<(Arc<Document>, Rc<Plan>)> {
        let State::Ready(_, document) = self.state(cx) else {
            return None;
        };
        let plan = self.plan(&document)?;
        Some((document, plan))
    }

    /// The buffer revision `document` was compiled from, and the edits made since.
    fn edits(&self, document: &Document, cx: &App) -> Option<(u64, Vec<Edit>)> {
        let file = self.file.as_ref()?.read(cx);
        let revision = self
            .workspace
            .read(cx)
            .buffer_revision(file.path(), document.revision())?;
        let edits = file.buffer().edits_since(revision)?.cloned().collect();
        Some((revision, edits))
    }

    /// A range of `document`'s text on the live text.
    fn live(&self, document: &Document, range: Range<usize>, cx: &App) -> Option<Range<usize>> {
        let file = self.file.as_ref()?.read(cx);
        let revision = self
            .workspace
            .read(cx)
            .buffer_revision(file.path(), document.revision())?;
        TrackedRange::since(file.buffer(), range, revision).map(|t| t.range())
    }

    /// The unit holding the shared caret.
    fn caret_unit(&self, document: &Document, plan: &Plan, cx: &App) -> Option<usize> {
        let head = self.file.as_ref()?.read(cx).selection().head;
        let (_, edits) = self.edits(document, cx)?;
        layout::unit_at(&plan.units, back(head, &edits))
    }

    // ---- opening and closing ----------------------------------------------------------

    /// Opens `unit` of the current plan in an editor and gives it the keyboard.
    fn open_unit(
        &mut self,
        unit: usize,
        enter: Enter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((document, plan)) = self.current(cx) else {
            return;
        };
        let Some(file) = self.file.clone() else {
            return;
        };
        let Some(u) = plan.units.get(unit) else {
            return;
        };
        let Some(range) = self.live(&document, u.range.clone(), cx) else {
            return;
        };
        let workspace = self.workspace.clone();
        let editor = cx.new(|cx| Editor::for_block(file.clone(), workspace, range.clone(), cx));
        let events = cx.subscribe_in(&editor, window, Self::editor_event);
        editor.update(cx, |e, cx| match enter {
            Enter::At(offset) => {
                e.set_caret(offset.clamp(range.start, range.end), cx);
                e.focus(window, cx);
            }
            Enter::Edge(edge, x) => e.enter_from(edge, x, window, cx),
        });
        let fallback = plan.place_of(unit).unwrap_or((0, 0));
        self.open = Some(Open {
            editor,
            opening: Opening {
                units: vec![unit],
                fallback,
            },
            plan_doc: document.id(),
            mark: file.read(cx).revision(),
            _events: events,
        });
        self.anchor = None;
        self.hold_caret = None;
        self.editor_height.set(0.);
        cx.notify();
    }

    /// Opens the block under the shared caret, the caret where it is.
    fn open_at_caret(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((document, plan)) = self.current(cx) else {
            return false;
        };
        let head = self
            .file
            .as_ref()
            .map_or(0, |f| f.read(cx).selection().head);
        match self.caret_unit(&document, &plan, cx) {
            Some(unit) => self.open_unit(unit, Enter::At(head), window, cx),
            None => self.open_whole(window, cx),
        }
        self.open.is_some()
    }

    /// A file without blocks (empty, or only blank lines): the editor over all of it, so
    /// that it can be written in Flow.
    fn open_whole(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((document, _)) = self.current(cx) else {
            return;
        };
        let Some(file) = self.file.clone() else {
            return;
        };
        let len = file.read(cx).buffer().len();
        let workspace = self.workspace.clone();
        let editor = cx.new(|cx| Editor::for_block(file.clone(), workspace, 0..len, cx));
        let events = cx.subscribe_in(&editor, window, Self::editor_event);
        editor.update(cx, |e, cx| e.focus(window, cx));
        self.open = Some(Open {
            editor,
            opening: Opening {
                units: Vec::new(),
                fallback: (0, 0),
            },
            plan_doc: document.id(),
            mark: file.read(cx).revision(),
            _events: events,
        });
        self.anchor = None;
        self.editor_height.set(0.);
        cx.notify();
    }

    /// Closes the open block back into its typeset form; the keyboard comes to the view if
    /// the editor had it.
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = self.open.take() {
            if open.editor.focus_handle(cx).contains_focused(window, cx) {
                window.focus(&self.focus, cx);
            }
        }
        self.anchor = None;
        self.hold_caret = None;
        cx.notify();
    }

    fn open_block(&mut self, _: &OpenBlock, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.is_none() {
            self.open_at_caret(window, cx);
        }
    }

    fn close_block(&mut self, _: &CloseBlock, window: &mut Window, cx: &mut Context<Self>) {
        self.close(window, cx);
    }

    /// Typing while no block is open opens the caret's block and types there.
    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.is_some() || !self.focus.is_focused(window) {
            return;
        }
        let k = &event.keystroke;
        if k.modifiers.control || k.modifiers.alt || k.modifiers.platform {
            return;
        }
        let Some(text) = k.key_char.clone() else {
            return;
        };
        if text.is_empty() || text.chars().any(char::is_control) {
            return;
        }
        if self.open_at_caret(window, cx) {
            if let Some(open) = &self.open {
                open.editor.update(cx, |e, cx| {
                    e.replace_text_in_range(None, &text, window, cx);
                });
            }
            cx.stop_propagation();
        }
    }

    // ---- events ------------------------------------------------------------------------

    fn editor_event(
        &mut self,
        editor: &Entity<Editor>,
        event: &EditorEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.open.as_ref().map(|o| &o.editor) != Some(editor) {
            return;
        }
        match event {
            EditorEvent::Changed => self.changed(window, cx),
            // Focus went elsewhere (another panel, the desk, another mode); not into the
            // editor's own find bar.
            EditorEvent::Blurred if !editor.focus_handle(cx).contains_focused(window, cx) => {
                self.open = None;
                self.anchor = None;
                cx.notify();
            }
            EditorEvent::Exit { edge, x } => self.exit(*edge, *x, window, cx),
            EditorEvent::Join { edge, word } => self.join(*edge, *word, cx),
            EditorEvent::Reveal { caret } => self.reveal_caret(*caret, window, cx),
            _ => {}
        }
    }

    /// The text changed through the editor. An undo or redo that changed another block
    /// opens that block.
    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &mut self.open else {
            return;
        };
        let Some(file) = &self.file else {
            return;
        };
        let buffer = file.read(cx).buffer();
        let last = buffer
            .edits_since(open.mark)
            .and_then(|edits| edits.last().cloned());
        open.mark = buffer.revision();
        let window_range = open.editor.read(cx).window_range(cx);
        cx.notify();
        let (Some(edit), Some(w)) = (last, window_range) else {
            return;
        };
        let r = edit.new_range();
        if r.start >= w.start && r.end <= w.end {
            return;
        }
        let Some((document, plan)) = self.current(cx) else {
            return;
        };
        let Some((_, edits)) = self.edits(&document, cx) else {
            return;
        };
        if let Some(unit) = layout::unit_at(&plan.units, back(r.start, &edits)) {
            self.open_unit(unit, Enter::At(r.end), window, cx);
        }
    }

    /// The units just before and after the open one(s), in the current plan.
    fn neighbours(&mut self, cx: &mut Context<Self>) -> Option<(Option<usize>, Option<usize>)> {
        self.rewindow(cx);
        let (document, plan) = self.current(cx)?;
        let open = self.open.as_ref()?;
        let (prev, next) = if open.plan_doc == document.id() && !open.opening.units.is_empty() {
            let units = &open.opening.units;
            (units[0].checked_sub(1), Some(units[units.len() - 1] + 1))
        } else {
            // Not matched to the blocks yet: by the window's place.
            let w = open.editor.read(cx).window_range(cx)?;
            let (_, edits) = self.edits(&document, cx)?;
            let w = back(w.start, &edits)..back(w.end, &edits);
            let cov = layout::covered(&plan.units, &w);
            match (cov.first(), cov.last()) {
                (Some(&first), Some(&last)) => (first.checked_sub(1), Some(last + 1)),
                _ => match layout::unit_at(&plan.units, w.start) {
                    // Text no compilation has seen yet, before unit `at` or past the last.
                    Some(at) if plan.units[at].range.start >= w.end => {
                        (at.checked_sub(1), Some(at))
                    }
                    Some(at) => (Some(at), Some(at + 1)),
                    None => (None, None),
                },
            }
        };
        let len = plan.units.len();
        Some((prev, next.filter(|n| *n < len)))
    }

    /// The caret left the open block by an edge: the neighbour opens.
    fn exit(&mut self, edge: Edge, x: Pixels, window: &mut Window, cx: &mut Context<Self>) {
        let Some((prev, next)) = self.neighbours(cx) else {
            return;
        };
        let (target, enter) = match edge {
            Edge::Up => (prev, Enter::Edge(Edge::Down, x)),
            Edge::Left => (prev, Enter::Edge(Edge::Right, x)),
            Edge::Down => (next, Enter::Edge(Edge::Up, x)),
            Edge::Right => (next, Enter::Edge(Edge::Left, x)),
        };
        if let Some(target) = target {
            self.open_unit(target, enter, window, cx);
        }
    }

    /// Backspace at the start of the open block, or Delete at its end: the window widens over
    /// the neighbour on that side, which joins the open units, and the deletion is made there,
    /// as in any editor. The caret stays where it is on the screen; the next compilation
    /// matches the window to the merged block (`rewindow`).
    fn join(&mut self, edge: Edge, word: bool, cx: &mut Context<Self>) {
        let neighbours = self.neighbours(cx);
        let (Some(editor), Some(file)) = (
            self.open.as_ref().map(|o| o.editor.clone()),
            self.file.clone(),
        ) else {
            return;
        };
        let Some(w) = editor.read(cx).window_range(cx) else {
            return;
        };
        let target = match (edge, neighbours) {
            (Edge::Left, Some((prev, _))) => prev,
            (Edge::Right, Some((_, next))) => next,
            _ => None,
        };
        let neighbour = target.and_then(|t| {
            let (document, plan) = self.current(cx)?;
            let range = self.live(&document, plan.units.get(t)?.range.clone(), cx)?;
            Some((t, range))
        });
        let buffer = file.read(cx).buffer();
        let widened = match (edge, &neighbour) {
            (Edge::Left, Some((_, r))) => r.start.min(w.start)..w.end,
            (Edge::Right, Some((_, r))) => w.start..r.end.max(w.end),
            // No block known there (text not compiled yet): the line beyond.
            (Edge::Left, None) => {
                buffer.line_start(buffer.line_of(w.start.saturating_sub(1)))..w.end
            }
            (Edge::Right, None) => w.start..buffer.line_end(buffer.line_of(w.end + 1)),
            (Edge::Up | Edge::Down, _) => return,
        };
        let caret = editor.read(cx).caret_bounds();
        let viewport_top = self.viewport.get().map(|b| b.origin.y);
        if let Some(open) = &mut self.open {
            if let Some((unit, _)) = neighbour {
                let units = &mut open.opening.units;
                if !units.contains(&unit) {
                    units.push(unit);
                    units.sort_unstable();
                }
            }
        }
        if let (Some(caret), Some(top)) = (caret, viewport_top) {
            self.hold_caret = Some(f32::from(caret.origin.y - top));
        }
        editor.update(cx, |e, cx| {
            e.set_window(Some(widened), cx);
            e.join(edge, word, cx);
            e.request_reveal(cx);
        });
        cx.notify();
    }

    /// The shared selection moved. Another view moved it out of the open block: the block
    /// closes and the view scrolls to the new place.
    fn moved(&mut self, file: &Entity<OpenFile>, cx: &mut Context<Self>) {
        let shared = file.read(cx).selection();
        if let Some(open) = &self.open {
            let editor = open.editor.read(cx);
            if editor.selection() == shared {
                return;
            }
            let inside = editor
                .window_range(cx)
                .is_some_and(|w| w.start <= shared.head && shared.head <= w.end);
            if inside {
                open.editor.update(cx, |e, cx| e.adopt_shared_selection(cx));
                return;
            }
            self.open = None;
            self.anchor = None;
        }
        self.reveal = true;
    }

    /// After a compilation: matches the open editor's window to the new blocks.
    fn rewindow(&mut self, cx: &mut Context<Self>) {
        let Some((document, plan)) = self.current(cx) else {
            return;
        };
        let Some(open) = &self.open else {
            return;
        };
        if open.plan_doc == document.id() {
            return;
        }
        let editor = open.editor.clone();
        let Some(w) = editor.read(cx).window_range(cx) else {
            return;
        };
        let caret = editor.read(cx).selection().head;
        let Some((revision, edits)) = self.edits(&document, cx) else {
            // The document cannot be placed on the live text: its units say nothing about
            // the window, which stands at its fallback place until the next compilation.
            if let Some(open) = &mut self.open {
                open.plan_doc = document.id();
                open.opening.units.clear();
            }
            return;
        };
        let wc = back(w.start, &edits)..back(w.end, &edits).max(back(w.start, &edits));
        let decided = layout::rewindow(&plan.units, &wc, back(caret, &edits));
        let viewport_top = self.viewport.get().map(|b| b.origin.y);
        let Some(open) = &mut self.open else {
            return;
        };
        open.plan_doc = document.id();
        let Some((range, units)) = decided else {
            open.opening.units.clear();
            return;
        };
        let Some(file) = &self.file else {
            return;
        };
        let live = match TrackedRange::since(file.read(cx).buffer(), range, revision) {
            Some(t) => t.range(),
            None => return,
        };
        if let Some(place) = plan.place_of(units[0]) {
            open.opening.fallback = place;
        }
        open.opening.units = units;
        if live != w {
            // The text above the caret in the frame changes: keep the caret where it is.
            if let (Some(caret), Some(top)) = (editor.read(cx).caret_bounds(), viewport_top) {
                self.hold_caret = Some(f32::from(caret.origin.y - top));
            }
            editor.update(cx, |e, cx| {
                e.set_window(Some(live), cx);
                e.request_reveal(cx);
            });
        }
    }

    // ---- the mouse ----------------------------------------------------------------------

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // The view gives the keyboard itself (to an editor, or to the desk); gpui's own
        // focus-on-click would take it back from the editor just opened.
        window.prevent_default();
        let (Some(bounds), Some(shown)) = (self.viewport.get(), self.shown.as_ref()) else {
            window.focus(&self.focus, cx);
            return;
        };
        let at = event.position - bounds.origin;
        let (x, y) = (
            f32::from(at.x) + self.scroll_x,
            f32::from(at.y) + self.scroll_y,
        );
        let layout = shown.layout.clone();
        let plan = shown.plan.clone();
        let document = shown.document.clone();
        let Some(i) = layout.piece_at(x, y) else {
            if plan.units.is_empty() && self.open.is_none() {
                // An empty file: start writing.
                self.open_whole(window, cx);
                return;
            }
            // The desk: close the block.
            self.close(window, cx);
            window.focus(&self.focus, cx);
            return;
        };
        let piece = &layout.pieces[i];
        match piece.kind {
            layout::PieceKind::Editor => {}
            // The rest of the open block, shown in its frame: the keyboard goes back there.
            layout::PieceKind::Continued => {
                if let Some(open) = &self.open {
                    open.editor.update(cx, |e, cx| {
                        e.focus(window, cx);
                        e.request_reveal(cx);
                    });
                }
            }
            layout::PieceKind::Chip { unit } => {
                let start = plan.units[unit].range.start;
                if let Some(live) = self.live(&document, start..start, cx) {
                    self.open_drawn(document.id(), unit, live.start, window, cx);
                }
            }
            layout::PieceKind::Band { unit, block, .. } => {
                let slot = layout.sheets[piece.sheet].slot;
                let Some(page) = plan.pages[slot].page else {
                    return;
                };
                let Some((px, py)) = layout.on_page(piece, x, y) else {
                    return;
                };
                self.click_band(&document, &plan, unit, block, page, (px, py), window, cx);
            }
        }
    }

    /// A click on a typeset band: opens the block under the glyph, the caret on it.
    #[allow(clippy::too_many_arguments)]
    fn click_band(
        &mut self,
        document: &Arc<Document>,
        plan: &Plan,
        unit: usize,
        block: usize,
        page: usize,
        (x, y): (f64, f64),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(file) = self.file.clone() else {
            return;
        };
        let path = file.read(cx).path().to_path_buf();
        let hit = document.source_at(PagePoint { page, x, y });
        let start = plan.units[unit].range.start;
        let (unit, offset) = match hit {
            Some(hit) if hit.path == path => {
                let u = layout::unit_at(&plan.units, hit.offset)
                    .filter(|u| !plan.units[*u].chip)
                    .unwrap_or(unit);
                let offset = if u == unit || plan.units[u].range.contains(&hit.offset) {
                    hit.offset
                } else {
                    plan.units[u].range.start
                };
                (u, offset)
            }
            Some(hit) => {
                let include = document
                    .flow()
                    .and_then(|m| m.blocks.get(block))
                    .is_some_and(|b| b.kind() == BlockKind::Include);
                if include {
                    self.open_included(hit.path, hit.offset, document, window, cx);
                    return;
                }
                (unit, start)
            }
            None => (unit, start),
        };
        if let Some(live) = self.live(document, offset..offset, cx) {
            self.open_drawn(document.id(), unit, live.start, window, cx);
        }
    }

    /// Opens `unit` of the plan drawn last (of document `drawn`), the caret at `live` (an
    /// offset of the live text). A compilation may have landed between that frame and the
    /// click: the unit is then found again in the current plan by the offset.
    fn open_drawn(
        &mut self,
        drawn: u64,
        unit: usize,
        live: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.current(cx).is_some_and(|(d, _)| d.id() == drawn) {
            self.open_unit(unit, Enter::At(live), window, cx);
        } else {
            self.go_to_offset(live, window, cx);
        }
    }

    /// A click on text an `#include` typeset: that file opens in Flow, at the click.
    fn open_included(
        &mut self,
        path: PathBuf,
        offset: usize,
        document: &Document,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let in_project = self
            .workspace
            .read(cx)
            .project()
            .is_some_and(|p| path.starts_with(&p.root));
        if !in_project {
            return;
        }
        let Ok(file) = self.workspace.update(cx, |ws, cx| ws.open(&path, cx)) else {
            return;
        };
        let revision = self
            .workspace
            .read(cx)
            .buffer_revision(&path, document.revision());
        let live = {
            let buffer = file.read(cx).buffer();
            revision
                .and_then(|r| TrackedRange::since(buffer, offset..offset, r))
                .map_or(buffer.clamp(offset.min(buffer.len())), |t| t.range().start)
        };
        file.update(cx, |f, cx| {
            f.set_selection(tyde_text::Selection::caret(live), cx)
        });
        self.pending = Some(path);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// A file opened by a click here: once its blocks are in, open the caret's.
    fn open_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.pending.clone() else {
            return;
        };
        if self.file.as_ref().map(|f| f.read(cx).path()) != Some(path.as_path()) {
            return;
        }
        if self.current(cx).is_some() {
            self.pending = None;
            self.open_at_caret(window, cx);
        }
    }

    // ---- scrolling and zoom ---------------------------------------------------------------

    /// The zoom factor for the label of a fixed zoom (fit modes name themselves).
    fn factor_hint(&self) -> f32 {
        match self.zoom {
            Zoom::Fixed(f) => f,
            _ => 1.,
        }
    }

    /// The viewport's size, or the window's before the first paint.
    fn viewport_size(&self, window: &Window) -> (f32, f32) {
        match self.viewport.get() {
            Some(b) => (f32::from(b.size.width), f32::from(b.size.height)),
            None => {
                let s = window.viewport_size();
                (f32::from(s.width), f32::from(s.height))
            }
        }
    }

    /// The zoom factor `zoom` comes to for `plan` in a viewport of `viewport`.
    fn factor_of(zoom: Zoom, plan: &Plan, viewport: (f32, f32)) -> f32 {
        let widest = plan.pages.iter().map(|p| p.width).fold(0., f64::max);
        let zoom = match zoom {
            // An endless page has no height to fit.
            Zoom::FitPage => Zoom::FitWidth,
            z => z,
        };
        zoom.factor((widest, 1.), viewport, MARGINS)
    }

    fn factor(&mut self, window: &Window, cx: &App) -> f32 {
        let viewport = self.viewport_size(window);
        match self.current(cx) {
            Some((_, plan)) => Self::factor_of(self.zoom, &plan, viewport),
            None => self.factor_hint(),
        }
    }

    /// Changes the zoom keeping the desk point under `anchor` (viewport coordinates; the
    /// viewport's centre if `None`) about where it is.
    fn set_zoom(
        &mut self,
        zoom: Zoom,
        anchor: Option<(f32, f32)>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let viewport = self.viewport_size(window);
        let (ax, ay) = anchor.unwrap_or((viewport.0 / 2., viewport.1 / 2.));
        if let Some(shown) = &self.shown {
            let before = shown.layout.px_per_pt;
            let after = Self::factor_of(zoom, &shown.plan, viewport) * PT_TO_PX;
            let ratio = after / before.max(1e-3);
            // Desk points scale about the top margin; the open frame does not, which a
            // relayout corrects at the next frame.
            let y = self.scroll_y + ay - MARGINS.pad_y;
            self.scroll_y = (y * ratio + MARGINS.pad_y - ay).max(0.);
            let x = self.scroll_x + ax;
            self.scroll_x = (x * ratio - ax).max(0.);
        }
        self.zoom = zoom;
        self.anchor = None;
        // The scroll was scaled here already.
        self.last_ppp = 0.;
        cx.notify();
    }

    fn zoom_in(&mut self, _: &ZoomIn, window: &mut Window, cx: &mut Context<Self>) {
        let f = layout::step_in(self.factor(window, cx));
        self.set_zoom(Zoom::Fixed(f), None, window, cx);
    }

    fn zoom_out(&mut self, _: &ZoomOut, window: &mut Window, cx: &mut Context<Self>) {
        let f = layout::step_out(self.factor(window, cx));
        self.set_zoom(Zoom::Fixed(f), None, window, cx);
    }

    fn actual_size(&mut self, _: &ActualSize, window: &mut Window, cx: &mut Context<Self>) {
        self.set_zoom(Zoom::Fixed(1.), None, window, cx);
    }

    fn fit_width(&mut self, _: &FitWidth, window: &mut Window, cx: &mut Context<Self>) {
        self.set_zoom(Zoom::FitWidth, None, window, cx);
    }

    fn scroll_by(&mut self, dx: f32, dy: f32, window: &Window, cx: &mut Context<Self>) {
        self.scroll_x += dx;
        self.scroll_y += dy;
        if let Some(shown) = &self.shown {
            let viewport = self.viewport_size(window);
            self.scroll_x = layout::clamp_scroll(self.scroll_x, shown.layout.width, viewport.0);
            self.scroll_y = layout::clamp_scroll(self.scroll_y, shown.layout.height, viewport.1);
        }
        cx.notify();
    }

    fn page_step(&self, window: &Window) -> f32 {
        (self.viewport_size(window).1 - ARROW_STEP).max(ARROW_STEP)
    }

    fn scroll_up(&mut self, _: &ScrollUp, window: &mut Window, cx: &mut Context<Self>) {
        self.scroll_by(0., -ARROW_STEP, window, cx);
    }

    fn scroll_down(&mut self, _: &ScrollDown, window: &mut Window, cx: &mut Context<Self>) {
        self.scroll_by(0., ARROW_STEP, window, cx);
    }

    fn page_up(&mut self, _: &PageUp, window: &mut Window, cx: &mut Context<Self>) {
        let step = self.page_step(window);
        self.scroll_by(0., -step, window, cx);
    }

    fn page_down(&mut self, _: &PageDown, window: &mut Window, cx: &mut Context<Self>) {
        let step = self.page_step(window);
        self.scroll_by(0., step, window, cx);
    }

    fn top(&mut self, _: &Top, _: &mut Window, cx: &mut Context<Self>) {
        self.scroll_y = 0.;
        cx.notify();
    }

    fn bottom(&mut self, _: &Bottom, window: &mut Window, cx: &mut Context<Self>) {
        self.scroll_by(0., 1e12, window, cx);
    }

    fn wheel(&mut self, event: &ScrollWheelEvent, window: &mut Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(gpui::px(WHEEL_LINE));
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        if event.modifiers.control {
            let origin = self.viewport.get().map(|b| b.origin).unwrap_or_default();
            let at = event.position - origin;
            let factor = self.factor(window, cx) * 1.1_f32.powf(dy / WHEEL_LINE);
            let factor = factor.clamp(layout::MIN_ZOOM, layout::MAX_ZOOM);
            self.set_zoom(
                Zoom::Fixed(factor),
                Some((f32::from(at.x), f32::from(at.y))),
                window,
                cx,
            );
        } else if event.modifiers.shift && dx == 0. {
            self.scroll_by(-dy, 0., window, cx);
        } else {
            self.scroll_by(-dx, -dy, window, cx);
        }
        cx.stop_propagation();
    }

    /// The editor's caret (window coordinates) should show.
    fn reveal_caret(&mut self, caret: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bounds) = self.viewport.get() else {
            return;
        };
        let viewport = self.viewport_size(window);
        let y0 = f32::from(caret.origin.y - bounds.origin.y);
        let y1 = y0 + f32::from(caret.size.height);
        let before = self.scroll_y;
        if let Some(held) = self.hold_caret.take() {
            self.scroll_y += y0 - held;
        } else {
            let desk = layout::reveal(
                self.scroll_y,
                viewport.1,
                self.scroll_y + y0,
                self.scroll_y + y1,
                REVEAL_MARGIN.min(viewport.1 / 4.),
            );
            self.scroll_y = desk;
        }
        if let Some(shown) = &self.shown {
            self.scroll_y = layout::clamp_scroll(self.scroll_y, shown.layout.height, viewport.1);
        }
        if self.scroll_y != before {
            cx.notify();
        }
    }
}
