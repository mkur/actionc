# MIR6502 bounded row addresses and multiplier scratch

> **Historical evidence.** See the [follow-up results](compiler.md) and
> the [MIR6502 release assessment](../6502-release-quality/README.md).

23 December 2026 · Clean `1015da56` · [Subsequent compiler results](compiler.md) · [Measurements](rows.csv) · [Independent replay](crosscheck.csv) · [Reproduction](reproduce.md)

**Start with the column in Y. Then optimize the row product.** In Mr. Robot,
five loads can use the existing multiply result directly and save 131 bytes.
Replacing the multiplies as well, using a shared 40-byte table, saves 100
bytes and **14.81% of CPU cycles** with four enemies. The existing constant
multiplier alone saves 4.78%. Once the five addresses change it saves only
another 768 cycles in 64 ticks. The two opportunities overlap.

These are reassembled experiments on the unchanged practice program. The
compiler at this revision emits the control. The timings cover standalone
game logic and painting. Both runtimes have the same size deltas.

## 1. Which row addresses pay?

[ROOM.cells](../../../samples/mr-robot/room.act#L5) has 20 rows of 40
bytes. Most of the work comes from two expressions. The counts below are
visits to the multiply instructions during 64 ticks at $3000.

| Caller | Helper and factor | Zero enemies | Four enemies |
|---|---|---:|---:|
| [TakeItem](../../../samples/mr-robot/play.act#L201) | MultB × 40 | 384 | 384 |
| [Support](../../../samples/mr-robot/play.act#L176) | MultI × 40 | 128 | 128 |
| [MoveEnemy](../../../samples/mr-robot/play.act#L96), current, below and above | MultB × 40 | 0 | 16 each |
| ROOM.Change | MultB × 40 | 8 | 8 |
| MACHINE.TrackEnemies | MultI | 0 | 64 |
| ROOM.IndexMarkers, MACHINE.PrepareSparks and MACHINE.Setup | All other MultI and generated MultB sites | 0 | 0 |

The first five **load sites** account for 432 of 440 generated MultB calls
and 128 of 192 MultI calls with enemies. The remaining eight byte products
are in a store. Startup executes another 120 generated MultB calls, outside
the timed region. The private SYSLIB byte multiply inside MultI is separate.

### Linked results

The control is 12,318 bytes cart and 12,664 standalone. Sizes include
the whole XEX, any table data and the original spill allocations. Peak is
the most expensive tick. Savings use total cycles at $3000 with four enemies.

| Experiment | XEX Δ | 64 ticks | Fewer cycles | Peak |
|---|---:|---:|---:|---:|
| Control | 0 | 881,784 | — | 15,392 |
| Existing products, column in Y at five loads | −131 | 863,388 | 2.09% | 15,135 |
| Narrow Support to ordinary MultB after its guard | −6 | 862,088 | 2.23% | 15,088 |
| Shared specialized MultB alone | −2 | 839,624 | 4.78% | 14,821 |
| Shared MultB with original scratch values | +4 | 843,504 | 4.34% | 14,870 |
| Narrow Support and specialize MultB | −8 | 807,560 | 8.42% | 14,320 |
| Shift/add at TakeItem alone | −1 | 820,808 | 6.92% | 14,443 |
| Shift/add at Support alone | −6 | 841,864 | 4.53% | 14,772 |
| Shift/add at both | −7 | 780,808 | 11.45% | 13,818 |
| Shared table at both | +13 | 770,056 | 12.67% | 13,650 |
| Shared table at both and the first MoveEnemy load | −2 | 767,112 | 13.00% | 13,650 |
| Shared table at all five | −25 | 761,400 | 13.65% | 13,645 |
| Shift/add and column in Y at all five | −76 | 763,112 | 13.46% | 13,669 |
| Shared table and column in Y at the first two | −13 | 760,840 | 13.72% | 13,506 |
| **Shared table and column in Y at all five** | **−100** | **751,160** | **14.81%** | **13,501** |
| Same five plus specialized MultB elsewhere | −102 | 750,392 | 14.90% | 13,501 |

With no enemies the table and Y take 296,633 cycles, down from 417,657
(29.0%). With four, play falls from 352,263 to 221,559 cycles. Painting
changes from 529,521 to 529,601. Small layout changes affect routines
outside the edited windows, so the combined rows use separate links.

### Why the addressing mode matters

The compiler spills A and X, adds the column to the product with carry,
spills again, adds the room pointer and finally reads with Y zero. The
following sequence works for **any 16-bit offset returned in A/X** and
an available unsigned byte column. It needs no row bound. The pointer
cell is still read at the access.

```asm
        LDY column
        CLC
        ADC cells
        STA $AC
        TXA
        ADC cells+1
        STA $AD
        LDA ($AC),Y
```

This changes the intermediate pointer, Y, flags and possibly a page-crossing
read. Apply the [ordinary indexed access rules](../../MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md#native-indexed-accesses)
to the actual load. Prove the old spills and pointer contents dead, keep
observable reads and evaluation order, and check successor register and
flag uses. Volatile, explicit hardware, uncertain provenance and live
aliases still require their own proofs. No assumption about a stable
descriptor across iterations is needed.

For the bounded case, the table holds the low and high bytes of each
product from 0 to 760 in two 20-byte arrays. X selects the row. This
permits adding each byte directly to the current pointer while Y holds the
column. With Y zero the table first beats the control on size at the
third measured site. With Y indexed it beats the control at two sites,
but shift/add at those two saves 33 bytes against the table's 13. At five
sites the table beats shift/add by **24 bytes and 11,952 cycles** with Y.
Charge shared data once and compare the complete linked results. There
is no universal threshold of three uses.

The inline alternative forms `5*r` with two shifts and an add, then
shifts left three more times. For rows 0 through 19, `4*r ≤ 76`,
`5*r ≤ 95` and `10*r ≤ 190`. Only the last two shifts need to rotate
into the high byte. For neighbors the trial adjusts `5*r` by five first.

### Where a compiler can get the bounds

* **Support** takes a signed word. Its two rejection tests leave 0 through
  19 on the accepted edge. Only 128 of 192 entries get that far. Narrowing
  before the checks would break negative and large positive inputs.
* **TakeItem** checks `y < Rows` outside the inner loop. Prove that the
  same value reaches every use, including the backedge through `Covered`.
  An unknown write or call that can change the row invalidates that proof.
* **MoveEnemy** derives `r = (y RSH 1) + 2` from a byte, giving 2 through
  129. The early return leaves 2 through 19. The extra lower-neighbor
  guard gives `r+1 ≤ 19`, and the lower bound gives `r-1 ≥ 1`.

Use typed definitions, branch facts and effects. The declared row count
alone cannot authorize a table read. The column can take any byte value
for address equivalence modulo 65,536. That fact confers no permission
to access beyond a source array.

## 2. Why does the shared multiplier lose?

The [constant trial](../../../src/mir6502/byte_products.rs#L102) recognizes
a complete group. Seven factors are 40 and one is 24. Both have the form
`(1 + 2^p) << 3`, with p equal to 2 or 1. The [privacy test](../../../src/mir6502/byte_products/factors.rs#L224)
stops selection before replay. A diagnostic replay in an isolated build
confirmed the same ordered sites and factors, 12,318 → 12,316 bytes cart
and 12,664 → 12,662 standalone. Both versions fail the privacy test.
The diagnostic build retained the original winner byte for byte.

Across the [28 MIR6502 listings](../6502-codegen-refresh/images.py) eight
use the generated MultB. Only Mr. Robot cart and standalone have a
complete compatible group. Both benchmark suites and both Lander images
include dynamic operands or mixed shifts. Standalone TN has a dynamic
product, and standalone Music uses 49, which has three set bits. This is
a screen of emitted call sites in this corpus. The separate
[rectangle fixture](../6502-multiplication-specializations/README.md)
already qualifies with the current compiler.

### What the privacy test rejects

The image and named source storage pass the initial disjointness checks.
The [instrumentation](census.patch) then counts every operation outside
the bound multiplier body that fails the existing predicate. The original
and candidate have identical counts. No terminator fails.

| Static MIR operations | Cart | Standalone |
|---|---:|---:|
| Examined | 3,751 | 3,765 |
| **Rejected** | **551** | **565** |
| Calls | 145 | 145 |
| Barriers | 88 | 88 |
| Indirect loads and stores | 67 + 42 | 67 + 42 |
| Memory updates (`UpdateMem`) | 51 | 51 |
| Other runtime helpers | 10 | 10 |
| Machine blocks | 2 | 16 |
| All other rejected operations | 146 | 146 |

The predicate requires a short list of recognized operations and excludes
unknown or overlapping effects. Many rejections say only that the operation
is outside that list. Removing the indirect load and store veto alone
would still leave 442 and 456 rejections. Effects also overlap. For
example, the standalone image has 263 operations with possible indirect
reads, including calls, versus 67 actual `LoadIndirect` operations.

The only resolved direct overlaps with the five changed bytes are ten
writes to $84 and ten helper argument reads from $84. Each read has a
fresh store in its own setup. They occur in IndexMarkers (3), Resolve (1),
Support (1), PrepareSparks (2), TrackEnemies (1) and LoadError (2).
No direct address was unresolved. This inventory excludes internal
effects hidden behind calls, machine blocks and indirect addresses.

### What actually changes in scratch

For multiplicand `n` and product bytes `lo` and `hi`, both helpers return
A = lo, X = hi and Y = 0. Both preserve $85. The ABI permits flag changes.

| Helper | Bytes | $82 | $83 | $84 | $86 | $87 |
|---|---:|---|---|---|---|---|
| General MultB | 32 | 0 | n | 0 | lo | hi |
| Shared shift/add | 30 | n | hi | previous | previous | previous |
| Trial preserving the original exit bytes | 36 | 0 | n | 0 | lo | hi |

The 36-byte control shows that much of the speedup survives preserving
all five exit bytes. It grows the image by four bytes, so it fails the
current strict size rule. This is one implementation, with no claim of
minimality.

[Read tracing](check.py) marked the five bytes on each generated MultB
return and removed each mark at the next write. For Support's MultI it
also tracked the prepared $84/$85 argument and the actual writes within
the [word helper contract](../../../src/mir6502/runtime_contracts/signatures.rs#L149).
Those lanes were $82–$87, $C6/$C7 and $D3. The declared footprint also
includes $C0–$C2. The trace covers startup and both practice paths,
including reads through pointers. **No marked byte was read before
overwrite.** Nine marks were still pending at the zero-enemy stop and
one at the four-enemy stop. Interrupts, other rooms and untaken paths
remain outside that evidence.

The [pointer workspace rule](../../MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md)
settles the status of leftover $AA–$AF pointer values. A removed multiply
has different obligations. The [current contract](../../MIR6502_PSEUDO_MACHINE_CONTRACT.md#post-materialization-mir)
requires a physical proof for changed arithmetic exits. Even when
leftover scratch is unspecified, a live compiler value, named home, ABI
input or result using the same address still matters. For example, the
ten $84 writes kill a previous value and supply a new one. Deleting the
one in Support also requires proving that no later consumer needs it.

### Marginal return and compiler work

Specializing MultB after the two shift/add sites saves 5,376 more cycles.
After the five table and Y sites only ROOM.Change uses generated MultB
during the measured ticks. Its eight calls save another **768 cycles**
(0.10% of the remaining work) and peak cost stays unchanged. The savings
may differ for startup and other games.

At $3000 the extra diagnostic replay increases materializations from
5 to 6, emission invocations from 31 to 38 and inner emission probes
from 248 to 304 on each runtime. Parameter and cross-call home trials
remain at two and one. These are compiler work counts for one extra replay.
They do not estimate compile time for a future row selector.

## Recommended order

1. **Use Y for a byte column after a word result.** Retain the existing
   multiply and its effects. This addresses the largest independent size
   opportunity and needs no bounded-index analysis.
2. **Prove the arithmetic values that can change when a call goes away.**
   Identify actual definitions and uses through successors, joins and
   returns. Distinguish a fresh ABI argument store from an observation of
   old scratch. Check both the old and new physical layouts, keep
   unclassified machine, callback and alias effects conservative, and
   cover word helpers separately. Avoid a blanket exemption for $82–$87.
3. **Select bounded scaled addresses.** Start with the accepted edge in
   Support, then cover TakeItem's backedge and MoveEnemy's neighbors.
   Preserve verified typed computation in NIR. Let MIR6502 choose the
   address, shift sequence or shared constant data. Require stable
   read-only table storage and account for linked bytes, remaining helpers
   and page costs. Avoid a replay per site or subset. Keep the existing
   path when proofs or costs fail.

Defer a separate project to broaden constant-helper eligibility. Revisit
it if the same arithmetic proof makes selection cheap or a wider corpus
finds workloads with many surviving calls.

## Validation and limits

[measure.py](measure.py) assembles 29 variants including the control at
$3000 and $41C7 for cart and standalone. All four control XEX files match
the original compiler bytes. The 116 standalone cases cover two origins
and zero or four enemies. The [practice driver](../../../tools/vm-runtime-tests/tests/mr_robot.rs#L373)
checks gameplay, stack, rendering and cycle totals. The [second replay](check.py)
matches the VM's per-PC visit counts and checks all 800 room bytes,
$A000–$AFFF, player X, score and remaining count against its control
after every tick. With CRLF input listings and test driver source at
$3000 all 58 objects and both result sets match the LF run.

| Four enemies, 64 ticks | Control | Table and Y, five sites | Also specialize MultB |
|---|---:|---:|---:|
| actionc-vm, $3000 | 881,784 | 751,160 | 750,392 |
| actionc-vm, $41C7 | 881,864 | 751,180 | 750,412 |
| py65, $3000 | 883,301 | 752,545 | 751,713 |
| py65, $41C7 | 883,431 | 752,473 | 751,673 |

The pinned VM uses fixed costs for several indexed reads and taken
branches. py65 includes page penalties. Its version 1.2.0 charges three
cycles for absolute DEC, corrected to six in this replay. After removing
only page penalties for comparison, costs match at every executed PC in
all 116 cases. The CSV retains those penalties. The largest relative
gap is 1.05% for `table-five-shared` without enemies at $41C7, from
2,680 crossing branches and 512 crossing indexed reads. Both models
give approximately 14.8% savings for the five table loads with Y and
four enemies. These are CPU measurements without
Atari DMA or frame pacing. Cartridge MultI at $A000 overlaps the
[practice screen](../../../samples/mr-robot/machine.act#L10), so cart
coverage is linked size and isolated instruction checks only.

[arithmetic.py](arithmetic.py) executes the linked instructions through
address preparation, stopping before the indirect read. The five methods
cover 93 valid row and neighbor combinations × 256 byte columns × four
runtime/origin combinations, or **476,160 effective-address checks**.
The bases $50FF and $FFFE exercise page carry and 16-bit wrap. For each
runtime and origin it also checks all 65,536 signed Support inputs and
3,072 products across the three bodies, both factors, every byte and
two carry/scratch seeds. These checks cover arithmetic, return registers,
stack and guard bytes. They cannot establish general alias or bus safety.
