#set text(size: 11pt)
#set par(justify: true)
#set heading(numbering: "1.1")

#show heading.where(level: 1): it => block(
  width: 100%,
  fill: rgb("#1f4fd8"),
  inset: 8pt,
  text(fill: white, it),
)

#show heading.where(level: 2): it => {
  v(4pt)
  it
  line(length: 100%, stroke: 0.5pt + gray)
}

#show "TyDE": name => box(fill: yellow.lighten(60%), outset: 2pt, name)

#show emph: set text(fill: rgb("#b02a2a"))

= Restyled

A paragraph under a heading that a show rule has wrapped in a coloured block.
The word TyDE is replaced by a highlighted box, and _emphasis_ turns red.

== Underlined subsection

#set text(fill: rgb("#225522"))

Green from here on, because of a set rule in the middle of the document.

#show quote: it => pad(left: 1em, block(stroke: (left: 2pt + gray), inset: (left: 8pt), it.body))

#quote(block: true)[
  A quotation drawn by a show rule defined just above it.
]

== Another subsection

Final paragraph.
