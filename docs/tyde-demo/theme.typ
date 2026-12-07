// The look of "A Short Handbook of Page Design". TyDE's Inspector edits the values in
// `tokens`; `theme` turns them into the set and show rules for the whole document, and the
// components in `components/` read their colours and spacings from the same dictionary.
//
// The page follows the ninths construction (Villard / van de Graaf canon) on A4: inner and
// top margins are one ninth of the page width and height, outer and bottom margins two
// ninths, so the text block has the page's own proportions.

#let tokens = (
  // Page.
  paper: "a4",
  margin-inside: 23.3mm,
  margin-top: 33mm,
  margin-outside: 46.7mm,
  margin-bottom: 66mm,
  // Type.
  body-font: "Libertinus Serif",
  heading-font: "Libertinus Serif",
  mono-font: "DejaVu Sans Mono",
  math-font: "New Computer Modern Math",
  body-size: 10.5pt,
  small-size: 8.5pt,
  chapter-size: 26pt,
  section-size: 13pt,
  subsection-size: 10.5pt,
  leading: 0.62em,
  par-indent: 1.2em,
  justify: true,
  lang: "en",
  // Colour.
  ink: rgb("#211f1b"),
  muted: rgb("#6f685d"),
  accent: rgb("#9b2d20"),
  rule: rgb("#c8bfb1"),
  tint: rgb("#f5f0e6"),
  note: rgb("#2f5878"),
  warning: rgb("#a6521b"),
  tip: rgb("#4b723c"),
  // Spacing and boxes.
  block-gap: 1.1em,
  box-inset: 10pt,
  radius: 2pt,
  hairline: 0.4pt,
  // Numbering and references.
  heading-numbering: "1.1",
  equation-numbering: "(1)",
  citation-style: "chicago-author-date",
)

// A level-1 heading labelled `<app:...>` starts the appendices; from there on chapters are
// numbered A, B, ... and referred to as "Appendix".
#let _is-appendix(h) = h.has("label") and str(h.label).starts-with("app:")

#let _heading-numbering(..nums) = context {
  let n = nums.pos()
  let first-app = query(heading.where(level: 1)).filter(_is-appendix)
  let start = if first-app.len() > 0 {
    counter(heading).at(first-app.first().location()).first()
  } else { none }
  if start != none and n.first() >= start {
    numbering("A.1", n.first() - start + 1, ..n.slice(1))
  } else {
    numbering(tokens.heading-numbering, ..n)
  }
}

// The title of the chapter a page belongs to, or none in the front matter.
#let _current-chapter() = {
  let before = query(heading.where(level: 1).before(here()))
  let numbered = before.filter(h => h.numbering != none)
  if numbered.len() == 0 or before.last().numbering == none { return none }
  before.last()
}

#let _header() = context {
  let pg = here().page()
  // No running head on a page that opens a chapter.
  let opening = query(heading.where(level: 1)).any(h => h.location().page() == pg)
  if opening { return }
  let ch = _current-chapter()
  if ch == none { return }
  let num = counter(heading).at(ch.location())
  let label = {
    text(fill: tokens.accent, _heading-numbering(..num))
    h(0.7em)
    smallcaps(lower(ch.body))
  }
  set text(size: tokens.small-size, fill: tokens.muted, tracking: 0.06em)
  let odd = calc.odd(pg)
  align(if odd { right } else { left }, label)
  v(-0.5em)
  line(length: 100%, stroke: tokens.hairline + tokens.rule)
}

#let _footer() = context {
  let pg = here().page()
  set text(size: tokens.body-size, fill: tokens.ink, number-type: "old-style")
  align(if calc.odd(pg) { right } else { left }, counter(page).display())
}

