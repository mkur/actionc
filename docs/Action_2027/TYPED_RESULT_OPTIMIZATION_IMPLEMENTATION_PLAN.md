# Implementing faster checked results on Atari MIR6502

All five slices are complete. See the [standalone results and remaining limits](TYPED_RESULT_OPTIMIZATION_RESULTS.md).

The [design](TYPED_RESULT_OPTIMIZATION_DESIGN.md) starts at `4ae12ac0`.
Use the [matched standalone measurements](TYPED_ERROR_PROPAGATION_RESULTS.md)
as the baseline. Keep the public ABI, source syntax, CIO adapters and
shipped viewers unchanged. Commit each verified slice independently.

## 1. Dispatch once

Move nested validation in [checked lowering](../../src/semantic/ir/aggregate/propagation.rs)
into the selected arm. Validate the entire active payload before exposing
a value or invoking a handler. Preserve the terminating invalid-tag edge
and ordinary guarded matches. Update the two nested-check NIR snapshots
and measure the checked viewer with no call expansion.

## 2. Forward a result through a direct call

Start with a small, defined producer and an immediately tested private
capture. In verified logical NIR, follow the caller's tag comparisons and
the producer's known stores by ID, type and offset. Support a nullary or
scalar continuation. Keep the original call and validation on an unproven
branch. Pass a successful value to the original continuation via a typed
edge. Check every use before omitting stores, including bounded gap stores.
Keep the graph verifier-clean and reject repeated expansion.

Use independent producers, reversed tags, changed payload types, explicit
matches and aliasing counterexamples. Prove a miss still enters the original
failure path. Keep the rewrite under compiler tests until selection is wired.

## 3. Expose one inner helper

Extend discovery through one direct callee with a private output address.
Require a unique write on the selected path, no address escape and no
observable state skipped on either path. Specialize only stable, replayable
guard reads. Preserve the data read and cursor store in order. Leave refills,
calls and faults on the original miss path. Exercise unrelated data layouts,
volatile accesses, escaping pointers and boundary reads.

## 4. Select before the physical ABI

Feed the same verified logical NIR to the target pipeline for every goal.
Let MIR6502 price complete proposals before [ABI expansion](../../src/backend/aggregate_abi.rs).
Use bounded work, deterministic site order, local and cumulative growth
limits, and the [optimization goal policy](../MIR6502_OPTIMIZATION_GOALS_DESIGN.md).
Decline size growth or an unproved size claim at `-Os`. Keep unoptimized
builds on the original path. Record choices and skips in the target trace.
Use one selected program throughout lowering, inspection, retries and
emission. Avoid a new full compilation trial per site.

## 5. Qualify and document

Run the [viewer harness](../../tools/vm-runtime-tests/tests/support/typed_koala.rs)
on the unchanged flag, explicit and checked sources at `-O2` and `-Os`.
Include refills at the control and repeat bytes, truncation, device errors
and cleanup. Compare full screens, palette, guards, requests, call counts,
XEX size, storage, compile time and VM cycles. Report the measured effect
of dispatch separately from call expansion. Retain the baseline when a
goal loses. Document the delivered scope and remaining limits.

## Validation

Use focused compiler tests at each step. For shared changes check
`nir_fixtures_match_snapshots`, the NIR sweep over `fixtures/nir`, and the
affected semantic and target tests. Exercise logical and rewritten NIR
verification and the physical call boundary. Run the standalone VM
targets for typed results, CIO, checksum, manual and Koala including the
release measurement case. Verify newline-sensitive instrumentation with
LF and CRLF. Keep local runtime checks standalone-only. The unfiltered
suite includes cartridge execution and remains a CI check.
