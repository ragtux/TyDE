//! A component call as the Inspector edits it: its arguments read from the syntax tree, bound
//! to the component's parameters, and the text edits that change one argument.
//!
//! Everything works on syntax and byte ranges; nothing is evaluated. An edit is a single
//! [`TextEdit`] (one range, one replacement), so the caller applies it as one undo step.

use std::ops::Range;

use typst_syntax::ast::{self, AstNode};
use typst_syntax::{LinkedNode, SyntaxKind, SyntaxNode};

use crate::index::{Component, Param, ParamMode, ValueKind};

/// One replacement in a file's text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEdit {
    pub range: Range<usize>,
    pub text: String,
}

impl TextEdit {
    /// `text` with the edit made.
    pub fn apply(&self, text: &str) -> String {
        let mut out = text.to_string();
        out.replace_range(self.range.clone(), &self.text);
        out
    }
}

/// How an argument is passed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArgMode {
    /// Inside the parentheses, without a name.
    Positional,
    /// `name: value`.
    Named,
    /// `..value`.
    Spread,
    /// A content block after the parentheses: `#f(..)[this]`.
    Trailing,
}

/// One argument of a [`Call`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallArg {
    pub mode: ArgMode,
    /// The name of a named argument.
    pub name: Option<String>,
    /// The whole argument (`name: value` for a named one).
    pub range: Range<usize>,
    /// The value alone.
    pub value_range: Range<usize>,
    /// The value's source text.
    pub value: String,
}

/// A function call in a file: `#callout(kind: "note")[Body]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    /// The callee as written: `callout`, `figure`, `table.cell`.
    pub callee: String,
    /// The call, without its `#`.
    pub range: Range<usize>,
    pub callee_range: Range<usize>,
    /// The parentheses and what is between them, if the call has any.
    pub parens: Option<Range<usize>>,
    /// Whether the last argument in the parentheses is followed by a comma.
    pub trailing_comma: bool,
    /// The arguments in source order: those in the parentheses, then the trailing blocks.
    pub args: Vec<CallArg>,
    /// The nodes between the parentheses, trivia and commas included, in order: what the
    /// edits read to find separators and keep comments.
    inner: Vec<(SyntaxKind, Range<usize>)>,
}

impl Call {
    /// The first call among the top-level nodes of `root` that lies within `within` (the call
    /// a block of a content file consists of).
    pub fn find(root: &SyntaxNode, within: Range<usize>) -> Option<Call> {
        let root = LinkedNode::new(root);
        let node = root.children().find(|c| {
            c.kind() == SyntaxKind::FuncCall
                && c.range().start >= within.start
                && c.range().end <= within.end
        })?;
        Call::from_node(&node)
    }

    /// Parses `text` and finds the call in it; for tests and one-off use.
    pub fn parse(text: &str) -> Option<Call> {
        let root = typst_syntax::parse(text);
        Call::find(&root, 0..text.len())
    }

