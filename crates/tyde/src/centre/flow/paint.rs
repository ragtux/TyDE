//! Drawing the Flow view: the desk and its sheets, the bands, the chips, the open block's
//! frame, the error strip, the scroll bar, and the states without a typeset page.

use super::layout::{self, Layout, Opening, PieceKind, Plan, Sizes, PT_TO_PX};
use super::{
    Enter, FlowView, Open, Shown, State, ThumbDrag, CHIP_HEIGHT, FLOW_CONTEXT, FRAME_MARGIN,
    FRAME_OUTSET, MARGINS, PREFETCH, REVEAL_MARGIN, SETTLE,
};
use crate::actions;
use crate::centre::{nothing_open, page::kind_name, sheet};
use crate::model::Workspace;
use crate::theme::{metrics as m, Theme};
use gpui::{
    canvas, div, img, prelude::*, px, relative, AnyElement, App, Context, Div, FontWeight,
    MouseButton, MouseDownEvent, MouseMoveEvent, ObjectFit, Render, RenderImage, SharedString,
    Stateful, StyledImage, Window,
};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use tyde_engine::{Document, Engine, Snapshot};
use tyde_project::{PlainReason, Project};
use tyde_text::TrackedRange;

/// Errors the strip lists before "and N more".
const STRIP_ERRORS: usize = 3;
/// The height of a chip's pill.
const CHIP_PILL: f32 = 20.;

impl Render for FlowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(cx);
        let root = self.root(window, cx);
        if !matches!(self.state(cx), State::Ready(..))
            || self.file.is_none()
            || self.workspace.read(cx).project().is_none()
        {
            // No bands drawn this frame: their textures go.
            self.images.finish_frame(window, cx);
        }
        if self.file.is_none() {
            self.shown = None;
            return root.child(nothing_open(&theme));
        }
        if self.workspace.read(cx).project().is_none() {
            self.shown = None;
            self.open = None;
            return root.child(self.outside_project(&theme, cx));
        }
        match self.state(cx) {
            State::Compiling => {
                self.shown = None;
                root.child(centred(&theme).child("Compiling…"))
            }
            State::Failed(snapshot) => {
                self.shown = None;
                root.child(self.failed(&snapshot, &theme, cx))
            }
            State::NotInDocument => {
                self.shown = None;
                self.open = None;
                root.child(self.not_in_document(&theme, cx))
            }
            State::Ready(snapshot, document) => self.desk(root, snapshot, document, window, cx),
        }
    }
}

/// A bitmap drawn at a place of its band, stretched to `w × h` logical pixels.
fn picture(image: Arc<RenderImage>, y: f32, w: f32, h: f32) -> impl IntoElement {
    img(image)
        .absolute()
        .left(px(0.))
        .top(px(y))
        .w(px(w))
        .h(px(h))
        .object_fit(ObjectFit::Fill)
}

/// The strip on a later page where the open block's typesetting continues.
fn continued(column: (f64, f64), ppp: f32, theme: &Theme) -> Div {
    div()
        .flex_none()
        .w_full()
        .h(px(CHIP_HEIGHT))
        .flex()
        .items_center()
        .pl(px((column.0 as f32 * ppp).max(4.)))
        .font_family(theme.ui_font.clone())
        .text_size(px(m::UI_MONO_SMALL))
        .text_color(theme.text_muted)
        .child("… continued from the block open above")
}

/// A message in the middle of the desk.
fn centred(theme: &Theme) -> Div {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .text_color(theme.text_muted)
}

/// A quiet button beside a primary one.
fn secondary_button(id: &'static str, label: &'static str, theme: &Theme) -> Stateful<Div> {
    let hover = theme.hover;
    div()
        .id(id)
        .flex_none()
        .px(px(m::BUTTON_PAD_X))
        .py(px(m::BUTTON_PAD_Y))
        .rounded(px(m::BUTTON_RADIUS))
        .border_1()
        .border_color(theme.border)
        .bg(theme.paper)
        .text_color(theme.text)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(label)
}

/// The scroll bar's thumb length and its track's.
fn thumb_size(content: f32, viewport: f32) -> (f32, f32) {
    let track = (viewport - 4.).max(1.);
    let thumb = (track * viewport / content.max(1.)).clamp(24_f32.min(track), track);
    (thumb, track)
}

/// One-based line of a byte offset of `text`.
fn line_of(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    text[..offset].matches('\n').count() + 1
}

/// The first line of a chip's source, shortened, and how many more blocks it holds.
fn chip_label(text: &str, blocks: usize) -> String {
    let first = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let mut label: String = first.chars().take(80).collect();
    if first.chars().count() > 80 {
        label.push('…');
    }
    match blocks {
        0 | 1 => label,
        2 => format!("{label}   + 1 more"),
        n => format!("{label}   + {} more", n - 1),
    }
}

