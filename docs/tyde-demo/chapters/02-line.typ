#import "/components/lib.typ": *

= The line <ch:line>

The reader meets a page one line at a time. The eye travels along a line,
jumps back to find the start of the next, and travels again; everything that
makes this movement easy or awkward belongs to the subject of this chapter.
Three quantities decide most of it: how long the line is, how far it stands
from its neighbours, and how its words are spaced to fill it.

== Measure

The length of a line is called the *measure*. It is fixed by the width of the
text block (@ch:paper), but what matters to the reader is not the width in
millimetres; it is the number of characters the line holds, which depends as
much on the typeface and its size (@ch:type) as on the page. Bringhurst gives
the most quoted rule of thumb @bringhurst2004:

#pull-quote(by: [Robert Bringhurst, _The Elements of Typographic Style_])[
  Anything from 45 to 75 characters is widely regarded as a satisfactory
  length of line for a single-column page set in a serifed text face in a
  text size. The 66-character line (counting both letters and spaces) is
  widely regarded as ideal.
]

For text set in several columns he suggests a shorter average, of 40 to 50
characters. Lines that are too short break phrases apart and force frequent
returns; with very long lines the eye, sweeping back to the left margin,
easily lands on the wrong line. Both problems can be eased, but not removed,
by the space between lines.

#callout(kind: "note", title: [Counting a measure])[
  A quick way to estimate the measure of a page is to count the characters,
  spaces included, in a few ordinary lines of a paragraph and take the
  average. Done for this handbook, whose text block is 140 mm wide and
  whose type is set at 10.5 points, it gives around 90 characters: more
  than the range above. A wide text block calls for larger type, more
  leading, or two columns.
]

== Leading

In metal type, lines were spaced apart with thin strips of lead, and the
extra space between lines is still called *leading* (rhyming with
_heading_). In digital typesetting the word is used for the vertical distance
from one line to the next, measured in one of two ways:

/ Baseline to baseline: the distance between the baselines of successive
  lines, the usual measure in typographic tradition. Type described as
  "10 on 12" is set at 10 points with baselines 12 points apart.
/ Gap between lines: the space left between the bottom of one line and the
  top of the next. Typst's `leading` parameter on `par` works this way, and
  its default is `0.65em`.

Longer lines generally need more leading, so that the eye can find its way
back; dark, heavy or large-bodied faces need more than light ones. Leading
that is too generous breaks a paragraph into separate stripes, and too little
makes the lines crowd one another. Spacing between paragraphs, between
headings and text, and around figures is best derived from the same unit, a
point taken up again in @ch:figures.

== Justified and ragged text

A line of type can be filled in two ways. In *justified* text every full
line runs from the left edge of the measure to the right edge, and the
spaces between words are stretched or squeezed to make it fit. In
*ragged-right* text (also called flush left) the word spaces keep their
natural width and the right edge is left uneven. Both are respectable, and
the choice depends on the measure, the language and the kind of document.

- Justification gives a calm rectangular text block and suits long, wide
  columns of continuous prose, but on a short measure it produces uneven
  word spacing.
- Ragged right keeps the spacing even and is usually the better choice for
  narrow columns, but it needs care to avoid a ragged edge so deep that it
  forms shapes of its own.

#definition(term: [River])[
  A chain of word spaces in successive lines that line up roughly vertically,
  so that a channel of white appears to run down through a justified
  paragraph. Rivers are most likely when word spaces are wide, that is, in
  justified text on a short measure.
]

*Hyphenation* is the main remedy for both problems. Dividing a long word
between two lines gives the justifier more places to break, so the spacing
can stay closer to normal; in ragged text it keeps the right edge shallow.
Typst hyphenates automatically when text is justified, using patterns for the
language set with `lang`.#footnote[Hyphenation patterns of this kind go back
to Frank Liang's work for TeX: a compact table of letter patterns that
predicts where a word may be divided, without a full dictionary.] Too many
hyphens in a row are distracting, so good line breakers also try to avoid
consecutive hyphenated lines.

== Breaking paragraphs into lines

Choosing where each line ends is the central problem of setting text, and
there are two broad ways to solve it.

=== First fit

