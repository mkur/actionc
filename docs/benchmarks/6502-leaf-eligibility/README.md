# Why Mr. Robot keeps its small calls

30 December 2026 · `4bf93605` · full game · modern standalone MIR6502 · `-O2` · `$3000`

**Eleven small routines have no outgoing MIR calls. Only `PLAY.Ladder`
qualifies for automatic inlining.** Six of the other ten hit a store to a
global. The inliner never prices those stores. The [85.5 ms measured for
inlining](../6502-standalone-profile/README.md) includes one unsuccessful
trial covering four calls to `Ladder` in `TryClimb`. That trial stops at a
memory contract check before the compiler can calculate its benefit.

## What qualifies

The [census](../../../src/mir6502/mod.rs#L235) runs before interface
resolution. The [automatic rules](../../../src/mir6502/analysis/leaf_routines.rs#L288)
allow at most four blocks and twelve MIR operations, excluding terminators.
The routine must have no frame locals, at most two byte parameters, and a
byte result or no result. Even within those limits the classifier only
accepts a narrow set of operations. It permits a final store to the ABI
result slot, and rejects [stores to globals](../../../src/mir6502/analysis/leaf_routines.rs#L470).

Here are all non-system targets within both size limits and with zero
outgoing `MirOp::Call` operations. Sites count incoming calls before tail
conversion. Each reason is the first blocker, so more may follow.

| Routine | Sites | Blocks | Ops | First decision |
|---|---:|---:|---:|---|
| [PLAY.Ladder](../../../samples/mr-robot/play.act#L354) | 6 | 1 | 6 | Eligible |
| [PLAY.StartWalking](../../../samples/mr-robot/play.act#L205) | 5 | 1 | 1 | Store to `robot.state` |
| [PLAY.Pause](../../../samples/mr-robot/play.act#L489) | 1 | 1 | 2 | Store to `held` |
| [PLAY.Launch](../../../samples/mr-robot/play.act#L373) | 2 | 1 | 2 | Store to the payload of `robot.state` |
| [PLAY.ClearEvents](../../../samples/mr-robot/play.act#L48) | 2 | 1 | 5 | Store to `events` |
| [PLAY.NewGame](../../../samples/mr-robot/play.act#L53) | 2 | 1 | 4 | Store to `score` |
| [PLAY.Fall](../../../samples/mr-robot/play.act#L428) | 1 | 1 | 5 | Store to `robot.state` |
| [ROOM.TileAt](../../../samples/mr-robot/room.act#L40) | 4 | 1 | 6 | Address calculation for a row lookup, followed by indirect access |
| [MACHINE.WaitBlank](../../../samples/mr-robot/machine.act#L226) | 7 | 4 | 7 | Local storage for `now` while polling the clock |
| [AUDIO.Pause](../../../samples/mr-robot/audio.act#L13) | 6 | 1 | 12 | Memory barrier around hardware writes |
| [AUDIO.Tone](../../../samples/mr-robot/audio.act#L182) | 2 | 3 | 9 | Global load of `PLAY.sound` before hardware writes |

Across [all 99 directly called targets](census.csv), 66 fail size first,
18 operations or effects, six signature, four storage, two control-flow
cycles and two observable entry points. One qualifies. No target requested
explicit inlining.

Reclassifying without the two size limits adds just [ROOM.Known](../../../samples/mr-robot/room.act#L58)
(one site, 33 operations). Of the other 65, 38 then fail storage, 22
operations or effects, three cycles, one parameter storage and one return
shape. For example, [Horizontal](../../../samples/mr-robot/play.act#L306)
has five blocks and a word result. [SelectPad](../../../samples/mr-robot/play.act#L325)
has 20 operations and three parameters. This second classification never
submitted a trial. An explicit `INLINE` request also widens several limits
but retains the restriction on global stores.

## What happened to the six Ladder calls

The control listing contains an 18-byte routine at `$674A` and six `JSR`
instructions. The selector groups them by caller. Its [early estimate](../../../src/mir6502/selection/procedure.rs#L50)
charges 18 bytes for six operations and five for temporaries, then credits
three for the call and three for argument capture. That gives the same
**+17 bytes** at every site.

| Caller | Control JSR addresses | Estimate / allowance | Result |
|---|---|---:|---|
| [TryClimb](../../../samples/mr-robot/play.act#L357) | `$6767`, `$6770`, `$679A`, `$67A3` | +68 / 128 B | Expanded as four values. Contract changed before pricing |
| [Jump](../../../samples/mr-robot/play.act#L406) | `$6914` | +17 / 0 B | Skipped before expansion |
| [Walk](../../../samples/mr-robot/play.act#L443) | `$6ACF` | +17 / 0 B | Skipped before expansion |

`TryClimb` takes no parameters. Both other callers have parameters, as
does `Ladder`. While parameter placement is pending, the [estimate limit](../../../src/mir6502/materialize/inlining.rs#L59)
is zero for this pair of frames. This guard was introduced in `9fcd0ad9`
after [an earlier placement regression](../6502-procedure-compilation/README.md#L56).

### TryClimb loses a memory guarantee

The public report says `declined-materialization-uncertain`. The
[regional check](../../../src/mir6502/selection/region.rs#L253) first
reports `expanded-reads` for `TryClimb` itself. The [contract](../../../src/mir6502/analysis/known_callees/contracts.rs#L51)
requires every new exact read and write to be covered by the old sets.

| Summary | Added | Removed |
|---|---|---|
| Reads | spill 10, `$E1`, `$E2` | spills 26 and 30, `$A0` |
| Writes | spill 10, `$E1`, `$E2` | spills 26 and 30 |

In the proposed code, spill 10 holds the second boolean in both `OR`
expressions. `$E0` and `$E1` hold the first and second `OR` results
respectively, each consumed by its enclosing `AND`. The later `col*4`
shift now uses `$E2`. No new game global appears. The [summary](../../../src/mir6502/analysis/known_callees.rs#L883)
includes internal temporary accesses. This difference alone cannot tell
us whether any caller needs the old contents of those bytes. Both reads
and writes need attention.
The current trial supplies no price for these four calls. The
[older results](../6502-inline-profitability/README.md#L136) used a
different selector and layout.

### Jump and Walk behave differently after placement

The [probe](probe.py) let one or both skipped groups proceed past only
the first estimate. Both then passed the second estimate at +22 bytes
against a 32-byte allowance and both used the direct boolean expansion.
All normal contract, cost, layout, placement and replay checks ran.

| Groups admitted to trial | Remaining Ladder JSRs | XEX bytes | Change | ZP fallbacks | Play / draw cycles |
|---|---:|---:|---:|---:|---:|
| Control | 6 | 25,200 | — | 0 | 3,669 / 9,206 |
| Jump only | 5 | 25,206 | +6 | 0 | 3,669 / 9,206 |
| Walk only | 5 | 26,158 | +958 | 1 | 3,855 / 9,403 |
| Both | 4 | 26,159 | +959 | 1 | 3,855 / 9,403 |

**Jump.** The initial decision charged zero growth and estimated 14
cycles saved. [Replay after placement](../../../src/mir6502/materialize/inlining_replay.rs#L64)
still proved a saving of at least 15 cycles on paths through the site.
The complete XEX grew six bytes. The one sampled frame showed no speedup.
Exercise an actual jump before deciding whether those bytes are worthwhile.

**Walk.** The initial decision charged nine bytes and estimated 13 cycles
saved. The problem occurs on a path that skips the call. In block 11 the
[test of input.fire and held](../../../samples/mr-robot/play.act#L456)
still loads local 0, offset 1. In the Walk-only experiment, placement moved
the absolute `LDA` operand from `$56D9` to `$569E`. The [instruction
comparison](../../../src/mir6502/materialize/inlining_pairs.rs#L271)
requires identical operand bytes here. It cannot pair those paths.

On the edge from block 11 to 16, both timing ranges are 61–63 cycles.
The [independent comparison](../../../src/mir6502/materialize/inlining_cost.rs#L807)
uses the old minimum minus the new maximum, giving −2. This is a conservative
bound, with no direct measurement of that edge. Replay
returns `Uncertain`, so [binding fails](../../../src/mir6502/preparation/leaf.rs#L204)
with `changed inline paths`. The fallback keeps the inline expansion and
loses the proposed zero-page placement. This explains why a locally small
edit has such a large cost in the final game.

## What to try first

1. **Keep the default estimate for now.** For `Walk`, see whether the
   existing placement information can identify the same private local
   byte across layouts. Require matching access mode, value, aliasing,
   timing and control flow. Equal cycle ranges alone prove too little.
   If replay still fails, prefer keeping the better placement and dropping
   the optional inline when that choice is available cheaply.
2. **For TryClimb, start with scratch reuse.** The two `OR` results
   are used at different times. Check whether both can use the same
   slot and leave the shift in place. Determine which facts callers actually
   depend on and whether the new slots are private through placement.
   Preserve all checks for incoming values, live bytes, explicit ZP
   references, pointer aliases and observable clobbers.
3. **For more small routines, start with a single ordinary byte store.**
   `PLAY.Pause` at `$6B64` is `STA held / RTS`. The caller already has
   the byte in A, so a three-byte store could replace a three-byte `JSR`.
   `StartWalking` at `$62D5` is `LDA #1 / STA robot+9 / RTS`, a two-byte
   increase per site if copied. Each avoids 12 cycles of call and return
   on an executed ordinary call, before other changes. These are local
   estimates. Target only a constant or evaluated byte parameter stored
   to a known nonvolatile global. Preserve argument order, memory effects,
   ABI and live machine state. Exclude tail jumps, hardware and indirect
   accesses. Measure the final image and executed paths.

## Reproduce

From the repository root on the audited revision run
`python3 docs/benchmarks/6502-leaf-eligibility/probe.py`. The script builds
instrumented binaries from a disposable worktree and uses the existing
standalone audit inputs. It leaves local listings, compiler logs, selected
trace events, XEX files and VM output under `build/leaf-eligibility/`.
The control log also records the motion and scalar trials from the time
audit, including the locally lowered `PlayTick` before callee analysis.
The [results](outcomes.csv) use `1` for the first skipped group (Jump),
`2` for the second (Walk) and `all` for both. The prediction event records
the original skip. Read `inline-selection` for the actual decision.

The control matched the stock XEX hash. For each configuration the traced
emitter and CLI produced identical bytes. The [standalone frame test](../../../tools/vm-runtime-tests/tests/mr_robot.rs#L860)
checked stack and tick. All four runs reported the same state
`[4, 109, 10, 4]`. This covers one practice frame. The timing bounds
for individual paths come from compiler analysis.
