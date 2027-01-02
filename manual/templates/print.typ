#let paper = rgb("#f7f3e7")
#let ink = rgb("#1d1b19")
#let blue = rgb("#073a84")
#let stone = rgb("#eae5d8")
#let spectrum = ("#8d429b", "#624cb0", "#3e5fb6", "#197fb6", "#099baf", "#24a481", "#60a94a").map(rgb)
#let sans = sys.inputs.sans
#let serif = sys.inputs.serif
#let display(body, size: 25pt) = text(font: sans, weight: 900, tracking: -0.02em, size: size, body)
#let book(body, size: 11pt) = text(font: sans, weight: 400, size: size, body)
#set document(title: [$title$ — $subtitle$], date: none)
#set text(font: serif, size: 10.7pt, fill: ink, lang: "en")
#set par(leading: 0.53em)

#set page(paper: "a4", margin: 0pt, fill: rgb("#cccfcb"))
#place(top + left, dx: 38pt, dy: 38pt, block(width: 385pt)[
  #set par(leading: 7pt)
  #display(size: 64pt, upper[$title$])
])
#place(top + right, dx: -12pt, dy: 22pt, rotate(90deg, reflow: true, {
  for (i, c) in "ACTIONC".clusters().enumerate() {
    text(fill: spectrum.at(i), font: sans, weight: 900, size: 90pt, tracking: -0.04em, c)
  }
}))
#place(top + left, dx: 50pt, dy: 245pt,
  image("/images/hello-world.svg", width: 420pt, alt: "An Action! program prints Hello, world!"))
#place(top + left, dx: 38pt, dy: 620pt, book(size: 36pt, upper[$subtitle$]))
$if(tagline)$
#place(top + left, dx: 40pt, dy: 678pt, book(size: 12.3pt, text(tracking: 0.07em, upper[$tagline$])))
$endif$
#place(bottom + left, dx: 40pt, dy: -38pt,
  grid(columns: (auto, auto, auto), column-gutter: 12pt, align: horizon,
    stack(dir: ltr, spacing: 2pt, ..spectrum.map(c =>
      skew(ax: -16deg, rect(width: 4pt, height: 16pt, fill: c)))),
    display(size: 16pt)[actionc], book(size: 9pt, upper[$edition$   /   $date$   /   $revision$])))
#pagebreak()

#let margin = 53pt
#set page(margin: (x: margin, top: 45pt, bottom: 40pt), fill: paper, footer: context {
  let number = book(size: 10pt, counter(page).display())
  let headings = query(heading.where(level: 1).before(here()))
  let section = if headings.len() > 0 { headings.last().body } else { [$edition$] }
  let title = book(size: 8pt, upper[$title$   /   #section])
  if calc.even(counter(page).get().first()) {
    [#number #h(1fr) #title]
  } else {
    [#title #h(1fr) #number]
  }
})
#set block(spacing: 8pt)
#let opener(body) = block(width: 100%, above: 0pt, below: 12pt, sticky: true)[
  #set par(leading: 3pt)
  #layout(area => {
    let title = upper(body)
    let ratio = area.width / measure(display(title)).width
    display(title, size: calc.clamp(ratio * 24.9, 19, 25) * 1pt)
  })
  #v(3pt)
  #block(width: 100%, outset: (x: margin), height: 10pt, fill: black)
]

#opener[Contents]
#block(inset: (x: 24pt, top: 24pt))[
  #show outline.entry: it => {
    let chapter = str(it.element.label).contains(regex("^[0-9]"))
    link(it.element.location(), block(
      width: 100%, stroke: (top: 0.6pt + ink), spacing: 0pt,
      inset: (y: 6pt, left: if chapter { 18pt } else { 0pt }), [
        #text(fill: blue, display(size: if chapter { 10pt } else { 12pt }, upper(it.body())))
        #h(1fr) #book(it.page())
      ]))
  }
  #outline(title: none, depth: 1)
]
#v(1fr)
#book(size: 9pt)[Typeset in #sans, #serif and DejaVu Sans Mono.  /  Compiler $revision$]

