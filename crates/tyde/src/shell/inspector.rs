//! The Inspector, on the right. SAMPLE CONTENT: every label and value is
//! `crate::placeholder::inspector`'s, and none of the controls does anything.
//!
//! The real Inspector reads the component under the caret from `tyde-project` and writes
//! its arguments back to the source; the frame drawn here (the header, a section per
//! group, a rule between sections) is what it keeps.

use super::left_panel::resize_handle;
use super::{Shell, Side};
use crate::placeholder::inspector::{self as sample, Swatch};
use crate::theme::{metrics as m, Theme};
use crate::ui::{fact_row, segment, segment_track};
use gpui::{div, prelude::*, px, Context, Div, FontWeight, Window};

/// A group of the Inspector under a rule.
fn section(heading: &'static str, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(m::INSPECTOR_ROW_GAP))
        .pt(px(m::INSPECTOR_PAD))
        .border_t_1()
        .border_color(theme.border)
        .child(div().font_weight(FontWeight::SEMIBOLD).child(heading))
}

/// A label over its control.
fn field(label: &'static str, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(m::INSPECTOR_FIELD_GAP))
        .child(div().text_color(theme.text_muted).child(label))
}

impl Shell {
    pub(super) fn render_inspector(
        &self,
        theme: &Theme,
        window: &Window,
        _cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let header = div()
            .flex()
            .justify_between()
            .items_baseline()
            .child(
                div()
                    .text_size(px(m::INSPECTOR_TITLE_SIZE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(sample::COMPONENT),
            )
            .child(
                div()
                    .text_color(theme.text_muted)
                    .child(sample::COMPONENT_ROLE),
            );

        let kind = field(sample::KIND_LABEL, theme).child(
            segment_track(theme).rounded(px(m::BUTTON_RADIUS)).children(
                sample::KIND_CHOICES.iter().enumerate().map(|(ix, choice)| {
                    segment(
                        ("inspector-kind", ix),
                        *choice,
                        ix == sample::KIND_SELECTED,
                        theme,
                    )
                    .flex_1()
                    .px_0()
                    .rounded(px(4.))
                }),
            ),
        );

        let title = field(sample::TITLE_LABEL, theme).child(
            div()
                .px(px(8.))
                .py(px(6.))
                .rounded(px(m::BUTTON_RADIUS))
                .border_1()
                .border_color(theme.border)
                .bg(theme.paper)
                .child(sample::TITLE_VALUE),
        );

        let page_break = div()
            .flex()
            .justify_between()
            .items_center()
            .child(sample::BREAK_LABEL)
            .child(
                div()
                    .size(px(m::CHECKBOX))
                    .flex_none()
                    .rounded(px(m::SWATCH_RADIUS))
                    .border_1()
                    .map(|d| {
                        if sample::BREAK_VALUE {
                            d.bg(theme.accent).border_color(theme.accent)
                        } else {
                            d.bg(theme.paper).border_color(theme.text_faint)
                        }
                    }),
            );

        let tokens = section(sample::TOKENS_HEADING, theme).children(sample::TOKENS.iter().map(
            |(label, swatch, value)| {
                let chip = |d: Div| {
                    d.size(px(m::SWATCH))
                        .flex_none()
                        .rounded(px(m::SWATCH_RADIUS))
                };
                let swatch = match swatch {
                    Swatch::NoteFill => Some(
                        chip(div())
                            .bg(theme.note_fill)
                            .border_1()
                            .border_color(theme.border),
                    ),
                    Swatch::Accent => Some(chip(div()).bg(theme.accent)),
                    Swatch::None => None,
                };
                fact_row(*label, theme).child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .font_family(theme.mono_font.clone())
                        .text_size(px(m::UI_MONO))
                        .children(swatch)
                        .child(*value),
                )
            },
        ));

        let document = section(sample::DOCUMENT_HEADING, theme)
            .children(
                sample::DOCUMENT
                    .iter()
                    .map(|(label, value)| fact_row(*label, theme).child(*value)),
            )
            .child(
                div()
                    .text_color(theme.accent)
                    .underline()
                    .child(sample::SOURCE_LINK),
            );

        div()
            .relative()
            .flex_none()
            .w(px(self.panel_width(Side::Right, window)))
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
                    .child(header)
                    .child(kind)
                    .child(title)
                    .child(page_break)
                    .child(tokens)
                    .child(document)
                    .child(
                        div()
                            .text_size(px(m::STATUS_FONT_SIZE))
                            .text_color(theme.text_muted)
                            .child("Sample content. The real Inspector comes with tyde-project."),
                    ),
            )
            .child(resize_handle(Side::Right, theme))
    }
}
