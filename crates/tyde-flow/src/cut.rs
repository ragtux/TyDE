//! Cutting a source file into blocks, from syntax alone.
//!
//! Typst's markup tree has no paragraph nodes: the root is a flat run of text, spaces, inline
//! elements, `Parbreak`s and a few block-level nodes (headings, list items). The cut therefore
//! works on *lines*:
//!
//! 1. `Parbreak`s split the root's children into runs, newlines split runs into lines.
//! 2. A line holding exactly one block-capable node (heading, list item, `#statement`, display
//!    equation, block raw, comment), optionally followed by a label, is *standalone*.
//! 3. Standalone lines become blocks; the other lines of a run merge into paragraphs. A
//!    standalone line squeezed between two text lines of the same run stays in their paragraph
//!    (Typst sets it inside that paragraph too), except for headings and list items, which
//!    always break.
//! 4. Neighbouring items of the same list kind merge into one list block, across blank lines.

use std::ops::Range;

use serde::Serialize;
use typst::syntax::ast::{self, AstNode};
use typst::syntax::{LinkedNode, Source, SyntaxKind};

/// What a block is, as far as syntax can tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum BlockKind {
    Heading,
    Paragraph,
    /// A bullet list (`- item`), all its items.
    List,
    /// A numbered list (`+ item`).
    Enum,
    /// A term list (`/ Term: description`).
    Terms,
    /// A display equation on its own.
    Equation,
    /// A fenced raw block.
    Raw,
    /// `#figure(..)`.
    Figure,
    /// `#table(..)`.
    Table,
    /// `#image(..)`.
    Image,
    /// `#outline(..)`.
    Outline,
    /// `#bibliography(..)`.
    Bibliography,
    /// `#include "file.typ"`.
    Include,
    /// Any other function call standing on its own: `#callout[..]`, `#lorem(40)`, `#grid(..)`.
    Call,
    /// `#for`, `#while`, `#if`, `#{ .. }`, `#context ..` on their own, or a line of several
    /// statements.
    Code,
    /// `#set ..`.
    SetRule,
    /// `#show ..`.
    ShowRule,
    /// `#let ..`.
    Let,
    /// `#import ..`.
    Import,
    /// A comment on its own line(s).
    Comment,
}

impl BlockKind {
    /// Blocks that configure or define rather than produce output where they stand. Frame items
    /// whose span points into one were produced *through* it by some other block.
    pub fn is_definition(self) -> bool {
        matches!(
            self,
            Self::SetRule | Self::ShowRule | Self::Let | Self::Import | Self::Comment
        )
    }

    fn is_list(self) -> bool {
        matches!(self, Self::List | Self::Enum | Self::Terms)
    }
}

/// A block of the source file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SourceBlock {
    pub kind: BlockKind,
    /// Byte range in the source, without surrounding whitespace.
    pub range: Range<usize>,
    /// For calls (including figure, table, …): the callee as written, e.g. `callout`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub callee: Option<String>,
    /// For includes: the path as written, if it is a string literal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub include: Option<String>,
    /// For `let`: the first name it binds, e.g. `callout` for `#let callout(title, body) = ..`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub defines: Option<String>,
    /// The label attached on the same line, without the angle brackets.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// Functions that produce inline content: a call to one of these alone on a line is still part
/// of the surrounding paragraph.
const INLINE_CALLEES: &[&str] = &[
    "emph",
    "strong",
    "text",
    "link",
    "ref",
    "cite",
    "footnote",
    "h",
    "box",
    "highlight",
    "underline",
    "overline",
    "strike",
    "sub",
    "super",
    "smallcaps",
    "upper",
    "lower",
    "linebreak",
    "smartquote",
    "label",
    "sym",
    "emoji",
    "str",
    "repr",
];

