#import "../theme.typ": tokens

/// A quotation set off from the text in a larger italic, with an optional attribution.
/// by: content
/// body: content
#let pull-quote(by: none, body) = block(
  width: 100%,
  above: tokens.block-gap * 1.6,
  below: tokens.block-gap * 1.6,
  inset: (left: 2.2em, right: 1.5em),
  breakable: false,
  {
    set par(first-line-indent: 0pt, justify: false, leading: tokens.leading * 1.1)
    place(dx: -2.4em, dy: -0.25em, text(size: 3em, fill: tokens.accent.lighten(30%), sym.quote.l.double))
    text(size: tokens.body-size * 1.25, style: "italic", body)
    if by != none {
      block(above: 0.8em, align(right, text(size: tokens.small-size + 0.5pt, fill: tokens.muted)[#sym.dash.em #by]))
    }
  },
)
