#import "../theme.typ": tokens

/// A table read from a CSV file, with rules in the theme's style. `path` is a project-root path
/// such as "/assets/paper-sizes.csv"; the first row is the header unless `header` is false.
/// Numbers keep tabular lining figures so columns line up. Usable inside `figure(...)`.
/// path: string
/// columns: int
/// header: bool
#let data-table(path: "", columns: auto, header: true, align: left) = {
  let rows = csv(path)
  let n = if columns == auto { rows.first().len() } else { columns }
  let head = if header { rows.first() } else { none }
  let data = if header { rows.slice(1) } else { rows }
  table(
    columns: n,
    align: align,
    ..if head != none {
      (table.header(..head.map(c => text(weight: "semibold", c))),)
    },
    ..data.flatten(),
  )
}
