#import "/components/lib.typ": *

= Paper and proportion <ch:paper>

Every page begins as a sheet of paper, and the sheet comes first in every
sense: its size is usually fixed long before a word is set, and its
proportions are inherited by everything placed on it. This chapter looks at
the paper sizes in everyday use, at the margins that frame the text, and at
the old geometric recipes that relate the two.

== The A series

Most of the world buys paper in the sizes of the international standard
ISO 216 @iso216. The standard grew out of the German DIN 476 of 1922 and was
first published as an international standard in 1975; the idea behind it is
older still, and Georg Christoph Lichtenberg described the advantages of the
ratio it uses in a letter of 1786.#footnote[The DIN in DIN 476 stands for
_Deutsches Institut für Normung_, the German standards body. Many people
still call A4 paper "DIN A4".] The series rests on two rules:

+ the largest sheet, *A0*, has an area of exactly one square metre;
+ cutting a sheet in half across its longer side gives the next size down,
  and that half has _the same proportions_ as the whole.

The second rule fixes the shape. Call the short side of a sheet $a$ and the
long side $b$. Halving the sheet produces a new sheet whose long side is $a$
and whose short side is $b slash 2$. If the two sheets are to be similar, the
ratio of long to short side must not change:

$ b / a = a / (b slash 2) quad ==> quad b^2 = 2 a^2
  quad ==> quad b / a = sqrt(2) approx 1.414 $ <eq:halving>

No other rectangle has this property: the ratio $1 : sqrt(2)$ is the only one
that survives halving. The first rule then fixes the size. With $a b = 1
"m"^2$ and $b = sqrt(2) thin a$,

$ a_0 = 2^(-1 slash 4) "m" approx 0.841 "m", quad
  b_0 = 2^(1 slash 4) "m" approx 1.189 "m", $ <eq:a0>

and, since each halving divides the area by two, sheet A$n$ has an area of
$2^(-n) thin "m"^2$ and a short side of $2^(-1 slash 4 - n slash 2)$ metres.
The standard rounds these to whole millimetres: each size is the previous one
with its long side halved and rounded down, which is why A1 is 594 mm wide
rather than 594.5 mm. @tbl:a-series lists the sizes from A0 to A6, read from
a small CSV file that lives with the document's assets.

#figure(
  data-table(path: "/assets/paper-sizes.csv", columns: 4, align: (left, right, right, right)),
  kind: table,
  caption: [The A-series sizes from A0 to A6, with the area each would have
    if the sides were not rounded. Every size is half the one above it.],
) <tbl:a-series>

Because every A size has the same shape, a page can be enlarged or reduced
from one size to another without cropping or leaving a border: two A5 pages
fit side by side on one sheet of A4, and an A4 original copies onto A3 at
$sqrt(2) approx 141%$. ISO 216 also defines a *B series*, whose sizes are the
geometric means of neighbouring A sizes (B0 is 1000 by 1414 mm), and the
related C series of envelopes is designed so that an A4 sheet fits flat in a
C4 envelope.#footnote[The C sizes are defined in ISO 269, not in ISO 216
itself, and each lies between the A and B size of the same number.]

=== A comparison with US Letter

North America uses a different system, based on inches. US Letter measures
$8.5 times 11$ inches, that is $215.9 times 279.4$ mm. Compared with A4 it is
5.9 mm wider and 17.6 mm shorter, and its proportion is
$11 slash 8.5 approx 1.294$ against $sqrt(2) approx 1.414$, so Letter is
noticeably squatter. Halving it gives $5.5 times 8.5$ inches,
with a ratio of about 1.545: the Letter family does not keep its shape the way
the A series does. A document meant to print well on both sizes should leave
enough margin on all sides to absorb the difference. In Typst the paper is
one setting, `paper: "a4"` or `paper: "us-letter"`, on the page; A4 is the
default.

== Margins and the text block

The part of the page that carries the text is the *text block*, or type
area.#footnote[German printers say _Satzspiegel_, literally the "type
mirror".] What lies around it are the
margins, and on a printed page they are not interchangeable:

/ Inner margin: the margin at the spine, also called the back margin. Part of
  it disappears into the binding.
/ Outer margin: the margin at the fore-edge, where the reader's thumbs hold
  the book.
/ Top margin: the head margin, above the text block.
/ Bottom margin: the foot margin, usually the largest of the four.

On a single loose sheet, such as a letter or a report printed on one side,
symmetric margins are natural. Once pages face each other in a bound book,
the unit of design becomes the *spread*: the left-hand page (verso) and the
right-hand page (recto) seen together. The two inner margins then sit side by
side and read as one band of white down the middle, so each is usually made
narrower than an outer margin. @fig:a4-plain shows the plain arrangement that
Typst uses by default: for A4 the margin is 2.5 cm on every side, the
default being $2.5 slash 21$ of the shorter side of the page.

#figure(
  side-by-side(
    columns: 2,
    page-diagram(width: 210mm, height: 297mm, inner: 25mm, outer: 25mm, top: 25mm, bottom: 25mm, scale: 16%, label: [A4, 25 mm margins]),
    page-diagram(width: 215.9mm, height: 279.4mm, inner: 25mm, outer: 25mm, top: 25mm, bottom: 25mm, scale: 16%, label: [Letter, 25 mm margins]),
  ),
  caption: [The same uniform margins on A4 and on US Letter, drawn at the
    same scale. The text blocks differ by 5.9 mm in width and 17.6 mm in
    height.],
) <fig:a4-plain>

