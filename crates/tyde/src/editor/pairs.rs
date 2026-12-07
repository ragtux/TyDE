//! Typst's bracket pairs as you type, free of gpui: an opener typed at a bare caret brings
//! its closer, a closer typed in front of the same closer steps over it, a pair typed over
//! a selection wraps it, and Backspace between an empty pair takes both.
//!
//! What happens depends on where the caret is, as `tyde_highlight::context_at` tells:
//! nothing pairs inside raw text or a comment, `"` pairs only in code (in markup it is a
//! smart quote in prose), `$` only in markup and math, and `*` and `_` only wrap a
//! selection in markup (strong, emphasis).

use std::ops::Range;
use tyde_highlight::Context;
use tyde_text::{Buffer, Selection};

/// What typing a character does instead of inserting it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// The replacement to make, if any (a step over a closer makes none).
    pub edit: Option<(Range<usize>, String)>,
    /// The selection afterwards, in the text the edit leaves.
    pub selection: Selection,
}

fn closer_of(open: char) -> Option<char> {
    Some(match open {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        '"' => '"',
        '$' => '$',
        '*' => '*',
        '_' => '_',
        '`' => '`',
        _ => return None,
    })
}

/// Whether `ch` may open a pair in `context` (for a bare caret, `wrap == false`, or around
/// a selection).
fn pairs_in(ch: char, context: Context, wrap: bool) -> bool {
    match context {
        Context::Raw | Context::Comment => false,
        Context::String => wrap && ch != '"' && matches!(ch, '(' | '[' | '{'),
        Context::Code => matches!(ch, '(' | '[' | '{' | '"'),
        Context::Markup => match ch {
            '(' | '[' | '{' | '$' => true,
            '*' | '_' | '`' => wrap,
            _ => false,
        },
        Context::Math => matches!(ch, '(' | '[' | '{' | '$'),
    }
}

/// Characters a closer may be put in front of: nothing that would glue it to a word.
fn closes_before(next: Option<char>) -> bool {
    match next {
        None => true,
        Some(c) => c.is_whitespace() || matches!(c, ')' | ']' | '}' | ',' | ';' | ':' | '.'),
    }
}

/// What typing `ch` over `sel` does, or `None` to insert it as it is. `context` is the
/// syntax at the selection's start.
pub fn typed(buffer: &Buffer, sel: Selection, ch: char, context: Context) -> Option<Plan> {
    let head = sel.head;
    if sel.is_empty() {
        // Over-typing: the closer that is already there.
        if matches!(ch, ')' | ']' | '}' | '"' | '$')
            && buffer.char_at(head) == Some(ch)
            && !matches!(context, Context::Raw | Context::Comment)
            && (ch != '"' || context == Context::String)
        {
            return Some(Plan {
                edit: None,
                selection: Selection::caret(head + ch.len_utf8()),
            });
        }
        let close = closer_of(ch)?;
        if !pairs_in(ch, context, false) || !closes_before(buffer.char_at(head)) {
            return None;
        }
        let before = buffer.char_before(head);
        if before == Some('\\') {
            return None;
        }
        // A quote or a dollar right after a word is more likely its end than a new pair.
        if matches!(ch, '"' | '$') && before.is_some_and(char::is_alphanumeric) {
            return None;
        }
        let caret = head + ch.len_utf8();
        return Some(Plan {
            edit: Some((head..head, format!("{ch}{close}"))),
            selection: Selection::caret(caret),
        });
    }
    let close = closer_of(ch)?;
    if !pairs_in(ch, context, true) {
        return None;
    }
    let range = sel.range();
    let inner = buffer.slice(range.clone()).into_owned();
    let start = range.start + ch.len_utf8();
    let end = start + inner.len();
    let selection = if sel.is_reversed() {
        Selection::new(end, start)
    } else {
        Selection::new(start, end)
    };
    Some(Plan {
        edit: Some((range, format!("{ch}{inner}{close}"))),
        selection,
    })
}

