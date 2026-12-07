#import "../theme.typ": tokens

/// A highlighted box that sets a remark apart from the text.
/// kind: "note" | "warning" | "tip"
/// title: content
#let callout(kind: "note", title: none, body) = {
  let colors = (note: tokens.accent, warning: rgb("#b7791f"), tip: rgb("#2f855a"))
  let color = colors.at(kind, default: tokens.accent)
  block(
    width: 100%,
    inset: (x: 12pt, y: 10pt),
    radius: 3pt,
    stroke: (left: 3pt + color),
    fill: color.lighten(92%),
    {
      if title != none {
        block(below: 0.7em, text(weight: "bold", fill: color, title))
      }
      body
    },
  )
}