Uniform margins are tidy but slightly inert. Since the Middle Ages, scribes
and printers have preferred a text block that sits a little high on the page
and a little towards the spine, so that the optical centre of the text lies
above the geometric centre of the page and the two blocks of a spread are
held together.

== Canons of page construction

A _canon_ of page construction is a recipe that derives the text block from
the page by geometry alone, without measuring. Jan Tschichold, who studied
medieval manuscripts and early printed books, published several of these
constructions and argued that the best of them were in common use long before
anyone wrote them down @tschichold1991.

#definition(term: [Van de Graaf canon])[
  Divide the width and the height of the page into nine equal parts. The
  inner margin is one ninth of the width and the outer margin two ninths; the
  top margin is one ninth of the height and the bottom margin two ninths.
]

This is the form in which the canon is easiest to apply; J. A. van de Graaf
reached the same text block with a construction of diagonals drawn across
the spread and across each page, and the corners of the resulting block lie
on those diagonals. Since the margins take away a third of each dimension,
the text block is $2 slash 3$ as wide and $2 slash 3$ as tall as the page: it
always has the page's proportions and covers $(2 slash 3)^2 = 4 slash 9$,
about 44 per cent, of its area.

On a page of width $W$ and height $H$, the four margins are

$ m_"inner" = W / 9, quad m_"top" = H / 9, quad
  m_"outer" = (2 W) / 9, quad m_"bottom" = (2 H) / 9. $ <eq:canon>

The construction is at its most elegant on a page in the proportion $2:3$.
There $H = 3 W slash 2$, and @eq:canon gives margins of $W slash 9$,
$W slash 6$, $2 W slash 9$ and $W slash 3$. Multiplied by 18 these are in the
ratio

$ m_"inner" : m_"top" : m_"outer" : m_"bottom" = 2 : 3 : 4 : 6, $ <eq:2346>

and the height of the text block, $2 H slash 3$, is exactly the width $W$ of
the page. @fig:canon shows such a page, 180 mm by 270 mm, and the spread it
forms with its facing page; the two inner margins together are as wide as
one outer margin.

#figure(
  side-by-side(
    columns: 2,
    gutter: 18pt,
    page-diagram(width: 180mm, height: 270mm, inner: 20mm, outer: 40mm, top: 30mm, bottom: 60mm, scale: 18%, label: [Recto, 180 × 270 mm]),
    page-diagram(width: 180mm, height: 270mm, inner: 20mm, outer: 40mm, top: 30mm, bottom: 60mm, scale: 18%, spread: true, label: [Spread]),
  ),
  caption: [The Van de Graaf canon on a $2:3$ page. The margins are 20, 30,
    40 and 60 mm (inner, top, outer, bottom), in the ratio of @eq:2346; the
    text block is 120 by 180 mm, as tall as the page is wide.],
) <fig:canon>

Applied to A4, the same ninths give margins of about 23, 33, 47 and 66 mm
and a text block of 140 by 198 mm; these are the margins of the handbook
you are reading. That is generous white space by the
standards of a report, and the canon is best read as a starting point: a
book of reference with wide tables may want a larger type area, while a
volume of poetry can afford more margin still. Whatever the proportions, the
width of the text block also sets the length of the line, the subject of
@ch:line, and with it the choice of type size discussed in @ch:type.

#callout(kind: "tip", title: [Margins in Typst])[
  Asymmetric margins for a bound document are written with the keys
  `inside` and `outside` instead of `left` and `right`, for example
  `margin: (inside: 20mm, outside: 40mm, top: 30mm, bottom: 60mm)`. Typst then
  swaps them on left- and right-hand pages. The settings used in this
  handbook are collected in @app:cheatsheet.
]

== Classic proportions

The ratios $1 : sqrt(2)$ and $2 : 3$ are two of a small family of rectangles
that recur in the design of pages, alongside simple ratios such as $3:4$ and
the _golden section_. A rectangle is in the golden section when removing a
square from it leaves a smaller rectangle of the same shape. If its sides are
$a > b$, that means

$ a / b = (a + b) / a = phi quad ==> quad phi^2 = phi + 1
  quad ==> quad phi = (1 + sqrt(5)) / 2 approx 1.618. $ <eq:golden>

Comparing @eq:golden with @eq:halving shows how the two famous ratios differ
in spirit: the A series is defined by what happens when a sheet is _halved_,
the golden section by what happens when a square is _removed_. @tbl:ratios
puts the common page proportions side by side.

#figure(
  table(
    columns: 3,
    align: (left, right, left),
    stroke: none,
    table.hline(),
    table.header([*Proportion*], [*Height ÷ width*], [*Where it is found*]),
    table.hline(stroke: 0.5pt),
    [US Letter], [1.294], [8.5 by 11 inch paper],
    [$3 : 4$], [1.333], [many photographic and screen formats],
    [$1 : sqrt(2)$], [1.414], [the ISO A, B and C series],
    [$2 : 3$], [1.500], [the page of @fig:canon; the 35 mm film frame],
    [$1 : phi$], [1.618], [the golden section of @eq:golden],
    table.hline(),
  ),
  caption: [Some common page proportions, from squatter to taller.],
) <tbl:ratios>

None of these ratios is beautiful by decree, and claims that one of them is
universally preferred by the eye are hard to support. What they offer is
consistency: when the page, the text block and the figures on it share a
proportion, the parts of a spread relate to one another and the design holds
together. Bringhurst gives a whole chapter to choosing page proportions and
relating the text block to them @bringhurst2004; how figures and tables can
do the same is the subject of @ch:figures.
