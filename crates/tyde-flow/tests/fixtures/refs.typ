#set heading(numbering: "1.1")

#outline()

= Introduction <intro>

Typesetting systems differ in how much they show you @knuth1984. The logical
school argues otherwise @lamport1986.

== Scope

This section is numbered by a counter. See @intro for the start and
@sec-method for what follows.

= Method <sec-method>

We count things: this is section #context counter(heading).display().

#let note-counter = counter("note")
#note-counter.step()
Note #context note-counter.display(): counters work.

= Conclusion

Nothing further.

#bibliography("refs.bib")
