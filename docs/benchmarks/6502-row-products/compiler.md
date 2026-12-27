# MIR6502 bounded row loads in compiler output

23 December 2026 · [Original experiment](README.md) · [Implementation plan](../../archive/implementation-plans/mir6502/MIR6502_ROW_ADDRESS_IMPLEMENTATION_PLAN.md) · [Selector](../../../src/mir6502/row_address.rs)

**The optimized compiler shares one 40-byte table across five loads.**
Mr. Robot practice saves 80 bytes on both runtimes. At $3000 it takes
28.26% fewer cycles with no enemies and 14.45% fewer with four. The
column-only alternative produces the smallest file. The table costs 51
bytes more and saves a further 109,012 cycles with four enemies.

## Linked sizes and VM cycles

The builds use unchanged practice sources with the modern profile. XEX
sizes include all remaining helpers, data, frames and branch changes.
Each run covers 64 standalone ticks. The cart implementation of MultI
overlaps the screen at $A000, so the two-runtime execution checks use
separate probes with safe storage.

| Selector at $3000 | Cart | Standalone | Play, 0 | Draw, 0 | Total, 0 | Peak, 0 | Play, 4 | Draw, 4 | Total, 4 | Peak, 4 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Disabled | 12,318 | 12,664 | 291,568 | 126,089 | 417,657 | 7,575 | 352,263 | 529,521 | 881,784 | 15,392 |
| Y only | 12,187 | 12,533 | 274,800 | 126,089 | 400,889 | 7,313 | 333,767 | 529,621 | 863,388 | 15,135 |
| Inline | 12,248 | 12,594 | 184,432 | 126,089 | 310,521 | 5,901 | 236,727 | 529,521 | 766,248 | 13,718 |
| Shared table | 12,238 | 12,584 | 173,552 | 126,089 | 299,641 | 5,731 | 224,775 | 529,601 | 754,376 | 13,548 |

At $41C7 the sizes, play, no-enemy draws and no-enemy peaks stay the
same. With four enemies the draw costs in row order are 529,601,
529,521, 529,621 and 529,521. Totals are 881,864, 863,288, 766,348
and 754,296. Peaks are 15,392, 15,130, 13,723 and 13,548.

## What changed

* `TakeItem` retains its outer row bound across the inner loop and the
  call to `Covered`. Its 384 generated MultB calls disappear. Both signed
  guards in `Support` establish 0 through 19 on the accepted edge,
  eliminating 128 MultI calls. `MoveEnemy` loses 16 calls per load with
  four enemies. Its shifted byte plus two rules out row-zero underflow.
  The extra guard before increment rules out row 20.
* All five loads reload the current descriptor. The two planes contain
  the low and high bytes of 0, 40, …, 760. Neither the typed store nor
  unrelated calls to the remaining general multiplier change. The
  separate whole-image constant-helper check stays intact.
* The [listing experiment](measure.py) combined the low load and addition
  before fetching the high byte. The compiler uses a complete MIR pair
  producer. It holds the high byte in Y using TAY and TYA, then reads the
  column into Y. That costs four cycles per visit, or 2,240 cycles for
  the 560 visits. The neighboring row reload and a different parameter
  placement in `Support` also contribute. Its row moves from $A0 to
  ordinary RAM in the bounded builds. The extra 3,216 cycles over the
  experiment include 80 draw cycles. The actual three procedure sizes
  shrink by 80, 21 and 22 bytes in `MoveEnemy`, `Support` and `TakeItem`.
  Adding 40 bytes of data and three bytes elsewhere leaves 80 bytes saved.
* The [28-image comparison](../6502-codegen-refresh/images.py) against
  `1015da56` changes only the two practice images. Each loses 20 spill
  references and seven adjacent LDA pairs. The other 26 images match
  byte for byte.

## Independent execution

The [replay](compiled.py) reassembles listings and uses actual compiler
symbols and instruction addresses. It checks 47,616 accesses per enabled
variant, origin and runtime across all admitted rows, all byte columns,
both incoming carries, page crossing and word wrap. It checks the table
contents, effective address, Y, stack, loaded byte and N/Z. For both
bounded alternatives it also checks all 65,536 signed inputs at the
`Support` entry. The [VM probe](../../../tools/vm-runtime-tests/tests/address_generation.rs)
checks ordered reads of a rebound descriptor, invalid signed rows and
guard bytes on both runtimes. It relocates the low plane to $40FC to
exercise page crossing. A separate Y-only check starts with arbitrary
A/X displacements, including $8000 and $FFFF.

