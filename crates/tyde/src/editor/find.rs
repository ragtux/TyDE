//! Find in the file: a bar at the editor's top right with a one-line editor for the query,
//! every match highlighted, Enter / Shift+Enter (F3 / Shift+F3) to step, Escape to close.
//!
//! Matching is plain text with smart case: case-insensitive unless the query has a
//! capital letter.

use super::{Editor, EditorEvent, EditorOptions, Height};
use crate::theme::{metrics as m, Theme};
use gpui::{div, prelude::*, px, AnyElement, Context, Entity, SharedString, Subscription, Window};
use std::ops::Range;
use tyde_text::Selection;

/// More matches than this are not looked for.
const MAX_MATCHES: usize = 10_000;

pub(super) struct Find {
    pub field: Entity<Editor>,
    query: String,
    matches: Vec<Range<usize>>,
    current: Option<usize>,
    /// The buffer revision the matches were found at; `None` when stale.
    revision: Option<u64>,
    _events: Subscription,
}

impl Find {
    pub fn current_range(&self) -> Option<Range<usize>> {
        self.matches.get(self.current?).cloned()
    }

    /// The matches overlapping `range`.
    pub fn matches_in(&self, range: Range<usize>) -> impl Iterator<Item = Range<usize>> + '_ {
        let first = self.matches.partition_point(|m| m.end < range.start);
        self.matches[first..]
            .iter()
            .take_while(move |m| m.start <= range.end)
            .cloned()
    }
}

