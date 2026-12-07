//! The centre of the window: one view per mode, and the seam the real views plug into.
//!
//! The shell knows a centre view only through [`CentreView`]: it makes one, hands it the
//! open document, and draws it. Replacing a placeholder means writing a view that
//! implements the trait and naming it in [`Centre`]; the shell does not change.
//!
//! - [`source::SourceView`] becomes the code editor (`tyde-highlight` colours it).
//! - [`flow::FlowView`] becomes the WYSIWYG view over `tyde-flow`'s blocks.
//! - [`page::PageView`] becomes the paged output `tyde-world` compiles.
//!
//! The trait is deliberately small. It will grow with what the views share (the caret's
//! place for the breadcrumb and the status bar, a "document changed" event, zoom), each
//! addition answered by all three views.

pub mod flow;
pub mod page;
pub mod source;

use crate::session::{Document, Mode};
use crate::theme::{metrics as m, Theme};
use gpui::{
    div, point, prelude::*, px, AnyView, App, BoxShadow, Context, Div, Entity, Render, SharedString,
};
use std::rc::Rc;

/// What the shell asks of a centre view.
pub trait CentreView: Render + Sized + 'static {
    fn new(cx: &mut Context<Self>) -> Self;

    /// The file to show from now on; `None` when the folder has nothing open.
    fn set_document(&mut self, document: Option<Rc<Document>>, cx: &mut Context<Self>);
}

/// The three views, alive together so each keeps its scroll position across a switch.
pub struct Centre {
    source: Entity<source::SourceView>,
    flow: Entity<flow::FlowView>,
    page: Entity<page::PageView>,
}

impl Centre {
    pub fn new(cx: &mut App) -> Centre {
        Centre {
            source: cx.new(source::SourceView::new),
            flow: cx.new(flow::FlowView::new),
            page: cx.new(page::PageView::new),
        }
    }

    pub fn set_document(&self, document: Option<Rc<Document>>, cx: &mut App) {
        self.source
            .update(cx, |v, cx| v.set_document(document.clone(), cx));
        self.flow
            .update(cx, |v, cx| v.set_document(document.clone(), cx));
        self.page.update(cx, |v, cx| v.set_document(document, cx));
    }

    pub fn view(&self, mode: Mode) -> AnyView {
        match mode {
            Mode::Source => self.source.clone().into(),
            Mode::Flow => self.flow.clone().into(),
            Mode::Page => self.page.clone().into(),
        }
    }
}

/// The white page lying on the desk, up to `max_width` wide.
fn sheet(max_width: f32, theme: &Theme) -> Div {
    div()
        .w_full()
        .max_w(px(max_width))
        // As tall as what is on it: the desk scrolls, the page never squeezes.
        .flex_none()
        .flex()
        .flex_col()
        .bg(theme.paper)
        .text_color(theme.ink)
        .font_family(theme.serif_font.clone())
        .shadow(vec![
            BoxShadow {
                color: theme.page_shadow_near,
                offset: point(px(0.), px(m::PAGE_SHADOW_NEAR_Y)),
                blur_radius: px(m::PAGE_SHADOW_NEAR_BLUR),
                spread_radius: px(0.),
            },
            BoxShadow {
                color: theme.page_shadow_far,
                offset: point(px(0.), px(m::PAGE_SHADOW_FAR_Y)),
                blur_radius: px(m::PAGE_SHADOW_FAR_BLUR),
                spread_radius: px(0.),
            },
        ])
}

/// The line above a placeholder page saying that it is one. Goes when the view is real.
fn placeholder_note(what: &str, document: Option<&Document>, max_width: f32, theme: &Theme) -> Div {
    let text: SharedString = match document {
        Some(doc) => format!("Sample page. {what} will typeset {} here.", doc.file_name()).into(),
        None => format!("Sample page. No file is open; {what} will typeset one here.").into(),
    };
    div()
        .w_full()
        .max_w(px(max_width))
        .flex_none()
        .pb(px(8.))
        .text_size(px(m::STATUS_FONT_SIZE))
        .text_color(theme.text_muted)
        .child(text)
}

/// What a centre view shows when the folder has no file open.
fn nothing_open(theme: &Theme) -> Div {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .text_color(theme.text_muted)
        .child("No file open. Pick a .typ file in the Files tab.")
}
