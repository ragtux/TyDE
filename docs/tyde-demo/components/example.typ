#import "../theme.typ": tokens

/// A numbered worked example on a tinted ground. Attach a label after the call to refer to it.
/// title: content
/// body: content
#let example(title: none, body) = figure(
  kind: "example",
  supplement: [Example],
  numbering: "1",
  outlined: false,
  block(
    width: 100%,
    breakable: true,
    fill: tokens.tint,
    radius: tokens.radius,
    inset: (x: tokens.box-inset + 2pt, y: tokens.box-inset),
    {
      set align(left)
      set par(first-line-indent: 0pt, spacing: tokens.leading * 1.8)
      block(below: 0.6em, sticky: true, {
        text(size: tokens.small-size, tracking: 0.12em, fill: tokens.accent)[EXAMPLE #context counter(figure.where(kind: "example")).display()]
        if title != none {
          h(0.6em)
          text(weight: "semibold", title)
        }
      })
      body
    },
  ),
)
