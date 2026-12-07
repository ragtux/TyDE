//! The left panel: a tab row over the Document tree (the open document's blocks, from
//! `tyde_flow::outline`), the project's components (from its index) and the folder's files.

use super::{PanelDrag, Shell, Side};
use crate::session::{self, LeftTab, Mode};
use crate::theme::{metrics as m, Theme};
use crate::ui::EmptyView;
use gpui::{
    div, prelude::*, px, uniform_list, AnyElement, ClickEvent, Context, Div, FontWeight,
    SharedString, Stateful, Window,
};
use std::ops::Range;
use tyde_flow::BlockKind;
use tyde_project::ParamMode;
use tyde_text::Selection;

/// The strip at a panel's inner edge that resizes it when dragged.
pub(super) fn resize_handle(side: Side, theme: &Theme) -> Stateful<Div> {
    let accent = theme.accent;
    div()
        .id(match side {
            Side::Left => "resize-left-panel",
            Side::Right => "resize-inspector",
        })
        .absolute()
        .top_0()
        .bottom_0()
        .w(px(m::RESIZE_HANDLE))
        .map(|d| match side {
            Side::Left => d.right_0(),
            Side::Right => d.left_0(),
        })
        .cursor_col_resize()
        .hover(move |s| s.bg(accent.opacity(0.35)))
        .on_drag(PanelDrag { side }, |_, _, _, cx| cx.new(|_| EmptyView))
}

/// A row of a tree, `depth` levels in.
fn tree_row(depth: usize, theme: &Theme) -> Div {
    div()
        .h(px(m::TREE_ROW_HEIGHT))
        .w_full()
        .flex()
        .items_center()
        .gap(px(m::TREE_KIND_GAP))
        .pl(px(m::TREE_ROW_PAD_X + depth as f32 * m::TREE_INDENT))
        .pr(px(m::TREE_ROW_PAD_X))
        .rounded(px(m::TREE_ROW_RADIUS))
        .text_color(theme.text)
}

/// The line under a list saying why it is empty.
fn list_note(text: impl Into<SharedString>, theme: &Theme) -> Div {
    div()
        .px(px(m::TAB_ROW_PAD_X))
        .py(px(m::TREE_PAD_Y))
        .text_size(px(m::STATUS_FONT_SIZE))
        .text_color(theme.text_muted)
        .child(text.into())
}

impl Shell {
    pub(super) fn render_left_panel(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tabs = div()
            .flex_none()
            .flex()
            .gap(px(m::TAB_GAP))
            .px(px(m::TAB_ROW_PAD_X))
            .pt(px(m::TAB_ROW_PAD_TOP))
            .border_b_1()
            .border_color(theme.border)
            .children(LeftTab::ALL.map(|tab| {
                let selected = tab == self.left_tab;
                div()
                    .id(tab.label())
                    .pb(px(
                        m::TAB_PAD_BOTTOM - if selected { m::TAB_RULE } else { 0. }
                    ))
                    .cursor_pointer()
                    .map(|d| {
                        if selected {
                            d.font_weight(FontWeight::SEMIBOLD)
                                .border_b(px(m::TAB_RULE))
                                .border_color(theme.accent)
                        } else {
                            d.text_color(theme.text_muted)
                        }
                    })
                    .on_click(
                        cx.listener(move |this, _: &ClickEvent, _, cx| this.set_left_tab(tab, cx)),
                    )
                    .child(tab.label())
            }));

        let body: AnyElement = match self.left_tab {
            LeftTab::Document => self.render_document_tab(theme, cx).into_any_element(),
            LeftTab::Components => self.render_components_tab(theme, cx).into_any_element(),
            LeftTab::Files => self.render_files_tab(theme, cx).into_any_element(),
        };

        div()
            .relative()
            .flex_none()
            .w(px(self.panel_width(Side::Left, window)))
            .h_full()
            .flex()
            .flex_col()
            .bg(theme.chrome)
            .border_r_1()
            .border_color(theme.border)
            .child(tabs)
            .child(div().flex_1().min_h_0().child(body))
            .child(resize_handle(Side::Left, theme))
    }

