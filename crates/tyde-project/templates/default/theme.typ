// The look of this project. TyDE's Inspector edits the values in `tokens`;
// `theme` turns them into set and show rules for the whole document.

#let tokens = (
  paper: "a4",
  margin: 2.5cm,
  body-font: "Libertinus Serif",
  heading-font: "New Computer Modern",
  mono-font: "DejaVu Sans Mono",
  body-size: 11pt,
  leading: 0.65em,
  justify: true,
  ink: rgb("#1f2329"),
  accent: rgb("#2a56c6"),
  heading-numbering: "1.1",
  equation-numbering: "(1)",
)

#let theme(body) = {
  set page(paper: tokens.paper, margin: tokens.margin, numbering: "1")
  set text(font: tokens.body-font, size: tokens.body-size, fill: tokens.ink, lang: "en")
  set par(justify: tokens.justify, leading: tokens.leading)
  set heading(numbering: tokens.heading-numbering)
  set math.equation(numbering: tokens.equation-numbering)
  show heading: set text(font: tokens.heading-font, fill: tokens.accent)
  show raw: set text(font: tokens.mono-font)
  show link: set text(fill: tokens.accent)
  body
}
