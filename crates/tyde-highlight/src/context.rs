//! Questions an editor asks about a position: which syntactic context, which bracket pair.

use std::ops::Range;

use typst_syntax::{LinkedNode, Side, SyntaxKind, SyntaxMode, SyntaxNode};

/// The syntactic context at a position, for auto-pairing and spellchecking.
#[derive(Debug, Copy, Clone, Eq, PartialEq, Hash)]
pub enum Context {
    /// Markup: prose, where spellchecking applies.
    Markup,
    /// Inside an equation.
    Math,
    /// Code: after `#`, inside `{…}` or arguments.
    Code,
    /// Inside raw text or a raw block.
    Raw,
    /// Inside a comment.
    Comment,
    /// Inside a string literal.
    String,
}

impl Context {
    /// Whether prose spellchecking applies here (markup, comments, strings).
    pub fn is_prose(self) -> bool {
        matches!(self, Context::Markup | Context::Comment | Context::String)
    }
}

/// The context that text typed at byte `offset` would land in.
///
/// An offset inside a string, comment or raw text yields that; otherwise it is the mode
/// after the leaf before the cursor, as `typst-syntax` defines it (`#f(|` is code, `#f[|`
/// markup, `$x|` math). Offsets past the end are clamped.
pub fn context_at(root: &SyntaxNode, offset: usize) -> Context {
    let offset = offset.min(root.len());
    let linked = LinkedNode::new(root);

    // Literal-ish nodes that swallow the cursor.
    let mut node = linked.clone();
    loop {
        let r = node.range();
        let strictly_inside = r.start < offset && offset < r.end;
        match node.kind() {
            SyntaxKind::Str if strictly_inside => return Context::String,
            SyntaxKind::Raw if strictly_inside => return Context::Raw,
            SyntaxKind::BlockComment if strictly_inside => return Context::Comment,
            // A line comment runs to the end of the line, cursor at its end included.
            SyntaxKind::LineComment | SyntaxKind::Shebang
                if r.start < offset && offset <= r.end =>
            {
                return Context::Comment;
            }
            _ => {}
        }
        let next = node.children().find(|c| {
            let r = c.range();
            r.start < offset && offset <= r.end
        });
        match next {
            Some(child) => node = child,
            None => break,
        }
    }

    let mode = match linked.leaf_at(offset, Side::Before) {
        Some(leaf) if offset > 0 => unclosed_before(&leaf).unwrap_or(leaf).mode_after(),
        _ => None,
    };
    match mode.or_else(|| root_mode(root)) {
        Some(SyntaxMode::Math) => Context::Math,
        Some(SyntaxMode::Code) => Context::Code,
        _ => Context::Markup,
    }
}

/// With incomplete input such as `#f(a, ` the parser hands trailing whitespace to the outer
/// markup, although the user is still typing inside the unclosed delimiter. For a whitespace
/// leaf right after such a construct, return the last leaf inside it.
fn unclosed_before<'a>(leaf: &LinkedNode<'a>) -> Option<LinkedNode<'a>> {
    if leaf.kind() != SyntaxKind::Space {
        return None;
    }
    let prev = leaf.prev_leaf()?;
    let mut node = prev.clone();
    while node.range().end == leaf.offset() {
        let unclosed = node.children().next().is_some_and(|first| {
            first.kind() == SyntaxKind::Error
                && matches!(first.get().leaf_text().as_str(), "(" | "[" | "{" | "$")
        });
        if unclosed {
            return Some(prev);
        }
        node = node.parent()?.clone();
    }
    None
}

fn root_mode(root: &SyntaxNode) -> Option<SyntaxMode> {
    match root.kind() {
        SyntaxKind::Math => Some(SyntaxMode::Math),
        SyntaxKind::Code => Some(SyntaxMode::Code),
        _ => Some(SyntaxMode::Markup),
    }
}

/// A matched pair of brackets.
#[derive(Debug, Clone, Eq, PartialEq, Hash)]
pub struct BracketPair {
    /// Byte range of the opening bracket.
    pub open: Range<usize>,
    /// Byte range of the closing bracket.
    pub close: Range<usize>,
}

/// The bracket pair touching byte `offset`: the bracket right after the cursor if there is
/// one, else the bracket right before it.
///
/// Brackets are `()`, `[]`, `{}` and the `$` delimiters of an equation, matched through the
/// syntax tree, so brackets inside strings, comments and raw text never match. Returns `None`
/// for a bracket without a partner (incomplete input).
pub fn matching_bracket(root: &SyntaxNode, offset: usize) -> Option<BracketPair> {
    let linked = LinkedNode::new(root);
    let after = linked
        .leaf_at(offset, Side::After)
        .filter(|l| l.offset() == offset);
    let before = (offset > 0)
        .then(|| linked.leaf_at(offset, Side::Before))
        .flatten()
        .filter(|l| l.range().end == offset);
    after
        .and_then(|l| pair_of(&l))
        .or_else(|| before.and_then(|l| pair_of(&l)))
}

#[derive(PartialEq)]
enum Dir {
    Open,
    Close,
}

