# MIR6502 implementation plan for redundant copies and comparisons

23 December 2026 · Implemented · [Measurements](../../../benchmarks/6502-copies-and-comparisons/README.md)
· [Code generation priority 4](../../snapshots/MIR6502_CODEGEN_PRIORITIES_2026-12-23.md#current-order)
· [Original audit](../../../benchmarks/6502-codegen-refresh/README.md#4-remove-copies-and-simplify-comparisons)

**Deliver three independent changes to the existing MIR6502 selectors.**
Start with direct stores of zero-extended byte results. Then simplify
unsigned branches at byte boundaries. Finally fold a guarded byte index
into the address of a single load. Commit each slice with its tests and
measurements before starting the next one.

Keep the Action! sources, NIR, helper ABI and placement policy unchanged.
Use typed MIR, the [existing rewrite checks](../../../../src/mir6502/rewrite/driver.rs)
and current optimization controls. No new IR forms, analysis framework,
emitter patterns or whole-program trials are needed. Match operations and
proved values independently of names, addresses and sample inputs.

## Baseline and acceptance

Use clean `8936a69e` with the [qualified image set](../../../benchmarks/6502-multiplication-specializations/images.csv).
The [suite](../../../../samples/benchmarks/suite-compat.act) at `$2000` is 5,038
XEX bytes on cartridge and 5,830 standalone. Keep pending workspace changes
in a separate comparison. Save the original listings, MIR and execution
results, then compare each slice with its immediate predecessor.

These are **isolated assembly experiments**, measured from routine entry
through RTS in the standalone VM. The byte savings below are for the
edited routines. Placement and branch lengths can change the linked result.

| Slice | Kernel | Baseline cycles | Trial cycles | Bytes saved |
|---|---|---:|---:|---:|
| 1 | GUESSING | 17,252,712 | 13,808,456 | 12 |
| 2 | SIEVE1028 | 9,586,528 | 8,811,923 | 8 |
| 2 | SIEVE1899 | 16,089,786 | 14,835,086 | 8 |
| 3 | BSORT, retaining the read | 2,306,991 | 2,047,911 | 5 |

Use the [kernel driver](../../../benchmarks/6502-codegen-refresh/kernels.rs) and
[measurement procedure](../../../benchmarks/6502-codegen-refresh/reproduce.md#cpu-measurements).
The older `reuse` trial deletes the BSORT read. To reproduce the slice 3
trial, replace only the index setup and reload after the comparison with
`LDA $8001,X`. Keep the original conditional branch and following store.

Require each slice to select the intended operation in a small independent
program and improve its motivating kernel. Use existing peephole statistics
to count accepted rewrites. Compare linked sizes on both runtimes and
require no growth across the 28 clean images. A failed proof must leave
the existing selection available.

## 1. Store a zero-extended byte result directly

[GUESSING](../../../../samples/benchmarks/bench/guessing.act) assigns
`guessStep=100-iteration`. The subtraction produces a byte. Its unsigned
extension currently writes two private spill bytes and immediately reads
them back. The same sequence occurs in LANDSCAPE and StopTimer on both
runtimes.

1. Extend the [store consumer](../../../../src/mir6502/materialize/store_consumers.rs)
   where `try_fuse_cast_store_consumer` handles a direct source or load
   and `try_fuse_byte_binary_store_consumer` expects an immediate store.
   Recognize a supported byte operation, unsigned byte-to-word extension
   and direct word store in one block. Reuse the byte producer's existing
   operand rules. Start with subtraction and cover other compatible byte
   operations through the same rule. Check the actual definition feeding
   each use before consuming the sequence.
2. Keep the original operand reads, order, carry input and byte wrap.
   Store the resulting A to the low destination byte, then load zero and
   store it to the high byte. Verify that both offsets belong to the same
   writable object. Reject ambiguous overlap, indirect or hardware
   destinations, signed widening and any live result or flag the sequence
   cannot preserve.
3. Use the [store rewrite plan](../../../../src/mir6502/rewrite/pilots.rs) to check
   reaching definitions and all removed lanes, including whole-word uses,
   successor uses and edge arguments. Select this before spill assignment
   through `analyzed_store_consumer_candidate_at`. Keep the existing load
   and cast cases and verify that each rewrite reduces `store_consumer_rank`.

**Exit check.** Extend [store consumer tests](../../../../tests/mir6502_store_consumer.rs)
and [VM arithmetic tests](../../../../tools/vm-runtime-tests/tests/modern_arithmetic.rs).
Exercise all 256 subtrahends, including `100-101` producing `$00FF`.
Check both destination bytes, neighboring bytes and the original read
count. Include another operator, an extra high-byte use, an aliased source
and an intervening effect. Confirm the two temporary stores and reloads
disappear in GUESSING and the kernel still records 1,000 matches.

## 2. Compare only the high byte at an unsigned boundary

Both [SIEVE1028](../../../../samples/benchmarks/bench/sieve1028.act) and
[SIEVE1899](../../../../samples/benchmarks/bench/sieve1899.act) test a word against
`$1FFF`. The low-byte comparison cannot change the borrow into the high
byte. For unsigned word `x` and any high byte `H`, use these identities.

| Word condition | Equivalent byte condition |
|---|---|
| `x <= $HHFF` | `high(x) <= H` |
| `x > $HHFF` | `high(x) > H` |
| `x < $HH00` | `high(x) < H` |
| `x >= $HH00` | `high(x) >= H` |

1. Extend the [direct word comparison selector](../../../../src/mir6502/materialize/compare_branch.rs).
   Normalize a literal on either side, retaining the correct true and
   false edges. Compare against `H` directly so the endpoints need no
   wrapping increment or decrement. Keep signed, equality, nonboundary
   and materialized Boolean cases on their existing paths.
2. Share the choice of byte operations between
   `DirectWordRelationalCompareCandidate::proof_replacement` and
   `expand_proven_direct_word_relational_compare_branches`. Retain the
   [single branch use proof](../../../../src/mir6502/rewrite/pilots.rs) and check
   changed A and flag values on both exits. Never leave a high-byte
   subtraction consuming carry from a removed comparison.
3. Drop the low-byte load only with proof that the read is removable.
   Supply [storage and layout facts](../../../../src/mir6502/materialize/layout.rs)
   when proving the site and carry that decision into expansion. Permission
   to reorder a read alone cannot establish that it may be deleted.
   Preserve an observable low-byte read exactly once in order, or retain
   the full comparison. Keep unknown pointers and volatile accesses
   conservative. The variant retaining the low read still saved four
   bytes per sieve and ran in 9,276,686 and 15,587,906 cycles respectively.

**Exit check.** Exhaust the 16-bit input domain in cheap selector tests
for representative high bytes including `$00`, `$1F`, `$80` and `$FF`.
Cover both operand orders, branch directions, nearby ineligible literals,
signed values, extra Boolean uses and live flags. Extend the
[direct comparison tests](../../../../tests/mir6502_direct_comparisons.rs) and
[VM checks](../../../../tools/vm-runtime-tests/tests/direct_comparisons.rs) with
boundary values and watched reads. Check both sites in each sieve and
the final counts of 1,028 and 1,899.

## 3. Fold a guarded byte displacement into an indexed load

In [BSORT](../../../../samples/benchmarks/bench/bsort.act), the comparison already
uses `$8001,X` for `sortTable(i+1)`. The swap path recomputes `i+1` in Y
and reads `$8000,Y`. Reuse the index and displacement while keeping the
second array read at its original point.

1. Extend the [static index selector](../../../../src/mir6502/materialize/indexes.rs)
   to handle a single direct byte load using `canonical_static_byte_index`.
   Apply the [adjacent indexing rules](../../../MIR6502_PSEUDO_MACHINE_CONTRACT.md#adjacent-direct-byte-indexing)
   to `base[i + d]` with a constant byte displacement. Require clear carry
   into the addition and checked base arithmetic. Keep the existing
   widened affine path and paired comparison and copy selectors working.
2. Pass `ByteIndexUpperBound` through the [candidate and fallback paths](../../../../src/mir6502/materialize.rs).
   Reuse `byte_index_upper_bound_is_proven` for `i <= 255 - d`. Check the
   exact index source, dominance and every path to the use, including
   backedges. Offer the existing delayed-index fallback alongside the
   guarded candidate in `analyzed_index_rewrite_candidates`. Retain byte
   wrap when the guard is missing, the index can change or a removed
   producer has another use.
3. Let [loop register selection](../../../../src/mir6502/materialize/cfg.rs) reuse
   X or Y where the live state permits it. Preserve all observable reads,
   including possible NMOS page-crossing reads. Check that the old and
   folded addressing modes have equivalent bus effects or decline the
   rewrite. For example, when adding `d` changes the base page, a preliminary
   read can disappear even if the final address is identical. Preserve
   live registers and flags after the load.

**Exit check.** Extend the existing guard tests in
[rewrite pilots](../../../../src/mir6502/rewrite/pilots.rs) and the
[indexed VM tests](../../../../tools/vm-runtime-tests/tests/static_array_affine_index.rs).
Cover several displacements, the last legal index, byte wrap, a changed
index on one incoming edge, page crossings and relocation. Verify the
read trace on the swap path, the untouched skip path, all 255 sorted
bytes and the buffer guards.

Removing the second read entirely reached 1,918,371 cycles in the older
experiment. Defer that change. A value in A alone cannot justify deleting
an access to an absolute-backed array. Revisit it separately if the
compiler can prove the read unobservable and the value unchanged.

## Qualification

Run focused MIR6502 library, integration and VM tests for each slice on
cartridge and standalone. Include [absolute readback](../../../../tools/vm-runtime-tests/tests/absolute_readback.rs),
disabled optimizations and changed register or flag lifetimes. Check
materialized MIR and the final instructions. Keep regressions independent
of particular spill numbers and final addresses.

Before the third commit, run the full affected MIR6502 and 6502 VM
suites, including ABI and MADS checks. Verify listing reassembly at a
second origin and exercise LF and CRLF through any changed fixture path.
Rebuild the [28 images](../../../benchmarks/6502-codegen-refresh/images.py) and
run all seven kernels. Record hashes, XEX sizes, cycles and any remaining
fallbacks with the results. Compare [compiler work counts](../../../benchmarks/6502-multiplication-specializations/work.csv)
for the suite, TN and Mr. Robot. Explain changed counts and confirm these
rules introduce no additional placement searches or emission trials.
