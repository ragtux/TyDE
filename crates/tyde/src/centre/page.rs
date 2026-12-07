//! Page mode: the true paged output of the Page snapshot, every page a sheet on the desk.
//!
//! **Drawing.** The view scrolls by itself (no gpui scroll container): it lays every page
//! out with [`layout::Layout`] (cheap, a few numbers per page) and builds elements only for
//! the pages in the viewport and a margin around it, so a document of a thousand pages
//! costs what one of three does. Each page asks the engine for its bitmap at
//! `zoom × window.scale_factor()` pixels per point every frame; a page not rendered yet is
//! a blank sheet, a stand-in is drawn stretched until the exact bitmap arrives. Past a few
//! megapixels a page is drawn as horizontal bands of the visible part over a low-resolution
//! copy of the whole page ([`layout::use_bands`]). While the zoom changes (keys, ctrl+wheel,
//! a fit mode on a resizing window) bitmaps keep being asked at the old scale and drawn
//! scaled; the new scale is asked for once the zoom has rested for [`SETTLE`].
//!
//! **The caret.** The shared selection's head is mapped back onto the compiled text
//! (`Workspace::buffer_revision`, [`layout::back`]), then to the page with
//! `Document::carets` (a thin accent bar) and to its block with a block map of the paged
//! document (`tyde_flow::map_blocks` against the open file, computed off the UI thread once
//! per compilation): the block is ringed as in the mockup, and after a click its source
//! shows read-only in an overlay under it (Esc closes it). The view scrolls to the caret
//! when Page mode comes up and when the caret moves in another view.
//!
//! **Clicks.** A click puts the shared selection where the click points in the source
//! (`Document::source_at`, else the start of the block under the pointer). Text from
//! another file of the project opens that file. A double click, or Enter, goes to Source at
//! that place.
//!
//! **Errors.** No document yet: "Compiling…", or the diagnostics listed on the desk when the
//! first compilation failed. A later failure keeps the last good pages under a strip
//! listing the errors; clicking one opens its place in Source.
//!
//! **Keys** (context [`PAGE_CONTEXT`], see [`bind_keys`]): ctrl-= / ctrl-- step the zoom,
//! ctrl-0 is 100 %, ctrl-9 fits the width, ctrl-8 the whole page; arrows, PageUp/PageDown,
//! space, Home/End scroll; Enter edits the caret's place in Source; Esc closes the overlay.

pub(super) mod layout; // also Flow's: zoom steps, scrolling, offsets through edits

use self::layout::{Layout, Margins, Rect, Zoom, PT_TO_PX};
use super::{nothing_open, sheet, CentreView};
use crate::actions;
use crate::model::{FileEvent, Images, OpenFile, Workspace, WorkspaceEvent};
use crate::session::Mode;
use crate::theme::{metrics as m, Theme};
use gpui::{
    actions, canvas, div, img, point, prelude::*, px, relative, rgb, App, Bounds, Context, Div,
    Entity, FocusHandle, Focusable, FontStyle, FontWeight, HighlightStyle, Hsla, KeyBinding,
    MouseButton, MouseDownEvent, MouseMoveEvent, ObjectFit, Pixels, ScrollWheelEvent, SharedString,
    StyledImage, StyledText, Subscription, Task, UnderlineStyle, Window,
};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use tyde_engine::{Caret, Document, Level, PagePoint, Snapshot, View};
use tyde_flow::{BlockKind, FlowMap, Role};
use tyde_text::{Edit, Selection};

actions!(
    page_view,
    [
        ZoomIn,
        ZoomOut,
        ActualSize,
        FitWidth,
        FitPage,
        ScrollUp,
        ScrollDown,
        ScrollLeft,
        ScrollRight,
        PageUp,
        PageDown,
        Top,
        Bottom,
        EditInSource,
        CloseOverlay,
    ]
);

/// The key context of the Page view's root.
pub const PAGE_CONTEXT: &str = "PageView";

pub fn bind_keys(cx: &mut App) {
    let page = Some(PAGE_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("ctrl-=", ZoomIn, page),
        KeyBinding::new("ctrl-+", ZoomIn, page),
        KeyBinding::new("ctrl-shift-=", ZoomIn, page),
        KeyBinding::new("ctrl--", ZoomOut, page),
        KeyBinding::new("ctrl-0", ActualSize, page),
        KeyBinding::new("ctrl-9", FitWidth, page),
        KeyBinding::new("ctrl-8", FitPage, page),
        KeyBinding::new("up", ScrollUp, page),
        KeyBinding::new("down", ScrollDown, page),
        KeyBinding::new("left", ScrollLeft, page),
        KeyBinding::new("right", ScrollRight, page),
        KeyBinding::new("pageup", PageUp, page),
        KeyBinding::new("pagedown", PageDown, page),
        KeyBinding::new("shift-space", PageUp, page),
        KeyBinding::new("space", PageDown, page),
        KeyBinding::new("home", Top, page),
        KeyBinding::new("ctrl-home", Top, page),
        KeyBinding::new("end", Bottom, page),
        KeyBinding::new("ctrl-end", Bottom, page),
        KeyBinding::new("enter", EditInSource, page),
        KeyBinding::new("escape", CloseOverlay, page),
    ]);
}

/// How long the zoom must rest before bitmaps are asked for at its scale.
const SETTLE: Duration = Duration::from_millis(180);
/// Logical pixels an arrow key scrolls.
const ARROW_STEP: f32 = 48.;
/// A wheel "line" in logical pixels.
const WHEEL_LINE: f32 = 40.;
/// Pages this far outside the viewport (in viewports) are rendered ahead of time.
const PREFETCH: f32 = 0.5;
/// The scale of the whole-page bitmap under the bands of a page drawn in bands.
const BACKDROP_SCALE: f32 = 1.5;
/// Source lines the overlay shows before it cuts off.
const OVERLAY_LINES: usize = 14;
/// Errors the strip lists before "and N more".
const STRIP_ERRORS: usize = 3;