/// Every occurrence of `query` in `text`, without overlaps; smart case.
pub fn find_all(text: &str, query: &str) -> Vec<Range<usize>> {
    if query.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    if query.chars().any(char::is_uppercase) {
        let mut at = 0;
        while let Some(i) = text[at..].find(query) {
            out.push(at + i..at + i + query.len());
            at += i + query.len();
            if out.len() >= MAX_MATCHES {
                break;
            }
        }
        return out;
    }
    // Case-insensitive, char by char, so offsets stay in the original text.
    let needle: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
    let fold = |c: char| c.to_lowercase();
    let starts: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    let mut i = 0;
    while i < starts.len() {
        let mut chars = text[starts[i]..].chars().flat_map(fold);
        let mut matched = true;
        for n in &needle {
            if chars.next() != Some(*n) {
                matched = false;
                break;
            }
        }
        if matched {
            // The end: as many source chars as it took to produce the needle.
            let mut produced = 0;
            let mut end = starts[i];
            for c in text[starts[i]..].chars() {
                if produced >= needle.len() {
                    break;
                }
                produced += fold(c).count();
                end += c.len_utf8();
            }
            out.push(starts[i]..end);
            if out.len() >= MAX_MATCHES {
                break;
            }
            while i < starts.len() && starts[i] < end {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

impl Editor {
    /// Opens the find bar (or goes back to it), the selection as the query.
    pub(super) fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = {
            let sel = self.cursor.selection();
            let text = self.buffer(cx).slice(sel.range()).into_owned();
            (!sel.is_empty() && !text.contains('\n')).then_some(text)
        };
        if self.find.is_none() {
            let field = cx.new(|cx| {
                let mut field = Editor::with_text("", EditorOptions::single_line(), cx);
                field.options.placeholder = Some("Find".into());
                field
            });
            let events = cx.subscribe_in(&field, window, |e, _, event, window, cx| match event {
                EditorEvent::Changed => e.query_changed(cx),
                EditorEvent::Submit { shift } => e.find_step(!shift, cx),
                EditorEvent::Cancel => e.close_find(window, cx),
                _ => {}
            });
            self.find = Some(Find {
                field,
                query: String::new(),
                matches: Vec::new(),
                current: None,
                revision: None,
                _events: events,
            });
        }
        let Some(find) = &self.find else {
            return;
        };
        let field = find.field.clone();
        field.update(cx, |f, cx| {
            if let Some(text) = &selected {
                f.set_text(text, cx);
            }
            f.select_all(cx);
        });
        let handle = field.read(cx).focus.clone();
        handle.focus(window, cx);
        self.query_changed(cx);
    }

    pub(super) fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find = None;
        self.focus(window, cx);
        cx.notify();
    }

    /// The text changed: the matches are found again when next needed.
    pub(super) fn find_stale(&mut self) {
        if let Some(find) = &mut self.find {
            find.revision = None;
        }
    }

    pub(super) fn find_reset(&mut self) {
        self.find = None;
    }

    /// Finds the matches again if the text or the query changed.
    fn refresh_matches(&mut self, cx: &mut Context<Self>) {
        let revision = self.buffer(cx).revision();
        let Some(find) = &self.find else {
            return;
        };
        let query = find.field.read(cx).text(cx);
        if find.revision == Some(revision) && find.query == query {
            return;
        }
        let matches = find_all(&self.buffer(cx).text(), &query);
        if let Some(find) = &mut self.find {
            find.matches = matches;
            find.query = query;
            find.revision = Some(revision);
            find.current = None;
        }
    }

    fn query_changed(&mut self, cx: &mut Context<Self>) {
        self.refresh_matches(cx);
        // Incremental: the first match from where the selection starts.
        let from = self.cursor.selection().start();
        self.select_match(
            |matches| {
                matches
                    .iter()
                    .position(|m| m.start >= from)
                    .or((!matches.is_empty()).then_some(0))
            },
            cx,
        );
    }

    /// The next (or previous) match from the caret, wrapping around.
    pub(super) fn find_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.refresh_matches(cx);
        let sel = self.cursor.selection();
        self.select_match(
            |matches| {
                if matches.is_empty() {
                    return None;
                }
                Some(if forward {
                    matches
                        .iter()
                        .position(|m| m.start >= sel.end() && m.start != sel.start())
                        .unwrap_or(0)
                } else {
                    matches
                        .iter()
                        .rposition(|m| m.end <= sel.start())
                        .unwrap_or(matches.len() - 1)
                })
            },
            cx,
        );
    }

    fn select_match(
        &mut self,
        pick: impl FnOnce(&[Range<usize>]) -> Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let Some(find) = &mut self.find else {
            return;
        };
        find.current = pick(&find.matches);
        if let Some(range) = find.current_range() {
            self.run(cx, |c, b| {
                c.set_selection(b, Selection::new(range.start, range.end))
            });
        }
        cx.notify();
    }

    pub(super) fn render_find_bar(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.options.height != Height::Fill {
            return None;
        }
        self.refresh_matches(cx);
        let find = self.find.as_ref()?;
        let count: SharedString = match (find.matches.len(), find.current) {
            (0, _) if find.query.is_empty() => "".into(),
            (0, _) => "No results".into(),
            (n, Some(i)) => format!("{} of {n}", i + 1).into(),
            (n, None) => format!("{n} found").into(),
        };
        let button = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .flex_none()
                .px(px(6.))
                .py(px(1.))
                .rounded(px(4.))
                .text_color(theme.text_secondary)
                .hover(|d| d.bg(theme.hover))
                .cursor_pointer()
                .child(label)
        };
        Some(
            div()
                .absolute()
                .top(px(m::EDITOR_FIND_INSET))
                .right(px(m::EDITOR_FIND_INSET + m::EDITOR_SCROLLBAR_WIDTH))
                .flex()
                .items_center()
                .gap(px(6.))
                .pl(px(10.))
                .pr(px(4.))
                .py(px(4.))
                .bg(theme.paper)
                .border_1()
                .border_color(theme.border)
                .rounded(px(m::BUTTON_RADIUS))
                .shadow(vec![gpui::BoxShadow {
                    color: theme.page_shadow_far,
                    offset: gpui::point(px(0.), px(4.)),
                    blur_radius: px(12.),
                    spread_radius: px(0.),
                }])
                .font_family(theme.ui_font.clone())
                .text_size(px(m::STATUS_FONT_SIZE))
                .child(
                    div()
                        .w(px(m::EDITOR_FIND_FIELD_WIDTH))
                        .font_family(theme.mono_font.clone())
                        .child(find.field.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .min_w(px(64.))
                        .text_color(theme.text_muted)
                        .child(count),
                )
                .child(
                    button("find-previous", "↑")
                        .on_click(cx.listener(|e, _, _, cx| e.find_step(false, cx))),
                )
                .child(
                    button("find-next", "↓")
                        .on_click(cx.listener(|e, _, _, cx| e.find_step(true, cx))),
                )
                .child(
                    button("find-close", "✕")
                        .on_click(cx.listener(|e, _, window, cx| e.close_find(window, cx))),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::find_all;

    #[test]
    fn matches_with_smart_case() {
        let text = "Drift, drift and DRIFT; adrift.";
        assert_eq!(find_all(text, "drift"), vec![0..5, 7..12, 17..22, 25..30]);
        assert_eq!(find_all(text, "Drift"), vec![0..5]);
        assert_eq!(find_all(text, ""), Vec::<std::ops::Range<usize>>::new());
        // No overlaps.
        assert_eq!(find_all("aaaa", "aa"), vec![0..2, 2..4]);
        // Offsets stay in the original text past wide characters.
        assert_eq!(find_all("Ünïcode ünï", "ünï"), vec![0..5, 10..15]);
    }
}