impl FlowView {
    /// The view's root: the desk, the keys, the wheel, the clicks, and the probe that learns
    /// the viewport's bounds.
    fn root(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let theme = Theme::get(cx);
        let cell = self.viewport.clone();
        let this = cx.entity().downgrade();
        let probe = canvas(
            move |bounds, window, _| {
                if cell.get() != Some(bounds) {
                    cell.set(Some(bounds));
                    window.on_next_frame(move |_, cx| {
                        let _ = this.update(cx, |_, cx| cx.notify());
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        div()
            .id("flow-desk")
            .key_context(FLOW_CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(theme.desk)
            .on_action(cx.listener(Self::zoom_in))
            .on_action(cx.listener(Self::zoom_out))
            .on_action(cx.listener(Self::actual_size))
            .on_action(cx.listener(Self::fit_width))
            .on_action(cx.listener(Self::scroll_up))
            .on_action(cx.listener(Self::scroll_down))
            .on_action(cx.listener(Self::page_up))
            .on_action(cx.listener(Self::page_down))
            .on_action(cx.listener(Self::top))
            .on_action(cx.listener(Self::bottom))
            .on_action(cx.listener(Self::open_block))
            .on_action(cx.listener(Self::close_block))
            .on_key_down(cx.listener(Self::key_down))
            .on_scroll_wheel(cx.listener(Self::wheel))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                let Some(drag) = this.drag else { return };
                if event.pressed_button != Some(MouseButton::Left) {
                    this.drag = None;
                    return;
                }
                let Some(shown) = &this.shown else { return };
                let viewport = this.viewport_size(window);
                let height = shown.layout.height;
                let (thumb, track) = thumb_size(height, viewport.1);
                let range = (height - viewport.1).max(1.);
                let moved = f32::from(event.position.y) - drag.start_mouse;
                this.scroll_y = layout::clamp_scroll(
                    drag.start_scroll + moved * range / (track - thumb).max(1.),
                    height,
                    viewport.1,
                );
                cx.notify();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.drag = None),
            )
            .child(probe)
    }

    /// The typeset document, the open block, the strip and the scroll bar.
    fn desk(
        &mut self,
        root: Stateful<Div>,
        snapshot: Arc<Snapshot>,
        document: Arc<Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let started = std::time::Instant::now();
        let theme = Theme::get(cx);
        let Some(plan) = self.plan(&document) else {
            return root;
        };
        if self.pending.is_some() {
            cx.defer_in(window, |this, window, cx| this.open_pending(window, cx));
        }
        if self
            .open
            .as_ref()
            .is_some_and(|o| o.plan_doc != document.id())
        {
            self.rewindow(cx);
        }

        let viewport = self.viewport_size(window);
        let known = self.viewport.get().is_some();
        let factor = Self::factor_of(self.zoom, &plan, viewport);
        let ppp = factor * PT_TO_PX;
        if self.last_ppp > 0. && (ppp - self.last_ppp).abs() > 1e-4 && self.anchor.is_none() {
            let ratio = ppp / self.last_ppp;
            self.scroll_y = ((self.scroll_y - MARGINS.pad_y) * ratio + MARGINS.pad_y).max(0.);
            self.scroll_x *= ratio;
        }
        self.last_ppp = ppp;
        let opening: Option<Opening> = self.open.as_ref().map(|o| o.opening.clone());
        let measured = self.editor_height.get();
        let editor_height = if measured > 0. {
            measured
        } else {
            self.estimate_editor_height(cx)
        };
        let layout = Layout::new(
            &plan,
            opening.as_ref(),
            Sizes {
                px_per_pt: ppp,
                viewport_width: viewport.0,
                margins: MARGINS,
                chip: CHIP_HEIGHT,
                editor: editor_height,
            },
        );

        // The open frame stays put on the screen while the page reflows around it.
        match (layout.editor(), self.anchor) {
            (Some(editor), Some((doc, y))) if doc != document.id() => {
                self.scroll_y += editor.y - y;
                self.anchor = Some((document.id(), editor.y));
            }
            (Some(editor), _) => self.anchor = Some((document.id(), editor.y)),
            (None, _) => self.anchor = None,
        }
        // The caret's block shows when asked (the mode came up, another view moved the caret).
        let caret_unit = self.caret_unit(&document, &plan, cx);
        if self.reveal && known {
            self.reveal = false;
            if let Some(open) = &self.open {
                open.editor.update(cx, |e, cx| e.request_reveal(cx));
            } else if let Some(piece) = caret_unit.and_then(|u| layout.first_of(u)) {
                self.scroll_y = layout::reveal(
                    self.scroll_y,
                    viewport.1,
                    piece.y,
                    piece.y + piece.h.min(viewport.1 / 2.),
                    REVEAL_MARGIN,
                );
            }
        }
        self.scroll_x = layout::clamp_scroll(self.scroll_x, layout.width, viewport.0);
        self.scroll_y = layout::clamp_scroll(self.scroll_y, layout.height, viewport.1);

        // The scale bitmaps are asked at, held while the zoom moves.
        let target = (ppp * window.scale_factor() * 64.).round() / 64.;
        if !known || self.settled_scale <= 0. {
            self.settled_scale = target;
            self.settle = None;
        } else if target == self.settled_scale {
            self.settle = None;
        } else if self.settle.as_ref().map(|(t, _)| *t) != Some(target) {
            let timer = cx.background_executor().timer(SETTLE);
            let task = cx.spawn(async move |this, cx| {
                timer.await;
                let _ = this.update(cx, |this, cx| {
                    this.settled_scale = target;
                    this.settle = None;
                    cx.notify();
                });
            });
            self.settle = Some((target, task));
        }
        let scale = self.settled_scale;

        let engine = self.workspace.read(cx).engine().cloned();
        let (top, bottom) = (self.scroll_y, self.scroll_y + viewport.1);
        let margin = viewport.1 * PREFETCH;
        // Ask for the bands just outside the view first: the engine renders the newest
        // request first, and the visible ones come after.
        if let Some(engine) = &engine {
            prefetch(
                engine,
                &document,
                &plan,
                &layout,
                scale,
                (top, bottom),
                margin,
            );
        }

        let path = self.file.as_ref().map(|f| f.read(cx).path().to_path_buf());
        let source = path.as_deref().and_then(|p| document.world().source_at(p));
        let ring = if self.open.is_none() {
            caret_unit
        } else {
            None
        };
        let mut bands = HashMap::new();
        let known: std::collections::HashSet<u64> = self.bands.values().map(|b| b.id()).collect();
        let mut fresh = 0;
        let mut drawn = 0;
        let mut sheets: Vec<AnyElement> = Vec::with_capacity(layout.sheets.len());
        for sheet_index in 0..layout.sheets.len() {
            let s = layout.sheets[sheet_index].clone();
            let pieces = &layout.pieces[s.pieces.clone()];
            let has_editor = pieces.iter().any(|p| p.kind == PieceKind::Editor);
            let in_view = s.y < bottom && s.y + s.h > top;
            if !in_view && !has_editor {
                sheets.push(div().flex_none().w(px(s.w)).h(px(s.h)).into_any_element());
                continue;
            }
            let page = &plan.pages[s.slot];
            let mut el = sheet(s.w, &theme).w(px(s.w)).relative();
            let mut spacer = 0.;
            for p in pieces {
                let draw = p.kind == PieceKind::Editor || (p.y < bottom && p.y + p.h > top);
                if !draw {
                    spacer += p.h;
                    continue;
                }
                if spacer > 0. {
                    el = el.child(div().flex_none().h(px(spacer)));
                    spacer = 0.;
                }
                el = el.child(match p.kind {
                    PieceKind::Band { block, y0, y1, .. } => {
                        let mut band = div()
                            .flex_none()
                            .w_full()
                            .h(px(p.h))
                            .relative()
                            .overflow_hidden();
                        if let (Some(engine), Some(page)) = (&engine, page.page) {
                            let from = y0 + ((top - p.y) / ppp) as f64;
                            let to = y0 + ((bottom - p.y) / ppp) as f64;
                            for (k, a, b) in layout::sub_bands(y0, y1, scale, from, to) {
                                let slot = (page, block, k);
                                let y = ((a - y0) * ppp as f64) as f32;
                                let bitmap = engine
                                    .band_image(&document, page, a, b, scale)
                                    .or_else(|| self.bands.get(&slot).cloned());
                                if let Some(bitmap) = bitmap {
                                    let h = bitmap.height() as f32 / bitmap.scale() * ppp;
                                    band = band.child(picture(self.images.get(&bitmap), y, s.w, h));
                                    drawn += 1;
                                    fresh += usize::from(!known.contains(&bitmap.id()));
                                    bands.insert(slot, bitmap);
                                }
                            }
                        }
                        band.into_any_element()
                    }
                    PieceKind::Chip { unit } => {
                        let text = source
                            .as_ref()
                            .and_then(|src| src.text().get(plan.units[unit].range.clone()))
                            .unwrap_or("");
                        let blocks = plan.units[unit].blocks.len();
                        self.chip(
                            unit,
                            chip_label(text, blocks),
                            page.column,
                            ppp,
                            ring == Some(unit),
                            &theme,
                            cx,
                        )
                        .into_any_element()
                    }
                    PieceKind::Continued => continued(page.column, ppp, &theme).into_any_element(),
                    PieceKind::Editor => match &self.open {
                        Some(open) => self.frame(
                            open,
                            &snapshot,
                            &document,
                            &plan,
                            page.column,
                            s.w,
                            ppp,
                            &theme,
                            cx,
                        ),
                        None => div().into_any_element(),
                    },
                });
            }
            if spacer > 0. {
                el = el.child(div().flex_none().h(px(spacer)));
            }
            // The ring around the caret's block, while none is open.
            if let (Some(unit), Some(map)) = (ring, document.flow()) {
                for p in pieces {
                    let PieceKind::Band {
                        unit: u, block, y0, ..
                    } = p.kind
                    else {
                        continue;
                    };
                    if u != unit || !(p.y < bottom && p.y + p.h > top) {
                        continue;
                    }
                    let Some(r) = page.page.and_then(|pg| map.blocks[block].flow_region(pg)) else {
                        continue;
                    };
                    let out = m::PAGE_RING_OFFSET + m::PAGE_RING_WIDTH;
                    el = el.child(
                        div()
                            .absolute()
                            .left(px(r.rect.x0 as f32 * ppp - out))
                            .top(px(p.y - s.y + (r.rect.y0 - y0) as f32 * ppp - out))
                            .w(px((r.rect.x1 - r.rect.x0) as f32 * ppp + 2. * out))
                            .h(px((r.rect.y1 - r.rect.y0) as f32 * ppp + 2. * out))
                            .border_2()
                            .border_color(theme.accent)
                            .rounded(px(m::PAGE_RING_RADIUS)),
                    );
                }
            }
            sheets.push(el.into_any_element());
        }
        self.bands = bands;

        let content = div()
            .absolute()
            .top(px(-self.scroll_y))
            .left(px(-self.scroll_x))
            .w(px(layout.width))
            .flex()
            .flex_col()
            .items_center()
            .pt(px(MARGINS.pad_y))
            .pb(px(MARGINS.pad_y))
            .gap(px(MARGINS.gap))
            .children(sheets);
        let strip = snapshot
            .has_errors()
            .then(|| self.error_strip(&snapshot, &theme, cx));
        let scrollbar = self.scrollbar(&layout, viewport, &theme, cx);
        self.shown = Some(Shown {
            document,
            plan,
            layout: std::rc::Rc::new(layout),
        });
        self.images.finish_frame(window, cx);
        if super::timing() {
            let shown = self.shown.as_ref().map_or(0, |s| s.layout.pieces.len());
            eprintln!(
                "flow: frame of {shown} pieces, {drawn} bitmaps ({fresh} new) built in {:.2} ms",
                started.elapsed().as_secs_f64() * 1e3
            );
        }
        root.child(content).children(strip).children(scrollbar)
    }

    /// The editor's piece before it was first measured: its lines at the editor's line
    /// height, the header, the padding.
    fn estimate_editor_height(&self, cx: &App) -> f32 {
        let lines = match (&self.open, &self.file) {
            (Some(open), Some(file)) => open.editor.read(cx).window_range(cx).map_or(1, |w| {
                file.read(cx).buffer().slice(w).matches('\n').count() + 1
            }),
            _ => 1,
        };
        2. * FRAME_MARGIN + 22. + 20. + lines as f32 * m::SOURCE_LINE_HEIGHT
    }

    /// A chip: a run of blocks that draw nothing, as a slim strip of their source.
    #[allow(clippy::too_many_arguments)]
    fn chip(
        &self,
        unit: usize,
        label: String,
        column: (f64, f64),
        ppp: f32,
        selected: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let left = (column.0 as f32 * ppp - 8.).max(4.);
        let width = ((column.1 - column.0) as f32 * ppp + 16.).max(80.);
        let (border, bg, fg) = if selected {
            (theme.accent, theme.accent_wash, theme.text)
        } else {
            (theme.border_subtle, theme.chrome, theme.text_muted)
        };
        let accent = theme.accent;
        div()
            .id(("flow-chip", unit))
            .flex_none()
            .w_full()
            .h(px(CHIP_HEIGHT))
            .flex()
            .items_center()
            .pl(px(left))
            .child(
                div()
                    .id(("flow-chip-pill", unit))
                    .max_w(px(width))
                    .h(px(CHIP_PILL))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(8.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(border)
                    .bg(bg)
                    .cursor_pointer()
                    .hover(move |s| s.border_color(accent))
                    .font_family(theme.mono_font.clone())
                    .text_size(px(m::UI_MONO_SMALL))
                    .text_color(fg)
                    .child(
                        div()
                            .flex_none()
                            .text_color(theme.accent)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("{ }"),
                    )
                    .child(div().min_w_0().truncate().child(label)),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    window.prevent_default();
                    this.open_chip(unit, window, cx);
                }),
            )
    }

    /// A click on a chip: `unit` is of the plan drawn last.
    fn open_chip(&mut self, unit: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((document, plan)) = self
            .shown
            .as_ref()
            .map(|s| (s.document.clone(), s.plan.clone()))
        else {
            return;
        };
        let start = plan.units.get(unit).map(|u| u.range.start);
        if let Some(live) = start.and_then(|s| self.live(&document, s..s, cx)) {
            self.open_drawn(document.id(), unit, live.start, window, cx);
        }
    }

    /// The open block: its source in the editor, in the accent frame the mockup draws, the
    /// header naming the block.
    #[allow(clippy::too_many_arguments)]
    fn frame(
        &self,
        open: &Open,
        snapshot: &Snapshot,
        document: &Document,
        plan: &Plan,
        column: (f64, f64),
        sheet_width: f32,
        ppp: f32,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (left, width) = frame_span(column, ppp, sheet_width, self.longest_line(open, cx));
        let (name, info) = self.header_text(open, document, plan, cx);
        let error = self.error_in_window(open, snapshot, cx);
        let cell = self.editor_height.clone();
        let this = cx.entity().downgrade();
        let measure = canvas(
            move |bounds, window, _| {
                let h = f32::from(bounds.size.height);
                if (cell.get() - h).abs() > 0.5 {
                    cell.set(h);
                    window.on_next_frame(move |_, cx| {
                        let _ = this.update(cx, |_, cx| cx.notify());
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        div()
            .flex_none()
            .w_full()
            .relative()
            .py(px(FRAME_MARGIN))
            .child(
                div()
                    .ml(px(left))
                    .w(px(width))
                    .flex()
                    .flex_col()
                    .border_1()
                    .border_color(theme.accent)
                    .rounded(px(m::BUTTON_RADIUS))
                    .bg(theme.accent_wash)
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .gap(px(12.))
                            .px(px(12.))
                            .py(px(4.))
                            .bg(theme.accent)
                            // Inside the frame's own rounded border.
                            .rounded_t(px(m::BUTTON_RADIUS - 1.))
                            .text_color(theme.on_accent)
                            .font_family(theme.ui_font.clone())
                            .text_size(px(m::UI_MONO_SMALL))
                            .line_height(relative(1.25))
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
                            .child(div().min_w_0().truncate().child(info)),
                    )
                    .child(
                        div()
                            .px(px(FRAME_OUTSET))
                            .py(px(10.))
                            .child(open.editor.clone()),
                    )
                    .children(error.map(|message| {
                        div()
                            .px(px(FRAME_OUTSET))
                            .py(px(5.))
                            .border_t_1()
                            .border_color(theme.accent_wash_border)
                            .font_family(theme.ui_font.clone())
                            .text_size(px(m::STATUS_FONT_SIZE))
                            .text_color(theme.danger)
                            .child(message)
                    })),
            )
            .child(measure)
            .into_any_element()
    }

    /// The longest line of the open window, in display columns (the source is shown as it is
    /// wrapped in the file, so this is what the frame should make room for).
    fn longest_line(&self, open: &Open, cx: &App) -> usize {
        let Some(file) = &self.file else {
            return 0;
        };
        let buffer = file.read(cx).buffer();
        let Some(w) = open.editor.read(cx).window_range(cx) else {
            return 0;
        };
        let lines = buffer.lines_of(w);
        // A whole file open (an empty-ish one): its first lines say enough.
        let end = lines.end.min(lines.start + 400);
        let tab = buffer.indent.width.max(1);
        (lines.start..end)
            .map(|l| tyde_text::wrap::text_columns(&buffer.line(l), 0, tab))
            .max()
            .unwrap_or(0)
    }

    /// The frame's header: what the block is, and where it comes from (a component's file,
    /// why it is source only, or its lines).
    fn header_text(
        &self,
        open: &Open,
        document: &Document,
        plan: &Plan,
        cx: &App,
    ) -> (SharedString, SharedString) {
        let workspace = self.workspace.read(cx);
        let map = document.flow();
        let units = &open.opening.units;
        let blocks: Vec<&tyde_flow::Block> = match map {
            Some(map) => units
                .iter()
                .filter_map(|u| plan.units.get(*u))
                .flat_map(|u| map.blocks[u.blocks.clone()].iter())
                .collect(),
            None => Vec::new(),
        };
        let name: SharedString = match blocks.as_slice() {
            [] => "source".into(),
            [b] => match &b.source.callee {
                Some(callee) if b.kind() == tyde_flow::BlockKind::Call => callee.clone().into(),
                Some(callee) if callee != kind_name(b.kind()) => {
                    format!("{} · {callee}", kind_name(b.kind())).into()
                }
                Some(callee) => callee.clone().into(),
                None => kind_name(b.kind()).into(),
            },
            many if many.iter().all(|b| b.kind().is_definition()) => {
                let mut kinds: Vec<&str> = many.iter().map(|b| kind_name(b.kind())).collect();
                kinds.dedup();
                kinds.join(" · ").into()
            }
            many => format!("{} blocks", many.len()).into(),
        };

        let file = self.file.as_ref().map(|f| f.read(cx));
        let window = open.editor.read(cx).window_range(cx);
        // A component's file, relative to the project.
        let component = blocks.first().and_then(|b| {
            let callee = b.source.callee.as_deref()?;
            let index = workspace.index()?;
            let c = index.component(callee)?;
            let root = &workspace.project()?.root;
            Some(
                c.file
                    .strip_prefix(root)
                    .unwrap_or(&c.file)
                    .display()
                    .to_string(),
            )
        });
        if let Some(path) = component {
            return (name, path.into());
        }
        // Constructs the visual editor cannot handle.
        if let (Some(file), Some(w)) = (&file, &window) {
            let text = file.buffer().slice(w.clone());
            let index = workspace.index();
            let found = tyde_project::check_content(&text, |name| {
                index.is_some_and(|i| i.component(name).is_some())
            });
            if let Some(d) = found.first() {
                return (name, format!("{} · source only", d.message).into());
            }
        }
        let lines = match (&file, &window) {
            (Some(file), Some(w)) => {
                let b = file.buffer();
                let (a, z) = (b.line_of(w.start) + 1, b.line_of(w.end) + 1);
                if a == z {
                    format!("line {a}")
                } else {
                    format!("lines {a}–{z}")
                }
            }
            _ => String::new(),
        };
        (name, lines.into())
    }

    /// The first error of the latest compilation inside the open window.
    fn error_in_window(&self, open: &Open, snapshot: &Snapshot, cx: &App) -> Option<SharedString> {
        if !snapshot.has_errors() {
            return None;
        }
        let file = self.file.as_ref()?.read(cx);
        let workspace = self.workspace.read(cx);
        let root = &workspace.target()?.root;
        let revision = workspace.buffer_revision(file.path(), snapshot.revision)?;
        let w = open.editor.read(cx).window_range(cx)?;
        snapshot
            .diagnostics
            .iter()
            .filter(|d| d.level == tyde_engine::Level::Error)
            .filter(|d| d.file.as_ref().is_some_and(|f| root.join(f) == file.path()))
            .find_map(|d| {
                let range = TrackedRange::since(file.buffer(), d.range.clone()?, revision)?.range();
                (range.start <= w.end && range.end >= w.start)
                    .then(|| format!("error: {}", d.message).into())
            })
    }

    /// The errors of a failed compilation over the last good typesetting.
    fn error_strip(&self, snapshot: &Snapshot, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let workspace = self.workspace.read(cx);
        let root = workspace.target().map(|t| t.root.clone());
        let errors: Vec<_> = snapshot
            .diagnostics
            .iter()
            .filter(|d| d.level == tyde_engine::Level::Error)
            .collect();
        let more = errors.len().saturating_sub(STRIP_ERRORS);
        let open_path = self.file.as_ref().map(|f| f.read(cx).path().to_path_buf());
        let rows: Vec<(Option<String>, String, Option<usize>)> = errors
            .iter()
            .take(STRIP_ERRORS)
            .map(|d| {
                let path = match (&root, &d.file) {
                    (Some(root), Some(f)) => Some(root.join(f)),
                    _ => None,
                };
                let text = path.as_deref().and_then(|p| text_of(workspace, p, cx));
                let place = d.file.as_ref().map(|f| match (&text, &d.range) {
                    (Some(text), Some(r)) => format!("{f}:{}", line_of(text, r.start)),
                    _ => f.clone(),
                });
                // In this file: where to go, on the live text.
                let target = (path.is_some() && path == open_path)
                    .then(|| {
                        let file = self.file.as_ref()?.read(cx);
                        let revision = workspace.buffer_revision(file.path(), snapshot.revision)?;
                        let r = d.range.clone()?;
                        TrackedRange::since(file.buffer(), r, revision).map(|t| t.range().start)
                    })
                    .flatten();
                (place, d.message.clone(), target)
            })
            .collect();
        let hover = theme.hover;
        div()
            .absolute()
            .top(px(8.))
            .left(px(12.))
            .right(px(12.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .px(px(12.))
            .py(px(6.))
            .rounded(px(m::BUTTON_RADIUS))
            .bg(theme.paper)
            .border_1()
            .border_color(theme.danger)
            .text_size(px(m::STATUS_FONT_SIZE))
            .text_color(theme.text)
            .shadow(vec![gpui::BoxShadow {
                color: theme.page_shadow_near,
                offset: gpui::point(px(0.), px(2.)),
                blur_radius: px(8.),
                spread_radius: px(0.),
            }])
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .text_color(theme.danger)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!(
                        "{} — showing the last typesetting that compiled",
                        crate::session::plural(errors.len(), "error")
                    )),
            )
            .children(
                rows.into_iter()
                    .enumerate()
                    .map(|(i, (place, message, target))| {
                        div()
                            .id(("flow-error", i))
                            .flex()
                            .gap(px(8.))
                            .items_baseline()
                            .rounded(px(4.))
                            .px(px(4.))
                            .when(target.is_some(), |d| {
                                d.cursor_pointer().hover(move |s| s.bg(hover))
                            })
                            .children(place.map(|place| {
                                div()
                                    .flex_none()
                                    .font_family(theme.mono_font.clone())
                                    .text_size(px(m::UI_MONO_SMALL))
                                    .text_color(theme.text_muted)
                                    .child(place)
                            }))
                            .child(div().flex_1().min_w_0().truncate().child(message))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(offset) = target {
                                    this.go_to_offset(offset, window, cx);
                                }
                            }))
                    }),
            )
            .children((more > 0).then(|| {
                div()
                    .text_color(theme.text_muted)
                    .child(format!("and {more} more"))
            }))
    }

    /// Opens the block holding `offset` of the live text, the caret there.
    pub(super) fn go_to_offset(
        &mut self,
        offset: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((document, plan)) = self.current(cx) else {
            return;
        };
        let Some((_, edits)) = self.edits(&document, cx) else {
            return;
        };
        if let Some(unit) = layout::unit_at(&plan.units, layout::back(offset, &edits)) {
            self.open_unit(unit, Enter::At(offset), window, cx);
        }
    }

    /// The scroll bar: a thin thumb at the right edge, draggable.
    fn scrollbar(
        &self,
        layout: &Layout,
        viewport: (f32, f32),
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        if layout.height <= viewport.1 + 0.5 {
            return None;
        }
        let (thumb, track) = thumb_size(layout.height, viewport.1);
        let range = layout.height - viewport.1;
        let y = 2. + (self.scroll_y / range) * (track - thumb);
        let colour = if self.drag.is_some() {
            theme.text_faint
        } else {
            theme.sketch_strong
        };
        Some(
            div()
                .id("flow-scroll-thumb")
                .absolute()
                .right(px(2.))
                .top(px(y))
                .w(px(m::PAGE_SCROLLBAR))
                .h(px(thumb))
                .rounded(px(m::PAGE_SCROLLBAR / 2.))
                .bg(colour)
                .opacity(0.8)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, _, cx| {
                        this.drag = Some(ThumbDrag {
                            start_mouse: f32::from(event.position.y),
                            start_scroll: this.scroll_y,
                        });
                        cx.stop_propagation();
                        cx.notify();
                    }),
                ),
        )
    }

    // ---- states without a typeset page ------------------------------------------------

    /// A card in the middle of the desk: a title, a line, buttons.
    fn card(title: impl Into<SharedString>, text: impl Into<SharedString>, theme: &Theme) -> Div {
        sheet(m::PAGE_DIAGNOSTICS_WIDTH, theme)
            .font_family(theme.ui_font.clone())
            .text_color(theme.text)
            .p(px(24.))
            .gap(px(12.))
            .child(
                div()
                    .text_size(px(m::INSPECTOR_TITLE_SIZE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title.into()),
            )
            .child(div().text_color(theme.text_secondary).child(text.into()))
    }

    fn mode_buttons(theme: &Theme) -> Div {
        div()
            .flex()
            .gap(px(8.))
            .child(
                secondary_button("flow-show-source", "Edit in Source", theme).on_click(
                    |_, window, cx| window.dispatch_action(Box::new(actions::ShowSource), cx),
                ),
            )
            .child(
                secondary_button("flow-show-page", "Show the pages", theme).on_click(
                    |_, window, cx| window.dispatch_action(Box::new(actions::ShowPage), cx),
                ),
            )
    }

    fn on_desk(card: Div, theme: &Theme) -> Div {
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .px(px(m::DESK_PAD_X))
            .py(px(m::DESK_PAD_Y))
            .bg(theme.desk)
            .child(card)
    }

    /// Outside a TyDE project: what Flow is for, and the way in.
    fn outside_project(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let ws = self.workspace.read(cx);
        let reason = ws.plain_reason();
        let can_adopt = matches!(reason, None | Some(PlainReason::NoManifest));
        let text = match reason {
            Some(r @ (PlainReason::InvalidManifest(_) | PlainReason::MissingMain(_))) => format!(
                "Not a usable TyDE project: {r}. Flow typesets the content files of a TyDE \
                 project block by block; Source and Page work on any Typst file."
            ),
            _ => "Flow typesets the content files of a TyDE project block by block, each one \
                  opening into its source as you edit it. This folder is not one yet; Source \
                  and Page work on any Typst file."
                .to_string(),
        };
        let mut buttons = div().flex().gap(px(8.)).flex_wrap();
        if can_adopt {
            buttons = buttons.child(
                crate::ui::primary_button("flow-set-up", "Set up as project", theme)
                    .on_click(cx.listener(|this, _, _, cx| this.set_up_project(cx))),
            );
        }
        let card = Self::card("Flow is for TyDE projects", text, theme)
            .child(buttons.child(Self::mode_buttons(theme)));
        Self::on_desk(card, theme)
    }

    /// Writes a `tyde.toml` with the open file as main, as the shell's offer does.
    fn set_up_project(&mut self, cx: &mut Context<Self>) {
        let Some(file) = &self.file else { return };
        let main = file.read(cx).path().to_path_buf();
        let folder = self.workspace.read(cx).folder().to_path_buf();
        match Project::adopt(&folder, &main) {
            Ok(_) => self.workspace.update(cx, |ws, cx| ws.rediscover(cx)),
            Err(e) => eprintln!("tyde: cannot set up the project: {e:#}"),
        }
        cx.notify();
    }

    /// The document does not typeset the open file.
    fn not_in_document(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let name = self
            .file
            .as_ref()
            .map(|f| f.read(cx).file_name())
            .unwrap_or_default();
        let card = Self::card(
            format!("The document does not typeset {name}"),
            "Flow shows the files the document typesets, block by block. This one is a \
             component, the theme, or a file nothing includes: edit it in Source, and see its \
             effect in the pages.",
            theme,
        )
        .child(Self::mode_buttons(theme));
        Self::on_desk(card, theme)
    }

    /// The first compilation failed: what is wrong.
    fn failed(&self, snapshot: &Snapshot, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let workspace = self.workspace.read(cx);
        let root = workspace.target().map(|t| t.root.clone());
        let errors: Vec<_> = snapshot
            .diagnostics
            .iter()
            .filter(|d| d.level == tyde_engine::Level::Error)
            .collect();
        let card = Self::card(
            format!(
                "The document does not compile: {}",
                crate::session::plural(errors.len(), "error")
            ),
            "Flow shows the typeset blocks once it does. Source has the squiggles.",
            theme,
        )
        .children(errors.iter().take(12).map(|d| {
            let place = match (&root, &d.file) {
                (Some(root), Some(f)) => {
                    let text = text_of(workspace, &root.join(f), cx);
                    match (text, &d.range) {
                        (Some(text), Some(r)) => format!("{f}:{}", line_of(&text, r.start)),
                        _ => f.clone(),
                    }
                }
                _ => String::new(),
            };
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .pt(px(8.))
                .border_t_1()
                .border_color(theme.border_subtle)
                .child(
                    div()
                        .font_family(theme.mono_font.clone())
                        .text_size(px(m::UI_MONO_SMALL))
                        .text_color(theme.text_muted)
                        .child(place),
                )
                .child(div().text_color(theme.danger).child(d.message.clone()))
        }))
        .child(Self::mode_buttons(theme));
        Self::on_desk(card, theme)
    }
}

/// The text of `path`: its open buffer, else the disk.
fn text_of(workspace: &Workspace, path: &Path, cx: &App) -> Option<String> {
    match workspace.files().find(|f| f.read(cx).path() == path) {
        Some(f) => Some(f.read(cx).buffer().text()),
        None => std::fs::read_to_string(path).ok(),
    }
}

/// Space kept between a widened frame and the sheet's edges.
const FRAME_EDGE: f32 = 12.;

/// Where the open block's frame stands on its sheet: its left edge and width in logical
/// pixels.
///
/// As in the mockup the frame reaches [`FRAME_OUTSET`] past the text column on each side.
/// Source is often wrapped by hand near 80 to 100 columns, wider than a text column at the
/// editor's size, and soft wrap would then break every long line once more, alternating long
/// and short rows. When a line of the block (`longest`, in columns) does not fit, the frame
/// takes the page's margins too, up to [`FRAME_EDGE`] from the sheet's edges. It has two
/// widths only, so that it does not grow and shrink as a line is typed.
fn frame_span(column: (f64, f64), ppp: f32, sheet_width: f32, longest: usize) -> (f32, f32) {
    let left = (column.0 as f32 * ppp - FRAME_OUTSET - 1.).max(4.);
    let width = ((column.1 - column.0) as f32 * ppp + 2. * FRAME_OUTSET + 2.)
        .min(sheet_width - left - 4.)
        .max(160.);
    // JetBrains Mono advances 0.6 em; one column spare for the caret.
    let needed = (longest + 1) as f32 * m::SOURCE_FONT_SIZE * 0.6;
    let inner = width - 2. * FRAME_OUTSET - 2.;
    let widest = sheet_width - 2. * FRAME_EDGE;
    if needed <= inner || widest <= width {
        return (left, width);
    }
    (FRAME_EDGE, widest)
}

/// Asks for the bands in the margin around the view (not those in it).
fn prefetch(
    engine: &Engine,
    document: &Arc<Document>,
    plan: &Plan,
    layout: &Layout,
    scale: f32,
    (top, bottom): (f32, f32),
    margin: f32,
) {
    let ppp = layout.px_per_pt;
    for i in layout.visible(top - margin, bottom + margin) {
        let p = &layout.pieces[i];
        let PieceKind::Band { y0, y1, .. } = p.kind else {
            continue;
        };
        let Some(page) = plan.pages[layout.sheets[p.sheet].slot].page else {
            continue;
        };
        let from = y0 + ((top - margin - p.y) / ppp) as f64;
        let to = y0 + ((bottom + margin - p.y) / ppp) as f64;
        let seen_from = y0 + ((top - p.y) / ppp) as f64;
        let seen_to = y0 + ((bottom - p.y) / ppp) as f64;
        for (_, a, b) in layout::sub_bands(y0, y1, scale, from, to) {
            if b <= seen_from || a >= seen_to {
                engine.band_image(document, page, a, b, scale);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frame_takes_the_margins_for_long_lines() {
        // A column of 100..500 pt at 1 px/pt on a 600 px sheet.
        let narrow = frame_span((100., 500.), 1., 600., 40);
        assert_eq!(
            narrow,
            (100. - FRAME_OUTSET - 1., 400. + 2. * FRAME_OUTSET + 2.)
        );
        // 80 columns of 7.5 px do not fit in 400 px: the margins too.
        assert_eq!(
            frame_span((100., 500.), 1., 600., 80),
            (FRAME_EDGE, 600. - 2. * FRAME_EDGE)
        );
    }

    #[test]
    fn chip_labels_name_the_first_line_and_count_the_rest() {
        assert_eq!(
            chip_label("\n  #import \"a\": *\n#set x", 1),
            "#import \"a\": *"
        );
        assert_eq!(chip_label("#let a = 1", 3), "#let a = 1   + 2 more");
        let long = "x".repeat(100);
        assert!(chip_label(&long, 1).ends_with('…'));
        assert_eq!(line_of("a\nb\nc", 2), 2);
        assert_eq!(line_of("a\nb", 99), 2);
    }
}
