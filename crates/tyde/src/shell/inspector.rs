//! The Inspector, on the right: the block under the shared caret, and the project's theme.
//!
//! On a call to one of the project's components it is a form of the component's parameters
//! (from the index), each showing the call's argument or the parameter's default. Fields edit
//! the call where a safe textual rewrite exists: a toggle for a bool, choice chips for a
//! string with known choices, a stepper for a number or a length, swatches of the theme's
//! colour tokens for a colour. An edit rewrites that one argument's text through
//! `OpenFile::edit` (one undo step): it replaces the value, adds the named argument, or
//! removes it when it is set back to the default (`tyde_project::Call`).
//!
//! Strings, content and other code, and a stepper's value, are one-line text fields
//! (`shell/fields.rs`): a string edits without its quotes, content as its markup, code as
//! written; Enter or leaving the field writes it, Escape goes back. Positional and trailing
//! arguments are edited in place when the call has them. A value of several lines stays read
//! only ([`value_box`]).
//!
//! Below the form: the theme tokens the component reads, or the whole theme (folded, grouped
//! by kind) elsewhere, editable in the same way. A token edit goes to the theme file's buffer,
//! opened in the background when another file is in the centre, so the document restyles at
//! the next compilation; the theme then shows as unsaved here until saved. Outside a TyDE
//! project the Inspector is off and offers to set one up (`CLAUDE.md`, "Assisted, not
//! mandated, structure").

use super::fields::{ArgRef, FieldKey, Target};
use super::left_panel::resize_handle;
use super::{Shell, Side};
use crate::model::OpenFile;
use crate::session::{self, Mode};
use crate::theme::{metrics as m, Theme};
use crate::ui::{fact_row, segment, segment_track};
use gpui::{
    div, prelude::*, px, rgb, AnyElement, ClickEvent, Context, Div, Entity, FontWeight, Hsla,
    SharedString, Window,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tyde_flow::BlockKind;
use tyde_project::value::{
    color_rgb, parse_bool, parse_numeric, parse_str, quote_str, step_numeric,
};
use tyde_project::{
    bind, index_tokens, ArgMode, Binding, Call, ParamMode, Project, ProjectIndex, TextEdit, Token,
    ValueKind,
};
use tyde_text::TrackedRange;

/// The column of the tokens' keys, so that their values line up.
const TOKEN_KEY_WIDTH: f32 = 84.;

/// The groups of the Theme list, in order, by the kind of their tokens.
const TOKEN_GROUPS: [(&str, TokenGroup); 4] = [
    ("Colours", TokenGroup::Colour),
    ("Sizes", TokenGroup::Size),
    ("Text", TokenGroup::Text),
    ("Other", TokenGroup::Other),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum TokenGroup {
    Colour,
    Size,
    Text,
    Other,
}

fn token_group(kind: &ValueKind) -> TokenGroup {
    match kind {
        ValueKind::Color => TokenGroup::Colour,
        ValueKind::Int
        | ValueKind::Float
        | ValueKind::Length
        | ValueKind::Ratio
        | ValueKind::Angle
        | ValueKind::Fraction => TokenGroup::Size,
        ValueKind::String | ValueKind::Enum(_) | ValueKind::Content => TokenGroup::Text,
        _ => TokenGroup::Other,
    }
}

/// Where the form's fields write: the open file, the call under the caret, and the index in
/// `Call::args` of the argument a parameter has, if any.
struct FieldPlace<'a> {
    file: &'a Entity<OpenFile>,
    /// `None` when the call can no longer be placed in the live text (the fields are read
    /// only for that frame).
    call: Option<&'a TrackedRange>,
    at: Option<usize>,
}

/// A group of the Inspector under a rule.
fn section(heading: impl Into<SharedString>, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(m::INSPECTOR_ROW_GAP))
        .pt(px(m::INSPECTOR_PAD))
        .border_t_1()
        .border_color(theme.border)
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(heading.into()),
        )
}

/// A label over its control, with "default" beside the label while the value is the default.
fn field(label: impl Into<SharedString>, is_default: bool, theme: &Theme) -> Div {
    field_with(label, is_default.then(|| default_mark(theme)), theme)
}

/// A label over its control, with `side` (the "default" mark, a reset link) at its right.
fn field_with(label: impl Into<SharedString>, side: Option<AnyElement>, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(m::INSPECTOR_FIELD_GAP))
        .child(
            div()
                .flex()
                .justify_between()
                .items_baseline()
                .child(div().text_color(theme.text_muted).child(label.into()))
                .children(side),
        )
}

/// Says that a field shows the parameter's default.
fn default_mark(theme: &Theme) -> AnyElement {
    div()
        .text_size(px(m::STATUS_FONT_SIZE))
        .text_color(theme.text_faint)
        .child("default")
        .into_any_element()
}

/// A value in a box, read only (what a text field cannot hold: several lines, a call that is
/// not a component's). It sits on the panel's own grey with a faint border, so that it does
/// not pass for one of the white fields that can be typed into.
fn value_box(text: impl Into<SharedString>, mono: bool, muted: bool, theme: &Theme) -> Div {
    div()
        .px(px(m::FIELD_BOX_PAD_X))
        .py(px(m::FIELD_BOX_PAD_Y))
        .rounded(px(m::BUTTON_RADIUS))
        .border_1()
        .border_color(theme.border_subtle)
        .min_w_0()
        .when(mono, |d| {
            d.font_family(theme.mono_font.clone())
                .text_size(px(m::UI_MONO))
        })
        .when(muted, |d| d.text_color(theme.text_muted))
        .child(text.into())
}

