// A template that only styles: no page geometry of its own.
#let article(title: none, author: none, body) = {
  set text(font: "New Computer Modern", size: 10.5pt)
  set par(justify: true)
  set heading(numbering: "1.")
  show heading: set text(fill: rgb("#1f4fd8"))

  align(center)[
    #text(size: 18pt, weight: "bold", title)

    #author
  ]
  v(1em)

  body
}

// A template that owns the page: paper, header, footer, two columns.
#let journal(title: none, body) = {
  set page(
    paper: "a5",
    margin: (x: 1.5cm, y: 2cm),
    header: align(right, text(size: 8pt, fill: gray)[#title]),
    footer: context align(center, text(size: 8pt, counter(page).display())),
    columns: 2,
  )
  set text(size: 9pt)
  set par(justify: true)

  place(top + center, scope: "parent", float: true, block(below: 1em, text(size: 16pt, weight: "bold", title)))

  body
}

// A template that wraps the body in a container.
#let framed(body) = {
  block(stroke: 1pt + gray, inset: 12pt, radius: 4pt, width: 100%, body)
}
