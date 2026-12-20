# MIR6502 zero-page admission across calls

**Investigate SORT's `Partition` first.** Six words are blocked by the same
unresolved indexed stores. Other retained-call conflicts leave `$E7–$EF`
open for investigation on both runtimes. In TN's `Copy`, eight scalars
fail the call check, but existing constraints already exclude every pool
byte for each of them. Improving the `Bget` proof alone cannot move one.

This [follow-up to the allocation audit](../6502-zp-allocation-audit/README.md#recommended-order)
changes diagnostics only. A home is the storage assigned to a named
parameter or local. The counts below cover objects rejected because the
compiler could not establish what a call writes while the object was live.

| Program | Origin | XEX bytes, cart / standalone | Rejection events per runtime | Distinct objects per runtime |
| --- | --- | ---: | ---: | ---: |
| [TN](../../../samples/tn/modern/TN.ACT) | `$2C00` | 9,427 / 9,566 | 15 | 15 |
| [SORT](../../../samples/toolkit/modern/SORT.DM1) | `$3000` | 3,855 / 4,722 | 16 | 8 |
| [KALSCOPE](../../../samples/toolkit/modern/KALSCOPE.DEM) | `$5000` | 3,101 / 4,022 | 0 | 0 |

The measurements compare clean exports of `27467930` and `4946ed0d`
with rustc 1.99.0 on macOS arm64. All six images, full outputs and
placement reports matched byte for byte. The working tree with local
compiler and KALSCOPE changes gave the same admission results for
`Copy`, `Partition` and `GetParam`. Its KALSCOPE images measured 3,046
and 3,823 bytes, also unchanged across the diagnostic changes.

## SORT

[Partition](../../../samples/toolkit/modern/SORT.ACT#L238) calls
[Swap](../../../samples/toolkit/modern/SORT.ACT#L196) at five sites. Two
planning passes report the same six objects. The table counts the sites each
word lives across in one pass.

| Word | `low` | `high` | `i` | `j` | `pivot` | `mid` |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Blocking calls in one pass | 3 | 4 | 2 | 1 | 1 | 2 |

The first unbounded store in the callee summary comes from
[BSwap](../../../samples/toolkit/modern/SORT.ACT#L130). The compiler cannot
bound the indexed writes at the call site. Both runtimes already exclude
`$A0–$A3`, `$AE–$AF` and `$E0–$E6`. Standalone also excludes `$AA–$AB`,
a pair with [special eligibility rules](../../../src/mir6502/parameter_homes/zero_page.rs#L129).
The nine remaining SArgs bytes can hold at most four simultaneous words.
Other reservations, actual writes by `Swap`, expanded calls and final layout
checks can reduce this further.

The [demo](../../../samples/toolkit/modern/SORT.DM1#L9) passes its 500-byte
array to `SortB` twice. A useful next test would prove that an indexed
store stays inside an ordinary array for the whole call, then measure an
actual placement. Proving the base alone leaves 16-bit index wraparound
open. Cover both stores and every reachable swap variant, including word
stores through `CArray` and `IArray` unless control flow rules them out.
Require a negative case whose destination overlaps the proposed byte and
another with an unknown base. Keep the existing fallback whenever the proof
fails.

The remaining objects have separate causes. `QuickSort.middle` crosses two
calls to `AddList`, which writes indirectly through the list. `Test.i`
crosses six `PrintF` sites with unbounded runtime or error-handler writes.

## TN

[Copy](../../../samples/tn/modern/TN.ACT#L859) keeps ten bytes of scalar
locals inline. The first failing call hides further failures.

| First blocker | Objects | Further blocking calls across the group |
| --- | --- | --- |
| `Bget` | `mem`, `len`, `files` | `Bput`, `SwapWin`, `Window` |
| `SwapWin` via `SetWin` | `j`, `k`, `diskswap` | `SwapWin`, `Window`, `Bget`, `Bput` |
| `Window` | `flag`, `isopen` | `Window`, `SwapWin`, `Bget`, `Bput` |

Every row has a second constraint. For each object the other known
conflicts already cover all 24 bytes in `$A0–$A3`, `$AA–$AB`, `$AE–$AF`
and `$E0–$EF`. The two [Convert](../../../samples/tn/modern/TN.ACT#L310)
calls each have a footprint covering all of `$E0–$EF`. If revisiting
`Copy`, check which bytes that footprint really needs first. A conservative
footprint alone does not establish that the machine code overwrites each byte.

[Bget](../../../samples/tn/modern/LIB.ACT#L627) already has a reviewed
write contract. Its destination depends on [the running buffer pointer and
remaining length](../../../samples/tn/modern/TN.ACT#L895), updated after
each transfer. The compiler cannot bound that destination at this call.
The [regression test](../../../src/mir6502/analysis/known_callees/reviewed_inputs/tn_reviews.rs#L435)
distinguishes a missing summary from this case. A one-byte write at `$EC`
clobbers `$EC` and preserves `$ED`. A zero-length read preserves both.
[Bput and Xio](../../../samples/tn/modern/LIB.ACT#L640) have reviewed
input requirements only. They provide no bound on writes on return.

Of the seven other exclusions, [Strcat](../../../samples/tn/modern/TN.ACT#L87)
has two words, `s` and `t`, blocked only by an unresolved `MovePage`
destination in retained MIR. These are the smaller TN follow-up. Any proof
must handle [a zero count copying 256 bytes](../../../samples/tn/modern/LIB.ACT#L64).
`SwapScr.a` fails at `MovePage` in expanded MIR. Both `Xloop` objects
cross `Xio` and already have all 24 bytes excluded. `Format.aux` and
`NewDrive.h` encounter multiple unbounded writes through window routines.

## Separate reasons for staying inline

TN's `source-home-inline` events separately report 14 source-controlled
addresses, nine storage or lifetime restrictions and two objects that
cannot fit (`PopUp.mp` and `PopUp.limit`). The address-controlled objects
include `Copy.lentab` and `Copy.copytab`. Routine-level exclusions and
dependency reports also have their own counts. Adding these event counts
would double count decisions.

In [KALSCOPE](../6502-kalscope-home-breakdown/README.md#home-placement-across-calls),
`GetParam` requires a [contiguous six-byte capture frame](../../../src/mir6502/parameter_homes/zero_page.rs#L55).
The default CARD formatter uses floating-point workspace covering the
entire SArgs pool during `PrintC` and `PrintCE`. A more precise diagnosis of
unknown writes cannot free that frame.

## Reading the trace

- [Call admission](../../../src/mir6502/parameter_homes/calls.rs) preserves
  the reason a [write projection](../../../src/mir6502/analysis/known_callees/native_writes.rs#L807)
  failed. Summary consumers still treat failed projections as unknown.
- [Cross-call planning](../../../src/mir6502/parameter_homes/cross_call.rs)
  records the direct callee on `cross-call-dependency` and
  `cross-call-home-ineligible`. Where available, `summary_blocker` gives
  the routine, MIR site and reason behind the callee summary. This is the
  first such failure, so other paths can still matter.
- Object exclusions identify the routine ID, storage identity, display
  name and width. For retained calls, `other_blockers` lists additional
  failing sites crossed by that object. `excluded_pool_bytes` records
  independent conflicts from known calls, result slots, fixed inputs,
  setup and observed addresses. Remaining bytes still need to pass
  the picker, expanded-call checks and verification.
- With tracing off, the first failure still stops the object check.
  A retained rejection never forces expanded analysis. An expanded
  rejection reports its first failure and omits the retained-only fields.

## Reproduction

The [measurements](measurements.json) use optimized policy D with
placement consolidation and delayed callee analysis. The
[driver](../6502-analysis-reuse/driver.py) checks tracing against normal
compilation. The [comparison](audit.py) requires identical XEX files,
complete compiler outputs and placement reports. It checks every event in
order, allowing only extra diagnostic fields and refined reasons on the
two event types above. It groups by routine ID and storage identity and
requires repeated passes to agree on the diagnosis, excluding MIR site
numbers which can change during lowering.

Run from the repository root with Python 3.10 or later. Each build uses
the sample sources and [driver inputs](../6502-zp-allocation-audit/measurements.json)
from its own revision.

```sh
set -eu
out=$(mktemp -d)
collect_traces() (
  mkdir "$out/$1-tree"
  git archive "$2" | tar -xf - -C "$out/$1-tree"
  cd "$out/$1-tree"
  export CARGO_TARGET_DIR="$out/$1-target"
  python3 -B docs/benchmarks/6502-analysis-reuse/driver.py "$out/$1.rs"
  cargo build --locked --release --lib
  lib="$CARGO_TARGET_DIR/release"
  rustc --edition 2024 -O "$out/$1.rs" -L dependency="$lib/deps" \
    --extern actionc="$lib/libactionc.rlib" \
    --extern serde_json="$(find "$lib/deps" -name 'libserde_json-*.rlib' | head -1)" \
    -o "$out/$1-driver"
  for program in TN Sort Kal; do
    for runtime in cart standalone; do
      "$out/$1-driver" "$out/$1" D "$program" "$runtime"
    done
  done
)
collect_traces before 27467930
collect_traces after 4946ed0d
python3 -B docs/benchmarks/6502-zp-admission/audit.py "$out/before" "$out/after"
```
