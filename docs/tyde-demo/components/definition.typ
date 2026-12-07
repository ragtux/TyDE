#import "../theme.typ": tokens

/// A numbered definition, "Definition n (term)". Attach a label after the call to refer to it.
/// term: string
/// body: content
#let definition(term: "", body) = figure(
  kind: "definition",
  supplement: [Definition],
  numbering: "1",
  outlined: false,
  block(
    width: 100%,
    breakable: true,
    inset: (left: tokens.box-inset + 2pt, y: 2pt),
    stroke: (left: tokens.hairline * 2 + tokens.accent),
    {
      set align(left)
      set par(first-line-indent: 0pt, spacing: tokens.leading * 1.8)
      text(weight: "semibold", fill: tokens.accent)[Definition #context counter(figure.where(kind: "definition")).display()]
      if term != "" and term != none [ (#emph(term))]
      h(0.6em)
      body
    },
  ),
)
