//! The Document tab's outline, from syntax alone: [`cut`]'s blocks as a tree by heading level,
//! each with a short label, and the tree of a whole document across its `#include`s.
//!
//! - [`outline`] turns one file's blocks into [`OutlineItem`]s: headings nest by level, the
//!   blocks under a heading one level deeper. Definitions (`#set`, `#show`, `#let`, `#import`,
//!   comments) configure rather than show and are left out.
//! - [`item_at`] and [`heading_path`] answer where an offset is: the block holding it, and the
//!   headings above that block (the breadcrumb).
//! - [`document_rows`] lays out a document from its main file, each `#include` opening into the
//!   included file's outline, as the rows a tree draws.
//! - [`excerpt`] is the plain text of a piece of markup, cut short: what a row shows.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use typst::syntax::ast::{self, AstNode};
use typst::syntax::{LinkedNode, Source, SyntaxKind, SyntaxNode};

use crate::cut::{cut, BlockKind, SourceBlock};

/// How many characters a row's label keeps before it is cut with `…`.
pub const LABEL_CHARS: usize = 48;

/// One row of a file's outline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineItem {
    pub kind: BlockKind,
    /// The kind as the tree abbreviates it: `H1`, `P`, `fn`, `eq`, `fig`, `ul`, `typ`, …
    pub tag: &'static str,
    /// What the row says: a heading's text, the start of a paragraph, `callout · Title`, the
    /// included file, …
    pub label: String,
    /// The block's byte range in the file.
    pub range: Range<usize>,
    /// A heading's level, from 1.
    pub level: Option<usize>,
    /// Levels in from the file's top, from 0.
    pub depth: usize,
    /// For calls: the callee as written.
    pub callee: Option<String>,
    /// For includes: the path as written.
    pub include: Option<String>,
}

/// The outline of `source`: its blocks in order, definitions left out, each with its depth
/// under the headings before it.
pub fn outline(source: &Source) -> Vec<OutlineItem> {
    outline_of(source, &cut(source))
}

/// [`outline`] from the blocks [`cut`] already made of `source`, for a caller that keeps them.
/// Linear in the file: each block looks only at its own top-level nodes.
pub fn outline_of(source: &Source, blocks: &[SourceBlock]) -> Vec<OutlineItem> {
    let text = source.text();
    let top = TopLevel::new(source.root());
    // The heading levels open above the current place.
    let mut open: Vec<usize> = Vec::new();
    let mut items = Vec::new();
    for block in blocks {
        if block.kind.is_definition() {
            continue;
        }
        let call = top
            .first(SyntaxKind::FuncCall, &block.range)
            .filter(|c| c.range().end <= block.range.end);
        let heading = top.first(SyntaxKind::Heading, &block.range);
        let level = (block.kind == BlockKind::Heading)
            .then(|| heading_level(heading.as_ref(), call.as_ref()));
        let depth = match level {
            Some(level) => {
                while open.last().is_some_and(|&l| l >= level) {
                    open.pop();
                }
                let depth = open.len();
                open.push(level);
                depth
            }
            None => open.len(),
        };
        items.push(OutlineItem {
            kind: block.kind,
            tag: tag(block.kind, level),
            label: label(text, block, call, heading),
            range: block.range.clone(),
            level,
            depth,
            callee: block.callee.clone(),
            include: block.include.clone(),
        });
    }
    items
}

/// The item holding `offset`: the one whose range contains it (its end included, where a
/// caret after the block's last character sits), else the last one before it.
pub fn item_at(items: &[OutlineItem], offset: usize) -> Option<usize> {
    let after = items.partition_point(|item| item.range.start <= offset);
    let ix = after.checked_sub(1)?;
    Some(ix)
}

/// The headings above item `ix`, outermost first; `ix` itself when it is a heading.
pub fn heading_path(items: &[OutlineItem], ix: usize) -> Vec<usize> {
    let mut path = Vec::new();
    if items.is_empty() {
        return path;
    }
    let mut below = usize::MAX;
    for i in (0..=ix.min(items.len() - 1)).rev() {
        if let Some(level) = items[i].level {
            if level < below {
                path.push(i);
                below = level;
                if level == 1 {
                    break;
                }
            }
        }
    }
    path.reverse();
    path
}