#let theme(body) = {
  set document(title: [A Short Handbook of Page Design])
  set page(
    paper: tokens.paper,
    margin: (
      inside: tokens.margin-inside,
      outside: tokens.margin-outside,
      top: tokens.margin-top,
      bottom: tokens.margin-bottom,
    ),
    numbering: "1",
    header: _header(),
    header-ascent: 40%,
    footer: _footer(),
    footer-descent: 40%,
  )
  set text(
    font: tokens.body-font,
    size: tokens.body-size,
    fill: tokens.ink,
    lang: tokens.lang,
    hyphenate: true,
    number-type: "old-style",
  )
  set par(
    justify: tokens.justify,
    leading: tokens.leading,
    spacing: tokens.leading,
    first-line-indent: tokens.par-indent,
  )
  set block(above: tokens.block-gap, below: tokens.block-gap)

  // Headings.
  set heading(
    numbering: _heading-numbering,
    supplement: [Section],
  )
  show heading.where(level: 1): set heading(supplement: [Chapter])
  show <app:cheatsheet>: set heading(supplement: [Appendix])
  show heading: set text(font: tokens.heading-font, number-type: "lining")
  show heading.where(level: 1): it => {
    pagebreak(weak: true)
    // Restart per-chapter numbering of footnotes.
    counter(footnote).update(0)
    // Chapters open lower on the page than the unnumbered front and back matter.
    if it.numbering != none { v(8%) }
    if it.numbering != none {
      let num = counter(heading).at(it.location())
      block(below: 0.9em, text(
        size: tokens.small-size + 1pt,
        tracking: 0.18em,
        fill: tokens.accent,
        upper(if _is-appendix(it) [Appendix] else [Chapter]) + h(0.5em) + _heading-numbering(..num),
      ))
    }
    block(below: 0.8em, text(size: tokens.chapter-size, weight: "regular", hyphenate: false, it.body))
    line(length: 2.6em, stroke: 1.2pt + tokens.accent)
    v(if it.numbering != none { 2.2em } else { 1.2em })
  }
  show heading.where(level: 2): it => block(above: 1.8em, below: 0.9em, sticky: true, {
    set text(size: tokens.section-size, weight: "semibold")
    if it.numbering != none {
      text(fill: tokens.accent, weight: "regular", counter(heading).display(it.numbering))
      h(0.75em)
    }
    it.body
  })
  show heading.where(level: 3): it => block(above: 1.4em, below: 0.7em, sticky: true, {
    set text(size: tokens.subsection-size, weight: "regular", tracking: 0.04em)
    if it.numbering != none {
      text(fill: tokens.accent, counter(heading).display(it.numbering))
      h(0.6em)
    }
    smallcaps(lower(it.body))
  })
  show heading.where(level: 4): it => block(above: 1.2em, below: 0.6em, sticky: true,
    emph(it.body))

  // Lists and quotations.
  set list(indent: 0.4em, marker: text(fill: tokens.accent, sym.bullet))
  set enum(indent: 0.4em)
  set terms(indent: 0pt, hanging-indent: 1.2em, separator: h(0.6em), spacing: 0.55em)
  show terms: set par(first-line-indent: 0pt)
  show quote.where(block: true): it => pad(left: 1.5em, right: 1.5em, {
    set text(style: "italic")
    it
  })

  // Maths.
  set math.equation(numbering: tokens.equation-numbering)
  show math.equation: set text(font: tokens.math-font)

  // Code.
  show raw: set text(font: tokens.mono-font, size: 0.86em)
  show raw.where(block: true): it => block(
    width: 100%,
    fill: tokens.tint,
    inset: tokens.box-inset,
    radius: tokens.radius,
    stroke: (left: 2pt + tokens.rule),
    it,
  )

  // Figures, tables, captions.
  show figure: set block(above: 1.6em, below: 1.6em)
  show figure.where(kind: table): set figure.caption(position: top)
  set figure.caption(separator: [. ])
  show figure.caption: it => context {
    set text(size: tokens.small-size + 0.5pt)
    set par(justify: false, first-line-indent: 0pt)
    box(text(fill: tokens.accent, tracking: 0.04em, smallcaps(lower[#it.supplement #it.counter.display(it.numbering)])))
    it.separator
    it.body
  }
  set table(
    stroke: (_, y) => (
      top: if y == 0 { 0.8pt + tokens.ink } else if y == 1 { tokens.hairline + tokens.ink } else {
        tokens.hairline / 2 + tokens.rule
      },
    ),
    inset: (x: 0.6em, y: 0.45em),
  )
  show table: it => block(stroke: (bottom: 0.8pt + tokens.ink), it)
  show table: set text(number-type: "lining", number-width: "tabular", size: tokens.body-size - 1pt)
  show table: set par(justify: false)

  // Numbered blocks from the components (definitions, examples): shown as their body.
  show figure.where(kind: "definition"): it => it.body
  show figure.where(kind: "example"): it => it.body

  // Footnotes, links, references, citations.
  set footnote.entry(
    separator: line(length: 25%, stroke: tokens.hairline + tokens.rule),
    gap: 0.5em,
    indent: 0pt,
  )
  show footnote.entry: set text(size: tokens.small-size)
  show footnote.entry: set par(first-line-indent: 0pt)
  show link: set text(fill: tokens.accent)
  show ref: set text(fill: tokens.accent)
  set bibliography(style: tokens.citation-style)
  show bibliography: set text(size: tokens.body-size - 1pt)
  show bibliography: set par(first-line-indent: 0pt)

  // Outline.
  set outline(indent: auto)
  show outline.entry.where(level: 1): it => block(above: 0.9em, strong(it))
  show outline: set par(first-line-indent: 0pt, spacing: 0.72em)
  show outline: set block(spacing: 0.72em)

  body
}
