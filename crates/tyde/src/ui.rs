//! The few controls the shell draws more than once.

use crate::theme::{metrics as m, Theme};
use gpui::{
    div, point, prelude::*, px, BoxShadow, Context, Div, ElementId, FontStyle, FontWeight,
    HighlightStyle, Hsla, Render, SharedString, Stateful, StyledText, Window,
};

/// The view a drag shows under the pointer when it should show nothing (a resize).
pub struct EmptyView;

impl Render for EmptyView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// The track of a segmented switch; its children are [`segment`]s.
pub fn segment_track(theme: &Theme) -> Div {
    div()
        .flex()
        .flex_none()
        .p(px(m::SEGMENT_TRACK_PAD))
        .rounded(px(m::SEGMENT_TRACK_RADIUS))
        .bg(theme.desk)
}

/// One choice of a segmented switch.
pub fn segment(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    theme: &Theme,
) -> Stateful<Div> {
    let hover = theme.hover;
    div()
        .id(id)
        .flex()
        .justify_center()
        .px(px(m::SEGMENT_PAD_X))
        .py(px(m::SEGMENT_PAD_Y))
        .rounded(px(m::SEGMENT_RADIUS))
        .cursor_pointer()
        .map(|d| {
            if selected {
                d.bg(theme.paper)
                    .text_color(theme.text)
                    .font_weight(FontWeight::SEMIBOLD)
                    .shadow(vec![BoxShadow {
                        color: theme.segment_shadow,
                        offset: point(px(0.), px(1.)),
                        blur_radius: px(2.),
                        spread_radius: px(0.),
                    }])
            } else {
                d.text_color(theme.text_secondary)
                    .hover(move |s| s.bg(hover))
            }
        })
        .child(label.into())
}

/// The filled accent button ("Export PDF").
pub fn primary_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    theme: &Theme,
) -> Stateful<Div> {
    let pressed = theme.accent_strong;
    div()
        .id(id)
        .flex_none()
        .px(px(m::BUTTON_PAD_X))
        .py(px(m::BUTTON_PAD_Y))
        .rounded(px(m::BUTTON_RADIUS))
        .bg(theme.accent)
        .text_color(theme.on_accent)
        .font_weight(FontWeight::SEMIBOLD)
        .cursor_pointer()
        .hover(move |s| s.bg(pressed))
        .child(label.into())
}

/// A label and a value at the two ends of a row (the Inspector's facts).
pub fn fact_row(label: impl Into<SharedString>, theme: &Theme) -> Div {
    div()
        .flex()
        .justify_between()
        .items_center()
        .gap(px(m::INSPECTOR_ROW_GAP))
        .child(div().text_color(theme.text_muted).child(label.into()))
}

/// How a run of [`runs`] differs from the text around it.
#[derive(Clone, Copy, Default)]
pub struct Run {
    pub color: Option<Hsla>,
    pub italic: bool,
    pub bold: bool,
}

/// Text in one wrapping block with some runs coloured, italic or bold.
pub fn runs<'a>(parts: impl IntoIterator<Item = (&'a str, Run)>) -> StyledText {
    let mut text = String::new();
    let mut highlights = Vec::new();
    for (part, run) in parts {
        let start = text.len();
        text.push_str(part);
        if run.color.is_some() || run.italic || run.bold {
            highlights.push((
                start..text.len(),
                HighlightStyle {
                    color: run.color,
                    font_style: run.italic.then_some(FontStyle::Italic),
                    font_weight: run.bold.then_some(FontWeight::BOLD),
                    ..Default::default()
                },
            ));
        }
    }
    StyledText::new(text).with_highlights(highlights)
}