/// The plain text of `markup` (Typst markup source), spaces collapsed, cut to `max` characters
/// with `…`. Markup marks, code and comments drop out; the content blocks of inline calls
/// (`#emph[..]`) stay.
pub fn excerpt(markup: &str, max: usize) -> String {
    let root = typst::syntax::parse(markup);
    let mut out = String::new();
    plain_text(&root, &mut out);
    shorten(&out, max)
}

/// The text of `node` as a reader sees it, roughly: what an excerpt is made of.
fn plain_text(node: &SyntaxNode, out: &mut String) {
    match node.kind() {
        SyntaxKind::Text => out.push_str(node.leaf_text()),
        SyntaxKind::Space | SyntaxKind::Parbreak | SyntaxKind::Linebreak => out.push(' '),
        SyntaxKind::Escape => {
            if let Some(e) = node.cast::<ast::Escape>() {
                out.push(e.get());
            }
        }
        SyntaxKind::Shorthand => {
            if let Some(s) = node.cast::<ast::Shorthand>() {
                match s.get() {
                    '\u{00A0}' => out.push(' '),
                    '\u{00AD}' => {}
                    c => out.push(c),
                }
            }
        }
        SyntaxKind::SmartQuote => out.push(if node.leaf_text() == "\"" { '"' } else { '\'' }),
        SyntaxKind::Raw => {
            if let Some(raw) = node.cast::<ast::Raw>() {
                let lines: Vec<&str> = raw.lines().map(|l| l.get().as_str()).collect();
                out.push_str(&lines.join(" "));
            }
        }
        SyntaxKind::Equation => {
            let math = node.full_text();
            out.push_str(math.trim_matches('$').trim());
        }
        SyntaxKind::Ref => out.push_str(&node.full_text()),
        SyntaxKind::Link => out.push_str(node.leaf_text()),
        SyntaxKind::Label
        | SyntaxKind::LineComment
        | SyntaxKind::BlockComment
        | SyntaxKind::HeadingMarker
        | SyntaxKind::ListMarker
        | SyntaxKind::EnumMarker
        | SyntaxKind::TermMarker
        | SyntaxKind::Hash => {}
        // Of code, only the content it carries: `#emph[x]` reads as `x`.
        SyntaxKind::FuncCall => {
            for arg in node.children().filter(|c| c.kind() == SyntaxKind::Args) {
                for child in arg.children() {
                    if child.kind() == SyntaxKind::ContentBlock {
                        plain_text(child, out);
                    } else if child.kind() == SyntaxKind::Str {
                        if let Some(s) = child.cast::<ast::Str>() {
                            out.push_str(&s.get());
                        }
                    }
                }
            }
        }
        SyntaxKind::Ident | SyntaxKind::FieldAccess => {}
        _ => {
            for child in node.children() {
                plain_text(child, out);
            }
        }
    }
}

/// `text` with runs of whitespace as one space, trimmed, cut to `max` characters with `…`.
fn shorten(text: &str, max: usize) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let joined = words.join(" ");
    if joined.chars().count() <= max {
        return joined;
    }
    let cut: String = joined.chars().take(max.saturating_sub(1)).collect();
    // End on a word when one ends near enough.
    let cut = match cut.rfind(' ') {
        Some(space) if space > cut.len() * 2 / 3 => &cut[..space],
        _ => cut.as_str(),
    };
    format!("{}…", cut.trim_end_matches([' ', ',', ';', ':']))
}

/// The function call a block consists of (`#callout(..)[..]`, `#figure(..)`), if it is one.
/// A file's top-level nodes, in order, found by offset with a binary search: what keeps the
/// outline of a long file linear rather than one scan of the file per block.
struct TopLevel<'a> {
    nodes: Vec<LinkedNode<'a>>,
}

impl<'a> TopLevel<'a> {
    fn new(root: &'a SyntaxNode) -> TopLevel<'a> {
        TopLevel {
            nodes: LinkedNode::new(root).children().collect(),
        }
    }

    /// The first node of `kind` starting within `range` (at its start or after, before its end).
    fn first(&self, kind: SyntaxKind, range: &Range<usize>) -> Option<LinkedNode<'a>> {
        let from = self
            .nodes
            .partition_point(|n| n.range().start < range.start);
        self.nodes[from..]
            .iter()
            .take_while(|n| n.range().start < range.end.max(range.start + 1))
            .find(|n| n.kind() == kind)
            .cloned()
    }
}

