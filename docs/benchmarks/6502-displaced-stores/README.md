# Displaced indexed stores on the Atari 6502

> **Historical evidence.** See the [follow-up results](release/README.md) and
> the [MIR6502 release assessment](../6502-release-quality/README.md).

**Update.** The source correction and the compiler optimization have
landed. See the [production results](release/README.md) for measurements
against the corrected sources. This audit retains its original controls.

**Fix TN's path copy first.** For the compiler, target stores through
an already captured pointer where the byte index can stay in Y. A rule
specific to subtracting a constant from the destination index has only
one outstanding source example, and the simplest readable TN fix moves
the displacement to the source.

The [62 release images](images.csv) at `3a6eacbd` match the
[previous production hashes](../6502-loop-ends-and-offsets/release/production.csv)
under `-Os`. The linked experiments below are local substitutions in
those artifacts or in separately compiled TN variants. They measure
potential savings before another round of compiler selection and layout.

## TN writes one byte too far

[Convert](../../../samples/tn/modern/TN.ACT#L310) makes `D:NAME.EXT`.
[Instr](../../../samples/tn/modern/TN.ACT#L94) returns the one-based
position of the dot. For a base name of length `n`, `j` is `n+3`.
[Handle](../../../samples/tn/modern/TN.ACT#L1129) and
[TNDBG](../../../samples/tn/modern/TNDBG.ACT#L1396) set `s(0)=j-3`
and copy from 3 **through** `j`. This also stores the dot at `s(n+1)`.

Each [path slot](../../../samples/tn/modern/TN.ACT#L24) has nine bytes
including the length. With eight characters the dot lands at `s(9)`.
At levels 1–3 this overwrites the next slot's length. At level 4 it
leaves the [47-byte path buffer](../../../samples/tn/modern/TN.ACT#L436).

| Active panel | Byte overwritten at level 4 | TN cart address | Observed write |
|---|---|---:|---:|
| Left | Low byte of the right panel's first saved sector | `$4ED9` | `$A5 → $2E` |
| Right | First byte of the left directory buffer | `$4F08` | `$A5 → $2E` |

The [boundary checks](path.csv) reproduced both writes on both runtimes
in TN and TNDBG. `$A5` is a test sentinel. This establishes memory
corruption in the copy itself. The test stops at the call to `Xio`,
so it does not establish a particular symptom after a directory change.

### Recommended source change

Compute the length once and use it as the loop bound. Here `j` holds
a count. `Convert` always inserts the dot, including for an empty base.

```action
j = Instr( fname, '. ) - 3
s = dirnames(active.nestLevel)
s(0) = j
FOR i = 1 TO j DO
  s(i) = fname(i+2)
OD
```

This saves one byte in each image and keeps the loop in Action!.
If the priority is the smallest binary today, substitute
`IF j THEN MovePage(s+1, fname+3, j) FI` for the loop. It saves one more
byte. [MovePage](../../../samples/tn/modern/LIB.ACT#L68) copies backwards
and a zero count copies **256** bytes. Keep the guard. The two buffers
here are distinct. Neither substitution is a general rewrite of an
overlapping copy.

| [Compiled source](variants.py) | TN cart bytes | Δ per image | Cycles for eight characters |
|---|---:|---:|---:|
| Original, includes the dot | 8,846 | 0 | 1,391 |
| `bound` • stop at `j-1` | 8,849 | +3 | 1,352 |
| `direct` • copy `1..j-3` | 8,848 | +2 | 1,352 |
| `length` • copy `1..s(0)` | 8,863 | +17 | 1,543 |
| `move` • guard `j>3`, pass `j-3` | 8,849 | +3 | 945 |
| `named` • local `nameLen`, loop | 8,849 | +3 | 1,327 |
| `namedmove` • local `nameLen`, guarded call | 8,849 | +3 | 943 |
| **`count` • reuse `j`, loop** | **8,845** | **−1** | **1,316** |
| `compact` • reuse `j`, guarded call | 8,844 | −2 | 939 |

[All four builds](tn.csv) gave the same byte deltas. Cycles cover
the setup for `Instr` through the argument setup for `Xio`, with no
extension. These are execution counts for the fragment, excluding OS
and disk I/O. The original copies nine bytes and the fixes copy eight.
[`i` and `j`](../../../samples/tn/modern/LIB.ACT#L21) are shared scratch
variables. For an eight-character base the loop changes their exit
values from `(12,11)` to `(9,8)`. The guarded call leaves `(11,8)`.
These are intentional source choices. The compiler trials below
preserve the input program's copy bounds and index reads.

## How often the pattern occurs

Of 669 optimized NIR stores with an indexed destination, 70 have
`expr+k`, `k+expr` or `expr-k` at the root of the index after looking
through casts. They occur in 18 images. Of those, 66 have stride one
and 62 also have an eight-bit index. The [store inventory](stores.csv)
counts optimized NIR operations per build. TN and TNDBG share code,
and three benchmark suites include the same BSORT and support routines.

| Source family | Occurrences | What the store needs |
|---|---:|---|
| [SaveIterations](../../../samples/benchmarks/bench/support.act#L59) | 24 | Four digits at offsets 1–4 in six builds. Reusing Y across stores is a separate opportunity. |
| [Missile](../../../samples/mr-robot/machine.act#L112) | 14 | Read, mask and write the same element. |
| [BSORT](../../../samples/benchmarks/bench/bsort.act#L15) | 6 | All six already emit `LDA $8000,X / STA $8001,X`. |
| [Number](../../../samples/mr-robot/machine.act#L289) | 4 | Scalar digits at `pos-1` and `pos-2`. |
| [InputLine](../../../samples/tn/modern/LIB.ACT#L824) and [Init](../../../samples/tn/modern/LIB.ACT#L977) | 8 | A character or the high byte of a word. |
| [Handle](../../../samples/tn/modern/TN.ACT#L1134) | 4 | One displaced byte copy through a pointer, repeated across four images. |
| [Roll](../../../fixtures/runtime/oscar64/rolrortest.act#L52) and [wide roll](../../../fixtures/runtime/oscar64/rolrortest_wide.act#L34) | 6 | Call results at strides 1, 2 and 4. |
| [Lander](../../../samples/reaction/lander.act#L161) and [PrepareSparks](../../../samples/mr-robot/machine.act#L82) | 4 | Sixteen-bit indices, even though the elements are bytes. |

Only **ten** of the 70 take the value directly from another indexed
load. BSORT and Handle account for all ten. The existing
[adjacent static copy](../../../src/mir6502/materialize/indexes.rs#L422)
requires the same base and a bound on the index. The
[byte index cleanup](../../MIR6502_BYTE_LOOP_ENDINGS_AND_INDICES_DESIGN.md#adjust-a-byte-index-in-y)
needs a transfer to Y. A full pointer advance falls outside both rules.

There are 35 direct indexed copies including the ten above.
[Boing](../../../samples/reaction/boing.act#L174) already uses the
same Y for `LDA (source),Y / STA (dest),Y`. SORT's `BArray(i)=BArray(j)`
uses word indices. [Plasma](../../../samples/demoscene/plasma.act#L154)
has independent byte indices. Sixteen stores of the form `k-i` reverse
the index and were counted separately. Of 138 dereference stores, the
16 pointer offsets are KALSCOPE's `dl+1` expressions.

## A more useful compiler rule

The [independent MIR scan](addresses.csv) follows scale-one address
preparation through a fixed scratch pair to its consumer. It found
**11 destination advances** using a byte in A, plus one source advance
inside Plasma's store. Each destination currently adjusts the full
16-bit pointer, then stores at offset zero. In the first three families,
the replacement can keep the captured base, reserve Y for the destination
index and evaluate the value in A. No extra reads or reordered application
accesses are needed.

| [Whole-image trial](trials.csv) | Builds | Bytes in changed sequence | Cycles saved per execution |
|---|---:|---:|---:|
| TN / TNDBG as shipped, destination `i-2` | 4 | 25 → 11 | 18 |
| TN / TNDBG corrected `count`, source `i+2` | same 4 | 24 → 11 | 18 |
| [QR_1D](../../../samples/benchmarks/bench/qr_1d.act#L63), plain copy | 4 | 22 → 9 | 18 |
| [REAL StrR](../../../samples/toolkit/modern/REAL.ACT#L133), `c & $7F` | 2 | 20 → 8 | 16 |
| Plasma, source advance alone | 1 | 21 → 8 | 17–18 |
| Plasma, both advances with a delayed destination read | same 1 | 42 → 16 | 35–36 |

**TN, QR_1D and REAL together saved 132 bytes across ten benchmark
images** in the trials, or 128 bytes using the corrected `count` baseline.
These totals include repeated builds. Per affected image the gain is
12–14 bytes. The two TN rows are alternatives, as are the two Plasma rows.
For TN cart the corrected loop plus the two-read trial gives **8,832 bytes**
and 1,172 cycles for the measured path. Optimizing the old loop alone
also gives 8,832 bytes and retains the out-of-bounds write.

```text
Existing TN source            Corrected count loop       QR_1D
LDY i                         LDY i                      LDY sourceIndex
LDX i                         LDX i                      LDX sourceIndex
LDA fname,X                   INX                        LDA qr,X
DEY                           INX                        STA ($AA),Y
DEY                           LDA fname,X
STA ($AA),Y                   STA ($AA),Y
```

Both reads may refer to different values. In the [CPU checks](cpu.csv)
the two-read version still works if bit 7 changes between them. The
first read selects the destination and the second selects the source.
The two steps wrap at eight bits. For `i=0`, `i-2` means offset 254.
Moving `-2` into the base gives the wrong address at wraparound.

The one-read form `pair` saves another two bytes in the original TN and
QR_1D when both reads provably agree. It saves no extra bytes on the
corrected count loop if Y has to move forward two steps and back again.
Preserve the two reads by default. In `StrR` the outlined helper already
returns the index in A. Retain the helper and use
`TAY / LDA c / AND #$7F / STA ($AC),Y`.

### Scope for a future change

1. **Start with the three cases above.** Look for an unscaled byte
   [address advance](../../../src/mir6502/materialize/indexes.rs#L585),
   an independent short value calculation and a matching indirect store
   at zero offset. Reuse the captured base, keep all reads in order,
   and require a legal absolute,X source when Y is reserved. The
   [current shared-index rule](../../../src/mir6502/materialize/pointer_retention/shared_index.rs#L28)
   handles a different pair of indirect accesses. This belongs in MIR6502.
2. **Require proof.** Check X/Y and flags, dead scratch contents,
   no interior entry, supported relocations, no calls or machine blocks
   in the replacement, and ordinary memory where changes to indexed-store
   dummy reads are unobservable. Retain the routine entry flag check used
   by [byte cleanup](../../../src/mir6502/late_cleanup/byte.rs#L235).
   Reprice the selected image including outlining, branches and page costs.
   A successful hand substitution measures potential only.
3. **Keep the other shapes separate.** Plasma needs Y for the indirect
   source too. Saving all 26 bytes requires moving the read of `di` past
   the source load. Prove stability and ordering first. Its 13-byte
   source-only saving preserves order. Eight other byte-indexed stores
   use `MaterializeIndexedAddress` with a static base, two in
   [Bobs at the measured revision](https://github.com/mkur/actionc/blob/3a6eacbd97d8b8ab122176cffb973ec62af692ef/samples/demoscene/unlimited-bobs.act#L301-L302) and six
   in [MrRobot](../../../samples/mr-robot/machine.act#L174). These would need
   absolute indexed stores and separate relocation checks. No savings
   from those eight are included.

[Reproduction, checks and limits](REPRODUCE.md)
