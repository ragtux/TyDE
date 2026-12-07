//! Page mode, as a placeholder: the mockup's page as it prints, with its running head,
//! the callout typeset, and the page number. All of the text is `crate::placeholder`'s.
//!
//! The view that replaces this one draws the pages `tyde-world` compiles (and the
//! caret block's source in an overlay); the desk and the sheet (`super::sheet`) stay.

use super::flow::{equation, figure, paragraph};
use super::{nothing_open, placeholder_note, sheet, CentreView};
use crate::placeholder::page as sample;
use crate::session::Document;
use crate::theme::{metrics as m, Theme};
use crate::ui::{runs, Run};
use gpui::{div, prelude::*, px, relative, Context, Div, FontWeight, Window};
use std::rc::Rc;

pub struct PageView {
    document: Option<Rc<Document>>,
}

impl CentreView for PageView {
    fn new(_cx: &mut Context<Self>) -> Self {
        PageView { document: None }
    }

    fn set_document(&mut self, document: Option<Rc<Document>>, cx: &mut Context<Self>) {
        self.document = document;
        cx.notify();
    }
}

/// The callout as the document typesets it, ringed as the block under the caret.
fn callout(theme: &Theme) -> Div {
    div()
        // The mockup's 2 px outline 3 px off the block: a ring around a padded box.
        .mx(px(-5.))
        .flex()
        .flex_col()
        .p(px(3.))
        .border_2()
        .border_color(theme.accent)
        .rounded(px(3.))
        .child(
            div()
                .px(px(12.))
                .py(px(10.))
                .bg(theme.note_fill)
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(sample::CALLOUT_TITLE),
                )
                .child(
                    div().child(runs(sample::CALLOUT_BODY.iter().map(|(text, bold)| {
                        (
                            *text,
                            Run {
                                bold: *bold,
                                ..Run::default()
                            },
                        )
                    }))),
                ),
        )
}

impl Render for PageView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(cx);
        if self.document.is_none() {
            return nothing_open(&theme).into_any_element();
        }
        let running_head = div()
            .flex()
            .justify_between()
            .pb(px(4.))
            .mb(px(10.))
            .border_b_1()
            .border_color(theme.ink)
            .text_size(px(m::PAGE_RUNNING_HEAD))
            .italic()
            .child(sample::RUNNING_HEAD.0)
            .child(sample::RUNNING_HEAD.1);

        let page = sheet(m::PAGE_PAGE_MAX_WIDTH, &theme)
            .px(px(m::PAGE_PAGE_PAD_X))
            .pt(px(m::PAGE_PAGE_PAD_TOP))
            .pb(px(m::PAGE_PAGE_PAD_BOTTOM))
            .gap(px(m::PAGE_BLOCK_GAP))
            .text_size(px(m::PAGE_FONT_SIZE))
            .line_height(relative(m::PAGE_LINE_HEIGHT))
            .child(running_head)
            .child(
                div()
                    .text_size(px(m::PAGE_H1))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(sample::H1),
            )
            .child(
                div()
                    .text_size(px(m::PAGE_H2))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(sample::H2),
            )
            .child(paragraph(sample::PARAGRAPH))
            .child(callout(&theme))
            .child(paragraph(sample::PARAGRAPH_2))
            .child(equation(16.))
            .child(figure(12.5, &theme))
            .child(
                div()
                    .mt(px(8.))
                    .flex()
                    .justify_center()
                    .text_size(px(m::PAGE_RUNNING_HEAD))
                    .child(sample::PAGE_NUMBER),
            );

        div()
            .id("page-desk")
            .size_full()
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .p(px(m::DESK_PAD_X))
                    .child(placeholder_note(
                        "tyde-world",
                        self.document.as_deref(),
                        m::PAGE_PAGE_MAX_WIDTH,
                        &theme,
                    ))
                    .child(page),
            )
            .into_any_element()
    }
}