fn heading_level(heading: Option<&LinkedNode>, call: Option<&LinkedNode>) -> usize {
    if let Some(call) = call {
        // `#heading(level: 2)[..]`
        let level = named_arg(call, "level").and_then(|v| match v.cast::<ast::Expr>() {
            Some(ast::Expr::Int(i)) => usize::try_from(i.get()).ok(),
            _ => None,
        });
        return level.unwrap_or(1).max(1);
    }
    heading
        .and_then(|h| h.cast::<ast::Heading>().map(|h| h.depth().get()))
        .unwrap_or(1)
}

/// The value of the named argument `name` of `call`.
fn named_arg<'a>(call: &LinkedNode<'a>, name: &str) -> Option<LinkedNode<'a>> {
    let args = call.children().find(|c| c.kind() == SyntaxKind::Args)?;
    args.children()
        .filter(|c| c.kind() == SyntaxKind::Named)
        .find(|c| {
            c.cast::<ast::Named>()
                .is_some_and(|n| n.name().get().as_str() == name)
        })
        .and_then(|named| {
            // The expression after the colon: the name is one too, and `name: ` with no value
            // yet has nothing else.
            named
                .children()
                .skip_while(|c| c.kind() != SyntaxKind::Colon)
                .find(|c| c.cast::<ast::Expr>().is_some())
        })
}

/// The text a call stands for in a row: a title-like named argument, else its content.
fn call_text(call: &LinkedNode) -> Option<String> {
    for name in ["title", "term", "caption", "name", "sample", "label", "by"] {
        if let Some(value) = named_arg(call, name) {
            let text = value_text(&value);
            if !text.is_empty() && text != "none" {
                return Some(text);
            }
        }
    }
    let args = call.children().find(|c| c.kind() == SyntaxKind::Args)?;
    let mut first_str = None;
    for child in args.children() {
        match child.kind() {
            SyntaxKind::ContentBlock => {
                let text = value_text(&child);
                if !text.is_empty() {
                    return Some(text);
                }
            }
            SyntaxKind::Str if first_str.is_none() => first_str = Some(value_text(&child)),
            _ => {}
        }
    }
    first_str
}

/// A value as a row shows it: a string's contents, a content block's text, else the code.
fn value_text(value: &LinkedNode) -> String {
    match value.kind() {
        SyntaxKind::Str => value
            .cast::<ast::Str>()
            .map(|s| s.get().to_string())
            .unwrap_or_default(),
        SyntaxKind::ContentBlock => {
            let mut out = String::new();
            plain_text(value.get(), &mut out);
            shorten(&out, LABEL_CHARS)
        }
        _ => shorten(&value.get().full_text(), LABEL_CHARS),
    }
}

fn tag(kind: BlockKind, level: Option<usize>) -> &'static str {
    const HEADINGS: [&str; 6] = ["H1", "H2", "H3", "H4", "H5", "H6"];
    match kind {
        BlockKind::Heading => HEADINGS[level.unwrap_or(1).clamp(1, 6) - 1],
        BlockKind::Paragraph => "P",
        BlockKind::List => "ul",
        BlockKind::Enum => "ol",
        BlockKind::Terms => "dl",
        BlockKind::Equation => "eq",
        BlockKind::Raw => "raw",
        BlockKind::Figure => "fig",
        BlockKind::Table => "tbl",
        BlockKind::Image => "img",
        BlockKind::Outline => "toc",
        BlockKind::Bibliography => "bib",
        BlockKind::Include => "typ",
        BlockKind::Call => "fn",
        BlockKind::Code => "{}",
        BlockKind::SetRule => "set",
        BlockKind::ShowRule => "show",
        BlockKind::Let => "let",
        BlockKind::Import => "imp",
        BlockKind::Comment => "//",
    }
}

