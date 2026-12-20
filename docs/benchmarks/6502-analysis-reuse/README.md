# MIR6502 analysis reuse on unchanged programs

The [plan](../../MIR6502_ANALYSIS_REUSE_IMPLEMENTATION_PLAN.md) restricts reuse
to a single immutable program within each transaction. The baseline uses
`d4c1c0c5` plus the local changes recorded in the
[TN profile](../6502-tn-reprofile/measurements.json). Its Rust source tree
hash, TN cartridge XEX hash at `$2C00`, 112 verifier runs, 156 callee builds
and 81 emissions all matched that profile.

## Local opportunities

The [baseline census](baseline.json) separates the first executable from
the resumed cross-call placement. Each ran each listed selector once.
The three captured-comparison checks used three different inputs.

| Consumer across both executables | Pre-emission checks | Repeats within immutable inputs |
|---|---:|---:|
| Pointer load sharing | 16 | 12 |
| Word load sharing | 16 | 12 |
| Argument X forwarding | 16 | 12 |
| Pointer byte plus one | 12 | 8 |
| Pointer retention | 10 | 6 |
| Register copies | 7 | 3 |
| Cleanup | 6 | 2 |
| Final preparation and emission | 4 | 2 |
| Other | 9 | 0 |

This leaves 39 full checks if all 57 local repeats can share a successful
result. A baseline can be used again after costing the proposal, so local
repeats can exceed the 55 consecutive matches in the original profile.

The scratch-read loop built four unused rewrite summaries. Pointer retention
also builds summaries inside physical call-write discovery. Recompute the
address-dependent projections on replay and share only the input summaries.
Cleanup's repeated register-reuse inputs are independent deletion results.

## Method

Run [probe.py](probe.py) in a fresh external directory using the
[profile build procedure](../6502-tn-reprofile/README.md#reproduction)
in place of its original generator. Use `TN_COMPARE_INPUTS=1` for the
untimed profile and pass its JSON to [counts.py](counts.py). Each observation
identifies a complete structural MIR input and policy, a call path and an
address hint. Inspect the selector's actual borrows and mutations before
grouping equal inputs. Stack addresses alone can repeat after edits or moves.
The preparation-to-emission handoff moves its program without editing it.

[driver.py](driver.py) takes an output Rust filename. Build it like the
ordinary placement driver. It saves the complete debug representation of
the output and the trace events alongside the XEX and decision report for
cross-build comparison. Policy E uses default MIR controls at `$3700`.
