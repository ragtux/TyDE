//! The component and token index: what the Inspector shows a form for.
//!
//! Components are the top-level `#let name(params) = ...` functions of `components/*.typ`;
//! tokens are the entries of the `#let tokens = (...)` dictionary in the theme file. Both are
//! read from syntax alone (nothing is evaluated), so kinds are inferred from default literals.

use std::ops::Range;
use std::path::{Path, PathBuf};

use typst_syntax::ast;
use typst_syntax::{LinkedNode, SyntaxKind};

/// What kind of value a parameter or token holds, as far as the source shows. Drives which
/// Inspector control is used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValueKind {
    /// A string literal: `"note"`.
    String,
    /// `true` / `false`.
    Bool,
    /// An integer literal.
    Int,
    /// A float literal.
    Float,
    /// A length: `11pt`, `2.5cm`, `0.65em`, or a sum of lengths.
    Length,
    /// A ratio: `50%`.
    Ratio,
    /// An angle: `90deg`.
    Angle,
    /// A fraction: `1fr`.
    Fraction,
    /// A colour: `rgb(..)`, `luma(..)`, `red`, `color.mix(..)`, `blue.lighten(..)`.
    Color,
    /// A content block: `[...]`.
    Content,
    /// One of a fixed set of strings, from a doc hint such as `/// kind: "note" | "warning"`.
    Enum(Vec<String>),
    /// An array literal.
    Array,
    /// Anything else, including `none` and `auto` defaults and parameters without a default.
    Unknown,
}

/// How a parameter is passed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamMode {
    /// Positional: `body`.
    Positional,
    /// Named with a default: `title: none`.
    Named,
    /// An argument sink: `..args`.
    Sink,
}

/// One parameter of a component.
#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    /// The parameter name (the sink's name for `..args`; empty for a bare `..`).
    pub name: String,
    /// Positional, named or sink.
    pub mode: ParamMode,
    /// Source text of the default value (named parameters only).
    pub default: Option<String>,
    /// Inferred kind, from a doc hint if there is one, else from the default literal.
    pub kind: ValueKind,
}

/// A component: a top-level function definition in a component file.
#[derive(Debug, Clone, PartialEq)]
pub struct Component {
    /// The function name, as called from content files.
    pub name: String,
    /// The component file it is defined in.
    pub file: PathBuf,
    /// Byte range of the definition, from the `#` of `#let` to the end of the body.
    pub range: Range<usize>,
    /// The comment lines immediately above the definition, markers stripped and kind hints
    /// removed, joined with newlines. Empty if there is none.
    pub doc: String,
    /// The parameters in declaration order.
    pub params: Vec<Param>,
    /// The theme tokens its definition reads, as written after `tokens.` (see
    /// [`crate::value::token_reads`]); [`crate::ProjectIndex::tokens_read`] resolves them.
    pub reads: Vec<String>,
}

impl Component {
    /// The parameter with this name, if any.
    pub fn param(&self, name: &str) -> Option<&Param> {
        self.params.iter().find(|p| p.name == name)
    }
}

/// One entry of the theme's tokens dictionary.
#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    /// The key. Nested dictionaries are flattened with dots: `colors.accent`.
    pub key: String,
    /// Source text of the value.
    pub value: String,
    /// Byte range of the value in the theme file (what an edit replaces).
    pub value_range: Range<usize>,
    /// Inferred kind of the value.
    pub kind: ValueKind,
}

/// The name of the dictionary binding [`index_tokens`] looks for.
pub const TOKENS_BINDING: &str = "tokens";

