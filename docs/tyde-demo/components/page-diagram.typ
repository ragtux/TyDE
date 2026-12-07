#import "../theme.typ": tokens

/// A page, or a two-page spread, drawn to scale with its text block shaded. Margins are given
/// as on the real page (inner = at the spine); `scale` shrinks the whole drawing. Usable inside
/// `figure(...)`; `label` is a small line set under the drawing.
/// width: length
/// height: length
/// inner: length
/// outer: length
/// top: length
/// bottom: length
/// scale: ratio
/// spread: bool
/// label: content
#let page-diagram(
  width: 210mm,
  height: 297mm,
  inner: 25mm,
  outer: 25mm,
  top: 25mm,
  bottom: 25mm,
  scale: 12%,
  spread: false,
  label: none,
) = {
  let f = scale / 100%
  let w = width * f
  let h = height * f
  let block-w = (width - inner - outer) * f
  let block-h = (height - top - bottom) * f
  let leaf(recto) = box(width: w, height: h, {
    place(rect(width: w, height: h, fill: white, stroke: tokens.hairline + tokens.muted))
    let dx = if recto { inner * f } else { outer * f }
    place(dx: dx, dy: top * f, rect(
      width: block-w,
      height: block-h,
      fill: tokens.accent.lighten(80%),
      stroke: tokens.hairline + tokens.accent.lighten(30%),
    ))
  })
  let total = if spread { 2 * w } else { w }
  let drawing = box(width: total, height: h, {
    // A faint shadow under the sheet or the open book.
    place(dx: 1.5pt, dy: 1.5pt, rect(width: total, height: h, fill: tokens.rule.lighten(30%), stroke: none))
    if spread {
      place(leaf(false))
      place(dx: w, leaf(true))
      place(dx: w, line(start: (0pt, 0pt), end: (0pt, h), stroke: tokens.hairline * 2 + tokens.muted))
    } else {
      place(leaf(true))
    }
  })
  box(stack(
    dir: ttb,
    spacing: 0.6em,
    drawing,
    if label != none {
      align(center, text(size: tokens.small-size, fill: tokens.muted, number-type: "lining", label))
    },
  ))
}
