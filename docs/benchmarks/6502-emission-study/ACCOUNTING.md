# Which MIR6502 decisions ask for an image?

The [request ledger](requests.csv) joins the [independent equality census](../6502-emission-reuse/README.md)
to production trace attempt IDs and one diagnostic run. `program` identifies equal MIR in the
census, `owner` a particular immutable input, `references` the ordered programs whose accesses
must still resolve. IDs restart per case. The [selector ledger](selectors.csv) includes exits
without a request. Timing fields in these two files describe the ordinary control with logging.
Use serial runs for speed comparisons.

## Trial accounting

| Trial | Requests | Inside selectors | All selector time, ms | Outside measured functions in those selectors, ms | XEX bytes |
|---|---:|---:|---:|---:|---:|
| Robot initial | 29 | 24 | 600 | 294 | 13,816 |
| Robot parameters | 26 | 24 | 592 | 292 | 13,750 |
| Robot cross-call | 23 | 21 | 855 | 266 | 13,098 |
| Robot products | 23 | 21 | 840 | 261 | 13,024 |
| TN initial | 40 | 35 | 506 | 210 | 9,904 |
| TN cross-call | 40 | 37 | 977 | 226 | 9,427 |

Each later image won. TN's consolidation covered the separate parameter proposal.
Robot's leaf bindings differed and the compiler evaluated it separately.
These times cover the late selectors, excluding preparation, cleanup and final artifact creation.
The residual includes discovery, candidate construction, proofs, rollback, cloning and logging.
It is an upper bound on the cost of just constructing candidates. Eight Robot calls to
pointer-byte-plus-one and pointer-load sharing returned without measuring anything, taking
1.91 ms combined. All 181 measured requests succeeded. Declines are different from emitter errors.

## Consumers

Counts below are Robot / TN. A map request includes the program's layout and execution
ranges. Costs use finalized lengths. An image request asks for the strict XEX comparison.
The counts include requests for unchanged inputs.

| Caller | Cost | Map | Image or other | First useful decision and failure behavior |
|---|---:|---:|---:|---|
| Captured comparisons | 2 / 2 | | | Exclude competing lowerings first. Run fallback on both sides, check local growth, total and occupied ZP. Restore declines and remeasure any mixed candidate. Keep original on failure. |
| Inlining | | | 1 / 0 | Needs final instructions and paths for cycles. Keep byte emission. An unavailable cost cannot authorize the trade. |
| Record bases | 8 / 0 | 8 / 2 | | Baseline map enables discovery. Check proposal addresses, replay and local costs. Retain baseline on failure. |
| Register copies | 8 / 2 | 8 / 4 | | Reject failed physical or effect checks before paying for the cost pair. Require local non-growth and smaller payload. |
| Pointer retention | 4 / 4 | 6 / 4 | | Baseline proof can end discovery. Verify changed references and local and total costs before committing. |
| Pointer promotion | | 4 / 2 | | Discovery stopped at the baseline map. |
| Checked ranges | | 0 / 2 | | Same early exit. A new reference set still requires a proof. |
| Pointer byte plus one | 0 / 6 | | 0 / 4 | Filter routines and check restored candidate, then strict XEX. |
| Pointer load sharing | 0 / 6 | 0 / 4 | 0 / 4 | As above with physical replay against baseline references. |
| Argument X forwarding | 12 / 6 | 8 / 4 | 8 / 4 | As above with ABI and exit checks. |
| Word load sharing | 6 / 6 | 6 / 4 | 4 / 4 | See below. All four strict selectors return the baseline on failed final checks. |
| Late private stores | | 4 / 4 | | Combined cost and map. Replay earlier proofs with historical references. Robot declined four changes before trial measurement. TN saved 44 and 42 bytes. Restore the checkpoint on failure. |
| Final artifact | | 4 / 2 | | Finalize relocations, physical proof, symbols, maps and instructions. Propagate initial errors. Discard invalid optional trials and retain the prior winner. |

[Local cost](../../../src/mir6502/materialize/address_values.rs) compares block lengths and
home bytes **separately** by routine ID. It counts spills and the storage sizes of parameter
and local slots with their corresponding base kinds. [Executable cost](../../../src/mir6502/emit.rs)
adds block lengths, spills and only inline home storage using slot sizes. Shared storage
contributes to the actual payload according to layout. [Placement](../../../src/mir6502/preparation.rs)
checks the same routine inventory and a strict smaller packaged image. Substituting either
routine metric for another changes the decision. Missing IDs, changed frames or spills,
different origins, edits to code, bindings, helpers, storage or inventory invalidate a
measurement. Changed references also invalidate a physical proof.

### Seven requests, two inputs

TN cross-call, trace attempt 22749, [word-load sharing](../../../src/mir6502/materialize/word_load_sharing.rs).
The compiler accepts routines 73 and 74.

1. Map program 20 against 20 for discovery.
2. Measure the baseline cost, 9,469 payload bytes.
3. Measure proposal 21, 9,457 bytes. Check local costs and exit facts.
4. Map **21 against 20** to replay the transformation after filtering.
5. Check the surviving proposal's cost again. It is still 21.
6. Ask for the baseline XEX size, 9,481.
7. Ask for the surviving XEX size, 9,469.

The next selector maps 21 against itself. Cleanup maps 21 against eleven witnesses,
including duplicates. Retaining placement alone cannot discharge those proof obligations.
If a routine had been restored, step 4 would require a new input and step 5 could use
that new measurement only.

TN captured comparisons, attempt 118, kept 15, 51 and 52 and declined 57.
There were only two cost calls. The [competing lowering](../../../src/mir6502/materialize/captured_comparisons.rs)
restores a routine before measurement. A partial cost-filter rejection would have triggered
a third call. TN initial register copies declined 44, 49 and 89 after two maps, before the
cost pair. That selector took 62 ms including 39 ms outside the measured functions.
Under the next placement 49 and 89 were accepted. Reusing the rejection across placements
would lose this opportunity.

### What can be removed locally?

Keep the same trial schedule, separate all callers outside the late selectors and
require a converged measurement for each distinct immutable owner within a selector.
The 90 / 72 selector requests then need at least 40 / 30 computations. Add 11 / 8
outside and the conditional floor is **51 / 38**. The [work counters](work.csv) attain it.
This says nothing about a universal minimum, or how many computations need bytes.
Dropping only repeated plain costs (6 / 8) and package requests (12 / 16) reaches 83 / 56.
The gap is the cost of treating a map and a scalar measurement as unrelated.