The simplest method treats one line at a time. It places words on the
current line until the next word no longer fits, then breaks before it,
possibly hyphenating that word, and starts the next line. This *first-fit*
or greedy method is fast and easy to implement, and it is what most word
processors and web browsers have traditionally done. Its weakness is that it
never looks ahead: a decision that makes one line look good may leave the
next line with no good option at all, and in justified text the result is a
paragraph in which tight and loose lines alternate.

=== Total fit: the Knuth--Plass algorithm

Donald Knuth and Michael Plass described a better method for TeX: consider
all the ways of breaking the whole paragraph at once and choose the one that
is best overall @knuthplass1981. To make "best" precise they model a
paragraph as a sequence of three kinds of item, shown in @fig:boxes-glue.

#figure(
  image("/assets/boxes-glue.svg", width: 80%),
  caption: [A line as boxes (words), glue (stretchable spaces, drawn as
    springs) and a penalty at the hyphenation point in "hy-phen-ated". The
    line must fill the measure $L_j$.],
) <fig:boxes-glue>

#definition(term: [Box, glue and penalty])[
  A _box_ is material of fixed width that cannot be broken, such as a letter
  or a whole word. _Glue_ is a space with a natural width $w$, a
  stretchability $y$ and a shrinkability $z$; a line may break at glue. A
  _penalty_ marks a possible break that is not at glue, such as a hyphenation
  point, and carries a cost $p$ for breaking there and a flag recording
  whether the break would produce a hyphen.
]

Suppose a candidate line $j$ has natural width $L$, the sum of the widths of
its boxes and glue, and that its glue can stretch by $Y$ in total and shrink
by $Z$. To fill a measure of $L_j$, every piece of glue on the line is
stretched or shrunk in proportion to its own stretchability or
shrinkability, by the same *adjustment ratio*

$ r_j = cases(
  display((L_j - L) / Y) & "if" L < L_j "(the line must stretch)",
  0 & "if" L = L_j,
  display((L_j - L) / Z) & "if" L > L_j "(the line must shrink)",
) $ <eq:ratio>

A line with $r_j < -1$ would have to shrink its spaces by more than they
allow, and such a break is not considered at all. Stretching has no hard
limit, but it is penalised: the *badness* of a line grows with the cube of
its adjustment ratio,

$ b_j approx 100 thin |r_j|^3, $ <eq:badness>

so that a line stretched to its full stretchability ($r_j = 1$) has badness
100, and one stretched twice as far has badness 800. TeX rounds the badness
to a whole number and treats anything above 10000 as 10000, "infinitely
bad"; a line is only accepted if its badness does not exceed a _tolerance_,
which plain TeX sets to 200 @knuth1984. @fig:badness plots @eq:badness.

#figure(
  image("/assets/badness.svg", width: 62%),
  caption: [Badness as a function of the adjustment ratio $r$. Shrinking is
    limited to $r >= -1$, where the badness is 100. With a tolerance of 200,
    as in plain TeX, a line may stretch to about $r = root(3, 2) approx
    1.26$.],
) <fig:badness>

Badness measures one line. To compare whole paragraphs, each line is given
*demerits*, which combine its badness with the penalty $p$ of the break at
its end. In TeX's form, with a constant _line penalty_ $l$ (10 in plain TeX),
the demerits of a line are @knuth1984

$ d = cases(
  (l + b)^2 + p^2 & "if" 0 <= p < 10000,
  (l + b)^2 - p^2 & "if" class("unary", -) 10000 < p < 0,
  (l + b)^2 & "if" p <= -10000,
) $ <eq:demerits>

and a few further demerits are added for two hyphenated lines in a row, for
a hyphen at the end of the next-to-last line, and for neighbouring lines
whose spacing differs sharply, such as a very loose line next to a tight
one. The best paragraph is the one whose lines have the smallest
total demerits. Squaring in @eq:demerits makes one bad line cost more than
several mediocre ones, and the line penalty $l$ makes every extra line cost
something, so that among otherwise equal solutions the shorter paragraph
wins.

#definition(term: [Total fit])[
  A choice of breakpoints for a whole paragraph that minimises the sum of
  the demerits (@eq:demerits) over all its lines, subject to every line being
  feasible.
]

