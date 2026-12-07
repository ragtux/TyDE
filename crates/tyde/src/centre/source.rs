//! Source mode, as a placeholder: the file's lines, numbered, read-only.
//!
//! The text is real (it is the open file's); what is missing is the editor. The view
//! that replaces this one owns a buffer, a caret and `tyde-highlight`'s colours, and
//! keeps the frame drawn here: the file's tab, the breadcrumb line, the gutter.

use super::{nothing_open, CentreView};
use crate::session::Document;
use crate::theme::{metrics as m, Theme};
use gpui::{
    div, prelude::*, px, uniform_list, Context, Div, FontWeight, SharedString,
    UniformListScrollHandle, Window,
};
use std::ops::Range;
use std::rc::Rc;

pub struct SourceView {
    document: Option<Rc<Document>>,
    /// The document's lines as gpui shares text, tabs widened.
    lines: Vec<SharedString>,
    scroll: UniformListScrollHandle,
}

/// What a tab character is drawn as.
const TAB: &str = "    ";

impl CentreView for SourceView {
    fn new(_cx: &mut Context<Self>) -> Self {
        SourceView {
            document: None,
            lines: Vec::new(),
            scroll: UniformListScrollHandle::default(),
        }
    }

    fn set_document(&mut self, document: Option<Rc<Document>>, cx: &mut Context<Self>) {
        self.lines = document
            .as_ref()
            .map(|d| {
                d.lines
                    .iter()
                    .map(|l| l.replace('\t', TAB).into())
                    .collect()
            })
            .unwrap_or_default();
        self.document = document;
        self.scroll = UniformListScrollHandle::default();
        cx.notify();
    }
}

impl SourceView {
    fn render_lines(
        &mut self,
        range: Range<usize>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let theme = Theme::get(cx);
        let gutter = gutter_width(self.lines.len());
        range
            .map(|ix| {
                div()
                    .h(px(m::SOURCE_LINE_HEIGHT))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(m::SOURCE_GUTTER_GAP))
                    .px(px(m::SOURCE_PAD_X))
                    .child(
                        div()
                            .w(px(gutter))
                            .flex_none()
                            .flex()
                            .justify_end()
                            .text_color(theme.text_faint)
                            .child(SharedString::from((ix + 1).to_string())),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .whitespace_nowrap()
                            .child(self.lines[ix].clone()),
                    )
            })
            .collect()
    }
}

/// Room for the last line's number: the mono font's digits are 0.6 em wide.
fn gutter_width(lines: usize) -> f32 {
    let digits = lines.max(1).to_string().len().max(2);
    (digits as f32 * m::SOURCE_FONT_SIZE * 0.6).ceil()
}

impl Render for SourceView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(cx);
        let Some(document) = self.document.clone() else {
            return nothing_open(&theme).bg(theme.paper).into_any_element();
        };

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
                    .child(SharedString::from(document.file_name())),
            );

        let crumb = div()
            .flex_none()
            .px(px(m::SOURCE_PAD_X))
            .py(px(m::SOURCE_CRUMB_PAD_Y))
            .border_b_1()
            .border_color(theme.border_subtle)
            .text_size(px(m::STATUS_FONT_SIZE))
            .text_color(theme.text_muted)
            .child("Read-only until the editor lands");

        let lines = uniform_list(
            "source-lines",
            self.lines.len(),
            cx.processor(Self::render_lines),
        )
        .track_scroll(&self.scroll)
        .size_full();

        div()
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
                    .py(px(m::SOURCE_PAD_Y))
                    .font_family(theme.mono_font.clone())
                    .text_size(px(m::SOURCE_FONT_SIZE))
                    .text_color(theme.text)
                    .child(lines),
            )
            .into_any_element()
    }
}
