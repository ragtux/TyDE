#import "components/callout.typ": callout, badge

= Safety

Read this before switching anything on.

#callout(title: "Warning", tone: red)[
  The capacitor holds its charge for *several minutes* after the supply is
  removed. Discharge it through the bleed resistor first.
]

Ordinary text between two callouts, with a #badge[v2] badge inline.

#callout[
  A callout with the default title.

  It has two paragraphs of its own.
]

#callout(title: "Checklist")[
  - Supply off
  - Bleed resistor connected
  - Meter reads zero
]

Done.
