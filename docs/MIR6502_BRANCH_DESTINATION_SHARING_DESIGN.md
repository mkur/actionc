# MIR6502 local branch destination sharing

Implemented · 26 December 2026 · Atari 6502 · Cartridge and standalone
· [Release results](benchmarks/6502-branch-destinations/release/README.md)
· [Branch audit](benchmarks/6502-branch-destinations/README.md)
· [Implementation plan](archive/implementation-plans/mir6502/MIR6502_BRANCH_DESTINATION_SHARING_IMPLEMENTATION_PLAN.md)
· [Outlining](MIR6502_GENERALIZED_OUTLINING_DESIGN.md)
· [Loop layout](MIR6502_LOOP_LAYOUT_DESIGN.md)

**Under `-Os`, a conditional branch can reach a retained jump to
the same MIR block in the same routine.** Each replacement removes
three bytes. The [production selector](../src/mir6502/branch_sharing.rs)
removed 58 jumps across 16 of 62 images. It saved 18 bytes in TN,
15 in TNDBG and 12 in MrRobot on each runtime.

## Scope and machine semantics

Require optimized MIR6502, peepholes enabled and the size goal. Leave
the default, `-O2`, `-O3` and other backends unchanged. MIR6502 chooses
the physical transfer. The verified MIR, logical successors, condition
producer, register and flag dependencies, ABI and stack depth stay
unchanged. Emission binds labels and resolves fixups. No new IR form,
source annotation, helper or user option is needed.

Use the [single-condition emission](../src/mir6502/emit.rs#L4624) for a
flag test or fused comparison. Let `B` denote the **emitted** branch,
`!B` its [exact inverse](../src/mir6502/emit.rs#L4876), and `J(T)` the
address of another retained `JMP T`. In the control, `+3` skips exactly
one three-byte jump. Read each sequence from left to right.

| Control terminator | Remove | Replacement | When B is true | When B is false |
|---|---|---|---|---|
| `B +3` · `JMP A` | Only jump | `!B J(A)` | Fall through | A |
| `B +3` · `JMP A` · `JMP C` | Second jump | `B J(C)` · `JMP A` | C | A |
| `B +3` · `JMP A` · `JMP C` | First jump | `!B J(A)` · `JMP C` | C | A |

For five bytes, require the skip to reach the next physical block and
the corresponding MIR successor. For eight, the skip must enter the
second jump. Both jumps belong to the same terminator. Remove at most
one. A two-byte branch followed by a separate jump block is outside
this design. Also exclude multi-flag tests, embedded operation branches,
calls, tail calls, indirect jumps and return substitutions.

## Identity and safe entry

Use the winning image's [block and terminator spans](../src/mir6502/preparation.rs#L95).
Identify a jump by routine ID, block ID and original outgoing edge.
Preserve that identity when the other arm disappears. Require empty
edge arguments and the same typed destination block for the removed
and retained jumps. Check each absolute opcode and its unique unbiased
`Word16` relocation to that block's entry. Address equality alone is
insufficient.

Allow a retained jump at the end of an ordinary unconditional transfer
or in an ordinary single-condition terminator. Enter **at the jump
opcode** through a private, collision-free label. All 58 selected targets
were inside blocks. Entering at the block label could repeat stores or
tests. The new path executes exactly one unconditional jump.

Reject entries into a removed instruction or an operand, except the
original internal skip to a second jump being removed. Preserve every
other incoming edge, callable entry and address observation. Exclude
machine blocks and [protected outline spans](../src/mir6502/outline/sharing.rs#L372)
from both ends of a rewrite. Assembly elsewhere in the routine is
compatible when its bytes, references and entry guarantees remain valid.
Decline unresolved cases. In MrRobot, a farther eligible jump preserves
the shared ending that contains the closest one.

## Selection and reach

Start from the [selected image after outlining](../src/mir6502/mod.rs#L734)
and before loop rotation. Ordinary direct relaxation, including a
[forward branch enabled by its own shortening](../src/mir6502/emit.rs#L611),
takes precedence. Keep sharing independent of whether outlining found
a profitable group.

1. Index qualifying jumps by routine and destination. Visit five-byte
   sources first, then second arms of eight-byte sources, then remaining
   first arms. Use original instruction order within each class.
2. Skip a deletion if the jump is pinned or the source already lost an
   arm. Choose targets outside the source terminator that will survive.
   Project earlier deletions and this candidate's three-byte deletion.
   Prefer the original successor if it becomes directly reachable.
   Require `−128 ≤ jump_pc − (branch_pc + 2) ≤ 127`. A forward target
   moves three bytes closer when the deleted jump lies between them.
3. Prefer an unconditional terminator or an already pinned jump. Break
   ties by smallest absolute displacement, then original position.
   Pin the chosen instruction immediately. Several branches may share
   it. A pinned arm can never be deleted, but its sibling can.

In [TN's Handle](benchmarks/6502-branch-destinations/README.md#why-include-both-arms),
one branch pins the first jump of a two-jump terminator. That terminator
then sends its taken path to another retained jump and drops its second
arm. Pinning the entire terminator would lose three bytes.

## Linked acceptance and rollback

Freeze one group of bindings. An empty group costs no emission. Allow
at most one additional grouped finalization, with normal layout and
branch relaxation. Never retry per site, search subsets or restart
placement. Bind from stable edge identities in each layout. Projected
PCs are for pricing only. Reject the trial if relaxation invalidates
a binding or a protected entry.

Verify both successor paths, final signed displacements, unique
`Relative8` fixups to the retained opcodes and their original `Word16`
destinations. Account for all changed bytes and relocations. Preserve
unrelated instructions, signatures, RUNAD identity and physical homes
apart from the permitted slide of deferred storage. Retain the winning
[placement and cleanup evidence](../src/mir6502/outline.rs#L502) for
size-changing replay even when no outline was selected. Recheck active
[outline bindings](../src/mir6502/outline.rs#L768). Require a strictly
smaller XEX and a known, nonincreasing occupied end. On failure retain
the complete control image and its diagnostics.

[Loop layout](../src/mir6502/loop_layout.rs#L264) prices the winning
image. Account for the actual branch path, jump and taken page penalty.
Decline a rotation whose effects on a shared transfer cannot be priced.
Rebind and validate the same choices after any permutation. A failed
rotation keeps the pre-rotation winner.

## Qualification and limits

Check both polarities, signed boundaries, mutual candidates, multiple
users, pinned siblings, interior entries, stale fixups and rollback.
Compare linked images at two origins, LF and CRLF listings, both Atari
runtimes and disabled controls. Exercise both paths with all flag
combinations. Track image sizes, TN workloads and additional emission
probes. The [audit](benchmarks/6502-branch-destinations/README.md#cycles-and-verification)
found a one- or two-cycle cost on the redirected five-byte path and a
one- or two-cycle saving on the former skip path.

Defer sharing or bypassing outlined returns, including TN's
`Fnamecmp`. Those six additional bytes require a separate change to
the proof that each outlined redirect survives.
