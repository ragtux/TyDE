//! The centre of the window: one view per mode, and the seam the real views plug into.
//!
//! The shell knows a centre view only through [`CentreView`]: it makes one on the
//! window's [`Workspace`], tells it which [`OpenFile`] to show, focuses it when its mode
//! comes up, and draws it. A view implements the trait and is named in [`Centre`]; the
//! shell does not change.
//!
//! - [`source::SourceView`]: the code editor (`tyde-highlight` colours it).
//! - [`flow::FlowView`]: the WYSIWYG view over the Flow snapshot's blocks.
//! - [`page::PageView`]: the paged output of the Page snapshot.
//!
//! # What a view may read
//!
//! From the [`OpenFile`] (`file.read(cx)`, which derefs to `crate::model::FileText`):
//! `path()`, `file_name()`, `buffer()` (a `tyde_text::Buffer`: lines, offsets, `text()`),
//! `source()` (a `typst_syntax::Source` always at the buffer's revision, for
//! `tyde_highlight`, `tyde_flow::cut`, `tyde_highlight::context_at`), `revision()`,
//! `selection()` (the shared place, a `tyde_text::Selection` of byte offsets),
//! `caret_line_column()`, `words()`, `is_dirty()`.
//!
//! From the [`Workspace`] (`workspace.read(cx)`): `mode()`, `project()` and `index()`
//! (`None` outside a TyDE project: Flow and the Inspector are for files inside one),
//! `snapshot(View::Page | View::Flow)` (diagnostics, duration and the last good
//! `tyde_engine::Document`, whose `flow()`, `source_at`, `carets` and `pages()` answer
//! against the text it was compiled from), `buffer_revision(path, document.revision())`
//! (replay `buffer.edits_since(it)` to move a document's offsets onto the live text),
//! `engine()` (for bitmaps), `target()` (root, main file, focus), `compile_status()`.
//!
//! # How a view edits
//!
//! Only through the [`OpenFile`], so that the source, the engine and every other view
//! follow: `file.update(cx, |f, cx| f.edit_with(&mut self.cursor, cx, |cursor, buffer|
//! cursor.insert(buffer, "x")))` runs a `tyde_text::Cursor` command and makes the
//! cursor's selection the shared one (motions go through it too, so the place is
//! shared); `f.edit(cx, |buffer| ...)` edits without a caret; `f.set_selection(sel, cx)`
//! moves the place (a click in Page). A view keeps its own `Cursor` (Flow's may be
//! confined to the open block) and, when it takes focus, starts it from `selection()`.
//! Saving is `Workspace::save` (the `Save` action), never `Buffer::save` directly.
//!
//! # What to subscribe to
//!
//! `cx.subscribe(&file, ...)` for [`FileEvent`](crate::model::FileEvent): `Edited { revision }`, `Moved`, `Saved`
//! (or `cx.observe(&file, ...)` to repaint on any of them). `cx.subscribe(&workspace,
//! ...)` for [`WorkspaceEvent`](crate::model::WorkspaceEvent): `Compiled(view)` when a new snapshot is in, `Woke` when
//! a bitmap asked for may be ready, `ModeChanged`, `IndexChanged`, `Opened`. Keep the
//! file subscription in the view and replace it in [`CentreView::set_file`].
//!
//! # Bitmaps
//!
//! Ask the engine every time the view paints, for what is visible:
//! `engine.page_image(&document, page, scale)` (a cached `Raster`, a stand-in, or `None`)
//! or `engine.band_image(&document, page, y0, y1, scale)`. A miss queues a render; when it
//! is done the workspace emits `Woke`, and the view calls `cx.notify()` and asks again.
//! Turn a `Bitmap` into something gpui draws with `crate::model::Images` (one per view;
//! `images.get(&bitmap)` while rendering, `images.finish_frame(window, cx)` at the end).
//! `scale` is pixels per point: zoom × `window.scale_factor()`.

pub mod flow;
pub mod page;
pub mod source;

use crate::model::{OpenFile, Workspace};
use crate::session::Mode;
use crate::theme::{metrics as m, Theme};
use gpui::{
    div, point, prelude::*, px, AnyView, App, BoxShadow, Context, Div, Entity, FocusHandle,
    Focusable, Render, SharedString, Window,
};

