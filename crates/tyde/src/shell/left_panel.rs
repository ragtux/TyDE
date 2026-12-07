//! The left panel: a tab row over the Document tree (sample content), the folder's
//! components and the folder's files (both read from disk).

use super::{PanelDrag, Shell, Side};
use crate::placeholder::{self, OutlineWeight};
use crate::session::{self, LeftTab, Mode};
use crate::theme::{metrics as m, Theme};
use crate::ui::EmptyView;
use gpui::{
    div, prelude::*, px, uniform_list, AnyElement, ClickEvent, Context, Div, FontWeight,
    SharedString, Stateful, Window,
};
use std::ops::Range;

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

/// The line under a list saying it is sample content, or why it is empty.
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
            LeftTab::Document => self.render_document_tab(theme).into_any_element(),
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

    /// The document tree. SAMPLE CONTENT (`crate::placeholder::OUTLINE`).
    fn render_document_tab(&self, theme: &Theme) -> impl IntoElement {
        let rows = placeholder::OUTLINE.iter().map(|row| {
            let current = row.weight == OutlineWeight::Current;
            tree_row(row.depth, theme)
                .map(|d| match row.weight {
                    OutlineWeight::Root => d.font_weight(FontWeight::SEMIBOLD),
                    OutlineWeight::Heading => d,
                    OutlineWeight::Block => d.text_color(theme.text_secondary),
                    OutlineWeight::Current => {
                        d.bg(theme.accent_selection).font_weight(FontWeight::MEDIUM)
                    }
                })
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
                        .child(row.kind),
                )
                .child(div().min_w_0().truncate().child(row.label))
        });
        div()
            .id("document-tree")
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
            .child(list_note(
                "Sample outline. The real one comes with tyde-flow.",
                theme,
            ))
    }

    /// `components/*.typ`, from disk; a click opens the file in Source.
    fn render_components_tab(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        if self.components.is_empty() {
            return list_note("No components/*.typ in this folder.", theme).into_any_element();
        }
        let hover = theme.hover;
        let open = self.document.as_ref().map(|d| d.path.clone());
        let rows = self.components.iter().enumerate().map(|(ix, entry)| {
            let path = entry.path.clone();
            let current = open.as_deref() == Some(path.as_path());
            let name = entry
                .name
                .strip_suffix(".typ")
                .unwrap_or(&entry.name)
                .to_string();
            tree_row(0, theme)
                .id(("component", ix))
                .cursor_pointer()
                .map(|d| {
                    if current {
                        d.bg(theme.accent_selection)
                    } else {
                        d.hover(move |s| s.bg(hover))
                    }
                })
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.open_file(&path, Some(Mode::Source), window, cx)
                }))
                .child(
                    div()
                        .w(px(m::TREE_KIND_WIDTH))
                        .flex_none()
                        .font_family(theme.mono_font.clone())
                        .text_size(px(m::UI_MONO_SMALL))
                        .text_color(theme.accent)
                        .child("fn"),
                )
                .child(div().min_w_0().truncate().child(SharedString::from(name)))
        });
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
            .into_any_element()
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
        let open = self.document.as_ref().map(|d| d.path.clone());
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
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        if is_dir {
                            this.files.toggle(&path);
                            cx.notify();
                        } else if session::is_typst(&path) {
                            this.open_file(&path, Some(Mode::Source), window, cx);
                        } else {
                            this.notice = Some(
                                format!(
                                    "{}: only .typ files open for now",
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
