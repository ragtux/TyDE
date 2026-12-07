//! The editor's element: it lays out the rows in view, paints them with the selection, the
//! caret, the gutter and the squiggles, and takes the mouse and the input method.
//!
//! Geometry. A visual *row* is a slice of one buffer line (the whole line without soft
//! wrap); rows are numbered from the window's first line, each `line_height` tall. Row
//! `r`'s top is `row0_top + r * line_height`. Display column 0 of every row is at
//! `text_x0 - scroll_x` (sideways scroll happens only without soft wrap).

use super::layout::{self, gutter_digits, row_of, row_range, RowText};
use super::{style, Drag, Editor, EditorEvent, Height, Text};
use crate::theme::{metrics as m, Theme};
use gpui::{
    fill, point, px, quad, relative, size, App, AvailableSpace, BorderStyle, Bounds, ContentMask,
    CursorStyle, DispatchPhase, Element, ElementId, ElementInputHandler, Entity, Font,
    GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId, IntoElement, LayoutId,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point,
    ScrollWheelEvent, ShapedLine, SharedString, Style, TextAlign, TextRun, UnderlineStyle, Window,
};
use std::ops::Range;
use std::time::Duration;
use tyde_engine::Level;
use tyde_text::wrap::{row_starts, segment, text_columns};
use tyde_text::{Buffer, Selection};

/// A row as last laid out.
pub(super) struct ShownRow {
    pub row: usize,
    pub line: usize,
    /// The row's bytes in the buffer.
    pub range: Range<usize>,
    pub text: RowText,
    pub shaped: ShapedLine,
    /// The line's last row (its line break, if any, comes after it).
    pub last: bool,
    /// The line's first row (it carries the line number).
    pub first: bool,
}

/// The last layout: what the mouse, the motions and the input method measure against.
pub(super) struct Shown {
    pub bounds: Bounds<Pixels>,
    /// Display column 0, before any sideways scroll.
    pub text_x0: Pixels,
    /// Where text is drawn (and clipped to).
    pub text_bounds: Bounds<Pixels>,
    pub line_height: Pixels,
    pub cols: usize,
    /// Rows that fit in the view (a page).
    pub page_rows: usize,
    pub rows: Vec<ShownRow>,
    /// The caret's row, in window coordinates.
    pub caret: Option<Bounds<Pixels>>,
}

/// The editor's font, sizes and tab width.
pub(super) struct Metrics {
    pub font: Font,
    pub font_size: Pixels,
    pub line_height: Pixels,
    pub char_width: Pixels,
    pub tab: usize,
}

/// Horizontal geometry for an editor `width` wide.
struct Columns {
    gutter: Pixels,
    /// From the editor's left edge to display column 0.
    text_offset: Pixels,
    text_width: Pixels,
    cols: usize,
}

pub(super) struct EditorElement {
    pub editor: Entity<Editor>,
}

/// What prepaint hands paint.
pub(super) struct Frame {
    hitbox: Hitbox,
    background: Option<Hsla>,
    under: Vec<PaintQuad>,
    rows: Vec<(Point<Pixels>, ShapedLine)>,
    text_clip: Bounds<Pixels>,
    gutter: Vec<(Point<Pixels>, ShapedLine)>,
    over: Vec<PaintQuad>,
    line_height: Pixels,
    reveal: Option<Bounds<Pixels>>,
}

impl IntoElement for EditorElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for EditorElement {
    type RequestLayoutState = ();
    type PrepaintState = Frame;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let options = self.editor.read(cx).options.clone();
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let id = match options.height {
            Height::Fill => {
                style.size.height = relative(1.).into();
                style.flex_grow = 1.;
                style.min_size.height = px(0.).into();
                window.request_layout(style, [], cx)
            }
            Height::SingleLine => {
                style.size.height = px(options.line_height + 2. * options.pad_y).into();
                window.request_layout(style, [], cx)
            }
            Height::Auto => {
                let editor = self.editor.clone();
                window.request_measured_layout(style, move |known, available, window, cx| {
                    let width = known.width.unwrap_or(match available.width {
                        AvailableSpace::Definite(w) => w,
                        _ => px(600.),
                    });
                    let height = editor.update(cx, |e, cx| e.auto_height(width, window, cx));
                    size(width, height)
                })
            }
        };
        (id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let frame = self
            .editor
            .update(cx, |e, cx| e.layout_frame(bounds, hitbox, window, cx));
        // A `list` around an auto-height editor scrolls to the caret by itself.
        if let Some(caret) = frame.reveal {
            window.request_autoscroll(caret);
        }
        frame
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        frame: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.editor.read(cx).focus.clone();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.editor.clone()),
            cx,
        );
        window.set_cursor_style(CursorStyle::IBeam, &frame.hitbox);
        if let Some(bg) = frame.background {
            window.paint_quad(fill(bounds, bg));
        }
        let lh = frame.line_height;
        window.with_content_mask(
            Some(ContentMask {
                bounds: frame.text_clip,
            }),
            |window| {
                for q in frame.under.drain(..) {
                    window.paint_quad(q);
                }
                for (origin, line) in &frame.rows {
                    let _ = line.paint(*origin, lh, TextAlign::Left, None, window, cx);
                }
            },
        );
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for (origin, line) in &frame.gutter {
                let _ = line.paint(*origin, lh, TextAlign::Left, None, window, cx);
            }
            for q in frame.over.drain(..) {
                window.paint_quad(q);
            }
        });
        if let Some(caret) = frame.reveal.take() {
            self.editor
                .update(cx, |_, cx| cx.emit(EditorEvent::Reveal { caret }));
        }
        self.listen(frame, window);
    }
}

