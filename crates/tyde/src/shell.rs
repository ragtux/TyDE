//! The window's root view: the toolbar, the two side panels around the centre, the
//! status bar, and the state they share (the mode, the open file, the panels).
//!
//! The parts are drawn by this type's `render_*` methods in `shell/*.rs`; the centre is
//! a view of its own per mode (`crate::centre`).

mod inspector;
mod left_panel;
mod status_bar;
mod toolbar;

use crate::actions::{self, SHELL_CONTEXT};
use crate::centre::Centre;
use crate::session::{self, Document, Entry, FileTree, LeftTab, Mode, Opened};
use crate::theme::{metrics as m, Theme};
use gpui::{
    div, prelude::*, px, relative, Context, DragMoveEvent, FocusHandle, Focusable, Pixels, Point,
    SharedString, UniformListScrollHandle, Window,
};
use std::path::{Path, PathBuf};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// A side panel: whether it shows, and how wide.
struct Panel {
    open: bool,
    width: f32,
}

/// The value carried while a panel's edge is dragged.
struct PanelDrag {
    side: Side,
}

pub struct Shell {
    focus: FocusHandle,
    root: PathBuf,
    project_name: SharedString,
    mode: Mode,
    left_tab: LeftTab,
    left: Panel,
    right: Panel,
    files: FileTree,
    files_scroll: UniformListScrollHandle,
    /// `components/*.typ`, read when the folder opens.
    components: Vec<Entry>,
    document: Option<Rc<Document>>,
    centre: Centre,
    /// The last thing the shell had to say (a file that would not open, a button with
    /// nothing behind it yet), shown in the status bar.
    notice: Option<SharedString>,
}

impl Focusable for Shell {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Shell {
    pub fn new(
        opened: Opened,
        tab: Option<LeftTab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let mut shell = Shell {
            focus,
            project_name: session::name_of(&opened.root).into(),
            mode: opened.mode,
            // The Document tab is sample content; outside Flow the real list is the start.
            left_tab: tab.unwrap_or(if opened.mode == Mode::Flow {
                LeftTab::Document
            } else {
                LeftTab::Files
            }),
            left: Panel {
                open: true,
                width: m::LEFT_PANEL_WIDTH,
            },
            right: Panel {
                open: true,
                width: m::RIGHT_PANEL_WIDTH,
            },
            files: FileTree::new(opened.root.clone()),
            files_scroll: UniformListScrollHandle::default(),
            components: session::components(&opened.root),
            document: None,
            centre: Centre::new(cx),
            notice: None,
            root: opened.root,
        };
        match opened.file {
            Some(file) => shell.open_file(&file, None, window, cx),
            None => shell.update_title(window),
        }
        shell
    }

    /// Opens `path` in the centre, in `mode` if one is given.
    fn open_file(
        &mut self,
        path: &Path,
        mode: Option<Mode>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match Document::load(path) {
            Ok(document) => {
                let document = Rc::new(document);
                self.centre.set_document(Some(document.clone()), cx);
                self.document = Some(document);
                self.files.reveal(path);
                self.notice = None;
                if let Some(mode) = mode {
                    self.mode = mode;
                }
            }
            Err(e) => {
                self.notice = Some(format!("Cannot open {}: {e}", session::name_of(path)).into());
            }
        }
        self.update_title(window);
        cx.notify();
    }

    fn update_title(&self, window: &mut Window) {
        let title = match &self.document {
            Some(doc) => format!("{} · {} · TyDE", doc.file_name(), self.project_name),
            None => format!("{} · TyDE", self.project_name),
        };
        window.set_window_title(&title);
    }

    /// The open file's path as the breadcrumb and the trees name it: within the folder.
    fn relative_path(&self, path: &Path) -> String {
        path.strip_prefix(&self.root)
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned()
    }

    fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.mode = mode;
        self.notice = None;
        cx.notify();
    }

    fn set_left_tab(&mut self, tab: LeftTab, cx: &mut Context<Self>) {
        self.left_tab = tab;
        self.left.open = true;
        if tab == LeftTab::Files {
            self.files.refresh();
            self.components = session::components(&self.root);
        }
        cx.notify();
    }

    fn toggle_panel(&mut self, side: Side, cx: &mut Context<Self>) {
        let panel = match side {
            Side::Left => &mut self.left,
            Side::Right => &mut self.right,
        };
        panel.open = !panel.open;
        cx.notify();
    }

    /// A button or key whose feature is not built: say so instead of doing nothing.
    fn not_yet(&mut self, what: &str, cx: &mut Context<Self>) {
        self.notice = Some(format!("{what} is not built yet").into());
        cx.notify();
    }

