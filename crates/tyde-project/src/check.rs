//! The content-file check: which parts of a content file fall outside "markup plus calls to
//! known components". Flow view shows those parts as source instead of editing them visually.

use std::ops::Range;

use typst_syntax::ast;
use typst_syntax::{LinkedNode, SyntaxKind};

/// Why a construct is outside the content subset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticKind {
    /// A `#let` definition.
    Definition,
    /// A set or show rule (other than the allowed preamble ones).
    Rule,
    /// A loop or conditional.
    ControlFlow,
    /// A code block `#{ ... }` or a `context` expression.
    Code,
    /// A call to a function that is neither a built-in element nor a project component.
    UnknownCall,
    /// Any other embedded code expression (a variable, a method call, a literal...).
    Expression,
}

/// One construct that Flow view cannot edit visually.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentDiagnostic {
    /// Byte range in the content file, including the leading `#` when there is one.
    pub range: Range<usize>,
    /// The category.
    pub kind: DiagnosticKind,
    /// A short human message for the gutter or status bar.
    pub message: String,
}

/// The name of the theme function a content file may apply with `#show: theme` or
/// `#show: theme.with(..)`.
pub const THEME_FUNCTION: &str = "theme";

/// Built-in Typst functions a content file may call (and reference by bare name). This is an
/// allow-list of elements and value constructors that make sense in prose, not the whole
/// standard library: data loading, introspection, `eval` and the like are left out on purpose.
/// Members like `table.cell` are allowed when their parent is listed.
pub const BUILTIN_CALLABLES: &[&str] = &[
    // Text and inline elements.
    "text",
    "emph",
    "strong",
    "underline",
    "overline",
    "strike",
    "highlight",
    "smallcaps",
    "sub",
    "super",
    "raw",
    "link",
    "ref",
    "cite",
    "footnote",
    "linebreak",
    "smartquote",
    "upper",
    "lower",
    "lorem",
    "h",
    "box",
    // Structure.
    "heading",
    "par",
    "parbreak",
    "pagebreak",
    "colbreak",
    "list",
    "enum",
    "terms",
    "outline",
    "bibliography",
    "title",
    "quote",
    "figure",
    "table",
    "grid",
    "columns",
    "divider",
    // Layout and drawing.
    "align",
    "block",
    "stack",
    "place",
    "pad",
    "v",
    "move",
    "rotate",
    "scale",
    "hide",
    "image",
    "line",
    "rect",
    "square",
    "circle",
    "ellipse",
    "polygon",
    "curve",
    // Values commonly passed as arguments.
    "rgb",
    "luma",
    "cmyk",
    "oklab",
    "oklch",
    "color",
    "datetime",
    "label",
    "math",
    "std",
];

/// Modules whose fields may be referenced bare (`#sym.arrow`).
const SYMBOL_MODULES: &[&str] = &["sym", "emoji"];

/// Whether `name` is in [`BUILTIN_CALLABLES`].
pub fn is_builtin(name: &str) -> bool {
    BUILTIN_CALLABLES.contains(&name)
}

/// Checks a content file's source. `is_component` says whether a name is a project component.
///
/// Allowed: all markup (math is not looked into), imports and includes, `#set document(..)`,
/// `#show: theme` (or `theme.with(..)`), calls to built-ins and components whose arguments are
/// literals, plain values, content blocks (checked recursively) and further allowed calls, and
/// references to `sym`/`emoji` symbols. Everything else is reported.
pub fn check_content(text: &str, is_component: impl Fn(&str) -> bool) -> Vec<ContentDiagnostic> {
    let root = typst_syntax::parse(text);
    let mut checker = Checker {
        text,
        is_component: &is_component,
        out: Vec::new(),
    };
    checker.markup(&LinkedNode::new(&root));
    checker.out
}

struct Checker<'f> {
    text: &'f str,
    is_component: &'f dyn Fn(&str) -> bool,
    out: Vec<ContentDiagnostic>,
}

