#import "/components/lib.typ": *

= Type and hierarchy <ch:type>

Once the page and its text block are fixed (@ch:paper) and the length of the
line is known (@ch:line), the next decisions concern the type itself: which
faces, at which sizes, and how the levels of a document are told apart. This
chapter introduces the units in which type is measured, the main families of
letterforms, a simple way of choosing a set of sizes that belong together, and
the quieter means of emphasis that a well-made font provides.

== Measuring type

=== Points and the em

Type is measured in *points*. The point has had many definitions over the
centuries; the one in use almost everywhere today comes from desktop
publishing, where PostScript fixed it at exactly one seventy-second of an
inch:

$ 1 "pt" = 1/72 "in" = 25.4/72 "mm" approx 0.3528 "mm". $ <eq:point>

Twelve points make a *pica*, one sixth of an inch. Typst's `pt` is this
desktop-publishing point. TeX, which kept the older Anglo-American printer's
point, defines its `pt` as $1 slash 72.27$ inch and calls the
desktop-publishing point a "big point", `bp` @knuth1984. The difference,
0.27 pt in every inch, is under 0.4 per cent: invisible in a single letter, but
enough to make the same measurements come out differently in the two systems.

The size of a font, "10.5 pt" or "24 pt", does not measure any particular
letter. In metal type it was the height of the body, the block of metal on
which the letter was cast; in a digital font it is the height of the *em
square*, the design grid on which every glyph is drawn. The letters
themselves sit inside that square, and different typefaces fill it in very
different ways.

#definition(term: "em")[
  A length equal to the current type size: at 10.5 pt, one em is 10.5 pt; at
  24 pt, it is 24 pt. Spacing given in ems scales with the text. In Typst it is
  written `1em`, and it is the natural unit for indents, gaps between words
  and the space around headings.
] <def:em>

The em dash, ---, takes its name from the unit, and the en dash, --, from
the *en*, half an em. Because an em grows with the type, a paragraph indent of
`1.2em` stays in proportion whether the text is set at 9 pt in a footnote or
at 12 pt in the body.

=== The x-height

Two typefaces at the same nominal size can look quite different in size. What
the eye judges is mostly the *x-height*: the height of the lowercase letters
without ascenders or descenders, such as _x_, _a_ and _o_. A face with a large
x-height reads as larger, and usually needs a little more leading, than one
with a small x-height at the same point size. The specimens below are all set
at 24 pt; compare the height of their lowercase letters.

#specimen(font: "Libertinus Serif", size: 24pt, sample: "Hamburgefonstiv")
#specimen(font: "New Computer Modern", size: 24pt, sample: "Hamburgefonstiv")
#specimen(font: "DejaVu Sans Mono", size: 24pt, sample: "Hamburgefonstiv")

The word _Hamburgefonstiv_ is a traditional test word of type designers: it
packs most of the characteristic lowercase shapes, round, straight and
diagonal, into a single line.

== Families of letterforms

The specimens above show the three fonts that Typst carries inside its own
program, so that a document compiles the same everywhere even when no fonts
are installed. They also stand for three broad families.

/ Serif: Letters end in small finishing strokes, the serifs, and their strokes
  usually vary in thickness. Libertinus Serif, a descendant of Linux Libertine
  and Typst's default text face, belongs here, as does New Computer Modern,
  based on the Computer Modern that Donald Knuth designed for TeX.
/ Sans serif: Letters without serifs and often with a more even stroke. Sans
  faces are common on screens, in signage and in headings.
/ Monospace: Every character occupies the same width, as on a typewriter. This
  keeps columns of code aligned, which is why Typst sets raw text such as
  `#figure(..)` in DejaVu Sans Mono, itself a sans-serif monospaced face.

For long reading in print, serif faces remain the conventional choice, while
sans and monospaced faces serve for contrast: captions, labels, code. Two
faces are usually plenty for a document; a third should have a clear job of
its own.

#callout(kind: "note", title: [Fonts and portability])[
  The three embedded fonts are always available, which makes them a safe
  default for a project that will be compiled on other machines. Any other
  font must be installed on every machine, or placed in the project folder,
  where Typst can find it.
]

== A scale of sizes

A document needs only a handful of sizes: one for the text, a smaller one for
notes and captions, and a few larger ones for headings and titles. Chosen one
at a time, they tend to end up arbitrary; chosen from a *scale*, they relate to
one another the way the notes of a musical scale do. #cite(<bringhurst2004>, form: "prose") makes
the case for always composing with such a scale, whether the traditional
series of printers' sizes or one of the designer's own.

A *modular scale* starts from a base size $b$, usually the size of the text,
and multiplies it repeatedly by a fixed ratio $r$. Step $n$ of the scale is

$ s_n = b dot r^n, quad n = dots, -2, -1, 0, 1, 2, dots $ <eq:modular>

so that steps above the text get larger and steps below it smaller, and any
two neighbouring sizes stand in the same proportion $r$. @tbl:scale computes
the scale for a base of 11 pt and a ratio of $r = 1.25 = 5 slash 4$, the
interval that musicians call a major third.

