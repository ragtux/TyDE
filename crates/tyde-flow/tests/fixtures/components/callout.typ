// A boxed note with a title bar.
#let callout(title: "Note", tone: blue, body) = block(
  width: 100%,
  fill: tone.lighten(90%),
  stroke: (left: 3pt + tone),
  inset: 10pt,
  radius: 2pt,
)[
  #text(weight: "bold", fill: tone)[#title]

  #body
]

// A small inline badge.
#let badge(label) = box(
  fill: luma(230),
  inset: (x: 4pt, y: 1pt),
  outset: (y: 2pt),
  radius: 2pt,
  text(size: 0.8em, label),
)
