//! Values as the Inspector reads and writes them: source text in, source text out.
//!
//! A control shows a value parsed from its source ([`parse_bool`], [`parse_str`],
//! [`parse_numeric`], [`color_rgb`]) and writes back the source of a new one ([`quote_str`],
//! [`step_numeric`]). Values that are not plain literals (`tokens.box-inset + 2pt`) give `None`,
//! and the control shows them read only.

use typst_syntax::ast;
use typst_syntax::SyntaxKind;

use crate::index::ValueKind;

/// The expression `code` is, if it is exactly one.
fn expr_of(code: &str) -> Option<typst_syntax::SyntaxNode> {
    let root = typst_syntax::parse_code(code.trim());
    if root.diagnosis().errors {
        return None;
    }
    let mut exprs = root
        .children()
        .filter(|c| !c.kind().is_trivia() && c.kind() != SyntaxKind::Semicolon);
    let first = exprs.next()?;
    if exprs.next().is_some() || first.cast::<ast::Expr>().is_none() {
        return None;
    }
    Some(first.clone())
}

/// `true` or `false`.
pub fn parse_bool(code: &str) -> Option<bool> {
    match code.trim() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

/// The contents of a string literal.
pub fn parse_str(code: &str) -> Option<String> {
    let node = expr_of(code)?;
    match node.cast::<ast::Expr>()? {
        ast::Expr::Str(s) => Some(s.get().to_string()),
        _ => None,
    }
}

/// `text` as a Typst string literal.
pub fn quote_str(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// How a one-line text field shows a value and writes it back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldFormat {
    /// A string literal, edited without its quotes and escapes; written back quoted.
    /// `none_when_empty`: the value was `none`, and an empty field writes `none` again.
    Str { none_when_empty: bool },
    /// A content block `[..]`, edited as the markup inside it; written back in brackets.
    Content { none_when_empty: bool },
    /// Any other expression, edited as written; a commit must parse as one expression.
    Code,
}

/// Why a field's text cannot be written back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldError {
    /// The text is not one expression (code), or not markup that closes (content).
    Invalid,
    /// Code needs some text.
    Empty,
}

/// What a one-line field shows for the value `code` of a parameter of `kind`, and how it
/// writes back. `None` when the value does not fit on one line (a body of several
/// paragraphs): a one-line field would lose its line breaks, so it stays read only.
pub fn field_text(code: &str, kind: &ValueKind) -> Option<(FieldFormat, String)> {
    let trimmed = code.trim();
    let (format, text) = if let Some(text) = parse_str(trimmed) {
        (
            FieldFormat::Str {
                none_when_empty: false,
            },
            text,
        )
    } else if let Some(inner) = content_inner(trimmed) {
        (
            FieldFormat::Content {
                none_when_empty: false,
            },
            inner.to_string(),
        )
    } else if trimmed == "none" && *kind == ValueKind::Content {
        (
            FieldFormat::Content {
                none_when_empty: true,
            },
            String::new(),
        )
    } else if trimmed == "none" && matches!(kind, ValueKind::String) {
        (
            FieldFormat::Str {
                none_when_empty: true,
            },
            String::new(),
        )
    } else {
        (FieldFormat::Code, trimmed.to_string())
    };
    (!text.contains('\n')).then_some((format, text))
}

/// The source a field's `text` writes in `format`, or why it cannot.
pub fn field_code(format: FieldFormat, text: &str) -> Result<String, FieldError> {
    match format {
        FieldFormat::Str { none_when_empty } if none_when_empty && text.is_empty() => {
            Ok("none".into())
        }
        FieldFormat::Str { .. } => Ok(quote_str(text)),
        FieldFormat::Content { none_when_empty } if none_when_empty && text.trim().is_empty() => {
            Ok("none".into())
        }
        FieldFormat::Content { .. } => {
            let code = format!("[{text}]");
            content_inner(&code)
                .map(|_| code.clone())
                .ok_or(FieldError::Invalid)
        }
        FieldFormat::Code => {
            let code = text.trim();
            if code.is_empty() {
                return Err(FieldError::Empty);
            }
            expr_of(code)
                .map(|_| code.to_string())
                .ok_or(FieldError::Invalid)
        }
    }
}

/// The markup inside `code` when `code` is exactly one content block without errors.
fn content_inner(code: &str) -> Option<&str> {
    let node = expr_of(code)?;
    if node.kind() != SyntaxKind::ContentBlock {
        return None;
    }
    code.strip_prefix('[')?.strip_suffix(']')
}

