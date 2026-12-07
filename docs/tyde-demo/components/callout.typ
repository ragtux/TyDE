#import "../theme.typ": tokens

/// A tinted box that sets a remark apart from the running text: a note, a warning or a tip.
/// kind: "note" | "warning" | "tip"
/// title: content
/// body: content
#let callout(kind: "note", title: none, body) = {
  let color = (note: tokens.note, warning: tokens.warning, tip: tokens.tip).at(kind, default: tokens.note)
  let label = (note: [Note], warning: [Warning], tip: [Tip]).at(kind, default: [Note])
  block(
    width: 100%,
    breakable: true,
    inset: (x: tokens.box-inset + 2pt, y: tokens.box-inset),
    radius: (right: tokens.radius),
    stroke: (left: 2pt + color),
    fill: color.lighten(93%),
    {
      set par(first-line-indent: 0pt, spacing: tokens.leading * 1.8)
      block(below: 0.6em, sticky: true, text(fill: color, {
        text(size: tokens.small-size, tracking: 0.12em, upper(label))
        if title != none {
          h(0.6em)
          text(weight: "semibold", title)
        }
      }))
      body
    },
  )
}
