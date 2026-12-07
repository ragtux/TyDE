#import "templates/article.typ": article

#show: article.with(title: [On Cutting Documents], author: [A. Writer])

= First section

The body of the document is ordinary top-level markup; the template is
applied with a show-everything rule on the line above.

== A subsection

- One
- Two

$ a^2 + b^2 = c^2 $

= Second section

A closing paragraph.
