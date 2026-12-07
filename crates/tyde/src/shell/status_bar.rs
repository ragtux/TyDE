//! The status bar: the compile status at the left (a placeholder), the open file's
//! counts at the right (real), and a toggle for each side panel at the two ends.

use super::{Shell, Side};
use crate::actions;
use crate::placeholder::status as sample;
use crate::session::{grouped, Mode};
use crate::theme::{metrics as m, Theme};
use gpui::{div, prelude::*, px, Action, Context, Div, FontWeight, SharedString, Stateful};

/// A panel's toggle: a small window outline with the panel's side filled while it shows.
fn panel_toggle(side: Side, open: bool, theme: &Theme) -> Stateful<Div> {
    let ink = if open { theme.accent } else { theme.text_faint };
    let (id, action): (&'static str, Box<dyn Action>) = match side {
        Side::Left => ("toggle-left-panel", Box::new(actions::ToggleLeftPanel)),
        Side::Right => ("toggle-inspector", Box::new(actions::ToggleInspector)),
    };
    let pane = div()
        .w(px(5.))
        .h_full()
        .map(|d| if open { d.bg(ink) } else { d });
    div()
        .id(id)
        .flex_none()
        .w(px(16.))
        .h(px(12.))
        .flex()
        .rounded(px(2.))
        .border_1()
        .border_color(ink)
        .cursor_pointer()
        .map(|d| match side {
            Side::Left => d.child(pane.border_r_1().border_color(ink)),
            Side::Right => d.justify_end().child(pane.border_l_1().border_color(ink)),
        })
        .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
}

/// `1 line`, `4,212 words`.
fn counted(n: usize, what: &str) -> String {
    format!("{} {what}{}", grouped(n), if n == 1 { "" } else { "s" })
}

impl Shell {
    pub(super) fn render_status_bar(
        &self,
        theme: &Theme,
        _cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // Real: the open file's own lines and words.
        let counts = self.document.as_ref().map(|doc| {
            [
                SharedString::from(counted(doc.lines.len(), "line")),
                SharedString::from(counted(doc.words, "word")),
            ]
        });
        // Sample: what no crate computes yet.
        let zoom = match self.mode {
            Mode::Source => None,
            Mode::Flow => Some(sample::ZOOM_FLOW),
            Mode::Page => Some(sample::ZOOM_PAGE),
        };

        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(m::STATUS_GAP))
            .px(px(m::STATUS_PAD_X))
            .py(px(m::STATUS_PAD_Y))
            .bg(theme.chrome)
            .border_t_1()
            .border_color(theme.border)
            .text_size(px(m::STATUS_FONT_SIZE))
            .text_color(theme.text_secondary)
            .child(panel_toggle(Side::Left, self.left.open, theme))
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_muted)
                    .child(sample::COMPILE),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .children(self.notice.clone()),
            )
            .children(
                counts
                    .into_iter()
                    .flatten()
                    .map(|c| div().flex_none().child(c)),
            )
            .child(div().flex_none().child(sample::LANGUAGE))
            .children(zoom.map(|z| div().flex_none().child(z)))
            .child(panel_toggle(Side::Right, self.right.open, theme))
    }
}
