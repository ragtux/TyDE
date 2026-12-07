//! The editor's colours: `tyde-highlight`'s light theme with its colours taken from the
//! app theme's tokens, so syntax and chrome agree (the Desk palette is the same on both
//! sides; this keeps them from drifting apart), and the conversion to gpui's text runs.

use crate::theme::Theme;
use gpui::{rgb, FontStyle, FontWeight, Hsla, Rgba};
use tyde_highlight::{Scope, Style};

/// sRGB bytes of a theme colour.
fn bytes(color: Hsla) -> [u8; 3] {
    let Rgba { r, g, b, .. } = color.to_rgb();
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    [byte(r), byte(g), byte(b)]
}

pub fn hsla(color: [u8; 3]) -> Hsla {
    rgb(u32::from_be_bytes([0, color[0], color[1], color[2]])).into()
}

/// The highlighter's theme in the app theme's colours.
pub fn syntax_theme(theme: &Theme) -> tyde_highlight::Theme {
    let mut t = tyde_highlight::Theme::default_light();
    t.text = bytes(theme.text);
    t.background = bytes(theme.paper);
    let recolour = |t: &mut tyde_highlight::Theme, scope: Scope, color: Hsla| {
        if let Some(style) = t.style(scope) {
            t.set(
                scope,
                Some(Style {
                    color: bytes(color),
                    ..style
                }),
            );
        }
    };
    for scope in [
        Scope::Link,
        Scope::Label,
        Scope::Reference,
        Scope::ListMarker,
        Scope::Function,
        Scope::Interpolated,
    ] {
        recolour(&mut t, scope, theme.accent);
    }
    for scope in [Scope::Raw, Scope::String] {
        recolour(&mut t, scope, theme.success);
    }
    for scope in [Scope::Escape, Scope::NamedArgument, Scope::DictKey] {
        recolour(&mut t, scope, theme.syntax_param);
    }
    for scope in [
        Scope::Math,
        Scope::MathDelimiter,
        Scope::MathOperator,
        Scope::MathGrouping,
        Scope::MathIdent,
        Scope::MathFunction,
    ] {
        recolour(&mut t, scope, theme.syntax_math);
    }
    recolour(&mut t, Scope::Error, theme.danger);
    for scope in [Scope::Heading, Scope::Strong, Scope::Emph, Scope::Term] {
        recolour(&mut t, scope, theme.text);
    }
    t
}

/// The weight and slant a style asks for.
pub fn font_shape(style: &Style) -> (FontWeight, FontStyle) {
    (
        if style.bold {
            FontWeight::BOLD
        } else {
            FontWeight::NORMAL
        },
        if style.italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        },
    )
}