fn label(
    text: &str,
    block: &SourceBlock,
    call: Option<LinkedNode>,
    heading: Option<LinkedNode>,
) -> String {
    let source = &text[block.range.clone()];
    let first_line = || shorten(source.lines().next().unwrap_or(""), LABEL_CHARS);
    let with_label = |s: String| match &block.label {
        Some(label) if s.is_empty() => label.clone(),
        _ => s,
    };
    match block.kind {
        BlockKind::Heading => {
            if let Some(call) = &call {
                return with_label(call_text(call).unwrap_or_default());
            }
            let body = heading.and_then(|h| {
                h.cast::<ast::Heading>()
                    .map(|h| h.body().to_untyped().clone())
            });
            let mut out = String::new();
            if let Some(body) = body {
                plain_text(&body, &mut out);
            }
            with_label(shorten(&out, LABEL_CHARS))
        }
        BlockKind::Paragraph | BlockKind::List | BlockKind::Enum | BlockKind::Terms => {
            excerpt(source, LABEL_CHARS)
        }
        BlockKind::Equation => {
            let math = match &block.label {
                Some(label) => source
                    .trim_end()
                    .strip_suffix(&format!("<{label}>"))
                    .unwrap_or(source),
                None => source,
            };
            with_label(shorten(math.trim().trim_matches('$'), LABEL_CHARS))
        }
        BlockKind::Raw => {
            let lang = source
                .trim_start_matches('`')
                .split_whitespace()
                .next()
                .unwrap_or("");
            let body = source.lines().nth(1).unwrap_or("");
            shorten(&format!("{lang} {body}"), LABEL_CHARS)
        }
        BlockKind::Include => block.include.clone().unwrap_or_else(first_line),
        BlockKind::Bibliography => match call.as_ref().and_then(first_string) {
            Some(file) => format!("Bibliography · {file}"),
            None => "Bibliography".to_string(),
        },
        BlockKind::Outline => "Contents".to_string(),
        BlockKind::Image => call
            .as_ref()
            .and_then(first_string)
            .unwrap_or_else(first_line),
        BlockKind::Figure | BlockKind::Table => {
            let text = call.as_ref().and_then(call_text).unwrap_or_default();
            let what = block.callee.as_deref().unwrap_or("figure");
            match (&block.label, text.is_empty()) {
                (_, false) => text,
                (Some(label), true) => label.clone(),
                (None, true) => what.to_string(),
            }
        }
        BlockKind::Call => {
            let callee = block.callee.clone().unwrap_or_default();
            match call.as_ref().and_then(call_text) {
                Some(text) if !text.is_empty() => format!("{callee} · {text}"),
                _ => callee,
            }
        }
        BlockKind::Comment => shorten(source.trim_start_matches(['/', '*', ' ']), LABEL_CHARS),
        _ => first_line(),
    }
}

/// The first string literal among a call's arguments.
fn first_string(call: &LinkedNode) -> Option<String> {
    let args = call.children().find(|c| c.kind() == SyntaxKind::Args)?;
    args.children()
        .find(|c| c.kind() == SyntaxKind::Str)
        .map(|s| value_text(&s))
}

/// Where `#include "path"` in `from` points: a path starting with `/` from the project
/// `root`, any other from `from`'s folder. `..` and `.` are resolved by name.
pub fn resolve_include(from: &Path, root: &Path, path: &str) -> PathBuf {
    let joined = match path.strip_prefix('/') {
        Some(rest) => root.join(rest),
        None => from.parent().unwrap_or(root).join(path),
    };
    let mut out = PathBuf::new();
    for part in joined.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// A row of a document's tree (see [`document_rows`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocRow {
    /// The file the row belongs to.
    pub file: PathBuf,
    /// Levels in from the tree's top.
    pub depth: usize,
    /// `None` for the row naming a file at the top; else the item and its index in its
    /// file's outline.
    pub item: Option<(usize, OutlineItem)>,
    /// For an include: the file it points to.
    pub target: Option<PathBuf>,
    /// For an include whose file has an outline: whether its rows follow.
    pub expanded: Option<bool>,
}

/// The tree of the document whose main file is `main`: a row for `main`, its outline one level
/// in, and each `#include` followed by the included file's outline one level further in when it
/// is expanded. An include is expanded when `expanded` says so for its file, and by default when
/// `open` is that file or one it includes. `outline_of` gives a file's outline (`None` when it
/// cannot be read). An include of a file already on the way down is not followed.
pub fn document_rows(
    root: &Path,
    main: &Path,
    open: &Path,
    expanded: &HashMap<PathBuf, bool>,
    outline_of: &mut dyn FnMut(&Path) -> Option<Rc<Vec<OutlineItem>>>,
) -> Vec<DocRow> {
    let mut rows = vec![DocRow {
        file: main.to_path_buf(),
        depth: 0,
        item: None,
        target: None,
        expanded: None,
    }];
    let mut walk = Walk {
        root,
        open,
        expanded,
        outline_of,
        stack: vec![main.to_path_buf()],
    };
    if let Some(items) = (walk.outline_of)(main) {
        walk.file(main, &items, 1, &mut rows);
    }
    rows
}

