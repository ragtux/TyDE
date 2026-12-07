#import "@preview/cetz:0.3.0": canvas, draw
#let accent = rgb("#2443C2")
#let card(title, body, width: 100%) = block(width: width, inset: 8pt)[
  *#title* \
  #body
]
#set text(font: "Source Serif 4", size: 11pt)
#show heading.where(level: 1): it => {
  set text(fill: accent)
  it
}
#show "TyDE": name => strong(name)
#let config = (columns: 2, gutter: 1.5em, "quoted": none)
#for (i, x) in range(3).enumerate() {
  if i > 0 and x != 2 [#x] else { continue }
}
#let n = 0
#while n < 3 { n += 1 }
#context counter(page).display()
#figure(caption: [A *bold* $x^2$ caption], image("drift.svg")) <fig:drift>
#card("Title", [Body with `raw` text], width: auto)
#(true, false, none, auto)
