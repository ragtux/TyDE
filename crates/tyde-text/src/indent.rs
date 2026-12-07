//! How a document indents: the width of one level and whether a level is a
//! tab or spaces. Ported from weep's `weep-text::indent`, with Typst's own
//! convention (two spaces) as the default rather than Fleet's four.

/// One indentation level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Indent {
    /// Columns per level; also the width a tab character displays at.
    pub width: usize,
    /// Write a level as one tab instead of spaces.
    pub use_tabs: bool,
}

impl Default for Indent {
    /// Two spaces, what Typst's own documentation and packages use.
    fn default() -> Self {
        Indent::spaces(2)
    }
}

impl Indent {
    pub fn spaces(width: usize) -> Indent {
        Indent {
            width: width.max(1),
            use_tabs: false,
        }
    }

    pub fn tabs(width: usize) -> Indent {
        Indent {
            width: width.max(1),
            use_tabs: true,
        }
    }

    /// The text of one level.
    pub fn unit(&self) -> String {
        if self.use_tabs {
            "\t".to_string()
        } else {
            " ".repeat(self.width)
        }
    }

    /// The display width of some leading whitespace, tabs stopping at
    /// multiples of [`Indent::width`].
    pub fn columns(&self, whitespace: &str) -> usize {
        // `width` is a public field: a zero set directly counts as one.
        let width = self.width.max(1);
        whitespace.chars().fold(0, |col, c| match c {
            '\t' => (col / width + 1) * width,
            _ => col + 1,
        })
    }

    /// What `text` indents with, read off its lines: tabs (shown four
    /// columns wide) when more indented lines start with a tab than with
    /// spaces, else the most common positive difference in leading spaces
    /// between consecutive non-blank lines (2, then 4, then 8 win ties).
    /// `None` when no line is indented.
    pub fn detect(text: &str) -> Option<Indent> {
        let mut tab_lines = 0usize;
        let mut space_lines = 0usize;
        let mut deltas = [0usize; 9];
        let mut prev_indent: Option<usize> = None;
        for line in text.lines().take(10_000) {
            if line.trim().is_empty() {
                continue;
            }
            if line.starts_with('\t') {
                tab_lines += 1;
                prev_indent = None;
                continue;
            }
            let spaces = line.chars().take_while(|c| *c == ' ').count();
            if spaces > 0 {
                space_lines += 1;
            }
            if let Some(prev) = prev_indent {
                let delta = spaces.abs_diff(prev);
                if (1..=8).contains(&delta) {
                    deltas[delta] += 1;
                }
            }
            prev_indent = Some(spaces);
        }
        if tab_lines == 0 && space_lines == 0 {
            return None;
        }
        if tab_lines > space_lines {
            return Some(Indent::tabs(4));
        }
        // `max_by_key` keeps the last of equal keys, so the preferred widths
        // come last.
        let best = [7usize, 6, 5, 1, 3, 8, 4, 2]
            .into_iter()
            .filter(|w| deltas[*w] > 0)
            .max_by_key(|w| deltas[*w])?;
        Some(Indent::spaces(best))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_two_and_four_spaces_and_tabs() {
        assert_eq!(
            Indent::detect("#let f() = {\n  x\n  if y {\n    z\n  }\n}\n"),
            Some(Indent::spaces(2))
        );
        assert_eq!(Indent::detect("#{\n    x\n}\n"), Some(Indent::spaces(4)));
        assert_eq!(
            Indent::detect("#{\n\tx\n\tif y {\n\t\tz\n\t}\n}\n"),
            Some(Indent::tabs(4))
        );
        assert_eq!(Indent::detect("a\nb\n"), None);
        // A tie between 2 and 4 goes to 2.
        assert_eq!(Indent::detect("a\n  b\n      c\n"), Some(Indent::spaces(2)));
    }

    #[test]
    fn units_and_columns() {
        assert_eq!(Indent::spaces(2).unit(), "  ");
        assert_eq!(Indent::tabs(4).unit(), "\t");
        assert_eq!(Indent::tabs(4).columns("\t  "), 6);
        assert_eq!(Indent::spaces(4).columns(" \t"), 4);
    }

    #[test]
    fn a_zero_width_set_directly_does_not_divide_by_zero() {
        let zero = Indent {
            width: 0,
            use_tabs: true,
        };
        assert_eq!(zero.columns(" \t\t"), 3);
    }
}
