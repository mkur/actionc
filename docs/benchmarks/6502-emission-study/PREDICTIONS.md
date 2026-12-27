# Can the compiler skip entire trials?

The [study plan](../../archive/implementation-plans/mir6502/MIR6502_EMISSION_DESIGN_STUDY_PLAN.md#4-test-whether-whole-trials-can-be-avoided)
gives the external references behind these three experiments. These are deliberately
simple models of the ideas. They do not reproduce the other compilers' implementations.
No score controls compilation.

## Late rewrites

[Predictions](predictions.csv) has one row per late selector entry. The probe records
a score on the first request for a changed proposal, before that emission and before
the decision. It compares the result with the exact returned program. Blank scores
mean no changed proposal reached emission. Those 471 entries are abstentions.
Every other selector exposed one distinct changed candidate. There were 27 wins
and one loss on the primary pair, 104 wins and nine losses on 26 held-out builds.
The cases share code across runtimes and are not independent statistical samples.

| Rule to skip | Missed wins, primary / held | Correct declines | Losing trials retained | Prediction cost, ms, primary / held |
|---|---:|---:|---:|---:|
| Weighted operations did not decrease | 4 / 4 | 0 / 0 | 1 / 9 | 4.92 / 29.95 |
| Unrelaxed local size did not decrease | 0 / 0 | 0 / 0 | 1 / 9 | 16.82 / 57.36 |
| Candidate minimum at least baseline maximum | 0 / 0 | 0 / 0 | 1 / 9 | Same local walk |

Identifying changed routine IDs took another 1.93 / 5.65 ms. The times are totals from
diagnostic runs with concurrent qualification, useful for scale only. They exclude
probe bookkeeping such as cloning both witnesses. Real selectors already know their
participating IDs.

* The [operation score](predict.rs) charges one per MIR operation, one per direct
  read or write and two for each indirect read or write flag. It favors register-only
  work. On every Robot placement it penalizes record-base reuse by 573 points while
  the changed routines shrink by 464 unrelaxed bytes. MIR operations can expand to
  very different instruction sequences.
* The [local measurement](local.rs) constructs provisional storage for the whole
  inventory, then uses the existing emitter for changed routines only, with an empty
  branch plan. The low estimate removes every conditional tail, the high estimate
  keeps every long form. This interval describes a fixed model in which only those
  tails can shrink. An interval overlap means run the real comparison. A proof for
  image rejection would also need unchanged storage and helpers, unchanged widths
  elsewhere, no alignment or address-dependent effects and a strict size objective.
  The probe never used this interval as an unconditional bound.
* TN initial register copies save 18 local bytes but fail the selector. Lander's
  register copies look smaller under all four placements in both runtimes and
  still fail. These ten losses explain why finer local byte estimates alone do
  little here. Even an exact size cannot prove a rewrite legal.

## Placement and timing of late optimizations

[Trials](trials.csv) lists every final image. `parent` identifies the selected
baseline for that trial. `pre` is a shadow emission immediately before the first
late selector, including the 12-byte XEX overhead. `final` includes late cleanup.
The probe records both estimates before late selection. Placement results come from
the compiler's own comparison after relocation checks. For the last byte-product
trial we use the selected XEX length and the strict tie rule. Product trials are
listed separately because helper selection has its own eligibility test.

| Skip rule | Missed placement wins, primary / held | Losing placements available | Total prediction cost across all images, ms, primary / held |
|---|---:|---:|---:|
| ZP access density did not improve | 1 / 21 | 0 / 0 | 5.19 / 40.25 |
| Pre-late XEX did not shrink | 0 / 0 | 0 / 0 | 185.47 / 1,314.22 |

The density proxy counts static direct reads and writes resolving to ZP divided by
distinct addressed ZP base bytes, using provisional layout. It does not estimate
loop frequency or charge every lane of a multi-byte object. On Robot parameter
placement, 1,435 / 29 becomes 1,481 / 30. Density falls while the XEX saves 66 bytes.
The existing structural consolidation correctly retains this trial because leaf
bindings differ. It already combines TN's covered proposals. A score cannot replace
a coverage test.

All **42** completed placement challenges won. Pre-late and final sizes give the same
ranking in every build. The six additional product challenges also kept their rankings.
Robot and Lander won in both runtimes. Bench cart grew 27 bytes, and Bench standalone
tied at 5,937 bytes, so both retained the baseline. This is a poor sample for predicting
placement losses. There were none left to remove. A tie before late selection cannot be
assumed to survive it.

| Image | Pre-late XEX | Final XEX | Late saving |
|---|---:|---:|---:|
| Robot initial | 14,350 | 13,816 | 534 |
| Robot parameters | 14,284 | 13,750 | 534 |
| Robot cross-call | 13,891 | 13,098 | 793 |
| Robot products | 13,817 | 13,024 | 793 |
| TN initial | 10,014 | 9,904 | 110 |
| TN cross-call | 9,541 | 9,427 | 114 |

Ranking these observed candidates by pre-late length changes zero winners. It would
require **76 extra whole-program measurements** if implemented like this probe.
The candidate sequence itself depends on the selected executable and its physical
facts. This comparison holds that sequence fixed. It cannot establish the sequence
a reordered pipeline would generate. Robot's late saving varies by 259 bytes and TN
changes the register-copy decision. No selector has a demonstrated placement-independent
gain. Moving all late work to the winner would be a separate optimization policy.

## Safe early exits

Use the existing structural coverage and eligibility checks. Reject failed replay,
incompatible inventory and failed relocation as soon as the relevant evidence exists.
For strict comparisons under the current writer, a finalized equal or larger payload
already rules out a smaller package. Reuse an unchanged successful measurement.
After a partial restoration, remeasure the mixed candidate and replay the proof against
its original baseline. Keep the prior complete selected executable and checkpoint for
rollback. Do not generalize a decline, callee proof or historical map to another placement.
