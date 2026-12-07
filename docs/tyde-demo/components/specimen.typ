#import "../theme.typ": tokens

/// One line of type shown at a given font, size and weight, with a small caption naming them.
/// font: string
/// size: length
/// weight: "regular" | "medium" | "semibold" | "bold"
/// sample: string
#let specimen(font: "Libertinus Serif", size: 24pt, weight: "regular", sample: "Hamburgefonstiv") = block(
  width: 100%,
  above: tokens.block-gap,
  below: tokens.block-gap,
  breakable: false,
  {
    set par(first-line-indent: 0pt, justify: false)
    block(below: 0.35em, text(font: font, size: size, weight: weight, fill: tokens.ink, hyphenate: false, number-type: "lining", sample))
    line(length: 100%, stroke: tokens.hairline + tokens.rule)
    v(-0.65em)
    text(size: tokens.small-size, fill: tokens.muted, tracking: 0.03em, number-type: "lining")[#font #sym.dot.c #repr(size) #sym.dot.c #weight]
  },
)