    /// The call `node` is (a `FuncCall`).
    pub fn from_node(node: &LinkedNode) -> Option<Call> {
        let call = node.cast::<ast::FuncCall>()?;
        let callee = node.children().next()?;
        let args = node.children().find(|c| c.kind() == SyntaxKind::Args)?;
        let mut parens: Option<Range<usize>> = None;
        let mut out = Vec::new();
        let mut inner = Vec::new();
        let mut after_parens = false;
        for child in args.children() {
            if parens.is_some() && !after_parens && child.kind() != SyntaxKind::RightParen {
                inner.push((child.kind(), child.range()));
            }
            match child.kind() {
                SyntaxKind::LeftParen => parens = Some(child.range()),
                SyntaxKind::RightParen => {
                    if let Some(p) = &mut parens {
                        p.end = child.range().end;
                    }
                    after_parens = true;
                }
                SyntaxKind::Named => {
                    let Some(named) = child.cast::<ast::Named>() else {
                        continue;
                    };
                    // The value is the expression after the colon; `name: ` with none yet has
                    // an empty one just after the colon (the name is an expression too).
                    let mut after_colon = child
                        .children()
                        .skip_while(|c| c.kind() != SyntaxKind::Colon);
                    let Some(colon) = after_colon.next() else {
                        continue;
                    };
                    let (value_range, value) =
                        match after_colon.find(|c| c.cast::<ast::Expr>().is_some()) {
                            Some(value) => (value.range(), value.get().full_text().to_string()),
                            None => (colon.range().end..colon.range().end, String::new()),
                        };
                    out.push(CallArg {
                        mode: ArgMode::Named,
                        name: Some(named.name().get().to_string()),
                        range: child.range(),
                        value_range,
                        value,
                    });
                }
                SyntaxKind::Spread => out.push(CallArg {
                    mode: ArgMode::Spread,
                    name: None,
                    range: child.range(),
                    value_range: child.range(),
                    value: child.get().full_text().to_string(),
                }),
                _ if child.cast::<ast::Expr>().is_some() => {
                    let trailing = after_parens || parens.is_none();
                    out.push(CallArg {
                        mode: if trailing && child.kind() == SyntaxKind::ContentBlock {
                            ArgMode::Trailing
                        } else {
                            ArgMode::Positional
                        },
                        name: None,
                        range: child.range(),
                        value_range: child.range(),
                        value: child.get().full_text().to_string(),
                    });
                }
                _ => {}
            }
        }
        // Typst's `Args::trailing_comma` looks only at the last child, a content block when
        // one follows the parentheses: look at what precedes the closing one instead.
        let trailing_comma = inner
            .iter()
            .rev()
            .find(|(kind, _)| !kind.is_trivia())
            .is_some_and(|(kind, _)| *kind == SyntaxKind::Comma);
        Some(Call {
            callee: call.callee().to_untyped().full_text().to_string(),
            range: node.range(),
            callee_range: callee.range(),
            parens,
            trailing_comma,
            args: out,
            inner,
        })
    }

    /// The comma that ends `arg` (one in the parentheses), past any comments.
    fn comma_after(&self, arg: &CallArg) -> Option<Range<usize>> {
        self.inner
            .iter()
            .skip_while(|(_, r)| r.start < arg.range.end)
            .find(|(kind, _)| !kind.is_trivia())
            .filter(|(kind, _)| *kind == SyntaxKind::Comma)
            .map(|(_, r)| r.clone())
    }