struct Walk<'a> {
    root: &'a Path,
    open: &'a Path,
    expanded: &'a HashMap<PathBuf, bool>,
    outline_of: &'a mut dyn FnMut(&Path) -> Option<Rc<Vec<OutlineItem>>>,
    /// The files on the way down, against include cycles.
    stack: Vec<PathBuf>,
}

impl Walk<'_> {
    /// Appends the rows of `file` at `base` depth; true when `open` is among them.
    fn file(
        &mut self,
        file: &Path,
        items: &[OutlineItem],
        base: usize,
        rows: &mut Vec<DocRow>,
    ) -> bool {
        let mut found = file == self.open;
        for (ix, item) in items.iter().enumerate() {
            let depth = base + item.depth;
            let target = item
                .include
                .as_deref()
                .map(|path| resolve_include(file, self.root, path));
            let mut row = DocRow {
                file: file.to_path_buf(),
                depth,
                item: Some((ix, item.clone())),
                target: target.clone(),
                expanded: None,
            };
            let followed = match &target {
                Some(target) if !self.stack.contains(target) && self.stack.len() < 16 => {
                    (self.outline_of)(target).map(|items| (target.clone(), items))
                }
                _ => None,
            };
            let Some((target, child_items)) = followed else {
                rows.push(row);
                continue;
            };
            let mut child_rows = Vec::new();
            self.stack.push(target.clone());
            let contains = self.file(&target, &child_items, depth + 1, &mut child_rows);
            self.stack.pop();
            found |= contains;
            let open = self.expanded.get(&target).copied().unwrap_or(contains);
            row.expanded = Some(open);
            rows.push(row);
            if open {
                rows.extend(child_rows);
            }
        }
        found
    }
}

