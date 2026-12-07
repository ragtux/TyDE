//! Flow mode, as a placeholder: the mockup's page, the block under the caret opened to
//! its source. All of the text is `crate::placeholder`'s.
//!
//! The view that replaces this one draws `tyde-flow`'s blocks of the open document and
//! owns the caret; the desk and the sheet (`super::sheet`) stay.

use super::{nothing_open, placeholder_note, sheet, CentreView};
use crate::placeholder::page::{self as sample, Token};
use crate::session::Document;
use crate::theme::{metrics as m, Theme};
use crate::ui::{runs, Run};
use gpui::{div, prelude::*, px, relative, Context, Div, FontWeight, Window};
use std::rc::Rc;

pub struct FlowView {
    document: Option<Rc<Document>>,
}

impl CentreView for FlowView {
    fn new(_cx: &mut Context<Self>) -> Self {
        FlowView { document: None }
    }

    fn set_document(&mut self, document: Option<Rc<Document>>, cx: &mut Context<Self>) {
        self.document = document;
        cx.notify();
    }
}

/// A paragraph of the sample page: plain and italic runs.
pub(super) fn paragraph(parts: &[(&'static str, bool)]) -> Div {
    div().child(runs(parts.iter().map(|(text, italic)| {
        (
            *text,
            Run {
                italic: *italic,
                ..Run::default()
            },
        )
    })))
}

/// The block under the caret, shown as its Typst source in a frame naming the component.
fn source_block(theme: &Theme) -> Div {
    let run = |token: &Token| match token {
        Token::Plain => Run::default(),
        Token::Function => Run {
            color: Some(theme.accent),
            ..Run::default()
        },
        Token::Param => Run {
            color: Some(theme.syntax_param),
            ..Run::default()
        },
        Token::String => Run {
            color: Some(theme.success),
            ..Run::default()
        },
        Token::Strong => Run {
            bold: true,
            ..Run::default()
        },
    };
    div()
        // The frame is wider than the text column, as the mockup's is.
        .mx(px(-14.))
        .flex()
        .flex_col()
        .border_1()
        .border_color(theme.accent)
        .rounded(px(m::BUTTON_RADIUS))
        .bg(theme.accent_wash)
        .child(
            div()
                .flex()
                .justify_between()
                .gap(px(12.))
                .px(px(12.))
                .py(px(4.))
                .bg(theme.accent)
                // Inside the frame's own rounded border.
                .rounded_t(px(m::BUTTON_RADIUS - 1.))
                .text_color(theme.on_accent)
                .font_family(theme.ui_font.clone())
                .text_size(px(m::UI_MONO_SMALL))
                .line_height(relative(1.25))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(sample::CALLOUT_NAME),
                )
                .child(sample::CALLOUT_FILE),
        )
        .child(
            div()
                .px(px(14.))
                .py(px(10.))
                .font_family(theme.mono_font.clone())
                .text_size(px(m::SOURCE_FONT_SIZE))
                .line_height(relative(1.6))
                .text_color(theme.text)
                .children(sample::CALLOUT_SOURCE.iter().map(|line| {
                    div().child(runs(line.iter().map(|(text, token)| (*text, run(token)))))
                })),
        )
}

/// The equation and its number at the right margin.
pub(super) fn equation(size: f32) -> Div {
    div()
        .flex()
        .items_center()
        .child(
            div()
                .flex_1()
                .flex()
                .justify_center()
                .text_size(px(size))
                .italic()
                .child(sample::EQUATION),
        )
        .child(sample::EQUATION_NUMBER)
}

/// Where the figure goes: a frame of the chart's size and the caption under it.
pub(super) fn figure(caption_size: f32, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(6.))
        .child(
            div()
                .w(px(360.))
                .max_w_full()
                .h(px(120.))
                .border_l_1()
                .border_b_1()
                .border_color(theme.ink),
        )
        .child(
            div()
                .text_size(px(caption_size))
                .child(sample::FIGURE_CAPTION),
        )
}

impl Render for FlowView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(cx);
        if self.document.is_none() {
            return nothing_open(&theme).into_any_element();
        }
        let page = sheet(m::FLOW_PAGE_MAX_WIDTH, &theme)
            .px(px(m::FLOW_PAGE_PAD_X))
            .py(px(m::FLOW_PAGE_PAD_Y))
            .gap(px(m::FLOW_BLOCK_GAP))
            .text_size(px(m::FLOW_FONT_SIZE))
            .line_height(relative(m::FLOW_LINE_HEIGHT))
            .child(
                div()
                    .text_size(px(m::FLOW_H1))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(sample::H1),
            )
            .child(
                div()
                    .text_size(px(m::FLOW_H2))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(sample::H2),
            )
            .child(paragraph(sample::PARAGRAPH))
            .child(source_block(&theme))
            .child(paragraph(sample::PARAGRAPH_2))
            .child(equation(17.))
            .child(figure(13., &theme));

        div()
            .id("flow-desk")
            .size_full()
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .px(px(m::DESK_PAD_X))
                    .py(px(m::DESK_PAD_Y))
                    .child(placeholder_note(
                        "tyde-flow",
                        self.document.as_deref(),
                        m::FLOW_PAGE_MAX_WIDTH,
                        &theme,
                    ))
                    .child(page),
            )
            .into_any_element()
    }
}