const MARGINS: Margins = Margins {
    pad_x: m::DESK_PAD_X,
    pad_y: m::DESK_PAD_Y,
    gap: m::PAGE_GAP,
};

/// Where the caret is on the pages: computed off the UI thread for one document, file and
/// offset of its compiled text.
struct CaretPlace {
    key: CaretKey,
    carets: Vec<Caret>,
}

#[derive(Clone, PartialEq, Eq)]
struct CaretKey {
    document: u64,
    path: PathBuf,
    offset: usize,
}

/// The open file's blocks located on the paged document.
struct Blocks {
    document: u64,
    path: PathBuf,
    /// `None` when the file is not part of the document.
    map: Option<Arc<FlowMap>>,
}

/// A diagnostic made readable: where, as a line and column, and what.
struct DiagRow {
    error: bool,
    /// `file:line:col`, or nothing when the diagnostic has no place.
    place: Option<SharedString>,
    message: SharedString,
    hints: Vec<SharedString>,
    /// Absolute path and byte offset in the text compiled, for going there.
    target: Option<(PathBuf, usize)>,
}

/// A drag of the scroll bar's thumb.
#[derive(Clone, Copy)]
struct ThumbDrag {
    start_mouse: f32,
    start_scroll: f32,
}

pub struct PageView {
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
    caret: Option<CaretPlace>,
    caret_task: Option<(CaretKey, Task<()>)>,
    blocks: Option<Blocks>,
    blocks_task: Option<((u64, PathBuf), Task<()>)>,
    diagnostics: Option<(Arc<Snapshot>, Arc<Vec<DiagRow>>)>,
    /// Scroll to the caret once its place is known.
    reveal: bool,
    /// The next `Moved` of the open file is this view's own doing (a click).
    own_move: bool,
    /// A file this view is opening, and whether its selection moves: showing it needs no
    /// reveal, and its `Moved` is this view's own.
    opening: Option<(PathBuf, bool)>,
    /// The caret block's source shows under it.
    overlay: bool,
    drag: Option<ThumbDrag>,
    /// For the status bar: the page most in view and the count.
    position: Option<(usize, usize)>,
    _workspace_events: Subscription,
    _file_events: Vec<Subscription>,
}

impl CentreView for PageView {
    fn new(workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self {
        let events = cx.subscribe(
            &workspace,
            |this, _, event: &WorkspaceEvent, cx| match event {
                WorkspaceEvent::Compiled(View::Page) | WorkspaceEvent::Woke => cx.notify(),
                WorkspaceEvent::ModeChanged if this.workspace.read(cx).mode() == Mode::Page => {
                    this.reveal = true;
                    cx.notify();
                }
                _ => {}
            },
        );
        PageView {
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
            caret: None,
            caret_task: None,
            blocks: None,
            blocks_task: None,
            diagnostics: None,
            reveal: true,
            own_move: false,
            opening: None,
            overlay: false,
            drag: None,
            position: None,
            _workspace_events: events,
            _file_events: Vec::new(),
        }
    }

    fn set_file(&mut self, file: Option<Entity<OpenFile>>, cx: &mut Context<Self>) {
        if file == self.file {
            return;
        }
        self._file_events = match &file {
            Some(file) => vec![
                cx.observe(file, |_, _, cx| cx.notify()),
                cx.subscribe(file, |this, _, event: &FileEvent, cx| {
                    if *event == FileEvent::Moved {
                        if std::mem::take(&mut this.own_move) {
                            return;
                        }
                        // The caret moved in another view.
                        this.reveal = true;
                        this.overlay = false;
                        cx.notify();
                    }
                }),
            ],
            None => Vec::new(),
        };
        let path = file.as_ref().map(|f| f.read(cx).path().to_path_buf());
        let opened_here = self
            .opening
            .take()
            .filter(|(p, _)| Some(p) == path.as_ref());
        self.reveal = opened_here.is_none();
        self.own_move = opened_here.as_ref().is_some_and(|(_, moves)| *moves);
        // A file opened by a click here shows the overlay the click asked for.
        self.overlay = opened_here.is_some();
        self.file = file;
        cx.notify();
    }

    fn zoom_label(&self) -> Option<SharedString> {
        Some(self.zoom.label(self.factor_hint()).into())
    }

    fn position_label(&self) -> Option<SharedString> {
        self.position
            .map(|(page, count)| format!("Page {} of {count}", page + 1).into())
    }
}

impl Focusable for PageView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// What the view shows on this frame.
struct Frame {
    snapshot: Option<Arc<Snapshot>>,
    document: Option<Arc<Document>>,
}

impl PageView {
    fn frame(&self, cx: &App) -> Frame {
        let snapshot = self.workspace.read(cx).snapshot(View::Page).cloned();
        let document = snapshot.as_ref().and_then(|s| s.document.clone());
        Frame { snapshot, document }
    }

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

    fn layout(&self, document: &Document, viewport: (f32, f32)) -> Layout {
        let pages = document.pages();
        let widest = pages.iter().map(|p| p.width).fold(0., f64::max);
        let tallest = pages.iter().map(|p| p.height).fold(0., f64::max);
        let factor = self.zoom.factor((widest, tallest), viewport, MARGINS);
        Layout::new(
            pages.iter().map(|p| (p.width, p.height)),
            factor * PT_TO_PX,
            viewport.0,
            MARGINS,
        )
    }

    fn clamp_scroll(&mut self, layout: &Layout, viewport: (f32, f32)) {
        self.scroll_x = layout::clamp_scroll(self.scroll_x, layout.width, viewport.0);
        self.scroll_y = layout::clamp_scroll(self.scroll_y, layout.height, viewport.1);
    }

    // ---- zoom ------------------------------------------------------------------

