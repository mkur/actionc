# Where known callbacks become indirect

At `b4f9387e` the [standalone comparisons](OPTION_RESULT_LIBRARY_RESULTS.md#reproduce)
exercise 16 programs per goal. The table counts static sites in the
`-O2` user listings. Faults count references to the invalid-tag handler,
including checks on paths a given input skips. SArgs counts entry calls.
The callback columns describe the receiver, including when a wrapper
sits between the driver and the receiver.

| Form | Callback targets in receiver order | Indirect jumps | SArgs | Faults |
| --- | --- | ---: | ---: | ---: |
| Filter direct | Keep, Points by name | 0 | 0 | 3 |
| Filter pointer | Keep, Points | 2 | 1 | 3 |
| Filter wrapped | Keep in Filter, Points in Map | 2 | 2 | 9 |
| Filter library | Keep in Filter, Points in Map | 2 | 2 | 7 |
| Steps nested | Second by name | 0 | 0 | 2 |
| Steps sequential | Second by name | 0 | 0 | 2 |
| Steps pointer | Second after First | 1 | 1 | 2 |
| Steps wrapped | Second in AndThen | 1 | 1 | 4 |
| Steps library | Second in AndThen | 1 | 1 | 3 |
| Translate direct | Convert by name | 0 | 0 | 3 |
| Translate pointer | Convert | 1 | 1 | 3 |
| Translate wrapped | Convert in MapError | 1 | 1 | 5 |
| Translate library | Convert in MapError | 1 | 1 | 3 |
| Reuse one | Increment three times | 1 | 1 | 10 |
| Reuse two | Increment and Other share one byte result instance | 1 | 1 | 10 |
| Reuse two widths | Shared byte instance, Wider in the word instance | 2 | 2 | 11 |

## Follow the value

For each expression selected by the [comparison harness](../../tools/vm-runtime-tests/tests/support/option_result_cost.rs),
compare `--emit-nir`, `--emit-optimized-nir`, `--emit-mir6502`,
`--emit-materialized-mir6502` and `--emit-source-listing` with
`actionc-emit --runtime standalone`. The caller captures a two-byte routine
address in raw NIR. Local propagation exposes the address in the argument
list but leaves the capture store. In the receiver a parameter load,
private target store and reload still feed the indirect call.

* The usual MIR frame passes the result pointer in A/X, input pointer in
  Y/$A3 and callback in $A4–$A5. The single-match pointer filter adds
  $A6–$A7. The pointer steps routine has a byte input and uses $A3–$A4.
  SArgs saves the frame at entry. The listing for MapError loads each
  byte of Convert's address twice in Main, once for the capture and once
  for the frame. The receiver ultimately calls a stub with `JMP ($00E4)`.
* The predicate returns a byte, the score and conversion return a word.
  Filter hands a two-byte option to Map. Map and MapError return three
  bytes to the driver. Second writes a three-byte result via a hidden
  pointer. AndThen verifies it before forwarding the result.
* The pointer filter reads its second parameter after the first callback.
  The pointer steps routine reads its callback after First. Keep these
  two edges conservative. In the library the earlier call occurs in the
  caller, before the next receiver starts. A mixed byte instance must
  remain independent of the word instance.

## Why the current optimizers stop

[Static argument propagation](../../src/nir/static_arguments.rs) runs
before local cleanup and accepts only data addresses. Its physical writer
test rejects the indirect call anywhere in the receiver. Rescheduling
alone cannot turn an indirect call into a direct one. Check only the
paths leading to the target observation for this new transformation.

[Leaf inlining](../../src/mir6502/analysis/leaf_routines.rs) has no direct
edge to consider for these callbacks. Even with a new edge, the address
still passed in the argument list counts as an escape. The receivers
themselves contain calls. In the `-O2` trace the checked-result pass
reports `consumer` for the library chains. The [consumer](../../src/nir/checked_results.rs)
expects a call, tag load and equality test at the end of a block.
The range check on AndThen's result and the transfer into Map do not
match. The sequential and nested controls do show accepted expansions.

Start with direct edges. Measure capture removal separately, then check
how much of the remaining difference comes from the unchanged frame.

## After direct calls and capture cleanup

At `-O2`, converting the edge alone changed MapError from 560 XEX bytes
and 594 cycles on failure to 541 and 568. The caller still stored the
address twice. The receiver still copied the parameter into an unread
local. Removing those two private captures reduced the same case to
512 bytes and 536 cycles. The receiver now calls Convert by name.

| Path | Baseline cycles | Direct edge | Dead captures removed |
| --- | ---: | ---: | ---: |
| Translate error | 594 | 568 | 536 |
| Filter and score 7 | 1020 | 967 | 903 |
| Two successes | 651 | 629 | 597 |
| Three maps with Increment | 1468 | 1381 | 1285 |

The remaining six-byte frame includes the callback address. After
aggregate ABI expansion, the caller still loads the address into $A4
and $A5 and the receiver still calls SArgs. The existing [unused
parameter optimization](../../src/mir6502/parameter_homes/unused.rs)
handles direct entry capture. This SArgs descriptor still describes all
six bytes. Its last two bytes are unused in the body. Removing them
from the interface would require a coordinated ABI change. The address
operand also still prevents leaf inlining. Preserve this interface here.

## The transfer from Filter to Map

The `-O2` listing after cleanup gives Filter the address of Main's
two-byte result capture in A/X. Main tests its tag and passes the
**same address** in Y/$A3 to Map. The optimized NIR uses one local as
both the call result and the next aggregate operand. There is no
intervening `CopyBytes` to remove.

The two loads and stores inside Map initialize its own mutable input
from that address. The [aggregate ABI](../../src/backend/aggregate_abi.rs)
requires an independent value before executing the body. Removing that
copy would require proving the callee can borrow its input. The existing
[forwarding contract](../PRIVATE_AGGREGATE_CALL_FORWARDING.md) already
covers the caller. Keep the ABI copies and test the tag checks next.