impl EditorElement {
    fn listen(&self, frame: &Frame, window: &mut Window) {
        let editor = self.editor.clone();
        let hitbox = frame.hitbox.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble || !hitbox.is_hovered(window) {
                return;
            }
            match event.button {
                MouseButton::Left => {
                    cx.stop_propagation();
                    editor.update(cx, |e, cx| e.mouse_down(event, window, cx));
                }
                MouseButton::Middle => {
                    cx.stop_propagation();
                    editor.update(cx, |e, cx| e.middle_click(event.position, window, cx));
                }
                _ => {}
            }
        });
        let editor = self.editor.clone();
        let hitbox = frame.hitbox.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            let dragging = editor.read(cx).drag.is_some();
            if dragging && event.pressed_button == Some(MouseButton::Left) {
                editor.update(cx, |e, cx| e.mouse_drag(event.position, window, cx));
            } else if event.pressed_button.is_none() {
                let over = hitbox.is_hovered(window);
                editor.update(cx, |e, cx| e.hover_at(event.position, over, window, cx));
            }
        });
        let editor = self.editor.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                editor.update(cx, |e, cx| e.mouse_up(cx));
            }
        });
        let editor = self.editor.clone();
        let hitbox = frame.hitbox.clone();
        let lh = frame.line_height;
        window.on_mouse_event(move |event: &ScrollWheelEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble || !hitbox.should_handle_scroll(window) {
                return;
            }
            let delta = event.delta.pixel_delta(lh);
            let handled = editor.update(cx, |e, cx| e.scroll_by(delta, cx));
            if handled {
                cx.stop_propagation();
            }
        });
    }
}

// ---- layout ------------------------------------------------------------------------------

impl Editor {
    pub(super) fn metrics(&self, window: &Window, cx: &App) -> Metrics {
        let theme = cx.global::<Theme>();
        let mut font = gpui::font(theme.mono_font.clone());
        // Source shows every mark as typed: no `==` or `->` drawn as one glyph.
        font.features = gpui::FontFeatures::disable_ligatures();
        let font_size = px(self.options.font_size);
        let font_id = window.text_system().resolve_font(&font);
        let char_width = window
            .text_system()
            .em_advance(font_id, font_size)
            .unwrap_or(font_size * 0.6);
        Metrics {
            font,
            font_size,
            line_height: px(self.options.line_height),
            char_width,
            tab: self.buffer(cx).indent.width.max(1),
        }
    }

    fn columns(&self, width: Pixels, m: &Metrics, cx: &App) -> Columns {
        let o = &self.options;
        let gutter = if o.gutter {
            m.char_width * gutter_digits(self.buffer(cx).line_count()) as f32
        } else {
            px(0.)
        };
        let gap = if o.gutter {
            px(m::SOURCE_GUTTER_GAP)
        } else {
            px(0.)
        };
        let text_offset = px(o.pad_x) + gutter + gap;
        let scrollbar = if o.height == Height::Fill {
            px(m::EDITOR_SCROLLBAR_WIDTH)
        } else {
            px(0.)
        };
        let text_width = (width - text_offset - px(o.pad_x) - scrollbar).max(m.char_width * 8.);
        let cols = if o.soft_wrap && o.height != Height::SingleLine {
            ((text_width / m.char_width).floor() as usize).max(8)
        } else {
            0
        };
        Columns {
            gutter,
            text_offset,
            text_width,
            cols,
        }
    }

    /// Brings the wrap map up to the buffer at `cols` columns.
    fn sync_wrap_at(&mut self, cols: usize, tab: usize, cx: &App) {
        let Editor {
            text, cursor, wrap, ..
        } = self;
        let buffer: &Buffer = match text {
            Text::File(file) => file.read(cx).buffer(),
            Text::Own(buffer) => buffer,
        };
        cursor.sync(buffer);
        wrap.sync(buffer, cursor.bounds(buffer), cols, tab);
    }

    /// Brings the wrap map up to the buffer at the width last laid out.
    pub(super) fn sync_wrap(&mut self, cx: &App) {
        let cols = self.shown.as_ref().map_or(0, |s| s.cols);
        let tab = self.buffer(cx).indent.width.max(1);
        self.sync_wrap_at(cols, tab, cx);
    }

