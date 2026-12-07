//! Flow view's model, free of gpui: a compiled document cut into blocks mapped back to source.
//!
//! - [`cut`] splits a source file into [`SourceBlock`]s from syntax alone (no compilation).
//! - [`map_blocks`] locates each block in a compiled [`PagedDocument`](typst_layout::PagedDocument),
//!   giving a [`FlowMap`].
//! - [`FlowMap::report`] measures how good the cut is; [`FlowMap::bands`] turns it into bands
//!   that tile a page top to bottom.
//!
//! Compile for Flow with `tyde_world::PageMode::EndlessForced` so that there is one page.

mod cut;
mod frames;
mod jump;
mod map;
mod report;

pub use cut::{cut, BlockKind, SourceBlock};
pub use frames::{dump_frames, ItemKind, Rect};
pub use jump::{click_agreement, jump_from_click, jump_from_cursor, ClickAgreement, PagePoint};
pub use map::{map_blocks, Anchor, Block, FlowMap, PageSize, Region, Role, Unowned, Via};
pub use report::{Band, CutReport, Disorder, Overlap};
