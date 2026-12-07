//! Leaving with unsaved edits: Ctrl+Q and closing the window ask first when a buffer opened in
//! this window is dirty, in a band under the toolbar (the place of the "Set up as project"
//! offer): the files, then Save all, Discard, Cancel. Escape is Cancel.
//!
//! Also the window's return to the front: the disk is checked for files changed by other
//! programs (`Workspace::check_disk`).

use super::Shell;
use crate::actions;
use crate::theme::{metrics as m, Theme};
use crate::ui::primary_button;
use gpui::{
    div, prelude::*, px, ClickEvent, Context, FontWeight, KeyDownEvent, SharedString, Window,
};

/// What the user asked for when the guard came up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Leaving {
    /// Ctrl+Q: the app quits.
    Quit,
    /// The window's close button: the window goes (the app with it, as the last one).
    Close,
}

impl Shell {
    /// Ctrl+Q: quits, or asks first when there are unsaved edits.
    pub(super) fn quit(&mut self, _: &actions::Quit, _: &mut Window, cx: &mut Context<Self>) {
        if self.may_leave(Leaving::Quit, cx) {
            cx.quit();
        }
    }

    /// The window is asked to close: true lets it. Otherwise the guard shows.
    pub(super) fn should_close(&mut self, cx: &mut Context<Self>) -> bool {
        self.may_leave(Leaving::Close, cx)
    }

    /// True when nothing is unsaved; else shows the guard and says no.
    fn may_leave(&mut self, leaving: Leaving, cx: &mut Context<Self>) -> bool {
        // A value typed into an Inspector field and not yet committed counts as an edit.
        self.commit_fields(cx);
        if self.workspace.read(cx).dirty_files(cx).is_empty() {
            return true;
        }
        self.leaving = Some(leaving);
        cx.notify();
        false
    }

    /// Saves every dirty buffer, then leaves; stays (with the error in the status bar) when a
    /// file could not be written.
    fn save_and_leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let saved = self.workspace.update(cx, |ws, cx| ws.save_all(cx));
        if saved {
            self.leave(window, cx);
        } else {
            let mode = self.mode(cx);
            self.centre.focus(mode, window, cx);
            cx.notify();
        }
    }

    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.leaving.take() {
            Some(Leaving::Quit) | None => cx.quit(),
            Some(Leaving::Close) => window.remove_window(),
        }
    }

    /// Escape anywhere in the window while the guard is up: Cancel.
    pub(super) fn guard_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.leaving.is_some() && event.keystroke.key == "escape" {
            cx.stop_propagation();
            self.cancel_leaving(window, cx);
        }
    }

    /// The guard goes; the keyboard goes back to the centre (a click on the band took it).
    fn cancel_leaving(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leaving = None;
        let mode = self.mode(cx);
        self.centre.focus(mode, window, cx);
        cx.notify();
    }

    /// The window came back to the front: look for files changed on disk meanwhile.
    pub(super) fn check_disk(&mut self, cx: &mut Context<Self>) {
        let changed = self.workspace.update(cx, |ws, cx| ws.check_disk(cx));
        if !changed.is_empty() {
            // Outlines read from disk, and the folder's listing, may be stale.
            self.panels.refresh();
            self.files.refresh();
        }
        cx.notify();
    }

    pub(super) fn check_disk_action(
        &mut self,
        _: &actions::CheckDisk,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.check_disk(cx);
    }

    /// The band asking what to do with unsaved edits, while it is up.
    pub(super) fn render_close_guard(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let leaving = self.leaving?;
        let names: Vec<String> = self
            .workspace
            .read(cx)
            .dirty_files(cx)
            .iter()
            .map(|f| f.read(cx).file_name())
            .collect();
        let what = match names.as_slice() {
            [] => "Nothing is unsaved any more.".to_string(),
            [one] => format!("{one} has unsaved changes."),
            [rest @ .., last] => format!("{} and {last} have unsaved changes.", rest.join(", ")),
        };
        let verb = match leaving {
            Leaving::Quit => "quitting",
            Leaving::Close => "closing",
        };
        let muted = theme.text_muted;
        let text_color = theme.text;
        let hover = theme.hover;
        let button = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .flex_none()
                .px(px(12.))
                .py(px(5.))
                .rounded(px(m::BUTTON_RADIUS))
                .border_1()
                .border_color(theme.border)
                .bg(theme.paper)
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .child(label)
        };
        Some(
            div()
                .id("close-guard")
                .flex_none()
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(m::OFFER_BAND_PAD_X))
                .py(px(m::OFFER_BAND_PAD_Y))
                .bg(theme.paper)
                .border_b_1()
                .border_color(theme.border)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .gap(px(6.))
                        .items_baseline()
                        .child(
                            div()
                                .flex_none()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.warning)
                                .child(SharedString::from(format!("Before {verb}:"))),
                        )
                        .child(div().min_w_0().truncate().child(what)),
                )
                .child(
                    primary_button("guard-save-all", "Save all", theme).on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| this.save_and_leave(window, cx),
                    )),
                )
                .child(button("guard-discard", "Discard").on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.leave(window, cx)),
                ))
                .child(
                    div()
                        .id("guard-cancel")
                        .flex_none()
                        .text_color(muted)
                        .cursor_pointer()
                        .hover(move |s| s.text_color(text_color))
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.cancel_leaving(window, cx)
                        }))
                        .child("Cancel"),
                ),
        )
    }
}