The independent emulator includes page penalties. Each cell below shows
total and peak cycles. It reproduces the VM visit counts and costs after
removing those penalties. Room state, display, player, score and remaining
items agree with the control after every tick.

| Selector | $3000, 0 | $3000, 4 | $41C7, 0 | $41C7, 4 |
|---|---:|---:|---:|---:|
| Disabled | 419,058 / 7,596 | 883,301 / 15,415 | 419,114 / 7,596 | 883,431 / 15,416 |
| Y only | 401,137 / 7,316 | 863,875 / 15,140 | 401,298 / 7,322 | 863,649 / 15,135 |
| Inline | 311,978 / 5,922 | 767,786 / 13,743 | 310,641 / 5,902 | 766,771 / 13,728 |
| Shared table | 299,897 / 5,735 | 754,715 / 13,553 | 299,993 / 5,737 | 755,054 / 13,561 |

## Compile work

The $3000 standalone trace includes speculative and resumed compilations.
All four modes use five materializations, two parameter-home trials, one
cross-call home trial and one widened byte-product trial with one resume.

| Selector | Row proposals | Emission invocations | Inner emission probes | Pipeline attempts | Final word-index loads | Final multiply sites |
|---|---:|---:|---:|---:|---:|---:|
| Disabled | 0 | 31 | 248 | 60 | 8 | 14 |
| Y only | 4 | 35 | 280 | 64 | 3 | 14 |
| Inline | 4 | 35 | 280 | 64 | 3 | 9 |
| Shared table | 4 | 35 | 280 | 64 | 3 | 9 |

Each eligible selector input used one measurement of the complete
proposal. None required a fallback link. In the first three inputs the
four byte products still use the word helper, so the bounded matcher
accepts only `Support`. The widened input qualifies all five for the
same table. The `row-address-final` event counts static instructions
after selection. The dynamic counts above come from the VM visits.

## Selection and limits

The selector runs on placed MIR after constant selection. A typed access
fact alone grants no rewrite. The current descriptor, column, physical
homes, instructions, liveness and scratch observers must all agree.
Unknown or explicit device origins, a second use of a discarded spill,
or observable Y, carry or overflow keep the original load.

The bounded matcher currently requires the multiply setup at block entry,
a private row and either the complete signed comparison sequence or a
proved unsigned edge on every path. It supports the two-set-bit stride
family. The inline form computes the odd factor in a byte and splits
its shifted result into A/X. An excessive intermediate rules out that
form. The table requires a dead X, a common stride, a profitable prefix
and ordinary readable RAM in every replay. Small groups can keep inline
arithmetic. Ambiguous identities, unproved backedges, unsupported helper
bindings and incoming scratch reads retain the helper when Y alone is
safe. Calls, pointer stores and unknown writes cannot act as independent
definitions of an arithmetic argument.

The matcher expects the word in A/X. If an earlier loop optimization
has already expanded a multiply into shifts and adds on spilled lanes,
that access keeps its existing code. In particular, a build that expands
the inner product in `TakeItem` before helper selection can use the
table for the other four loads. Compare such a build against its own
disabled control.

The local cost comparison charges both indexed page penalties, counts the
shared data once and gives no credit for deleting helper bodies. The
complete proposal must then shrink the measured load file. A rejected
bounded proposal can try the independent Y-only form once. No selector
trial starts a placement search.

## Reproduction

Use Rust, MADS 2.1.8 on PATH and Python with py65 1.2.0. From the
repository root, pass a fresh output directory to [variants.py](variants.py).
It exports `6dcba38c` into that directory, enables the internal switches
only in the disposable copy and builds all four settings with the same
source. It runs the existing [practice driver](../6502-codegen-refresh/practice.py)
and independent replay. Each $3000 standalone build also records a phase
trace and compares the traced load file with the ordinary one.

```sh
python3 -B docs/benchmarks/6502-row-products/variants.py /tmp/actionc-row-results
```

The [original audit commands](reproduce.md) remain pinned to the earlier
control. The shipping compiler has no environment switch for these modes.
