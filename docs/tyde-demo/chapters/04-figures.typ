#import "/components/lib.typ": *

= Figures, tables and references <ch:figures>

Text flows; figures do not. A paragraph can be broken at the end of any line
and continued on the next page, but a drawing, a photograph or a table must
usually be kept whole. This one difference shapes most of what follows: where
figures go on the page, how the reader finds them again, and how a document
keeps track of its own parts.

== Why figures move

Imagine a figure 90 mm tall that is referred to near the foot of a page with
only 40 mm left. There are three ways out. The figure can be shrunk until it
fits, which is rarely acceptable; the text can stop where it is and the
figure begin on the next page, which leaves a gaping hole; or the text can go
on filling the page while the figure is moved to a place where it fits. The
third solution is called *floating*, and a figure handled this way is a
*float*.

#figure(
  side-by-side(
    columns: 2,
    gutter: 24pt,
    stack(spacing: 8pt, image("/assets/float-top.svg", height: 5.2cm), [(a) `placement: top`]),
    stack(spacing: 8pt, image("/assets/float-bottom.svg", height: 5.2cm), [(b) `placement: bottom`]),
  ),
  placement: bottom,
  caption: [Two ways to float a figure. The short dark bar marks the place in
    the text that refers to the figure; the figure itself, shaded, goes to the
    top or the bottom of the page and the text closes up around it.],
) <fig:floats>

A float moves to the top or the bottom of a page, where it interrupts the text
once rather than twice, as @fig:floats shows. Readers do not mind looking up or
down for a figure, as long as it is close to the text that discusses it and
clearly referred to: "see @fig:floats" works on any page, whereas "the
figure below" breaks as soon as the layout changes.#footnote[For the same
reason, a document should not rely on a figure being on the same page as its
reference. Edits, a different paper size or a new font can all move it.]

In Typst, a `figure` stays where it is written unless it is given a
`placement`. With `placement: top` or `placement: bottom` it floats to that end
of the page, moving on to the next page if there is no room left; with
`placement: auto` Typst picks top or bottom, whichever is nearer to where the
figure appears in the text. In a multi-column layout, the argument
`scope: "parent"` lets a float span all columns. In this chapter,
@fig:floats is written with `placement: bottom`, @fig:rules with
`placement: top` and @tbl:units with `placement: auto`: compare where each
one is written in the source with where it ends up on the page.

== Captions and numbering

Every figure that the text refers to needs a number, and most need a caption.
Typst numbers figures automatically and keeps a separate count for each
*kind* of figure: content with an image is a figure, content with a table is
a table, and a block of code is a listing, so that the first table of a
document is Table 1 even if three figures precede it.#footnote[The kind is
inferred from the figure's content and can be overridden with the `kind`
argument; the word placed before the number, "Figure" or "Table", is the
figure's `supplement`.] A good caption

+ says what the figure shows, not merely what it is called;
+ explains any symbols, abbreviations or shading the figure uses;
+ makes sense on its own, for the reader who looks at the pictures first.

By convention the caption of a table goes above it, because a table is read
from the top, and the caption of a figure goes below it. This handbook follows
the convention.

=== Sub-figures

When two pictures belong together, for a comparison or a before and after,
they are best set side by side in a single figure and told apart by letters,
as (a) and (b) in @fig:floats and @fig:rules. The caption then describes both
at once, and the text can still point at a single part, as in "the
three rules of @fig:rules (b)".

== Designing tables

A table is a piece of text set in two dimensions, and it should be read as
easily as one. The most common fault is too much ink: a grid of ruled lines
around every cell, as in @fig:rules (a), is easy to draw but hard to read,
because the rules are as prominent as the data. The LaTeX package
`booktabs`#footnote[Written by Simon Fear. Its documentation puts the advice
in two short rules: never use vertical rules, and never use double rules.]
made the opposite approach popular. It uses three horizontal rules only: a
heavy one above the table, a light one under the header, and a heavy one at
the end, with space rather than lines separating the rows and columns.

#figure(
  side-by-side(
    columns: 2,
    gutter: 24pt,
    stack(spacing: 8pt, image("/assets/table-grid.svg", width: 85%), [(a) a full grid]),
    stack(spacing: 8pt, image("/assets/table-rules.svg", width: 85%), [(b) three rules]),
  ),
  placement: top,
  caption: [The same table drawn twice. In (a) every cell is boxed in; in (b)
    only three horizontal rules remain, and the alignment of the columns does
    the work of the vertical lines. Text is aligned left, numbers right.],
) <fig:rules>

Beyond the rules, a few habits make tables easier to read:

- Align text columns to the left and numbers to the right, or on the decimal
  point, so that digits of the same value line up. Tabular figures
  (@ch:type) make this work.
- Give each number the same count of decimals within a column.
- Put units in the column heading, not after every value.
- Let the header repeat when a long table breaks across pages. Typst does this
  for rows marked with `table.header`.

