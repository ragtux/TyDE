//! Turning a Typst syntax tree into flat, sorted highlight spans.

use std::ops::Range;

use typst_syntax::{LinkedNode, Source, SyntaxKind, SyntaxNode};

use crate::Scope;

/// A highlighted byte range of the source.
#[derive(Debug, Clone, Eq, PartialEq, Hash)]
pub struct Span {
    /// Byte range in the source; both ends fall on char boundaries.
    pub range: Range<usize>,
    /// What the text is.
    pub scope: Scope,
}

/// Parse `source` and highlight all of it.
///
/// Spans are sorted, non-overlapping and cover only highlighted text; adjacent spans of the
/// same scope are merged. Where scopes nest (a `*strong*` word in a heading, a `#f()` call in
/// math), the innermost wins.
pub fn highlight(source: &str) -> Vec<Span> {
    highlight_node(&typst_syntax::parse(source))
}

/// Highlight an already parsed tree, such as `Source::root()` of the compiler's source.
pub fn highlight_node(root: &SyntaxNode) -> Vec<Span> {
    let mut out = Vec::new();
    highlight_range(root, 0..root.len(), &mut out);
    out
}

/// Highlight only the bytes in `range` of an already parsed tree, appending to `out`.
///
/// Subtrees outside `range` are skipped, so the cost is proportional to the part of the tree
/// that overlaps the range (plus its ancestors), not to the document. Spans are clipped to
/// `range`; callers should pass a range on char boundaries (line ranges are).
pub fn highlight_range(root: &SyntaxNode, range: Range<usize>, out: &mut Vec<Span>) {
    let mut emitter = Emitter {
        range,
        shift: 0,
        out,
    };
    walk(&LinkedNode::new(root), None, &mut emitter);
}

struct Emitter<'a> {
    /// The wanted range, in document bytes.
    range: Range<usize>,
    /// Added to node offsets: non-zero while walking the tree of an embedded raw block.
    shift: usize,
    out: &'a mut Vec<Span>,
}

impl Emitter<'_> {
    fn emit(&mut self, range: Range<usize>, scope: Scope) {
        let start = (range.start + self.shift).max(self.range.start);
        let end = (range.end + self.shift).min(self.range.end);
        if start >= end {
            return;
        }
        if let Some(last) = self.out.last_mut() {
            if last.scope == scope && last.range.end == start {
                last.range.end = end;
                return;
            }
        }
        self.out.push(Span {
            range: start..end,
            scope,
        });
    }
}

fn walk(node: &LinkedNode, inherited: Option<Scope>, em: &mut Emitter) {
    let scope = Scope::of(node).or(inherited);
    if node.get().children().len() == 0 {
        if let Some(scope) = scope {
            em.emit(node.range(), scope);
        }
        return;
    }
    if node.kind() == SyntaxKind::Raw && embedded_typst(node, em) {
        return;
    }
    for child in node.children() {
        let r = child.range();
        if r.end + em.shift <= em.range.start {
            continue;
        }
        if r.start + em.shift >= em.range.end {
            break;
        }
        walk(&child, scope, em);
    }
}

/// Highlight the body of a ```` ```typ ```` (or `typc`, `typm`) raw block as Typst, like
/// the compiler's own rendering of it does. Delimiters and the language tag stay raw.
/// Returns `false` for other raw text.
fn embedded_typst(raw: &LinkedNode, em: &mut Emitter) -> bool {
    let children = raw.get().children().as_slice();
    let Some(lang_idx) = children
        .iter()
        .position(|c| c.kind() == SyntaxKind::RawLang)
    else {
        return false;
    };
    let parse: fn(&str) -> SyntaxNode = match children[lang_idx].leaf_text().as_str() {
        "typ" | "typst" => typst_syntax::parse,
        "typc" => typst_syntax::parse_code,
        "typm" => typst_syntax::parse_math,
        _ => return false,
    };
    let body_end = match children.last() {
        Some(last) if last.kind() == SyntaxKind::RawDelim && children.len() > 1 => {
            children.len() - 1
        }
        _ => children.len(),
    };
    let head: usize = children[..=lang_idx].iter().map(SyntaxNode::len).sum();
    let body_len: usize = children[lang_idx + 1..body_end]
        .iter()
        .map(SyntaxNode::len)
        .sum();
    let start = raw.offset();
    let (body_start, close_start) = (start + head, start + head + body_len);

    em.emit(start..body_start, Scope::Raw);
    let doc_body = (body_start + em.shift)..(close_start + em.shift);
    if doc_body.start < em.range.end && doc_body.end > em.range.start {
        let mut text = String::with_capacity(body_len);
        for child in &children[lang_idx + 1..body_end] {
            text.push_str(child.leaf_text());
        }
        let tree = parse(&text);
        let outer = em.shift;
        em.shift = outer + body_start;
        walk(&LinkedNode::new(&tree), None, em);
        em.shift = outer;
    }
    em.emit(close_start..raw.range().end, Scope::Raw);
    true
}