    /// The comments between the parentheses, with whether each is a line comment.
    fn comments(&self) -> impl Iterator<Item = (bool, Range<usize>)> + '_ {
        self.inner.iter().filter_map(|(kind, r)| match kind {
            SyntaxKind::LineComment => Some((true, r.clone())),
            SyntaxKind::BlockComment => Some((false, r.clone())),
            _ => None,
        })
    }

    /// An edit deleting `range`, a stretch of the parentheses, but for the comments in it.
    fn delete_keeping_comments(&self, text: &str, range: Range<usize>) -> TextEdit {
        let mut kept = String::new();
        let mut last_is_line = false;
        for (line, r) in self.comments() {
            if r.start < range.start || r.end > range.end {
                continue;
            }
            if !kept.is_empty() {
                kept.push(if last_is_line { '\n' } else { ' ' });
            }
            kept.push_str(&text[r]);
            last_is_line = line;
        }
        if !kept.is_empty() {
            let before = text[..range.start].chars().next_back();
            if before.is_some_and(|c| !c.is_whitespace() && c != '(') {
                kept.insert(0, ' ');
            }
            let after = &text[range.end..];
            if last_is_line {
                let rest = after.trim_start_matches([' ', '\t']);
                if !rest.starts_with('\n') && !rest.starts_with("\r\n") {
                    kept.push('\n');
                }
            } else if after
                .chars()
                .next()
                .is_some_and(|c| !c.is_whitespace() && c != ')' && c != ',')
            {
                kept.push(' ');
            }
        }
        TextEdit { range, text: kept }
    }

    /// The named argument `name`.
    pub fn named(&self, name: &str) -> Option<&CallArg> {
        self.args
            .iter()
            .find(|a| a.mode == ArgMode::Named && a.name.as_deref() == Some(name))
    }

    /// The arguments inside the parentheses.
    fn in_parens(&self) -> impl Iterator<Item = &CallArg> {
        self.args.iter().filter(|a| a.mode != ArgMode::Trailing)
    }

    /// Sets the named argument `name` to `value` (source text) in `text`, the file the call was
    /// read from: replaces its value when it is there, else adds it after the other arguments
    /// in the parentheses (adding parentheses when there are none), one per line when they are.
    pub fn set_named(&self, text: &str, name: &str, value: &str) -> TextEdit {
        if let Some(arg) = self.named(name) {
            return replace_value(arg, value);
        }
        let item = format!("{name}: {value}");
        let Some(parens) = &self.parens else {
            // `#callout[..]` becomes `#callout(name: value)[..]`.
            return TextEdit {
                range: self.callee_range.end..self.callee_range.end,
                text: format!("({item})"),
            };
        };
        let inside = parens.start + 1..parens.end - 1;
        let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let last = self.in_parens().last();
        let Some(last) = last else {
            // Only comments, if anything: the argument goes after them.
            return match self.comments().last() {
                None => TextEdit {
                    range: inside,
                    text: item,
                },
                Some((true, r)) => TextEdit {
                    range: r.end..r.end,
                    text: format!("{nl}{}{item}", indent_of(text, r.start)),
                },
                Some((false, r)) => TextEdit {
                    range: r.end..r.end,
                    text: format!(" {item}"),
                },
            };
        };
        let first = self.in_parens().next().expect("there is a last");
        // One argument per line: `(\n  a: 1,\n  b: 2,\n)`.
        if text[inside.start..first.range.start].contains('\n') {
            let indent = indent_of(text, last.range.start);
            let comma = self.comma_after(last);
            let mut at = comma.as_ref().map_or(last.range.end, |c| c.end);
            // A line comment ending the line stays with the argument it follows.
            let line_end = text[at..]
                .find('\n')
                .map_or(text.len(), |i| at + i)
                .min(parens.end - 1);
            let line_end = if text[..line_end].ends_with('\r') {
                line_end - 1
            } else {
                line_end
            };
            if text[at..line_end].trim_start().starts_with("//") {
                at = line_end;
            }
            return match comma {
                Some(_) => TextEdit {
                    range: at..at,
                    text: format!("{nl}{indent}{item},"),
                },
                None => TextEdit {
                    range: last.range.end..at,
                    text: format!(",{}{nl}{indent}{item}", &text[last.range.end..at]),
                },
            };
        }
        TextEdit {
            range: last.range.end..last.range.end,
            text: format!(", {item}"),
        }
    }

    /// Replaces the value of argument `index` of [`Call::args`] (named, positional or
    /// trailing) with `value`. `None` for a spread, an index out of range, or a trailing
    /// block given something other than a content block.
    pub fn set_arg_at(&self, index: usize, value: &str) -> Option<TextEdit> {
        let arg = self.args.get(index)?;
        match arg.mode {
            ArgMode::Spread => return None,
            ArgMode::Trailing if !value.trim_start().starts_with('[') => return None,
            _ => {}
        }
        Some(replace_value(arg, value))
    }

    /// Removes the named argument `name` from `text` with the comma and space that go with it,
    /// its whole line when it stands on one, and the parentheses when it was alone in them and
    /// a content block follows. `None` when the call has no such argument.
    pub fn remove_named(&self, text: &str, name: &str) -> Option<TextEdit> {
        let arg = self.named(name)?;
        let parens = self.parens.clone()?;
        let items: Vec<&CallArg> = self.in_parens().collect();
        let at = items.iter().position(|a| a.range == arg.range)?;
        if items.len() == 1 && self.comments().next().is_none() {
            let has_trailing = self.args.iter().any(|a| a.mode == ArgMode::Trailing);
            let range = if has_trailing {
                parens
            } else {
                parens.start + 1..parens.end - 1
            };
            return Some(TextEdit {
                range,
                text: String::new(),
            });
        }
        // On a line of its own: the line goes, with its comma.
        let line_start = text[..arg.range.start].rfind('\n').map_or(0, |i| i + 1);
        let line_end = text[arg.range.end..]
            .find('\n')
            .map_or(text.len(), |i| arg.range.end + i);
        let before = &text[line_start..arg.range.start];
        let after = &text[arg.range.end..line_end];
        if before.trim().is_empty() && matches!(after.trim(), "" | ",") {
            let lone_last = at + 1 == items.len() && !self.trailing_comma;
            if !lone_last {
                return Some(TextEdit {
                    range: line_start..(line_end + 1).min(text.len()),
                    text: String::new(),
                });
            }
        }
        let blank = |s: &str| s.trim_matches([' ', '\t']).is_empty();
        let spaces_after =
            |i: usize| i + text[i..].len() - text[i..].trim_start_matches([' ', '\t']).len();
        let spaces_before = |i: usize| text[..i].trim_end_matches([' ', '\t']).len();
        let range = if at + 1 < items.len() {
            // Not the last: `a: 1, ` goes, its comma and the spaces after it.
            let comma = self.comma_after(arg)?;
            let rest = &text[comma.end..];
            let rest = &rest[..rest.find('\n').unwrap_or(rest.len())];
            if blank(rest.trim_end_matches('\r')) && !blank(before) {
                // Last on its line: ` b: 2,` goes, the line break stays.
                spaces_before(arg.range.start)..comma.end
            } else {
                arg.range.start..spaces_after(comma.end)
            }
        } else if at > 0 {
            // The last: the comma before it goes (a trailing comma stays).
            let comma = self.comma_after(items[at - 1])?;
            comma.start..arg.range.end
        } else if let Some(comma) = self.comma_after(arg) {
            // Alone, beside comments.
            arg.range.start..spaces_after(comma.end)
        } else {
            spaces_before(arg.range.start).max(parens.start + 1)..spaces_after(arg.range.end)
        };
        Some(self.delete_keeping_comments(text, range))
    }
}

