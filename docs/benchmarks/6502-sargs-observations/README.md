# MIR6502 SArgs scratch observation audit

24 December 2026 · `ea2eaa93` · Atari modern profile · [BREAK baseline](../6502-break/README.md) · [28 images](matrix.csv) · [Blockers](blocks.csv) · [Call sites](calls.csv)

**Keep the current fallback.** The compiler rejects many programs before
it checks which bytes they read. Lifting the three-routine restriction alone
changed **zero images**. Even assuming complete SYS coverage saved just
**81 bytes per runtime** across 14 programs. CIRCLE was the clearest
repeated use. It saved 140 cycles per call, under 1% of drawing time.

For speed, investigate the three register stores in Mr. Robot next.
For broader coverage, start with a precise report of the missing read
proof. A blanket permission for SYS calls would also accept explicit
BREAK dispatch without accounting for the handler.

## Where the proof stops

Both runtimes gave the same decisions. Counts below are per runtime.
A program can be evaluated several times as placement changes.

| First outcome | Programs | Selector attempts | Reason |
| --- | ---: | ---: | --- |
| `unbound-provider` | 10 | 26 | A current SYS binding falls outside the three supported block routines. |
| `opaque-machine` | 1 | 2 | TN contains 32 machine blocks outside the covered bodies. |
| `size-bound` | 1 | 4 | Lander has six wide entries. Even six minimum 16-byte copies exceed the 81-byte budget. |
| `accepted` | 1 | 4 | Mr. Robot replaces both captures and retires the helper. |
| No capture | 1 | 0 | ALLOCATE has no wide entry. |

The [modern generic helper](../../../src/capture6502.rs) stages A, X and
Y at `$A0–$A2`, keeps the frame address at `$82–$83` and the stacked
return address at `$84–$85`. Its 45 linked bytes are recoverable on both
runtimes. The [modern policy](../../ATARI_BREAK_POLICY_DESIGN.md) supersedes
the older polling and cartridge size assumptions. No implicit BREAK check
or error-vector proof is required for this copy.

The [selector](../../../src/mir6502/sargs/selector.rs) needs to replace
every generic user to recover the helper. The [capture proof](../../../src/mir6502/sargs/proof.rs)
checks the image, stack aliases, ABI lanes and frame layout. All ten
provider refusals got past these checks. Inline copies omit the four
descriptor scratch writes. Direct stores also omit the three staging writes.

