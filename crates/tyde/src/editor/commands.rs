//! The editor's actions, the keys bound to them, and what each does.
//!
//! Keys follow JetBrains and VS Code on Linux:
//!
//! | Keys | Action |
//! |---|---|
//! | arrows, Ctrl+Left/Right, Home/End, Ctrl+Home/End, PageUp/PageDown | move (Shift: select) |
//! | Backspace, Delete, Ctrl+Backspace, Ctrl+Delete | delete a character, a word |
//! | Enter, Tab, Shift+Tab | new line (indented), indent, outdent |
//! | Ctrl+Z, Ctrl+Shift+Z, Ctrl+Y | undo, redo |
//! | Ctrl+A, Ctrl+L | select all, select the line (again: the next) |
//! | Ctrl+C, Ctrl+X, Ctrl+V (Ctrl+Insert, Shift+Delete, Shift+Insert) | copy, cut, paste; without a selection the whole line |
//! | Ctrl+D, Alt+Up/Down (Alt+Shift+Up/Down), Ctrl+Shift+K | duplicate, move lines, delete the line |
//! | Ctrl+/ | toggle a `//` comment |
//! | Ctrl+F, F3 / Enter, Shift+F3 / Shift+Enter, Escape | find, next, previous, close |
//!
//! Middle click pastes the primary selection (Linux), which every mouse selection fills.

use super::element::EditorElement;
use super::{pairs, Edge, Editor, EditorEvent, Height};
use crate::theme::{metrics as m, Theme};
use gpui::{
    actions, anchored, deferred, div, prelude::*, px, App, ClipboardEntry, ClipboardItem, Context,
    Div, KeyBinding, Window,
};
use tyde_engine::Level;
use tyde_text::{Clip, Motion};

/// The key context of every editor.
pub const KEY_CONTEXT: &str = "Editor";

actions!(
    editor,
    [
        MoveLeft,
        MoveRight,
        MoveUp,
        MoveDown,
        MoveWordLeft,
        MoveWordRight,
        MoveHome,
        MoveEnd,
        MoveDocStart,
        MoveDocEnd,
        MovePageUp,
        MovePageDown,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectWordLeft,
        SelectWordRight,
        SelectHome,
        SelectEnd,
        SelectDocStart,
        SelectDocEnd,
        SelectPageUp,
        SelectPageDown,
        SelectAll,
        SelectLine,
        Backspace,
        Delete,
        DeleteWordLeft,
        DeleteWordRight,
        DeleteLine,
        Newline,
        ShiftNewline,
        Tab,
        Outdent,
        Undo,
        Redo,
        Copy,
        Cut,
        Paste,
        Duplicate,
        MoveLinesUp,
        MoveLinesDown,
        ToggleComment,
        Find,
        FindNext,
        FindPrevious,
        Cancel,
    ]
);