/// An edit replacing the value of `arg` with `value`; a named argument with no value yet gets
/// it after a space.
fn replace_value(arg: &CallArg, value: &str) -> TextEdit {
    let text = if arg.value_range.is_empty() && arg.mode == ArgMode::Named {
        format!(" {value}")
    } else {
        value.to_string()
    };
    TextEdit {
        range: arg.value_range.clone(),
        text,
    }
}

/// The spaces and tabs that start the line holding `offset`.
fn indent_of(text: &str, offset: usize) -> &str {
    let line_start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
    let line = &text[line_start..offset];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

/// What a parameter of a component has in a call.
#[derive(Debug, Clone, PartialEq)]
pub struct Binding<'a> {
    pub param: &'a Param,
    /// The argument giving it, if the call has one.
    pub arg: Option<&'a CallArg>,
}

/// Matches `call`'s arguments to `component`'s parameters: named by name, positional (those in
/// the parentheses, then the trailing blocks) in order. A sink parameter takes nothing here.
pub fn bind<'a>(component: &'a Component, call: &'a Call) -> Vec<Binding<'a>> {
    let mut positional = call
        .args
        .iter()
        .filter(|a| matches!(a.mode, ArgMode::Positional | ArgMode::Trailing));
    component
        .params
        .iter()
        .map(|param| Binding {
            param,
            arg: match param.mode {
                ParamMode::Named => call.named(&param.name),
                ParamMode::Positional => positional.next(),
                ParamMode::Sink => None,
            },
        })
        .collect()
}

/// A call of `component` to insert into a content file: its positional parameters as
/// placeholders (content ones as trailing blocks), named ones left at their defaults. Returns the
/// text and the range within it of the first placeholder's inside, to select.
pub fn call_snippet(component: &Component) -> (String, Option<Range<usize>>) {
    let mut text = format!("#{}", component.name);
    let positional: Vec<&Param> = component
        .params
        .iter()
        .filter(|p| p.mode == ParamMode::Positional)
        .collect();
    let is_content = |p: &Param| matches!(p.kind, ValueKind::Content | ValueKind::Unknown);
    // The content parameters at the end go in trailing blocks.
    let trailing = positional
        .iter()
        .rev()
        .take_while(|p| is_content(p))
        .count();
    let (inner, blocks) = positional.split_at(positional.len() - trailing);
    let mut first: Option<Range<usize>> = None;
    if !inner.is_empty() {
        text.push('(');
        for (i, p) in inner.iter().enumerate() {
            if i > 0 {
                text.push_str(", ");
            }
            let start = text.len();
            match p.kind {
                ValueKind::String | ValueKind::Enum(_) => {
                    text.push('"');
                    text.push_str(&p.name);
                    first.get_or_insert(start + 1..text.len());
                    text.push('"');
                }
                _ => {
                    text.push_str(placeholder(&p.kind));
                    first.get_or_insert(start..text.len());
                }
            }
        }
        text.push(')');
    }
    if blocks.is_empty() && inner.is_empty() {
        text.push_str("()");
    }
    for p in blocks {
        text.push('[');
        let start = text.len();
        text.push_str(&p.name);
        first.get_or_insert(start..text.len());
        text.push(']');
    }
    (text, first)
}