fn bracket(node: &LinkedNode) -> Option<(SyntaxKind, SyntaxKind, Dir)> {
    use SyntaxKind::*;
    Some(match node.kind() {
        LeftParen => (LeftParen, RightParen, Dir::Open),
        LeftBracket => (LeftBracket, RightBracket, Dir::Open),
        LeftBrace => (LeftBrace, RightBrace, Dir::Open),
        RightParen => (LeftParen, RightParen, Dir::Close),
        RightBracket => (LeftBracket, RightBracket, Dir::Close),
        RightBrace => (LeftBrace, RightBrace, Dir::Close),
        Dollar if node.parent_kind() == Some(Equation) => {
            let parent = node.parent()?;
            let first = node.index() == 0;
            let last = node.index() + 1 == parent.get().children().len();
            if first && !last {
                (Dollar, Dollar, Dir::Open)
            } else {
                (Dollar, Dollar, Dir::Close)
            }
        }
        _ => return Option::None,
    })
}

fn pair_of(leaf: &LinkedNode) -> Option<BracketPair> {
    let (open, close, dir) = bracket(leaf)?;
    let parent = leaf.parent()?;
    let siblings: Vec<LinkedNode> = parent.children().collect();
    let i = leaf.index();
    let mut depth = 0usize;
    let partner = if dir == Dir::Open {
        siblings[i + 1..].iter().find(|s| {
            if s.kind() == close && (open != close || s.index() + 1 == siblings.len()) {
                if depth == 0 {
                    return true;
                }
                depth -= 1;
            } else if s.kind() == open && open != close {
                depth += 1;
            }
            false
        })
    } else {
        siblings[..i].iter().rev().find(|s| {
            if s.kind() == open && (open != close || s.index() == 0) {
                if depth == 0 {
                    return true;
                }
                depth -= 1;
            } else if s.kind() == close && open != close {
                depth += 1;
            }
            false
        })
    }?;
    let (a, b) = if dir == Dir::Open {
        (leaf.range(), partner.range())
    } else {
        (partner.range(), leaf.range())
    };
    Some(BracketPair { open: a, close: b })
}

#[cfg(test)]
mod tests {
    use super::*;
    use typst_syntax::parse;

    fn ctx(src: &str) -> Context {
        let at = src.find('|').unwrap();
        let text = src.replacen('|', "", 1);
        context_at(&parse(&text), at)
    }

    #[test]
    fn contexts() {
        assert_eq!(ctx("Hello |world"), Context::Markup);
        assert_eq!(ctx("$x + |y$"), Context::Math);
        assert_eq!(ctx("#f(|)"), Context::Code);
        assert_eq!(ctx("#f(a, |"), Context::Code);
        assert_eq!(ctx("#f[a |b]"), Context::Markup);
        assert_eq!(ctx("#figure(caption: [A $x|^2$])"), Context::Math);
        assert_eq!(ctx("#let s = \"ab|c\""), Context::String);
        assert_eq!(ctx("#f(\"abc\"|)"), Context::Code);
        assert_eq!(ctx("#\"abc\"| text"), Context::Code);
        assert_eq!(ctx("#\"abc\" |text"), Context::Markup);
        assert_eq!(ctx("a // note|\nb"), Context::Comment);
        assert_eq!(ctx("a // note\n|b"), Context::Markup);
        assert_eq!(ctx("a /* x| */"), Context::Comment);
        assert_eq!(ctx("```rust\nfn |main\n```"), Context::Raw);
        assert_eq!(ctx("`ra|w`"), Context::Raw);
        assert_eq!(ctx("|"), Context::Markup);
        assert_eq!(ctx("#{ let x = |1 }"), Context::Code);
        // Incomplete input: still inside the unclosed delimiter.
        assert_eq!(ctx("#f(a, |"), Context::Code);
        assert_eq!(ctx("#{ let x = |"), Context::Code);
        assert_eq!(ctx("$x + |"), Context::Math);
        assert_eq!(ctx("#f[abc |"), Context::Markup);
        assert_eq!(ctx("#(1, |"), Context::Code);
        assert_eq!(ctx("#f(a) |b"), Context::Markup);
    }

    fn pair(src: &str, at: usize) -> Option<(usize, usize)> {
        matching_bracket(&parse(src), at).map(|p| (p.open.start, p.close.start))
    }

    #[test]
    fn brackets() {
        let src = "#f(a, (b), [c])";
        assert_eq!(pair(src, 2), Some((2, 14)));
        assert_eq!(pair(src, 15), Some((2, 14)));
        assert_eq!(pair(src, 6), Some((6, 8)));
        assert_eq!(pair(src, 9), Some((6, 8)));
        assert_eq!(pair(src, 11), Some((11, 13)));
        assert_eq!(pair(src, 4), None);
        assert_eq!(pair("$ (a + b) $", 0), Some((0, 10)));
        assert_eq!(pair("$ (a + b) $", 11), Some((0, 10)));
        assert_eq!(pair("#{ x }", 1), Some((1, 5)));
        // Not code: a bracket in a string does not match.
        assert_eq!(pair("#\"(\"", 2), None);
        // Incomplete input.
        assert_eq!(pair("#f(a", 2), None);
    }
}