#show heading.where(level: 1): it => {
  if it.label == <reference-part-vi-practical-programming-planned> {
    v(24pt)
  } else {
    pagebreak(weak: true)
  }
  opener(it.body)
}
// Keep each worked example or lookup table with its explanation in print.
#let new-page = (
  <04-structure-declaring-constants-and-variables>, <04-structure-names-and-punctuation>,
  <04-structure-numbers-characters-and-strings>,
  <05-variables-which-name-is-visible>, <05-variables-choosing-storage>,
  <05-variables-integer-types>,
  <06-expressions-choosing-the-arithmetic-width>, <06-expressions-division-and-remainder>,
  <06-expressions-testing-two-conditions>, <06-expressions-testing-two-bits>,
  <06-expressions-how-action-chooses-an-integer-type>,
  <07-control-if-as-a-statement-or-a-value>, <07-control-selecting-with-case>,
  <07-control-guarding-a-case-arm>, <07-control-counting-with-for>,
  <07-control-testing-before-or-after-a-pass>, <07-control-asking-until-the-answer-is-valid>,
  <07-control-nesting-a-test-inside-a-loop>, <07-control-leaving-an-arm-empty>,
  <07-control-syntax-and-rules>,
  <08-routines-keeping-state-across-calls>, <08-routines-dividing-a-game-into-routines>,
  <08-routines-resetting-the-counter>,
  <09-arrays-strings-carry-their-length>, <09-arrays-building-a-string-one-character-at-a-time>,
  <09-arrays-plotting-an-enemy-flight-path>, <09-arrays-generating-a-table>,
  <09-arrays-building-an-antic-display-list>, <09-arrays-declaring-a-buffer>,
  <09-arrays-syntax-and-rules>,
  <10-pointers-choosing-a-routine-at-run-time>, <10-pointers-returning-two-answers>,
  <10-pointers-an-absent-pointer>,
  <11-records-states-with-names>, <11-records-from-a-byte-table-to-an-array-of-records>,
  <11-records-what-a-phase-stores>,
  <12-source-files-splitting-a-working-program>, <12-source-files-define-and-const>,
  <12-source-files-choosing-the-load-address>, <12-source-files-syntax-and-rules>,
  <13-numbers-getting-a-whole-number>, <13-numbers-keeping-a-fraction-of-a-pixel>,
  <13-numbers-choosing-a-scale>,
  <14-arrays-finding-a-row-in-memory>, <14-arrays-putting-the-initials-inside-a-record>,
  <14-arrays-passing-the-right-count>,
  <15-unions-saving-the-whole-union>, <15-unions-choosing-a-view>,
  <16-variants-what-the-tag-protects>, <16-variants-trying-the-most-specific-case-first>,
  <16-variants-order-and-coverage>, <16-variants-matching-a-value-inside-another-value>,
  <16-variants-returning-a-variant-from-a-function>, <16-variants-syntax-and-rules>,
  <17-generics-one-definition-for-two-searches>, <17-generics-a-record-with-a-type-parameter>,
  <17-generics-combining-two-questions>, <17-generics-reading-a-nested-type>,
  <17-generics-choosing-a-capacity>, <17-generics-syntax-and-rules>,
  <18-errors-handling-an-error-in-a-procedure>, <18-errors-checking-a-statement>,
  <18-errors-returning-early-on-a-failed-read>, <18-errors-following-the-missing-byte>,
  <18-errors-reading-a-score-with-cio>, <18-errors-syntax-and-rules>,
  <19-modules-when-two-modules-use-the-same-name>, <19-modules-finding-a-module-on-disk>,
  <19-modules-following-an-import>, <20-interfaces-once-per-session-or-once-per-game>,
  <20-interfaces-reading-a-library-interface>, <20-interfaces-one-call-two-runtimes>,
  <27-machine-code-how-arguments-reach-the-6502>,
  <27-machine-code-calling-a-routine-at-a-fixed-address>, <27-machine-code-addresses-in-data>,
  <action-36-differences-that-can-change-an-answer>,
  <reference-contextual-keywords-and-built-in-names>, <reference-operators-and-special-symbols>,
  <reference-b-operator-precedence>,
)
#show heading.where(level: 2): it => {
  if it.label in new-page { pagebreak(weak: true) }
  block(width: 100%, above: 17pt, below: 7pt,
    sticky: true, stroke: (bottom: 2pt + blue), inset: (bottom: 4pt), book(upper(it.body)))
}
#show heading.where(level: 3): it => {
  if it.label in new-page { pagebreak(weak: true) }
  block(above: 13pt, below: 4pt, sticky: true)[
    #show strong: part => text(fill: blue, display(size: 10.5pt, part.body))
    #book(size: 10.5pt, upper(it.body))
  ]
}
#show link: it => text(fill: blue, underline(offset: 2pt, stroke: 0.45pt, it))
#show raw: set text(font: "DejaVu Sans Mono", size: 9.6pt)
#show raw.where(block: false): it => box(fill: stone, inset: (x: 2pt, y: 1pt), it)
#show raw.where(block: true): it => if it.lang in ("input", "output") {
  let typed = it.lang == "input"
  block(width: 100%, above: 0pt, fill: if typed { stone } else { blue }, inset: (x: 10pt, y: 6pt),
    text(fill: if typed { ink } else { white }, grid(columns: (60pt, 1fr),
      display(size: 9pt, upper(it.lang)), it)))
} else {
  // Keep the module header, program and output together on the printed page.
  set par(leading: 0.38em) if it.lang == "action"
  block(width: 100%, above: 4pt, below: if it.lang == "action" { 0pt } else { 8pt },
    breakable: false, inset: 10pt, fill: stone, stroke: (top: 1.5pt + blue), it)
}
#show image: set image(width: 100%)
#show quote.where(block: true): it => block(
  stroke: (left: 3pt + blue), inset: (left: 9pt, y: 3pt), it.body)
#set enum(numbering: n => display(size: 15pt, str(n)), body-indent: 10pt, spacing: 6pt)
#set table(stroke: none, inset: (x: 8pt, y: 4pt),
  fill: (_, row) => if row == 0 { blue } else if calc.odd(row) { stone })
#show table.cell.where(y: 0): set text(font: sans, size: 10pt, weight: 900, fill: white)
// Fill the text column when the author hasn't specified column widths.
#show table: it => if it.columns.all(width => width == auto) {
  // Leave the middle column of a chapter index free for the description.
  let head = it.children.first()
  let index = it.columns.len() == 3 and head.func() == table.header and head.children.last().body == [See]
  let widths = if index { (auto, 1fr, auto) } else if it.columns.len() == 2 { (2fr, 3fr) } else { (1fr,) * it.columns.len() }
  let alignment = it.align.map(a => if a == auto { left } else { a })
  set text(size: 10pt) if index
  set table(inset: (x: 8pt, y: 3pt)) if index
  table(columns: widths, align: alignment, ..it.children)
} else { it }
$body$