/// What the shell asks of a centre view.
pub trait CentreView: Render + Focusable + Sized + 'static {
    /// The view of `workspace`, showing nothing until [`CentreView::set_file`].
    fn new(workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self;

    /// The file to show from now on; `None` when the folder has nothing open.
    fn set_file(&mut self, file: Option<Entity<OpenFile>>, cx: &mut Context<Self>);

    /// The zoom as the status bar shows it (`100%`, `Fit width`); `None` for no zoom item.
    /// The shell observes the centre views, so a view's `cx.notify()` after a zoom change
    /// updates the status bar too.
    fn zoom_label(&self) -> Option<SharedString> {
        None
    }

    /// Where in the document the view is, as the status bar shows it (`Page 7 of 42`);
    /// `None` for no such item.
    fn position_label(&self) -> Option<SharedString> {
        None
    }
}

/// The three views, alive together so each keeps its scroll position across a switch.
pub struct Centre {
    source: Entity<source::SourceView>,
    flow: Entity<flow::FlowView>,
    page: Entity<page::PageView>,
}

impl Centre {
    pub fn new(workspace: &Entity<Workspace>, cx: &mut App) -> Centre {
        Centre {
            source: cx.new(|cx| source::SourceView::new(workspace.clone(), cx)),
            flow: cx.new(|cx| flow::FlowView::new(workspace.clone(), cx)),
            page: cx.new(|cx| page::PageView::new(workspace.clone(), cx)),
        }
    }

    pub fn set_file(&self, file: Option<Entity<OpenFile>>, cx: &mut App) {
        self.source.update(cx, |v, cx| v.set_file(file.clone(), cx));
        self.flow.update(cx, |v, cx| v.set_file(file.clone(), cx));
        self.page.update(cx, |v, cx| v.set_file(file, cx));
    }

    pub fn view(&self, mode: Mode) -> AnyView {
        match mode {
            Mode::Source => self.source.clone().into(),
            Mode::Flow => self.flow.clone().into(),
            Mode::Page => self.page.clone().into(),
        }
    }

    /// The zoom item of the status bar, from the view of `mode`.
    pub fn zoom_label(&self, mode: Mode, cx: &App) -> Option<SharedString> {
        match mode {
            Mode::Source => self.source.read(cx).zoom_label(),
            Mode::Flow => self.flow.read(cx).zoom_label(),
            Mode::Page => self.page.read(cx).zoom_label(),
        }
    }

    /// The position item of the status bar (`Page 7 of 42`), from the view of `mode`.
    pub fn position_label(&self, mode: Mode, cx: &App) -> Option<SharedString> {
        match mode {
            Mode::Source => self.source.read(cx).position_label(),
            Mode::Flow => self.flow.read(cx).position_label(),
            Mode::Page => self.page.read(cx).position_label(),
        }
    }

    /// Repaints `shell` whenever a centre view changes (its zoom, say).
    pub fn observe<T: 'static>(&self, cx: &mut Context<T>) -> Vec<gpui::Subscription> {
        vec![
            cx.observe(&self.source, |_, _, cx| cx.notify()),
            cx.observe(&self.flow, |_, _, cx| cx.notify()),
            cx.observe(&self.page, |_, _, cx| cx.notify()),
        ]
    }

    /// Gives the keyboard to the view of `mode`.
    pub fn focus(&self, mode: Mode, window: &mut Window, cx: &mut App) {
        let handle: FocusHandle = match mode {
            Mode::Source => self.source.read(cx).focus_handle(cx),
            Mode::Flow => self.flow.read(cx).focus_handle(cx),
            Mode::Page => self.page.read(cx).focus_handle(cx),
        };
        handle.focus(window, cx);
    }
}

/// The white page lying on the desk, up to `max_width` wide.
fn sheet(max_width: f32, theme: &Theme) -> Div {
    div()
        .w_full()
        .max_w(px(max_width))
        // As tall as what is on it: the desk scrolls, the page never squeezes.
        .flex_none()
        .flex()
        .flex_col()
        .bg(theme.paper)
        .text_color(theme.ink)
        .font_family(theme.serif_font.clone())
        .shadow(vec![
            BoxShadow {
                color: theme.page_shadow_near,
                offset: point(px(0.), px(m::PAGE_SHADOW_NEAR_Y)),
                blur_radius: px(m::PAGE_SHADOW_NEAR_BLUR),
                spread_radius: px(0.),
            },
            BoxShadow {
                color: theme.page_shadow_far,
                offset: point(px(0.), px(m::PAGE_SHADOW_FAR_Y)),
                blur_radius: px(m::PAGE_SHADOW_FAR_BLUR),
                spread_radius: px(0.),
            },
        ])
}

/// What a centre view shows when the folder has no file open.
fn nothing_open(theme: &Theme) -> Div {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .text_color(theme.text_muted)
        .child("No file open. Pick a .typ file in the Files tab.")
}