/// A number with its unit as written: `(10.5, "pt")`, `(3, "")`, `(-2, "mm")`.
pub fn parse_numeric(code: &str) -> Option<(f64, String)> {
    let code = code.trim();
    let (sign, rest) = match code.strip_prefix('-') {
        Some(rest) => (-1., rest.trim_start()),
        None => (1., code),
    };
    let node = expr_of(rest)?;
    match node.cast::<ast::Expr>()? {
        ast::Expr::Int(i) => Some((sign * i.get() as f64, String::new())),
        ast::Expr::Float(f) => Some((sign * f.get(), String::new())),
        ast::Expr::Numeric(n) => {
            let (value, _) = n.get();
            // The unit as written, so `cm` stays `cm`.
            let digits = rest.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%');
            Some((sign * value, rest[digits.len()..].to_string()))
        }
        _ => None,
    }
}

/// How far one click of a stepper moves a value in `unit`.
fn step_for(unit: &str, kind: &ValueKind) -> f64 {
    match unit {
        "pt" => 0.5,
        "mm" => 1.,
        "cm" | "in" => 0.1,
        "em" => 0.05,
        "%" => 5.,
        "deg" => 15.,
        "rad" => 0.1,
        "fr" => 1.,
        _ if *kind == ValueKind::Float => 0.1,
        _ => 1.,
    }
}

/// `code` (a plain number or length) moved one step up or down, as source; never below zero
/// when it was not. `None` when `code` is not a plain numeric literal.
pub fn step_numeric(code: &str, kind: &ValueKind, up: bool) -> Option<String> {
    let (value, unit) = parse_numeric(code)?;
    let step = step_for(&unit, kind);
    // A step lands on the step's grid: 10.3pt goes up to 10.5pt, not 10.8pt.
    let at = value / step;
    let mut next = if up {
        ((at + 1e-9).floor() + 1.) * step
    } else {
        ((at - 1e-9).ceil() - 1.) * step
    };
    if value >= 0. && next < 0. {
        next = 0.;
    }
    Some(format_number(next, &unit, kind))
}

/// `value` with `unit`, without float noise or needless zeros; an int stays an int.
pub fn format_number(value: f64, unit: &str, kind: &ValueKind) -> String {
    if unit.is_empty() && *kind == ValueKind::Int {
        return format!("{}", value.round() as i64);
    }
    let mut text = format!("{:.4}", value);
    while text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        if unit.is_empty() && *kind == ValueKind::Float {
            text.push('0');
        } else {
            text.pop();
        }
    }
    if text == "-0" {
        text = "0".into();
    }
    format!("{text}{unit}")
}

/// Typst's named colours.
const NAMED: &[(&str, u32)] = &[
    ("black", 0x000000),
    ("gray", 0xaaaaaa),
    ("silver", 0xdddddd),
    ("white", 0xffffff),
    ("navy", 0x001f3f),
    ("blue", 0x0074d9),
    ("aqua", 0x7fdbff),
    ("teal", 0x39cccc),
    ("eastern", 0x239dad),
    ("purple", 0xb10dc9),
    ("fuchsia", 0xf012be),
    ("maroon", 0x85144b),
    ("red", 0xff4136),
    ("orange", 0xff851b),
    ("yellow", 0xffdc00),
    ("olive", 0x3d9970),
    ("green", 0x2ecc40),
    ("lime", 0x01ff70),
];

/// The colour `code` stands for, as `0xRRGGBB`, when it is one that syntax shows: `rgb("#hex")`,
/// `rgb(r, g, b)` (ints or percentages), `luma(n)`, a named colour, and `.lighten(p%)` /
/// `.darken(p%)` on one of these.
pub fn color_rgb(code: &str) -> Option<u32> {
    let node = expr_of(code)?;
    color_of(node.cast::<ast::Expr>()?)
}

