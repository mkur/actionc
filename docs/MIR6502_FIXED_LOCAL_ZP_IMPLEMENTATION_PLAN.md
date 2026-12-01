# Reserve zero-page bytes for fixed locals in MIR6502

## Reproducer

Lipsum declares five fixed locals spanning `$E0–$E7`. The two-byte
`destination` at `$E4/$E5` is assigned before the character loop and read at
the start of each character. MIR6502 assigns virtual scratch slots `zp4` and
`zp5` to those bytes. The arithmetic for a glyph row overwrites `destination`
before the next character uses it. With the VM framebuffer at `$6000`, the
ninth `Poke` targets `$013F` instead of `$7DFE` in ActionCart and Standalone.
[Lipsum renderer](../samples/benchmarks/bench/lipsum.act#L11-L24)

Verified NIR retains the local's absolute backing and object layout.
MIR6502 lowers its accesses to numeric addresses and omits the declaration
from the allocated frame. Core coloring sees absolute globals, persistent
homes, and routine fixed scratch. The fixed local is missing from its
reservation set.
[NIR local declarations](../src/nir/ir.rs#L469) ·
[MIR6502 lowering](../src/mir6502/lower.rs#L744) ·
[Scratch allocator](../src/mir6502/materialize/zp.rs#L419)

## Slice 1 — carry and enforce the reservation

1. In MIR6502 lowering, record the physical ZP bytes occupied by
   `NirLocalBacking::Absolute` declarations using their typed storage extent.
   Keep this inventory separate from compiler fixed scratch and ordinary frame
   slots. Use the complete byte span, including both bytes of words and pointer
   cells. Apply 16-bit address arithmetic before projecting to ZP. For example,
   a word at `$00FF` occupies `$FF` in ZP and `$0100` outside it. Deduplicate
   coincident source declarations and preserve their address semantics.
2. Share the union of fixed-local and absolute-global declaration bytes
   across the linked MIR program. A fixed local can remain live while a callee
   runs, so that callee's compiler-selected storage must also avoid the bytes.
   Carry the inventory through MIR cloning and home-selection replay. Preserve
   its coverage if an inlined routine contributes fixed storage to a caller.
   Keep routine-local fixed scratch and ABI reservations subject to their
   existing rules.
3. Use the shared declaration set in core coloring, scratch displacement
   predictions, the late byte-spill and induction-spill paths, and named
   parameter and local home selection, including persistent homes. Feed the
   set into initial and resumed materialization before assigning physical
   bytes. Preserve the existing direct-memory observations in home selection.
   If a pool fills, keep optional homes inline or spills in ordinary storage.
   If required scratch has no legal placement, use the existing allocation
   diagnostic.
4. At the MIR verification boundaries, check all lanes of selected virtual
   allocations and compiler-selected parameter and local homes against the
   declaration set. Diagnose the routine, allocation or home, and conflicting
   byte. Scratch-sharing permissions apply only to compiler-owned storage.
   Add focused tests for a fixed byte, both lanes of a fixed word and pointer,
   a span crossing `$00FF`, overlapping source declarations, a caller's
   fixed local held across a scratch-using callee, and an exhausted pool.
   Include a verifier test that injects an overlap into a selected allocation.

[MIR frame](../src/mir6502/ir.rs#L403) ·
[Late spills](../src/mir6502/materialize/spills.rs#L1661) ·
[Home selection](../src/mir6502/parameter_homes/zero_page.rs#L93) ·
[MIR verifier](../src/mir6502/verify.rs#L766)

## Slice 2 — verify Lipsum in both runtimes

1. Add a focused VM regression for the existing Lipsum renderer in ActionCart
   and Standalone. Seed `SAVMSC` to `$6000` and control the screen setup in the
   harness. Run the original kernel through at least two characters and check
   each framebuffer write in order. With the original string and starting row,
   explicitly check the ninth `Poke` at `$7DFE`. Require the pre-fix compiler to
   fail on the bad write and the fixed compiler to return normally with a
   balanced stack and correct glyph bytes.
2. Run the isolated full Lipsum render and check all 7,680 writes against
   `screen + line * 320 + column + glyphRow * 40` and the selected charset
   bytes. Inspect final MIR for unchanged source addresses and no compiler
   allocation over `$E0–$E7`. Exercise core materialization with source-home
   selection disabled and the normal optimized configuration. Record available
   scratch and any fallback placements. Update the ZP home design with the
   fixed-declaration rule.

[VM home regressions](../tools/vm-runtime-tests/tests/home_admission.rs) ·
[Private ZP home design](MIR6502_PRIVATE_ZP_HOME_PLACEMENT.md)

## Validation

Run the new unit and VM cases and the existing controls for affected home
placement and replay. The `fixed_local_zp` test prefix is proposed.

```sh
cargo test --lib fixed_local_zp
cargo test --lib materialization_allocates_virtual_zero_page_slots
cargo test --lib later_trials_keep_the_exact_selected_input_and_executable
cargo test --test mir6502_parameter_homes --test mir6502_cross_call_homes
cargo test --manifest-path tools/vm-runtime-tests/Cargo.toml --test home_admission
```

The initial qualification used the isolated renderer because
`BENCH.FLAMES_POINTER.Run` failed `byte-store-consumer` validation. The full
benchmark suite now builds in both runtimes after index selection was fixed
to preserve evaluation order across volatile accesses. Computed `Peek`/`Poke`
range proofs and row-address strength reduction are separate changes.

## Qualification

The VM regression observes all 7,680 framebuffer writes and checks the address
and glyph byte of each one. The ninth write reaches `$7DFE` and the renderer
returns with a balanced stack. The checks pass in ActionCart and Standalone
with source-home selection enabled and disabled.

The selected MIR for the sample with its screen setup present uses six scratch
bytes at `$E8–$ED` in both runtimes. `$EE/$EF` remain free in the scratch pool.
`destination` still uses `$E4/$E5`. The renderer's parameter captures and
remaining ordinary spills stay in inline storage.

The fixed-local, parameter-home and zero-page unit groups passed. The two
home-placement integration targets passed all 38 tests, including the MADS
listing and relocation check with LF and CRLF input. The VM home-admission
target passed all 18 tests.

## Apply storage ownership to Lipsum

`Run` is the only caller of `WriteGraphics8` and passes the same counted
string literal on every iteration. The compiler places that literal.
`WriteGraphics8` never reassigns `text` or exposes the address of its
parameter cell. The proposed optimization is to propagate the literal's
symbolic address. Then `text(0)` reads the length byte at the label, and
`text(textIndex)` reads the indexed byte from the same object. There is
no live text-pointer home to preserve across the glyph read or screen write.
The fixed locals at `$E0–$E7` retain their declared addresses.
[Renderer and caller](../samples/benchmarks/bench/lipsum.act#L11-L32) ·
[Parameter home decision](MIR6502_PARAMETER_HOME_SELECTION_DESIGN.md#decision) ·
[Static address propagation plan](NIR_STATIC_ADDRESS_PARAMETER_PROPAGATION_PLAN.md)
