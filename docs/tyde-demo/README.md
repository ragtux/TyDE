# A Short Handbook of Page Design

A short A4 handbook about typesetting (paper sizes, margins and page canons, line breaking,
type, figures and tables), written as a TyDE project. It is the document TyDE is developed
and demonstrated against, so it exercises headings, cross-references, citations, footnotes,
equations, figures, tables from CSV, code, lists and every project component.

## Layout

```text
tyde.toml              manifest
main.typ               imports, `#show: theme`, the chapters in order, the bibliography
theme.typ              `tokens` (fonts, sizes, colours, margins) and `theme(body)`
components/*.typ       callout, definition, example, pull-quote, specimen, page-diagram,
                       side-by-side, data-table, kbd, title-page
components/lib.typ     re-exports them all: `#import "/components/lib.typ": *`
chapters/*.typ         content: markup plus component calls
assets/                CSV data and SVG drawings
refs.bib               bibliography
```

## Compiling

Only the fonts embedded in the Typst compiler are used (Libertinus Serif, New Computer Modern
Math, DejaVu Sans Mono), so the output is the same everywhere. From this folder:

```sh
typst compile --root . main.typ handbook.pdf
```

`--root .` is needed because files are referenced by project-root paths such as
`/components/lib.typ` and `/assets/paper-sizes.csv`.
