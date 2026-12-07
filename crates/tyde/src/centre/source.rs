//! Source mode: the open file in the code editor (`crate::editor`), in the frame of the
//! mockup: the file's tab, the breadcrumb line (the headings above the caret), then the
//! editor with its gutter filling the rest.
//!
//! The editor's caret is the file's shared selection: it is taken from it when the file or
//! the mode changes (and scrolled to), and written back on every move, so Flow and Page
//! find the caret where Source left it.

use super::{nothing_open, CentreView};
use crate::editor::{Editor, EditorOptions};
use crate::model::{OpenFile, Workspace, WorkspaceEvent};
use crate::session::Mode;
use crate::theme::{metrics as m, Theme};
use gpui::{
    div, prelude::*, px, App, Context, Entity, FocusHandle, Focusable, FontWeight, SharedString,
    Subscription, Window,
};
use typst_syntax::{ast, Source, SyntaxKind};

pub struct SourceView {
    workspace: Entity<Workspace>,
    file: Option<Entity<OpenFile>>,
    editor: Option<Entity<Editor>>,
    /// Focused while no file is open.
    focus: FocusHandle,
    /// The breadcrumb and what it was worked out for: (revision, caret line).
    trail: Option<((u64, usize), SharedString)>,
    _workspace_events: Subscription,
    _file_events: Option<Subscription>,
}

/// How much of a heading the breadcrumb keeps.
const CRUMB_CHARS: usize = 40;

impl CentreView for SourceView {
    fn new(workspace: Entity<Workspace>, cx: &mut Context<Self>) -> Self {
        let events = cx.subscribe(&workspace, |view, workspace, event, cx| {
            if *event == WorkspaceEvent::ModeChanged && workspace.read(cx).mode() == Mode::Source {
                // Back in Source: the caret where the other view left it.
                if let Some(editor) = &view.editor {
                    editor.update(cx, |e, cx| e.adopt_shared_selection(cx));
                }
            }
        });
        SourceView {
            workspace,
            file: None,
            editor: None,
            focus: cx.focus_handle(),
            trail: None,
            _workspace_events: events,
            _file_events: None,
        }
    }

    fn set_file(&mut self, file: Option<Entity<OpenFile>>, cx: &mut Context<Self>) {
        if file == self.file {
            return;
        }
        self.trail = None;
        self._file_events = file
            .as_ref()
            .map(|file| cx.observe(file, |_, _, cx| cx.notify()));
        match (&file, &self.editor) {
            (Some(file), Some(editor)) => {
                editor.update(cx, |e, cx| e.set_file(file.clone(), cx));
            }
            (Some(file), None) => {
                let (file, workspace) = (file.clone(), self.workspace.clone());
                let editor =
                    cx.new(|cx| Editor::for_file(file, workspace, EditorOptions::source(), cx));
                self.editor = Some(editor);
            }
            (None, _) => {}
        }
        self.file = file;
        cx.notify();
    }
}

impl Focusable for SourceView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match (&self.file, &self.editor) {
            (Some(_), Some(editor)) => editor.read(cx).focus_handle(cx),
            _ => self.focus.clone(),
        }
    }
}

impl SourceView {
    /// The headings above the caret, as the breadcrumb shows them.
    fn trail(&mut self, file: &Entity<OpenFile>, cx: &App) -> SharedString {
        let file = file.read(cx);
        let head = file.selection().head;
        let key = (file.revision(), file.buffer().line_of(head));
        if let Some((at, trail)) = &self.trail {
            if *at == key {
                return trail.clone();
            }
        }
        let headings = heading_trail(file.source(), head);
        let trail: SharedString = if headings.is_empty() {
            file.file_name().into()
        } else {
            headings.join(" › ").into()
        };
        self.trail = Some((key, trail.clone()));
        trail
    }
}

/// The headings of the document's top level that enclose `offset`, outermost first, each
/// cut to [`CRUMB_CHARS`].
fn heading_trail(source: &Source, offset: usize) -> Vec<String> {
    let mut path: Vec<(usize, String)> = Vec::new();
    let mut at = 0;
    for node in source.root().children() {
        if at > offset {
            break;
        }
        if node.kind() == SyntaxKind::Heading {
            if let Some(heading) = node.cast::<ast::Heading>() {
                let depth = heading.depth().get();
                let text = &source.text()[at..at + node.len()];
                let label = text.trim_start_matches('=').trim();
                let label = if label.chars().count() > CRUMB_CHARS {
                    let cut: String = label.chars().take(CRUMB_CHARS - 1).collect();
                    format!("{}…", cut.trim_end())
                } else {
                    label.to_string()
                };
                while path.last().is_some_and(|(d, _)| *d >= depth) {
                    path.pop();
                }
                path.push((depth, label));
            }
        }
        at += node.len();
    }
    path.into_iter().map(|(_, label)| label).collect()
}

impl Render for SourceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(cx);
        // The view was focused before its editor existed (a file opened at start-up): the
        // editor takes the keyboard over.
        if let Some(editor) = &self.editor {
            if self.file.is_some() && self.focus.is_focused(window) {
                let handle = editor.read(cx).focus_handle(cx);
                handle.focus(window, cx);
            }
        }
        let (Some(file), Some(editor)) = (self.file.clone(), self.editor.clone()) else {
            return nothing_open(&theme)
                .track_focus(&self.focus)
                .bg(theme.paper)
                .into_any_element();
        };
        let name = file.read(cx).file_name();
        let trail = self.trail(&file, cx);

        // The open file's tab. One file is open at a time, so one tab.
        let tabs = div()
            .flex()
            .flex_none()
            .gap(px(2.))
            .px(px(m::SOURCE_TAB_STRIP_PAD_X))
            .pt(px(m::SOURCE_TAB_STRIP_PAD_TOP))
            .bg(theme.chrome)
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    // Over the strip's own rule, so the tab joins the paper below it.
                    .mb(px(-1.))
                    .px(px(m::SOURCE_TAB_PAD_X))
                    .py(px(m::SOURCE_TAB_PAD_Y))
                    .bg(theme.paper)
                    .border_t_1()
                    .border_l_1()
                    .border_r_1()
                    .border_color(theme.border)
                    .rounded_t(px(m::BUTTON_RADIUS))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(SharedString::from(name)),
            );

        let crumb = div()
            .flex_none()
            .px(px(m::SOURCE_PAD_X))
            .py(px(m::SOURCE_CRUMB_PAD_Y))
            .border_b_1()
            .border_color(theme.border_subtle)
            .text_size(px(m::STATUS_FONT_SIZE))
            .text_color(theme.text_muted)
            .truncate()
            .child(trail);

        div()
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.paper)
            .child(tabs)
            .child(crumb)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .text_color(theme.text)
                    .child(editor),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_trail_is_the_headings_above() {
        let text = "= Method\nintro\n== Apparatus\nEach sample\n== Procedure\nsteps\n= Results\nr";
        let source = Source::detached(text);
        let at = |needle: &str| text.find(needle).unwrap();
        assert_eq!(heading_trail(&source, at("Each")), ["Method", "Apparatus"]);
        assert_eq!(heading_trail(&source, at("steps")), ["Method", "Procedure"]);
        assert_eq!(heading_trail(&source, text.len() - 1), ["Results"]);
        assert!(heading_trail(&Source::detached("no headings"), 3).is_empty());
    }
}