@tbl:space is built this way with Typst's own `table` function: rules
switched off for the whole table, and three `table.hline` calls put back where
they are wanted. It answers a practical question for this handbook's text
block, 140 mm wide and 198 mm tall (@ch:paper): how much of a page does a
picture take when it is set at the full width of the text?

#figure(
  table(
    columns: 4,
    align: (left, right, right, right),
    stroke: none,
    table.hline(stroke: 0.8pt),
    table.header([*Shape*], [*Width : height*], [*Height (mm)*], [*Share of page*]),
    table.hline(stroke: 0.4pt),
    [Panorama], [2 : 1], [70.0], [35.4 %],
    [Wide screen], [16 : 9], [78.8], [39.8 %],
    [35 mm film], [3 : 2], [93.3], [47.1 %],
    [Classic screen], [4 : 3], [105.0], [53.0 %],
    [Square], [1 : 1], [140.0], [70.7 %],
    [Portrait], [3 : 4], [186.7], [94.3 %],
    table.hline(stroke: 0.8pt),
  ),
  caption: [The height of a picture set 140 mm wide, and the share of the
    198 mm text block it fills, before adding its caption.],
) <tbl:space>

Not every table needs to be typed into the document. @tbl:units is read
from a small CSV file in the project's `assets` folder by the `data-table`
component, so that the figures can be maintained in a spreadsheet and the
document updated by recompiling. It gives the lengths that recur in this
handbook in terms of the point of @eq:point.

#figure(
  data-table(path: "/assets/length-units.csv", align: (left, left, right, right)),
  kind: table,
  placement: auto,
  caption: [Units of length in points and millimetres. The TeX point and the
    pica have no unit of their own in Typst; one pica is written `12pt`.],
) <tbl:units>

#example(title: [Sizing a full-width figure])[
  A photograph in the proportion $3:2$ is to be set at the full width $w$ of
  the text block, which is 140 mm. Its height is
  $ h = w dot 2/3 = 140 "mm" dot 2/3 approx 93.3 "mm", $ <eq:photo-height>
  which is $93.3 slash 198 approx 47$ per cent of the text block's height.
  With a two-line caption and the space around the figure, roughly half the
  page is gone, so the photograph should float: written with
  `placement: auto`, it moves to the top or the bottom of a page and the text
  fills the rest. Set at two thirds of the width instead, 93.3 mm, it would be
  62.2 mm tall and take less than a third of the page.
] <ex:sizing>

== Footnotes

A footnote carries a remark that the attentive reader may want but the
argument does not need: a source, a definition, a qualification. Typst numbers
footnotes automatically and sets them at the foot of the page on which they
are referred to; in this handbook the count starts again in every
chapter.#footnote[That restart is a choice of this handbook's theme, not a
Typst default.] Footnotes are cheap to write and expensive to read, since
each one asks the eye to leave the line and come back. If a remark is
important, it belongs in the text; if it is not, it may not belong anywhere.
A useful rule is that the text must read correctly with every footnote
deleted.#footnote[Footnotes can carry most kinds of content, including
`code`, _emphasis_ and maths such as $s_n = b dot r^n$.]

== Cross-references and labels

A *label* is a name in angle brackets placed after an element, such as
`<fig:floats>` after a figure; a *reference* is the same name after an `@`
sign, which Typst replaces with the element's supplement and number. The same
mechanism works for every numbered element in this handbook:

/ Chapters: @ch:paper, @ch:line, @ch:type, and @app:cheatsheet;
/ Figures and tables: @fig:floats, @fig:figures and @tbl:scale;
/ Equations: @eq:point, @eq:modular and, inside @ex:sizing, @eq:photo-height;
/ Definitions: the em of @def:em.

The prefixes `ch:`, `fig:`, `tbl:` and `eq:` are a convention, not a rule:
Typst treats a label as an opaque name. They pay for themselves in a long
document, where they show at a glance what a reference points at and keep
labels from colliding. An element can only be referenced if it is numbered,
since the reference has no number to print otherwise; and the supplement can
be replaced for a single reference by writing it in brackets, as in
`@fig:floats[Fig.]`, which gives @fig:floats[Fig.].

== Citations and the bibliography

Citations use the same `@` syntax as references. When the name after the `@`
is not a label in the document but a key in the bibliography file, Typst
produces a citation instead, such as @knuthplass1981 for the paper in which
Knuth and Plass describe the line-breaking method used by TeX. The function
`cite` gives more control: #cite(<knuthplass1981>, form: "prose") is the
same work cited in the "prose" form, for use as part of a sentence.

The bibliography itself is a single call to `bibliography` with the path of
a BibLaTeX `.bib` file or of a file in Typst's own Hayagriva format. Typst
formats the entries with a Citation Style Language (CSL) style chosen by name,
lists only the works that are actually cited, and links every citation to its
entry. Changing the style, from author--date to numbered for instance, changes
every citation and the list at once; nothing in the text has to be rewritten.
The design of Typst's markup and of its incremental compiler is described in
two theses @maedje2022 @haug2022.