/// The square of a toggle.
fn checkbox(on: bool, theme: &Theme) -> Div {
    div()
        .size(px(m::CHECKBOX))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(m::SWATCH_RADIUS))
        .border_1()
        .text_size(px(10.))
        .map(|d| {
            if on {
                d.bg(theme.accent)
                    .border_color(theme.accent)
                    .text_color(theme.on_accent)
                    .child("✓")
            } else {
                d.bg(theme.paper).border_color(theme.text_faint)
            }
        })
}

/// A colour chip.
fn swatch(color: Hsla, theme: &Theme) -> Div {
    div()
        .size(px(m::SWATCH))
        .flex_none()
        .rounded(px(m::SWATCH_RADIUS))
        .bg(color)
        .border_1()
        .border_color(theme.border)
}

/// The colour a value's source shows, if syntax can tell; `tokens.x` through the theme.
fn color_of(value: &str, tokens: &[Token]) -> Option<Hsla> {
    let value = value.trim();
    let code = match value.strip_prefix("tokens.") {
        Some(key) => tokens.iter().find(|t| t.key == key)?.value.as_str(),
        None => value,
    };
    color_rgb(code).map(|c| rgb(c).into())
}

/// `box-inset` as a field label: `Box inset`.
fn label_of(name: &str) -> String {
    let words = name.replace(['-', '_'], " ");
    let mut chars = words.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// The read-only box of a value's source.
fn read_only(code: &str, muted: bool, theme: &Theme) -> AnyElement {
    let (shown, mono) = shown_value(code);
    value_box(shown, mono, muted, theme).into_any_element()
}

/// A value as a read-only box shows it: a string's text, content's text, else the code.
fn shown_value(code: &str) -> (String, bool) {
    if let Some(text) = parse_str(code) {
        return (text, false);
    }
    let trimmed = code.trim();
    if let Some(inner) = trimmed.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
        return (tyde_flow::excerpt(inner, 80), false);
    }
    (trimmed.to_string(), true)
}

/// What a block is called in the Inspector's header.
fn block_title(kind: BlockKind) -> &'static str {
    match kind {
        BlockKind::Heading => "Heading",
        BlockKind::Paragraph => "Paragraph",
        BlockKind::List => "List",
        BlockKind::Enum => "Numbered list",
        BlockKind::Terms => "Term list",
        BlockKind::Equation => "Equation",
        BlockKind::Raw => "Code block",
        BlockKind::Figure => "Figure",
        BlockKind::Table => "Table",
        BlockKind::Image => "Image",
        BlockKind::Outline => "Contents",
        BlockKind::Bibliography => "Bibliography",
        BlockKind::Include => "Include",
        BlockKind::Call => "Call",
        BlockKind::Code => "Code",
        BlockKind::SetRule => "Set rule",
        BlockKind::ShowRule => "Show rule",
        BlockKind::Let => "Definition",
        BlockKind::Import => "Import",
        BlockKind::Comment => "Comment",
    }
}

/// A field's control: what the Inspector can do to one parameter.
enum Control {
    Toggle(bool),
    Choices(Vec<String>, Option<String>),
    Stepper(String),
    Color(String),
    /// A text field of this source (read only when it does not fit one line).
    Text(String),
    /// Read only: the text, and whether it is code.
    Show(String, bool),
}