/// Whether the markup `root` binds `name` at its top level, by `#let name = ..` or by an import
/// naming it (`#import "/theme.typ": name`), so that a value may refer to it. A wildcard import
/// does not count: what it brings is not known from syntax.
pub fn binds_name(root: &SyntaxNode, name: &str) -> bool {
    root.children().any(|child| {
        if let Some(binding) = child.cast::<ast::LetBinding>() {
            return binding.kind().bindings().iter().any(|i| i.get() == name);
        }
        let Some(import) = child.cast::<ast::ModuleImport>() else {
            return false;
        };
        let Some(ast::Imports::Items(items)) = import.imports() else {
            return false;
        };
        items.iter().any(|item| item.bound_name().get() == name)
    })
}

/// A value of `kind` that compiles, to stand in for one the user has to give.
fn placeholder(kind: &ValueKind) -> &'static str {
    match kind {
        ValueKind::Bool => "false",
        ValueKind::Int => "0",
        ValueKind::Float => "0.0",
        ValueKind::Length => "0pt",
        ValueKind::Ratio => "0%",
        ValueKind::Angle => "0deg",
        ValueKind::Fraction => "1fr",
        ValueKind::Color => "black",
        ValueKind::Array => "()",
        _ => "none",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn call(text: &str) -> Call {
        Call::parse(text).expect("a call")
    }

    #[test]
    fn reads_named_positional_and_trailing_args() {
        let text = "#callout(kind: \"note\", 3, ..more)[Body][Second] <lbl>";
        let c = call(text);
        assert_eq!(c.callee, "callout");
        assert_eq!(
            &text[c.parens.clone().unwrap()],
            "(kind: \"note\", 3, ..more)"
        );
        let modes: Vec<ArgMode> = c.args.iter().map(|a| a.mode).collect();
        assert_eq!(
            modes,
            [
                ArgMode::Named,
                ArgMode::Positional,
                ArgMode::Spread,
                ArgMode::Trailing,
                ArgMode::Trailing
            ]
        );
        let kind = c.named("kind").unwrap();
        assert_eq!(kind.value, "\"note\"");
        assert_eq!(&text[kind.value_range.clone()], "\"note\"");
        assert_eq!(c.args[3].value, "[Body]");

        let bare = call("#pull-quote[Words]");
        assert_eq!(bare.parens, None);
        assert_eq!(bare.args[0].mode, ArgMode::Trailing);
    }

    #[test]
    fn finds_the_call_of_a_block() {
        let text = "Text.\n\n#figure(image(\"a.svg\"), caption: [C])\n";
        let root = typst_syntax::parse(text);
        let start = text.find('#').unwrap();
        let c = Call::find(&root, start..text.len()).unwrap();
        assert_eq!(c.callee, "figure");
        assert_eq!(c.args[0].value, "image(\"a.svg\")");
        assert!(Call::find(&root, 0..5).is_none());
    }

    fn set(text: &str, name: &str, value: &str) -> String {
        call(text).set_named(text, name, value).apply(text)
    }

    fn remove(text: &str, name: &str) -> String {
        call(text).remove_named(text, name).unwrap().apply(text)
    }

    #[test]
    fn sets_a_named_argument() {
        assert_eq!(
            set("#c(kind: \"note\")[B]", "kind", "\"tip\""),
            "#c(kind: \"tip\")[B]"
        );
        assert_eq!(set("#c[B]", "kind", "\"tip\""), "#c(kind: \"tip\")[B]");
        assert_eq!(set("#c()[B]", "x", "1"), "#c(x: 1)[B]");
        assert_eq!(set("#c(a: 1)[B]", "x", "true"), "#c(a: 1, x: true)[B]");
        assert_eq!(
            set("#c(\n  a: 1,\n)[B]", "x", "2pt"),
            "#c(\n  a: 1,\n  x: 2pt,\n)[B]"
        );
        assert_eq!(
            set("#c(\n  a: 1\n)", "x", "2pt"),
            "#c(\n  a: 1,\n  x: 2pt\n)"
        );
    }

    #[test]
    fn sets_an_argument_by_position() {
        let text = "#specimen(\"Inter\", size: 9pt)[Sample][Body]";
        let c = call(text);
        let at = |i: usize, v: &str| c.set_arg_at(i, v).map(|e| e.apply(text));
        assert_eq!(
            at(0, "\"Source Serif 4\"").as_deref(),
            Some("#specimen(\"Source Serif 4\", size: 9pt)[Sample][Body]")
        );
        assert_eq!(
            at(1, "10pt").as_deref(),
            Some("#specimen(\"Inter\", size: 10pt)[Sample][Body]")
        );
        assert_eq!(
            at(3, "[New body]").as_deref(),
            Some("#specimen(\"Inter\", size: 9pt)[Sample][New body]")
        );
        // A trailing block stays a block; a spread and a missing index are not edited.
        assert_eq!(at(2, "none"), None);
        assert_eq!(at(9, "1"), None);
        assert_eq!(call("#f(..xs)").set_arg_at(0, "ys"), None);
    }

    #[test]
    fn removes_a_named_argument() {
        assert_eq!(remove("#c(kind: \"tip\")[B]", "kind"), "#c[B]");
        assert_eq!(remove("#c(kind: \"tip\")", "kind"), "#c()");
        assert_eq!(remove("#c(a: 1, b: 2)[B]", "a"), "#c(b: 2)[B]");
        assert_eq!(remove("#c(a: 1, b: 2)[B]", "b"), "#c(a: 1)[B]");
        assert_eq!(
            remove("#c(\n  a: 1,\n  b: 2,\n)[B]", "a"),
            "#c(\n  b: 2,\n)[B]"
        );
        assert_eq!(
            remove("#c(\n  a: 1,\n  b: 2,\n)[B]", "b"),
            "#c(\n  a: 1,\n)[B]"
        );
        assert_eq!(remove("#c(\n  a: 1,\n  b: 2\n)", "b"), "#c(\n  a: 1\n)");
        assert!(call("#c(a: 1)").remove_named("#c(a: 1)", "z").is_none());
    }

    /// `text` parses without errors and its call has exactly the named arguments `named`, with
    /// these values, in this order.
    fn assert_tidy(text: &str, named: &[(&str, &str)]) {
        let root = typst_syntax::parse(text);
        let errors = root.errors_and_warnings().0;
        assert!(errors.is_empty(), "{text:?}: {errors:?}");
        let c = call(text);
        let got: Vec<(&str, &str)> = c
            .args
            .iter()
            .filter(|a| a.mode == ArgMode::Named)
            .map(|a| (a.name.as_deref().unwrap(), a.value.as_str()))
            .collect();
        assert_eq!(got, named, "{text:?}");
    }

    #[test]
    fn a_trailing_comma_is_seen_before_a_content_block() {
        assert!(call("#c(a: 1,)[B]").trailing_comma);
        assert!(call("#c(a: 1, /* c */)[B]").trailing_comma);
        assert!(call("#c(\n  a: 1,\n)[B]").trailing_comma);
        assert!(!call("#c(a: 1)[B]").trailing_comma);
        assert!(!call("#c(a: 1 /* , */)").trailing_comma);
        assert!(!call("#c[B]").trailing_comma);
    }

    #[test]
    fn edits_are_tidy_with_and_without_trailing_commas_and_blocks() {
        // (call, add `x: 3`, remove `a`, remove `b`, set `b` to 5)
        let cases = [
            (
                "#c(a: 1, b: 2)",
                "#c(a: 1, b: 2, x: 3)",
                "#c(b: 2)",
                "#c(a: 1)",
                "#c(a: 1, b: 5)",
            ),
            (
                "#c(a: 1, b: 2,)",
                "#c(a: 1, b: 2, x: 3,)",
                "#c(b: 2,)",
                "#c(a: 1,)",
                "#c(a: 1, b: 5,)",
            ),
            (
                "#c(\n  a: 1,\n  b: 2\n)",
                "#c(\n  a: 1,\n  b: 2,\n  x: 3\n)",
                "#c(\n  b: 2\n)",
                "#c(\n  a: 1\n)",
                "#c(\n  a: 1,\n  b: 5\n)",
            ),
            (
                "#c(\n  a: 1,\n  b: 2,\n)",
                "#c(\n  a: 1,\n  b: 2,\n  x: 3,\n)",
                "#c(\n  b: 2,\n)",
                "#c(\n  a: 1,\n)",
                "#c(\n  a: 1,\n  b: 5,\n)",
            ),
            (
                "#c(\n\ta: 1, b: 2\n)",
                "#c(\n\ta: 1, b: 2,\n\tx: 3\n)",
                "#c(\n\tb: 2\n)",
                "#c(\n\ta: 1\n)",
                "#c(\n\ta: 1, b: 5\n)",
            ),
            (
                "#c(\n  a: 1, b: 2,\n)",
                "#c(\n  a: 1, b: 2,\n  x: 3,\n)",
                "#c(\n  b: 2,\n)",
                "#c(\n  a: 1,\n)",
                "#c(\n  a: 1, b: 5,\n)",
            ),
        ];
        for (text, add, rm_a, rm_b, set_b) in cases {
            for block in ["", "[B]", "[B][C]"] {
                let text = format!("{text}{block}");
                let with = |s: &str| format!("{s}{block}");
                assert_tidy(&text, &[("a", "1"), ("b", "2")]);
                let out = set(&text, "x", "3");
                assert_eq!(out, with(add));
                assert_tidy(&out, &[("a", "1"), ("b", "2"), ("x", "3")]);
                let out = remove(&text, "a");
                assert_eq!(out, with(rm_a));
                assert_tidy(&out, &[("b", "2")]);
                let out = remove(&text, "b");
                assert_eq!(out, with(rm_b));
                assert_tidy(&out, &[("a", "1")]);
                let out = set(&text, "b", "5");
                assert_eq!(out, with(set_b));
                assert_tidy(&out, &[("a", "1"), ("b", "5")]);
                let c = call(&text);
                let at = c.args.iter().position(|a| a.name.as_deref() == Some("b"));
                let out = c.set_arg_at(at.unwrap(), "5").unwrap().apply(&text);
                assert_eq!(out, with(set_b));
            }
        }
        // A middle argument ending its line; a comma inside a comment.
        let out = remove("#c(\n  a: 1, b: 2,\n  c: 3,\n)", "b");
        assert_eq!(out, "#c(\n  a: 1,\n  c: 3,\n)");
        assert_tidy(&out, &[("a", "1"), ("c", "3")]);
        let out = set("#c(\n  a: 1 /* , */,\n)", "x", "3");
        assert_eq!(out, "#c(\n  a: 1 /* , */,\n  x: 3,\n)");
        assert_tidy(&out, &[("a", "1"), ("x", "3")]);
        // A lone argument, and none.
        for (text, rm) in [
            ("#c(a: 1)[B]", "#c[B]"),
            ("#c(a: 1,)[B]", "#c[B]"),
            ("#c(\n  a: 1,\n)[B]", "#c[B]"),
            ("#c(a: 1)", "#c()"),
            ("#c(a: 1,)", "#c()"),
        ] {
            let out = remove(text, "a");
            assert_eq!(out, rm);
            assert_tidy(&out, &[]);
        }
        for (text, add) in [
            ("#c()", "#c(x: 3)"),
            ("#c()[B]", "#c(x: 3)[B]"),
            ("#c[B]", "#c(x: 3)[B]"),
            ("#c(\n)[B]", "#c(x: 3)[B]"),
        ] {
            let out = set(text, "x", "3");
            assert_eq!(out, add);
            assert_tidy(&out, &[("x", "3")]);
        }
    }

    #[test]
    fn a_named_argument_without_a_value_gets_one() {
        let text = "#c(kind: )[B]";
        let c = call(text);
        let kind = c.named("kind").expect("the argument is there");
        assert_eq!(kind.value, "");
        assert_eq!(kind.value_range, 8..8);
        let out = set(text, "kind", "\"tip\"");
        assert_eq!(out, "#c(kind: \"tip\" )[B]");
        assert_tidy(&out, &[("kind", "\"tip\"")]);
        let out = c.set_arg_at(0, "\"tip\"").unwrap().apply(text);
        assert_eq!(out, "#c(kind: \"tip\" )[B]");
        let out = remove(text, "kind");
        assert_eq!(out, "#c[B]");
    }

    #[test]
    fn comments_in_the_parentheses_stay() {
        type Case = (
            &'static str,
            fn(&str) -> String,
            &'static str,
            &'static [(&'static str, &'static str)],
        );
        let cases: [Case; 10] = [
            (
                "#c(/* keep */)[B]",
                |t| set(t, "x", "1"),
                "#c(/* keep */ x: 1)[B]",
                &[("x", "1")],
            ),
            (
                "#c(\n  // keep\n)[B]",
                |t| set(t, "x", "1"),
                "#c(\n  // keep\n  x: 1\n)[B]",
                &[("x", "1")],
            ),
            (
                "#c(/* keep */ a: 1)[B]",
                |t| remove(t, "a"),
                "#c(/* keep */)[B]",
                &[],
            ),
            (
                "#c(a: 1 // keep\n)",
                |t| remove(t, "a"),
                "#c(// keep\n)",
                &[],
            ),
            (
                "#c(a: 1, /* keep */ b: 2)",
                |t| remove(t, "a"),
                "#c(/* keep */ b: 2)",
                &[("b", "2")],
            ),
            (
                "#c(a: 1, /* keep */ b: 2)",
                |t| remove(t, "b"),
                "#c(a: 1 /* keep */)",
                &[("a", "1")],
            ),
            (
                "#c(a: 1 /* keep */, b: 2)",
                |t| remove(t, "a"),
                "#c(/* keep */ b: 2)",
                &[("b", "2")],
            ),
            (
                "#c(\n  a: 1, // keep\n  b: 2,\n)",
                |t| remove(t, "a"),
                "#c(\n  // keep\n  b: 2,\n)",
                &[("b", "2")],
            ),
            (
                "#c(\n  a: 1, // keep\n)",
                |t| set(t, "x", "2"),
                "#c(\n  a: 1, // keep\n  x: 2,\n)",
                &[("a", "1"), ("x", "2")],
            ),
            (
                "#c(\n  a: 1 // keep\n)",
                |t| set(t, "x", "2"),
                "#c(\n  a: 1, // keep\n  x: 2\n)",
                &[("a", "1"), ("x", "2")],
            ),
        ];
        for (text, op, want, named) in cases {
            let out = op(text);
            assert_eq!(out, want, "from {text:?}");
            assert!(out.contains("keep"));
            assert_tidy(&out, named);
        }
    }

    const COMPONENTS: &str = "/// kind: \"note\" | \"tip\"\n/// title: content\n#let callout(kind: \"note\", title: none, body) = body\n#let badge(label, n, body) = body\n#let rule(width: 1pt) = none\n/// name: string\n#let tag(name, size, body) = body\n";

    #[test]
    fn binds_arguments_to_parameters() {
        let comps = crate::index_components(Path::new("c.typ"), COMPONENTS);
        let c = call("#callout(title: [T])[Body]");
        let bound = bind(&comps[0], &c);
        let shown: Vec<(&str, Option<&str>)> = bound
            .iter()
            .map(|b| (b.param.name.as_str(), b.arg.map(|a| a.value.as_str())))
            .collect();
        assert_eq!(
            shown,
            [
                ("kind", None),
                ("title", Some("[T]")),
                ("body", Some("[Body]"))
            ]
        );
    }

    #[test]
    fn knows_which_names_a_file_binds() {
        let root = typst_syntax::parse(
            "#import \"/theme.typ\": tokens, x as y\n#import \"c.typ\": *\n#let z = 1",
        );
        assert!(binds_name(&root, "tokens"));
        assert!(binds_name(&root, "y"));
        assert!(!binds_name(&root, "x"));
        assert!(binds_name(&root, "z"));
        assert!(!binds_name(&root, "callout"));
    }

    #[test]
    fn snippets_have_placeholders() {
        let comps = crate::index_components(Path::new("c.typ"), COMPONENTS);
        let (text, sel) = call_snippet(&comps[0]);
        assert_eq!(text, "#callout[body]");
        assert_eq!(&text[sel.unwrap()], "body");
        let (text, sel) = call_snippet(&comps[1]);
        assert_eq!(text, "#badge[label][n][body]");
        assert_eq!(sel, Some(7..12));
        assert_eq!(call_snippet(&comps[2]).0, "#rule()");
        let (text, sel) = call_snippet(&comps[3]);
        assert_eq!(text, "#tag(\"name\")[size][body]");
        assert_eq!(&text[sel.unwrap()], "name");
    }
}
