# Why the scheduled MIR6502 images are larger than release

31 December 2026 · [Standalone qualification](README.md) · [Per-routine accounting](gap.csv)

**Two decisions explain most of the gap.** The scheduled allocator assigns
zero-page storage to arguments whose stores release later removes. It also
declines whole routines when it cannot yet check how arithmetic will expand.
The first decision costs TN 68 bytes. The second accounts for 78 bytes in
full Mr. Robot and 65 in practice, about 83% of each game's gap.

## Linked bytes

Release is the default selector at `a33860a2`. The candidate is the combined
SArgs and branch work at `646af162` built with `callee-first`. Both use
standalone MIR6502 at `-O2`. The [qualification](README.md#linked-sizes)
also found identical images at `-O3` and `-Os`.

| Application | Release | Candidate | Procedure code | Other storage | Net |
|---|---:|---:|---:|---:|---:|
| TN | 9,193 | 9,324 | +114 | +17 | **+131** |
| Full Mr. Robot | 25,200 | 25,294 | +78 | +16 | **+94** |
| Mr. Robot practice | 15,690 | 15,769 | +64 | +15 | **+79** |

Every entry below includes the change in storage for that group. A negative
number is a saving. The three columns describe separate programs.

| Decision | TN | Full | Practice |
|---|---:|---:|---:|
| Keep incoming arguments in memory | +68 | +17 | +17 |
| Decline homes before arithmetic helper selection | +22 | +78 | +65 |
| Cannot establish the callee's entry requirements | +37 | 0 | 0 |
| No free byte for `InputLine.maxlen` | +4 | 0 | 0 |
| Change placement of the fourth argument byte | 0 | −4 | −4 |
| Change temporary storage and cleanup | 0 | +3 | +1 |
| **Total** | **+131** | **+94** | **+79** |

These are measured differences between two complete images. A change to
one decision can alter later scratch allocation, caller placement or branch
reach. The figures therefore describe where the bytes went. They do not
predict independent savings from future patches.

## 1. Capturing arguments that release can discard

Release lowers the routine with an ordinary frame first. Once the body
uses the incoming registers directly, [the ABI cleanup](../../../src/mir6502/materialize/abi.rs#L102-L168)
can remove stores to parameters with no remaining reads. The
[scheduled walk](../../../src/mir6502/materialize/bottom_up.rs#L34-L50)
binds the frame first. The same cleanup returns immediately when
`parameter_homes` is set. Each unnecessary `STA`, `STX` or `STY` to zero
page adds two bytes.

The release trace records `after-abi-home-elision` in 17 TN routines and
eight routines in each game. The scheduled traces have none. In every
affected routine the corresponding parameters have explicit zero-page
bindings at emission.

- **TN, +68.** Nineteen parameters occupy 25 incoming bytes. Storing those
  bytes adds 50 code bytes. `PrintE`, `PrintB`, `IsDirectory` and
  `IsProtected` add five reloads (+10). `Key` also copies a computed
  pointer from scratch back to the parameter (+8). For example, release
  starts `PrintE` with `JSR Print`. The candidate saves X and A, reloads
  both, then makes the same call.
- **Each game, +17.** Nine incoming bytes add 18 bytes of stores and
  `ROOM.Load` adds a two-byte reload. In `ROOM.TileAt` the extra store of
  `y` is offset by two shorter accesses to `x`. Moving `x` to zero page
  also removes one data byte. That last saving is invisible in a comparison
  of procedure lengths alone.

This also matters during play. In the [four-enemy practice profile](practice.csv),
`Ladder` and `Walk` each cost 384 more cycles, `TileAt` costs 176 more and
`MoveEnemy` saves 192. Together they account for all **752 extra play
cycles**. `TakeItem` is back at release cost. A size-only test would miss
the cost of `TileAt`.

## 2. Arithmetic prevents placement for the entire routine

[Placement planning](../../../src/mir6502/parameter_homes/cross_call.rs#L126-L163)
asks for a view of arithmetic with helper calls made explicit.
[The planner](../../../src/mir6502/materialize/arithmetic_homes.rs#L65-L140)
checks helper contracts and requires the same helper sites in the selected
body. Release has a lowered body for comparison. The
[early allocator](../../../src/mir6502/parameter_homes/initial/ordered.rs#L104-L121)
passes the same unexpanded program as both inputs. A reduction that needs
no helper can succeed. An expansion that introduces a helper has no
matching site yet. The [admission check](../../../src/mir6502/parameter_homes/admission.rs#L130-L151)
then rejects the routine before individual objects compete for pool bytes.

| Application | Procedure | Final helpers in both builds | Code | Storage | Net |
|---|---|---|---:|---:|---:|
| TN | `Window` | MultB | +15 | +7 | +22 |
| Both games, each | `ROOM.IndexMarkers` | MultI | +18 | +3 | +21 |
| Full | `ARTWORK.DrawLogo` | MultI | +11 | +3 | +14 |
| Full | `ARTWORK.DrawEnding` | MultB twice | +17 | +3 | +20 |
| Full | `ARTWORK.TitleRobot` | MultI | +16 | +7 | +23 |
| Practice | `ARTWORK.PrepareSparks` | MultI, MultB, RShift | +27 | +9 | +36 |
| Practice | `ARTWORK.Mask` | MultI | +5 | +3 | +8 |

The helper sequences match at emission. The extra bytes are in the callers
and their storage. For example, `IndexMarkers` uses a word column and a
byte flag. Release places these at `$A0–$A2`. The candidate emits three
storage bytes and 18 longer absolute accesses. In practice `Mask` also
captures the unused `slot` parameter when the whole frame is declined.
Its cost appears only in the arithmetic row.

Counting rejection events alone gives a misleading answer. `IndexMarkers`
and practice `Mask` lack a call in the input, so the detailed
`cross-call-ineligible` event skips them. Conversely, `EndingGlyph` has an
initial arithmetic rejection but still gets homes after constant reduction.
The audit checks the initial request, the final bindings and the emitted
helper sequence together.

### Helper families

The same loss occurs without a multiply. The
[standalone probes](probe_helpers.py) keep a two-byte parameter live
across one operation in `Hold` and return `keep+1`. Both compilers
emit the same helper in each of the [20 helper cases](helper-probes.csv).
Release keeps `keep` in zero page. The scheduled build uses ordinary
memory. Two stores and two loads each grow by one byte, and the parameter
needs two bytes of storage. Each separate XEX grows by **six bytes**.

| First admission failure | Cases | Why the check stops |
|---|---:|---|
| Unqualified operation expansion | 5 | Byte and word multiplication, variable shifts in both directions and a constant right shift by five need a helper that is absent from the input. |
| Unsupported operation effects | 8 | Signed, unsigned and narrow division and remainder can invoke `Error`. [The initial effect check](../../../src/mir6502/analysis/effects.rs#L570-L593) preserves that observation. |
| Unsupported or stale helper invocation | 7 | The 32-bit operations already name their helpers. [Admission](../../../src/mir6502/parameter_homes/admission.rs#L100-L105) needs a current binding, which is still pending. |

Two controls, `w RSH 2` and `w/8`, use native instructions and have
zero size difference. The division initially reports unsupported effects
but constant reduction removes the call. These are compile-only probes.
Their bytes are separate from the application totals. They do not measure
fused quotient and remainder or specialized shift/add multiplication.

## 3. TN callers and pool pressure

Two sites fail the [input check](../../../src/mir6502/parameter_homes/calls.rs#L304-L370)
before [individual lifetimes](../../../src/mir6502/parameter_homes/cross_call.rs#L280-L304)
can excuse a dead caller value. Call positions below count from one in
the retained MIR.

- **`PopUp` → `Range`, +23.** Call 6 of 13 sees a five-byte SArgs capture.
  The frame plan works inside `Range`, which now matches release. Its
  helper binding is still deferred when the caller checks the entry.
  `spc`, `ch`, `d` and the word `item` move out of zero page (+5 storage,
  +15 wider accesses). The backward branch had a displacement of −125.
  It now needs an inverted branch and an absolute jump (+3). This is
  separate from specializing the generic copy helper.
- **`SetWin` → `DrawWinFrame`, +14.** Call 8 of 12 has no certified entry.
  [`DrawWinFrame`](../../../samples/tn/modern/TN.ACT#L267-L279) computes
  `20*winnum` using MultB. Its direct children have published inputs.
  MultB has a [deferred declaration](../../../src/mir6502/materialize/runtime.rs#L16-L31)
  at publication and the [helper contract](../../../src/mir6502/runtime_contracts.rs#L175-L193)
  requires a current binding. The caller loses `n`, `drvnum` and the word
  `panelDataOld` (+4 storage, +10 wider accesses). The earlier unknown
  write through `Sort` is recorded separately. It does not stop the walk
  at this point. Resolving the entry could still expose further conflicts.
- **`InputLine`, +4.** The conflict and reservation sets leave `$ED–$EF`.
  `curpos` takes `$ED` and `string` takes `$EE–$EF`. The one-byte
  `maxlen` needs storage and three longer accesses. In particular,
  `SavePos` reaches `Alloc`, whose homes occupy `$E2–$E5` and `$EA–$EB`.
  The [scratch reservation](../../../src/mir6502/materialize/zp.rs#L444-L467)
  for its remaining spill extends the exclusion to `$EC`. This cost may
  change if `Alloc` stops capturing its incoming argument.

The [five unresolved return-write queries](README.md#what-the-caller-gained)
are a poor priority list for this gap. Neither `Sort`, `Attrib` nor
`Travel` grew. `SetWin` stops on the entry check above.

## 4. Smaller offsets in the games

- The fourth ABI byte arrives at `$A3`. In `MACHINE.Compose`, placing
  the mask at `$A2–$A3` avoids a copy and a reload (−6). In
  `ARTWORK.EndingGlyph`, moving `phase` away from `$A3` adds a store (+2).
- In `PLAY.FlexSpring` the candidate computes the loop bound in block
  12 and compares it in block 13. Release does both in block 13. The
  [block-local remap](../../../src/mir6502/materialize/spills.rs#L1658-L1728)
  puts release spill 72 at `$E2`. The candidate keeps an absolute byte
  across the edge (+1 storage and +2 code). This also moves computation
  out of the loop, so matching release size alone could hurt execution.
- Practice `PLAY.MoveEnemy` saves two bytes. Release keeps a second
  store of the cursor at `$E7` with a `source-overlap` cleanup refusal.
  The candidate drops that temporary store and still writes the global.

## What to try first

1. **Preserve parameter elision during single-pass lowering.** Start with
   one- and two-byte inputs. Check that the actual body no longer reads
   the captured value, including indirect observations, before removing
   stores. Publish the resulting frame and scratch requirements to callers.
   Track `Ladder`, `Walk` and `TileAt` cycles as well as TN size.
2. **Plan storage across helper families.** Use the
   [shared design](../../MIR6502_BRANCH_CONDITION_STORAGE_DESIGN.md#proposed-extension-to-runtime-helpers)
   for calls introduced by lowering and calls already present in MIR.
   Start with `IndexMarkers` and the mixed multiply and shift sequence in
   `PrepareSparks`. Check division errors and wide results separately.
   Include `DrawWinFrame` because its caller needs entry facts.
3. Recheck `PopUp` and the remaining pressure cases after those changes.
   Keep the one-lowering and one-encoding checks from qualification.

## Reproduction

Use the [qualified builds and assets](README.md#verification-and-reproduction).
After `qualify_storage.py build images procedures`, run from the repository root

```sh
python3 -B docs/benchmarks/6502-branch-storage/audit_gap.py
python3 -B docs/benchmarks/6502-branch-storage/probe_helpers.py
```

The [audit driver](audit_gap.py) checks the six [image hashes](images.csv),
replays both compilers with full traces and checks every main-segment
listing byte against the XEX. Each file also has 12 bytes of headers and
RUNAD data. It attributes changes outside procedure ranges to named cells,
including spills, and uses the selected pre-emission snapshot for bindings.
The [ledger](gap.csv) lists every changed procedure or storage owner.
Parameter IDs start at zero. Helper names use MIR spelling. The fourth-byte
and scratch rows were classified by inspecting the paired instruction
sequences. Cycle figures come from the existing standalone VM runs.
