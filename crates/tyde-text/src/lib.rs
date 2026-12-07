//! The editor's text model, free of gpui: buffer, selections, undo, movement.
//!
//! Everything a code editor decides that is not drawing lives here, so it
//! can be tested without a window and so the Source editor and Flow's
//! embedded block editor share one implementation:
//!
//! - [`Buffer`]: the text on a rope, with byte-offset line access, a
//!   revision number, a log of the [`Edit`]s applied (each one a byte range
//!   and its replacement, the shape `typst_syntax::Source::edit` takes), the
//!   undo history and the saved marker, and the file's line ending.
//! - [`Cursor`]: one view's selection on a buffer, with every motion and
//!   editing command, optionally confined to a window of the buffer (the
//!   block Flow has open) that follows the edits.
//! - [`TrackedRange`]: any other byte range kept on its text across edits.
//! - [`wrap`]: soft wrap by display columns, and the [`WrapMap`] of rows per
//!   line an editor scrolls and hit-tests by.
//!
//! Offsets are bytes into the text with `\n` line endings throughout, like
//! the ranges tyde-flow, tyde-world and tyde-highlight hand out.
//!
//! Built from the owner's sibling projects: the byte-offset model, grapheme
//! stepping, word classes and undo grouping follow scoria's `scoria-text`,
//! the rope and the edit log follow weep's `weep-text`, and indentation
//! detection is weep's.

mod buffer;
mod cursor;
mod edit;
mod history;
mod indent;
mod selection;
pub mod wrap;

pub use buffer::{normalise_line_endings, write_atomically, Buffer, CharClass, LineEnding, Point};
pub use cursor::{Clip, Cursor, Motion};
pub use edit::{Bias, Edit, TrackedRange};
pub use history::{EditKind, GROUP_INTERVAL};
pub use indent::Indent;
pub use selection::Selection;
pub use wrap::WrapMap;
