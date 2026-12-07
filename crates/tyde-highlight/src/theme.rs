//! Themes: a [`Style`] per [`Scope`], as plain data.

use crate::Scope;

/// How text of one scope is drawn.
#[derive(Debug, Copy, Clone, Eq, PartialEq, Hash, Default)]
pub struct Style {
    /// Foreground colour as sRGB bytes.
    pub color: [u8; 3],
    /// Bold weight.
    pub bold: bool,
    /// Italic style.
    pub italic: bool,
    /// Underlined.
    pub underline: bool,
}

impl Style {
    /// A plain style of the given colour.
    pub const fn color(color: [u8; 3]) -> Self {
        Style {
            color,
            bold: false,
            italic: false,
            underline: false,
        }
    }

    /// This style, bold.
    pub const fn bold(mut self) -> Self {
        self.bold = true;
        self
    }

    /// This style, italic.
    pub const fn italic(mut self) -> Self {
        self.italic = true;
        self
    }

    /// This style, underlined.
    pub const fn underline(mut self) -> Self {
        self.underline = true;
        self
    }
}

/// A mapping from every [`Scope`] to an optional [`Style`], plus the default text colour.
///
/// Scopes without a style draw in [`Theme::text`]. A theme is data: it can be built from
/// `(scope name, style)` pairs read from a file via [`Scope::from_name`] and [`Theme::set`].
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Theme {
    /// The colour of unhighlighted text.
    pub text: [u8; 3],
    /// The background the theme is designed for.
    pub background: [u8; 3],
    styles: [Option<Style>; Scope::COUNT],
}

/// Colours of the "Desk" design (`docs/design/*.dc.html`).
pub mod palette {
    /// Body text.
    pub const TEXT: [u8; 3] = [0x1F, 0x29, 0x33];
    /// The editor background.
    pub const WHITE: [u8; 3] = [0xFF, 0xFF, 0xFF];
    /// The background of the block under the caret.
    pub const SELECTED_BLOCK: [u8; 3] = [0xEE, 0xF1, 0xFB];
    /// The accent: functions, references, labels.
    pub const COBALT: [u8; 3] = [0x24, 0x43, 0xC2];
    /// Strings.
    pub const GREEN: [u8; 3] = [0x0B, 0x6B, 0x4F];
    /// Named-argument keys.
    pub const BROWN: [u8; 3] = [0x8A, 0x3B, 0x12];
    /// Math.
    pub const PURPLE: [u8; 3] = [0x6B, 0x2F, 0xA0];
    /// Comments. The mockups' muted grey `#7B8794` is only 3.7:1 on white, so comments use
    /// a darker grey of the same hue.
    pub const MUTED: [u8; 3] = [0x5A, 0x67, 0x76];
    /// Operators and raw text: secondary text in the mockups.
    pub const SECONDARY: [u8; 3] = [0x52, 0x60, 0x6D];
    /// Keywords and constants.
    pub const BERRY: [u8; 3] = [0x9E, 0x1C, 0x5C];
    /// Syntax errors.
    pub const RED: [u8; 3] = [0xB4, 0x23, 0x18];
}

impl Theme {
    /// A theme with no styles at all.
    pub const fn empty(text: [u8; 3], background: [u8; 3]) -> Self {
        Theme {
            text,
            background,
            styles: [None; Scope::COUNT],
        }
    }

