//! The window's root view: the toolbar, the two side panels around the centre, the
//! status bar, and the state of the frame (the panels, the left tab, the last notice).
//!
//! What the window works on (the folder, the project, the open file, the mode, the
//! engine) is the `crate::model::Workspace` entity, which the shell observes: any change
//! there repaints the frame. The parts are drawn by this type's `render_*` methods in
//! `shell/*.rs`; the centre is a view of its own per mode (`crate::centre`).

mod fields;
mod goto;
mod guard;
mod inspector;
mod left_panel;
mod panels;
mod status_bar;
mod toolbar;

use crate::actions::{self, SHELL_CONTEXT};
use crate::centre::Centre;
use crate::model::{OpenFile, Workspace, WorkspaceEvent};
use crate::session::{self, FileTree, LeftTab, Mode, Opened};
use crate::theme::{metrics as m, Theme};
use gpui::{
    div, prelude::*, px, relative, Context, DragMoveEvent, Entity, FocusHandle, Focusable, Pixels,
    Point, SharedString, Subscription, UniformListScrollHandle, Window,
};
use std::path::{Path, PathBuf};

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
    left_tab: LeftTab,
    left: Panel,
    right: Panel,
    files: FileTree,
    files_scroll: UniformListScrollHandle,
    /// What the Document tab, the Inspector and the breadcrumb show, kept in step with the
    /// workspace by `sync_panels`.
    panels: panels::Panels,
    /// The Inspector's text fields, kept from frame to frame.
    fields: fields::Fields,
    /// The Inspector's Theme list is open (it is folded to a line by default).
    theme_expanded: bool,
    /// The open file's word count for the status bar.
    words: status_bar::Words,
    /// Quitting or closing waits on the unsaved-changes guard.
    leaving: Option<guard::Leaving>,
    /// "Go to anything", while it is open.
    goto: Option<goto::GoTo>,
    workspace: Entity<Workspace>,
    centre: Centre,
    /// The last thing the shell had to say (a file that would not open, a button with
    /// nothing behind it yet, a save), shown in the status bar.
    notice: Option<SharedString>,
    /// The window title last set, so it is set again only when it changes.
    title: String,
    _subscriptions: Vec<Subscription>,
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
        let workspace = cx.new(|cx| Workspace::new(opened.root.clone(), opened.mode, cx));
        let centre = Centre::new(&workspace, cx);
        let mut subscriptions = vec![
            cx.observe(&workspace, |_, _, cx| cx.notify()),
            cx.subscribe_in(&workspace, window, Self::workspace_event),
        ];
        subscriptions.extend(centre.observe(cx));
        // Back at the front: files may have changed on disk meanwhile.
        subscriptions.push(cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.check_disk(cx);
            }
        }));
        // The focused element went away (an open Flow block closed by a click in the outline,
        // an Inspector field hidden with its panel): the keyboard comes back to the centre,
        // so that the shell's keys (Ctrl+S, Ctrl+Q through the guard) keep working.
        subscriptions.push(cx.on_focus_lost(window, |this: &mut Shell, window, cx| {
            let mode = this.mode(cx);
            this.centre.focus(mode, window, cx);
        }));
        window.on_next_frame(|_, _| crate::probe::mark(|| "first frame drawn".into()));
        // Closing the window with unsaved edits asks first.
        let shell = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            shell
                .update(cx, |this, cx| this.should_close(cx))
                .unwrap_or(true)
        });
        let project_name = match workspace.read(cx).project() {
            Some(project) => project.manifest.project.name.clone(),
            None => session::name_of(&opened.root),
        };
        let mut shell = Shell {
            focus,
            project_name: project_name.into(),
            // A project, or a folder opened in Flow, starts on its document; a plain file on
            // its folder.
            left_tab: tab.unwrap_or(
                if opened.mode == Mode::Flow || workspace.read(cx).project().is_some() {
                    LeftTab::Document
                } else {
                    LeftTab::Files
                },
            ),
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
            panels: panels::Panels::default(),
            fields: fields::Fields::default(),
            theme_expanded: false,
            leaving: None,
            goto: None,
            words: status_bar::Words::default(),
            centre,
            workspace,
            notice: None,
            title: String::new(),
            _subscriptions: subscriptions,
            root: opened.root,
        };
        if let Some(file) = opened.file {
            shell.open_file(&file, None, cx);
        }
        shell.centre.focus(opened.mode, window, cx);
        shell
    }

    /// The mode the centre shows.
    fn mode(&self, cx: &gpui::App) -> Mode {
        self.workspace.read(cx).mode()
    }

    /// The file in the centre.
    fn open(&self, cx: &gpui::App) -> Option<Entity<OpenFile>> {
        self.workspace.read(cx).open_file().cloned()
    }

    /// Opens `path` in the centre, in `mode` if one is given.
    fn open_file(&mut self, path: &Path, mode: Option<Mode>, cx: &mut Context<Self>) {
        match self.workspace.update(cx, |ws, cx| ws.open(path, cx)) {
            Ok(_) => {
                self.notice = None;
                if let Some(mode) = mode {
                    self.workspace.update(cx, |ws, cx| ws.set_mode(mode, cx));
                }
            }
            Err(e) => {
                self.notice = Some(format!("Cannot open {}: {e}", session::name_of(path)).into());
            }
        }
        cx.notify();
    }

    fn workspace_event(
        &mut self,
        workspace: &Entity<Workspace>,
        event: &WorkspaceEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            WorkspaceEvent::Opened => {
                let file = workspace.read(cx).open_file().cloned();
                if let Some(file) = &file {
                    let path = file.read(cx).path().to_path_buf();
                    self.files.reveal(&path);
                }
                self.centre.set_file(file, cx);
            }
            WorkspaceEvent::ModeChanged => {
                let mode = workspace.read(cx).mode();
                self.centre.focus(mode, window, cx);
            }
            WorkspaceEvent::IndexChanged => {
                // The project may be new ("Set up as project") or renamed in its manifest.
                if let Some(project) = workspace.read(cx).project() {
                    self.project_name = project.manifest.project.name.clone().into();
                }
                self.panels.refresh();
            }
            WorkspaceEvent::Notice(text) => self.notice = Some(text.clone()),
            WorkspaceEvent::Compiled(_) | WorkspaceEvent::Woke => return,
        }
        cx.notify();
    }

    /// `main.typ · Handbook · TyDE`, with a dot before the name while anything opened in
    /// the window is unsaved (the open file, or a theme edited from the Inspector).
    fn update_title(&mut self, window: &mut Window, cx: &gpui::App) {
        let any_dirty = self.workspace.read(cx).any_dirty(cx);
        let title = match self.open(cx) {
            Some(file) => {
                let file = file.read(cx);
                let dirty = if any_dirty { "● " } else { "" };
                format!("{dirty}{} · {} · TyDE", file.file_name(), self.project_name)
            }
            None => format!("{} · TyDE", self.project_name),
        };
        if title != self.title {
            window.set_window_title(&title);
            self.title = title;
        }
    }

    /// The open file's path as the breadcrumb and the trees name it: within the folder.
    fn relative_path(&self, path: &Path) -> String {
        path.strip_prefix(&self.root)
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned()
    }

    fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.notice = None;
        self.workspace.update(cx, |ws, cx| ws.set_mode(mode, cx));
        cx.notify();
    }

    fn set_left_tab(&mut self, tab: LeftTab, cx: &mut Context<Self>) {
        self.left_tab = tab;
        self.left.open = true;
        match tab {
            LeftTab::Files => self.files.refresh(),
            // Included files may have changed on disk.
            LeftTab::Document => self.panels.refresh(),
            LeftTab::Components => {}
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
        self.set_mode(self.mode(cx).next(), cx);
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_goto(window, cx);
    }

    fn save(&mut self, _: &actions::Save, _: &mut Window, cx: &mut Context<Self>) {
        // What is typed into an Inspector field is part of what the user wants saved.
        self.commit_fields(cx);
        self.workspace.update(cx, |ws, cx| ws.save(cx));
    }

    fn undo_in_file(&mut self, _: &actions::UndoInFile, _: &mut Window, cx: &mut Context<Self>) {
        self.history_step(false, cx);
    }

    fn redo_in_file(&mut self, _: &actions::RedoInFile, _: &mut Window, cx: &mut Context<Self>) {
        self.history_step(true, cx);
    }

    /// Undoes (or redoes) a step of the open file from wherever the keyboard is: the shared
    /// selection goes where the step was, so Flow and Page show it there.
    fn history_step(&mut self, redo: bool, cx: &mut Context<Self>) {
        let Some(file) = self.open(cx) else {
            return;
        };
        file.update(cx, |f, cx| {
            let mut cursor = tyde_text::Cursor::new(f.buffer());
            cursor.set_selection(f.buffer(), f.selection());
            f.edit_with(
                &mut cursor,
                cx,
                |c, b| if redo { c.redo(b) } else { c.undo(b) },
            );
        });
    }

    fn export_pdf(&mut self, _: &actions::ExportPdf, _: &mut Window, cx: &mut Context<Self>) {
        self.workspace.update(cx, |ws, cx| ws.export_pdf(cx));
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let started = std::time::Instant::now();
        self.update_title(window, cx);
        self.sync_panels(cx);
        let theme = Theme::get(cx);
        let left = self
            .left
            .open
            .then(|| self.render_left_panel(&theme, window, cx));
        let right = self
            .right
            .open
            .then(|| self.render_inspector(&theme, window, cx));
        let status = self.render_status_bar(&theme, cx);
        let goto = self.render_goto(&theme, cx);
        let took = started.elapsed();
        if took > std::time::Duration::from_millis(8) {
            crate::probe::mark(|| format!("slow shell render: {took:?}"));
        }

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
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(Self::export_pdf))
            .on_action(cx.listener(Self::undo_in_file))
            .on_action(cx.listener(Self::redo_in_file))
            .on_action(cx.listener(Self::quit))
            .on_action(cx.listener(Self::check_disk_action))
            .capture_key_down(cx.listener(|this, e, window, cx| this.guard_key(e, window, cx)))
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
            // Code in the chrome (chips, the Inspector) shows every mark as typed, as Source
            // does: no `=>` drawn as one arrow.
            .font_features(gpui::FontFeatures::disable_ligatures())
            .text_size(px(m::UI_FONT_SIZE))
            .line_height(relative(m::UI_LINE_HEIGHT))
            .child(self.render_toolbar(&theme, cx))
            .children(self.render_close_guard(&theme, cx))
            .children(self.render_project_offer(&theme, cx))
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
                            .child(self.centre.view(self.mode(cx))),
                    )
                    .children(right),
            )
            .child(status)
            .children(goto)
    }
}