    /// Changes the zoom keeping the desk point under `anchor` (viewport coordinates; the
    /// viewport's centre if `None`) where it is.
    fn set_zoom(
        &mut self,
        zoom: Zoom,
        anchor: Option<(f32, f32)>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let viewport = self.viewport_size(window);
        let Some(document) = self.frame(cx).document else {
            self.zoom = zoom;
            cx.notify();
            return;
        };
        let (ax, ay) = anchor.unwrap_or((viewport.0 / 2., viewport.1 / 2.));
        let before = self.layout(&document, viewport);
        let spot = before.anchor(self.scroll_x + ax, self.scroll_y + ay);
        self.zoom = zoom;
        let after = self.layout(&document, viewport);
        let (x, y) = after.place(spot);
        self.scroll_x = x - ax;
        self.scroll_y = y - ay;
        self.clamp_scroll(&after, viewport);
        cx.notify();
    }

    /// The zoom factor now in effect.
    fn factor(&self, window: &Window, cx: &App) -> f32 {
        match self.frame(cx).document {
            Some(document) => {
                self.layout(&document, self.viewport_size(window)).px_per_pt / PT_TO_PX
            }
            None => self.factor_hint(),
        }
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

    fn fit_page(&mut self, _: &FitPage, window: &mut Window, cx: &mut Context<Self>) {
        // The page most in view fills the desk.
        let viewport = self.viewport_size(window);
        self.set_zoom(Zoom::FitPage, None, window, cx);
        if let Some(document) = self.frame(cx).document {
            let layout = self.layout(&document, viewport);
            if let Some((page, _)) = self.position {
                if let Some(p) = layout.pages.get(page) {
                    self.scroll_y = p.y - MARGINS.pad_y;
                    self.clamp_scroll(&layout, viewport);
                }
            }
        }
    }

    // ---- scrolling -------------------------------------------------------------

    fn scroll_by(&mut self, dx: f32, dy: f32, window: &Window, cx: &mut Context<Self>) {
        self.scroll_x += dx;
        self.scroll_y += dy;
        if let Some(document) = self.frame(cx).document {
            let viewport = self.viewport_size(window);
            let layout = self.layout(&document, viewport);
            self.clamp_scroll(&layout, viewport);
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

    fn scroll_left(&mut self, _: &ScrollLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.scroll_by(-ARROW_STEP, 0., window, cx);
    }

    fn scroll_right(&mut self, _: &ScrollRight, window: &mut Window, cx: &mut Context<Self>) {
        self.scroll_by(ARROW_STEP, 0., window, cx);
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
        let delta = event.delta.pixel_delta(px(WHEEL_LINE));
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

    // ---- the caret -------------------------------------------------------------

    /// The open file's path and the caret's offset in `document`'s text of it.
    fn caret_key(&self, document: &Document, cx: &App) -> Option<CaretKey> {
        let file = self.file.as_ref()?.read(cx);
        let path = file.path().to_path_buf();
        let edits = self.edits_since(&path, document.revision(), cx)?;
        Some(CaretKey {
            document: document.id(),
            offset: layout::back(file.selection().head, &edits),
            path,
        })
    }

    /// The edits to `path`'s buffer since the text compiled at `revision` (none for a file
    /// no buffer holds: the disk's text is what compiled). `None` when the document is too
    /// old to place on the live text (only Flow compiled for a long while): it is stale, and
    /// the caret, the overlay and clicks wait for the next compilation.
    fn edits_since(&self, path: &Path, revision: u64, cx: &App) -> Option<Vec<Edit>> {
        let workspace = self.workspace.read(cx);
        let Some(file) = workspace.files().find(|f| f.read(cx).path() == path) else {
            return Some(Vec::new());
        };
        let buffer = file.read(cx).buffer();
        workspace
            .buffer_revision(path, revision)
            .and_then(|r| buffer.edits_since(r))
            .map(|edits| edits.cloned().collect())
    }

    /// Starts the background work for the caret's place and the block map, when they are not
    /// for `document` and the current caret.
    fn update_caret(&mut self, document: &Arc<Document>, cx: &mut Context<Self>) {
        let Some(key) = self.caret_key(document, cx) else {
            return;
        };
        let have = self.caret.as_ref().is_some_and(|c| c.key == key);
        let asked = self.caret_task.as_ref().is_some_and(|(k, _)| *k == key);
        if !have && !asked {
            let doc = document.clone();
            let k = key.clone();
            let work = cx.background_spawn(async move { doc.carets(&k.path, k.offset) });
            let k = key.clone();
            let task = cx.spawn(async move |this, cx| {
                let carets = work.await;
                let _ = this.update(cx, |this, cx| {
                    this.caret = Some(CaretPlace { key: k, carets });
                    this.caret_task = None;
                    cx.notify();
                });
            });
            self.caret_task = Some((key.clone(), task));
        }

        let blocks_key = (document.id(), key.path.clone());
        let have = self
            .blocks
            .as_ref()
            .is_some_and(|b| (b.document, &b.path) == (blocks_key.0, &blocks_key.1));
        let asked = self
            .blocks_task
            .as_ref()
            .is_some_and(|(k, _)| *k == blocks_key);
        if !have && !asked {
            let doc = document.clone();
            let path = key.path.clone();
            let work = cx.background_spawn(async move {
                let source = doc.world().source_at(&path)?;
                Some(Arc::new(tyde_flow::map_blocks(
                    doc.world(),
                    &source,
                    doc.typst(),
                )))
            });
            let (id, path) = blocks_key.clone();
            let task = cx.spawn(async move |this, cx| {
                let map = work.await;
                let _ = this.update(cx, |this, cx| {
                    this.blocks = Some(Blocks {
                        document: id,
                        path,
                        map,
                    });
                    this.blocks_task = None;
                    cx.notify();
                });
            });
            self.blocks_task = Some((blocks_key, task));
        }
    }

    /// The caret's glyph positions, if they are known for `key`.
    fn carets(&self, key: &CaretKey) -> Option<&[Caret]> {
        self.caret
            .as_ref()
            .filter(|c| c.key == *key)
            .map(|c| c.carets.as_slice())
    }

    /// The block holding the caret, with its map, if the map is in for `key`'s document.
    fn caret_block(&self, key: &CaretKey) -> Option<(&FlowMap, usize)> {
        let blocks = self.blocks.as_ref()?;
        if blocks.document != key.document || blocks.path != key.path {
            return None;
        }
        let map = blocks.map.as_deref()?;
        let index = map.blocks.iter().position(|b| {
            let r = b.range();
            r.start <= key.offset
                && key.offset <= r.end
                && !b.kind().is_definition()
                && b.kind() != BlockKind::Include
                && b.is_visible()
        })?;
        Some((map, index))
    }

    // ---- going to a source position -----------------------------------------------

    /// Places the shared selection at `offset` of `path`'s text as compiled at `revision`,
    /// opening the file when it is another one of the project (or when `to_source`).
    fn go_to(
        &mut self,
        path: PathBuf,
        offset: usize,
        revision: u64,
        to_source: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let same = self
            .file
            .as_ref()
            .is_some_and(|f| f.read(cx).path() == path);
        let file = if same {
            self.file.clone()
        } else {
            let workspace = self.workspace.read(cx);
            let in_project = workspace
                .project()
                .is_some_and(|p| path.starts_with(&p.root));
            if !(in_project || to_source) {
                return;
            }
            self.workspace.update(cx, |ws, cx| ws.open(&path, cx)).ok()
        };
        let Some(file) = file else {
            return;
        };
        let Some(edits) = self.edits_since(&path, revision, cx) else {
            return;
        };
        let live = {
            let buffer = file.read(cx).buffer();
            buffer.clamp(layout::forward(offset, &edits).min(buffer.len()))
        };
        // The `Moved` this causes is this view's own; a file being opened gets this view's
        // subscription before the event is delivered, so it is expected there too.
        let moves = file.read(cx).selection() != Selection::caret(live);
        if same {
            self.own_move = moves;
        } else {
            self.opening = Some((path.clone(), moves));
        }
        file.update(cx, |f, cx| f.set_selection(Selection::caret(live), cx));
        self.overlay = true;
        if to_source {
            window.dispatch_action(Box::new(actions::ShowSource), cx);
        }
        cx.notify();
    }

    fn edit_in_source(&mut self, _: &EditInSource, window: &mut Window, cx: &mut Context<Self>) {
        window.dispatch_action(Box::new(actions::ShowSource), cx);
    }

    fn close_overlay(&mut self, _: &CloseOverlay, _: &mut Window, cx: &mut Context<Self>) {
        self.overlay = false;
        cx.notify();
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let (Some(bounds), Some(document)) = (self.viewport.get(), self.frame(cx).document) else {
            return;
        };
        let viewport = self.viewport_size(window);
        let layout = self.layout(&document, viewport);
        let at = event.position - bounds.origin;
        let (x, y) = (
            f32::from(at.x) + self.scroll_x,
            f32::from(at.y) + self.scroll_y,
        );
        let Some((page, px, py)) = layout.page_at(x, y) else {
            return;
        };
        let to_source = event.click_count >= 2;
        let hit = document.source_at(PagePoint { page, x: px, y: py });
        let (path, offset) = match hit {
            Some(hit) => (hit.path, hit.offset),
            None => {
                // Inside a block's area but on no glyph (a callout's padding): its start.
                let Some(blocks) = &self.blocks else { return };
                let Some(map) = blocks
                    .map
                    .as_deref()
                    .filter(|_| blocks.document == document.id())
                else {
                    return;
                };
                let Some(block) = map.blocks.iter().find(|b| {
                    b.kind() != BlockKind::Include
                        && b.regions.iter().any(|r| {
                            r.page == page
                                && r.role == Role::Flow
                                && (r.rect.x0..=r.rect.x1).contains(&px)
                                && (r.rect.y0..=r.rect.y1).contains(&py)
                        })
                }) else {
                    return;
                };
                (blocks.path.clone(), block.range().start)
            }
        };
        self.go_to(path, offset, document.revision(), to_source, window, cx);
    }

    // ---- diagnostics -------------------------------------------------------------

    /// The snapshot's diagnostics made readable, computed once per snapshot.
    fn diagnostics(&mut self, snapshot: &Arc<Snapshot>, cx: &App) -> Arc<Vec<DiagRow>> {
        if let Some((cached, rows)) = &self.diagnostics {
            if Arc::ptr_eq(cached, snapshot) {
                return rows.clone();
            }
        }
        let workspace = self.workspace.read(cx);
        let root = workspace.target().map(|t| t.root.clone());
        let rows: Vec<DiagRow> = snapshot
            .diagnostics
            .iter()
            .map(|d| {
                let path = match (&root, &d.file) {
                    (Some(root), Some(file)) => Some(root.join(file)),
                    _ => None,
                };
                let offset = d.range.as_ref().map(|r| r.start);
                let place = d.file.as_ref().map(|file| {
                    let text = path.as_ref().and_then(|p| {
                        let open = workspace.files().find(|f| f.read(cx).path() == p);
                        match open {
                            Some(f) => Some(f.read(cx).buffer().text()),
                            None => std::fs::read_to_string(p).ok(),
                        }
                    });
                    match (text, offset) {
                        (Some(text), Some(offset)) => {
                            let (line, column) = line_column(&text, offset);
                            format!("{file}:{line}:{column}")
                        }
                        _ => file.clone(),
                    }
                    .into()
                });
                DiagRow {
                    error: d.level == Level::Error,
                    place,
                    message: d.message.clone().into(),
                    hints: d.hints.iter().map(|h| h.clone().into()).collect(),
                    target: path.zip(offset),
                }
            })
            .collect();
        let rows = Arc::new(rows);
        self.diagnostics = Some((snapshot.clone(), rows.clone()));
        rows
    }
}

/// What the overlay's header calls a block that is not a call.
pub(super) fn kind_name(kind: BlockKind) -> &'static str {
    match kind {
        BlockKind::Heading => "heading",
        BlockKind::Paragraph => "paragraph",
        BlockKind::List => "bullet list",
        BlockKind::Enum => "numbered list",
        BlockKind::Terms => "term list",
        BlockKind::Equation => "equation",
        BlockKind::Raw => "raw block",
        BlockKind::Figure => "figure",
        BlockKind::Table => "table",
        BlockKind::Image => "image",
        BlockKind::Outline => "outline",
        BlockKind::Bibliography => "bibliography",
        BlockKind::Include => "include",
        BlockKind::Call => "call",
        BlockKind::Code => "code",
        BlockKind::SetRule => "set rule",
        BlockKind::ShowRule => "show rule",
        BlockKind::Let => "let",
        BlockKind::Import => "import",
        BlockKind::Comment => "comment",
    }
}

/// One-based line and column (in characters) of a byte offset.
fn line_column(text: &str, offset: usize) -> (usize, usize) {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    let before = &text[..offset];
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
    (line, column)
}

// ---- rendering -------------------------------------------------------------------

impl Render for PageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(cx);
        let root = self.root(window, cx);
        if self.file.is_none() {
            self.position = None;
            return root.child(nothing_open(&theme));
        }
        let Frame { snapshot, document } = self.frame(cx);
        let Some(document) = document else {
            self.position = None;
            let failed = snapshot.as_ref().filter(|s| s.has_errors());
            return match failed {
                Some(snapshot) => {
                    let rows = self.diagnostics(snapshot, cx);
                    let revision = snapshot.revision;
                    root.child(self.diagnostics_list(&rows, revision, &theme, cx))
                }
                None => root.child(
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(theme.text_muted)
                        .child("Compiling…"),
                ),
            };
        };

        let viewport = self.viewport_size(window);
        let known = self.viewport.get().is_some();
        let layout = self.layout(&document, viewport);
        self.clamp_scroll(&layout, viewport);
        let position = layout
            .current_page(self.scroll_y, self.scroll_y + viewport.1)
            .map(|page| (page, layout.pages.len()));
        if position != self.position {
            self.position = position;
            // The shell observes this view: the status bar follows.
            cx.notify();
        }

        // The scale bitmaps are asked at, held while the zoom moves.
        let target = (layout.px_per_pt * window.scale_factor() * 64.).round() / 64.;
        if !known || self.settled_scale <= 0. {
            self.settled_scale = target;
            self.settle = None;
        } else if target == self.settled_scale {
            self.settle = None;
        } else if self.settle.as_ref().map(|(t, _)| *t) != Some(target) {
            let timer = cx.background_executor().timer(SETTLE);
            let task = cx.spawn(async move |this, cx| {
                timer.await;
                let _ = this.update(cx, |this, cx| {
                    this.settled_scale = target;
                    this.settle = None;
                    cx.notify();
                });
            });
            self.settle = Some((target, task));
        }
        let scale = self.settled_scale;

        // The caret and its block.
        self.update_caret(&document, cx);
        let key = self.caret_key(&document, cx);
        if self.reveal && known {
            if let Some(key) = &key {
                self.try_reveal(key, &layout, viewport);
            } else {
                self.reveal = false;
            }
        }

        let engine = self.workspace.read(cx).engine().cloned();
        let (top, bottom) = (self.scroll_y, self.scroll_y + viewport.1);
        let margin = viewport.1 * PREFETCH;
        let shown = layout.visible(top, bottom);
        let ahead = layout.visible(top - margin, bottom + margin);
        // Ask for the pages ahead first: the engine renders the newest request first.
        if let Some(engine) = &engine {
            for i in ahead.clone().filter(|i| !shown.contains(i)) {
                let p = &document.pages()[i];
                if !layout::use_bands(p.width, p.height, scale) {
                    engine.page_image(&document, i, scale);
                }
            }
        }
        let (sx, sy) = (self.scroll_x, self.scroll_y);
        let mut pages = Vec::new();
        for i in shown.clone().rev() {
            let rect = layout.pages[i];
            let info = document.pages()[i];
            let mut sheet = sheet(rect.w, &theme)
                .absolute()
                .left(px(rect.x - sx))
                .top(px(rect.y - sy))
                .w(px(rect.w))
                .h(px(rect.h))
                .overflow_hidden();
            if let Some(engine) = &engine {
                if layout::use_bands(info.width, info.height, scale) {
                    if let Some(r) = engine.page_image(&document, i, BACKDROP_SCALE.min(scale)) {
                        sheet = sheet.child(picture(
                            self.images.get(&r.bitmap),
                            0.,
                            0.,
                            rect.w,
                            rect.h,
                        ));
                    }
                    let ppp = layout.px_per_pt as f64;
                    let from = ((top - rect.y) as f64 / ppp).max(0.);
                    let to = ((bottom - rect.y) as f64 / ppp).min(info.height);
                    for (y0, y1) in layout::bands(info.height, scale, from, to) {
                        if let Some(bitmap) = engine.band_image(&document, i, y0, y1, scale) {
                            sheet = sheet.child(picture(
                                self.images.get(&bitmap),
                                0.,
                                (y0 * ppp) as f32,
                                rect.w,
                                ((y1 - y0) * ppp) as f32,
                            ));
                        }
                    }
                } else if let Some(r) = engine.page_image(&document, i, scale) {
                    sheet =
                        sheet.child(picture(self.images.get(&r.bitmap), 0., 0., rect.w, rect.h));
                }
            }
            pages.push(sheet);
        }
        pages.reverse();

        // The ring around the caret's block, the caret, the overlay.
        let mut marks: Vec<Div> = Vec::new();
        let mut overlay = None;
        if let Some(key) = &key {
            let ppp = layout.px_per_pt;
            if let Some((map, index)) = self.caret_block(key) {
                let block = &map.blocks[index];
                // The overlay hangs under the block's last region, when that is in view.
                let last = block
                    .regions
                    .iter()
                    .rfind(|r| r.role == Role::Flow)
                    .filter(|r| shown.contains(&r.page))
                    .and_then(|r| {
                        layout.on_desk(r.page, r.rect.x0, r.rect.y0, r.rect.x1, r.rect.y1)
                    });
                for r in block.regions.iter().filter(|r| r.role != Role::Artifact) {
                    if !shown.contains(&r.page) {
                        continue;
                    }
                    let Some(rect) =
                        layout.on_desk(r.page, r.rect.x0, r.rect.y0, r.rect.x1, r.rect.y1)
                    else {
                        continue;
                    };
                    let out = m::PAGE_RING_OFFSET + m::PAGE_RING_WIDTH;
                    marks.push(
                        div()
                            .absolute()
                            .left(px(rect.x - sx - out))
                            .top(px(rect.y - sy - out))
                            .w(px(rect.w + 2. * out))
                            .h(px(rect.h + 2. * out))
                            .border_2()
                            .border_color(theme.accent)
                            .rounded(px(m::PAGE_RING_RADIUS)),
                    );
                }
                if self.overlay {
                    if let Some(rect) = last {
                        overlay = self.source_overlay(
                            block,
                            &key.path,
                            document.revision(),
                            rect,
                            (sx, sy),
                            viewport,
                            &theme,
                            cx,
                        );
                    }
                }
            }
            if let Some(carets) = self.carets(key) {
                for c in carets.iter().filter(|c| shown.contains(&c.page)) {
                    let Some(rect) =
                        layout.on_desk(c.page, c.x, c.y - 0.8 * c.size, c.x, c.y + 0.2 * c.size)
                    else {
                        continue;
                    };
                    marks.push(
                        div()
                            .absolute()
                            .left(px(rect.x - sx - 1.))
                            .top(px(rect.y - sy))
                            .w(px((ppp * 0.75).clamp(1.5, 3.)))
                            .h(px(rect.h))
                            .bg(theme.accent),
                    );
                }
            }
        }

        let strip = snapshot.as_ref().filter(|s| s.has_errors()).map(|s| {
            let rows = self.diagnostics(s, cx);
            self.error_strip(&rows, s.revision, &theme, cx)
        });
        let scrollbar = self.scrollbar(&layout, viewport, &theme, cx);
        self.images.finish_frame(window, cx);

        root.children(pages)
            .children(marks)
            .children(overlay)
            .children(strip)
            .children(scrollbar)
    }
}

/// A bitmap drawn at a place of its sheet, stretched to `w × h` logical pixels.
fn picture(image: Arc<gpui::RenderImage>, x: f32, y: f32, w: f32, h: f32) -> impl IntoElement {
    img(image)
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(w))
        .h(px(h))
        .object_fit(ObjectFit::Fill)
}

impl PageView {
    /// The view's root: the desk, the keys, the wheel, the clicks, and the probe that
    /// learns the viewport's bounds.
    fn root(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let theme = Theme::get(cx);
        let cell = self.viewport.clone();
        let this = cx.entity().downgrade();
        let probe = canvas(
            move |bounds, window, _| {
                if cell.get() != Some(bounds) {
                    cell.set(Some(bounds));
                    window.on_next_frame(move |_, cx| {
                        let _ = this.update(cx, |_, cx| cx.notify());
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        div()
            .id("page-desk")
            .key_context(PAGE_CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(theme.desk)
            .on_action(cx.listener(Self::zoom_in))
            .on_action(cx.listener(Self::zoom_out))
            .on_action(cx.listener(Self::actual_size))
            .on_action(cx.listener(Self::fit_width))
            .on_action(cx.listener(Self::fit_page))
            .on_action(cx.listener(Self::scroll_up))
            .on_action(cx.listener(Self::scroll_down))
            .on_action(cx.listener(Self::scroll_left))
            .on_action(cx.listener(Self::scroll_right))
            .on_action(cx.listener(Self::page_up))
            .on_action(cx.listener(Self::page_down))
            .on_action(cx.listener(Self::top))
            .on_action(cx.listener(Self::bottom))
            .on_action(cx.listener(Self::edit_in_source))
            .on_action(cx.listener(Self::close_overlay))
            .on_scroll_wheel(cx.listener(Self::wheel))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                let Some(drag) = this.drag else { return };
                if event.pressed_button != Some(MouseButton::Left) {
                    this.drag = None;
                    return;
                }
                let Some(document) = this.frame(cx).document else {
                    return;
                };
                let viewport = this.viewport_size(window);
                let layout = this.layout(&document, viewport);
                let (thumb, track) = thumb_size(layout.height, viewport.1);
                let range = (layout.height - viewport.1).max(1.);
                let moved = f32::from(event.position.y) - drag.start_mouse;
                this.scroll_y = drag.start_scroll + moved * range / (track - thumb).max(1.);
                this.clamp_scroll(&layout, viewport);
                cx.notify();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.drag = None),
            )
            .child(probe)
    }

    /// Scrolls so that the caret (or its block) shows, once either is known.
    fn try_reveal(&mut self, key: &CaretKey, layout: &Layout, viewport: (f32, f32)) {
        let caret = self.carets(key).and_then(|c| c.first().copied());
        let target = match caret {
            Some(c) => layout.on_desk(c.page, c.x, c.y - c.size, c.x, c.y + 0.3 * c.size),
            None => {
                let block = self.caret_block(key).and_then(|(map, i)| {
                    let b = &map.blocks[i];
                    b.regions.iter().find(|r| r.role == Role::Flow).cloned()
                });
                match block {
                    Some(r) => layout.on_desk(r.page, r.rect.x0, r.rect.y0, r.rect.x1, r.rect.y1),
                    None => {
                        // Wait for both answers; then there is nothing to show.
                        let caret_in = self.caret.as_ref().is_some_and(|c| c.key == *key);
                        let blocks_in = self
                            .blocks
                            .as_ref()
                            .is_some_and(|b| b.document == key.document && b.path == key.path);
                        if caret_in && blocks_in {
                            self.reveal = false;
                        }
                        return;
                    }
                }
            }
        };
        if let Some(rect) = target {
            let y = layout::reveal(self.scroll_y, viewport.1, rect.y, rect.bottom(), 48.);
            self.scroll_y = layout::clamp_scroll(y, layout.height, viewport.1);
            let x = layout::reveal(
                self.scroll_x,
                viewport.0,
                rect.x,
                rect.x + rect.w.max(1.),
                48.,
            );
            self.scroll_x = layout::clamp_scroll(x, layout.width, viewport.0);
        }
        self.reveal = false;
    }

    /// The caret block's source, read-only, under the block (above it if there is no room).
    #[allow(clippy::too_many_arguments)]
    fn source_overlay(
        &self,
        block: &tyde_flow::Block,
        path: &Path,
        revision: u64,
        rect: Rect,
        (sx, sy): (f32, f32),
        viewport: (f32, f32),
        theme: &Theme,
        cx: &App,
    ) -> Option<gpui::AnyElement> {
        let file = self.file.as_ref()?.read(cx);
        if file.path() != path {
            return None;
        }
        let edits = self.edits_since(path, revision, cx)?;
        let range = block.range();
        let start = layout::forward(range.start, &edits);
        let end = layout::forward(range.end, &edits).max(start);
        let buffer = file.buffer();
        let range = buffer.clamp(start.min(buffer.len()))..buffer.clamp(end.min(buffer.len()));
        let text = buffer.slice(range.clone()).into_owned();
        // At most OVERLAY_LINES lines.
        let (shown, more) = match text.match_indices('\n').nth(OVERLAY_LINES - 1) {
            Some((at, _)) => (&text[..at], text[at..].matches('\n').count()),
            None => (text.as_str(), 0),
        };
        let mut spans = Vec::new();
        tyde_highlight::highlight_range(
            file.source().root(),
            range.start..range.start + shown.len(),
            &mut spans,
        );
        let colours = tyde_highlight::Theme::default_light();
        let highlights: Vec<_> = spans
            .iter()
            .filter_map(|s| {
                let style = colours.style(s.scope)?;
                let [r, g, b] = style.color;
                Some((
                    s.range.start - range.start..s.range.end - range.start,
                    HighlightStyle {
                        color: Some(Hsla::from(rgb(u32::from_be_bytes([0, r, g, b])))),
                        font_weight: style.bold.then_some(FontWeight::BOLD),
                        font_style: style.italic.then_some(FontStyle::Italic),
                        underline: style.underline.then_some(UnderlineStyle {
                            thickness: px(1.),
                            color: None,
                            wavy: false,
                        }),
                        ..Default::default()
                    },
                ))
            })
            .collect();
        let name: SharedString = match &block.source.callee {
            Some(callee) => callee.clone().into(),
            None => kind_name(block.kind()).into(),
        };

        let width = (rect.w + 2. * m::PAGE_OVERLAY_OUTSET)
            .max(m::PAGE_OVERLAY_MIN_WIDTH)
            .min(viewport.0 - 8.);
        let left = (rect.x - sx + rect.w / 2. - width / 2.)
            .min(viewport.0 - width - 4.)
            .max(4.);
        let lines = shown.matches('\n').count() + 1 + usize::from(more > 0);
        // An estimate for placing it: header plus lines (wrapping makes it taller).
        let height = 24. + 20. + lines as f32 * m::UI_MONO * 1.6;
        let below = rect.bottom() - sy + m::PAGE_RING_OFFSET + m::PAGE_RING_WIDTH + 8.;
        let top = if below + height > viewport.1 && rect.y - sy - height - 12. > 0. {
            rect.y - sy - height - 12.
        } else {
            below
        };
        Some(
            div()
                .id("page-source-overlay")
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(width))
                .flex()
                .flex_col()
                .rounded(px(8.))
                .overflow_hidden()
                .bg(theme.paper)
                .border_1()
                .border_color(theme.accent)
                .shadow(vec![gpui::BoxShadow {
                    color: theme.page_shadow_near,
                    offset: point(px(0.), px(8.)),
                    blur_radius: px(24.),
                    spread_radius: px(0.),
                }])
                .font_family(theme.ui_font.clone())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .items_center()
                        .gap(px(12.))
                        .px(px(12.))
                        .py(px(5.))
                        .bg(theme.accent)
                        .text_color(theme.on_accent)
                        .text_size(px(m::UI_MONO_SMALL))
                        .child(
                            div()
                                .flex()
                                .child(div().font_weight(FontWeight::BOLD).child(name))
                                .child(" · source of this block"),
                        )
                        .child("Esc closes"),
                )
                .child(
                    div()
                        .px(px(14.))
                        .py(px(10.))
                        .bg(theme.accent_wash)
                        .font_family(theme.mono_font.clone())
                        .text_size(px(m::UI_MONO))
                        .line_height(relative(1.6))
                        .text_color(theme.text)
                        .child(StyledText::new(shown.to_string()).with_highlights(highlights))
                        .children((more > 0).then(|| {
                            div()
                                .text_color(theme.text_muted)
                                .child(format!("… {more} more lines (Enter edits in Source)"))
                        })),
                )
                .into_any_element(),
        )
    }

    /// The scroll bar: a thin thumb at the right edge, draggable.
    fn scrollbar(
        &self,
        layout: &Layout,
        viewport: (f32, f32),
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        if layout.height <= viewport.1 + 0.5 {
            return None;
        }
        let (thumb, track) = thumb_size(layout.height, viewport.1);
        let range = layout.height - viewport.1;
        let y = 2. + (self.scroll_y / range) * (track - thumb);
        let colour = if self.drag.is_some() {
            theme.text_faint
        } else {
            theme.sketch_strong
        };
        Some(
            div()
                .id("page-scroll-thumb")
                .absolute()
                .right(px(2.))
                .top(px(y))
                .w(px(m::PAGE_SCROLLBAR))
                .h(px(thumb))
                .rounded(px(m::PAGE_SCROLLBAR / 2.))
                .bg(colour)
                .opacity(0.8)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, _, cx| {
                        this.drag = Some(ThumbDrag {
                            start_mouse: f32::from(event.position.y),
                            start_scroll: this.scroll_y,
                        });
                        cx.stop_propagation();
                        cx.notify();
                    }),
                ),
        )
    }

