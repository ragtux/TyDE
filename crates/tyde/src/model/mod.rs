//! The app's model: what the window works on, as gpui entities the views read and change.
//!
//! - [`Workspace`] (one per window): the folder, the TyDE project and its index, the mode,
//!   the files opened so far, the file in the centre, the [`Engine`](tyde_engine::Engine)
//!   and its latest snapshots. It owns every path to the engine.
//! - [`OpenFile`] (one per file opened in the window, alive for the window's life): the
//!   buffer, the parsed `Source` kept in step with it, the selection the views share, and
//!   whether it is saved. It derefs to [`FileText`], whose methods are the reading side.
//! - [`Images`]: engine bitmaps turned into gpui images, for the views that paint them.
//!
//! The model holds no drawing and no view state (scroll, zoom, a view's own cursor): that
//! stays in the views. Its gpui-free parts live in [`text`] and `crate::session` with
//! their tests; this module only adds the entities and their events.
//!
//! How a view uses it is written down where views are defined, in `crate::centre`.

// This is the seam the views are being built on: much of its surface (editing, the shared
// selection, snapshots, images) has no caller until they land. Remove this then, and let
// the compiler say what nobody uses.
#![allow(dead_code, unused_imports)]

mod file;
mod images;
pub mod text;
mod workspace;

pub use file::{FileEvent, OpenFile};
pub use images::{render_image, Images};
pub use text::FileText;
pub use workspace::{Workspace, WorkspaceEvent};
