#import "/theme.typ": theme
#import "/components/lib.typ": *

#show: theme

#include "chapters/00-front.typ"
#include "chapters/01-paper.typ"
#include "chapters/02-line.typ"
#include "chapters/03-type.typ"
#include "chapters/04-figures.typ"
#include "chapters/90-cheatsheet.typ"

#bibliography("refs.bib", title: [References])