pub fn bind_keys(cx: &mut App) {
    let e = Some(KEY_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("left", MoveLeft, e),
        KeyBinding::new("right", MoveRight, e),
        KeyBinding::new("up", MoveUp, e),
        KeyBinding::new("down", MoveDown, e),
        KeyBinding::new("ctrl-left", MoveWordLeft, e),
        KeyBinding::new("ctrl-right", MoveWordRight, e),
        KeyBinding::new("home", MoveHome, e),
        KeyBinding::new("end", MoveEnd, e),
        KeyBinding::new("ctrl-home", MoveDocStart, e),
        KeyBinding::new("ctrl-end", MoveDocEnd, e),
        KeyBinding::new("pageup", MovePageUp, e),
        KeyBinding::new("pagedown", MovePageDown, e),
        KeyBinding::new("shift-left", SelectLeft, e),
        KeyBinding::new("shift-right", SelectRight, e),
        KeyBinding::new("shift-up", SelectUp, e),
        KeyBinding::new("shift-down", SelectDown, e),
        KeyBinding::new("ctrl-shift-left", SelectWordLeft, e),
        KeyBinding::new("ctrl-shift-right", SelectWordRight, e),
        KeyBinding::new("shift-home", SelectHome, e),
        KeyBinding::new("shift-end", SelectEnd, e),
        KeyBinding::new("ctrl-shift-home", SelectDocStart, e),
        KeyBinding::new("ctrl-shift-end", SelectDocEnd, e),
        KeyBinding::new("shift-pageup", SelectPageUp, e),
        KeyBinding::new("shift-pagedown", SelectPageDown, e),
        KeyBinding::new("ctrl-a", SelectAll, e),
        KeyBinding::new("ctrl-l", SelectLine, e),
        KeyBinding::new("backspace", Backspace, e),
        KeyBinding::new("shift-backspace", Backspace, e),
        KeyBinding::new("delete", Delete, e),
        KeyBinding::new("ctrl-backspace", DeleteWordLeft, e),
        KeyBinding::new("ctrl-delete", DeleteWordRight, e),
        KeyBinding::new("ctrl-shift-k", DeleteLine, e),
        KeyBinding::new("enter", Newline, e),
        KeyBinding::new("shift-enter", ShiftNewline, e),
        KeyBinding::new("tab", Tab, e),
        KeyBinding::new("shift-tab", Outdent, e),
        KeyBinding::new("ctrl-z", Undo, e),
        KeyBinding::new("ctrl-shift-z", Redo, e),
        KeyBinding::new("ctrl-y", Redo, e),
        KeyBinding::new("ctrl-c", Copy, e),
        KeyBinding::new("ctrl-insert", Copy, e),
        KeyBinding::new("ctrl-x", Cut, e),
        KeyBinding::new("shift-delete", Cut, e),
        KeyBinding::new("ctrl-v", Paste, e),
        KeyBinding::new("shift-insert", Paste, e),
        KeyBinding::new("ctrl-d", Duplicate, e),
        KeyBinding::new("alt-up", MoveLinesUp, e),
        KeyBinding::new("alt-down", MoveLinesDown, e),
        KeyBinding::new("alt-shift-up", MoveLinesUp, e),
        KeyBinding::new("alt-shift-down", MoveLinesDown, e),
        KeyBinding::new("ctrl-/", ToggleComment, e),
        KeyBinding::new("ctrl-f", Find, e),
        KeyBinding::new("f3", FindNext, e),
        KeyBinding::new("shift-f3", FindPrevious, e),
        KeyBinding::new("escape", Cancel, e),
    ]);
}

/// A method per motion action.
macro_rules! motions {
    ($($name:ident: $action:ident => $motion:expr, $extend:expr;)*) => {
        impl Editor {
            $(fn $name(&mut self, _: &$action, _: &mut Window, cx: &mut Context<Self>) {
                self.motion($motion, $extend, cx);
            })*
        }
    };
}

motions! {
    move_left: MoveLeft => Motion::Left, false;
    move_right: MoveRight => Motion::Right, false;
    move_word_left: MoveWordLeft => Motion::WordLeft, false;
    move_word_right: MoveWordRight => Motion::WordRight, false;
    move_home: MoveHome => Motion::Home, false;
    move_end: MoveEnd => Motion::End, false;
    move_doc_start: MoveDocStart => Motion::DocStart, false;
    move_doc_end: MoveDocEnd => Motion::DocEnd, false;
    select_left: SelectLeft => Motion::Left, true;
    select_right: SelectRight => Motion::Right, true;
    select_word_left: SelectWordLeft => Motion::WordLeft, true;
    select_word_right: SelectWordRight => Motion::WordRight, true;
    select_home: SelectHome => Motion::Home, true;
    select_end: SelectEnd => Motion::End, true;
    select_doc_start: SelectDocStart => Motion::DocStart, true;
    select_doc_end: SelectDocEnd => Motion::DocEnd, true;
}

/// A method per vertical motion: rows to move, and whether to extend.
macro_rules! verticals {
    ($($name:ident: $action:ident => $rows:expr, $extend:expr;)*) => {
        impl Editor {
            $(fn $name(&mut self, _: &$action, window: &mut Window, cx: &mut Context<Self>) {
                if self.options.height == Height::SingleLine {
                    cx.propagate();
                    return;
                }
                let page = self.shown.as_ref().map_or(10, |s| s.page_rows) as isize;
                let rows: isize = $rows(page);
                self.vertical(rows, $extend, window, cx);
            })*
        }
    };
}

verticals! {
    move_up: MoveUp => |_| -1, false;
    move_down: MoveDown => |_| 1, false;
    move_page_up: MovePageUp => |p: isize| -p, false;
    move_page_down: MovePageDown => |p| p, false;
    select_up: SelectUp => |_| -1, true;
    select_down: SelectDown => |_| 1, true;
    select_page_up: SelectPageUp => |p: isize| -p, true;
    select_page_down: SelectPageDown => |p| p, true;
}

