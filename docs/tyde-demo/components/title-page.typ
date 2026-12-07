#import "../theme.typ": tokens

/// The title page: a page of its own without running heads, with the ninths construction of the
/// handbook's own margins drawn faintly behind the title.
/// title: string
/// subtitle: content
/// author: content
/// date: content
#let title-page(title: "", subtitle: none, author: none, date: none) = page(
  header: none,
  footer: none,
  numbering: none,
  background: context {
    let w = page.width
    let h = page.height
    let s = tokens.hairline + tokens.accent.lighten(65%)
    // On a page of automatic height (TyDE's Flow view lays the document out on one endless
    // page) there is no page to construct, so the diagram is left out.
    if h != auto {
      // Page diagonal from the spine head to the outer foot, and the spread diagonal from the
      // spine at half height to the outer head: the corners of the text block lie on them.
      place(line(start: (0pt, 0pt), end: (w, h), stroke: s))
      place(line(start: (0pt, h / 2), end: (w, 0pt), stroke: s))
      place(dx: w / 9, dy: h / 9, rect(width: w * 7 / 9 - w / 9, height: h * 7 / 9 - h / 9, stroke: s))
    }
  },
  {
    set par(first-line-indent: 0pt, justify: false)
    set text(hyphenate: false)
    v(14%)
    text(size: tokens.small-size + 1pt, tracking: 0.22em, fill: tokens.accent)[A HANDBOOK]
    v(1.2em)
    block(width: 66%, text(size: 34pt, weight: "regular", tracking: -0.01em, title))
    if subtitle != none {
      v(0.4em)
      text(size: tokens.section-size + 1pt, style: "italic", fill: tokens.muted, subtitle)
    }
    v(1.4em)
    line(length: 3em, stroke: 1.2pt + tokens.accent)
    v(1fr)
    set text(size: tokens.body-size + 0.5pt)
    if author != none { block(below: 0.4em, author) }
    if date != none { text(fill: tokens.muted, date) }
    v(4%)
  },
)
