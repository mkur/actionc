# MIR6502 loop layout compared with Oscar64 and Mad Pascal

> **Historical evidence.** See the [follow-up results](qualification.md) and
> the [MIR6502 release assessment](../6502-release-quality/README.md).

24 December 2026 · [Measurements](results.csv) · [Wider survey](screen.csv) · [Reproduction](#reproduction)
· [Implemented selector and release measurements](qualification.md)
· [Follow-up audit of page alignment and procedure order](../6502-loop-alignment/README.md)

**Try moving the unconditional jump from the end of the loop to its
entry.** All three inner loops get faster at unchanged size, including a
loop whose body is skipped on 62% of entries. This can be a MIR6502 block
ordering decision. Keep the existing rules for deleting the first test.

For the sieves alone, reusing values already in A and Y offers a larger
immediate saving. Those exact instruction sequences are rare elsewhere
in the sample set. Give layout priority for general coverage and measure
the register changes independently.

## Native results

Cycles inside each procedure, including its return and the call instruction
for each fill. The fill helper itself is excluded. Counts include taken
branch page penalties at the linked addresses. Parentheses give procedure
bytes. Lower is better.

| Kernel | MIR6502 standalone | MIR6502 cartridge | Oscar64 | Mad Pascal |
|---|---:|---:|---:|---:|
| [BSORT](../../../samples/benchmarks/bench/bsort.act) | 2,047,911 (72) | 2,048,165 (72) | 1,718,212 (50) | 1,917,872 (68) |
| [SIEVE1028](../../../samples/benchmarks/bench/sieve1028.act) | 7,906,643 (159) | 7,907,303 (159) | 5,724,081 (111) | 6,672,770 (159) |
| [SIEVE1899](../../../samples/benchmarks/bench/sieve1899.act) | 13,992,736 (177) | 13,929,806 (177) | 10,339,621 (123) | 10,893,669 (152) |

Oscar64 generates the smallest, fastest routines here. Standalone MIR6502
uses 19%, 38% and 35% more cycles respectively. Placement accounts for
some of the difference. For instance, both peer SIEVE1028 loops cross a
page on the taken marking branch, adding 146,490 cycles each.

* **BSORT.** Oscar64 keeps the index in X, uses `INX / CPX #$FE / BCC`
  at the bottom, saves the right element in Y during the swap and counts
  passes with `DEC / BNE`. Mad Pascal keeps the top test in Y and returns
  to it with `INY / BNE`. It uses the same zero-page swap temporary as
  Action!. Both peers use A directly after comparing the elements.
* **SIEVE1028.** Oscar64 enters the body directly. The first marking
  index is twice a prime at most 91. It keeps the pointer low byte zero,
  forms the high byte with `EOR #$80` for this bounded range, and uses
  `TYA` for the index update. Its final scan walks pages with Y and
  counts in X. Mad Pascal jumps to the first test and branches back to
  the body. It also retains a zero pointer low byte and reuses Y.
* **SIEVE1899.** Both peers jump to the first test. Oscar64 carries the
  high byte in A into `CMP #$20` and uses the clear carry on the taken
  `BCC` path for the next low-byte addition. Mad Pascal keeps the high
  byte in A across its store and comparison. MIR6502 reloads the bound
  and compares it to memory. Switching to the peers' comparison order
  would change carry and requires a separate proof.

## What the selectors see

1. **The BSORT counter is already optimized.** The [carrier selector](../../../src/mir6502/materialize/cfg.rs#L1044)
   replaces the initialization, header and update with X operations
   before [latch selection](../../../src/mir6502/materialize.rs#L1912).
   The [memory header recognizer](../../../src/mir6502/analysis/counted_loops.rs#L567)
   expects a direct load into A and a compare. The resulting `CPX`
   no longer matches. The reported exact rotation of 255 trips is the
   initialization loop. The sort makes 254 passes of 254 comparisons.
2. **The sieves have variable steps.** The [counted latch selector](../../../src/mir6502/materialize/cfg.rs#L1946)
   handles unsigned byte counters with unit steps in eligible memory.
   The [dynamic word path](../../../src/mir6502/analysis/counted_loops.rs#L74)
   looks for zero initialization, a unit increment and a runtime upper
   bound. Both marking loops have computed starts, 16-bit indices,
   variable increments and a constant bound. The selected tests already
   reduce `index <= 8191` to a high-byte comparison.
3. **The common obstacle is layout.** [Reverse postorder](../../../src/mir6502/materialize/cfg.rs#L61)
   requires a strict reduction in estimated control bytes.
   [Forward refinement](../../../src/mir6502/materialize/cfg.rs#L3129)
   moves a forward alternate successor, excludes branching targets and
   also requires fewer bytes. Trading one three-byte jump per iteration
   for one per entry can tie on size. Merely accepting every size tie
   would give no preference to the frequently executed edge.

The selected standalone MIR illustrates a shared solution. Each row keeps
the same control-flow edges. The update falls through to the test and the
conditional branch returns to the body. The jump at entry still reaches
the test, preserving its register and flag effects.

| Routine | Current block order near the loop | Trial order | Test |
|---|---|---|---|
| BSORT | 5 6 7 8 9 10 | 5 7 8 9 6 10 | b6 compares X, b9 increments it, b8 swaps conditionally |
| SIEVE1028 | 5 6 9 7 | 5 7 6 9 | b6 compares the index high byte, b7 marks and advances |
| SIEVE1899 | 5 6 8 9 7 | 5 7 6 8 9 | b6 compares the multiple high byte, b7 marks and advances |

## Controlled listing experiments

Each edit starts from the original full suite listing. Unchanged listings
reassemble byte for byte. The numbers below are savings in procedure
cycles at origin `$2000`. The last column models moving both versions
by the same offset from 0 to 255 bytes with instruction forms fixed.

| Entry through the original test, no size change | Entries | Body trips | Standalone | Cartridge | Range saved over placements |
|---|---:|---:|---:|---:|---:|
| BSORT | 254 | 64,516 | 128,524 (6.28%) | 64,262 (3.14%) | 32,131–128,524 |
| SIEVE1028 | 240 | 146,490 | 438,750 (5.55%) | 438,750 (5.55%) | 152,790–577,560 |
| SIEVE1899 | 18,990 | 150,020 | 243,070 (1.74%) | 393,090 (2.82%) | 180,140–412,010 |

For the sieve marking loops the raw saving is three cycles times
`trips − entries`. An empty loop costs three more cycles. SIEVE1899
starts at `3*i + 3`, already outside the array for `i >= 2730`.
11,790 entries are empty. In BSORT the branch sense changes, so a taken
branch on most trips consumes part of the saving.

Two checks limit how broadly to apply this result.

* Entering BSORT directly after `LDX #0` saves three bytes and a further
  2,032 cycles standalone. On cartridge the shorter version costs 29,845
  **more** cycles than the version with the first test because it moves
  another hot branch across a page.
* Moving the SIEVE1028 final scan test saves just 24,567 cycles. Moving
  SIEVE1899's outer scan test puts an unrelated entry branch three bytes
  out of reach. Allowing a long branch adds three bytes. The result saves
  245,729 cycles on cartridge and **loses 4,881** standalone. Reject growth
  for a first implementation and check all affected branches.

## What else is worth doing?

| Independent trial | Standalone cycles saved | Bytes |
|---|---:|---:|
| BSORT, use the right element already in A | 129,540 (6.33%) | −3 |
| BSORT, reuse A and enter directly with the test at the bottom | 260,096 (12.70%) | −6 |
| SIEVE1028, remove the second zero load and reuse Y | 439,470 (5.56%) | −3 |
| SIEVE1899, same two local changes | 450,060 (3.22%) | −3 |
| SIEVE1028, initialize pointer low once per marking loop and reuse Y | 877,740 (11.10%) | −1 |
| SIEVE1899, same pointer change and Y reuse | 805,170 (5.75%) | −1 |
| SIEVE1028, pointer change, Y reuse and entry through the test | 1,316,490 (16.65%) | −1 |
| SIEVE1899, same combination | 1,198,260 (8.56%) | −1 |

In BSORT the [indexed comparison](../../../src/mir6502/emit.rs#L5993)
loads the right element into A, then compares it to the left. The swap
path reloads the same element 32,385 times. Reuse needs an unchanged
index, ordinary repeatable memory, and compatible live flags. Oscar64's
Y temporary also removes stores to the source-level swap variable.
The trial keeps those stores.

In both sieves the [paged address expansion](../../../src/mir6502/emit.rs#L4972)
ends with `LDA #0 / STA $AC`. The next MIR operation loads zero again
for `STA ($AC),Y`. The first pair leaves A zero with matching N/Z.
The store leaves Y holding the low index, so `TYA` can replace a
three-cycle zero-page reload here. That second change needs a proof
that the indirect write cannot change the index. The test arrays occupy
`$8000..$9FFF` and the indices are in zero page. Moving the pointer
initialization out also requires exclusive scratch ownership across
every path, including an empty loop. Treat these as separate proofs.

Together the probes bring standalone BSORT to 1,787,815 cycles and
SIEVE1028 to 6,590,153, both ahead of Mad Pascal at these placements.
SIEVE1899 still takes 12,794,476 cycles, 24% more than Oscar64. Its
outer scan, address setup and spilled word arithmetic deserve separate
measurement before attempting more loop transformations.

## Scope and recommendation

The [static survey](screen.csv) covers the [30-image matrix](../6502-constant-scaling/images.csv).
Counting standalone once per program and using cartridge for Plasma
gives 16 programs. Of 196 backward local jumps, 50 in 12 programs
reach a nearby compare and conditional branch. These include 15 in TN,
13 in the suite, five in Bobs and four in Plasma. Only the suite has
the exact repeated zero and indexed reload sequences tested above.

The screen permits one load before the comparison and limits the
distance from the end of the jump to its target to 127 bytes. It can
include a second test, nested loop or unrelated predecessor. A match
alone establishes neither eligibility nor execution frequency. All
five Bobs matches are setup routines. The two Mr. Robot matches in
`PLAY.TakeItem` ran 192 and 384 times in the [four-enemy practice run](../6502-constant-scaling/README.md).
Even removing both jumps for free would save only 1,728 of 664,656
cycles (0.26%).

1. **Start with a bounded alternative order in MIR6502.** Look for a
   single-entry loop with a short conditional header, one update edge
   and an adjacent exit. Keep all edges and the first test. Permit an
   internal conditional swap that rejoins before the update. Preserve
   entry points, machine blocks, branch flags and existing latch wins.
   Use actual branch reach and page placement when available. Skip
   uncertain tiny or mostly empty loops. Avoid a new full-program
   emission for each candidate.
2. **Handle register reuse independently.** Expose known A and Y
   results of existing MIR6502 operations to consumers, with explicit
   checks for memory effects and flags. Test volatile and aliasing
   cases as well as ordinary arrays.
3. **Defer broader pointer hoisting.** The two sieves justify measuring
   it. Check other workloads before adding lifetime analysis. A change
   to zero-page placement alone would leave these jumps and loads intact.

## Reproduction

The historical assembly probes require the control compiler with loop
layout disabled. For current output use the [paired comparison](qualification.md#reproduction).
The inputs are the [Action! suite](../../../samples/benchmarks/suite-compat.act),
[native C](loops.c) and [Pascal](loops.pas). The Action! images match
the recorded final hashes at `17539e64`. Tools used were Oscar64
1.32.273 (`4da3147c`), Mad Pascal 1.7.9 (2026-09-01, library tree
`ca4ca990`), MADS 2.1.8, actionc-vm `7ec0cc4` and py65 1.2.0.
Run from the repository root with `mp`, `mads` and Python 3.10+ on
PATH. Set `MP_ROOT` to an absolute path. The default is
`$HOME/atari/Mad-Pascal`. Python assertions must be enabled.

```sh
cargo build --locked --release --bin actionc
a=docs/benchmarks/6502-loop-layout
d=build/loop-layout-audit
OSCAR64=build/tn-c-oscar64/oscar64/bin/oscar64 sh "$a/run.sh" "$d"
cmp "$a/results.csv" "$d/results.csv"
python3 "$a/check_cycles.py" "$d"   # optional, requires py65
```

[run.sh](run.sh) builds native Atari images at `$2000`. Set `OSCAR64`
to the local executable or omit it to use `oscar64` on PATH. Oscar64
`-Os` and `-O3` produced identical XEXs. C counts unused passes down
to one, uses 16-bit unsigned arithmetic and writes each final count to
`$0608`. A separate C run using the inclusive descending counters
with a byte sentinel changed raw local cycles by +1,270, +48 and +50
respectively. Pascal uses the Action! absolute variable addresses.
Whole-program sizes and runtime startup costs are outside this comparison.

[audit.py](audit.py) locates native procedure ranges from the listing,
map and MADS labels. It uses the [listing reassembler](../6502-codegen-refresh/trials.py)
to build fixed-input experiments. [measure.rs](measure.rs) calls each
procedure in a fresh VM with the peer startup values it needs. It checks
the stack, adjacent RAM, all 64,516 comparison positions, all swaps and
the sorted bytes. For each sieve it checks all ten fills, each ordered
marking write (146,490 or 150,020), all 8,192 flags after each pass and
the final count. Empty-entry counts come from the reference algorithm.

In [results.csv](results.csv), `vm_total` includes the fill implementation,
`vm_local` excludes helper execution, and `local_model` adds one cycle
per taken branch crossing a page to `vm_local`. The pinned VM charges
three cycles for every taken branch. [check_cycles.py](check_cycles.py)
independently executes the code with py65, substituting the fill and
charging its call instruction. All 40 local totals matched. This is a
CPU comparison without Atari DMA or interrupt timing. The 256 placement
offsets are calculated from the executed branches with fixed data addresses.
The `layout`, `entered`, `reuse`, `scan`, `local`, `prep` and `both` rows
correspond to the experiments above.

For the additional survey, run [screen.py](screen.py) with the directory
of final `<case>.asm` and `<case>.xex` files from the constant-scaling
matrix. It verifies all image hashes. The results and static survey matched
with LF and CRLF copies of input listings, maps and label files.