#[derive(Debug, Clone)]
enum Tok {
    Blank,
    Label(String),
    Comment,
    /// Anything inline: text, emphasis, references, inline code and math, …
    Inline,
    /// A node that can be a block on its own.
    Major {
        kind: BlockKind,
        always_breaks: bool,
        callee: Option<String>,
        include: Option<String>,
        defines: Option<String>,
    },
}

#[derive(Debug)]
struct Line {
    range: Range<usize>,
    /// `Some` if the line is standalone.
    major: Option<SourceBlock>,
    always_breaks: bool,
    /// The line holds only statements and comments, no markup.
    only_code: bool,
}

/// Cuts a source file into its top-level blocks, in source order.
pub fn cut(source: &Source) -> Vec<SourceBlock> {
    let root = LinkedNode::new(source.root());
    let mut blocks: Vec<SourceBlock> = Vec::new();
    let mut run: Vec<Line> = Vec::new();
    let mut line: Vec<(Tok, Range<usize>)> = Vec::new();

    let mut children = root.children().peekable();
    while let Some(node) = children.next() {
        let range = node.range();
        match node.kind() {
            SyntaxKind::Parbreak => {
                flush_line(&mut line, &mut run);
                flush_run(&mut run, &mut blocks);
            }
            SyntaxKind::Space => {
                if node.get().leaf_text().contains('\n') {
                    flush_line(&mut line, &mut run);
                } else {
                    line.push((Tok::Blank, range));
                }
            }
            SyntaxKind::Hash => {
                // `#` and the expression after it form one statement; a `;` may close it.
                let Some(expr) = children.next() else {
                    line.push((Tok::Inline, range));
                    continue;
                };
                let mut end = expr.range().end;
                if children.peek().map(|n| n.kind()) == Some(SyntaxKind::Semicolon) {
                    end = children.next().unwrap().range().end;
                }
                line.push((statement(&expr), range.start..end));
            }
            SyntaxKind::Heading => line.push((major(BlockKind::Heading, true), range)),
            SyntaxKind::ListItem => line.push((major(BlockKind::List, true), range)),
            SyntaxKind::EnumItem => line.push((major(BlockKind::Enum, true), range)),
            SyntaxKind::TermItem => line.push((major(BlockKind::Terms, true), range)),
            SyntaxKind::Equation
                if node
                    .get()
                    .cast::<ast::Equation>()
                    .is_some_and(|e| e.block()) =>
            {
                line.push((major(BlockKind::Equation, false), range))
            }
            SyntaxKind::Raw if node.get().cast::<ast::Raw>().is_some_and(|r| r.block()) => {
                line.push((major(BlockKind::Raw, false), range))
            }
            SyntaxKind::Label => {
                let text = node.get().full_text();
                let name = text
                    .trim_start_matches('<')
                    .trim_end_matches('>')
                    .to_string();
                line.push((Tok::Label(name), range));
            }
            SyntaxKind::LineComment | SyntaxKind::BlockComment => line.push((Tok::Comment, range)),
            SyntaxKind::End => {}
            _ => line.push((Tok::Inline, range)),
        }
    }
    flush_line(&mut line, &mut run);
    flush_run(&mut run, &mut blocks);

    merge_lists(blocks)
}

fn major(kind: BlockKind, always_breaks: bool) -> Tok {
    Tok::Major {
        kind,
        always_breaks,
        callee: None,
        include: None,
        defines: None,
    }
}

