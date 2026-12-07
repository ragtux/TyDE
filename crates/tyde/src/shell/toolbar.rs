//! The toolbar: the app mark, the folder and where the caret is, the mode switch, and
//! the two buttons at the right.

use super::Shell;
use crate::actions;
use crate::placeholder;
use crate::session::Mode;
use crate::theme::{metrics as m, Theme};
use crate::ui::{primary_button, segment, segment_track};
use gpui::{div, prelude::*, px, ClickEvent, Context, FontWeight, SharedString};

impl Shell {
    /// The file's place in the folder, and in Flow and Page the caret's place in the
    /// document after it (that part is sample content until a view has a caret).
    fn breadcrumb(&self) -> Option<SharedString> {
        let document = self.document.as_ref()?;
        let mut crumb = self.relative_path(&document.path);
        if self.mode != Mode::Source {
            for part in placeholder::BREADCRUMB_TRAIL {
                crumb.push_str(" › ");
                crumb.push_str(part);
            }
        }
        Some(crumb.into())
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
            .children(self.breadcrumb().map(|crumb| {
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(theme.text_muted)
                    .child(crumb)
            }));

        let modes = segment_track(theme).children(Mode::ALL.map(|mode| {
            segment(mode.label(), mode.label(), mode == self.mode, theme)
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