    /// The widest a panel may be: its own limit, and what leaves the centre its minimum.
    fn max_panel_width(&self, side: Side, window: &Window) -> f32 {
        let other = match side {
            Side::Left => &self.right,
            Side::Right => &self.left,
        };
        let other = if other.open { other.width } else { 0. };
        let room = f32::from(window.viewport_size().width) - other - m::CENTRE_MIN_WIDTH;
        m::PANEL_MAX_WIDTH.min(room).max(m::PANEL_MIN_WIDTH)
    }

    /// A panel's width as drawn: the stored one, cut to what the window allows now.
    fn panel_width(&self, side: Side, window: &Window) -> f32 {
        let panel = match side {
            Side::Left => &self.left,
            Side::Right => &self.right,
        };
        panel.width.min(self.max_panel_width(side, window))
    }

    fn panel_dragged(
        &mut self,
        side: Side,
        pointer: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let x = f32::from(pointer.x);
        let width = match side {
            Side::Left => x,
            Side::Right => f32::from(window.viewport_size().width) - x,
        };
        let width = width.clamp(m::PANEL_MIN_WIDTH, self.max_panel_width(side, window));
        match side {
            Side::Left => self.left.width = width,
            Side::Right => self.right.width = width,
        }
        cx.notify();
    }

    // ---- actions ---------------------------------------------------------------

    fn show_source(&mut self, _: &actions::ShowSource, _: &mut Window, cx: &mut Context<Self>) {
        self.set_mode(Mode::Source, cx);
    }

    fn show_flow(&mut self, _: &actions::ShowFlow, _: &mut Window, cx: &mut Context<Self>) {
        self.set_mode(Mode::Flow, cx);
    }

    fn show_page(&mut self, _: &actions::ShowPage, _: &mut Window, cx: &mut Context<Self>) {
        self.set_mode(Mode::Page, cx);
    }

    fn next_mode(&mut self, _: &actions::NextMode, _: &mut Window, cx: &mut Context<Self>) {
        self.set_mode(self.mode.next(), cx);
    }

    fn toggle_left_panel(
        &mut self,
        _: &actions::ToggleLeftPanel,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_panel(Side::Left, cx);
    }

    fn toggle_inspector(
        &mut self,
        _: &actions::ToggleInspector,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_panel(Side::Right, cx);
    }

    fn show_document_tab(
        &mut self,
        _: &actions::ShowDocumentTab,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_left_tab(LeftTab::Document, cx);
    }

    fn show_components_tab(
        &mut self,
        _: &actions::ShowComponentsTab,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_left_tab(LeftTab::Components, cx);
    }

    fn show_files_tab(
        &mut self,
        _: &actions::ShowFilesTab,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_left_tab(LeftTab::Files, cx);
    }

    fn go_to_anything(
        &mut self,
        _: &actions::GoToAnything,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.not_yet("Go to anything", cx);
    }

    fn export_pdf(&mut self, _: &actions::ExportPdf, _: &mut Window, cx: &mut Context<Self>) {
        self.not_yet("Export PDF", cx);
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(cx);
        let left = self
            .left
            .open
            .then(|| self.render_left_panel(&theme, window, cx));
        let right = self
            .right
            .open
            .then(|| self.render_inspector(&theme, window, cx));

        div()
            .id("shell")
            .key_context(SHELL_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::show_source))
            .on_action(cx.listener(Self::show_flow))
            .on_action(cx.listener(Self::show_page))
            .on_action(cx.listener(Self::next_mode))
            .on_action(cx.listener(Self::toggle_left_panel))
            .on_action(cx.listener(Self::toggle_inspector))
            .on_action(cx.listener(Self::show_document_tab))
            .on_action(cx.listener(Self::show_components_tab))
            .on_action(cx.listener(Self::show_files_tab))
            .on_action(cx.listener(Self::go_to_anything))
            .on_action(cx.listener(Self::export_pdf))
            // A panel's edge reports every motion of its drag here, wherever the pointer is.
            .on_drag_move(
                cx.listener(|this, e: &DragMoveEvent<PanelDrag>, window, cx| {
                    let side = e.drag(cx).side;
                    this.panel_dragged(side, e.event.position, window, cx);
                }),
            )
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.desk)
            .text_color(theme.text)
            .font_family(theme.ui_font.clone())
            .text_size(px(m::UI_FONT_SIZE))
            .line_height(relative(m::UI_LINE_HEIGHT))
            .child(self.render_toolbar(&theme, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .children(left)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(self.centre.view(self.mode)),
                    )
                    .children(right),
            )
            .child(self.render_status_bar(&theme, cx))
    }
}
