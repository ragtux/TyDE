//! TyDE's own highlight scopes, stable across `typst-syntax` versions.

use typst_syntax::{LinkedNode, SyntaxKind, Tag};

macro_rules! scopes {
    ($($(#[$doc:meta])* $variant:ident => $name:literal,)*) => {
        /// A highlight category, the unit a theme assigns a [`Style`](crate::Style) to.
        ///
        /// The set is TyDE's own: it follows `typst-syntax`'s [`Tag`]s, refined where an IDE
        /// needs more (named-argument keys, constants, math identifiers). Each scope has a
        /// stable dotted [name](Scope::name) that theme files use.
        #[derive(Debug, Copy, Clone, Eq, PartialEq, Hash, Ord, PartialOrd)]
        #[repr(u8)]
        pub enum Scope {
            $($(#[$doc])* $variant,)*
        }

        impl Scope {
            /// Every scope, in declaration order (`scope as usize` indexes this list).
            pub const ALL: &'static [Scope] = &[$(Scope::$variant,)*];

            /// The stable name of the scope, e.g. `"markup.heading"`.
            pub const fn name(self) -> &'static str {
                match self {
                    $(Scope::$variant => $name,)*
                }
            }

            /// The scope with the given [name](Scope::name), if any.
            pub fn from_name(name: &str) -> Option<Scope> {
                match name {
                    $($name => Some(Scope::$variant),)*
                    _ => None,
                }
            }
        }
    };
}

scopes! {
    /// A section heading, marker included.
    Heading => "markup.heading",
    /// Strong text, `*…*`.
    Strong => "markup.strong",
    /// Emphasised text, `_…_`.
    Emph => "markup.emph",
    /// A bare URL.
    Link => "markup.link",
    /// Raw text or a raw block, delimiters and language tag included.
    Raw => "markup.raw",
    /// A label, `<name>`.
    Label => "markup.label",
    /// A reference, `@name`.
    Reference => "markup.reference",
    /// A list, enumeration or term-list marker.
    ListMarker => "markup.list.marker",
    /// The term of a term-list item.
    Term => "markup.list.term",
    /// An escape sequence, shorthand (`--`, `~`, `$->$`) or line break.
    Escape => "markup.escape",
    /// The body of an equation that no more specific math scope covers.
    Math => "math",
    /// The `$` delimiters of an equation.
    MathDelimiter => "math.delimiter",
    /// An operator with meaning in math: `^`, `_`, `/`, `&`, primes, roots.
    MathOperator => "math.operator",
    /// Parentheses that group in math (and are not printed).
    MathGrouping => "math.grouping",
    /// An identifier in math, such as `sigma` or `pi`.
    MathIdent => "math.identifier",
    /// A function called in math, such as `vec` in `vec(1, 2)`.
    MathFunction => "math.function",
    /// A keyword such as `let`, `show`, `for`, `in`, `and`.
    Keyword => "code.keyword",
    /// A language constant: `true`, `false`, `none`, `auto`.
    Constant => "code.constant",
    /// An operator in code.
    Operator => "code.operator",
    /// Punctuation in code: brackets, commas, colons, dots.
    Punctuation => "code.punctuation",
    /// A numeric literal, with or without a unit.
    Number => "code.number",
    /// A string literal.
    String => "code.string",
    /// A function or method name at a call, definition or show rule.
    Function => "code.function",
    /// The key of a named argument or parameter, `caption` in `caption: [..]`.
    NamedArgument => "code.argument.named",
    /// An identifier key in a dictionary, `a` in `(a: 1)`.
    DictKey => "code.dict.key",
    /// A variable embedded in markup or math with `#`.
    Interpolated => "code.interpolated",
    /// A line or block comment, or a shebang.
    Comment => "comment",
    /// A syntax error.
    Error => "error",
}

impl Scope {
    /// The number of scopes.
    pub const COUNT: usize = Scope::ALL.len();

    /// The direct mapping of a `typst-syntax` tag, without TyDE's refinements.
    pub const fn from_tag(tag: Tag) -> Scope {
        match tag {
            Tag::Comment => Scope::Comment,
            Tag::Punctuation => Scope::Punctuation,
            Tag::Escape => Scope::Escape,
            Tag::Strong => Scope::Strong,
            Tag::Emph => Scope::Emph,
            Tag::Link => Scope::Link,
            Tag::Raw => Scope::Raw,
            Tag::Label => Scope::Label,
            Tag::Ref => Scope::Reference,
            Tag::Heading => Scope::Heading,
            Tag::ListMarker => Scope::ListMarker,
            Tag::ListTerm => Scope::Term,
            Tag::MathDelimiter => Scope::MathDelimiter,
            Tag::MathOperator => Scope::MathOperator,
            Tag::MathGroupingParens => Scope::MathGrouping,
            Tag::Keyword => Scope::Keyword,
            Tag::Operator => Scope::Operator,
            Tag::Number => Scope::Number,
            Tag::String => Scope::String,
            Tag::Function => Scope::Function,
            Tag::Interpolated => Scope::Interpolated,
            Tag::Error => Scope::Error,
        }
    }

    /// Classify a node: `typst-syntax`'s tag, refined with what the tag set lacks.
    pub(crate) fn of(node: &LinkedNode) -> Option<Scope> {
        match node.kind() {
            // Not tagged upstream; the whole equation gets a base scope so that plain math
            // text (`x`, `2`) reads as math.
            SyntaxKind::Equation => return Some(Scope::Math),
            SyntaxKind::Bool | SyntaxKind::None | SyntaxKind::Auto => {
                return Some(Scope::Constant);
            }
            SyntaxKind::Ident => {
                if let Some(scope) = key_scope(node) {
                    return Some(scope);
                }
            }
            SyntaxKind::MathIdent | SyntaxKind::MathFieldAccess => {
                return match typst_syntax::highlight(node)? {
                    Tag::Function => Some(Scope::MathFunction),
                    _ => Some(Scope::MathIdent),
                };
            }
            SyntaxKind::Hash => {
                // `#true` / `#none` in markup: follow the refined scope of the expression.
                let next = node.next_sibling()?;
                if matches!(
                    next.kind(),
                    SyntaxKind::Bool | SyntaxKind::None | SyntaxKind::Auto
                ) {
                    return Some(Scope::Constant);
                }
            }
            // `-` and `->` in math are operators, not escapes.
            SyntaxKind::MathShorthand => return Some(Scope::MathOperator),
            // Parentheses and commas of `vec(1, 2)`, the dot of `dot.op`: still math.
            SyntaxKind::LeftParen
            | SyntaxKind::RightParen
            | SyntaxKind::Comma
            | SyntaxKind::Semicolon
            | SyntaxKind::Dot
                if matches!(
                    node.parent_kind(),
                    Some(
                        SyntaxKind::MathArgs
                            | SyntaxKind::MathDelimited
                            | SyntaxKind::MathFieldAccess
                    )
                ) =>
            {
                return Some(Scope::Math);
            }
            _ => {}
        }
        typst_syntax::highlight(node).map(Scope::from_tag)
    }
}

/// `caption` in `figure(caption: ..)` or `f(x: 1) = ..`, `a` in `(a: 1)`.
fn key_scope(node: &LinkedNode) -> Option<Scope> {
    let parent = node.parent()?;
    if parent.kind() != SyntaxKind::Named || node.index() != 0 {
        return None;
    }
    match parent.parent_kind()? {
        SyntaxKind::Args | SyntaxKind::Params => Some(Scope::NamedArgument),
        SyntaxKind::Dict => Some(Scope::DictKey),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip_and_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for (i, &scope) in Scope::ALL.iter().enumerate() {
            assert_eq!(scope as usize, i);
            assert_eq!(Scope::from_name(scope.name()), Some(scope));
            assert!(seen.insert(scope.name()));
        }
        assert_eq!(Scope::from_name("nope"), None);
    }

    #[test]
    fn every_tag_maps() {
        for &tag in Tag::LIST {
            let _ = Scope::from_tag(tag);
        }
    }
}
