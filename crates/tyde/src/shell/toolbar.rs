//! The toolbar: the app mark, the folder and where the caret is, the mode switch, and
//! the two buttons at the right; under it, outside a TyDE project, the offer to set one up.

use super::inspector::offer_button;
use super::Shell;
use crate::actions;
use crate::session::Mode;
use crate::theme::{metrics as m, Theme};
use crate::ui::{primary_button, segment, segment_track};
use gpui::{div, prelude::*, px, ClickEvent, Context, FontWeight, SharedString};
use tyde_project::PlainReason;

/// How much of a heading or block the breadcrumb keeps.
const CRUMB_CHARS: usize = 32;

/// `text` cut to `max` characters with `…`.
fn crumb(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let cut: String = text.chars().take(max - 1).collect();
    format!("{}…", cut.trim_end())
}

impl Shell {
    /// The file's place in the folder, and in Flow and Page the caret's place in the
    /// document after it: the headings above the caret's block, then the block.
    fn breadcrumb(&self, cx: &gpui::App) -> Option<SharedString> {
        let file = self.open(cx)?;
        let mut trail = self.relative_path(file.read(cx).path());
        if self.mode(cx) != Mode::Source {
            let items = &self.panels.outline;
            if let Some(ix) = self.panels.item {
                let path = tyde_flow::heading_path(items, ix);
                for &h in &path {
                    trail.push_str(" › ");
                    trail.push_str(&crumb(&items[h].label, CRUMB_CHARS));
                }
                let item = &items[ix];
                // The block itself only while the caret is in it, as the outline marks it.
                if item.level.is_none() && self.panels.inside {
                    // `callout · Calibration` reads as `Calibration` after the headings.
                    let label = item
                        .label
                        .split_once(" · ")
                        .map_or(item.label.as_str(), |(_, rest)| rest);
                    trail.push_str(" › ");
                    trail.push_str(&crumb(label, CRUMB_CHARS));
                }
            }
        }
        Some(trail.into())
    }

    /// The band under the toolbar outside a TyDE project: what is off, and the offer to set
    /// the folder up as one (the mockup's Source view). Put away with "Not now".
    pub(super) fn render_project_offer(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let ws = self.workspace.read(cx);
        if ws.project().is_some() || self.panels.offer_dismissed || ws.open_file().is_none() {
            return None;
        }
        let text = match ws.plain_reason() {
            Some(reason @ (PlainReason::InvalidManifest(_) | PlainReason::MissingMain(_))) => {
                format!("Not a usable TyDE project: {reason}. Flow view and the Inspector are off.")
            }
            _ => "This folder is not a TyDE project, so Flow view and the Inspector are off. \
                  Source and Page work on any Typst file."
                .to_string(),
        };
        let can_adopt = matches!(ws.plain_reason(), None | Some(PlainReason::NoManifest));
        let muted = theme.text_muted;
        let text_color = theme.text;
        Some(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(16.))
                .px(px(m::OFFER_BAND_PAD_X))
                .py(px(m::OFFER_BAND_PAD_Y))
                .bg(theme.accent_wash)
                .border_b_1()
                .border_color(theme.accent_wash_border)
                .child(div().flex_1().min_w_0().child(text))
                .children(can_adopt.then(|| {
                    offer_button("set-up-project", theme).on_click(
                        cx.listener(|this, _: &ClickEvent, _, cx| this.set_up_project(cx)),
                    )
                }))
                .child(
                    div()
                        .id("dismiss-project-offer")
                        .flex_none()
                        .text_color(muted)
                        .cursor_pointer()
                        .hover(move |s| s.text_color(text_color))
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.panels.offer_dismissed = true;
                            cx.notify();
                        }))
                        .child("Not now"),
                ),
        )
    }

    pub(super) fn render_toolbar(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let mark = div()
            .size(px(m::APP_MARK))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(m::APP_MARK_RADIUS))
            .bg(theme.accent)
            .text_color(theme.on_accent)
            .font_family(theme.serif_font.clone())
            .text_size(px(m::APP_MARK_FONT_SIZE))
            .font_weight(FontWeight::SEMIBOLD)
            .italic()
            .child("Ty");

        let identity = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(m::TOOLBAR_GROUP_GAP))
            .child(mark)
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.project_name.clone()),
            )
            .children(self.breadcrumb(cx).map(|crumb| {
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(theme.text_muted)
                    .child(crumb)
            }));

        let current = self.mode(cx);
        let modes = segment_track(theme).children(Mode::ALL.map(|mode| {
            segment(mode.label(), mode.label(), mode == current, theme)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_mode(mode, cx)))
        }));

        let go_to = div()
            .id("go-to-anything")
            .flex_none()
            .flex()
            .items_center()
            .gap(px(m::GOTO_GAP))
            .px(px(m::FIELD_PAD_X))
            .py(px(m::FIELD_PAD_Y))
            .rounded(px(m::BUTTON_RADIUS))
            .border_1()
            .border_color(theme.border)
            .bg(theme.paper)
            .text_color(theme.text_muted)
            .cursor_pointer()
            .on_click(|_, window, cx| window.dispatch_action(Box::new(actions::GoToAnything), cx))
            .child("Go to anything")
            .child(
                div()
                    .font_family(theme.mono_font.clone())
                    .text_size(px(m::UI_MONO_SMALL))
                    .child("Ctrl P"),
            );

        let export = primary_button("export-pdf", "Export PDF", theme)
            .on_click(|_, window, cx| window.dispatch_action(Box::new(actions::ExportPdf), cx));

        div()
            .flex_none()
            .h(px(m::TOOLBAR_HEIGHT))
            .flex()
            .items_center()
            .gap(px(m::TOOLBAR_GAP))
            .px(px(m::TOOLBAR_PAD_X))
            .bg(theme.chrome)
            .border_b_1()
            .border_color(theme.border)
            .child(identity)
            .child(modes)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(m::TOOLBAR_GROUP_GAP))
                    .child(go_to)
                    .child(export),
            )
    }
}