1. [`arithmetic_bodies`](../../../src/mir6502/runtime_contracts/observations.rs#L643)
   checks selected helpers and collects current library bindings throughout
   the program. It accepts only `MoveBlock`, `SetBlock` and `Zero`.
   One other binding returns `None`, reported as `unbound-provider`.
   All 52 such attempts across both runtimes had current bindings outside
   this list. No helper was missing. No extra entry removed a routine from
   the expanded set of covered bodies in the experiment.
2. [`RowReads::prove_lanes`](../../../src/mir6502/late_cleanup/row_reads.rs#L188)
   checks uncovered machine blocks, calls, helpers and live temporary
   reads. A site-specific summary or a named-home placement review alone
   cannot satisfy its call check.
3. Only then does it check each byte for exposure, source storage, ABI
   inputs and results, or a read without an independent definition on every
   path. The ten initial refusals say nothing about a particular read of
   `$82–$85`. The same code also protects [row address generation](../../../src/mir6502/row_address/scratch.rs).

Of 157 bound SYS sites in those ten programs, 28 were block operations and
25 more already had an ordinary invocation summary. Two `Sound` sites in
MUSIC gained one with arguments. The other 102 had neither form of
[invocation summary](../../../src/mir6502/runtime_contracts/library.rs#L70).
Some have separate [CIO contracts](../../../src/mir6502/runtime_contracts/library/cio.rs).
Preserving application ZP on return still permits a read during the call.

## What broader coverage could buy

Two diagnostic modes changed only the SArgs proof. The first
admitted all current bindings into the body check. Every XEX still matched
the baseline byte for byte. The second also assumed each current SYS call
had the missing read proof. **That assumption is unsafe for production.**
All other checks, including the final size comparison and placement replay,
remained active. The table gives the second experiment's change in linked
bytes for each runtime.

| Program | Wide entry | What still needs proof after lifting the list | Bytes |
| --- | --- | --- | ---: |
| BENCH | `SaveIterations` | 29 sites including output, graphics and computed [Peek/Poke addresses](../../../samples/benchmarks/bench/lipsum.act#L20). The capture records results outside the measured inner loops. | −13 |
| Boing | `CosFromSinAngle` | `Graphics`, `Plot`, two `DrawTo` sites and 21 Atari floating-point calls. The floating-point calls remain opaque. | 0 |
| CIRCLE.DM1 | `Circle` | `Graphics` and eight `Plot` sites. `SetColor` already has an invocation summary. | −11 |
| CIRCLE.DM2 | `Circle` | The same nine plus one `Print` and three `PrintE` sites. `Rand` already has a summary. | −11 |
| KALSCOPE | `GetParam` | 18 calls and two [machine blocks](../../../samples/toolkit/modern/KALSCOPE.DEM#L171) in `Plot8` and `Erase8` that store to `$A0/$A1`. | 0 |
| MUSIC | `PMCreate`, `Burst`, `BGet`, `BPut` | 14 SYS sites, a separate CIO call, two `PMMove` blocks and the `DL15` block. The latter also contributes an unresolved physical read. | 0 |
| PMG.DM1 and DM2 | `PMCreate` | `Close` and `Open` in `Graphics`, plus two [reviewed PMMove blocks](../../../samples/toolkit/modern/PMG.ACT#L203). Their pointer annotations do not discharge this whole-program check. | 0 |
| SORT.DM1 | `SortB` | Three `PrintE` and six `PrintF` sites. Both `SCompare` sites and `Rand` already have summaries. | −23 |
| SORT.DM2 | `SortS` | `Close`, `Open`, `InputSD` and `PrintE`. Both `SCompare` sites already have summaries. | −23 |

All five new selections used staged unrolled copies. They required 14
additional successful proposal measurements per runtime across speculative
inputs. The 81 bytes are spread across five independent executables.

**Frequency matters.** [Boing](../../../samples/reaction/boing.act#L42)
uses [the wide routine](../../../embedded/modules/atari/real.act#L297)
through `Tan` during table construction. `Blit` takes two pointers and
fits the four-byte fast path. [PMG.DM1](../../../samples/toolkit/modern/PMG.DM1#L34)
calls `PMCreate` eight times during setup. [PMG.DM2](../../../samples/toolkit/modern/PMG.DM2)
links it but has no call to it. Both animate with `PMMove`.
[SORT.DM1](../../../samples/toolkit/modern/SORT.DM1#L23) calls `SortB` twice
and [DM2](../../../samples/toolkit/modern/SORT.DM2#L34) calls `SortS` once.
Neither pays this capture inside `Partition`.

### CIRCLE execution

The [VM test](../../../tools/vm-runtime-tests/tests/circle.rs) ran the
original demos with the inherited error handler and a deterministic input
to `Rand`. Both builds passed the argument, stack, ordered point and final
pixel checks. Cycles cover 16 calls from `Circle` entry through return.
The second column of cycles uses the experimental SYS assumption.

| Demo | Runtime | Plot calls | Baseline cycles | Experimental cycles | Saving |
| --- | --- | ---: | ---: | ---: | ---: |
| DM1 | Cartridge | 3,488 | 651,664 | 649,424 | 0.34% |
| DM1 | Standalone | 3,488 | 627,248 | 625,008 | 0.36% |
| DM2 | Cartridge | 1,536 | 289,050 | 286,810 | 0.77% |
| DM2 | Standalone | 1,536 | 278,298 | 276,058 | 0.80% |

The [cost model](../../../src/mir6502/sargs/cost.rs) gives 59 cycles
for the eight-byte ZP copy and 199 for generic capture.
The saving was 2,240 cycles in each run. Graphics initialization happens
before the first capture. The eight `Plot` sites are inside `Circle`.
A proof restricted to reachable readers could exclude initialization here,
but would still have to cover plotting and its error paths. A successful
drawing run cannot establish safety for all handlers.

## The existing buffer exception

The current checks can also miss a physical read. With this small input,
the invocation records a four-byte `MoveBlock` source at `$82`.
[Buffer projection](../../../src/mir6502/runtime_contracts/buffers.rs#L54)
knows the range. The scratch check asks whether the call has an invocation
summary and does not apply its buffer range to the removed writes.

```action
BYTE result=$0600
CARD entry=$0602

PROC Receive(BYTE a,b,c,d,e)
  result=a+e
RETURN
PROC Main()
  entry=@Receive
  Receive(23,2,3,4,5)
  MoveBlock($620,$82,4)
  result=99
  DO OD
RETURN
```

I loaded each XEX at `$3000` in the pinned VM, initialized `$80–$8F`,
`$A0–$AF` and `$620–$62F` to `$5A`, cleared `result` and stepped until
`result=99`. The generic control kept the modern copy by returning the
input unchanged from the selector. The selected control used the production
decision. The destination contained these bytes in address order.

| Source and count | Generic cartridge | Generic standalone | Inline on both |
| --- | --- | --- | --- |
| `$82,4` | `E0 00 02 30` | `E0 00 08 30` | `5A 5A 5A 5A` |
| `$81,2` | `5A E0` | `5A E0` | `5A 5A` |
| `$85,1` | `30` | `30` | `5A` |
| `$86,2` | `5A 5A` | `5A 5A` | `5A 5A` |
| `$82,4` before `Receive` | `5A 5A 5A 5A` | `5A 5A 5A 5A` | `5A 5A 5A 5A` |

A declared byte at `$82` instead caused `physical-alias`. A declared byte
at `$01FC` caused `stack-alias`. Reading `$01F0,16` via `MoveBlock`
was accepted and exposed different stack residue. The ordinary `$950,2`
and staging `$A0,3` controls agreed. `MoveBlock` itself overwrote the
three staging bytes before reading that source.

For a separate callback control I wrapped the example in a module with
`USE SYS` and replaced the copy with `SYS.CheckBreak()` or `SYS.Break()`.
Both runtimes went from `unbound-provider` to `opaque-call` to `accepted`
across the three modes. The last decision had no proof of what a handler
could read. This control tested selection only.

The differing `MoveBlock` results show how explicit physical accesses
are treated. The experiment found no corruption of a supported program
value. The [runtime map](../../RUNTIME_HELPER_EFFECTS.md#runtime-zero-page)
assigns these bytes to compiler scratch. The [storage policy](../../MIR6502_STORAGE_OBSERVATION_DESIGN.md#semantic-boundary)
excludes reliance on incidental scratch contents. The [provider contract](../../MIR6502_RUNTIME_PROVIDER_CONSISTENCY_DESIGN.md#what-a-contract-must-distinguish)
still requires accounting for caller buffers. Preserve the actual copy,
supported storage, live ABI values and compiler-owned definitions. There is
no reason to recreate a dead descriptor merely to reproduce its residue.

Keep these controls separate from ordinary pointers. Eleven of Mr. Robot's
twelve `MoveBlock` sources have no constant base in this projection.
Treating every dynamic buffer as a read of every scratch byte would lose
the existing win. An explicit numeric range, partial overlap or a supported
alias needs an independent check against the live value in those bytes.

## Recommended order

1. **Make refusals explain the missing fact.** Include caller, site,
   binding and reason in the existing trace. Distinguish stale bindings,
   missing read coverage, uncovered machine code and a concrete conflicting
   byte. Report a byte only when the check reached it. Add paired controls
   for the explicit ranges above and an ordinary dynamic buffer.
2. **For speed, investigate direct stores in Mr. Robot.** Both entry
   continuations permit direct stores. The first placement input reserves
   `$A0/$A1` at routine boundaries. Later inputs place named objects at
   all three staging addresses. Check whether a removed definition can
   reach a read before an independent overwrite, including caller and
   callee lifetimes. A physical assignment elsewhere in the program
   alone does not establish such a path.
3. **If broader coverage is needed, start small.** In an isolated
   five-byte example, replacing `MoveBlock` above with `SetColor(0,0,0)`
   or `result=Rand(9)` blocked capture. Lifting the list saved 35 and 23
   bytes respectively on either runtime.
   Review the incoming reads of these closed routines first. Use CIRCLE
   for the first CIO case. Include buffer reads, device dispatch and
   error paths, even paths that never return. Retain fallback for unknown
   effects, explicit BREAK handlers, stale reviews and secondary entries.

For step 2 the [current costs](../../../src/mir6502/sargs/cost.rs) and
[measured four-enemy visits](../6502-break/README.md#mr-robot-practice)
give a useful estimate. With the same homes, `Compose` would take 31
cycles including `CLV` instead of 49 and `DrawRow` would take 28 instead
of 80. Across 264 and 136 visits that is **11,824 cycles** over 64 ticks,
about 1.7% of 710,152 cycles, and eight bytes. This is a fixed-layout
estimate. No direct-store safety check was bypassed to obtain it.

The [direct store follow-up](../6502-sargs-direct/README.md) measured
11,724 cycles saved in an isolated experiment and traced the 100-cycle
difference to the placement of the shape data.

## Measurement details

Use the [BREAK matrix procedure](../6502-break/README.md#reproduction),
the same [source paths and origins](../6502-byte-products/images.csv)
and a release build at `ea2eaa93`. All 28 root source and selected XEX
hashes matched the [published rows](../6502-break/matrix.csv).
The two diagnostic modes used a separate worktree. No compiler behavior
was changed in the repository.

- [matrix.csv](matrix.csv) records the first failure or acceptance,
  entries, selector attempts and whole XEX sizes. All attempts within
  an image agreed on the outcome in each mode. `list` drops only the
  kind restriction in `arithmetic_bodies` for SArgs. `assumed_sys` also
  lets a current library binding satisfy the invocation check in
  `prove_lanes`. Both keep closure validation, other calls, machine
  checks, per-byte checks and replay. Row address generation used the
  original proof in all builds.
- [calls.csv](calls.csv) groups static sites by caller and current SYS
  binding at the input to the capture proof. `block` means one of the
  three permitted routines. `general` means a different routine with
  `library_invocation`, `site` requires `library_invocation_at` with
  arguments, and `none` means neither returned a summary. These counts
  were identical across attempts and runtimes.
- [blocks.csv](blocks.csv) counts each site once per program. It scans
  beyond the first refusal with all current provider bodies provisionally
  included and alternate entries checked. `missing_general` includes
  `site` and `none`. Other opaque calls and uncovered machine blocks
  are separate. Lander and ALLOCATE never enter this scan.
- A second run copied the pending compiler and KALSCOPE changes into the
  isolated tree. Baseline and assumed-SYS decisions agreed with the clean
  run in every case. Only KALSCOPE's images changed, by −55 bytes on
  cartridge and −199 standalone. The tables use the committed revision.
