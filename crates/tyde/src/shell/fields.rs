//! The Inspector's text fields: a one-line [`Editor`] per argument or theme token whose value
//! is a string, content or other code (and the typed value of a stepper).
//!
//! A field shows the value as it is in the file, unquoted for a string and without the
//! brackets for content (`tyde_project::value::field_text`), and follows the file while it is
//! not being edited. Enter or leaving the field commits: the text is written back
//! (`field_code`: re-quoted, re-bracketed, or checked to parse as one expression) as one edit
//! of the file, so one undo step. Escape goes back to the file's value. A commit that would not
//! parse is refused: nothing is written and the field is marked until it is fixed, reverted, or
//! the value changes underneath.
//!
//! Fields live from frame to frame in [`Fields`], keyed by what they edit; the Inspector asks
//! for one with [`Shell::text_field`] while it renders, and the ones it did not ask for are
//! dropped at the end (committing first what was typed and not yet written).

use super::Shell;
use crate::editor::{Editor, EditorEvent, EditorOptions};
use crate::model::OpenFile;
use crate::theme::{metrics as m, Theme};
use gpui::{div, prelude::*, px, AnyElement, Context, Entity, Focusable, Subscription, Window};
use std::collections::HashMap;
use tyde_project::value::{field_code, field_text, FieldError, FieldFormat};
use tyde_project::{Call, ValueKind};
use tyde_text::TrackedRange;

/// What a field edits, as the key it is kept under.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum FieldKey {
    /// The parameter of this name of the component call under the caret.
    Arg(String),
    /// The theme token of this key.
    Token(String),
}

/// Which argument of a call a field writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ArgRef {
    /// A named argument, added when the call does not have it yet and removed when it is set
    /// back to the parameter's default.
    Named(String),
    /// The argument at this index of `Call::args` (a positional or trailing one).
    At(usize),
}

/// Where a field's commit goes.
#[derive(Clone)]
pub(super) enum Target {
    /// An argument of the call at `call` (its range without the `#`) in `file`.
    Arg {
        file: Entity<OpenFile>,
        call: TrackedRange,
        arg: ArgRef,
    },
    /// A token of the theme file.
    Token(String),
}

impl Target {
    /// Whether two targets write the same argument of the same call (`self`'s range brought up
    /// to date first).
    fn same(&mut self, other: &Target, cx: &gpui::App) -> bool {
        match (self, other) {
            (
                Target::Arg { file, call, arg },
                Target::Arg {
                    file: file2,
                    call: call2,
                    arg: arg2,
                },
            ) => {
                if file != file2 || arg != arg2 {
                    return false;
                }
                // A range that cannot be followed any more is no call at all.
                call.update(file.read(cx).buffer()) && call.range().start == call2.range().start
            }
            (Target::Token(a), Target::Token(b)) => a == b,
            _ => false,
        }
    }
}

struct Field {
    editor: Entity<Editor>,
    /// The text the field was last filled with from the file: what Escape goes back to, and
    /// what tells a typed change from none.
    shown: String,
    format: FieldFormat,
    target: Target,
    /// The last commit was refused.
    error: Option<FieldError>,
    /// Asked for during the current render.
    seen: bool,
    _events: Subscription,
}

#[derive(Default)]
pub(super) struct Fields {
    map: HashMap<FieldKey, Field>,
}

impl Fields {
    /// Before the Inspector renders: no field asked for yet.
    pub fn begin(&mut self) {
        for field in self.map.values_mut() {
            field.seen = false;
        }
    }
}

impl Shell {
    /// After the Inspector rendered: drops the fields it did not ask for, writing first what was
    /// typed into them and not yet committed.
    pub(super) fn end_fields(&mut self, cx: &mut Context<Self>) {
        let gone: Vec<FieldKey> = self
            .fields
            .map
            .iter()
            .filter(|(_, f)| !f.seen)
            .map(|(k, _)| k.clone())
            .collect();
        for key in gone {
            self.commit_field(&key, cx);
            self.fields.map.remove(&key);
        }
    }

    /// Writes what was typed into every field and not yet committed (before a save, and
    /// before leaving).
    pub(super) fn commit_fields(&mut self, cx: &mut Context<Self>) {
        let keys: Vec<FieldKey> = self.fields.map.keys().cloned().collect();
        for key in keys {
            self.commit_field(&key, cx);
        }
    }

    /// A one-line field for `key`, showing `code` (a value's source, of a parameter or token
    /// of `kind`) and writing to `target`. `None` when the value does not fit one line; the
    /// caller shows it read only then.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn text_field(
        &mut self,
        key: FieldKey,
        code: &str,
        kind: &ValueKind,
        target: Target,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (format, text) = field_text(code, kind)?;
        if !self.fields.map.contains_key(&key) {
            let editor = cx.new(|cx| {
                let options = EditorOptions {
                    placeholder: Some(placeholder(format).into()),
                    ..EditorOptions::single_line()
                };
                Editor::with_text(&text, options, cx)
            });
            let events_key = key.clone();
            let events = cx.subscribe_in(&editor, window, move |this, _, event, window, cx| {
                this.field_event(&events_key, event, window, cx)
            });
            self.fields.map.insert(
                key.clone(),
                Field {
                    editor,
                    shown: text.clone(),
                    format,
                    target: target.clone(),
                    error: None,
                    seen: true,
                    _events: events,
                },
            );
        }

