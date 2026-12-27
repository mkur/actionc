# MIR6502 direct word-result stores

25 December 2026 · [Audit](../../../benchmarks/6502-word-results/README.md)
· [Control sizes](../../../benchmarks/6502-word-results/sizes.csv)

**Implemented.** The [compiler qualification](../../../benchmarks/6502-word-results/qualification.md)
explains the final pass order, address and shift exclusions, and measured
changes in the 30 linked images.

**Forward the word into its final destination when both private result
bytes die at the copy.** Extend the existing post-home fixed point.
Keep the older constant-update and committed-store rules available.
Use one optimized configuration switch under peepholes, with the old
output available as the disabled control. No front-end, NIR, ABI,
register-allocation or emitter change is needed.

## 1. Forward addition and subtraction

* Work in [staged forwarding](../../../../src/mir6502/materialize/peepholes.rs)
  and its [existing driver](../../../../src/mir6502/materialize.rs). Once A holds
  the low result, match eight contiguous operations in one block.
  Require a store to a private low byte, high input load, high arithmetic
  with the incoming carry, private high store, then two matching reloads
  and direct stores to consecutive low and high destination bytes.
* Keep the low producer, the high inputs, carry and operand order intact.
  Replace the eight operations with the original low destination store,
  high load, high arithmetic and high destination store. The high result
  sets N/Z in binary mode. Retain the same A, X, Y, C and V on exit.
* Admit immediate and ordinary direct high inputs. Check both reads
  against the earlier destination write and the removed low store.
  Require ordinary writable destination lanes. Support mixed private
  spill and ZP bytes. Prove non-overlap using storage identity and
  resolved aliases, including ZP assignments. Reject ambiguous placement,
  observable memory accesses, barriers and malformed offsets.
* Use the [structural proof](../../../../src/mir6502/rewrite/posthome.rs) for
  dependencies and dead definitions. Retain the original value of the
  high temporary when it supplies an input. Use the existing rewrite
  driver for competing plans and fused-compare updates. Add no new
  emission or placement trial.
* Exercise arithmetic, immediate and in-place high inputs, partial and
  cross-block uses, loop backedges, high operand aliases, fixed storage,
  volatile access, disabled selection and mixed homes. Capture an
  arithmetic-only build for comparison with the full rule.

## 2. Share the proof with bitwise results and doubling

* Extend the same tail to bytewise AND, OR and XOR with no arithmetic
  carry input. Preserve the old carry and overflow flags. Include
  doubling when low ASL feeds high ADC of the high input with itself.
  Keep memory shift chains and helper returns out of scope.
* Check either result byte remaining live, high reads of the old
  destination, and interference from other operations. Exercise the
  actual plan and linked code. Check both the old and new store rules.
  Compare with slice 1, especially KALSCOPE's XORs and the relocation
  of Lander's cartridge blitter.

## 3. Qualify compiler output and enable the rule

* Run focused library, integration and execution tests with both
  runtimes. Cover carry, borrow, full word results, neighboring bytes,
  flag consumers, rejection cases and exact rollback with selection off.
  Broaden to the affected MIR6502 suites. Check listing reassembly,
  relocation and LF/CRLF handling.
* Recompile the [30 images](../../../benchmarks/6502-constant-scaling/images.csv).
  Compare with the [pre-change hashes](../../../benchmarks/6502-register-value-reuse/fused-compare-repair.csv).
  Account for missed sites, follow-on edits and every size increase.
  Repeat the [VM](../../../benchmarks/6502-word-results/replay.py) and
  [py65](../../../benchmarks/6502-word-results/demos.py) checks on linked
  compiler output including a second origin. Distinguish instruction
  savings from branch page costs. Investigate every slowdown, including
  Lander at `$3000`. Keep alignment decisions separate from legality.
* Enable the qualified set in the optimized profile for both runtimes.
  Publish results and any limitations alongside the original audit.
