# Where TN's 141 extra bytes went after the FOR change

1 January 2027 · `29fdfe76` · Standalone MIR6502 `-O2` · [Per-routine counts](tn-for-growth.csv)

**TN grew from 9,193 to 9,334 bytes.** Saving the limit once per loop
entry added 13 bytes of storage. The instructions around the 15 runtime
limits account for 124 more bytes. The last four come from the loss of
[PopUp.d's zero-page placement](TN_FOR_LIMIT.md).

The [implemented MIR6502 changes](#standalone-results-after-implementation)
recovered **36 bytes** while keeping all 15 captures. The subsequent
[scratch fix](TN_FOR_LIMIT.md#standalone-results) saved four more,
leaving [101 extra bytes](#remaining-101-bytes) at `46047633`.
[Keeping Window's limits in X](#window-limits-in-x) recovered another
19 bytes. [The two Instr changes](#instr-scans-with-a-register-limit)
saved 12 more. TN now occupies **9,263 bytes** at `-O2`, **70 bytes**
above the 9,193-byte pre-capture image.

The [FOR optimization plan](../../FOR_LOOP_OPTIMIZATION_IMPLEMENTATION_PLAN.md)
also examines when the compiler can omit a wrap guard or reuse the
original storage for a saved limit.

## Byte accounting

I compiled the same [TN](../../../samples/tn/modern/TN.ACT) and
[library](../../../samples/tn/modern/LIB.ACT) at `$2C00` with `488e8e3c`
and its child `ce41a550`. The latter introduced single evaluation and
produced the same XEX as `29fdfe76`, byte for byte. Of 99 emitted
procedures, 14 grew and 85 stayed the same length. The seven loops
with constant limits contributed no growth.

| Change in the listing | Extra bytes |
|---|---:|
| 15 absolute stores of the captured limit at three bytes each | 45 |
| 15 additional two-byte conditional branches | 30 |
| Net increase in counter loads, eight zero-page and one absolute | 19 |
| Extra pointer setup in `Print`, `PrintFname` and `Instr` | 16 |
| 14 comparisons changed from zero-page to absolute addressing | 14 |
| 13 one-byte cells holding captured limits | 13 |
| Three wider operands and one cell for `PopUp.d` | 4 |
| **Total XEX growth** | **141** |

The [CSV](tn-for-growth.csv) assigns each byte to a routine. All columns
after `limits` are bytes. [Window](../../../samples/tn/modern/LIB.ACT#L731-L752)
grew most, by 25 bytes. Its three successive loops share one spill cell.
[Print](../../../samples/tn/modern/LIB.ACT#L296-L303) and
[PrintFname](../../../samples/tn/modern/TN.ACT#L102-L109) each grew by 15
bytes and [Instr](../../../samples/tn/modern/TN.ACT#L94-L100) by 13.
Together these four routines account for 68 bytes.

## Why Range needs eight more code bytes

The [NIR lowering](../../../src/nir/lowerer.rs#L2238-L2254) stores the
start value, evaluates the inclusive limit, then enters the test. The
[loop contract](../../NIR_TARGET_SHAPE.md#L113-L119) requires this even
on a zero-trip entry. A backedge may reload the counter but must bypass
the original limit expression.

In [Range](../../../samples/tn/modern/LIB.ACT#L779-L796), `len` is at
`$A1` and `i` at `$A0`. The old test took six bytes and reread `len`
on every visit.

```asm
test
    LDA $A1
    CMP $A0
    BCC exit
```

The current sequence takes 14 bytes plus a cell for the snapshot.
The first two instructions run once per entry to the inner loop.

```asm
    LDA $A1
    STA saved_limit
test
    LDA $A0
    CMP saved_limit
    BCC body
    BNE exit
body
```

The old comparison put the limit in A. Carry clear alone means the
limit is below the counter. The new comparison puts the counter in A.
Continuing on less than **or equal** needs two branches. The existing
[comparison reversal](../../../src/mir6502/materialize/compare_branch.rs#L2630-L2663)
expects two memory operands. The saved limit is still a virtual temporary
when MIR selects the [two-flag condition](../../../src/mir6502/materialize/compare_branch.rs#L3715-L3733).
It becomes an addressable spill later.

## Why all 13 cells are in ordinary RAM

The [register allocation trace](../../../src/mir6502/materialize/home_census.rs#L984-L1020)
classifies nine limits as live across calls. It classifies the other six
as live across backedges, including all three in `Window`. The saved values span
blocks, so the [block-local allocator](../../../src/mir6502/materialize/spills.rs)
excludes them. Instrumenting the [later spill allocator](../../../src/mir6502/parameter_homes/spills.rs#L100-L160)
in a compiler copy produced the following breakdown. The instrumented
control matched the current XEX.

| Routines | Why the saved limit stayed in RAM |
|---|---|
| `Path`, `TagAll` | Both use observable `=*` entry points. The allocator considers ordinary Action ABI routines. |
| `Instr` | It has no call, so the cross-call allocator skips it. |
| `SetWin`, `Copy` | Existing reservations, local use and the [call and memory checks](../../../src/mir6502/parameter_homes/spills/hazards.rs#L126-L135) rule out every byte. |
| `Print`, `PrintFname`, `Window`, `Range`, `Sort`, `Draw`, `FindNext`, `Handle` | Remaining choices collide with occupied bytes. The [sharing check](../../../src/mir6502/parameter_homes/spills/contexts.rs#L119-L178) treats these routines as potentially reentrant because they are reachable from entries whose addresses escape. |

## Two experiments that keep the saved value

**Use the existing pointer for the length read.** All three string routines
already hold `s` in consecutive zero-page bytes. The entry sequence
copies it to `$AC/$AD` with `LDA`, `STA` and `STX` before reading `s(0)`.
The [late direct-access matcher](../../../src/mir6502/materialize/pointer_retention/direct.rs#L87-L103)
expects [two loads and two stores](../../../src/mir6502/analysis/record_bases.rs#L641-L649).
Here the high byte is still in X, so the second load is missing.
In an isolated build I selected the resident pair for the immediate
offset-zero load before temporary assignment. That saved six bytes
per routine. The 18-byte saving exceeds the 16-byte increase because
`Instr` already had some pointer setup in the old loop test. Its new
loop body also reloads the low byte.

**Compare the snapshot against the counter.** After temporary assignment,
I exchanged the operands of unsigned byte tests with a direct counter load,
a saved spill and a carry-clear-or-zero branch. `LDA saved_limit`,
`CMP counter`, `BCC exit` saves two bytes in nine loops, including the
three in `Window`. The other six bodies immediately use the counter in A.
They are `Sort`, `Path`, `Draw`, `TagAll`, `FindNext` and `SetWin`.
Reversing those tests forces a reload that costs the two bytes just saved.

| Isolated compiler at `$2C00` | XEX bytes | Print, 16 characters | 12 menus | 64-file panel setup | Long copy |
|---|---:|---:|---:|---:|---:|
| Current | 9,334 | 770 | 60,492 | 634,097 | 233,972 |
| Direct length reads only | 9,316 | 761 | 60,492 | 635,091 | 233,972 |
| Reverse all 15 comparisons only | 9,316 | 751 | 60,400 | 636,795 | 235,440 |
| Direct reads and all 15 reversals | 9,298 | 742 | 60,395 | 636,924 | 235,440 |
| Direct reads and nine reversals | **9,298** | **742** | **60,395** | **635,118** | **233,964** |

Timings are VM cycles. Skipping those six reversals saved 1,806 panel
cycles and 1,476 long-copy cycles at equal size. The remaining panel
slowdown against current was 1,021 cycles. The [timing hook](../../../tools/vm-runtime-tests/tests/support/tn_machine.rs#L141-L155)
counted 1,010 additional branch page crossings, including 896 in
[FormatDirectoryRow](../../../samples/tn/modern/TN.ACT#L407-L418).
At `$2C24`, 36 bytes higher, panel setup took 634,207 cycles for current
and 634,097 for the selective build. Timing depends on placement.

## Checks and limits

I compared procedure ranges, operands and data labels with the standalone
CLI and used `actionc-emit --trace-mir6502` to follow each saved limit
from `home-plan` to the final listing. The [trace command](TN_FOR_LIMIT.md#reproduce-the-failure-and-trace)
accepts repeated `--trace-routine` options for the routines in the CSV.

I replayed the captured XEX files through the [TN harness](../../../tools/vm-runtime-tests/tests/tn_dispatch.rs#L959-L969).
A diagnostic copy also ran the [ordered string read checks](../../../tools/vm-runtime-tests/tests/tn_dispatch.rs#L570-L631)
for lengths 0, 1, 2, 3, 16, 254 and 255, timing the loops with `Putchar`
stubbed. Directory, panel, copy, menu and read checks passed. The selective
build also passed the [standalone FOR fixture](../../../tools/vm-runtime-tests/tests/for_limits.rs).

## Standalone results after implementation

The two changes reproduce the selective experiment on top of `8fcc0061`.
The Action! sources, captured limits and overflow guards are unchanged.

* `aee93257` extends the [direct pointer matcher](../../../src/mir6502/materialize/pointer_retention/direct.rs#L87-L165).
  It recognizes a high byte still in X from a store to the pointer's
  high lane. Intervening stores must be physically disjoint from that
  lane. The original scratch and ownership checks still apply. The
  offset-zero load stays in place. Each of the three routines saves six
  bytes, bringing TN to 9,316.
* `b517f59f` reverses [unsigned byte comparisons](../../../src/mir6502/materialize/compare_branch.rs#L4182-L4323)
  after redundant counter reloads disappear. At that point liveness
  exposes the six bodies that use A. The other nine tests can compare
  the spill against the counter using carry alone. Both exits must be
  independent of A and the changed carry and negative flags. Each
  reversal saves two bytes.

| Standalone XEX | Baseline `-O2` | Final `-O2` | Bytes saved `-Os` | Bytes saved `-O3` |
|---|---:|---:|---:|---:|
| TN | 9,334 | 9,298 | 36 | 35 |
| TNDBG | 12,342 | 12,308 | 34 | 34 |
| Mr. Robot practice | 15,535 | 15,531 | 4 | 4 |
| Mr. Robot full | 24,899 | 24,895 | 4 | 5 |
| Lander | 8,398 | 8,396 | — | — |

The other 27 [standalone applications](../6502-standalone-release/cases.csv)
were byte-identical at `-O2`. Kalscope also stayed identical at `-Os`
and `-O3`. TN and Mr. Robot practice still used one materialization
each. Median release CLI times over eight alternating pairs after warmup
were 568.1 → 564.8 ms and 876.4 → 879.8 ms respectively.

At `$2C00` the final TN image matched the selective cycle counts above.
At `$2C24` the 64-file panel test again took 634,097 cycles. The
[Instr watchpoints](../../../tools/vm-runtime-tests/tests/tn_dispatch.rs#L980-L1008)
checked the length read and every character through the first match
or the end, including a 255-byte string crossing a page. TN menu,
directory, panel and copy checks passed in all three modes. At this point
the keyboard test still failed its `PopUp.d` assertion. That assertion
[passes after the scratch fix](TN_FOR_LIMIT.md#standalone-results).

## Remaining 101 bytes

At `5b1c8005` the `-O2` listing at `$2C00` has 15 runtime captures in
13 routines. Each capture has one absolute store and one absolute
read in the loop test. `Window` shares a cell across its three loops.
Compared with `488e8e3c`, the routines grew by 88 code bytes in total.
Thirteen cells account for the other 13 bytes. `PopUp` is back to
245 bytes.

| Change against the pre-capture listing | Bytes |
|---|---:|
| 15 absolute stores of saved limits | 45 |
| 13 distinct data bytes | 13 |
| 14 wider operands in loop tests | 14 |
| Additional counter operands in nine loops, eight zero-page and one absolute | 19 |
| Six remaining two-branch comparisons | 12 |
| Net pointer setup after direct length reads | −2 |
| **Total** | **101** |

The 19 bytes in the original [load column](tn-for-growth.csv) have
changed roles. In nine tests the compiler loads the snapshot and
compares it directly with the counter. In the other six it loads the
counter, compares it with the snapshot and uses the counter in A in
the body. The nine direct counter operands are needed for the comparison.
Reversing the other six comparisons slowed panel setup and long copies
without saving bytes.

`Window` accounted for 19 bytes, including one shared cell. Moving that
cell to zero page could save at most seven bytes with the same instructions,
one data byte and six shorter operands. Across all 13 cells the corresponding
ceiling was 43 bytes before interference or displacing other homes.

## Window limits in X

The zero-page pool had no free byte. Callbacks can reach `Window`, so the
[caller-lifetime checks](../../../src/mir6502/parameter_homes/spills/contexts.rs)
prevented it from borrowing another routine's byte. However, each of the
[three loops](../../../samples/tn/modern/LIB.ACT#L731-L752) runs without
calls and leaves X free for the entire lifetime of its limit.

1. At `681de43d`, MIR6502 loads the bound into X once per loop entry.
   Replacing each absolute store and reload with TXA saves five bytes per
   loop. Retiring the shared cell brings the saving to **16 bytes**.
2. At `ab636df1`, both paths out of each comparison can discard A.
   Using `CPX global_i` in place of `TXA` and `CMP global_i` saves another
   **three bytes**. If either path needs A, the compiler keeps TXA.

The [register selection rules](../../MIR6502_INDEXED_REGISTER_RETENTION_DESIGN.md#captured-limit-in-x)
apply to one private spill cell per routine and check every use of that cell.
At `-O2`, `Window` shrank from 318 to 300 code bytes, matching its size
before the language change. All 15 limits still have single evaluation.
Three live in X and twelve use memory. The remaining **82 bytes** comprise
70 bytes of code and twelve data bytes.

| Standalone XEX | `46047633` | `ab636df1` | Change |
|---|---:|---:|---:|
| TN `-Os` | 8,947 | 8,928 | −19 |
| TN `-O2` | 9,294 | 9,275 | −19 |
| TN `-O3` | 9,285 | 9,266 | −19 |
| TNDBG `-Os` | 11,582 | 11,563 | −19 |
| TNDBG `-O2` | 12,304 | 12,285 | −19 |
| TNDBG `-O3` | 12,294 | 12,277 | −17 |

Across 32 programs and three optimization levels, 15 images shrank and
81 stayed byte-identical. Direct CPX also saved two bytes in `Free` in
the allocation example and one byte in `AddList` in each toolkit sort
example. All 32 optimized NIR listings at `-O2` matched the baseline.

The [VM border checks](../../../tools/vm-runtime-tests/tests/support/window.rs)
cover skipped loops, single iterations and larger windows. Both compilers
produced the same ordered screen writes and final 960 screen bytes in all
four cases. These cycle counts use standalone TN at `-O2` and origin `$2C00`.

| VM case | `46047633` | `ab636df1` | Change |
|---|---:|---:|---:|
| Window 1 × 1 | 1,972 | 1,953 | −19 |
| Window 2 × 2 | 2,343 | 2,312 | −31 |
| Window 12 × 6 | 6,031 | 5,904 | −127 |
| Window 37 × 4 | 10,612 | 10,293 | −319 |
| Menu replay, 12 cases | 60,343 | 60,403 | +60 |
| Panel setup, 64 files | 635,070 | 634,292 | −778 |
| Short copy | 35,957 | 35,952 | −5 |
| Long copy | 233,988 | 233,984 | −4 |

Code placement affects the timings outside `Window`. Moving the smaller
image forward 19 bytes to `$2C13` restored the old panel and copy counts.
The menu replay then took 60,331 cycles and the 12 × 6 window took 5,893.

## Instr scans with a register limit

[Instr](../../../samples/tn/modern/TN.ACT#L94-L100) reads the length byte
once, then reads each character up to the first match or the end of
the string. It returns zero on a miss. The VM cases below start the
string at `$71FE` to exercise indexing across a page.

1. With `8a7f2613`, the [pointer matcher](../../../src/mir6502/materialize/pointer_retention/direct.rs#L124-L242)
   can use the parameter pair directly when X still holds its high
   byte. Removing `LDA s`, `STA $AC` and `STX $AD` from the loop saves
   six bytes and nine cycles per character.
2. With `9999fef4`, [early register selection](../../../src/mir6502/materialize/limit_register.rs#L230-L340)
   keeps the length in X. The entry store becomes TAX, the test loses
   its absolute reload and the private cell disappears. That saves
   five more code bytes and one data byte.

The order matters. After pointer retention the compiler already treats
X as preserved by `Instr`. Its caller `Handle` has a path where the compiler
cannot prove X dead. Choosing X before publishing callee facts lets
callers account for the clobber. It also stops parameter forwarding
from using X for the pointer high byte in the loop. The ordinary
two-byte pointer matcher can then remove the complete copy. The first
rule remains available to scans that keep the pointer high byte in X.

```asm
    LDY #0
    LDA (param_Instr_s),Y
    TAX
test
    CPX global_i
    BCC miss
    LDY global_i
    LDA (param_Instr_s),Y
```

At `-O2` and origin `$2C00`, `Instr` went from 59 to 53 to 48 code bytes.
The [watchpoints](../../../tools/vm-runtime-tests/tests/tn_dispatch.rs#L980-L1008)
checked each address in order, the number of reads and the return value.
The overflow guard still stops the counter at 255.

| Scan in VM cycles | Before | Direct pointer | Direct pointer and X |
|---|---:|---:|---:|
| Empty | 46 | 46 | 40 |
| One character, match | 68 | 59 | 53 |
| 16 characters, match at 3 | 162 | 135 | 121 |
| 254 characters, miss | 11,984 | 9,698 | 8,676 |
| 255 characters, match at 255 | 12,006 | 9,711 | 8,689 |
| 255 characters, miss | 12,014 | 9,719 | 8,697 |

| Standalone XEX | `d05457a1` | `8a7f2613` | `9999fef4` |
|---|---:|---:|---:|
| TN `-Os` | 8,928 | 8,922 | 8,916 |
| TN `-O2` | 9,275 | 9,269 | 9,263 |
| TN `-O3` | 9,266 | 9,259 | 9,253 |
| TNDBG `-Os` | 11,563 | 11,557 | 11,551 |
| TNDBG `-O2` | 12,285 | 12,279 | 12,273 |
| TNDBG `-O3` | 12,277 | 12,270 | 12,264 |

At `-O3` the layout also shortened `Path` in TN and `Draw` in TNDBG by
one byte each. The other 90 standalone builds stayed byte-identical.
The optimized NIR listings matched for all 32 programs at `-O2`.
TN and TNDBG still used one materialization each, with no zero-page
fallbacks, inlining trials or loop layout trials. A standalone replay
of the command dispatch cases passed for both programs at all three
optimization levels, including the empty directory and repeated commands.

The menu replay still took 60,403 cycles. Panel setup saved 40 cycles
and the long copy saved 28. A 12 × 6 window took 5,915 cycles, up 11.
Changing the origin to `$2C0C` brought that window down to 5,897 and
restored the earlier panel and copy counts. The scan timings held
at both origins.

The remaining **70 bytes** at `-O2` comprise 59 bytes of code and
eleven data bytes. All 15 limits retain single evaluation. Four use
X, including the three in `Window`.