    /// The height of an auto-height editor `width` wide.
    fn auto_height(
        &mut self,
        width: Pixels,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) -> Pixels {
        let m = self.metrics(window, cx);
        let c = self.columns(width, &m, cx);
        self.sync_wrap_at(c.cols, m.tab, cx);
        m.line_height * self.wrap.row_count().max(1) as f32 + px(2. * self.options.pad_y)
    }

    /// The top of row 0 in window coordinates, with the current scroll.
    fn row0_top(&self, bounds: Bounds<Pixels>, line_height: Pixels) -> Pixels {
        match self.options.height {
            Height::Fill => bounds.top() + px(self.options.pad_y - self.scroll_y),
            Height::Auto => bounds.top() + px(self.options.pad_y),
            Height::SingleLine => bounds.top() + (bounds.size.height - line_height) / 2.,
        }
    }

    /// Visual row `row`: its line, bytes, text as drawn, and whether it ends its line.
    fn row_info(
        &self,
        buffer: &Buffer,
        row: usize,
        cols: usize,
        tab: usize,
    ) -> (usize, Range<usize>, RowText, bool, bool) {
        let bounds = self.cursor.bounds(buffer);
        let (line, k) = self.wrap.line_at(row);
        let starts = row_starts(buffer, line, &bounds, cols, tab);
        let seg = segment(buffer, line, &bounds);
        let k = k.min(starts.len() - 1);
        let range = row_range(&starts, k, seg.end);
        let text = row_text(buffer, line, &range, tab);
        (line, range, text, k + 1 == starts.len(), k == 0)
    }

    /// The visual row holding `offset` and the caret's x there from display column 0.
    pub(super) fn row_x(&self, offset: usize, window: &mut Window, cx: &App) -> (usize, Pixels) {
        let buffer = self.buffer(cx);
        let m = self.metrics(window, cx);
        let cols = self.shown.as_ref().map_or(0, |s| s.cols);
        let bounds = self.cursor.bounds(buffer);
        let lines = self.wrap.lines();
        let line = buffer
            .line_of(offset)
            .clamp(lines.start, lines.end.saturating_sub(1).max(lines.start));
        let starts = row_starts(buffer, line, &bounds, cols, m.tab);
        let k = row_of(&starts, offset);
        let row = self.wrap.top(line) + k;
        let range = row_range(&starts, k, segment(buffer, line, &bounds).end);
        let at = offset.clamp(range.start, range.end) - range.start;
        if let Some(r) = self.shown_row(row) {
            return (row, r.shaped.x_for_index(r.text.to_display(at)));
        }
        let text = row_text(buffer, line, &range, m.tab);
        let shaped = shape_plain(&text.text, &m, window);
        (row, shaped.x_for_index(text.to_display(at)))
    }

    fn shown_row(&self, row: usize) -> Option<&ShownRow> {
        let shown = self.shown.as_ref()?;
        let first = shown.rows.first()?.row;
        shown
            .rows
            .get(row.checked_sub(first)?)
            .filter(|r| r.row == row)
    }

    /// The offset nearest `x` (from display column 0) on visual row `row`.
    pub(super) fn offset_in_row(
        &self,
        row: usize,
        x: Pixels,
        window: &mut Window,
        cx: &App,
    ) -> usize {
        let buffer = self.buffer(cx);
        let m = self.metrics(window, cx);
        let cols = self.shown.as_ref().map_or(0, |s| s.cols);
        let row = row.min(self.wrap.row_count().saturating_sub(1));
        let (range, index, last) = match self.shown_row(row) {
            Some(r) => (
                r.range.clone(),
                r.text.to_byte(r.shaped.closest_index_for_x(x)),
                r.last,
            ),
            None => {
                let (_, range, text, last, _) = self.row_info(buffer, row, cols, m.tab);
                let shaped = shape_plain(&text.text, &m, window);
                (range, text.to_byte(shaped.closest_index_for_x(x)), last)
            }
        };
        let mut offset = snap(buffer, (range.start + index).min(range.end));
        // Past the end of a wrapped row: before its last character, not at the next row's
        // start.
        if !last && offset == range.end && range.end > range.start {
            offset = buffer.prev_grapheme(offset);
        }
        offset
    }

    /// The offset under a window position (clamped to the rows).
    pub(super) fn offset_at(
        &self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &App,
    ) -> usize {
        let Some(shown) = &self.shown else {
            return self.cursor.head();
        };
        let lh = shown.line_height;
        let top = self.row0_top(shown.bounds, lh);
        let rows = self.wrap.row_count().max(1);
        let row = ((position.y - top) / lh)
            .floor()
            .clamp(0., (rows - 1) as f32) as usize;
        let x = position.x - (shown.text_x0 - px(self.scroll_x));
        self.offset_in_row(row, x, window, cx)
    }