impl Shell {
    pub(super) fn render_inspector(
        &mut self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        self.fields.begin();
        let body = self.render_inspector_body(theme, window, cx);
        self.end_fields(cx);
        let width = self.panel_width(Side::Right, window);
        // The parts get the column's width in pixels: inside the scrolling column a part
        // otherwise has its height worked out at its narrowest (a long value one character
        // per line), which left tall gaps under it.
        let inner = (width - 2. * m::INSPECTOR_PAD - 1.).max(0.);
        let body = body
            .into_iter()
            .map(|part| div().flex_none().w(px(inner)).flex().flex_col().child(part));
        div()
            .relative()
            .flex_none()
            .w(px(width))
            .h_full()
            .bg(theme.chrome)
            .border_l_1()
            .border_color(theme.border)
            .child(
                div()
                    .id("inspector")
                    .size_full()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(m::INSPECTOR_GAP))
                    .p(px(m::INSPECTOR_PAD))
                    .children(body),
            )
            .child(resize_handle(Side::Right, theme))
    }

    fn render_inspector_body(
        &mut self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let ws = self.workspace.read(cx);
        let (Some(project), Some(index)) = (ws.project().cloned(), ws.index().cloned()) else {
            return vec![self.render_project_offer_card(theme, cx).into_any_element()];
        };
        let Some(file) = self.open(cx) else {
            return vec![muted_note("No file open.", theme)];
        };
        // The parsed text, shared rather than copied: this runs on every frame.
        let (path, source) = {
            let f = file.read(cx);
            (f.path().to_path_buf(), f.source().clone())
        };
        let text = source.text();
        let theme_path = project.theme_path();
        let theme_path = theme_path.canonicalize().unwrap_or(theme_path);
        let theme_open = theme_path == path;
        // The tokens as the theme's buffer has them when it was opened in this window (shown or
        // edited from here), else as last saved.
        let theme_file = ws.file(&theme_path).cloned();
        let (tokens, theme_dirty): (Vec<Token>, bool) = match &theme_file {
            Some(f) => {
                let f = f.read(cx);
                (index_tokens(f.source().text()), f.is_dirty())
            }
            None => (index.tokens.clone(), false),
        };

        let mut out: Vec<AnyElement> = Vec::new();
        let block = self.panels.block.clone();
        let call = self.panels.call.clone();
        let component = call
            .as_ref()
            .and_then(|c| index.component(&c.callee))
            .cloned();

        // ---- the header and the form ----------------------------------------------
        match (&block, &call, &component) {
            (None, _, _) => {
                out.push(header("Nothing selected", "", theme));
                out.push(muted_note(
                    "The caret is between blocks. Place it in one, or pick one in the Document \
                     tab.",
                    theme,
                ));
            }
            (Some(_), Some(call), Some(component)) => {
                out.push(header(component.name.clone(), "Component", theme));
                if let Some(doc) = component.doc.lines().next().filter(|d| !d.is_empty()) {
                    out.push(muted_note(doc.to_string(), theme));
                }
                let binds_tokens =
                    tyde_project::binds_name(source.root(), tyde_project::TOKENS_BINDING);
                // The call as the panels found it, brought up to the live text (they may be a
                // revision behind while the user types in a long file).
                let anchor = TrackedRange::since(
                    file.read(cx).buffer(),
                    call.range.clone(),
                    self.panels.facts_revision,
                );
                for binding in bind(component, call) {
                    if binding.param.mode == ParamMode::Sink {
                        continue;
                    }
                    let at = binding
                        .arg
                        .and_then(|a| call.args.iter().position(|b| b == a));
                    let place = FieldPlace {
                        file: &file,
                        call: anchor.as_ref(),
                        at,
                    };
                    out.push(self.param_field(
                        &binding,
                        place,
                        &tokens,
                        binds_tokens,
                        theme,
                        window,
                        cx,
                    ));
                }
            }
            (Some(block), Some(call), None) => {
                let title = if block.kind == BlockKind::Call {
                    call.callee.clone()
                } else {
                    block_title(block.kind).to_string()
                };
                out.push(header(title, "Function", theme));
                if block.kind == BlockKind::Call {
                    out.push(muted_note(
                        format!(
                            "Not one of the project's components: #{} is read only here.",
                            call.callee
                        ),
                        theme,
                    ));
                }
                out.push(self.call_facts(call, theme));
            }
            (Some(block), None, _) => {
                let role = match block.kind {
                    BlockKind::Heading => {
                        let level = self
                            .panels
                            .item
                            .and_then(|ix| self.panels.outline.get(ix))
                            .and_then(|i| i.level)
                            .unwrap_or(1);
                        format!("Level {level}")
                    }
                    k if k.is_definition() => "Code".to_string(),
                    _ => "Block".to_string(),
                };
                out.push(header(block_title(block.kind), role, theme));
                // The block in the live text (the panels may be a revision behind).
                let live = TrackedRange::since(
                    file.read(cx).buffer(),
                    block.range.clone(),
                    self.panels.facts_revision,
                );
                if let Some(live) = live.filter(|r| text.get(r.range()).is_some()) {
                    let block = tyde_flow::SourceBlock {
                        range: live.range(),
                        ..block.clone()
                    };
                    out.extend(self.block_facts(&block, text, &path, theme, cx));
                }
            }
        }
        if let Some(label) = block.as_ref().and_then(|b| b.label.clone()) {
            out.push(
                fact_row("Label", theme)
                    .child(mono(format!("<{label}>"), theme))
                    .into_any_element(),
            );
        }

        // ---- tokens ------------------------------------------------------------------
        let theme_name = project.manifest.structure.theme.clone();
        match &component {
            Some(c) => {
                // The tokens the component reads, with the values the theme has now.
                let shown: Vec<Token> = index
                    .tokens_read(c)
                    .into_iter()
                    .map(|t| tokens.iter().find(|u| u.key == t.key).unwrap_or(t).clone())
                    .collect();
                if !shown.is_empty() {
                    let mut sec = section("Style tokens", theme);
                    for token in &shown {
                        sec = sec.child(self.token_row(token, &tokens, theme, window, cx));
                    }
                    sec = sec.children(self.theme_links(
                        &theme_name,
                        &theme_path,
                        theme_open,
                        theme_dirty,
                        theme,
                        cx,
                    ));
                    out.push(sec.into_any_element());
                }
            }
            None if !tokens.is_empty() => {
                out.push(self.theme_section(
                    &tokens,
                    &theme_name,
                    &theme_path,
                    theme_open,
                    theme_dirty,
                    theme,
                    window,
                    cx,
                ));
            }
            None => {}
        }

        // ---- the document's page and type, from the tokens ---------------------------
        let value = |key: &str| {
            tokens
                .iter()
                .find(|t| t.key == key)
                .map(|t| parse_str(&t.value).unwrap_or_else(|| t.value.clone()))
        };
        let paper = value("paper");
        let body = match (value("body-font"), value("body-size")) {
            (Some(font), Some(size)) => Some(format!("{font}, {size}")),
            (font, size) => font.or(size),
        };
        if paper.is_some() || body.is_some() {
            let mut sec = section("Document", theme);
            if let Some(paper) = paper {
                sec = sec.child(
                    fact_row("Paper", theme).child(SharedString::from(paper.to_uppercase())),
                );
            }
            if let Some(body) = body {
                sec = sec.child(fact_row("Body", theme).child(SharedString::from(body)));
            }
            if let Some(component) = &component {
                let file = component.file.display().to_string();
                let name = component.name.clone();
                sec = sec.child(
                    link("open-component", format!("Open {file}"), theme).on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| this.open_component(&name, cx),
                    )),
                );
            }
            out.push(sec.into_any_element());
        }
        out
    }

    /// The whole theme, when the caret is not on a component: folded to one line until opened,
    /// then its tokens grouped by kind.
    #[allow(clippy::too_many_arguments)]
    fn theme_section(
        &mut self,
        tokens: &[Token],
        theme_name: &str,
        theme_path: &Path,
        theme_open: bool,
        theme_dirty: bool,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.theme_expanded;
        let toggle = div()
            .id("theme-toggle")
            .flex()
            .justify_between()
            .items_baseline()
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.theme_expanded = !this.theme_expanded;
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .items_baseline()
                    .child(
                        div()
                            .w(px(10.))
                            .text_color(theme.text_muted)
                            .child(if open { "▾" } else { "▸" }),
                    )
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Theme")),
            )
            .child(
                div()
                    .text_size(px(m::STATUS_FONT_SIZE))
                    .text_color(theme.text_muted)
                    .child(SharedString::from(session::plural(tokens.len(), "token"))),
            );
        let mut sec = div()
            .flex()
            .flex_col()
            .gap(px(m::INSPECTOR_ROW_GAP))
            .pt(px(m::INSPECTOR_PAD))
            .border_t_1()
            .border_color(theme.border)
            .child(toggle);
        if open {
            for (group, kinds) in TOKEN_GROUPS {
                let members: Vec<&Token> = tokens
                    .iter()
                    .filter(|t| token_group(&t.kind) == kinds)
                    .collect();
                if members.is_empty() {
                    continue;
                }
                sec = sec.child(
                    div()
                        .pt(px(4.))
                        .text_size(px(m::STATUS_FONT_SIZE))
                        .text_color(theme.text_faint)
                        .child(group),
                );
                for token in members {
                    sec = sec.child(self.token_row(token, tokens, theme, window, cx));
                }
            }
        } else {
            sec = sec.child(muted_note(
                "Place the caret on a component to see the tokens it reads, or open the list \
                 to edit any of them.",
                theme,
            ));
        }
        sec = sec.children(self.theme_links(
            theme_name,
            theme_path,
            theme_open,
            theme_dirty,
            theme,
            cx,
        ));
        sec.into_any_element()
    }

    /// Under the tokens: a theme edited from here and not saved yet, and the way to its file.
    fn theme_links(
        &self,
        theme_name: &str,
        theme_path: &Path,
        theme_open: bool,
        theme_dirty: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut out = Vec::new();
        if theme_dirty && !theme_open {
            let path = theme_path.to_path_buf();
            out.push(
                div()
                    .flex()
                    .gap(px(8.))
                    .items_baseline()
                    .child(
                        div()
                            .text_size(px(m::STATUS_FONT_SIZE))
                            .text_color(theme.syntax_param)
                            .child(SharedString::from(format!("{theme_name} is unsaved"))),
                    )
                    .child({
                        let path = path.clone();
                        link("save-theme", "Save", theme)
                            .text_size(px(m::STATUS_FONT_SIZE))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.save_path(&path, cx)
                            }))
                    })
                    // The theme is not in any editor, so its undo is offered here.
                    .child(
                        link("undo-theme", "Undo", theme)
                            .text_size(px(m::STATUS_FONT_SIZE))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.undo_path(&path, cx)
                            })),
                    )
                    .into_any_element(),
            );
        }
        if !theme_open {
            let open_theme = theme_path.to_path_buf();
            out.push(
                link("open-theme", format!("Open {theme_name}"), theme)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.open_file(&open_theme, Some(Mode::Source), cx)
                    }))
                    .into_any_element(),
            );
        }
        out
    }

    /// Undoes the last edit of the opened file of `path` (the theme, edited from the
    /// Inspector in the background): back at its saved state it is clean again.
    fn undo_path(&mut self, path: &Path, cx: &mut Context<Self>) {
        let file = self.workspace.read(cx).file(path).cloned();
        if let Some(file) = file {
            file.update(cx, |f, cx| {
                let mut cursor = tyde_text::Cursor::new(f.buffer());
                f.edit_with(&mut cursor, cx, |c, b| c.undo(b));
            });
        }
        cx.notify();
    }

    /// Saves the opened file of `path` (the theme, edited from the Inspector).
    fn save_path(&mut self, path: &Path, cx: &mut Context<Self>) {
        let file = self.workspace.read(cx).file(path).cloned();
        if let Some(file) = file {
            self.workspace.update(cx, |ws, cx| ws.save_file(&file, cx));
        }
        cx.notify();
    }

    /// One parameter of the component under the caret.
    #[allow(clippy::too_many_arguments)]
    fn param_field(
        &mut self,
        binding: &Binding,
        place: FieldPlace,
        tokens: &[Token],
        binds_tokens: bool,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let param = binding.param;
        let named = param.mode == ParamMode::Named;
        let is_default = binding.arg.is_none();
        let value: Option<String> = binding
            .arg
            .map(|a| a.value.clone())
            .or_else(|| param.default.clone());
        let label = label_of(&param.name);
        let name = param.name.clone();
        let kind = param.kind.clone();
        // The buttons write to the call the form shows, as its fields do.
        let anchor: Option<TrackedRange> = place.call.cloned();
        // A named argument is written by name (added, replaced, removed at the default); a
        // positional or trailing one in place, and only when the call has it.
        let target = match (named, place.at) {
            (true, _) => Some(ArgRef::Named(name.clone())),
            (false, Some(at)) => Some(ArgRef::At(at)),
            (false, None) => None,
        }
        .zip(place.call)
        .map(|(arg, call)| Target::Arg {
            file: place.file.clone(),
            call: call.clone(),
            arg,
        });
        let control = match (&param.kind, &value) {
            _ if !named => match &value {
                Some(v) if binding.arg.is_some() => Control::Text(v.clone()),
                Some(v) => {
                    let (shown, code) = shown_value(v);
                    Control::Show(shown, code)
                }
                None => Control::Show("(not given)".into(), false),
            },
            (ValueKind::Bool, Some(v)) if parse_bool(v).is_some() => {
                Control::Toggle(parse_bool(v).unwrap_or(false))
            }
            (ValueKind::Enum(choices), v) => {
                Control::Choices(choices.clone(), v.as_deref().and_then(parse_str))
            }
            (
                ValueKind::Int
                | ValueKind::Float
                | ValueKind::Length
                | ValueKind::Ratio
                | ValueKind::Angle
                | ValueKind::Fraction,
                Some(v),
            ) if parse_numeric(v).is_some() => Control::Stepper(v.clone()),
            (ValueKind::Color, Some(v)) => Control::Color(v.clone()),
            (_, Some(v)) => Control::Text(v.clone()),
            (_, None) => Control::Text("none".into()),
        };
        // Beside the label: "default", or a link that goes back to it.
        let side: Option<AnyElement> = if is_default {
            Some(default_mark(theme))
        } else if named && param.default.is_some() {
            let name = name.clone();
            let anchor = anchor.clone();
            Some(
                link(("reset", name_id(&name)), "Reset", theme)
                    .text_size(px(m::STATUS_FONT_SIZE))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.set_arg(anchor.clone(), &name, None, cx)
                    }))
                    .into_any_element(),
            )
        } else {
            None
        };
        // A text field of the value, or the value read only when it has no field.
        let mut text_field = |this: &mut Self, code: &str, cx: &mut Context<Self>| match &target {
            Some(target) => this
                .text_field(
                    FieldKey::Arg(name.clone()),
                    code,
                    &kind,
                    target.clone(),
                    theme,
                    window,
                    cx,
                )
                .unwrap_or_else(|| read_only(code, is_default, theme)),
            None => read_only(code, is_default, theme),
        };

        let element: AnyElement = match control {
            Control::Toggle(on) => div()
                .id(("toggle", name_id(&name)))
                .map(|d| {
                    let anchor = anchor.clone();
                    let name = name.clone();
                    d.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.set_arg(anchor.clone(), &name, Some((!on).to_string()), cx)
                    }))
                })
                .flex()
                .justify_between()
                .items_center()
                .cursor_pointer()
                .child(
                    div()
                        .flex()
                        .gap(px(6.))
                        .items_baseline()
                        .child(label)
                        // Toggling back is the reset: the default removes the argument.
                        .children(is_default.then(|| default_mark(theme))),
                )
                .child(checkbox(on, theme))
                .into_any_element(),
            Control::Choices(choices, current) => field_with(label, side, theme)
                .child(segment_track(theme).rounded(px(m::BUTTON_RADIUS)).children(
                    choices.into_iter().enumerate().map(|(ix, choice)| {
                        let selected = current.as_deref() == Some(choice.as_str());
                        let name = name.clone();
                        let anchor = anchor.clone();
                        let value = quote_str(&choice);
                        segment(
                            ("choice", name_id(&name) * 64 + ix),
                            choice,
                            selected,
                            theme,
                        )
                        .flex_1()
                        .px_0()
                        .rounded(px(4.))
                        .on_click(cx.listener(
                            move |this, _: &ClickEvent, _, cx| {
                                this.set_arg(anchor.clone(), &name, Some(value.clone()), cx)
                            },
                        ))
                    }),
                ))
                .into_any_element(),
            Control::Stepper(value) => {
                let down = step_numeric(&value, &kind, false);
                let up = step_numeric(&value, &kind, true);
                let id = name_id(&name);
                let typed = text_field(self, &value, cx);
                let step = |up_: bool, next: Option<String>, this_name: String| {
                    let anchor = anchor.clone();
                    stepper_button(
                        ("step", id * 2 + up_ as usize),
                        if up_ { "+" } else { "−" },
                        theme,
                    )
                    .when_some(next, |d, next| {
                        d.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.set_arg(anchor.clone(), &this_name, Some(next.clone()), cx)
                        }))
                    })
                };
                field_with(label, side, theme)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(step(false, down, name.clone()))
                            .child(div().flex_1().min_w_0().child(typed))
                            .child(step(true, up, name.clone())),
                    )
                    .into_any_element()
            }
            Control::Color(value) => {
                let current = color_of(&value, tokens);
                let current_code = value.clone();
                let typed = text_field(self, &value, cx);
                let choices = tokens
                    .iter()
                    .filter(|t| t.kind == ValueKind::Color)
                    .filter_map(|t| {
                        let color = color_rgb(&t.value)?;
                        let code = if binds_tokens {
                            format!("tokens.{}", t.key)
                        } else {
                            t.value.clone()
                        };
                        Some((code, color))
                    });
                let swatches = choices.enumerate().map(|(ix, (code, color))| {
                    let name = name.clone();
                    let anchor = anchor.clone();
                    let selected = code.trim() == current_code.trim();
                    div()
                        .id(("swatch", name_id(&name) * 64 + ix))
                        .p(px(2.))
                        .rounded(px(m::SWATCH_RADIUS + 2.))
                        .border_1()
                        .border_color(if selected {
                            theme.accent
                        } else {
                            gpui::transparent_black()
                        })
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.set_arg(anchor.clone(), &name, Some(code.clone()), cx)
                        }))
                        .child(swatch(rgb(color).into(), theme))
                });
                field_with(label, side, theme)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .children(current.map(|c| swatch(c, theme)))
                            .child(div().flex_1().min_w_0().child(typed)),
                    )
                    .child(div().flex().flex_wrap().gap(px(2.)).children(swatches))
                    .into_any_element()
            }
            Control::Text(code) => {
                let typed = text_field(self, &code, cx);
                field_with(label, side, theme)
                    .child(typed)
                    .into_any_element()
            }
            Control::Show(shown, code) => field_with(label, side, theme)
                .child(value_box(shown, code, is_default, theme))
                .into_any_element(),
        };
        element
    }

    /// A call that is not a component's: its arguments, read only.
    fn call_facts(&self, call: &Call, theme: &Theme) -> AnyElement {
        let mut col = div().flex().flex_col().gap(px(m::INSPECTOR_ROW_GAP));
        for arg in &call.args {
            let label = match arg.mode {
                ArgMode::Named => label_of(arg.name.as_deref().unwrap_or("")),
                ArgMode::Trailing => "Body".into(),
                ArgMode::Positional => "Argument".into(),
                ArgMode::Spread => "Spread".into(),
            };
            let (shown, code) = shown_value(&arg.value);
            col = col.child(field(label, false, theme).child(value_box(shown, code, false, theme)));
        }
        col.into_any_element()
    }

    /// What there is to say about a block that is not a call.
    fn block_facts(
        &self,
        block: &tyde_flow::SourceBlock,
        text: &str,
        path: &std::path::Path,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let source = &text[block.range.clone()];
        let mut out = Vec::new();
        match block.kind {
            BlockKind::Heading => {
                let level = source.bytes().take_while(|&b| b == b'=').count();
                if level > 0 {
                    let start = block.range.start;
                    out.push(
                        field("Level", false, theme)
                            .child(segment_track(theme).rounded(px(m::BUTTON_RADIUS)).children(
                                (1..=4).map(|l| {
                                    segment(
                                        ("heading-level", l),
                                        format!("H{l}"),
                                        l == level,
                                        theme,
                                    )
                                    .flex_1()
                                    .px_0()
                                    .rounded(px(4.))
                                    .on_click(cx.listener(
                                        move |this, _: &ClickEvent, _, cx| {
                                            this.set_heading_level(start, l, cx)
                                        },
                                    ))
                                }),
                            ))
                            .into_any_element(),
                    );
                }
                out.push(
                    field("Text", false, theme)
                        .child(value_box(
                            tyde_flow::excerpt(source.trim_start_matches(['=', ' ']), 80),
                            false,
                            false,
                            theme,
                        ))
                        .into_any_element(),
                );
            }
            BlockKind::Include => {
                if let Some(include) = &block.include {
                    let target = self
                        .workspace
                        .read(cx)
                        .project()
                        .map(|p| tyde_flow::resolve_include(path, &p.root, include));
                    out.push(
                        fact_row("File", theme)
                            .child(mono(include.clone(), theme))
                            .into_any_element(),
                    );
                    if let Some(target) = target {
                        out.push(
                            link(
                                "open-include",
                                format!("Open {}", session::name_of(&target)),
                                theme,
                            )
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.open_file(&target, None, cx)
                            }))
                            .into_any_element(),
                        );
                    }
                }
            }
            BlockKind::Paragraph | BlockKind::List | BlockKind::Enum | BlockKind::Terms => {
                let words = session::count_words(&tyde_flow::excerpt(source, usize::MAX));
                out.push(
                    fact_row("Words", theme)
                        .child(SharedString::from(session::grouped(words)))
                        .into_any_element(),
                );
                out.push(
                    field("Text", false, theme)
                        .child(value_box(
                            tyde_flow::excerpt(source, 80),
                            false,
                            false,
                            theme,
                        ))
                        .into_any_element(),
                );
            }
            _ => {
                let first = source.lines().next().unwrap_or("").trim().to_string();
                out.push(
                    field("Source", false, theme)
                        .child(value_box(first, true, false, theme))
                        .into_any_element(),
                );
            }
        }
        out
    }

    /// A token of the theme: a toggle for a bool, a stepper with a typed value for a number or
    /// a length, a text field for the rest (a swatch beside a colour). Edits go to the theme's
    /// buffer, opened in the background when it is not the open file, so the document restyles
    /// as soon as it compiles.
    fn token_row(
        &mut self,
        token: &Token,
        tokens: &[Token],
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = token.key.clone();
        let id = name_id(&key);
        let value = token.value.clone();
        let label = div()
            .flex_none()
            .w(px(TOKEN_KEY_WIDTH))
            .truncate()
            .text_color(theme.text_muted)
            .child(SharedString::from(token.key.clone()));
        let field = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.text_field(
                FieldKey::Token(key.clone()),
                &value,
                &token.kind,
                Target::Token(key.clone()),
                theme,
                window,
                cx,
            )
            .unwrap_or_else(|| mono(value.clone(), theme).into_any_element())
        };
        let control: AnyElement = match &token.kind {
            ValueKind::Bool if parse_bool(&value).is_some() => {
                let on = parse_bool(&value).unwrap_or(false);
                let key = key.clone();
                div()
                    .id(("token-toggle", id))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.set_token(&key, (!on).to_string(), cx)
                    }))
                    .child(checkbox(on, theme))
                    .into_any_element()
            }
            ValueKind::Int
            | ValueKind::Float
            | ValueKind::Length
            | ValueKind::Ratio
            | ValueKind::Angle
                if parse_numeric(&value).is_some() =>
            {
                let typed = field(self, window, cx);
                let kind = token.kind.clone();
                let button = |up: bool| {
                    let key = key.clone();
                    stepper_button(
                        ("token-step", id * 2 + up as usize),
                        if up { "+" } else { "−" },
                        theme,
                    )
                    .when_some(step_numeric(&value, &kind, up), |d, next| {
                        d.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.set_token(&key, next.clone(), cx)
                        }))
                    })
                };
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(button(false))
                    .child(div().flex_1().min_w_0().child(typed))
                    .child(button(true))
                    .into_any_element()
            }
            _ => {
                let typed = field(self, window, cx);
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .children(
                        (token.kind == ValueKind::Color)
                            .then(|| color_of(&value, tokens))
                            .flatten()
                            .map(|c| swatch(c, theme)),
                    )
                    .child(div().flex_1().min_w_0().child(typed))
                    .into_any_element()
            }
        };
        div()
            .flex()
            .justify_between()
            .items_center()
            .gap(px(m::INSPECTOR_ROW_GAP))
            .child(label)
            .child(div().flex_1().min_w_0().flex().justify_end().child(control))
            .into_any_element()
    }

    /// "Set up as project": what a TyDE project is, and the button that makes one of the folder
    /// with the open file as its main file.
    pub(super) fn render_project_offer_card(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let ws = self.workspace.read(cx);
        let reason = ws.plain_reason().map(|r| r.to_string());
        let main = self.open(cx).map(|f| f.read(cx).file_name());
        // The band under the toolbar already says why, while it shows.
        let band = !self.panels.offer_dismissed && self.open(cx).is_some();
        let why = (!band).then(|| match reason {
            Some(reason) if !reason.contains("not a TyDE project") => {
                format!("This folder cannot be used as a TyDE project: {reason}.")
            }
            _ => "This folder is not a TyDE project, so Flow view and the Inspector are off. \
                  Source and Page work on any Typst file."
                .to_string(),
        });
        let what = "A TyDE project is a folder with a tyde.toml: content files of markup and \
                    calls to components, the components in components/, and a theme that reads \
                    its values from one dictionary of tokens. The Inspector then edits a \
                    component's arguments and the theme's tokens.";
        let after = match &main {
            Some(main) => {
                format!("Setting it up writes only tyde.toml, with {main} as the main file.")
            }
            None => "Open the document's main .typ file first; it becomes the project's main file."
                .into(),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(m::INSPECTOR_ROW_GAP))
            .p(px(m::INSPECTOR_PAD))
            .rounded(px(m::BUTTON_RADIUS))
            .bg(theme.accent_wash)
            .border_1()
            .border_color(theme.accent_wash_border)
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Not a TyDE project"),
            )
            .children(why.map(|why| div().child(why)))
            .child(div().text_color(theme.text_muted).child(what))
            .child(div().text_color(theme.text_muted).child(after))
            .children(main.map(|_| {
                offer_button("set-up-project-card", theme)
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.set_up_project(cx)))
            }))
    }

    /// Sets the named argument `name` of the call the form shows (`anchor`, its range kept on
    /// the live text, the one its text fields write to) to `value` (source text), or removes
    /// it for `None` and when `value` is the parameter's default. One undo step. Nothing
    /// when the call cannot be placed (the form is read only then).
    pub(super) fn set_arg(
        &mut self,
        anchor: Option<TrackedRange>,
        name: &str,
        value: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let (Some(file), Some(mut anchor)) = (self.open(cx), anchor) else {
            return;
        };
        let index: Option<Arc<ProjectIndex>> = self.workspace.read(cx).index().cloned();
        let edit = {
            let f = file.read(cx);
            let found = anchor
                .update(f.buffer())
                .then(|| Call::find(f.source().root(), anchor.range()))
                .flatten();
            let Some(call) = found else {
                self.notice =
                    Some("The call this control edits is gone; nothing was written".into());
                cx.notify();
                return;
            };
            let default = index
                .as_ref()
                .and_then(|i| i.component(&call.callee))
                .and_then(|c| c.param(name))
                .and_then(|p| p.default.clone());
            named_arg_edit(&call, f.source().text(), name, value, default)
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

    /// Makes the `=` heading starting at `start` one of `level`.
    fn set_heading_level(&mut self, start: usize, level: usize, cx: &mut Context<Self>) {
        let Some(file) = self.open(cx) else {
            return;
        };
        let edit = tyde_flow::heading_level_edit(file.read(cx).source().text(), start, level);
        if let Some((range, text)) = edit {
            file.update(cx, |f, cx| {
                f.edit(cx, |buffer| {
                    buffer.edit(range, &text);
                })
            });
        }
    }

    /// Sets theme token `key` to `value` (source) in the theme file's buffer, opening it in
    /// the background when it is not open. One edit, one undo step of that buffer.
    pub(super) fn set_token(&mut self, key: &str, value: String, cx: &mut Context<Self>) {
        let Some(theme_path) = self.workspace.read(cx).project().map(|p| p.theme_path()) else {
            return;
        };
        let file = match self
            .workspace
            .update(cx, |ws, cx| ws.open_in_background(&theme_path, cx))
        {
            Ok(file) => file,
            Err(e) => {
                self.notice =
                    Some(format!("Cannot open {}: {e}", session::name_of(&theme_path)).into());
                cx.notify();
                return;
            }
        };
        let range = index_tokens(file.read(cx).source().text())
            .into_iter()
            .find(|t| t.key == key)
            .map(|t| t.value_range);
        let Some(range) = range else {
            self.notice = Some(format!("The theme has no token {key} any more").into());
            cx.notify();
            return;
        };
        let same = file.read(cx).source().text().get(range.clone()) == Some(value.as_str());
        if !same {
            file.update(cx, |f, cx| {
                f.edit(cx, |buffer| {
                    buffer.edit(range, &value);
                })
            });
        }
        cx.notify();
    }

    /// Writes a `tyde.toml` for the folder, the open file as main, and switches the panels on.
    pub(super) fn set_up_project(&mut self, cx: &mut Context<Self>) {
        let Some(file) = self.open(cx) else {
            self.notice = Some("Open the main .typ file first".into());
            cx.notify();
            return;
        };
        let main: PathBuf = file.read(cx).path().to_path_buf();
        let folder = self.workspace.read(cx).folder().to_path_buf();
        match Project::adopt(&folder, &main) {
            Ok(project) => {
                self.workspace.update(cx, |ws, cx| ws.rediscover(cx));
                self.notice = Some(
                    format!(
                        "Set up {} as a TyDE project: wrote tyde.toml",
                        project.manifest.project.name
                    )
                    .into(),
                );
            }
            Err(e) => self.notice = Some(format!("Cannot set up the project: {e:#}").into()),
        }
        cx.notify();
    }
}

/// The edit that gives `call` (read from `text`) the named argument `name` = `value`: replaced
/// or added, or removed for `None` and for the parameter's `default`.
pub(super) fn named_arg_edit(
    call: &Call,
    text: &str,
    name: &str,
    value: Option<String>,
    default: Option<String>,
) -> Option<TextEdit> {
    let value = value.filter(|v| Some(v.trim()) != default.as_deref().map(str::trim));
    match value {
        Some(value) => Some(call.set_named(text, name, &value)),
        None => call.remove_named(text, name),
    }
}

/// A number for element ids made from a name.
fn name_id(name: &str) -> usize {
    name.bytes()
        .fold(0usize, |h, b| h.wrapping_mul(31).wrapping_add(b as usize))
        % 1_000_000
}

/// The header: a name and what it is.
fn header(
    title: impl Into<SharedString>,
    role: impl Into<SharedString>,
    theme: &Theme,
) -> AnyElement {
    div()
        .flex()
        .justify_between()
        .items_baseline()
        .gap(px(8.))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(m::INSPECTOR_TITLE_SIZE))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.into()),
        )
        .child(
            div()
                .flex_none()
                .text_color(theme.text_muted)
                .child(role.into()),
        )
        .into_any_element()
}