    /// The errors of a failed compilation over the last good pages.
    fn error_strip(
        &self,
        rows: &Arc<Vec<DiagRow>>,
        revision: u64,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let errors: Vec<(usize, &DiagRow)> =
            rows.iter().enumerate().filter(|(_, r)| r.error).collect();
        let more = errors.len().saturating_sub(STRIP_ERRORS);
        div()
            .absolute()
            .top(px(8.))
            .left(px(12.))
            .right(px(12.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .px(px(12.))
            .py(px(6.))
            .rounded(px(m::BUTTON_RADIUS))
            .bg(theme.paper)
            .border_1()
            .border_color(theme.danger)
            .text_size(px(m::STATUS_FONT_SIZE))
            .text_color(theme.text)
            .shadow(vec![gpui::BoxShadow {
                color: theme.page_shadow_near,
                offset: point(px(0.), px(2.)),
                blur_radius: px(8.),
                spread_radius: px(0.),
            }])
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .text_color(theme.danger)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!(
                        "{} — showing the last pages that compiled",
                        crate::session::plural(errors.len(), "error")
                    )),
            )
            .children(errors.iter().take(STRIP_ERRORS).map(|(i, row)| {
                self.diag_line(*i, row, revision, theme, cx).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(row.message.clone()),
                )
            }))
            .children((more > 0).then(|| {
                div()
                    .text_color(theme.text_muted)
                    .child(format!("and {more} more"))
            }))
    }

