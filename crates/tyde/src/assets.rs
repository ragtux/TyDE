//! Files compiled into the binary.
//!
//! The three families of the "Desk" look are bundled as one static file per weight, so the
//! window looks the same on a machine that has none of them installed. Static files, not
//! variable fonts: gpui at the pinned commit draws a variable font at its default weight
//! whatever weight is asked for. All three are under the SIL Open Font License 1.1; the
//! licences sit beside the files in `assets/fonts`.

use std::borrow::Cow;

/// The interface: toolbar, panels, status bar.
pub const UI_FONT: &str = "Inter";
/// Source text, and code shown in the interface.
pub const MONO_FONT: &str = "JetBrains Mono";
/// The serif of the interface (the toolbar's mark); pages are typeset by Typst in the
/// document's own fonts.
pub const SERIF_FONT: &str = "Source Serif 4";

macro_rules! font {
    ($file:literal) => {
        Cow::Borrowed(include_bytes!(concat!("../assets/fonts/", $file)).as_slice())
    };
}

/// The faces registered with the text system at startup.
pub fn fonts() -> Vec<Cow<'static, [u8]>> {
    vec![
        font!("Inter-Regular.ttf"),
        font!("Inter-Italic.ttf"),
        font!("Inter-Medium.ttf"),
        font!("Inter-SemiBold.ttf"),
        font!("Inter-Bold.ttf"),
        font!("JetBrainsMono-Regular.ttf"),
        font!("JetBrainsMono-Italic.ttf"),
        font!("JetBrainsMono-Medium.ttf"),
        font!("JetBrainsMono-SemiBold.ttf"),
        font!("JetBrainsMono-Bold.ttf"),
        font!("SourceSerif4-Regular.ttf"),
        font!("SourceSerif4-It.ttf"),
        font!("SourceSerif4-Semibold.ttf"),
        font!("SourceSerif4-SemiboldIt.ttf"),
        font!("SourceSerif4-Bold.ttf"),
    ]
}