    /// The document tree: the open document's blocks under their headings, across its
    /// includes in a project (`Panels::rows`), the caret's block marked and kept in view.
    fn render_document_tab(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        if self.panels.rows.is_empty() {
            return list_note("No file open.", theme).into_any_element();
        }
        let count = self.panels.rows.len();
        div()
            .size_full()
            .flex()
            .flex_col()
            .px(px(m::TREE_PAD_X))
            .py(px(m::TREE_PAD_Y))
            .child(
                uniform_list(
                    "document-tree",
                    count,
                    cx.processor(Self::render_outline_rows),
                )
                .track_scroll(&self.panels.scroll)
                .size_full(),
            )
            .into_any_element()
    }

    fn render_outline_rows(
        &mut self,
        range: Range<usize>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let theme = Theme::get(cx);
        let hover = theme.hover;
        range
            .filter_map(|ix| {
                let row = self.panels.rows.get(ix)?.clone();
                let current = self.panels.current == Some(ix);
                // An include reads as its file's first heading, the file's name beside it.
                let (tag, label, file_name): (&'static str, SharedString, Option<SharedString>) =
                    match &row.item {
                        Some((_, item)) if item.kind == BlockKind::Include => {
                            let name = row
                                .target
                                .as_deref()
                                .map(session::name_of)
                                .unwrap_or_else(|| item.label.clone());
                            match row.target.as_deref().and_then(|t| self.panels.title_of(t)) {
                                Some(title) => {
                                    (item.tag, title.to_string().into(), Some(name.into()))
                                }
                                None => (item.tag, name.into(), None),
                            }
                        }
                        Some((_, item)) => (item.tag, item.label.clone().into(), None),
                        None => ("typ", session::name_of(&row.file).into(), None),
                    };
                let is_heading = row.item.as_ref().is_some_and(|(_, i)| i.level.is_some());
                let disclosure = match (row.expanded, row.target.clone()) {
                    (Some(open), Some(target)) => Some(
                        div()
                            .id(("outline-disclosure", ix))
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(px(m::TREE_ROW_PAD_X + row.depth as f32 * m::TREE_INDENT
                                - m::OUTLINE_DISCLOSURE))
                            .w(px(m::OUTLINE_DISCLOSURE))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(theme.text_muted)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                cx.stop_propagation();
                                this.toggle_include(target.clone(), open, cx);
                            }))
                            .child(if open { "▾" } else { "▸" }),
                    ),
                    _ => None,
                };
                let file = row.file.clone();
                let item = row.item.clone();
                let target = row.target.clone();
                Some(
                    tree_row(row.depth, &theme)
                        .id(("outline", ix))
                        .relative()
                        .cursor_pointer()
                        .map(|d| match (&row.item, current) {
                            (_, true) => {
                                d.bg(theme.accent_selection).font_weight(FontWeight::MEDIUM)
                            }
                            (None, false) => d
                                .font_weight(FontWeight::SEMIBOLD)
                                .hover(move |s| s.bg(hover)),
                            (Some(_), false) if is_heading => d.hover(move |s| s.bg(hover)),
                            (Some(_), false) => d
                                .text_color(theme.text_secondary)
                                .hover(move |s| s.bg(hover)),
                        })
                        .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                            match (&item, &target) {
                                // A double click on an include opens the included file.
                                (Some(_), Some(target)) if event.click_count() >= 2 => {
                                    this.open_file(target, None, cx)
                                }
                                (Some((_, item)), _) => this.go_to(&file, item.range.clone(), cx),
                                (None, _) => this.go_to(&file, 0..0, cx),
                            }
                        }))
                        .children(disclosure)
                        .child(
                            div()
                                .w(px(m::TREE_KIND_WIDTH))
                                .flex_none()
                                .font_family(theme.mono_font.clone())
                                .text_size(px(m::UI_MONO_SMALL))
                                .font_weight(FontWeight::NORMAL)
                                .text_color(if current {
                                    theme.accent
                                } else {
                                    theme.text_muted
                                })
                                .child(tag),
                        )
                        .child(div().flex_1().min_w_0().truncate().child(label))
                        .children(file_name.map(|name| {
                            div()
                                .flex_none()
                                .max_w(px(m::OUTLINE_FILE_MAX))
                                .truncate()
                                .text_size(px(m::STATUS_FONT_SIZE))
                                .font_weight(FontWeight::NORMAL)
                                .text_color(theme.text_faint)
                                .child(name)
                        })),
                )
            })
            .collect()
    }

    /// The project's components from its index: name, doc line, parameters. A click opens the
    /// definition; `+` inserts a call at the caret. Outside a project, what a project is and
    /// the offer to set one up.
    fn render_components_tab(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let index = self.workspace.read(cx).index().cloned();
        let Some(index) = index else {
            return div()
                .p(px(m::INSPECTOR_PAD))
                .child(self.render_project_offer_card(theme, cx))
                .into_any_element();
        };
        if index.components.is_empty() {
            return list_note(
                "No components yet. A component is a function in components/*.typ, such as \
                 #let callout(kind: \"note\", body) = ..",
                theme,
            )
            .into_any_element();
        }
        let hover = theme.hover;
        let rows = index.components.iter().enumerate().map(|(ix, component)| {
            let name = component.name.clone();
            let insert_name = component.name.clone();
            let doc = component.doc.lines().next().unwrap_or("").to_string();
            let params = component
                .params
                .iter()
                .map(|p| match p.mode {
                    ParamMode::Sink => format!("..{}", p.name),
                    _ => p.name.clone(),
                })
                .collect::<Vec<_>>()
                .join(", ");
            div()
                .id(("component", ix))
                .flex()
                .gap(px(m::TREE_KIND_GAP))
                .px(px(m::TREE_ROW_PAD_X))
                .py(px(m::COMPONENT_ROW_PAD_Y))
                .rounded(px(m::TREE_ROW_RADIUS))
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(
                    cx.listener(move |this, _: &ClickEvent, _, cx| this.open_component(&name, cx)),
                )
                .child(
                    div()
                        .w(px(m::TREE_KIND_WIDTH))
                        .flex_none()
                        .pt(px(1.))
                        .font_family(theme.mono_font.clone())
                        .text_size(px(m::UI_MONO_SMALL))
                        .text_color(theme.accent)
                        .child("fn"),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .child(SharedString::from(component.name.clone())),
                        )
                        .children((!doc.is_empty()).then(|| {
                            div()
                                .text_size(px(m::STATUS_FONT_SIZE))
                                .text_color(theme.text_muted)
                                .truncate()
                                .child(SharedString::from(doc))
                        }))
                        .children((!params.is_empty()).then(|| {
                            div()
                                .truncate()
                                .font_family(theme.mono_font.clone())
                                .text_size(px(m::UI_MONO_SMALL))
                                .text_color(theme.text_faint)
                                .child(SharedString::from(params))
                        })),
                )
                .child(
                    div()
                        .id(("insert-component", ix))
                        .flex_none()
                        .size(px(m::STEPPER))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(m::SWATCH_RADIUS))
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.paper)
                        .text_color(theme.accent)
                        .hover(|s| s.border_color(theme.accent))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            this.insert_component(&insert_name, cx)
                        }))
                        .child("+"),
                )
        });
        let problems = index.problems.iter().map(|p| list_note(p.clone(), theme));
        div()
            .id("components-list")
            .size_full()
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(m::TREE_ROW_GAP))
                    .px(px(m::TREE_PAD_X))
                    .py(px(m::TREE_PAD_Y))
                    .children(rows),
            )
            .children(problems)
            .into_any_element()
    }

    /// Opens the file defining component `name` in Source, the caret at its definition.
    pub(super) fn open_component(&mut self, name: &str, cx: &mut Context<Self>) {
        let ws = self.workspace.read(cx);
        let (Some(project), Some(index)) = (ws.project(), ws.index()) else {
            return;
        };
        let Some(component) = index.component(name) else {
            return;
        };
        let path = project.root.join(&component.file);
        let range = component.range.clone();
        self.open_file(&path, Some(Mode::Source), cx);
        if let Ok(path) = path.canonicalize() {
            self.go_to(&path, range, cx);
        }
    }

    /// Inserts a call of component `name` at the caret: there when the caret's line is empty,
    /// else after the caret's block with a blank line between. Selects the first placeholder.
    fn insert_component(&mut self, name: &str, cx: &mut Context<Self>) {
        let component = self
            .workspace
            .read(cx)
            .index()
            .and_then(|index| index.component(name).cloned());
        let (Some(component), Some(file)) = (component, self.open(cx)) else {
            return;
        };
        let (snippet, placeholder) = tyde_project::call_snippet(&component);
        let (at, text) = {
            let f = file.read(cx);
            let head = f.selection().head;
            let buffer = f.buffer();
            let line = buffer.line_of(head);
            if buffer.is_blank_line(line) {
                (head, snippet)
            } else {
                let end = tyde_flow::cut(f.source())
                    .into_iter()
                    .find(|b| b.range.start <= head && head <= b.range.end)
                    .map(|b| b.range.end)
                    .unwrap_or_else(|| buffer.line_end(line));
                (end, format!("\n\n{snippet}"))
            }
        };
        let start = at + text.len() - text.trim_start_matches('\n').len();
        file.update(cx, |f, cx| {
            f.edit(cx, |buffer| {
                buffer.edit(at..at, &text);
            });
            if let Some(p) = placeholder {
                f.set_selection(Selection::new(start + p.start, start + p.end), cx);
            }
        });
        self.notice = Some(format!("Inserted #{name}").into());
        cx.notify();
    }

    /// The folder, from disk: its name, then its entries.
    fn render_files_tab(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.files.rows().len();
        div()
            .size_full()
            .flex()
            .flex_col()
            .px(px(m::TREE_PAD_X))
            .py(px(m::TREE_PAD_Y))
            .child(
                tree_row(0, theme)
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(div().min_w_0().truncate().child(self.project_name.clone())),
            )
            .child(
                div().flex_1().min_h_0().child(
                    uniform_list("files", count, cx.processor(Self::render_file_rows))
                        .track_scroll(&self.files_scroll)
                        .size_full(),
                ),
            )
    }

    fn render_file_rows(
        &mut self,
        range: Range<usize>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let theme = Theme::get(cx);
        let hover = theme.hover;
        let open = self.open(cx).map(|f| f.read(cx).path().to_path_buf());
        range
            .map(|ix| {
                let row = &self.files.rows()[ix];
                let path = row.entry.path.clone();
                let is_dir = row.entry.is_dir;
                let current = open.as_deref() == Some(path.as_path());
                // A folder's mark, and the same room before a file so names line up.
                let mark = if !is_dir {
                    ""
                } else if row.expanded {
                    "▾"
                } else {
                    "▸"
                };
                // The folder's own row is level 0, so its entries start one level in.
                tree_row(row.depth + 1, &theme)
                    .id(("file", ix))
                    .gap(px(4.))
                    .cursor_pointer()
                    .map(|d| {
                        if current {
                            d.bg(theme.accent_selection).font_weight(FontWeight::MEDIUM)
                        } else {
                            d.text_color(theme.text_secondary)
                                .hover(move |s| s.bg(hover))
                        }
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if is_dir {
                            this.files.toggle(&path);
                            cx.notify();
                        } else if session::is_typst(&path) {
                            this.open_file(&path, Some(Mode::Source), cx);
                        } else {
                            this.notice = Some(
                                format!(
                                    "{}: TyDE opens Typst (.typ) files only",
                                    session::name_of(&path)
                                )
                                .into(),
                            );
                            cx.notify();
                        }
                    }))
                    .child(
                        div()
                            .w(px(10.))
                            .flex_none()
                            .text_color(theme.text_muted)
                            .child(mark),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(SharedString::from(row.entry.name.clone())),
                    )
            })
            .collect()
    }
}