/// Lists the top-level function definitions of a component file.
///
/// Only `#let name(params) = ...` at the top level of the file count; plain value bindings and
/// names starting with `_` (helpers by convention) are skipped. `file` is stored on each
/// component as given.
pub fn index_components(file: &Path, text: &str) -> Vec<Component> {
    let root = typst_syntax::parse(text);
    let root = LinkedNode::new(&root);
    let children: Vec<LinkedNode> = root.children().collect();
    let mut out = Vec::new();
    for (i, child) in children.iter().enumerate() {
        let Some(binding) = child.cast::<ast::LetBinding>() else {
            continue;
        };
        let ast::LetBindingKind::Closure(name) = binding.kind() else {
            continue;
        };
        let name = name.get().to_string();
        if name.is_empty() || name.starts_with('_') {
            continue;
        }
        let Some(closure) = child.children().find(|c| c.kind() == SyntaxKind::Closure) else {
            continue;
        };
        let start = match i.checked_sub(1).map(|j| &children[j]) {
            Some(prev) if prev.kind() == SyntaxKind::Hash => prev.offset(),
            _ => child.offset(),
        };
        let (doc, hints) = split_doc(&doc_lines(&children, i));
        let params = closure
            .children()
            .find(|c| c.kind() == SyntaxKind::Params)
            .map(|params| read_params(&params, text, &hints))
            .unwrap_or_default();
        let range = start..child.range().end;
        out.push(Component {
            name,
            file: file.to_path_buf(),
            reads: crate::value::token_reads(&text[range.clone()]),
            range,
            doc,
            params,
        });
    }
    out
}

/// Lists the entries of the top-level `#let tokens = (...)` dictionary of a theme file.
pub fn index_tokens(text: &str) -> Vec<Token> {
    let root = typst_syntax::parse(text);
    let root = LinkedNode::new(&root);
    let mut out = Vec::new();
    for child in root.children() {
        let Some(binding) = child.cast::<ast::LetBinding>() else {
            continue;
        };
        let ast::LetBindingKind::Normal(ast::Pattern::Normal(ast::Expr::Ident(ident))) =
            binding.kind()
        else {
            continue;
        };
        if ident.get() != TOKENS_BINDING {
            continue;
        }
        if let Some(dict) = child.children().find(|c| c.kind() == SyntaxKind::Dict) {
            read_dict(&dict, "", text, &mut out);
        }
        break;
    }
    out
}

fn read_dict(dict: &LinkedNode, prefix: &str, text: &str, out: &mut Vec<Token>) {
    for item in dict.children() {
        let key = match item.kind() {
            SyntaxKind::Named => item
                .cast::<ast::Named>()
                .map(|n| n.name().get().to_string()),
            SyntaxKind::Keyed => item.cast::<ast::Keyed>().and_then(|k| match k.key() {
                ast::Expr::Str(s) => Some(s.get().to_string()),
                _ => None,
            }),
            _ => None,
        };
        let (Some(key), Some(value)) = (key, last_expr(&item)) else {
            continue;
        };
        let key = if prefix.is_empty() {
            key
        } else {
            format!("{prefix}.{key}")
        };
        if value.kind() == SyntaxKind::Dict {
            read_dict(&value, &key, text, out);
            continue;
        }
        let kind = value
            .cast::<ast::Expr>()
            .map(infer_kind)
            .unwrap_or(ValueKind::Unknown);
        out.push(Token {
            key,
            value: text[value.range()].to_string(),
            value_range: value.range(),
            kind,
        });
    }
}

/// The last child of `node` that is an expression (the value of a `Named` or `Keyed`).
fn last_expr<'a>(node: &LinkedNode<'a>) -> Option<LinkedNode<'a>> {
    node.children()
        .rev()
        .find(|c| c.cast::<ast::Expr>().is_some())
}

fn read_params(params: &LinkedNode, text: &str, hints: &[(String, ValueKind)]) -> Vec<Param> {
    let hint = |name: &str| {
        hints
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, k)| k.clone())
    };
    let mut out = Vec::new();
    for child in params.children() {
        let Some(param) = child.cast::<ast::Param>() else {
            continue;
        };
        let p = match param {
            ast::Param::Pos(pattern) => {
                let name = match pattern {
                    ast::Pattern::Normal(ast::Expr::Ident(id)) => id.get().to_string(),
                    _ => text[child.range()].to_string(),
                };
                Param {
                    kind: hint(&name).unwrap_or(ValueKind::Unknown),
                    name,
                    mode: ParamMode::Positional,
                    default: None,
                }
            }
            ast::Param::Named(named) => {
                let name = named.name().get().to_string();
                let value = last_expr(&child);
                Param {
                    kind: hint(&name).unwrap_or_else(|| infer_kind(named.expr())),
                    default: value.map(|v| text[v.range()].to_string()),
                    name,
                    mode: ParamMode::Named,
                }
            }
            ast::Param::Spread(spread) => Param {
                name: spread
                    .sink_ident()
                    .map(|i| i.get().to_string())
                    .unwrap_or_default(),
                mode: ParamMode::Sink,
                default: None,
                kind: ValueKind::Unknown,
            },
        };
        out.push(p);
    }
    out
}

