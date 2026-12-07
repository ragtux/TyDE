//! Stands in for Zed's `ztracing` (GPL-3.0), which gpui reaches through `sum_tree`. The root
//! `Cargo.toml` patches it in, which also drops `ztracing_macro` and `zlog` (both GPL-3.0).
//!
//! Written from `sum_tree`'s (Apache-2.0) use of the crate alone, not from Zed's `ztracing`:
//! all it needs is the `#[instrument(...)]` attribute. If a gpui bump needs more, add it from
//! the Apache-licensed caller in the same way.

use proc_macro::TokenStream;

/// Leaves the function as it is: no profiling span.
#[proc_macro_attribute]
pub fn instrument(_args: TokenStream, item: TokenStream) -> TokenStream {
    item
}
