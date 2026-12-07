#let squares = range(1, 6).map(n => (n, n * n))

#let card(n, sq) = block(
  width: 100%,
  stroke: 0.5pt + gray,
  inset: 6pt,
  [Number #n squared is #sq.],
)

= Generated content

#for (n, sq) in squares {
  card(n, sq)
}

A paragraph between the generators.

#for word in ("alpha", "beta", "gamma") [
  - Item #word
]

#let greet(name) = [Hello, #name! This sentence is produced by a function defined above.]

#greet("Ada")

#greet("Grace") And the paragraph continues in the source.

#lorem(40)

#{
  let total = 0
  for (n, sq) in squares {
    total += sq
  }
  [The squares sum to #total.]
}

#grid(
  columns: 3,
  gutter: 6pt,
  ..range(6).map(i => rect(width: 100%, height: 20pt, fill: blue.lighten(20% + i * 10%))),
)

End.