fn color_of(expr: ast::Expr) -> Option<u32> {
    match expr {
        ast::Expr::Ident(id) => NAMED
            .iter()
            .find(|(n, _)| *n == id.get().as_str())
            .map(|(_, c)| *c),
        ast::Expr::FuncCall(call) => {
            let args: Vec<ast::Expr> = call
                .args()
                .items()
                .filter_map(|a| match a {
                    ast::Arg::Pos(e) => Some(e),
                    _ => None,
                })
                .collect();
            match call.callee() {
                ast::Expr::Ident(id) if id.get() == "rgb" => match args.as_slice() {
                    [ast::Expr::Str(s)] => hex(&s.get()),
                    [r, g, b] | [r, g, b, _] => {
                        let c = |e: &ast::Expr| channel(*e);
                        Some((c(r)? << 16) | (c(g)? << 8) | c(b)?)
                    }
                    _ => None,
                },
                ast::Expr::Ident(id) if id.get() == "luma" => match args.as_slice() {
                    [e] => {
                        let l = channel(*e)?;
                        Some((l << 16) | (l << 8) | l)
                    }
                    _ => None,
                },
                ast::Expr::FieldAccess(access) => {
                    let base = color_of(access.target())?;
                    let amount = match args.as_slice() {
                        [ast::Expr::Numeric(n)] if n.get().1 == ast::Unit::Percent => {
                            n.get().0 / 100.
                        }
                        _ => return None,
                    };
                    let mix = |toward: f64| {
                        let ch = |shift: u32| {
                            let v = ((base >> shift) & 0xff) as f64;
                            ((v + (toward - v) * amount).round().clamp(0., 255.) as u32) << shift
                        };
                        ch(16) | ch(8) | ch(0)
                    };
                    match access.field().get().as_str() {
                        "lighten" => Some(mix(255.)),
                        "darken" => Some(mix(0.)),
                        _ => None,
                    }
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// A channel: an int 0–255 or a percentage.
fn channel(expr: ast::Expr) -> Option<u32> {
    match expr {
        ast::Expr::Int(i) => u32::try_from(i.get()).ok().filter(|v| *v <= 255),
        ast::Expr::Numeric(n) if n.get().1 == ast::Unit::Percent => {
            Some((n.get().0 / 100. * 255.).round().clamp(0., 255.) as u32)
        }
        _ => None,
    }
}

/// `#rgb`, `#rrggbb`, `#rrggbbaa` (alpha dropped).
fn hex(text: &str) -> Option<u32> {
    let digits = text.strip_prefix('#').unwrap_or(text);
    // ASCII hex digits only: no sign (`from_str_radix` takes a `+`), and byte slicing is safe.
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let full: String = match digits.len() {
        // `#rgb` and `#rgba`: each digit doubled, alpha dropped.
        3 | 4 => digits[..3].chars().flat_map(|c| [c, c]).collect(),
        // `#rrggbb` and `#rrggbbaa`: alpha dropped.
        6 | 8 => digits[..6].to_string(),
        _ => return None,
    };
    u32::from_str_radix(&full, 16).ok()
}

/// The keys of the theme tokens `text` reads (`tokens.note`, `tokens.box-inset`), in order of
/// first use, each once. A read of a nested entry gives its whole path (`colors.ink`); one
/// followed by a method call (`tokens.note.lighten(..)`) gives the path with the method, which
/// [`crate::ProjectIndex::tokens_read`] resolves against the known keys.
pub fn token_reads(text: &str) -> Vec<String> {
    let root = typst_syntax::parse(text);
    let mut out = Vec::new();
    collect_reads(&root, &mut out);
    out
}

fn collect_reads(node: &typst_syntax::SyntaxNode, out: &mut Vec<String>) {
    if node.kind() == SyntaxKind::FieldAccess {
        let text = node.full_text();
        if let Some(path) = text.strip_prefix(&format!("{}.", crate::TOKENS_BINDING)) {
            let path = path.to_string();
            if !out.contains(&path) {
                out.push(path);
            }
            return;
        }
    }
    for child in node.children() {
        collect_reads(child, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_colours_are_ascii_hex_digits_only() {
        assert_eq!(color_rgb("rgb(\"#aéééx\")"), None);
        assert_eq!(color_rgb("rgb(\"#ééé\")"), None);
        assert_eq!(color_rgb("rgb(\"#+abcde\")"), None);
        assert_eq!(color_rgb("rgb(\"#+ab\")"), None);
        assert_eq!(color_rgb("rgb(\"#12345\")"), None);
        assert_eq!(color_rgb("rgb(\"#abc\")"), Some(0xaabbcc));
        assert_eq!(color_rgb("rgb(\"#abcd\")"), Some(0xaabbcc));
        assert_eq!(color_rgb("rgb(\"#A1b2C3\")"), Some(0xa1b2c3));
        assert_eq!(color_rgb("rgb(\"#a1b2c3ff\")"), Some(0xa1b2c3));
        assert_eq!(color_rgb("rgb(\"a1b2c3\")"), Some(0xa1b2c3));
    }

    #[test]
    fn reads_literals() {
        assert_eq!(parse_bool(" true"), Some(true));
        assert_eq!(parse_bool("x"), None);
        assert_eq!(parse_str("\"a\\\"b\""), Some("a\"b".into()));
        assert_eq!(parse_str("[a]"), None);
        assert_eq!(quote_str("a\"b\\"), "\"a\\\"b\\\\\"");
        assert_eq!(parse_numeric("10.5pt"), Some((10.5, "pt".into())));
        assert_eq!(parse_numeric("-2mm"), Some((-2., "mm".into())));
        assert_eq!(parse_numeric("12%"), Some((12., "%".into())));
        assert_eq!(parse_numeric("3"), Some((3., "".into())));
        assert_eq!(parse_numeric("tokens.x + 2pt"), None);
        assert_eq!(parse_numeric("1pt 2pt"), None);
    }

    #[test]
    fn fields_show_and_write_values() {
        let s = ValueKind::String;
        let c = ValueKind::Content;
        let none_str = FieldFormat::Str {
            none_when_empty: false,
        };
        let content = FieldFormat::Content {
            none_when_empty: false,
        };
        // A string edits unquoted and goes back quoted and escaped.
        assert_eq!(
            field_text("\"Say \\\"hi\\\"\"", &s),
            Some((none_str, "Say \"hi\"".into()))
        );
        assert_eq!(
            field_code(none_str, "a \"b\""),
            Ok("\"a \\\"b\\\"\"".into())
        );
        // Content edits as its markup.
        assert_eq!(
            field_text("[Calibration *first*]", &c),
            Some((content, "Calibration *first*".into()))
        );
        assert_eq!(
            field_code(content, "New *title*"),
            Ok("[New *title*]".into())
        );
        assert_eq!(field_code(content, "broken ]"), Err(FieldError::Invalid));
        // `none` for content or a string: empty, and empty writes `none` again.
        let (format, text) = field_text("none", &c).unwrap();
        assert_eq!(text, "");
        assert_eq!(field_code(format, ""), Ok("none".into()));
        assert_eq!(field_code(format, "T"), Ok("[T]".into()));
        let (format, _) = field_text("none", &s).unwrap();
        assert_eq!(field_code(format, "x"), Ok("\"x\"".into()));
        // Code edits raw and must parse.
        assert_eq!(
            field_text(" tokens.box-inset + 2pt ", &ValueKind::Length),
            Some((FieldFormat::Code, "tokens.box-inset + 2pt".into()))
        );
        assert_eq!(
            field_code(FieldFormat::Code, "1pt +"),
            Err(FieldError::Invalid)
        );
        assert_eq!(
            field_code(FieldFormat::Code, "1pt 2pt"),
            Err(FieldError::Invalid)
        );
        assert_eq!(field_code(FieldFormat::Code, " "), Err(FieldError::Empty));
        assert_eq!(field_code(FieldFormat::Code, "12pt "), Ok("12pt".into()));
        // Several lines do not fit a one-line field.
        assert_eq!(field_text("[One.\n\nTwo.]", &c), None);
        assert_eq!(field_text("(\n  a: 1,\n)", &ValueKind::Unknown), None);
    }

    #[test]
    fn steps_numbers() {
        let len = ValueKind::Length;
        assert_eq!(step_numeric("10pt", &len, true).as_deref(), Some("10.5pt"));
        assert_eq!(
            step_numeric("10.3pt", &len, true).as_deref(),
            Some("10.5pt")
        );
        assert_eq!(step_numeric("0pt", &len, false).as_deref(), Some("0pt"));
        assert_eq!(step_numeric("25mm", &len, false).as_deref(), Some("24mm"));
        assert_eq!(step_numeric("0.65em", &len, true).as_deref(), Some("0.7em"));
        assert_eq!(
            step_numeric("2", &ValueKind::Int, true).as_deref(),
            Some("3")
        );
        assert_eq!(
            step_numeric("1.5", &ValueKind::Float, false).as_deref(),
            Some("1.4")
        );
        assert_eq!(
            step_numeric("12%", &ValueKind::Ratio, true).as_deref(),
            Some("15%")
        );
        assert_eq!(step_numeric("auto", &len, true), None);
    }

    #[test]
    fn reads_colours() {
        assert_eq!(color_rgb("rgb(\"#2f5878\")"), Some(0x2f5878));
        assert_eq!(color_rgb("rgb(\"#abc\")"), Some(0xaabbcc));
        assert_eq!(color_rgb("rgb(255, 0, 10)"), Some(0xff000a));
        assert_eq!(color_rgb("luma(40)"), Some(0x282828));
        assert_eq!(color_rgb("red"), Some(0xff4136));
        assert_eq!(color_rgb("black.lighten(50%)"), Some(0x808080));
        assert_eq!(color_rgb("tokens.ink"), None);
    }

    #[test]
    fn finds_token_reads() {
        let text = "#let c(body) = block(fill: tokens.note.lighten(90%), inset: tokens.box-inset, stroke: tokens.note)[#body]";
        assert_eq!(token_reads(text), ["note.lighten", "box-inset", "note"]);
    }
}