impl Checker<'_> {
    fn known(&self, name: &str) -> bool {
        is_builtin(name) || (self.is_component)(name)
    }

    fn report(&mut self, node: &LinkedNode, kind: DiagnosticKind, message: String) {
        // Include the `#` that introduced an embedded expression.
        let mut range = node.range();
        if node.prev_sibling_kind() == Some(SyntaxKind::Hash) {
            range.start -= 1;
        }
        self.out.push(ContentDiagnostic {
            range,
            kind,
            message,
        });
    }

    /// Walks markup; embedded code expressions are handed to [`Self::embedded`].
    fn markup(&mut self, node: &LinkedNode) {
        for child in node.children() {
            match child.kind() {
                SyntaxKind::Equation | SyntaxKind::Raw | SyntaxKind::Hash => {}
                kind if is_code(kind) => self.embedded(&child),
                _ => self.markup(&child),
            }
        }
    }

    /// An expression embedded in markup with `#`.
    fn embedded(&mut self, node: &LinkedNode) {
        use DiagnosticKind as K;
        let Some(expr) = node.cast::<ast::Expr>() else {
            return;
        };
        match expr {
            ast::Expr::FuncCall(_) => self.call(node),
            ast::Expr::ContentBlock(_) => self.markup(node),
            ast::Expr::ModuleImport(_) | ast::Expr::ModuleInclude(_) => {}
            ast::Expr::Ident(id) => {
                if !self.known(id.get()) {
                    self.report(node, K::Expression, format!("Variable `{}`", id.get()));
                }
            }
            ast::Expr::FieldAccess(access) => {
                // `sym.arrow.r`: a chain of plain fields on a symbol module.
                let mut target = access.target();
                while let ast::Expr::FieldAccess(inner) = target {
                    target = inner.target();
                }
                if !matches!(target, ast::Expr::Ident(id) if SYMBOL_MODULES.contains(&id.get().as_str()))
                {
                    self.report(node, K::Expression, "Field access".into());
                }
            }
            ast::Expr::LetBinding(binding) => {
                let names: Vec<String> = binding
                    .kind()
                    .bindings()
                    .iter()
                    .map(|i| format!("`{}`", i.get()))
                    .collect();
                let message = format!(
                    "Definition of {}: move it to a component or the theme",
                    if names.is_empty() {
                        "a value".into()
                    } else {
                        names.join(", ")
                    }
                );
                self.report(node, K::Definition, message);
            }
            ast::Expr::SetRule(rule) => {
                let target = root_ident(rule.target());
                if target.as_deref() != Some("document") {
                    self.report(
                        node,
                        K::Rule,
                        "Set rule: styling belongs in the theme".into(),
                    );
                }
            }
            ast::Expr::ShowRule(rule) => {
                let applies_theme = rule.selector().is_none()
                    && root_ident(rule.transform()).as_deref() == Some(THEME_FUNCTION);
                if !applies_theme {
                    self.report(
                        node,
                        K::Rule,
                        "Show rule: styling belongs in the theme".into(),
                    );
                }
            }
            ast::Expr::ForLoop(_) | ast::Expr::WhileLoop(_) => {
                self.report(node, K::ControlFlow, "Loop".into())
            }
            ast::Expr::Conditional(_) => self.report(node, K::ControlFlow, "Conditional".into()),
            ast::Expr::CodeBlock(_) => self.report(node, K::Code, "Code block".into()),
            ast::Expr::Contextual(_) => self.report(node, K::Code, "Context expression".into()),
            _ => self.report(node, K::Expression, "Code expression".into()),
        }
    }

    /// A function call, in markup or as an argument.
    fn call(&mut self, node: &LinkedNode) {
        let Some(call) = node.cast::<ast::FuncCall>() else {
            return;
        };
        let allowed = match call.callee() {
            ast::Expr::Ident(id) => self.known(id.get()),
            // `table.cell(..)`, `math.vec(..)`, `callout.with(..)`: member of a known function.
            ast::Expr::FieldAccess(access) => {
                matches!(access.target(), ast::Expr::Ident(id) if self.known(id.get()))
            }
            _ => false,
        };
        if !allowed {
            let name = node
                .children()
                .next()
                .map(|callee| &self.text[callee.range()])
                .unwrap_or_default();
            self.report(
                node,
                DiagnosticKind::UnknownCall,
                format!("`{name}` is neither a Typst element nor a project component"),
            );
            return;
        }
        if let Some(args) = node.children().find(|c| c.kind() == SyntaxKind::Args) {
            self.values(&args);
        }
    }

    /// The expressions directly inside an argument list, array or dictionary.
    fn values(&mut self, node: &LinkedNode) {
        for child in node.children() {
            match child.kind() {
                SyntaxKind::Named | SyntaxKind::Keyed => {
                    if let Some(value) = child
                        .children()
                        .rev()
                        .find(|c| c.cast::<ast::Expr>().is_some())
                    {
                        self.value(&value);
                    }
                }
                SyntaxKind::Spread => {
                    self.report(&child, DiagnosticKind::Expression, "Spread argument".into())
                }
                _ if child.cast::<ast::Expr>().is_some() => self.value(&child),
                _ => {}
            }
        }
    }

    /// One argument value.
    fn value(&mut self, node: &LinkedNode) {
        use DiagnosticKind as K;
        match node.kind() {
            SyntaxKind::ContentBlock => self.markup(node),
            SyntaxKind::FuncCall => self.call(node),
            SyntaxKind::Array | SyntaxKind::Dict => self.values(node),
            SyntaxKind::Parenthesized | SyntaxKind::Unary | SyntaxKind::Binary => {
                for child in node.children() {
                    if child.cast::<ast::Expr>().is_some() {
                        self.value(&child);
                    }
                }
            }
            SyntaxKind::Closure => self.report(node, K::Code, "Function argument".into()),
            SyntaxKind::CodeBlock => self.report(node, K::Code, "Code block".into()),
            SyntaxKind::Contextual => self.report(node, K::Code, "Context expression".into()),
            SyntaxKind::Conditional => self.report(node, K::ControlFlow, "Conditional".into()),
            SyntaxKind::ForLoop | SyntaxKind::WhileLoop => {
                self.report(node, K::ControlFlow, "Loop".into())
            }
            SyntaxKind::LetBinding => self.report(node, K::Definition, "Definition".into()),
            // Literals, identifiers (`left`, `red`, `auto`), field access, equations, labels.
            _ => {}
        }
    }
}