    /// A clickable row naming a diagnostic's place.
    fn diag_line(
        &self,
        i: usize,
        row: &DiagRow,
        revision: u64,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let target = row.target.clone();
        div()
            .id(("page-diagnostic", i))
            .flex()
            .gap(px(8.))
            .items_baseline()
            .rounded(px(4.))
            .px(px(4.))
            .when(target.is_some(), |d| {
                d.cursor_pointer().hover(|s| s.bg(theme.hover))
            })
            .children(row.place.clone().map(|place| {
                div()
                    .flex_none()
                    .font_family(theme.mono_font.clone())
                    .text_size(px(m::UI_MONO_SMALL))
                    .text_color(theme.text_muted)
                    .child(place)
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some((path, offset)) = target.clone() {
                    this.go_to(path, offset, revision, true, window, cx);
                }
            }))
    }

    /// The first compilation failed: what is wrong, on the desk.
    fn diagnostics_list(
        &self,
        rows: &Arc<Vec<DiagRow>>,
        revision: u64,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let errors = rows.iter().filter(|r| r.error).count();
        div()
            .id("page-diagnostics")
            .size_full()
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .px(px(m::DESK_PAD_X))
                    .py(px(m::DESK_PAD_Y))
                    .child(
                        sheet(m::PAGE_DIAGNOSTICS_WIDTH, theme)
                            .font_family(theme.ui_font.clone())
                            .text_color(theme.text)
                            .p(px(24.))
                            .gap(px(14.))
                            .child(
                                div()
                                    .text_size(px(m::INSPECTOR_TITLE_SIZE))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.danger)
                                    .child(format!(
                                        "The document does not compile: {}",
                                        crate::session::plural(errors, "error")
                                    )),
                            )
                            .children(rows.iter().enumerate().map(|(i, row)| {
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .pt(px(10.))
                                    .border_t_1()
                                    .border_color(theme.border_subtle)
                                    .child(
                                        self.diag_line(i, row, revision, theme, cx).child(
                                            div()
                                                .flex_none()
                                                .text_size(px(m::UI_MONO_SMALL))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(if row.error {
                                                    theme.danger
                                                } else {
                                                    theme.warning
                                                })
                                                .child(if row.error { "error" } else { "warning" }),
                                        ),
                                    )
                                    .child(div().px(px(4.)).child(row.message.clone()))
                                    .children(row.hints.iter().map(|hint| {
                                        div()
                                            .px(px(4.))
                                            .text_color(theme.text_muted)
                                            .child(format!("hint: {hint}"))
                                    }))
                            })),
                    ),
            )
    }
}

/// The scroll bar's thumb length and its track's for content `content` tall in a viewport
/// `viewport` tall.
fn thumb_size(content: f32, viewport: f32) -> (f32, f32) {
    let track = (viewport - 4.).max(1.);
    let thumb = (track * viewport / content.max(1.)).clamp(24_f32.min(track), track);
    (thumb, track)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_and_column_of_an_offset() {
        let text = "ab\ncdé\nf";
        assert_eq!(line_column(text, 0), (1, 1));
        assert_eq!(line_column(text, 3), (2, 1));
        assert_eq!(line_column(text, 7), (2, 4));
        assert_eq!(line_column(text, 99), (3, 2));
        // Inside a character: taken back to its start.
        assert_eq!(line_column(text, 6), (2, 3));
    }

    #[test]
    fn the_thumb_is_proportional_but_never_tiny() {
        assert_eq!(thumb_size(2000., 504.), (126., 500.));
        assert_eq!(thumb_size(1e7, 504.).0, 24.);
    }
}
