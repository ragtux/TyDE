//! The status bar: the compile state at the left, the last notice, then the open file's
//! state (unsaved, where the caret is, its words), and a toggle for each side panel at the
//! two ends. The zoom, and where in the document a typeset view is (`Page 7 of 42`, which
//! takes the place of the caret's line and column there, as in the mockups), are the centre
//! view's to say.

use super::{Shell, Side};
use crate::actions;
use crate::model::OpenFile;
use crate::session::{count_words, is_typst, plural, CompileStatus};
use crate::theme::{metrics as m, Theme};
use gpui::{
    div, prelude::*, px, Action, Context, Div, Entity, FontWeight, SharedString, Stateful, Task,
};
use std::path::PathBuf;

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

/// A text this long has its words counted off the UI thread.
const LONG: usize = 128 * 1024;

/// The open file's word count, as last counted.
#[derive(Default)]
pub(super) struct Words {
    /// The file, the buffer revision counted, and the count.
    counted: Option<(PathBuf, u64, usize)>,
    /// A count running off the UI thread, of this file.
    counting: Option<(PathBuf, Task<()>)>,
}

impl Shell {
    /// The open file's words: counted here for a short text; for a long one counted off the UI
    /// thread, showing the last count of the same file meanwhile, so a keystroke does not wait
    /// for a count of the whole text.
    fn words(&mut self, file: &Entity<OpenFile>, cx: &mut Context<Self>) -> Option<usize> {
        let (path, revision, long) = {
            let f = file.read(cx);
            (
                f.path().to_path_buf(),
                f.revision(),
                f.buffer().len() > LONG,
            )
        };
        let last = match &self.words.counted {
            Some((p, r, n)) if *p == path && *r == revision => return Some(*n),
            Some((p, _, n)) if *p == path => Some(*n),
            _ => None,
        };
        if !long {
            let n = file.read(cx).words();
            self.words.counted = Some((path, revision, n));
            return Some(n);
        }
        // One count at a time; the next starts when it lands, if the text moved on.
        let pending = self
            .words
            .counting
            .as_ref()
            .is_some_and(|(p, _)| *p == path);
        if !pending {
            let source = file.read(cx).source().clone();
            let job = cx.background_spawn(async move { count_words(source.text()) });
            let counted_path = path.clone();
            let task = cx.spawn(async move |this, cx| {
                let n = job.await;
                let _ = this.update(cx, |this, cx| {
                    this.words.counting = None;
                    this.words.counted = Some((counted_path, revision, n));
                    cx.notify();
                });
            });
            self.words.counting = Some((path, task));
        }
        last
    }

    pub(super) fn render_status_bar(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let status = self.workspace.read(cx).compile_status();
        let status_color = match &status {
            CompileStatus::Compiled { .. } => theme.success,
            CompileStatus::Problems { errors: 0, .. } => theme.warning,
            CompileStatus::Problems { .. } => theme.danger,
            _ => theme.text_muted,
        };
        // The open file: unsaved, where the caret is, how many words.
        let words = self.open(cx).and_then(|file| self.words(&file, cx));
        let file = self.open(cx).map(|file| {
            let file = file.read(cx);
            let (line, column) = file.caret_line_column();
            (
                file.is_dirty().then_some("Unsaved"),
                SharedString::from(format!("Ln {line}, Col {column}")),
                words.map(|n| SharedString::from(plural(n, "word"))),
            )
        });
        let zoom = self.centre.zoom_label(self.mode(cx), cx);
        let position = self.centre.position_label(self.mode(cx), cx);
        // The open file's language.
        let language = self.open(cx).map(|file| {
            let path = file.read(cx).path().to_path_buf();
            if is_typst(&path) {
                SharedString::from("Typst")
            } else {
                SharedString::from("Plain text")
            }
        });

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
                    .text_color(status_color)
                    .child(SharedString::from(status.label())),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .children(self.notice.clone()),
            )
            .children(file.map(|(unsaved, caret, words)| {
                div()
                    .flex_none()
                    .flex()
                    .gap(px(m::STATUS_GAP))
                    .children(unsaved.map(|u| div().text_color(theme.syntax_param).child(u)))
                    .child(position.clone().unwrap_or(caret))
                    .children(words)
            }))
            .children(language.map(|l| div().flex_none().child(l)))
            .children(zoom.map(|z| div().flex_none().child(z)))
            .child(panel_toggle(Side::Right, self.right.open, theme))
    }
}
