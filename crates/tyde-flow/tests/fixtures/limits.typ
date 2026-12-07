#import "components/callout.typ": callout

#let divider() = line(length: 100%, stroke: 0.5pt + gray)
#let two-notes() = {
  callout[First generated note.]
  callout[Second generated note.]
}
#let silent() = counter("silent").step()
#let rule-twice() = { divider(); v(4pt); divider() }
#let rule-once() = divider()

= Where inference runs out

A paragraph of the main file.

#divider()

#divider()

Between the dividers and the notes.

#two-notes()

#divider()

After one call that made two things and one that made one.

#v(6pt)

#divider()

After a spacer followed by a divider.

#silent()

#divider()

After a user function with no output followed by a divider.

#rule-twice()

#rule-once()

After two calls that draw through the same helper, which neither names.

#grid(columns: (1fr, 1fr), gutter: 12pt)[
  Left cell of a grid, long enough to wrap onto a second line in its half.
][
  Right cell.
]

#rotate(-8deg)[Rotated text.]

Last paragraph.