There are exponentially many ways to break a paragraph, but the minimum can
be found efficiently. The best way to set the paragraph up to a given
breakpoint does not depend on what follows it, so the algorithm walks
through the paragraph once, keeps for each feasible breakpoint the cheapest
way of reaching it, and discards breakpoints that can no longer begin a
feasible line. Knuth and Plass describe this as finding a shortest path in a
graph whose nodes are breakpoints.#footnote[TeX first tries to break a
paragraph without hyphenating any word, using a stricter limit called the
_pretolerance_ (100 in plain TeX). Only if that fails does it insert the
possible hyphenation points and try again with the tolerance.]

#example(title: [Two ways to break the same lines])[
  Consider the first two lines of a three-line paragraph, ending in breaks
  with no penalty ($p = 0$); the last line is set loose by design and does
  not matter here. Take $l = 10$ as in plain TeX.

  A greedy break packs the first line almost full, so it needs little
  stretch, $r_1 = 0.1$, and leaves the second line short, $r_2 = 0.9$. By
  @eq:badness the badnesses are $b_1 = 100 dot 0.1^3 = 0.1$ and
  $b_2 = 100 dot 0.9^3 = 72.9$, and by @eq:demerits

  $ d_1 + d_2 = (10 + 0.1)^2 + (10 + 72.9)^2 approx 102 + 6872 = 6974. $

  Moving one short word down to the second line gives both lines the same
  ratio, $r_1 = r_2 = 0.5$, so $b_1 = b_2 = 12.5$ and

  $ d_1 + d_2 = 2 dot (10 + 12.5)^2 = 1012.5. $

  The even solution costs about one seventh as much, and the total-fit
  algorithm prefers it, although the first line on its own looked better in
  the greedy version.
]

@fig:breaking shows the difference on a real paragraph, set three times in
a narrow column without hyphenation. The middle and right versions differ
only in the line-breaking method.

#figure(
  side-by-side(
    columns: 3,
    gutter: 14pt,
    align(left, text(size: 9pt, hyphenate: false, par(justify: false, linebreaks: "simple")[
      A paragraph is set one line at a time only in the simplest programs.
      Better systems weigh every possible break together and choose the
      set of breaks whose lines are, taken as a whole, the most evenly
      spaced. The difference is easiest to see in a narrow column.
    ])),
    align(left, text(size: 9pt, hyphenate: false, par(justify: true, linebreaks: "simple")[
      A paragraph is set one line at a time only in the simplest programs.
      Better systems weigh every possible break together and choose the
      set of breaks whose lines are, taken as a whole, the most evenly
      spaced. The difference is easiest to see in a narrow column.
    ])),
    align(left, text(size: 9pt, hyphenate: false, par(justify: true, linebreaks: "optimized")[
      A paragraph is set one line at a time only in the simplest programs.
      Better systems weigh every possible break together and choose the
      set of breaks whose lines are, taken as a whole, the most evenly
      spaced. The difference is easiest to see in a narrow column.
    ])),
  ),
  caption: [The same text ragged right with first-fit breaking (left),
    justified with first-fit breaking (middle) and justified with Typst's
    optimised, total-fit breaking (right). These columns are typeset live
    by Typst, not drawn.],
  placement: auto,
) <fig:breaking>

== Line breaking in Typst

Typst @maedje2022 @haug2022 takes the same approach as TeX. Its paragraph
element has a `linebreaks` setting with three values: `"simple"` for
first-fit breaking, `"optimized"` for breaking that considers the whole
paragraph, and `auto`, the default, which chooses optimised breaking for
justified text and simple breaking otherwise. Like TeX, then, Typst
optimises the line breaks of a justified paragraph over the whole paragraph,
not line by line.

#callout(kind: "tip", title: [Better ragged text])[
  Optimised breaking is not only for justified text. Writing
  `#set par(linebreaks: "optimized")` in the theme makes Typst consider the
  whole paragraph for ragged text as well, which tends to give a more even
  right edge. The relative cost of hyphenation and of a very short last
  line can be tuned with the `costs` parameter of `text`. See the
  #link("https://typst.app/docs/reference/model/par/")[documentation of
  `par`] and the summary in @app:cheatsheet.
]

What no algorithm can do is choose the measure, the leading and the
typeface for you. A well-broken paragraph on a 110-character line is still
hard to read; the line breaker can only make the best of the line it is
given.
