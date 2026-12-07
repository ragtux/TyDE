#import "templates/article.typ": journal

#show: journal.with(title: [A Journal Layout])

= First section

#lorem(60)

== A subsection

#lorem(80)

$ a^2 + b^2 = c^2 $

= Second section

#lorem(120)

#pagebreak()

= After a manual break

#lorem(50)
