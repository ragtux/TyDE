#import "/components/lib.typ": *

#title-page(
  title: "A Short Handbook of Page Design",
  subtitle: [Paper, margins, lines and type, set out briefly],
  author: [Written as the demonstration document for TyDE],
  date: [December 2026],
)

#heading(numbering: none, outlined: false)[Preface]

This handbook is about the page: how big it is, where the words sit on it, how a column of
type is broken into lines and how letters, figures and tables share the space. It is short on
purpose. Each chapter takes one subject, states what is settled about it, and points to the
books in which it is treated properly, chief among them Bringhurst's _Elements of Typographic
Style_ @bringhurst2004 and Tschichold's essays in _The Form of the Book_ @tschichold1991.

The handbook also practises what it describes. Its pages are A4, the sheet defined in ISO 216
@iso216; its margins follow the ninths construction discussed in @ch:paper, so the text block
has the proportions of the page itself; its paragraphs are justified by an optimum-fit line
breaker of the kind introduced in @ch:line. It is set in Libertinus Serif, with mathematics in
New Computer Modern Math and code in DejaVu Sans Mono.

It was composed with Typst @maedje2022 @haug2022 in TyDE, and it doubles as the document TyDE
is developed against. Every block in it is either plain markup or a call to one of a handful of
small components (a callout, a definition, a specimen of type, a drawing of a page), so it can
be edited both as source and as the page you are reading.

#callout(kind: "tip", title: [How to read it])[
  The chapters stand alone. Readers in a hurry can turn straight to the cheat sheet in
  @app:cheatsheet, which collects the handbook's rules of thumb on one page.
]

#outline(title: [Contents], depth: 2)