/// Backspace at a bare caret between an opener and its closer: the range of both.
pub fn empty_pair(buffer: &Buffer, sel: Selection, context: Context) -> Option<Range<usize>> {
    if !sel.is_empty() || matches!(context, Context::Raw | Context::Comment) {
        return None;
    }
    let head = sel.head;
    let open = buffer.char_before(head)?;
    if !matches!(open, '(' | '[' | '{' | '"' | '$') {
        return None;
    }
    let close = closer_of(open)?;
    (buffer.char_at(head) == Some(close)).then(|| head - open.len_utf8()..head + close.len_utf8())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(
        text: &str,
        sel: Selection,
        ch: char,
        context: Context,
    ) -> Option<(String, Selection)> {
        let b = Buffer::new(text);
        let plan = typed(&b, sel, ch, context)?;
        let mut out = text.to_string();
        if let Some((r, t)) = plan.edit {
            out.replace_range(r, &t);
        }
        Some((out, plan.selection))
    }

    #[test]
    fn an_opener_brings_its_closer() {
        assert_eq!(
            apply("#f", Selection::caret(2), '(', Context::Code),
            Some(("#f()".into(), Selection::caret(3)))
        );
        assert_eq!(
            apply("a ", Selection::caret(2), '$', Context::Markup),
            Some(("a $$".into(), Selection::caret(3)))
        );
        // Not glued to a word that follows.
        assert_eq!(apply("#fx", Selection::caret(2), '(', Context::Code), None);
        assert_eq!(
            apply("word", Selection::caret(0), '[', Context::Markup),
            None
        );
        // Not escaped, not in raw text or comments.
        assert_eq!(apply("\\", Selection::caret(1), '(', Context::Markup), None);
        assert_eq!(apply("", Selection::caret(0), '(', Context::Raw), None);
        assert_eq!(apply("", Selection::caret(0), '{', Context::Comment), None);
        // A quote pairs in code only; in prose it is a quote.
        assert_eq!(apply("", Selection::caret(0), '"', Context::Markup), None);
        assert_eq!(
            apply("#let a = ", Selection::caret(9), '"', Context::Code),
            Some(("#let a = \"\"".into(), Selection::caret(10)))
        );
        // A dollar after a word closes rather than opens.
        assert_eq!(apply("x", Selection::caret(1), '$', Context::Markup), None);
        // Emphasis marks do not pair at a bare caret.
        assert_eq!(apply("", Selection::caret(0), '*', Context::Markup), None);
    }

    #[test]
    fn a_closer_steps_over_the_one_there() {
        assert_eq!(
            apply("#f()", Selection::caret(3), ')', Context::Code),
            Some(("#f()".into(), Selection::caret(4)))
        );
        assert_eq!(
            apply("$x$", Selection::caret(2), '$', Context::Math),
            Some(("$x$".into(), Selection::caret(3)))
        );
        assert_eq!(
            apply("#\"a\"", Selection::caret(3), '"', Context::String),
            Some(("#\"a\"".into(), Selection::caret(4)))
        );
        assert_eq!(apply("#f(x", Selection::caret(3), ')', Context::Code), None);
    }

    #[test]
    fn a_pair_wraps_the_selection() {
        assert_eq!(
            apply("say hello", Selection::new(4, 9), '*', Context::Markup),
            Some(("say *hello*".into(), Selection::new(5, 10)))
        );
        assert_eq!(
            apply("say hello", Selection::new(9, 4), '_', Context::Markup),
            Some(("say _hello_".into(), Selection::new(10, 5)))
        );
        assert_eq!(
            apply("x + y", Selection::new(0, 5), '$', Context::Markup),
            Some(("$x + y$".into(), Selection::new(1, 6)))
        );
        assert_eq!(
            apply("#(a + b)", Selection::new(2, 7), '(', Context::Code),
            Some(("#((a + b))".into(), Selection::new(3, 8)))
        );
        // In code `*` is multiplication: it replaces the selection.
        assert_eq!(
            apply("#(a)", Selection::new(2, 3), '*', Context::Code),
            None
        );
    }

    #[test]
    fn backspace_takes_an_empty_pair() {
        let b = Buffer::new("#f() $$ x");
        assert_eq!(
            empty_pair(&b, Selection::caret(3), Context::Code),
            Some(2..4)
        );
        assert_eq!(
            empty_pair(&b, Selection::caret(6), Context::Markup),
            Some(5..7)
        );
        assert_eq!(empty_pair(&b, Selection::caret(4), Context::Code), None);
        assert_eq!(empty_pair(&b, Selection::caret(3), Context::Comment), None);
    }
}
