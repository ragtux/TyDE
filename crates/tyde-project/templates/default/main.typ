#import "theme.typ": theme
#import "components/callout.typ": callout

#show: theme

= Measuring a pendulum

A simple pendulum of length $L$ swings with a period that, for small
amplitudes, depends only on $L$ and the local gravitational acceleration $g$.
Huygens derived this relation in the seventeenth century @huygens1673.

== Method

We timed twenty full swings of a steel bob on a light string, see
@fig:setup, and divided by twenty to reduce the error of starting and
stopping the stopwatch by hand.

#figure(
  image("assets/pendulum.svg", width: 30%),
  caption: [The pendulum, of length $L$, released at a small angle $theta_0$.],
) <fig:setup>

#callout(kind: "note", title: [Calibration])[
  Check the stopwatch against a reference clock before each session; a drift
  of one part in a thousand already shows in the third digit of $g$.
]

== Result

Solving the small-angle period for $g$ gives

$ g = (4 pi^2 L) / T^2 $ <eq:g>

and with $L = 1.000 "m"$ and $T = 2.006 "s"$, @eq:g yields
$g approx 9.81 thin "m/s"^2$.

#bibliography("refs.bib")