fn muted_note(text: impl Into<SharedString>, theme: &Theme) -> AnyElement {
    div()
        .text_size(px(m::STATUS_FONT_SIZE))
        .text_color(theme.text_muted)
        .child(text.into())
        .into_any_element()
}

fn mono(text: impl Into<SharedString>, theme: &Theme) -> Div {
    div()
        .min_w_0()
        .truncate()
        .font_family(theme.mono_font.clone())
        .text_size(px(m::UI_MONO))
        .child(text.into())
}

/// An underlined accent link.
fn link(
    id: impl Into<gpui::ElementId>,
    text: impl Into<SharedString>,
    theme: &Theme,
) -> gpui::Stateful<Div> {
    let strong = theme.accent_strong;
    div()
        .id(id)
        .text_color(theme.accent)
        .underline()
        .cursor_pointer()
        .hover(move |s| s.text_color(strong))
        .child(text.into())
}

/// A − or + button of a stepper.
fn stepper_button(
    id: impl Into<gpui::ElementId>,
    label: &'static str,
    theme: &Theme,
) -> gpui::Stateful<Div> {
    let accent = theme.accent;
    div()
        .id(id)
        .flex_none()
        .size(px(m::STEPPER))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(m::SWATCH_RADIUS))
        .border_1()
        .border_color(theme.border)
        .bg(theme.paper)
        .text_color(theme.text_secondary)
        .cursor_pointer()
        .hover(move |s| s.border_color(accent))
        .child(label)
}

/// The outlined accent button of the project offer.
pub(super) fn offer_button(id: &'static str, theme: &Theme) -> gpui::Stateful<Div> {
    let wash = theme.accent_wash;
    div()
        .id(id)
        .flex_none()
        .px(px(12.))
        .py(px(5.))
        .rounded(px(m::BUTTON_RADIUS))
        .border_1()
        .border_color(theme.accent)
        .bg(theme.paper)
        .text_color(theme.accent)
        .font_weight(FontWeight::SEMIBOLD)
        .cursor_pointer()
        .hover(move |s| s.bg(wash))
        .child("Set up as project")
}