/// A method per command of the cursor that only multi-line editors take.
macro_rules! line_commands {
    ($($name:ident: $action:ident => $command:ident;)*) => {
        impl Editor {
            $(fn $name(&mut self, _: &$action, _: &mut Window, cx: &mut Context<Self>) {
                if self.options.height == Height::SingleLine {
                    cx.propagate();
                    return;
                }
                self.run(cx, |c, b| c.$command(b));
            })*
        }
    };
}

line_commands! {
    select_line: SelectLine => select_line;
    delete_line: DeleteLine => delete_line;
    tab: Tab => indent;
    outdent: Outdent => outdent;
    duplicate: Duplicate => duplicate;
    move_lines_up: MoveLinesUp => move_lines_up;
    move_lines_down: MoveLinesDown => move_lines_down;
    toggle_comment: ToggleComment => toggle_comment;
}

impl Editor {
    /// Text as this editor takes it: one line in a field.
    pub(super) fn field_text(&self, text: &str) -> String {
        if self.options.height == Height::SingleLine {
            text.replace("\r\n", " ").replace(['\n', '\r'], " ")
        } else {
            text.to_string()
        }
    }

    /// Typed text: one character may open or close a pair, or wrap the selection.
    pub(super) fn type_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if text.is_empty() {
            return;
        }
        let mut chars = text.chars();
        if let (Some(ch), None) = (chars.next(), chars.next()) {
            if let Some(plan) = self.pair_plan(ch, cx) {
                self.run(cx, |c, b| {
                    if let Some((range, text)) = &plan.edit {
                        c.replace(b, range.clone(), text);
                    }
                    c.set_selection(b, plan.selection);
                });
                return;
            }
        }
        self.run(cx, |c, b| c.insert(b, text));
    }

    fn pair_plan(&self, ch: char, cx: &App) -> Option<pairs::Plan> {
        let source = self.source(cx)?;
        let buffer = self.buffer(cx);
        let mut cursor = self.cursor.clone();
        cursor.sync(buffer);
        let sel = cursor.selection();
        let context = tyde_highlight::context_at(source.root(), sel.start());
        pairs::typed(buffer, sel, ch, context)
    }

    /// The window's edges, for a motion that would leave it.
    fn exit_edge(&self, motion: Motion, extend: bool, cx: &App) -> Option<Edge> {
        if extend {
            return None;
        }
        let buffer = self.buffer(cx);
        let mut cursor = self.cursor.clone();
        cursor.sync(buffer);
        cursor.window()?;
        let bounds = cursor.bounds(buffer);
        let sel = cursor.selection();
        match motion {
            Motion::Left | Motion::WordLeft if sel.is_empty() && sel.head == bounds.start => {
                Some(Edge::Left)
            }
            Motion::Right | Motion::WordRight if sel.is_empty() && sel.head == bounds.end => {
                Some(Edge::Right)
            }
            _ => None,
        }
    }

    fn motion(&mut self, motion: Motion, extend: bool, cx: &mut Context<Self>) {
        if let Some(edge) = self.exit_edge(motion, extend, cx) {
            cx.emit(EditorEvent::Exit { edge, x: px(0.) });
            return;
        }
        self.run(cx, |c, b| {
            b.break_undo_group();
            c.motion(b, motion, extend)
        });
    }

    /// Up and Down by visual rows, keeping the caret's x.
    fn vertical(&mut self, rows: isize, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_wrap(cx);
        let head = {
            let mut cursor = self.cursor.clone();
            cursor.sync(self.buffer(cx));
            cursor.head()
        };
        let (row, x) = self.row_x(head, window, cx);
        let goal = self.goal_x.unwrap_or(x);
        let target = row as isize + rows;
        let count = self.wrap.row_count() as isize;
        let windowed = self.cursor.window().is_some();
        if target < 0 || target >= count {
            let up = target < 0;
            if windowed && !extend {
                let edge = if up { Edge::Up } else { Edge::Down };
                cx.emit(EditorEvent::Exit { edge, x: goal });
                return;
            }
            let motion = if up { Motion::DocStart } else { Motion::DocEnd };
            self.run(cx, |c, b| c.motion(b, motion, extend));
            self.goal_x = Some(goal);
            return;
        }
        let offset = self.offset_in_row(target as usize, goal, window, cx);
        self.run(cx, |c, b| {
            b.break_undo_group();
            if extend {
                c.extend_to(b, offset)
            } else {
                c.set_caret(b, offset)
            }
        });
        self.goal_x = Some(goal);
    }

    fn select_all_action(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.select_all(cx);
    }

    /// Backspace at the window's start or Delete at its end, with text beyond: the parent is
    /// asked to widen the window first (see [`EditorEvent::Join`]).
    fn at_join(&self, edge: Edge, cx: &App) -> bool {
        let buffer = self.buffer(cx);
        let mut cursor = self.cursor.clone();
        cursor.sync(buffer);
        if cursor.window().is_none() || !cursor.selection().is_empty() {
            return false;
        }
        let bounds = cursor.bounds(buffer);
        let head = cursor.head();
        match edge {
            Edge::Left => head == bounds.start && bounds.start > 0,
            Edge::Right => head == bounds.end && bounds.end < buffer.len(),
            Edge::Up | Edge::Down => false,
        }
    }

    /// The deletion a [`EditorEvent::Join`] asked for, once the window was widened.
    pub fn join(&mut self, edge: Edge, word: bool, cx: &mut Context<Self>) {
        match (edge, word) {
            (Edge::Left, false) => self.run(cx, |c, b| c.backspace(b)),
            (Edge::Left, true) => self.run(cx, |c, b| c.delete_word_left(b)),
            (Edge::Right, false) => self.run(cx, |c, b| c.delete(b)),
            (Edge::Right, true) => self.run(cx, |c, b| c.delete_word_right(b)),
            (Edge::Up | Edge::Down, _) => false,
        };
    }

    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        if self.at_join(Edge::Left, cx) {
            cx.emit(EditorEvent::Join {
                edge: Edge::Left,
                word: false,
            });
            return;
        }
        let pair = self.source(cx).and_then(|source| {
            let buffer = self.buffer(cx);
            let mut cursor = self.cursor.clone();
            cursor.sync(buffer);
            let sel = cursor.selection();
            let context = tyde_highlight::context_at(source.root(), sel.head);
            pairs::empty_pair(buffer, sel, context)
        });
        match pair {
            Some(range) => self.run(cx, |c, b| c.replace(b, range, "")),
            None => self.run(cx, |c, b| c.backspace(b)),
        };
    }

    fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        if self.at_join(Edge::Right, cx) {
            cx.emit(EditorEvent::Join {
                edge: Edge::Right,
                word: false,
            });
            return;
        }
        self.run(cx, |c, b| c.delete(b));
    }

    fn delete_word_left(&mut self, _: &DeleteWordLeft, _: &mut Window, cx: &mut Context<Self>) {
        if self.at_join(Edge::Left, cx) {
            cx.emit(EditorEvent::Join {
                edge: Edge::Left,
                word: true,
            });
            return;
        }
        self.run(cx, |c, b| c.delete_word_left(b));
    }

    fn delete_word_right(&mut self, _: &DeleteWordRight, _: &mut Window, cx: &mut Context<Self>) {
        if self.at_join(Edge::Right, cx) {
            cx.emit(EditorEvent::Join {
                edge: Edge::Right,
                word: true,
            });
            return;
        }
        self.run(cx, |c, b| c.delete_word_right(b));
    }

    fn newline(&mut self, _: &Newline, _: &mut Window, cx: &mut Context<Self>) {
        if self.options.height == Height::SingleLine {
            cx.emit(EditorEvent::Submit { shift: false });
            return;
        }
        self.run(cx, |c, b| c.newline(b));
    }

    fn shift_newline(&mut self, _: &ShiftNewline, _: &mut Window, cx: &mut Context<Self>) {
        if self.options.height == Height::SingleLine {
            cx.emit(EditorEvent::Submit { shift: true });
            return;
        }
        self.run(cx, |c, b| c.newline(b));
    }

    fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        self.run(cx, |c, b| c.undo(b));
    }

    fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        self.run(cx, |c, b| c.redo(b));
    }

    fn write_clip(&self, clip: Clip, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string_with_json_metadata(
            clip.text,
            clip.whole_line,
        ));
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        let clip = self.run(cx, |c, b| c.copy(b));
        self.write_clip(clip, cx);
    }

    fn cut(&mut self, _: &Cut, _: &mut Window, cx: &mut Context<Self>) {
        let clip = self.run(cx, |c, b| c.cut(b));
        self.write_clip(clip, cx);
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else {
            return;
        };
        let Some(text) = item.text() else {
            return;
        };
        let whole_line = item
            .entries()
            .iter()
            .find_map(|entry| match entry {
                ClipboardEntry::String(s) => s.metadata_json::<bool>(),
                _ => None,
            })
            .unwrap_or(false);
        let clip = if self.options.height == Height::SingleLine {
            Clip {
                text: self.field_text(&text),
                whole_line: false,
            }
        } else {
            Clip { text, whole_line }
        };
        self.run(cx, |c, b| c.paste(b, &clip));
    }

    fn find(&mut self, _: &Find, window: &mut Window, cx: &mut Context<Self>) {
        if self.options.height == Height::SingleLine {
            cx.propagate();
            return;
        }
        self.open_find(window, cx);
    }

    fn find_next(&mut self, _: &FindNext, _: &mut Window, cx: &mut Context<Self>) {
        if self.find.is_none() {
            cx.propagate();
            return;
        }
        self.find_step(true, cx);
    }

    fn find_previous(&mut self, _: &FindPrevious, _: &mut Window, cx: &mut Context<Self>) {
        if self.find.is_none() {
            cx.propagate();
            return;
        }
        self.find_step(false, cx);
    }

    fn cancel(&mut self, _: &Cancel, window: &mut Window, cx: &mut Context<Self>) {
        if self.options.height == Height::SingleLine {
            cx.emit(EditorEvent::Cancel);
        } else if self.find.is_some() {
            self.close_find(window, cx);
        } else {
            cx.propagate();
        }
    }

    fn with_actions(div: Div, cx: &mut Context<Self>) -> Div {
        div.on_action(cx.listener(Self::move_left))
            .on_action(cx.listener(Self::move_right))
            .on_action(cx.listener(Self::move_up))
            .on_action(cx.listener(Self::move_down))
            .on_action(cx.listener(Self::move_word_left))
            .on_action(cx.listener(Self::move_word_right))
            .on_action(cx.listener(Self::move_home))
            .on_action(cx.listener(Self::move_end))
            .on_action(cx.listener(Self::move_doc_start))
            .on_action(cx.listener(Self::move_doc_end))
            .on_action(cx.listener(Self::move_page_up))
            .on_action(cx.listener(Self::move_page_down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::select_doc_start))
            .on_action(cx.listener(Self::select_doc_end))
            .on_action(cx.listener(Self::select_page_up))
            .on_action(cx.listener(Self::select_page_down))
            .on_action(cx.listener(Self::select_all_action))
            .on_action(cx.listener(Self::select_line))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::delete_word_left))
            .on_action(cx.listener(Self::delete_word_right))
            .on_action(cx.listener(Self::delete_line))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::shift_newline))
            .on_action(cx.listener(Self::tab))
            .on_action(cx.listener(Self::outdent))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::duplicate))
            .on_action(cx.listener(Self::move_lines_up))
            .on_action(cx.listener(Self::move_lines_down))
            .on_action(cx.listener(Self::toggle_comment))
            .on_action(cx.listener(Self::find))
            .on_action(cx.listener(Self::find_next))
            .on_action(cx.listener(Self::find_previous))
            .on_action(cx.listener(Self::cancel))
    }
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.watch_focus(window, cx);
        let theme = Theme::get(cx);
        let find_bar = self.render_find_bar(&theme, cx);
        let hover = self.hover.clone().map(|(position, level, message)| {
            let color = if level == Level::Error {
                theme.danger
            } else {
                theme.warning
            };
            deferred(
                anchored().position(position).child(
                    div()
                        .max_w(px(m::EDITOR_HOVER_MAX_WIDTH))
                        .px(px(10.))
                        .py(px(6.))
                        .bg(theme.paper)
                        .border_1()
                        .border_color(theme.border)
                        .rounded(px(m::BUTTON_RADIUS))
                        .shadow(vec![gpui::BoxShadow {
                            color: theme.page_shadow_far,
                            offset: gpui::point(px(0.), px(4.)),
                            blur_radius: px(12.),
                            spread_radius: px(0.),
                        }])
                        .font_family(theme.ui_font.clone())
                        .text_size(px(m::STATUS_FONT_SIZE))
                        .text_color(theme.text)
                        .child(
                            div()
                                .flex()
                                .gap(px(6.))
                                .child(div().flex_none().w(px(3.)).bg(color).rounded(px(1.)))
                                .child(message),
                        ),
                ),
            )
            .with_priority(1)
        });
        let root = Self::with_actions(
            div()
                .key_context(KEY_CONTEXT)
                .track_focus(&self.focus)
                .relative(),
            cx,
        );
        match self.options.height {
            Height::Fill => root.size_full().flex().flex_col(),
            Height::Auto | Height::SingleLine => root.w_full(),
        }
        .child(EditorElement {
            editor: cx.entity(),
        })
        .children(find_bar)
        .children(hover)
    }
}
