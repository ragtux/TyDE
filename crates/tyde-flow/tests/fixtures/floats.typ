= Floats and footnotes

The first paragraph has a footnote.#footnote[It is laid out at the bottom of the page, far from here.]
It continues for a little while so that there is something to see above the
float that is declared after it.

#figure(
  rect(width: 80%, height: 40pt, fill: aqua),
  caption: [A figure floated to the top.],
  placement: top,
)

The second paragraph follows the floated figure in the source, but the figure
itself is at the top of the page.

#figure(
  rect(width: 60%, height: 30pt, fill: orange),
  caption: [A figure floated to the bottom.],
  placement: bottom,
)

A third paragraph with another footnote#footnote[The second note.] in the
middle of its line.

#place(top + right, dx: -4pt, dy: 4pt)[#text(fill: red, size: 8pt)[DRAFT]]

Last paragraph, after an absolutely placed stamp.