/// Highlight spans for a block of consecutive lines, split at line ends.
///
/// A line ends at `\n` only, as the editor's buffer counts lines (a `\r` before it stays in
/// the line). Typst's own [`typst_syntax::Lines`] also breaks at a lone `\r`, U+0085, U+2028
/// and U+2029; counting that way would hand every line after such a character another line's
/// spans.
///
/// Holds two flat buffers (spans and per-line offsets) that [`LineSpans::fill`] reuses, so an
/// editor can keep one per view and refill it on every frame without allocating once the
/// buffers have grown to the visible size.
#[derive(Debug, Clone, Default)]
pub struct LineSpans {
    first_line: usize,
    spans: Vec<Span>,
    /// `bounds[i]..bounds[i + 1]` indexes `spans` for line `first_line + i`.
    bounds: Vec<usize>,
    scratch: Vec<Span>,
    /// The byte range of each line held, its `\n` included.
    ranges: Vec<Range<usize>>,
}

impl LineSpans {
    /// An empty set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Replace the contents with the highlights of `lines` (0-based, end exclusive, lines
    /// ending at `\n`) of `source`. Lines past the end of the source are ignored.
    pub fn fill(&mut self, source: &Source, lines: Range<usize>) {
        self.spans.clear();
        self.bounds.clear();
        self.scratch.clear();
        self.ranges.clear();
        self.bounds.push(0);
        let text = source.text();
        // To the start of the first line wanted, then each wanted line.
        let (mut line, mut at) = (0, 0);
        while line < lines.start {
            match text[at..].find('\n') {
                Some(i) => (line, at) = (line + 1, at + i + 1),
                None => break,
            }
        }
        self.first_line = line;
        if line < lines.start {
            // The text has fewer lines.
            self.first_line = lines.start.min(line + 1).min(lines.end);
            return;
        }
        while line < lines.end {
            match text[at..].find('\n') {
                Some(i) => {
                    self.ranges.push(at..at + i + 1);
                    (line, at) = (line + 1, at + i + 1);
                }
                None => {
                    self.ranges.push(at..text.len());
                    break;
                }
            }
        }
        let Some(start) = self.ranges.first().map(|r| r.start) else {
            return;
        };
        let end = self.ranges.last().map_or(start, |r| r.end);
        highlight_range(source.root(), start..end, &mut self.scratch);

        let mut spans = self.scratch.iter().peekable();
        for lr in &self.ranges {
            let lr = lr.clone();
            while let Some(span) = spans.peek() {
                if span.range.start >= lr.end {
                    break;
                }
                let s = span.range.start.max(lr.start);
                let e = span.range.end.min(lr.end);
                if s < e {
                    self.spans.push(Span {
                        range: s..e,
                        scope: span.scope,
                    });
                }
                if span.range.end > lr.end {
                    break; // continues on the next line
                }
                spans.next();
            }
            self.bounds.push(self.spans.len());
        }
    }

    /// The first line held.
    pub fn first_line(&self) -> usize {
        self.first_line
    }

    /// The number of lines held (none before the first [`LineSpans::fill`]).
    pub fn len(&self) -> usize {
        self.bounds.len().saturating_sub(1)
    }

    /// Whether no lines are held.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The spans of an absolute line index, with absolute byte ranges, or an empty slice if
    /// the line is not held.
    pub fn line(&self, line: usize) -> &[Span] {
        let Some(i) = line
            .checked_sub(self.first_line)
            .filter(|&i| i < self.len())
        else {
            return &[];
        };
        &self.spans[self.bounds[i]..self.bounds[i + 1]]
    }

    /// Every held line with its spans: `(line index, spans)`.
    pub fn iter(&self) -> impl Iterator<Item = (usize, &[Span])> + '_ {
        self.bounds
            .windows(2)
            .enumerate()
            .map(|(i, w)| (self.first_line + i, &self.spans[w[0]..w[1]]))
    }

    /// All held spans, in order.
    pub fn spans(&self) -> &[Span] {
        &self.spans
    }
}

/// Parse `source` and highlight the given lines (0-based, end exclusive).
///
/// Prefer [`highlight_source_lines`] or [`LineSpans::fill`] with a kept [`Source`] in an
/// editor: they reuse the parsed tree.
pub fn highlight_lines(source: &str, lines: Range<usize>) -> LineSpans {
    highlight_source_lines(&Source::detached(source), lines)
}

