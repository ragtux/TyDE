#import "../theme.typ": tokens

/// A keyboard key cap for inline use, as in "press Ctrl+S".
/// key: string
#let kbd(key) = box(
  baseline: 0.22em,
  inset: (x: 0.35em, y: 0.22em),
  radius: tokens.radius + 1pt,
  fill: tokens.tint,
  stroke: (paint: tokens.rule, thickness: tokens.hairline * 2),
  text(font: tokens.mono-font, size: 0.78em, fill: tokens.ink, number-type: "lining", key),
)