/// Classifies the expression after a `#`.
fn statement(expr: &LinkedNode) -> Tok {
    let node = expr.get();
    let simple = |kind| major(kind, false);
    match expr.kind() {
        SyntaxKind::SetRule => simple(BlockKind::SetRule),
        SyntaxKind::ShowRule => simple(BlockKind::ShowRule),
        SyntaxKind::LetBinding => {
            let defines = node.cast::<ast::LetBinding>().and_then(|binding| {
                binding
                    .kind()
                    .bindings()
                    .first()
                    .map(|i| i.get().to_string())
            });
            Tok::Major {
                kind: BlockKind::Let,
                always_breaks: false,
                callee: None,
                include: None,
                defines,
            }
        }
        SyntaxKind::ModuleImport => simple(BlockKind::Import),
        SyntaxKind::ModuleInclude => {
            let include = node
                .cast::<ast::ModuleInclude>()
                .and_then(|inc| match inc.source() {
                    ast::Expr::Str(s) => Some(s.get().to_string()),
                    _ => None,
                });
            Tok::Major {
                kind: BlockKind::Include,
                always_breaks: false,
                callee: None,
                include,
                defines: None,
            }
        }
        SyntaxKind::ForLoop
        | SyntaxKind::WhileLoop
        | SyntaxKind::Conditional
        | SyntaxKind::CodeBlock
        | SyntaxKind::Contextual => simple(BlockKind::Code),
        SyntaxKind::FuncCall => {
            let callee = node
                .cast::<ast::FuncCall>()
                .map(|call| call.callee().to_untyped().full_text().to_string())
                .unwrap_or_default();
            if INLINE_CALLEES.contains(&callee.as_str()) {
                return Tok::Inline;
            }
            let kind = match callee.as_str() {
                "figure" => BlockKind::Figure,
                "table" => BlockKind::Table,
                "image" => BlockKind::Image,
                "outline" => BlockKind::Outline,
                "bibliography" => BlockKind::Bibliography,
                "heading" => BlockKind::Heading,
                "par" => BlockKind::Paragraph,
                _ => BlockKind::Call,
            };
            Tok::Major {
                kind,
                always_breaks: false,
                callee: Some(callee),
                include: None,
                defines: None,
            }
        }
        // `#name`, `#a.b`, `#[..]`, `#"str"`, … read as inline content.
        _ => Tok::Inline,
    }
}

fn flush_line(line: &mut Vec<(Tok, Range<usize>)>, run: &mut Vec<Line>) {
    let toks: Vec<_> = line
        .drain(..)
        .filter(|(t, _)| !matches!(t, Tok::Blank))
        .collect();
    let (Some(first), Some(last)) = (toks.first(), toks.last()) else {
        return;
    };
    let range = first.1.start..last.1.end;

    let majors = toks
        .iter()
        .filter(|(t, _)| matches!(t, Tok::Major { .. }))
        .count();
    let inlines = toks
        .iter()
        .filter(|(t, _)| matches!(t, Tok::Inline))
        .count();
    let comments = toks
        .iter()
        .filter(|(t, _)| matches!(t, Tok::Comment))
        .count();
    let label = toks.iter().find_map(|(t, _)| match t {
        Tok::Label(name) => Some(name.clone()),
        _ => None,
    });

    let standalone = inlines == 0 && (majors == 1 || (majors == 0 && comments > 0));
    let mut always = false;
    let major = standalone.then(|| {
        let found = toks.iter().find_map(|(t, _)| match t {
            Tok::Major {
                kind,
                always_breaks,
                callee,
                include,
                defines,
            } => Some((
                *kind,
                *always_breaks,
                callee.clone(),
                include.clone(),
                defines.clone(),
            )),
            _ => None,
        });
        let (kind, always_breaks, callee, include, defines) =
            found.unwrap_or((BlockKind::Comment, false, None, None, None));
        always = always_breaks;
        SourceBlock {
            kind,
            range: range.clone(),
            callee,
            include,
            defines,
            label,
        }
    });

    run.push(Line {
        range,
        major,
        always_breaks: always,
        only_code: inlines == 0,
    });
}