/// Whether a node kind is a code expression (only reachable from markup through `#`).
fn is_code(kind: SyntaxKind) -> bool {
    use SyntaxKind as S;
    matches!(
        kind,
        S::Ident
            | S::None
            | S::Auto
            | S::Bool
            | S::Int
            | S::Float
            | S::Numeric
            | S::Str
            | S::CodeBlock
            | S::ContentBlock
            | S::Parenthesized
            | S::Array
            | S::Dict
            | S::FieldAccess
            | S::FuncCall
            | S::LetBinding
            | S::SetRule
            | S::ShowRule
            | S::Contextual
            | S::Conditional
            | S::WhileLoop
            | S::ForLoop
            | S::ModuleImport
            | S::ModuleInclude
            | S::LoopBreak
            | S::LoopContinue
            | S::FuncReturn
    )
}

/// The identifier at the root of `a`, `a.b`, `a(..)` or `a.with(..)`.
fn root_ident(expr: ast::Expr) -> Option<String> {
    match expr {
        ast::Expr::Ident(id) => Some(id.get().to_string()),
        ast::Expr::FieldAccess(access) => root_ident(access.target()),
        ast::Expr::FuncCall(call) => root_ident(call.callee()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(text: &str) -> Vec<ContentDiagnostic> {
        check_content(text, |name| name == "callout")
    }

    fn kinds(text: &str) -> Vec<DiagnosticKind> {
        check(text).into_iter().map(|d| d.kind).collect()
    }

    #[test]
    fn clean_content_passes() {
        let text = r#"#import "theme.typ": theme
#import "components/callout.typ": callout
#set document(title: [Pendulum])
#show: theme.with(accent: blue)

= Intro <intro>
Some *strong* and _emph_ text with $x^2$ and a ref @intro.#footnote[A note.]

- item with #link("https://typst.app")[a link]
+ #emph[numbered]

#callout(kind: "note", title: [Calibration])[
  Inside a *callout* with #strong[nested] calls and #sym.arrow.r symbols.
]

$ T = 2 pi sqrt(L / g) $ <eq>

#figure(
  table(columns: 2, table.header[A][B], [1], [2]),
  caption: [A table.],
) <tab>

#figure(image("assets/a.svg", width: 50% + 1pt), caption: [Fig.])
#include "chapter.typ"
#bibliography("refs.bib")
"#;
        assert_eq!(check(text), vec![]);
    }

    #[test]
    fn reports_definitions_rules_and_control_flow() {
        let text = "#let x = 1\n#set text(size: 12pt)\n#show heading: emph\n#for i in range(3) [#i]\n#if true [a]\n#{ 1 + 2 }\n#context here()\n";
        let diags = check(text);
        let kinds: Vec<_> = diags.iter().map(|d| d.kind).collect();
        use DiagnosticKind as K;
        assert_eq!(
            kinds,
            [
                K::Definition,
                K::Rule,
                K::Rule,
                K::ControlFlow,
                K::ControlFlow,
                K::Code,
                K::Code
            ]
        );
        assert_eq!(&text[diags[0].range.clone()], "#let x = 1");
        assert!(diags[0].message.contains("`x`"), "{}", diags[0].message);
        assert_eq!(&text[diags[1].range.clone()], "#set text(size: 12pt)");
    }

    #[test]
    fn reports_unknown_calls_with_ranges() {
        let text = "Hello #mything(1) and #callout[#other()]";
        let diags = check(text);
        assert_eq!(diags.len(), 2, "{diags:?}");
        assert_eq!(&text[diags[0].range.clone()], "#mything(1)");
        assert_eq!(diags[0].kind, DiagnosticKind::UnknownCall);
        assert!(diags[0].message.contains("`mything`"));
        assert_eq!(&text[diags[1].range.clone()], "#other()");
    }

    #[test]
    fn reports_unknown_calls_in_arguments_and_method_calls() {
        use DiagnosticKind as K;
        assert_eq!(kinds("#figure(mything(), caption: [x])"), [K::UnknownCall]);
        assert_eq!(kinds("#callout(title: foo.bar())[x]"), [K::UnknownCall]);
        assert_eq!(kinds("#\"abc\".len()"), [K::UnknownCall]);
        assert_eq!(kinds("#callout(kind: x => x)[]"), [K::Code]);
        assert_eq!(kinds("#text(..args)[]"), [K::Expression]);
    }

    #[test]
    fn reports_variables_but_not_symbols_or_math() {
        use DiagnosticKind as K;
        assert_eq!(
            kinds("#myvar and #sym.alpha and #emoji.cat"),
            [K::Expression]
        );
        assert_eq!(kinds("$ myfunc(x) + #mything(y) $"), []);
        assert_eq!(kinds("`#let x = 1`"), []);
    }
}
