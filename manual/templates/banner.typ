// Repository masthead, using the type and seven inks of the manual cover.
#let sans = sys.inputs.sans
#import "/templates/colors.typ": *
#set page(width: 960pt, height: 152pt, margin: 0pt, fill: paper)
#set text(font: sans, fill: ink)
#place(top + left, dx: 32pt, dy: 28pt, text(size: 56pt, weight: 900, tracking: -0.02em)[MODERN ACTION!])
#place(top + left, dx: 35pt, dy: 102pt, text(size: 22pt, tracking: 0.15em)[FOR ATARI 8-BIT COMPUTERS])
#place(top + right, rect(width: 275pt, height: 152pt, fill: blue))
#for (i, c) in (..spectrum, blue).enumerate() {
  let x = 611pt + i * 15pt
  place(top + left, dx: x, polygon(fill: c,
    (0pt, 0pt), (15.5pt, 0pt), (-29.5pt, 152pt), (-45pt, 152pt)))
}
#place(top + right, dx: -37pt, dy: 54pt, text(size: 57pt, weight: 900, tracking: -0.03em, fill: paper)[actionc])