/// The comment lines directly above `children[index]` (skipping the `#` of `#let`), markers
/// stripped, in source order. A blank line or any other node ends the block.
fn doc_lines(children: &[LinkedNode], index: usize) -> Vec<String> {
    let mut i = index;
    if i > 0 && children[i - 1].kind() == SyntaxKind::Hash {
        i -= 1;
    }
    let mut lines = Vec::new();
    while i > 0 {
        i -= 1;
        let node = &children[i];
        match node.kind() {
            SyntaxKind::Space => {
                if node.leaf_text().chars().filter(|&c| c == '\n').count() > 1 {
                    break;
                }
            }
            SyntaxKind::LineComment => {
                let t = node.leaf_text();
                let t = t.trim_start_matches('/');
                lines.push(t.strip_prefix(' ').unwrap_or(t).trim_end().to_string());
            }
            // In markup, the space before a comment can also be a parbreak.
            _ => break,
        }
    }
    lines.reverse();
    lines
}

/// Splits doc lines into prose and parameter kind hints (`name: "a" | "b"` or `name: length`).
fn split_doc(lines: &[String]) -> (String, Vec<(String, ValueKind)>) {
    let mut prose = Vec::new();
    let mut hints = Vec::new();
    for line in lines {
        match parse_hint(line) {
            Some(hint) => hints.push(hint),
            None => prose.push(line.as_str()),
        }
    }
    (prose.join("\n").trim().to_string(), hints)
}

/// Parses a kind hint line: `ident: "a" | "b" | ...` (two or more options) or `ident: <kind>`
/// where `<kind>` is one of `string bool int float length ratio angle color content array`.
fn parse_hint(line: &str) -> Option<(String, ValueKind)> {
    let (name, rest) = line.split_once(':')?;
    let name = name.trim();
    if !typst_syntax::is_ident(name) {
        return None;
    }
    let rest = rest.trim();
    let kind = match rest {
        "string" | "str" => ValueKind::String,
        "bool" => ValueKind::Bool,
        "int" => ValueKind::Int,
        "float" => ValueKind::Float,
        "length" => ValueKind::Length,
        "ratio" => ValueKind::Ratio,
        "angle" => ValueKind::Angle,
        "color" => ValueKind::Color,
        "content" => ValueKind::Content,
        "array" => ValueKind::Array,
        _ => {
            let options: Option<Vec<String>> = rest
                .split('|')
                .map(|o| {
                    let o = o.trim();
                    let inner = o.strip_prefix('"')?.strip_suffix('"')?;
                    (!inner.contains('"')).then(|| inner.to_string())
                })
                .collect();
            let options = options?;
            if options.len() < 2 {
                return None;
            }
            ValueKind::Enum(options)
        }
    };
    Some((name.to_string(), kind))
}

/// Typst's predefined colour constants.
const NAMED_COLORS: &[&str] = &[
    "black", "gray", "silver", "white", "navy", "blue", "aqua", "teal", "eastern", "purple",
    "fuchsia", "maroon", "red", "orange", "yellow", "olive", "green", "lime",
];

/// Functions whose call results in a colour.
const COLOR_CONSTRUCTORS: &[&str] = &["rgb", "luma", "cmyk", "oklab", "oklch", "color"];

/// Colour methods that return a colour.
const COLOR_METHODS: &[&str] = &[
    "lighten",
    "darken",
    "saturate",
    "desaturate",
    "negate",
    "rotate",
    "mix",
    "transparentize",
    "opacify",
    "linear-rgb",
    "hsl",
    "hsv",
];