fn flush_run(run: &mut Vec<Line>, blocks: &mut Vec<SourceBlock>) {
    let lines: Vec<Line> = std::mem::take(run);
    let is_text = |line: Option<&Line>| line.is_some_and(|l| l.major.is_none() && !l.only_code);

    // The open paragraph: its range and whether it holds only code so far.
    let mut open: Option<(Range<usize>, bool)> = None;
    let close = |open: &mut Option<(Range<usize>, bool)>, blocks: &mut Vec<SourceBlock>| {
        if let Some((range, only_code)) = open.take() {
            blocks.push(SourceBlock {
                kind: if only_code {
                    BlockKind::Code
                } else {
                    BlockKind::Paragraph
                },
                range,
                callee: None,
                include: None,
                defines: None,
                label: None,
            });
        }
    };

    for (i, line) in lines.iter().enumerate() {
        let sandwiched = i > 0 && is_text(lines.get(i - 1)) && is_text(lines.get(i + 1));
        match &line.major {
            Some(block) if line.always_breaks || !sandwiched => {
                close(&mut open, blocks);
                blocks.push(block.clone());
            }
            _ => match &mut open {
                Some((range, only_code)) => {
                    range.end = line.range.end;
                    *only_code &= line.only_code;
                }
                None => open = Some((line.range.clone(), line.only_code)),
            },
        }
    }
    close(&mut open, blocks);
}

fn merge_lists(blocks: Vec<SourceBlock>) -> Vec<SourceBlock> {
    let mut out: Vec<SourceBlock> = Vec::with_capacity(blocks.len());
    for block in blocks {
        match out.last_mut() {
            Some(prev) if prev.kind == block.kind && block.kind.is_list() => {
                prev.range.end = block.range.end;
            }
            _ => out.push(block),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(text: &str) -> Vec<(BlockKind, String)> {
        let source = Source::detached(text);
        cut(&source)
            .into_iter()
            .map(|b| (b.kind, text[b.range].to_string()))
            .collect()
    }

    #[test]
    fn headings_paragraphs_lists() {
        let got = kinds("= Title\nFirst line\nsecond line.\n\n- a\n- b\n\n- c\n\n+ one\nAfter.");
        assert_eq!(
            got,
            vec![
                (BlockKind::Heading, "= Title".into()),
                (BlockKind::Paragraph, "First line\nsecond line.".into()),
                (BlockKind::List, "- a\n- b\n\n- c".into()),
                (BlockKind::Enum, "+ one".into()),
                (BlockKind::Paragraph, "After.".into()),
            ]
        );
    }

    #[test]
    fn statements_are_blocks() {
        let got = kinds("#import \"a.typ\": b\n#set text(red)\n#show: t\n\n#b(1)[x] <lbl>\n\n#let f(x) = x; #f(1)");
        let only: Vec<BlockKind> = got.iter().map(|(k, _)| *k).collect();
        assert_eq!(
            only,
            vec![
                BlockKind::Import,
                BlockKind::SetRule,
                BlockKind::ShowRule,
                BlockKind::Call,
                BlockKind::Code
            ]
        );
        assert_eq!(got[3].1, "#b(1)[x] <lbl>");
    }

    #[test]
    fn display_equation_inside_a_paragraph_stays_there() {
        let got = kinds("Before\n$ x $\nafter.\n\n$ y $ <eq>\n\nInline $z$ math.");
        assert_eq!(
            got,
            vec![
                (BlockKind::Paragraph, "Before\n$ x $\nafter.".into()),
                (BlockKind::Equation, "$ y $ <eq>".into()),
                (BlockKind::Paragraph, "Inline $z$ math.".into()),
            ]
        );
    }

    #[test]
    fn inline_calls_do_not_split() {
        let got = kinds("Some\n#emph[text]\nhere.\n\n#figure([x])\nTrailing text.");
        assert_eq!(
            got.iter().map(|(k, _)| *k).collect::<Vec<_>>(),
            vec![
                BlockKind::Paragraph,
                BlockKind::Figure,
                BlockKind::Paragraph
            ]
        );
    }

    #[test]
    fn include_records_its_path() {
        let source = Source::detached("#include \"chapters/one.typ\"");
        let blocks = cut(&source);
        assert_eq!(blocks[0].kind, BlockKind::Include);
        assert_eq!(blocks[0].include.as_deref(), Some("chapters/one.typ"));
    }
}