    /// Lays out the rows in view and everything painted with them.
    fn layout_frame(
        &mut self,
        bounds: Bounds<Pixels>,
        hitbox: Hitbox,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) -> Frame {
        let theme = Theme::get(cx);
        let syntax = style::syntax_theme(&theme);
        let m = self.metrics(window, cx);
        let o = self.options.clone();
        let lh = m.line_height;
        let c = self.columns(bounds.size.width, &m, cx);
        self.sync_wrap_at(c.cols, m.tab, cx);
        let focused = self.focus.is_focused(window);

        let text_x0 = bounds.left() + c.text_offset;
        let rows_total = self.wrap.row_count().max(1);
        let content_h = lh * rows_total as f32 + px(2. * o.pad_y);
        let sel = self.cursor.selection();
        let head = sel.head;
        let caret_row = {
            // The caret's row, without shaping: only the row index is needed here.
            let buffer = self.buffer(cx);
            let wb = self.cursor.bounds(buffer);
            let lines = self.wrap.lines();
            let line = buffer
                .line_of(head)
                .clamp(lines.start, lines.end.saturating_sub(1).max(lines.start));
            let starts = row_starts(buffer, line, &wb, c.cols, m.tab);
            self.wrap.top(line) + row_of(&starts, head)
        };

        // ---- vertical scroll and the rows in view ---------------------------------------
        let mut reveal_out = None;
        let visible = match o.height {
            Height::Fill => {
                let view = f32::from(bounds.size.height);
                let lhf = f32::from(lh);
                if self.reveal {
                    let top = o.pad_y + caret_row as f32 * lhf;
                    let margin = lhf * m::EDITOR_SCROLL_MARGIN_ROWS;
                    self.scroll_y =
                        layout::scroll_to_show(self.scroll_y, top, top + lhf, view, margin);
                }
                self.scroll_y = self
                    .scroll_y
                    .clamp(0., layout::max_scroll(f32::from(content_h), view));
                layout::visible_rows(self.scroll_y - o.pad_y, view, lhf, rows_total)
            }
            Height::Auto => {
                let mask = window.content_mask().bounds;
                let top = bounds.top() + px(o.pad_y);
                layout::visible_rows(
                    f32::from(mask.top() - top),
                    f32::from(mask.size.height),
                    f32::from(lh),
                    rows_total,
                )
            }
            Height::SingleLine => 0..1,
        };
        let page_rows = ((f32::from(bounds.size.height) / f32::from(lh)).floor() as usize)
            .saturating_sub(1)
            .max(1);
        let row0_top = self.row0_top(bounds, lh);

        // ---- the rows -------------------------------------------------------------------
        let live = self.live_diagnostics(cx);
        let diagnostics = widen(self.buffer(cx), live);
        let marked = self.marked.clone();
        let (first_line, _) = self.wrap.line_at(visible.start);
        let (last_line, _) = self.wrap.line_at(visible.end.saturating_sub(1));
        {
            let Editor { text, spans, .. } = self;
            if let Text::File(file) = text {
                spans.fill(file.read(cx).source(), first_line..last_line + 1);
            }
        }
        let mut rows: Vec<ShownRow> = Vec::with_capacity(visible.len());
        // Only a file's text is coloured; a field's set stays empty and gives no spans.
        let spans = &self.spans;
        let line_spans = |line: usize| -> &[tyde_highlight::Span] { spans.line(line) };
        {
            let buffer = self.buffer(cx);
            let wb = self.cursor.bounds(buffer);
            let mut row = visible.start;
            let mut line = first_line;
            let mut k = self.wrap.line_at(visible.start).1;
            while row < visible.end && line <= last_line {
                let starts = row_starts(buffer, line, &wb, c.cols, m.tab);
                let seg_end = segment(buffer, line, &wb).end;
                while k < starts.len() && row < visible.end {
                    let range = row_range(&starts, k, seg_end);
                    let text = row_text(buffer, line, &range, m.tab);
                    let runs = runs_for(
                        &range,
                        &text,
                        line_spans(line),
                        &diagnostics,
                        marked.as_ref(),
                        &syntax,
                        &m.font,
                        &theme,
                    );
                    let shaped = window.text_system().shape_line(
                        SharedString::from(text.text.clone()),
                        m.font_size,
                        &runs,
                        None,
                    );
                    rows.push(ShownRow {
                        row,
                        line,
                        range,
                        text,
                        shaped,
                        last: k + 1 == starts.len(),
                        first: k == 0,
                    });
                    k += 1;
                    row += 1;
                }
                k = 0;
                line += 1;
            }
        }

        // ---- sideways scroll ----------------------------------------------------------
        let caret_shown = rows.iter().find(|r| {
            r.range.start <= head && (head < r.range.end || r.last) && r.range.end >= head
        });
        if c.cols == 0 {
            if self.reveal {
                if let Some(r) = caret_shown {
                    let x = f32::from(
                        r.shaped
                            .x_for_index(r.text.to_display(head - r.range.start)),
                    );
                    let margin = f32::from(m.char_width) * 4.;
                    self.scroll_x = layout::scroll_to_show(
                        self.scroll_x,
                        x,
                        x + 2.,
                        f32::from(c.text_width),
                        margin,
                    );
                }
            }
            let widest = rows
                .iter()
                .map(|r| f32::from(r.shaped.width))
                .fold(0., f32::max);
            self.scroll_x = self
                .scroll_x
                .clamp(0., (widest + 2. - f32::from(c.text_width)).max(0.));
        } else {
            self.scroll_x = 0.;
        }
        let text_left = text_x0 - px(self.scroll_x);
        let x_of = |r: &ShownRow, offset: usize| -> Pixels {
            text_left
                + r.shaped.x_for_index(
                    r.text
                        .to_display(offset.clamp(r.range.start, r.range.end) - r.range.start),
                )
        };
        let row_top = |r: &ShownRow| row0_top + lh * r.row as f32;
        let text_right = bounds.right() - px(o.pad_x);

        // ---- under the text -------------------------------------------------------------
        let mut under = Vec::new();
        let caret_line = self.buffer(cx).line_of(head);
        if o.current_line && sel.is_empty() {
            let line_rows: Vec<&ShownRow> = rows.iter().filter(|r| r.line == caret_line).collect();
            if let (Some(a), Some(b)) = (line_rows.first(), line_rows.last()) {
                let top = row_top(a);
                let bottom = row_top(b) + lh;
                under.push(quad(
                    Bounds::from_corners(
                        point(text_x0 - px(m::EDITOR_LINE_BAND_PAD), top),
                        point(text_right, bottom),
                    ),
                    px(0.),
                    theme.accent_wash,
                    px(1.),
                    theme.accent_wash_border,
                    BorderStyle::Solid,
                ));
            }
        }
        // Find matches.
        if let Some(find) = &self.find {
            let first = rows.first().map_or(0, |r| r.range.start);
            let last = rows.last().map_or(0, |r| r.range.end);
            let current = find.current_range();
            for range in find.matches_in(first..last) {
                let color = if Some(&range) == current.as_ref() {
                    theme.find_current()
                } else {
                    theme.find_match()
                };
                for r in &rows {
                    let a = range.start.max(r.range.start);
                    let b = range.end.min(r.range.end);
                    if a < b {
                        under.push(fill(
                            Bounds::from_corners(
                                point(x_of(r, a), row_top(r)),
                                point(x_of(r, b), row_top(r) + lh),
                            ),
                            color,
                        ));
                    }
                }
            }
        }
        // The selection.
        if !sel.is_empty() {
            let (s, e) = (sel.start(), sel.end());
            for r in &rows {
                let a = s.max(r.range.start);
                let b = e.min(r.range.end);
                let newline = r.last && s <= r.range.end && e > r.range.end;
                if a < b || newline {
                    let mut x1 = x_of(r, b.max(a));
                    if newline {
                        x1 += m.char_width * 0.6;
                    }
                    under.push(fill(
                        Bounds::from_corners(
                            point(x_of(r, a.min(b)), row_top(r)),
                            point(x1, row_top(r) + lh),
                        ),
                        theme.accent_selection,
                    ));
                }
            }
        }
        // The bracket pair at the caret.
        if let Some(source) = self.source(cx) {
            if sel.is_empty() {
                if let Some(pair) = tyde_highlight::matching_bracket(source.root(), head) {
                    for range in [pair.open, pair.close] {
                        for r in &rows {
                            if range.start >= r.range.start
                                && range.end <= r.range.end
                                && range.start < range.end
                            {
                                under.push(quad(
                                    Bounds::from_corners(
                                        point(x_of(r, range.start), row_top(r) + px(1.)),
                                        point(x_of(r, range.end), row_top(r) + lh - px(1.)),
                                    ),
                                    px(2.),
                                    theme.accent_selection,
                                    px(1.),
                                    theme.accent_wash_border,
                                    BorderStyle::Solid,
                                ));
                            }
                        }
                    }
                }
            }
        }

        // ---- the text, the placeholder --------------------------------------------------
        let mut painted: Vec<(Point<Pixels>, ShapedLine)> = rows
            .iter()
            .map(|r| (point(text_left, row_top(r)), r.shaped.clone()))
            .collect();
        if self.buffer(cx).is_empty() {
            if let Some(placeholder) = &o.placeholder {
                let mut faint = m.font.clone();
                faint.style = gpui::FontStyle::Normal;
                let run = TextRun {
                    len: placeholder.len(),
                    font: faint,
                    color: theme.text_faint,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let shaped =
                    window
                        .text_system()
                        .shape_line(placeholder.clone(), m.font_size, &[run], None);
                painted.push((point(text_x0, row0_top), shaped));
            }
        }

        // ---- the gutter -----------------------------------------------------------------
        let mut gutter = Vec::new();
        let mut over = Vec::new();
        if o.gutter {
            let error_lines: Vec<(usize, Level)> = {
                let buffer = self.buffer(cx);
                diagnostics
                    .iter()
                    .map(|(range, level)| (buffer.line_of(range.start), *level))
                    .collect()
            };
            let right = bounds.left() + px(o.pad_x) + c.gutter;
            for r in rows.iter().filter(|r| r.first) {
                let number = SharedString::from((r.line + 1).to_string());
                let color = if r.line == caret_line {
                    theme.text_secondary
                } else {
                    theme.text_faint
                };
                let run = TextRun {
                    len: number.len(),
                    font: m.font.clone(),
                    color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let shaped = window
                    .text_system()
                    .shape_line(number, m.font_size, &[run], None);
                gutter.push((point(right - shaped.width, row_top(r)), shaped));
                let level = error_lines
                    .iter()
                    .filter(|(l, _)| *l == r.line)
                    .map(|(_, level)| *level)
                    .min_by_key(|level| *level != Level::Error);
                if let Some(level) = level {
                    let d = px(m::EDITOR_MARKER);
                    let color = if level == Level::Error {
                        theme.danger
                    } else {
                        theme.warning
                    };
                    over.push(
                        fill(
                            Bounds::new(
                                point(
                                    bounds.left() + (px(o.pad_x) - d) / 2.,
                                    row_top(r) + (lh - d) / 2.,
                                ),
                                size(d, d),
                            ),
                            color,
                        )
                        .corner_radii(d / 2.),
                    );
                }
            }
        }

        // ---- the caret ------------------------------------------------------------------
        let mut caret_bounds = None;
        if let Some(r) = caret_shown {
            let x = x_of(r, head);
            caret_bounds = Some(Bounds::new(
                point(x, row_top(r)),
                size(px(m::EDITOR_CARET_WIDTH), lh),
            ));
            if focused && self.caret_visible {
                let h = px(m::EDITOR_CARET_HEIGHT.min(o.line_height));
                over.push(fill(
                    Bounds::new(
                        point(x, row_top(r) + (lh - h) / 2.),
                        size(px(m::EDITOR_CARET_WIDTH), h),
                    ),
                    theme.accent,
                ));
            }
        }

        // ---- the scrollbar --------------------------------------------------------------
        if o.height == Height::Fill {
            let view = f32::from(bounds.size.height);
            let content = f32::from(content_h);
            if content > view + 0.5 {
                let thumb = (view * view / content).max(m::EDITOR_SCROLLBAR_MIN);
                let max = layout::max_scroll(content, view);
                let top = (self.scroll_y / max) * (view - thumb);
                let w = px(m::EDITOR_SCROLLBAR_WIDTH - 2.);
                let mut color = theme.text_faint;
                color.a = 0.35;
                over.push(
                    fill(
                        Bounds::new(
                            point(bounds.right() - w - px(2.), bounds.top() + px(top)),
                            size(w, px(thumb)),
                        ),
                        color,
                    )
                    .corner_radii(w / 2.),
                );
            }
        }

        if self.reveal && o.height == Height::Auto {
            reveal_out = caret_bounds;
        }
        self.reveal = false;
        let text_clip = Bounds::from_corners(
            point(text_x0 - px(m::EDITOR_LINE_BAND_PAD), bounds.top()),
            point(bounds.right(), bounds.bottom()),
        );
        self.shown = Some(Shown {
            bounds,
            text_x0,
            text_bounds: Bounds::from_corners(
                point(text_x0, bounds.top()),
                point(text_right, bounds.bottom()),
            ),
            line_height: lh,
            cols: c.cols,
            page_rows,
            rows,
            caret: caret_bounds,
        });
        Frame {
            hitbox,
            background: o.background.then_some(theme.paper),
            under,
            rows: painted,
            text_clip,
            gutter,
            over,
            line_height: lh,
            reveal: reveal_out,
        }
    }

    // ---- the mouse ---------------------------------------------------------------------

    fn mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        self.focus(window, cx);
        self.hover = None;
        let in_gutter = self.shown.as_ref().is_some_and(|s| {
            self.options.gutter && event.position.x < s.text_x0 - px(m::EDITOR_LINE_BAND_PAD)
        });
        let offset = self.offset_at(event.position, window, cx);
        let shift = event.modifiers.shift;
        let count = if in_gutter { 3 } else { event.click_count };
        match count {
            1 => {
                self.drag = Some(Drag::Char);
                self.run(cx, |c, b| {
                    b.break_undo_group();
                    if shift {
                        c.extend_to(b, offset)
                    } else {
                        c.set_caret(b, offset)
                    }
                });
            }
            2 => {
                let word = self.run(cx, |c, b| c.select_word_at(b, offset));
                self.drag = Some(Drag::Word(word));
            }
            _ => {
                let line = self.buffer(cx).line_of(offset);
                self.drag = Some(Drag::Line(line));
                self.select_lines(line, line, cx);
            }
        }
        self.mouse = Some(event.position);
    }

    /// Selects lines `from` to `to` whole (either order), the head at `to`'s end.
    fn select_lines(&mut self, from: usize, to: usize, cx: &mut gpui::Context<Self>) {
        self.run(cx, |c, b| {
            let whole = |l: usize| {
                let start = b.line_start(l);
                let end = if l + 1 < b.line_count() {
                    b.line_start(l + 1)
                } else {
                    b.len()
                };
                start..end
            };
            let (a, h) = (whole(from), whole(to));
            let sel = if to >= from {
                Selection::new(a.start, h.end)
            } else {
                Selection::new(a.end, h.start)
            };
            c.set_selection(b, sel);
        });
    }

    fn mouse_drag(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        self.mouse = Some(position);
        self.extend_drag(position, window, cx);
        // Past the top or bottom edge: scroll while the button stays down.
        let outside = self.shown.as_ref().is_some_and(|s| {
            self.options.height == Height::Fill
                && (position.y < s.bounds.top() || position.y > s.bounds.bottom())
        });
        if outside && self._autoscroll.is_none() {
            self._autoscroll = Some(cx.spawn_in(window, async move |this, cx| loop {
                cx.background_executor()
                    .timer(Duration::from_millis(m::EDITOR_AUTOSCROLL_MS))
                    .await;
                let go = this.update_in(cx, |e, window, cx| e.autoscroll_step(window, cx));
                if !matches!(go, Ok(true)) {
                    break;
                }
            }));
        }
    }

    fn extend_drag(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let offset = self.offset_at(position, window, cx);
        match self.drag.clone() {
            Some(Drag::Char) => {
                self.run(cx, |c, b| c.extend_to(b, offset));
            }
            Some(Drag::Word(word)) => {
                self.run(cx, |c, b| c.extend_by_word(b, word, offset));
            }
            Some(Drag::Line(from)) => {
                let to = self.buffer(cx).line_of(offset);
                self.select_lines(from, to, cx);
            }
            None => {}
        }
    }

    /// One step of the scroll a drag past the edge makes. False when it is over.
    fn autoscroll_step(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> bool {
        let (Some(position), Some(shown)) = (self.mouse, &self.shown) else {
            self._autoscroll = None;
            return false;
        };
        let bounds = shown.bounds;
        let beyond = if position.y < bounds.top() {
            f32::from(position.y - bounds.top())
        } else if position.y > bounds.bottom() {
            f32::from(position.y - bounds.bottom())
        } else {
            0.
        };
        if self.drag.is_none() || beyond == 0. {
            self._autoscroll = None;
            return false;
        }
        let step = beyond.signum() * (beyond.abs() / 2.).clamp(4., 60.);
        self.scroll_y = (self.scroll_y + step).max(0.);
        self.extend_drag(position, window, cx);
        // `run` asked to reveal the caret; the scroll is this loop's.
        self.reveal = false;
        cx.notify();
        true
    }

    fn mouse_up(&mut self, cx: &mut gpui::Context<Self>) {
        if self.drag.take().is_some() {
            self._autoscroll = None;
            let sel = self.cursor.selection();
            if !sel.is_empty() {
                let text = self.buffer(cx).slice(sel.range()).into_owned();
                cx.write_to_primary(gpui::ClipboardItem::new_string(text));
            }
        }
    }

    /// The Linux primary selection, pasted where the middle button is pressed.
    fn middle_click(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let Some(text) = cx.read_from_primary().and_then(|item| item.text()) else {
            return;
        };
        self.focus(window, cx);
        let offset = self.offset_at(position, window, cx);
        let text = self.field_text(&text);
        self.run(cx, |c, b| {
            c.set_caret(b, offset);
            c.insert(b, &text)
        });
    }

    fn hover_at(
        &mut self,
        position: Point<Pixels>,
        over: bool,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let mut hover = None;
        if over && !self.diagnostics.is_empty() {
            let offset = self.offset_at(position, window, cx);
            let inside = self
                .shown
                .as_ref()
                .is_some_and(|s| s.text_bounds.contains(&position));
            if inside {
                let live = self.live_diagnostics(cx);
                let diagnostics = widen(self.buffer(cx), live);
                if let Some(i) = diagnostics
                    .iter()
                    .rposition(|(r, _)| r.start <= offset && offset < r.end)
                {
                    let (range, level) = &diagnostics[i];
                    let message = self
                        .diagnostics
                        .iter()
                        .find(|d| d.level == *level && d.range.range().start <= range.start)
                        .map(|d| d.message.clone())
                        .unwrap_or_default();
                    let lh = self.shown.as_ref().map_or(px(20.), |s| s.line_height);
                    hover = Some((
                        point(position.x, position.y + lh),
                        *level,
                        SharedString::from(message),
                    ));
                }
            }
        }
        let changed = match (&hover, &self.hover) {
            (Some(a), Some(b)) => a.2 != b.2,
            (None, None) => false,
            _ => true,
        };
        if changed {
            self.hover = hover;
            cx.notify();
        }
    }

    /// The wheel. False when the editor does not scroll (an auto-height one).
    fn scroll_by(&mut self, delta: Point<Pixels>, cx: &mut gpui::Context<Self>) -> bool {
        match self.options.height {
            Height::Auto => false,
            Height::Fill => {
                self.scroll_y -= f32::from(delta.y);
                if !self.options.soft_wrap {
                    self.scroll_x -= f32::from(delta.x);
                }
                self.hover = None;
                cx.notify();
                true
            }
            Height::SingleLine => {
                let d = if delta.x != px(0.) { delta.x } else { delta.y };
                self.scroll_x -= f32::from(d);
                cx.notify();
                true
            }
        }
    }
}

/// A grapheme boundary at or before `offset`.
fn snap(buffer: &Buffer, offset: usize) -> usize {
    let offset = buffer.clamp(offset);
    let before = buffer.prev_grapheme(offset);
    if offset == 0 || buffer.next_grapheme(before) == offset {
        offset
    } else {
        before
    }
}

/// The text of `range` (one row of `line`) as drawn.
fn row_text(buffer: &Buffer, line: usize, range: &Range<usize>, tab: usize) -> RowText {
    let raw = buffer.slice(range.clone());
    let start_col = if raw.contains('\t') && range.start > buffer.line_start(line) {
        text_columns(&buffer.slice(buffer.line_start(line)..range.start), 0, tab)
    } else {
        0
    };
    RowText::new(&raw, start_col, tab)
}

/// `text` shaped in the editor's plain style (for measuring rows out of view).
fn shape_plain(text: &str, m: &Metrics, window: &mut Window) -> ShapedLine {
    let run = TextRun {
        len: text.len(),
        font: m.font.clone(),
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window.text_system().shape_line(
        SharedString::from(text.to_string()),
        m.font_size,
        &[run],
        None,
    )
}

/// Diagnostics with an empty range widened to the character after it (or before it at the
/// end of a line), so their squiggle shows.
fn widen(buffer: &Buffer, diagnostics: Vec<(Range<usize>, Level)>) -> Vec<(Range<usize>, Level)> {
    diagnostics
        .into_iter()
        .map(|(r, level)| {
            if !r.is_empty() {
                return (r, level);
            }
            let next = buffer.next_grapheme(r.start);
            if next > r.start && buffer.char_at(r.start) != Some('\n') {
                (r.start..next, level)
            } else {
                (buffer.prev_grapheme(r.start)..r.start, level)
            }
        })
        .collect()
}

/// The text runs of one row: syntax colours and weights, squiggles under diagnostics, an
/// underline under text being composed.
#[allow(clippy::too_many_arguments)]
fn runs_for(
    range: &Range<usize>,
    text: &RowText,
    spans: &[tyde_highlight::Span],
    diagnostics: &[(Range<usize>, Level)],
    marked: Option<&Range<usize>>,
    syntax: &tyde_highlight::Theme,
    font: &Font,
    theme: &Theme,
) -> Vec<TextRun> {
    let (s, e) = (range.start, range.end);
    let mut cuts = vec![s, e];
    // A range from elsewhere (a diagnostic of an older text, spans of a file whose lines
    // break differently) may fall inside a character: shaping must never be cut there.
    let mut cut = |r: &Range<usize>| {
        for at in [r.start, r.end] {
            if at > s && at < e && text.is_boundary(at - s) {
                cuts.push(at);
            }
        }
    };
    spans.iter().for_each(|sp| cut(&sp.range));
    diagnostics.iter().for_each(|(r, _)| cut(r));
    if let Some(r) = marked {
        cut(r);
    }
    cuts.sort_unstable();
    cuts.dedup();
    let mut runs = Vec::with_capacity(cuts.len());
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let scope = spans
            .iter()
            .find(|sp| sp.range.start <= a && a < sp.range.end)
            .map(|sp| sp.scope);
        let st = syntax.resolve(scope);
        let (weight, slant) = style::font_shape(&st);
        let mut font = font.clone();
        font.weight = weight;
        font.style = slant;
        let diagnostic = diagnostics
            .iter()
            .rev()
            .find(|(r, _)| r.start <= a && a < r.end)
            .map(|(_, level)| *level);
        let composing = marked.is_some_and(|r| r.start <= a && a < r.end);
        let underline = match (diagnostic, composing) {
            (_, true) => Some(UnderlineStyle {
                thickness: px(1.),
                color: Some(theme.text),
                wavy: false,
            }),
            (Some(level), false) => Some(UnderlineStyle {
                thickness: px(1.),
                color: Some(if level == Level::Error {
                    theme.danger
                } else {
                    theme.warning
                }),
                wavy: true,
            }),
            (None, false) if st.underline => Some(UnderlineStyle {
                thickness: px(1.),
                color: None,
                wavy: false,
            }),
            _ => None,
        };
        let len = text.to_display(b - s) - text.to_display(a - s);
        if len > 0 {
            runs.push(TextRun {
                len,
                font,
                color: style::hsla(st.color),
                background_color: None,
                underline,
                strikethrough: None,
            });
        }
    }
    if runs.is_empty() {
        runs.push(TextRun {
            len: 0,
            font: font.clone(),
            color: theme.text,
            background_color: None,
            underline: None,
            strikethrough: None,
        });
    }
    runs
}
