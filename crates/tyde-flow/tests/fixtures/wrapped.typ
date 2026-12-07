#import "templates/article.typ": article

#article(title: [Body as an argument], author: [A. Writer])[
  = First section

  Here the whole document is a single content argument, so at the top level of
  the syntax tree there is only one node: the call.

  == A subsection

  - One
  - Two

  = Second section

  A closing paragraph.
]
