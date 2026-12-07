//! Typst syntax highlighting for the source editor, free of gpui.
//!
//! Built on `typst-syntax`'s own parser and highlighter, so markup, math, code and raw text
//! nest exactly as the compiler sees them. The output is flat: sorted, non-overlapping byte
//! [`Span`]s, each with a TyDE [`Scope`] that a [`Theme`] maps to a [`Style`].
//!
//! # In an editor
//!
//! Keep a [`Source`] (the compiler's, if it has one) and, on each keystroke, apply the edit
//! with [`Source::edit`], which reparses incrementally and returns the reparsed range. Then
//! highlight only the visible lines with [`LineSpans::fill`]; it walks just the part of the
//! tree that overlaps those lines and reuses its buffers between frames:
//!
//! ```
//! use tyde_highlight::{LineSpans, Source, Theme};
//!
//! let mut source = Source::detached("= Title\nSome *bold* text.\n");
//! let theme = Theme::default_light();
//! let mut visible = LineSpans::new();
//!
//! source.edit(9..9, "Really, s");
//! visible.fill(&source, 0..40);
//! for (line, spans) in visible.iter() {
//!     for span in spans {
//!         let style = theme.resolve(Some(span.scope));
//!         let _ = (line, &source.text()[span.range.clone()], style);
//!     }
//! }
//! ```
//!
//! [`context_at`] and [`matching_bracket`] answer the editor's other syntactic questions.

#![warn(missing_docs)]

mod context;
mod highlight;
mod scope;
mod theme;

pub use context::{context_at, matching_bracket, BracketPair, Context};
pub use highlight::{
    highlight, highlight_lines, highlight_node, highlight_range, highlight_source_lines, LineSpans,
    Span,
};
pub use scope::Scope;
pub use theme::{contrast_ratio, palette, Style, Theme};
pub use typst_syntax::{Source, SyntaxNode};
