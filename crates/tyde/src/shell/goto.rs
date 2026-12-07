//! "Go to anything" (Ctrl+P, or the toolbar's field): a one-line field over the centre with the
//! best matches under it. Up and Down choose, Enter opens, Escape or a click elsewhere closes.
//! What is matched and how is `crate::goto`; this is the drawing and the keys.

use super::Shell;
use crate::editor::{Editor, EditorEvent, EditorOptions};
use crate::goto::{self, Candidate, Kind};
use crate::session::Mode;
use crate::theme::{metrics as m, Theme};
use gpui::{
    div, prelude::*, px, Context, Entity, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent,
    SharedString, Subscription, Window,
};

/// Rows shown at once.
const SHOWN: usize = 12;
/// Files looked at in the folder, at most.
const FILES: usize = 4000;
/// The palette's width.
const WIDTH: f32 = 560.;

pub(super) struct GoTo {
    input: Entity<Editor>,
    candidates: Vec<Candidate>,
    /// Indices into `candidates`, best first.
    shown: Vec<usize>,
    selected: usize,
    _events: Subscription,
}

impl Shell {
    /// Opens the palette, the field focused, or closes it when it is open.
    pub(super) fn toggle_goto(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.goto.is_some() {
            self.close_goto(window, cx);
            return;
        }
        let candidates = self.goto_candidates(cx);
        let input = cx.new(|cx| {
            let options = EditorOptions {
                placeholder: Some("Files, headings, components".into()),
                ..EditorOptions::single_line()
            };
            Editor::with_text("", options, cx)
        });
        let events = cx.subscribe_in(&input, window, |this, _, event, window, cx| {
            this.goto_event(event, window, cx)
        });
        input.update(cx, |e, cx| e.focus(window, cx));
        let shown = goto::rank("", &candidates, SHOWN);
        self.goto = Some(GoTo {
            input,
            candidates,
            shown,
            selected: 0,
            _events: events,
        });
        cx.notify();
    }

    fn close_goto(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.goto.take().is_some() {
            let mode = self.mode(cx);
            self.centre.focus(mode, window, cx);
            cx.notify();
        }
    }

    /// The files of the folder, the headings the Document tab has read, the components.
    fn goto_candidates(&self, cx: &Context<Self>) -> Vec<Candidate> {
        let mut out = goto::files(&self.root, FILES);
        out.extend(self.panels.heading_candidates(&self.root));
        let ws = self.workspace.read(cx);
        if let (Some(project), Some(index)) = (ws.project(), ws.index()) {
            out.extend(index.components.iter().map(|c| {
                let path = project.root.join(&c.file);
                Candidate {
                    kind: Kind::Component,
                    label: c.name.clone(),
                    detail: goto::relative(&self.root, &path),
                    path,
                    offset: c.range.start,
                }
            }));
        }
        out
    }

    fn goto_event(&mut self, event: &EditorEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            EditorEvent::Changed => {
                if let Some(g) = &mut self.goto {
                    let query = g.input.read(cx).text(cx);
                    g.shown = goto::rank(&query, &g.candidates, SHOWN);
                    g.selected = 0;
                    cx.notify();
                }
            }
            EditorEvent::Submit { .. } => {
                let selected = self.goto.as_ref().map(|g| g.selected);
                if let Some(selected) = selected {
                    self.goto_choose(selected, window, cx);
                }
            }
            EditorEvent::Cancel | EditorEvent::Blurred => self.close_goto(window, cx),
            _ => {}
        }
    }

    fn goto_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(g) = &mut self.goto else {
            return;
        };
        let count = g.shown.len();
        if count == 0 {
            return;
        }
        match event.keystroke.key.as_str() {
            "down" => g.selected = (g.selected + 1) % count,
            "up" => g.selected = (g.selected + count - 1) % count,
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// Opens the `row`th match: a file at its top, a heading or a component at its place.
    fn goto_choose(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(candidate) = self
            .goto
            .as_ref()
            .and_then(|g| g.shown.get(row).map(|&i| g.candidates[i].clone()))
        else {
            return;
        };
        self.close_goto(window, cx);
        match candidate.kind {
            Kind::File => self.open_file(&candidate.path, None, cx),
            Kind::Heading(_) => {
                let at = candidate.offset;
                self.go_to(&candidate.path, at..at, cx);
            }
            Kind::Component => {
                // A component's file is not typeset by itself: its source.
                self.open_file(&candidate.path, Some(Mode::Source), cx);
                if let Ok(path) = candidate.path.canonicalize() {
                    let at = candidate.offset;
                    self.go_to(&path, at..at, cx);
                }
            }
        }
        let mode = self.mode(cx);
        self.centre.focus(mode, window, cx);
    }

    /// The palette, while it is open: over the centre, under the toolbar.
    pub(super) fn render_goto(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let g = self.goto.as_ref()?;
        let rows = g.shown.iter().enumerate().map(|(row, &i)| {
            let c = &g.candidates[i];
            let selected = row == g.selected;
            div()
                .id(("goto-row", row))
                .flex()
                .items_baseline()
                .gap(px(m::TREE_KIND_GAP))
                .px(px(10.))
                .py(px(5.))
                .rounded(px(m::TREE_ROW_RADIUS))
                .when(selected, |d| d.bg(theme.accent_selection))
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        // The click must not take the keyboard from the field first.
                        window.prevent_default();
                        this.goto_choose(row, window, cx);
                    }),
                )
                .child(
                    div()
                        .flex_none()
                        .w(px(m::TREE_KIND_WIDTH))
                        .font_family(theme.mono_font.clone())
                        .text_size(px(m::UI_MONO_SMALL))
                        .text_color(if selected {
                            theme.accent
                        } else {
                            theme.text_muted
                        })
                        .child(c.kind.tag()),
                )
                .child(
                    div()
                        .flex_none()
                        .max_w(px(WIDTH * 0.6))
                        .truncate()
                        .when(selected, |d| d.font_weight(FontWeight::MEDIUM))
                        .child(SharedString::from(c.label.clone())),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(m::STATUS_FONT_SIZE))
                        .text_color(theme.text_muted)
                        .child(SharedString::from(c.detail.clone())),
                )
        });
        let empty = g.shown.is_empty().then(|| {
            div()
                .px(px(10.))
                .py(px(5.))
                .text_color(theme.text_muted)
                .child("Nothing matches")
        });
        Some(
            div()
                .absolute()
                .top(px(m::TOOLBAR_HEIGHT + 6.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    div()
                        .id("goto")
                        .w(px(WIDTH))
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .p(px(8.))
                        .rounded(px(m::BUTTON_RADIUS + 2.))
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.chrome)
                        .shadow(vec![gpui::BoxShadow {
                            color: theme.page_shadow_near,
                            offset: gpui::point(px(0.), px(8.)),
                            blur_radius: px(24.),
                            spread_radius: px(0.),
                        }])
                        .on_key_down(
                            cx.listener(|this, e: &KeyDownEvent, _, cx| this.goto_key(e, cx)),
                        )
                        .on_mouse_down(MouseButton::Left, |_, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                        })
                        .child(
                            div()
                                .px(px(m::FIELD_BOX_PAD_X))
                                .rounded(px(m::BUTTON_RADIUS))
                                .border_1()
                                .border_color(theme.accent)
                                .bg(theme.paper)
                                .child(g.input.clone()),
                        )
                        .child(div().flex().flex_col().children(rows).children(empty)),
                ),
        )
    }
}