#figure(
  table(
    columns: 4,
    align: (right, right, right, left),
    stroke: none,
    table.hline(),
    table.header([*Step $n$*], [*$r^n$*], [*Size (pt)*], [*Possible use*]),
    table.hline(stroke: 0.5pt),
    [−2], [0.6400], [7.04], [small print],
    [−1], [0.8000], [8.80], [footnotes, captions],
    [0], [1.0000], [11.00], [body text],
    [1], [1.2500], [13.75], [section headings],
    [2], [1.5625], [17.19], [chapter subtitles],
    [3], [1.9531], [21.48], [],
    [4], [2.4414], [26.86], [chapter titles],
    [5], [3.0518], [33.57], [title page],
    table.hline(),
  ),
  caption: [A modular scale from @eq:modular with $b = 11$ pt and
    $r = 1.25$. Factors are rounded to four decimals and sizes to
    hundredths of a point.],
) <tbl:scale>

Nothing obliges a design to use every step. In practice the sizes are also
rounded to a half or a whole point, and a slightly different ratio, such as
$1.2$ or $4 slash 3$, may suit a document with more or fewer levels. The value
of the scale lies in the relation, not in the decimals.

== Hierarchy

Headings show the reader how a text is organised. The levels must be told
apart at a glance, but each step down should be a smaller step than the one
above it. A typographer has several means to mark a level:

- *size*, taken from the scale;
- *weight* and *style*: regular, semibold, bold, italic, small capitals;
- *space* above and below, which ties a heading to the text it introduces;
- *position*, flush left, centred or hanging into the margin;
- *numbering*, which also makes a heading a target for cross-references.

It is rarely necessary to use more than two of these at once. A level-one
heading in this handbook differs from the text mainly in size and space; a
section heading uses a modestly larger, heavier type; a sub-section, such as
"Points and the em" above, uses small capitals at the size of the text. In
Typst the levels are written with one, two or three equals signs, and the
theme decides how each level looks.

#callout(kind: "tip", title: [Three levels are usually enough])[
  If a document seems to need a fourth or fifth level of headings, consider
  whether some of them would read better as a term list, a run-in heading at
  the start of a paragraph, or a separate chapter.
]

== Emphasis within the text

=== Italic, weight and small capitals

The quietest and oldest form of emphasis is the *italic*. Italic type was first
cut for Aldus Manutius in Venice, where it appeared in an edition of Virgil in
1501; at the time it was used for whole books, and only later became a
companion to roman type for _emphasis_, titles and foreign words. Bold type is
louder: it is visible from across the page, which suits headings and terms
being defined better than words inside a sentence. A face with a *semibold*
weight, as Libertinus Serif has, gives a middle step between the two.

#specimen(font: "Libertinus Serif", size: 18pt, weight: "semibold", sample: "Semibold sits between")
#specimen(font: "Libertinus Serif", size: 18pt, weight: "bold", sample: "regular and bold")

*Small capitals* are capital letters drawn at about the height of the
lowercase, with strokes matched to the text. They suit abbreviations and
acronyms, which in full capitals stand out more than they deserve: compare
NASA and UNESCO with #smallcaps[nasa] and #smallcaps[unesco]. True small
capitals come from the font; capitals merely scaled down look thin and pale
next to the text around them.

=== Figures

Digits come in two main forms. *Lining figures* are as tall as the capitals
and stand on the baseline like them; *old-style figures*, also called
text figures, vary in height like lowercase letters, with some digits rising
above the x-height and others descending below the baseline:

#pad(y: 0.5em, align(center, text(size: 14pt)[
  #text(number-type: "lining")[0123456789]
  #h(1.5em) #text(size: 10.5pt)[against] #h(1.5em)
  #text(number-type: "old-style")[0123456789]
]))

Old-style figures blend into running text, where a date like 1501 or a page
number should not shout; lining figures match capitals and suit headings and
tables. Independently of their height, figures are either *proportional*, each
as wide as its shape requires, or *tabular*, all the same width, so that
numbers in a column line up digit by digit. @fig:figures sets the same column
both ways.

#figure(
  side-by-side(
    columns: 2,
    [
      #box(text(size: 13pt, number-width: "proportional", number-type: "lining", align(right)[1,111.11 \ 808.08 \ 4,711.70 \ 10,000.01]))

      (a) proportional
    ],
    [
      #box(text(size: 13pt, number-width: "tabular", number-type: "lining", align(right)[1,111.11 \ 808.08 \ 4,711.70 \ 10,000.01]))

      (b) tabular
    ],
  ),
  caption: [The same right-aligned column with proportional and with tabular
    lining figures. Only with tabular figures do the decimal points line up.],
) <fig:figures>

OpenType fonts that offer these variants expose them as features, and Typst
selects them with the `number-type` and `number-width` arguments of `text`.
The tables of this handbook, @tbl:scale among them, use tabular lining
figures, while the running text uses old-style figures.
