= Results

The apparatus is shown in @fig-setup.

#figure(
  image("assets/diagram.svg", width: 60%),
  caption: [The apparatus, schematically.],
) <fig-setup>

Measurements are collected in the table below.

#figure(
  table(
    columns: 3,
    table.header[Run][Mass (g)][Period (s)],
    [1], [50], [0.71],
    [2], [100], [1.00],
    [3], [200], [1.42],
  ),
  caption: [Period against mass.],
)

A bare table, without a figure around it:

#table(
  columns: (1fr, 2fr),
  [Quantity], [Meaning],
  [$k$], [Spring constant],
  [$m$], [Mass],
)

#image("assets/diagram.svg", width: 30%)

Closing remark.