        // Bring an existing field up to the file.
        let (retarget, focused) = {
            let field = self.fields.map.get_mut(&key)?;
            field.seen = true;
            let focused = field.editor.focus_handle(cx).is_focused(window);
            (!field.target.same(&target, cx), focused)
        };
        if retarget {
            // Another call (the caret moved to the next callout): what was typed goes to the
            // call it was typed for.
            self.commit_field(&key, cx);
        }
        let field = self.fields.map.get_mut(&key)?;
        let underneath = field.shown != text || field.format != format;
        if retarget || underneath {
            field.target = target;
            field.format = format;
            field.shown = text.clone();
            // Typing in progress keeps its text; Escape goes back to the new value.
            if !focused || retarget {
                field.error = None;
                field.editor.update(cx, |e, cx| e.set_text(&text, cx));
            }
        }

        let field = self.fields.map.get(&key)?;
        let border = if field.error.is_some() {
            theme.danger
        } else if focused {
            theme.accent
        } else {
            theme.border
        };
        // A refused value is marked here and said in the status bar, so the form keeps its
        // layout.
        Some(
            div()
                .px(px(m::FIELD_BOX_PAD_X))
                .rounded(px(m::BUTTON_RADIUS))
                .border_1()
                .border_color(border)
                .when(field.error.is_some(), |d| d.bg(theme.danger.opacity(0.06)))
                .when(field.error.is_none(), |d| d.bg(theme.paper))
                .min_w_0()
                .child(field.editor.clone())
                .into_any_element(),
        )
    }

    fn field_event(
        &mut self,
        key: &FieldKey,
        event: &EditorEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            EditorEvent::Submit { .. } => {
                if self.commit_field(key, cx) {
                    self.centre.focus(self.mode(cx), window, cx);
                }
            }
            EditorEvent::Cancel => {
                if let Some(field) = self.fields.map.get_mut(key) {
                    field.error = None;
                    let shown = field.shown.clone();
                    field.editor.update(cx, |e, cx| e.set_text(&shown, cx));
                }
                self.centre.focus(self.mode(cx), window, cx);
            }
            EditorEvent::Blurred => {
                self.commit_field(key, cx);
            }
            EditorEvent::Changed => {
                if let Some(field) = self.fields.map.get_mut(key) {
                    if field.error.take().is_some() {
                        cx.notify();
                    }
                }
            }
            _ => return,
        }
        cx.notify();
    }

    /// Writes what was typed into the field of `key`, if anything was. False when it was
    /// refused (the field is marked then).
    fn commit_field(&mut self, key: &FieldKey, cx: &mut Context<Self>) -> bool {
        let Some(field) = self.fields.map.get_mut(key) else {
            return true;
        };
        let text = field.editor.read(cx).text(cx);
        if text == field.shown {
            field.error = None;
            return true;
        }
        let code = match field_code(field.format, &text) {
            Ok(code) => code,
            Err(e) => {
                field.error = Some(e);
                let why = match (e, field.format) {
                    (FieldError::Empty, _) => "a value is needed",
                    (FieldError::Invalid, FieldFormat::Code) => "it is not one valid expression",
                    (FieldError::Invalid, _) => "its brackets do not close",
                };
                let what = match key {
                    FieldKey::Arg(name) | FieldKey::Token(name) => name,
                };
                self.notice =
                    Some(format!("Not written: {what}: {why}. Fix it, or Esc to go back").into());
                cx.notify();
                return false;
            }
        };
        field.error = None;
        // Committed: the field now shows what the file will hold.
        field.shown = text;
        let target = field.target.clone();
        match target {
            Target::Arg {
                file,
                mut call,
                arg,
            } => self.write_arg(&file, &mut call, &arg, code, cx),
            Target::Token(key) => self.set_token(&key, code, cx),
        }
        true
    }

    /// Sets argument `arg` of the call at `call` in `file` to `code`: one edit, nothing when
    /// the text is already that.
    fn write_arg(
        &mut self,
        file: &Entity<OpenFile>,
        call: &mut TrackedRange,
        arg: &ArgRef,
        code: String,
        cx: &mut Context<Self>,
    ) {
        let index = self.workspace.read(cx).index().cloned();
        let edit = {
            let f = file.read(cx);
            let followed = call.update(f.buffer());
            let found = followed
                .then(|| Call::find(f.source().root(), call.range()))
                .flatten();
            let Some(found) = found else {
                self.notice = Some("The call this field edits is gone; nothing was written".into());
                cx.notify();
                return;
            };
            let text = f.source().text();
            match arg {
                ArgRef::Named(name) => {
                    let default = index
                        .as_ref()
                        .and_then(|i| i.component(&found.callee))
                        .and_then(|c| c.param(name))
                        .and_then(|p| p.default.clone());
                    super::inspector::named_arg_edit(&found, text, name, Some(code), default)
                }
                ArgRef::At(i) => found.set_arg_at(*i, &code),
            }
            .filter(|edit| text.get(edit.range.clone()) != Some(edit.text.as_str()))
        };
        if let Some(edit) = edit {
            file.update(cx, |f, cx| {
                f.edit(cx, |buffer| {
                    buffer.edit(edit.range, &edit.text);
                })
            });
        }
        cx.notify();
    }
}

/// What an empty field says it wants.
fn placeholder(format: FieldFormat) -> &'static str {
    match format {
        FieldFormat::Str {
            none_when_empty: true,
        }
        | FieldFormat::Content {
            none_when_empty: true,
        } => "none",
        FieldFormat::Str { .. } => "text",
        FieldFormat::Content { .. } => "markup",
        FieldFormat::Code => "value",
    }
}
