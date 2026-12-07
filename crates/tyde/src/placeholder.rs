//! SAMPLE CONTENT. Everything in this file is fake.
//!
//! It is the text of the mockups (`docs/design/*.dc.html`), shown so the shell looks like
//! the design before the crates that produce the real thing exist. Nothing here is read
//! from the open file. Each item names what replaces it; when the last one is replaced,
//! delete the file and the compiler lists every place that still shows sample content.

/// A row of the Document tab. Replaced by the document tree `tyde-flow` cuts from the
/// compiled document.
pub struct OutlineRow {
    /// The block's kind as the tree abbreviates it: `H1`, `P`, `fn`, `eq`, `fig`, `bib`.
    pub kind: &'static str,
    pub label: &'static str,
    pub depth: usize,
    pub weight: OutlineWeight,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OutlineWeight {
    /// The file itself.
    Root,
    /// A heading.
    Heading,
    /// A block under a heading.
    Block,
    /// The block the caret is in.
    Current,
}

const fn row(
    kind: &'static str,
    label: &'static str,
    depth: usize,
    weight: OutlineWeight,
) -> OutlineRow {
    OutlineRow {
        kind,
        label,
        depth,
        weight,
    }
}

pub const OUTLINE: &[OutlineRow] = &[
    row("typ", "main.typ", 0, OutlineWeight::Root),
    row("H1", "1 Introduction", 1, OutlineWeight::Heading),
    row("H1", "2 Method", 1, OutlineWeight::Heading),
    row("H2", "2.1 Apparatus", 2, OutlineWeight::Heading),
    row("P", "Each sample rests on…", 3, OutlineWeight::Block),
    row("fn", "callout · Calibration", 3, OutlineWeight::Current),
    row("eq", "Equation (2.1)", 3, OutlineWeight::Block),
    row("fig", "Figure 2.1", 3, OutlineWeight::Block),
    row("H2", "2.2 Procedure", 2, OutlineWeight::Heading),
    row("H1", "3 Results", 1, OutlineWeight::Heading),
    row("bib", "Bibliography · refs.bib", 1, OutlineWeight::Heading),
];

/// The breadcrumb after the file's name: where the caret is in the document. Replaced by
/// the caret's path through the document tree.
pub const BREADCRUMB_TRAIL: &[&str] = &["2 Method", "Calibration"];

/// The Inspector on a `callout` component. Replaced by the component under the caret and
/// its parameters, read by `tyde-project`.
pub mod inspector {
    pub const COMPONENT: &str = "callout";
    pub const COMPONENT_ROLE: &str = "Component";
    pub const KIND_LABEL: &str = "Kind";
    pub const KIND_CHOICES: &[&str] = &["note", "warning", "tip"];
    pub const KIND_SELECTED: usize = 0;
    pub const TITLE_LABEL: &str = "Title";
    pub const TITLE_VALUE: &str = "Calibration";
    pub const BREAK_LABEL: &str = "Allow page break inside";
    pub const BREAK_VALUE: bool = false;

    pub const TOKENS_HEADING: &str = "Style tokens";
    /// What a token row shows beside its name.
    pub enum Swatch {
        NoteFill,
        Accent,
        None,
    }
    pub const TOKENS: &[(&str, Swatch, &str)] = &[
        ("Fill", Swatch::NoteFill, "tokens.note-fill"),
        ("Rule", Swatch::Accent, "tokens.accent"),
        ("Inset", Swatch::None, "10pt"),
    ];

    pub const DOCUMENT_HEADING: &str = "Document";
    pub const DOCUMENT: &[(&str, &str)] = &[
        ("Paper", "A4, margins 25 mm"),
        ("Body", "Libertinus Serif, 11pt"),
    ];
    pub const SOURCE_LINK: &str = "Open components/callout.typ";
}

/// The page shown in Flow and Page. Replaced by the typeset blocks of the open file.
pub mod page {
    pub const RUNNING_HEAD: (&str, &str) = ("Chapter 2", "Method");
    pub const H1: &str = "2 Method";
    pub const H2: &str = "2.1 Apparatus";
    /// A paragraph as runs; `true` marks an italic run.
    pub const PARAGRAPH: &[(&str, bool)] = &[
        (
            "Each sample rests on a granite stage held at 293 K. We record the drift ",
            false,
        ),
        ("σ", true),
        (" of the probe over ", false),
        ("t", true),
        (
            " = 40 s and repeat the run five times per sample, following Okabe et al. [12].",
            false,
        ),
    ];
    pub const CALLOUT_NAME: &str = "callout";
    pub const CALLOUT_FILE: &str = "components/callout.typ";
    pub const CALLOUT_TITLE: &str = "Calibration";
    pub const CALLOUT_BODY: &[(&str, bool)] = &[
        ("Zero the probe against the reference flat before ", false),
        ("every", true),
        (
            " run; a warm stage shifts the baseline by up to 0.3 µm.",
            false,
        ),
    ];
    /// What a run of the callout's source is, for its colour.
    #[derive(Clone, Copy, PartialEq, Eq)]
    pub enum Token {
        Plain,
        Function,
        Param,
        String,
        Strong,
    }
    /// The callout's source, a line at a time.
    pub const CALLOUT_SOURCE: &[&[(&str, Token)]] = &[
        &[("#callout", Token::Function), ("(", Token::Plain)],
        &[
            ("  ", Token::Plain),
            ("kind", Token::Param),
            (": ", Token::Plain),
            ("\"note\"", Token::String),
            (",", Token::Plain),
        ],
        &[
            ("  ", Token::Plain),
            ("title", Token::Param),
            (": ", Token::Plain),
            ("\"Calibration\"", Token::String),
            (",", Token::Plain),
        ],
        &[(")[", Token::Plain)],
        &[
            (
                "  Zero the probe against the reference flat before ",
                Token::Plain,
            ),
            ("*every*", Token::Strong),
            (
                " run; a warm stage shifts the baseline by up to 0.3 µm.",
                Token::Plain,
            ),
        ],
        &[("]", Token::Plain)],
    ];
    pub const PARAGRAPH_2: &[(&str, bool)] = &[
        (
            "The drift follows an exponential relaxation with time constant ",
            false,
        ),
        ("τ", true),
        (":", false),
    ];
    pub const EQUATION: &str = "σ(t) = σ₀ e^(−t/τ)";
    pub const EQUATION_NUMBER: &str = "(2.1)";
    pub const FIGURE_CAPTION: &str = "Figure 2.1: Probe drift for sample B over one 40 s run.";
    pub const PAGE_NUMBER: &str = "7";
}

/// The status bar's items nothing computes yet. Replaced by `tyde-world`'s compile
/// result, the document's language and the view's zoom.
pub mod status {
    pub const COMPILE: &str = "Compiler not connected";
    pub const LANGUAGE: &str = "en-GB";
    pub const ZOOM_FLOW: &str = "100%";
    pub const ZOOM_PAGE: &str = "Fit width";
}