/// Highlight the given lines (0-based, end exclusive) of an already parsed source.
pub fn highlight_source_lines(source: &Source, lines: Range<usize>) -> LineSpans {
    let mut out = LineSpans::new();
    out.fill(source, lines);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tagged(src: &str) -> Vec<(&str, &'static str)> {
        highlight(src)
            .into_iter()
            .map(|s| (&src[s.range], s.scope.name()))
            .collect()
    }

    #[test]
    fn an_unfilled_set_holds_no_lines() {
        let spans = LineSpans::new();
        assert_eq!(spans.len(), 0);
        assert!(spans.is_empty());
        assert!(spans.line(0).is_empty());
        assert_eq!(spans.iter().count(), 0);
        let mut filled = LineSpans::new();
        filled.fill(&Source::detached("= A\nb"), 5..9);
        assert!(filled.is_empty());
        assert!(filled.line(5).is_empty());
    }

    #[test]
    fn heading_with_strong() {
        assert_eq!(
            tagged("= A *B*"),
            [("= A ", "markup.heading"), ("*B*", "markup.strong")]
        );
    }

    #[test]
    fn named_argument_key() {
        let t = tagged("#figure(caption: [x])");
        assert!(t.contains(&("caption", "code.argument.named")), "{t:?}");
        assert!(t.contains(&("#figure", "code.function")), "{t:?}");
        let t = tagged("#let d = (a: 1, \"b\": 2)");
        assert!(t.contains(&("a", "code.dict.key")), "{t:?}");
        assert!(t.contains(&("\"b\"", "code.string")), "{t:?}");
    }

    #[test]
    fn typst_raw_blocks_are_highlighted_inside() {
        let src = "```typ\n= Hi #f(1)\n```";
        let t = tagged(src);
        assert_eq!(t.first(), Some(&("```typ", "markup.raw")));
        assert!(t.contains(&("= Hi ", "markup.heading")), "{t:?}");
        assert!(t.contains(&("#f", "code.function")), "{t:?}");
        assert_eq!(t.last(), Some(&("```", "markup.raw")));
        let t = tagged("```typc\nlet x = 1\n```");
        assert!(t.contains(&("let", "code.keyword")), "{t:?}");
        // Other languages stay one raw span.
        assert_eq!(tagged("```rust\nlet x = 1;\n```").len(), 1);
    }

    #[test]
    fn range_is_clipped() {
        let src = "#let x = \"hello\"";
        let mut out = vec![];
        highlight_range(&typst_syntax::parse(src), 11..13, &mut out);
        assert_eq!(
            out,
            [Span {
                range: 11..13,
                scope: Scope::String
            }]
        );
    }

    #[test]
    fn lines_end_at_line_feeds_only() {
        // A lone `\r`, U+0085, U+2028 and U+2029 do not end a line.
        for odd in ["\r", "\u{85}", "\u{2028}", "\u{2029}"] {
            let src = format!("a{odd}b\n= H\nc");
            let heading = src.find('=').unwrap();
            let ls = highlight_lines(&src, 0..3);
            assert_eq!(ls.len(), 3, "{odd:?}");
            assert!(ls.line(0).is_empty(), "{odd:?}");
            assert_eq!(
                ls.line(1),
                [Span {
                    range: heading..heading + 3,
                    scope: Scope::Heading
                }],
                "{odd:?}"
            );
            assert!(ls.line(2).is_empty(), "{odd:?}");
            let ls = highlight_lines(&src, 1..2);
            assert_eq!((ls.first_line(), ls.len()), (1, 1));
            assert_eq!(ls.line(1).len(), 1, "{odd:?}");
        }
        // Past the end, and at the last line.
        let ls = highlight_lines("= A\nb", 1..9);
        assert_eq!((ls.first_line(), ls.len()), (1, 1));
        let ls = highlight_lines("= A\nb\n", 2..9);
        assert_eq!((ls.first_line(), ls.len()), (2, 1));
    }

    #[test]
    fn lines_split_multiline_spans() {
        let src = "a\n/* one\ntwo */ b\n= H\n";
        let ls = highlight_lines(src, 1..3);
        assert_eq!(ls.first_line(), 1);
        assert_eq!(ls.len(), 2);
        assert_eq!(
            ls.line(1),
            [Span {
                range: 2..9,
                scope: Scope::Comment
            }]
        );
        assert_eq!(
            ls.line(2),
            [Span {
                range: 9..15,
                scope: Scope::Comment
            }]
        );
        assert!(ls.line(0).is_empty() && ls.line(3).is_empty());
        let all = highlight_lines(src, 0..100);
        assert_eq!(all.len(), 5);
        let flat: Vec<_> = all.iter().flat_map(|(_, s)| s.iter().cloned()).collect();
        assert_eq!(flat, all.spans());
    }
}
