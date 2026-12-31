# Implementation plan for direct Action parameter captures

31 December 2026 · Private `callee-first` selector · Standalone MIR6502 `-O2`
· [Results](benchmarks/6502-direct-capture/README.md)
· [Starting measurements](benchmarks/6502-helper-storage/README.md)
· [Capture audit](benchmarks/6502-branch-storage/RELEASE_GAP.md#1-capturing-arguments-that-release-can-discard)

Keep the ABI argument stream intact. Remove a private parameter cell when
the lowered body already uses the incoming value without reading that cell.
Release saves 68 bytes in TN and a net 17 bytes in each Mr. Robot build
from differences associated with captures. These figures are opportunities.
A placement can change nearby code, spill locations and branch distances.

## 1. Identify eligible captures

Before allocation, identify compiler-owned direct Action frames with one
or two bytes in total. Check the original layout, scalar widths, address
control and ABI. Exclude handoffs, machine entries, exposed or initialized
cells, shared lanes and SArgs. Use stable parameter IDs. A typed load
alone cannot tell us whether lowering will need a cell.

Share the [existing write-only analysis](../src/mir6502/materialize/abi.rs)
and require the actual ordered prologue and a complete scan of the lowered
body, including terminal uses. First observe decisions without changing
placement. Check single bytes, words, pairs, overwrites, later reads,
address exposure, calls and opaque effects.

## 2. Remove proven redundant stores

Compile once with safe storage available. After register forwarding and
before publishing the routine, remove only proven private stores. Preserve
operand evaluation, all remaining captures, argument order, signature and
result lanes. A word qualifies as a whole. Use the existing absent binding
for a bound parameter and retain the normal cleanup for ordinary frames.
Leave an uncertain home in place. Check partial frames and the actual
code generated for forwarding wrappers, pointer values and comparisons.

## 3. Publish the installed frame

Keep the recorded assignment and physical frame in agreement. Release
only reservations owned solely by a removed cell. Account for retained
scratch, spills, descendants and source-owned bytes before callers use
the remaining space. Keep the final binding, lifetime and physical checks.
Test caller reuse, real conflicts, mixed frames, fresh lowering, late edits
and recovery. No second lowering, linked trial or new optimizer switch.

## 4. Qualify and decide

Compare release (`a33860a2`), the scheduled control (`28c3f18e`) and the
candidate on the same standalone TN, full Mr. Robot and practice inputs.
Reconcile code and storage, inspect remaining blockers and compare panel,
copy, play, draw and four-enemy procedure cycles. Check the unchanged
selector and other goals. Record six warmed, alternating compiler timing
pairs per comparison and single-pass work counts. Require matching VM
state and no recovery on normal workloads.

Commit each slice after focused checks. Leave NIR, the runtime, public
defaults, helper selection, pool and spill policy unchanged.
