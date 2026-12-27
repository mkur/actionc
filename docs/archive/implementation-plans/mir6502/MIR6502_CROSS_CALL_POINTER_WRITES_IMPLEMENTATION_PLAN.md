# MIR6502 implementation plan for ordinary pointer writes across calls

The [indexed pointer-cell extension](#indexed-writes-through-mutable-pointer-cells)
below covers the native swaps used by Toolkit SORT.

Let a caller keep a live, unexposed object in ZP across a native pointer
write when the candidate bytes survive the call. TN's `Print.i` and the
two-byte cell holding `Print.s` are the acceptance case. `Putchar` receives
one character and writes it through `Screen`. Eligibility for those homes
depends on who controls their addresses and which physical bytes the call
touches. [Design](../../../MIR6502_UNEXPOSED_OBJECT_STORAGE_DESIGN.md#ordinary-pointer-writes-across-calls)

Land each slice with its tests in a separate commit. Use MIR6502's typed
operations, matched assembly and runtime contracts, and existing placement
trial. At baseline `d00dd8b5`, modern TN at origin `$3000` has 47 named ZP
homes on both runtimes. The complete cartridge XEX is 9,687 bytes and the
standalone XEX is 9,826 bytes. Both traces reject `Print.i` and `Print.s` at
`Putchar` with `unknown residence callee writes`. [Baseline qualification](MIR6502_REVIEWED_CALL_COMPOSITION_IMPLEMENTATION_PLAN.md#calcadr-return-definitions)

## 1. Describe the writes of a native pointer store

In the residence analysis, use `writes_ordinary_pointee` on the selected MIR
operation. Record the write through the pointer alongside all physical writes
made by its addressing sequence. Use the existing `MirKnownMemoryWrites`
representation where it can express those facts. Resolve scratch, spills and
bound frame slots in the routine that owns them. Keep pointer-cell reads and
source-visible store ordering in their existing analyses. A missing physical
effect, opaque operation or unmatched assembly contract yields unknown writes.
[Effect classifier](../../../../src/mir6502/analysis/effects.rs) · [Callee summaries](../../../../src/mir6502/analysis/known_callees.rs)

Test a byte store through a program pointer and a word store with a fixed
scratch write. The general memory query must still report a possible write
to an arbitrary address. The residence summary must retain the scratch
byte, including a byte restored before return. Keep automatic admission on
the existing path until both placement and verification consume the facts.

## 2. Carry destination evidence through direct calls and wrappers

Union possible writes across branches and acyclic callees. Track whether the
destination comes from ordinary program storage, an explicit numeric address
or a pointer formal. In `Putchar(ch)`, the destination comes from `Screen`;
the presence of the unrelated `ch` parameter introduces no pointer obligation.
For a forwarded pointer formal, retain its identity, access width and known
offset or index range until the actual call site. Reuse the ABI argument-value
lookup for materialized registers and ZP lanes. Keep cached routine facts
independent of the actual values at any one site. An unresolved explicit
destination that might overlap the home, or an opaque descendant, declines
the proof. [Call-site queries](../../../../src/mir6502/parameter_homes/calls.rs) ·
[Existing buffer argument lookup](../../../../src/mir6502/runtime_contracts/buffers.rs)

Call the same writer through a wrapper with `$A2` at one site and `$7100` at
another, using scratch disjoint from `$A2`. Only the first explicit byte store
overlaps a proposed home at `$A2`. Cover a word whose second byte overlaps,
16-bit address wrap, a branch where only one path writes the candidate, and
a stale descendant review.
These cases must pass before caller placement uses the new summary.

## 3. Use one preservation rule in selection and verification

For each live object, establish `ObjectAddressControl` before choosing a
slot. Use the private-byte query for an object whose address the compiler
controls. Check argument setup, callee homes, scratch, results and explicit
numeric ranges against every byte of the proposed home. For exposed or
fixed-address objects, use the ordinary physical-overlap checks. Apply the
same test to supplied bindings in expanded lifetime verification.
[Discovery](../../../../src/mir6502/parameter_homes/cross_call.rs) · [Lifetime verifier](../../../../src/mir6502/parameter_homes/lifetimes.rs)

Extend `has_pointee_writes` so a native store in a descendant activates the
same physical-observation checks as a store in the caller. Recheck explicit
observations against both the baseline and candidate layouts. Exercise the
normal planner and a manually supplied binding. A disjoint live home must
pass both paths. A single overlapping lane must fail at the call. Passing
`@i` to the writer must disqualify `i` from the private-home rule while a
separate unexposed local remains eligible. Retain the whole-image cost check
and rollback. [Physical observations and layout replay](../../../../src/mir6502/parameter_homes/physical.rs)

## 4. Qualify TN on cartridge and standalone

Trace modern TN at `$3000` with the existing `CalcAdr` and `Internal` reviews.
Show that both `Print.i` and `Print.s` reach candidate selection across the
screen store. Force a live home overlapping `$A0` as a rejection control for
`Internal`'s result write. Record the selected addresses or the specific
remaining rejection for each object, the total named homes and both XEX size
deltas. The allocator's measured cost decides the final placements.

Run the real `Print` loop on both runtimes. Check multiple characters, the
adjacent screen sentinels and the final cursor position. In a small wrapper
fixture, check the value stored through the pointer and the caller's surviving
word after return. Recheck existing TN assertions that depend on a particular
home, including `PrintNonzeroDigit.b`, against the VM behavior and the new
placement evidence. [TN VM checks](../../../../tools/vm-runtime-tests/tests/tn_dispatch.rs) ·
[Cross-call VM checks](../../../../tools/vm-runtime-tests/tests/cross_call_homes.rs)

Compare failures with the baseline under the same build settings. In
particular, the parameter-home unit target already reports a carry assertion
in `an_extra_expanded_entry_requirement_restores_the_complete_selected_artifact`.

```sh
cargo test --lib mir6502::analysis::known_callees::
cargo test --lib mir6502::parameter_homes::
cargo test --test mir6502_cross_call_homes --test mir6502_parameter_pointers
cargo test --manifest-path tools/vm-runtime-tests/Cargo.toml --test cross_call_homes --test tn_dispatch
```

## TN qualification

Both modern MIR6502 builds at origin `$3000` select `$E3/$E4` for the pointer
cell `Print.s` and `$E5` for the loop index `Print.i`. The expanded lifetime
verifier rejects a supplied `Print.i` binding at `$A0` at the call to `Putchar`,
where `Internal` writes its result.

| Runtime | Previous XEX | Selected XEX | Change | Named ZP homes |
| --- | ---: | ---: | ---: | ---: |
| Cartridge | 9,687 bytes | 9,638 bytes | −49 bytes | 47 → 53 |
| Standalone | 9,826 bytes | 9,777 bytes | −49 bytes | 47 → 53 |

The other new homes are `PrintFname.s`, `PrintFname.i`, `PrintNonzeroDigit.b`
and `DrawMenu.menu`. The digit routine keeps `b` at `$E3` and its divisor at
`$E2`. The VM overwrites the dead divisor at `Putchar` and checks the emitted
digit and remainder. On both runtimes the real `Print` loop writes the four
expected bytes, preserves the two screen sentinels and advances from column
2 to column 6 on row 1. A separate native wrapper test checks its destination
and the live caller word, including a carry and a 16-bit wrap.
[VM tests](../../../../tools/vm-runtime-tests/tests/cross_call_homes.rs)

The numeric-destination tests cover separate calls to the same wrapper, an
overlap on either word lane, wrapping at `$FFFF`, and whole-image rollback
when the destination aliases the original inline cell. Taking one local’s
address leaves an independent private object eligible. [Placement and rollback tests](../../../../tests/mir6502_cross_call_homes.rs)

For a pointer captured from `$A3/$A4`, the analysis follows the existing
`SArgs` contract back to the staged bytes. The regression changes the
diagnostic operands while preserving those staged bytes, then invalidates the
capture contract and checks that the caller loses its write guarantee.
[Call-site tests](../../../../src/mir6502/analysis/known_callees/native_writes/tests.rs)

The callee-summary suite passed 91 tests. The parameter-home suite passed 85,
with the same pre-existing carry assertion documented above. Both VM targets
passed all 22 tests. The cross-call integration target also passed its
separately invoked MADS reconstruction and relocation check with LF and CRLF.

## Indexed writes through mutable pointer cells

Build on the [indexed pointer-cell design](../../../MIR6502_UNEXPOSED_OBJECT_STORAGE_DESIGN.md#indexed-writes-through-mutable-pointer-cells).
Commit each slice with its focused checks. Use native effects from the selected
MIR6502 body and keep the general invocation memory query conservative.

1. Recognize a selected byte or word store from the preparation of its
   indirect address. Retain the coherent pointer-cell load, index, scale,
   offset, width and physical carrier. Start with locally provable pointer
   values and exact indices. Check separately for an intervening write to
   either address byte, and use the actual 16-bit arithmetic. A first store
   that can change a pointer or index needed by a later store must invalidate
   that later proof. [Native write analysis](../../../../src/mir6502/analysis/known_callees/native_writes.rs)
2. Resolve the same write at direct calls and through acyclic wrappers. Bind
   the pointer and index to evidence at the selected call, join the possible
   writes, and reserve the actual ABI, frame and scratch bytes. Cover a
   bounded ordinary object, distinct call-site index values, a ZP overlap
   and a second store after a possible alias. Keep unresolved branches and
   clobbers conservative. [Call-site residence](../../../../src/mir6502/parameter_homes/calls.rs)
3. Replay physical observations for the original and final layouts. Use
   executed controls for a surviving caller value, a one-byte overlap of a
   word, address wrap, and a first write that changes a subsequent address.
   Check both providers and verify that explicit numeric accesses to an
   original inline home still protect it. [Layout verification](../../../../src/mir6502/parameter_homes/physical.rs)
4. Qualify Toolkit SORT in both demos at `$3000` on cartridge and standalone.
   Check each branch of `Swap`, identify the current pointer and index
   evidence at `Partition`, and record the final home decisions. Verify
   sorted output and stack balance in the sort routines and report the XEX
   sizes and sort-only cycles. Record any missing bound at its proof site.
   [SORT implementation](../../../../samples/toolkit/modern/SORT.ACT#L130) ·
   [SORT runtime oracle](../../../../fixtures/runtime/sort_runtime.act)

## Toolkit SORT qualification

The native proof follows the prepared addresses in `BSwap`, `CSwap` and
`ISwap`. `BSwap` uses a stride of one byte. The other branches double the
index and write both byte lanes. The proof checks the descriptor
reload after the first store. Focused VM cases exercise a disjoint array, an
overlapping high byte, wraparound at `$FFFF`, and a first store that retargets
the second. A separate case keeps an inline home when an indexed read observes
its address and the write lands elsewhere. Two calls to one writer in distinct
blocks use their own indices, including a case where only one branch overlaps
the candidate home. [Home admission checks](../../../../tools/vm-runtime-tests/tests/home_admission.rs)

In both demos, `Swap` can dispatch through `BArray`, `IArray` or `CArray`.
The five `Partition` call sites match their selected `Swap` calls. Their write
footprints still lack a reaching descriptor value and a bound on the outgoing
indices. The invocation proof starts at `Partition` and cannot carry the array
assignment or `SortKind` from `SortB` or `SortS` through `QuickSort` and preceding
`Compare` calls. `GetFirst` obtains the partition limits from a mutable work
list, and the inner loops update `i` and `j` according to comparisons of the
array contents. The sort length alone supplies no bound at those stores.
[Dispatch and partition](../../../../samples/toolkit/modern/SORT.ACT#L196)

All six `Partition` homes stay inline on both runtimes. Their word start
addresses are listed in declaration order.

| Demo | `low` | `high` | `i` | `j` | `pivot` | `mid` |
| --- | --- | --- | --- | --- | --- | --- |
| `SORT.DM1` | `$308B` | `$308D` | `$308F` | `$3091` | `$3093` | `$3095` |
| `SORT.DM2` | `$3010` | `$3012` | `$3014` | `$3016` | `$3018` | `$301A` |

All four XEX files at `$3000` are byte-identical to the pre-change builds. The
VM calls `SortB` on 500 deterministic bytes in both directions for DM1 and
`SortS` on 40 directory-style strings for DM2. It validates sorted output and
stack balance on each call. Cycles cover the sort calls alone.

| Demo | Runtime | XEX bytes | Ascending cycles | Descending cycles |
| --- | --- | ---: | ---: | ---: |
| `SORT.DM1` | Cartridge | 3,860 | 1,730,262 | 1,469,713 |
| `SORT.DM1` | Standalone | 4,727 | 1,760,076 | 1,491,355 |
| `SORT.DM2` | Cartridge | 2,210 | 174,077 | |
| `SORT.DM2` | Standalone | 2,701 | 175,703 | |

The callee-summary, call-ABI, cross-call home, and parameter-pointer tests
passed. The home-admission and cross-call VM targets passed, as did the SORT
runtime fixture and the MADS reconstruction check with LF and CRLF inputs.