/// Rewrites the `=` marker of the heading starting at `start` in `text` for `level`: the range
/// to replace and its new text. `None` when no `=` heading starts there.
pub fn heading_level_edit(
    text: &str,
    start: usize,
    level: usize,
) -> Option<(Range<usize>, String)> {
    let rest = text.get(start..)?;
    let marks = rest.bytes().take_while(|&b| b == b'=').count();
    if marks == 0 || level == 0 {
        return None;
    }
    Some((start..start + marks, "=".repeat(level)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = "#import \"x.typ\": *\n\n= Intro <intro>\n\nFirst *bold* words of a paragraph that goes on and on for quite a while longer than a row.\n\n#callout(kind: \"note\", title: [Counting])[Body]\n\n== Detail\n\n- one\n- two\n\n$ x^2 $ <eq:sq>\n\n= Next\n\n#figure(image(\"a.svg\"), caption: [A drawing.])\n\n#include \"chapters/one.typ\"\n\n#bibliography(\"refs.bib\")\n";

    fn rows(text: &str) -> Vec<(String, String, usize)> {
        outline(&Source::detached(text))
            .into_iter()
            .map(|i| (i.tag.to_string(), i.label, i.depth))
            .collect()
    }

    #[test]
    fn nests_blocks_under_headings_and_labels_them() {
        let got = rows(DOC);
        let want: Vec<(String, String, usize)> = [
            ("H1", "Intro", 0),
            ("P", "First bold words of a paragraph that goes on…", 1),
            ("fn", "callout · Counting", 1),
            ("H2", "Detail", 1),
            ("ul", "one two", 2),
            ("eq", "x^2", 2),
            ("H1", "Next", 0),
            ("fig", "A drawing.", 1),
            ("typ", "chapters/one.typ", 1),
            ("bib", "Bibliography · refs.bib", 1),
        ]
        .into_iter()
        .map(|(a, b, c)| (a.to_string(), b.to_string(), c))
        .collect();
        assert_eq!(got, want);
    }

    #[test]
    fn heading_calls_and_skipped_levels() {
        let got = rows("=== Deep\n\nText.\n\n#heading(level: 2)[Called]\n\n= Top");
        assert_eq!(
            got.iter()
                .map(|(t, l, d)| (t.as_str(), l.as_str(), *d))
                .collect::<Vec<_>>(),
            [
                ("H3", "Deep", 0),
                ("P", "Text.", 1),
                ("H2", "Called", 0),
                ("H1", "Top", 0)
            ]
        );
    }

    #[test]
    fn where_an_offset_is() {
        let source = Source::detached(DOC);
        let items = outline(&source);
        let at = |needle: &str| DOC.find(needle).unwrap();
        let ix = item_at(&items, at("two")).unwrap();
        assert_eq!(items[ix].tag, "ul");
        let path: Vec<&str> = heading_path(&items, ix)
            .into_iter()
            .map(|i| items[i].label.as_str())
            .collect();
        assert_eq!(path, ["Intro", "Detail"]);
        // Before the first block: nothing; between blocks: the one before.
        assert_eq!(item_at(&items, 0), None);
        let gap = items[1].range.end + 1;
        assert_eq!(item_at(&items, gap), Some(1));
        // A heading's path is itself under its parents.
        let next = items.iter().position(|i| i.label == "Next").unwrap();
        assert_eq!(heading_path(&items, next), [next]);
    }

    #[test]
    fn a_named_argument_without_a_value_is_no_label() {
        let got = rows("#callout(title: )[Body]");
        assert_eq!(got[0].1, "callout · Body");
    }

    #[test]
    fn no_items_no_path() {
        assert!(heading_path(&[], 0).is_empty());
        assert!(heading_path(&[], 3).is_empty());
    }

    #[test]
    fn excerpts_read_as_text() {
        assert_eq!(
            excerpt("Some _emph_ and #emph[call] -- a~b", 80),
            "Some emph and call – a b"
        );
        assert_eq!(excerpt("see @fig:a and `code`", 80), "see @fig:a and code");
        assert_eq!(excerpt("one two three four", 10), "one two…");
    }

    #[test]
    fn resolves_includes() {
        let root = Path::new("/p");
        assert_eq!(
            resolve_include(Path::new("/p/main.typ"), root, "chapters/a.typ"),
            Path::new("/p/chapters/a.typ")
        );
        assert_eq!(
            resolve_include(Path::new("/p/chapters/a.typ"), root, "../b.typ"),
            Path::new("/p/b.typ")
        );
        assert_eq!(
            resolve_include(Path::new("/p/chapters/a.typ"), root, "/c.typ"),
            Path::new("/p/c.typ")
        );
    }

    #[test]
    fn document_tree_follows_includes() {
        let files: HashMap<PathBuf, &str> = [
            ("/p/main.typ", "#include \"a.typ\"\n\n#include \"b.typ\""),
            ("/p/a.typ", "= A\n\nText of a."),
            ("/p/b.typ", "= B\n\n#include \"main.typ\""),
        ]
        .into_iter()
        .map(|(p, t)| (PathBuf::from(p), t))
        .collect();
        let mut outline_of = |path: &Path| {
            files
                .get(path)
                .map(|t| Rc::new(outline(&Source::detached(*t))))
        };
        let root = Path::new("/p");
        let main = Path::new("/p/main.typ");
        let show = |rows: &[DocRow]| -> Vec<String> {
            rows.iter()
                .map(|r| {
                    let label = match &r.item {
                        Some((_, item)) => item.label.clone(),
                        None => r.file.display().to_string(),
                    };
                    format!("{}{label}", "  ".repeat(r.depth))
                })
                .collect()
        };

        // Opened on a.typ: its include opens, b's stays shut.
        let none = HashMap::new();
        let rows = document_rows(root, main, Path::new("/p/a.typ"), &none, &mut outline_of);
        assert_eq!(
            show(&rows),
            [
                "/p/main.typ",
                "  a.typ",
                "    A",
                "      Text of a.",
                "  b.typ"
            ]
        );
        assert_eq!(rows[1].expanded, Some(true));
        assert_eq!(rows[4].expanded, Some(false));
        assert_eq!(rows[2].file, Path::new("/p/a.typ"));

        // Expanded by hand: b.typ opens, and its include of main.typ is not followed.
        let open_b = HashMap::from([(PathBuf::from("/p/b.typ"), true)]);
        let rows = document_rows(root, main, main, &open_b, &mut outline_of);
        assert_eq!(
            show(&rows),
            [
                "/p/main.typ",
                "  a.typ",
                "  b.typ",
                "    B",
                "      main.typ"
            ]
        );
        assert_eq!(rows[4].expanded, None);
    }

    #[test]
    fn rewrites_heading_markers() {
        assert_eq!(heading_level_edit("== A", 0, 3), Some((0..2, "===".into())));
        assert_eq!(heading_level_edit("Text", 0, 1), None);
    }
}