    /// The default light theme, after the "Desk" mockups.
    pub fn default_light() -> Self {
        use palette::*;
        let mut t = Theme::empty(TEXT, WHITE);
        let plain = Style::color;
        t.set(Scope::Heading, Some(plain(TEXT).bold()));
        t.set(Scope::Strong, Some(plain(TEXT).bold()));
        t.set(Scope::Emph, Some(plain(TEXT).italic()));
        t.set(Scope::Link, Some(plain(COBALT).underline()));
        t.set(Scope::Raw, Some(plain(GREEN)));
        t.set(Scope::Label, Some(plain(COBALT)));
        t.set(Scope::Reference, Some(plain(COBALT)));
        t.set(Scope::ListMarker, Some(plain(COBALT)));
        t.set(Scope::Term, Some(plain(TEXT).bold()));
        t.set(Scope::Escape, Some(plain(BROWN)));
        for s in [
            Scope::Math,
            Scope::MathDelimiter,
            Scope::MathOperator,
            Scope::MathGrouping,
            Scope::MathIdent,
            Scope::MathFunction,
        ] {
            t.set(s, Some(plain(PURPLE)));
        }
        t.set(Scope::Keyword, Some(plain(BERRY).bold()));
        t.set(Scope::Constant, Some(plain(BERRY)));
        t.set(Scope::Operator, Some(plain(SECONDARY)));
        t.set(Scope::Punctuation, None);
        t.set(Scope::Number, Some(plain(BERRY)));
        t.set(Scope::String, Some(plain(GREEN)));
        t.set(Scope::Function, Some(plain(COBALT)));
        t.set(Scope::NamedArgument, Some(plain(BROWN)));
        t.set(Scope::DictKey, Some(plain(BROWN)));
        t.set(Scope::Interpolated, Some(plain(COBALT)));
        t.set(Scope::Comment, Some(plain(MUTED).italic()));
        t.set(Scope::Error, Some(plain(RED).underline()));
        t
    }

    /// The style of a scope, or `None` to draw it as plain text.
    pub fn style(&self, scope: Scope) -> Option<Style> {
        self.styles[scope as usize]
    }

    /// The style of a scope, falling back to plain text in [`Theme::text`].
    pub fn resolve(&self, scope: Option<Scope>) -> Style {
        scope
            .and_then(|s| self.style(s))
            .unwrap_or(Style::color(self.text))
    }

    /// Set or clear the style of a scope.
    pub fn set(&mut self, scope: Scope, style: Option<Style>) {
        self.styles[scope as usize] = style;
    }

    /// Every scope with its style.
    pub fn iter(&self) -> impl Iterator<Item = (Scope, Option<Style>)> + '_ {
        Scope::ALL.iter().map(|&s| (s, self.style(s)))
    }
}

impl Default for Theme {
    fn default() -> Self {
        Theme::default_light()
    }
}

/// The WCAG 2 contrast ratio between two sRGB colours, from 1 to 21.
pub fn contrast_ratio(a: [u8; 3], b: [u8; 3]) -> f64 {
    fn channel(c: u8) -> f64 {
        let c = c as f64 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }
    fn luminance([r, g, b]: [u8; 3]) -> f64 {
        0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
    }
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_light_meets_aa_on_both_backgrounds() {
        let theme = Theme::default_light();
        let colors = std::iter::once(("text", theme.text)).chain(
            theme
                .iter()
                .filter_map(|(s, st)| Some((s.name(), st?.color))),
        );
        for (name, color) in colors {
            for bg in [palette::WHITE, palette::SELECTED_BLOCK] {
                let ratio = contrast_ratio(color, bg);
                assert!(
                    ratio >= 4.5,
                    "{name} {color:02X?} on {bg:02X?}: {ratio:.2}:1"
                );
            }
        }
    }

    #[test]
    fn design_colours_are_used() {
        let t = Theme::default_light();
        assert_eq!(t.style(Scope::Function).unwrap().color, palette::COBALT);
        assert_eq!(t.style(Scope::Reference).unwrap().color, palette::COBALT);
        assert_eq!(t.style(Scope::String).unwrap().color, palette::GREEN);
        assert_eq!(t.style(Scope::NamedArgument).unwrap().color, palette::BROWN);
        assert_eq!(t.style(Scope::MathIdent).unwrap().color, palette::PURPLE);
        assert!(t.style(Scope::Heading).unwrap().bold);
        assert_eq!(t.resolve(None).color, palette::TEXT);
    }

    #[test]
    fn contrast_reference_values() {
        assert!((contrast_ratio([0; 3], [255; 3]) - 21.0).abs() < 1e-9);
        assert!((contrast_ratio([255; 3], [255; 3]) - 1.0).abs() < 1e-9);
        // The mockups' grey fails AA, hence palette::MUTED.
        assert!(contrast_ratio([0x7B, 0x87, 0x94], palette::WHITE) < 4.5);
    }
}