/// Infers a value kind from an expression's syntax.
pub fn infer_kind(expr: ast::Expr) -> ValueKind {
    use ast::Expr as E;
    match expr {
        E::Str(_) => ValueKind::String,
        E::Bool(_) => ValueKind::Bool,
        E::Int(_) => ValueKind::Int,
        E::Float(_) => ValueKind::Float,
        E::Numeric(n) => match n.get().1 {
            ast::Unit::Pt | ast::Unit::Mm | ast::Unit::Cm | ast::Unit::In | ast::Unit::Em => {
                ValueKind::Length
            }
            ast::Unit::Percent => ValueKind::Ratio,
            ast::Unit::Deg | ast::Unit::Rad => ValueKind::Angle,
            ast::Unit::Fr => ValueKind::Fraction,
        },
        E::ContentBlock(_) => ValueKind::Content,
        E::Array(_) => ValueKind::Array,
        E::Ident(id) if NAMED_COLORS.contains(&id.get().as_str()) => ValueKind::Color,
        E::FieldAccess(access) => match access.target() {
            E::Ident(id) if id.get() == "color" => ValueKind::Color,
            _ => ValueKind::Unknown,
        },
        E::FuncCall(call) => match call.callee() {
            E::Ident(id) if COLOR_CONSTRUCTORS.contains(&id.get().as_str()) => ValueKind::Color,
            E::FieldAccess(access) => {
                let method = access.field();
                let target = infer_kind(access.target());
                let on_color_module =
                    matches!(access.target(), E::Ident(id) if id.get() == "color");
                if on_color_module
                    || (target == ValueKind::Color
                        && COLOR_METHODS.contains(&method.get().as_str()))
                {
                    ValueKind::Color
                } else {
                    ValueKind::Unknown
                }
            }
            _ => ValueKind::Unknown,
        },
        E::Parenthesized(p) => infer_kind(p.expr()),
        E::Unary(u) => match infer_kind(u.expr()) {
            k @ (ValueKind::Int
            | ValueKind::Float
            | ValueKind::Length
            | ValueKind::Ratio
            | ValueKind::Angle) => k,
            _ => ValueKind::Unknown,
        },
        E::Binary(b) if matches!(b.op(), ast::BinOp::Add | ast::BinOp::Sub) => {
            let (l, r) = (infer_kind(b.lhs()), infer_kind(b.rhs()));
            if l == ValueKind::Length && r == ValueKind::Length {
                ValueKind::Length
            } else {
                ValueKind::Unknown
            }
        }
        _ => ValueKind::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind_of(code: &str) -> ValueKind {
        let tokens = index_tokens(&format!("#let tokens = (v: {code})"));
        assert_eq!(tokens.len(), 1, "{code}");
        tokens[0].kind.clone()
    }

    #[test]
    fn infers_kinds_from_literals() {
        assert_eq!(kind_of("\"a\""), ValueKind::String);
        assert_eq!(kind_of("true"), ValueKind::Bool);
        assert_eq!(kind_of("3"), ValueKind::Int);
        assert_eq!(kind_of("1.5"), ValueKind::Float);
        assert_eq!(kind_of("11pt"), ValueKind::Length);
        assert_eq!(kind_of("0.65em"), ValueKind::Length);
        assert_eq!(kind_of("1em + 2pt"), ValueKind::Length);
        assert_eq!(kind_of("-2mm"), ValueKind::Length);
        assert_eq!(kind_of("50%"), ValueKind::Ratio);
        assert_eq!(kind_of("90deg"), ValueKind::Angle);
        assert_eq!(kind_of("1fr"), ValueKind::Fraction);
        assert_eq!(kind_of("rgb(\"#2a56c6\")"), ValueKind::Color);
        assert_eq!(kind_of("luma(40)"), ValueKind::Color);
        assert_eq!(kind_of("red"), ValueKind::Color);
        assert_eq!(kind_of("red.lighten(20%)"), ValueKind::Color);
        assert_eq!(kind_of("color.mix(red, blue)"), ValueKind::Color);
        assert_eq!(kind_of("[hello]"), ValueKind::Content);
        assert_eq!(kind_of("(\"a\", \"b\")"), ValueKind::Array);
        assert_eq!(kind_of("none"), ValueKind::Unknown);
        assert_eq!(kind_of("auto"), ValueKind::Unknown);
        assert_eq!(kind_of("foo(1)"), ValueKind::Unknown);
    }

    const CALLOUT: &str = r##"#import "../theme.typ": tokens

// A helper, not a component.
#let _shade(c) = c.lighten(80%)
#let palette = (note: blue)

/// A highlighted box.
/// Use it sparingly.
/// kind: "note" | "warning" | "tip"
/// title: content
#let callout(kind: "note", title: none, inset: 10pt, fill: rgb("#eef"), body) = {
  block(fill: fill, inset: inset, body)
}

/// Not attached: a blank line follows.

#let badge(label, ..rest) = box(label)
"##;

    #[test]
    fn indexes_component_functions() {
        let comps = index_components(Path::new("components/callout.typ"), CALLOUT);
        let names: Vec<_> = comps.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["callout", "badge"]);

        let callout = &comps[0];
        assert_eq!(callout.file, Path::new("components/callout.typ"));
        assert_eq!(callout.doc, "A highlighted box.\nUse it sparingly.");
        assert!(CALLOUT[callout.range.clone()].starts_with("#let callout("));
        assert!(CALLOUT[callout.range.clone()].ends_with("}"));

        let p = |n: &str| callout.param(n).unwrap().clone();
        assert_eq!(p("kind").mode, ParamMode::Named);
        assert_eq!(p("kind").default.as_deref(), Some("\"note\""));
        assert_eq!(
            p("kind").kind,
            ValueKind::Enum(vec!["note".into(), "warning".into(), "tip".into()])
        );
        assert_eq!(p("title").default.as_deref(), Some("none"));
        assert_eq!(
            p("title").kind,
            ValueKind::Content,
            "from the `title: content` hint"
        );
        assert_eq!(p("inset").kind, ValueKind::Length);
        assert_eq!(p("fill").kind, ValueKind::Color);
        assert_eq!(p("fill").default.as_deref(), Some("rgb(\"#eef\")"));
        assert_eq!(p("body").mode, ParamMode::Positional);
        assert_eq!(p("body").default, None);
        assert_eq!(p("body").kind, ValueKind::Unknown);

        let badge = &comps[1];
        assert_eq!(badge.doc, "");
        assert_eq!(badge.params.len(), 2);
        assert_eq!(badge.params[1].name, "rest");
        assert_eq!(badge.params[1].mode, ParamMode::Sink);
    }

    #[test]
    fn plain_double_slash_comments_count_as_doc() {
        let comps = index_components(Path::new("c.typ"), "// Shows a box.\n#let b(x: 1) = x\n");
        assert_eq!(comps[0].doc, "Shows a box.");
        assert_eq!(comps[0].params[0].kind, ValueKind::Int);
    }

    #[test]
    fn hint_parsing() {
        assert_eq!(parse_hint("title: the heading"), None);
        assert_eq!(
            parse_hint("kind: \"note\""),
            None,
            "an enum needs two options"
        );
        assert_eq!(
            parse_hint("x: length"),
            Some(("x".into(), ValueKind::Length))
        );
        assert_eq!(parse_hint("Note: \"a\" | b"), None);
    }

    #[test]
    fn indexes_tokens_including_nested_and_quoted_keys() {
        let theme = r##"// Theme
#let tokens = (
  body-size: 11pt,
  accent: rgb("#2a56c6"),
  colors: (ink: black, "muted grey": luma(90)),
  justify: true,
)
#let other = (a: 1)
#let theme(body) = body
"##;
        let tokens = index_tokens(theme);
        let keys: Vec<_> = tokens.iter().map(|t| t.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "body-size",
                "accent",
                "colors.ink",
                "colors.muted grey",
                "justify"
            ]
        );
        let accent = &tokens[1];
        assert_eq!(accent.value, "rgb(\"#2a56c6\")");
        assert_eq!(&theme[accent.value_range.clone()], accent.value);
        assert_eq!(accent.kind, ValueKind::Color);
        assert_eq!(tokens[0].kind, ValueKind::Length);
        assert_eq!(tokens[4].kind, ValueKind::Bool);
    }

    #[test]
    fn missing_tokens_dictionary_gives_nothing() {
        assert!(index_tokens("#let theme(body) = body").is_empty());
        assert!(index_tokens("#let tokens = 5").is_empty());
    }
}
