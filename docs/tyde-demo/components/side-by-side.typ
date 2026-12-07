#import "../theme.typ": tokens

/// Lays its items out in equal columns, bottom-aligned, for sub-figures inside one figure.
/// columns: int
/// gutter: length
/// items: content
#let side-by-side(columns: 2, gutter: 12pt, ..items) = grid(
  columns: (1fr,) * columns,
  column-gutter: gutter,
  row-gutter: gutter,
  align: center + bottom,
  ..items.pos(),
)
