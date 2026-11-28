# KALSCOPE zero-page homes

With the default CARD formatter, optimized MIR6502 places eight locals from `InitGr8`, `GetParam` and `Kal3` in zero page (ZP). Their lifetimes reuse seven physical bytes on both ActionCart and standalone. The nine routines in `KALSCOPE.DEM` declare 7 parameters and 16 locals. The 3 inline parameters and 3 inline locals occupy **10 load-image bytes**. Four parameters use only the calling convention, and five local aliases share existing storage. [KALSCOPE source](../../../samples/toolkit/modern/KALSCOPE.DEM) · [Default address inventory for both runtimes](homes.csv)

## Placement by routine

The byte column counts inline storage allocated to the named parameters and locals. The last column gives the physical range used by compiler-assigned temporary slots in the final layout. Runtime-provider internals are outside this inventory.

| Routine | Inline parameters and locals | Aliases | Distinct inline bytes | Temporary ZP slots |
| --- | --- | --- | ---: | --- |
| `InitP` | — | — | 0 | — |
| `InitGr8` | `low`, `high`, `K32` | `next` overlays local `low` and `high` | 4 | 11 at `$E5–$EF` |
| `Plot8` | — | — | 0 | 2 at `$E0–$E1` |
| `Erase8` | — | — | 0 | 2 at `$E0–$E1` |
| `GenP` | — | `x`, `y` are the high bytes of globals `aX`, `aY` | 0 | 4 at `$E0–$E3` |
| `GenE` | — | `x`, `y` are the high bytes of globals `xA`, `yA` | 0 | 4 at `$E0–$E3` |
| `GetParam` | Parameters `param`, `cur`, `initial` | — | 6 | 4 at `$E2–$E5` |
| `Params` | — | — | 0 | — |
| `Kal3` | — | — | 0 | — |
| **Total** | **3 parameters, 3 locals** | **5 locals** | **10** | **27 slots reusing 16 physical bytes** |

`InitGr8` has four one-byte spills in ordinary memory, at `$52C7–$52CA` on cart and `$52D9–$52DC` on standalone. The middle two, `spill92` and `spill93`, hold `ystart` across the multiply in `next=ystart + 111*K32`. [Display-list calculation](../../../samples/toolkit/modern/KALSCOPE.DEM#L136)

## Source-fixed zero page

The global storage map gives **12 distinct ZP bytes** for the following source declarations on each runtime. The global names `low` and `high` refer to the screen pointer. `InitGr8` declares its own `low` and `high` in ordinary memory. [Global declarations](../../../samples/toolkit/modern/KALSCOPE.DEM#L27-L57) · [Local overlay](../../../samples/toolkit/modern/KALSCOPE.DEM#L97-L103)

| ZP address | Source names | Use |
| --- | --- | --- |
| `$4D` | `ATRACT` | Reset the attract-mode counter |
| `$69–$6A` | `RAMTOP` | Read the source's word view when computing screen placement |
| `$A0–$A1` | `plotArgX`, `plotArgY` | Capture incoming A and X at both pixel entries |
| `$CB–$CC` | `line`, also `low` and `high` | Screen-line pointer for indirect pixel reads and writes |
| `$D6–$DA` | `x0`, `y0`, `x1`, `y1`, `t` | Scaled coordinates and byte index |

The emitted code also uses fixed ABI and helper scratch. For example, `GetParam` uses the `SArgs` entry helper to copy six incoming parameter bytes into its contiguous inline frame.

## Home placement across calls

The cross-call trace distinguishes an unreviewed call entry from an unknown return footprint. An unreviewed entry stops placement for the routine. For reviewed SYS CIO entries, the allocator checks which individual values need to survive the call. The `cross-call-footprint` event identifies calls that exclude the entire SArgs home pool. [Call admission](../../../src/mir6502/parameter_homes/calls.rs) · [Runtime contracts](../../MIR6502_RUNTIME_LIBRARY_CONTRACT_COVERAGE.md)

Atari's 400/800 memory map assigns upper ZP to language or cartridge use and reserves `$D4–$FF` for the floating-point package when invoked. Its handler-writing rules require a nonresident device handler to save and restore any ZP scratch it borrows. The Action! wrapper has its own effects on both runtimes. For `Graphics(17)`, it writes the screen mode `$11` to `$A4` and the derived access byte `$0C` to `$A3` before opening `S:`. The allocator reserves the wrapper workspace and checks each source value’s lifetime across the handler. [Atari memory map, Appendix D](https://www.atarimania.com/documents/Atari-Disk-Operating-System-Reference-Manual-Rev-1-Preliminary.pdf) · [Atari OS User's Manual, pp. 128–129](https://device.report/m/5cbf9c3856103f9dfc18c7849fd19f42c402104cba8a2228e7c78b50540e9869) · [Cartridge wrapper](../../../src/callee6502/sys_graphics.rs#L92-L100) · [Standalone wrapper](../../../corpora/action-runtime/extracted/SYSGR.ACT#L18-L20)

| Routine | Call reported | Placement consequence |
| --- | --- | --- |
| `InitGr8` | `Graphics(17)`, first of 5 calls, unknown returning writes | `dl` is first assigned after `Graphics`, both `SetColor` calls and `Zero`. Its lifetime across the later `MultI` passes the placement check. The allocator places `i` at `$E0`, `j` at `$E1–$E2` and `dl` at `$E3–$E4` on both runtimes. [Source](../../../samples/toolkit/modern/KALSCOPE.DEM#L108-L143) |
| `GetParam` | `PrintC(cur^)` and `PrintCE(initial^)` exclude `$E0–$EF` with the default formatter. | All three pointer parameters occupy the six-byte inline SArgs frame. `resultC` starts at the return from `InputC()` and takes `$E0–$E1`. [Source](../../../samples/toolkit/modern/KALSCOPE.DEM#L268-L297) |
| `Kal3` | `s` and `i` stay live across `GenP` | The allocator places `init` and `c` at `$E0` and `$E1`, `s` at `$E4`, and `i` at `$E5–$E6`. `GenP` and `Plot8` use `$E0–$E3` for their own temporaries. [Source](../../../samples/toolkit/modern/KALSCOPE.DEM#L328-L353) |

KALSCOPE declares the default exiting error vector in its root source. On both runtimes, the counted-string output calls and `InputC()` preserve the SArgs pool across a return. `InputC()` reads a record into the counted buffer at `$0550` and reloads its pointer for the decimal parser after status handling. By default, `PrintC(cur^)` and `PrintCE(initial^)` convert a CARD with IFP and FASC. Those calls rule out every byte in the `$E0–$EF` SArgs pool because the formatter's workspace covers `$D4–$FF`. [Error dispatch](../../ATARI_RUNTIME_ERRORS.md#verified-legacy-contract) · [Numeric input](../../../src/callee6502/sys_numeric_input.rs) · [FPP workspace audit](../../Action_2027/ATARI_FPP_ORACLE.md#sys-integer-string-formatting)

The word `next` shares both bytes with `low` and `high`. The allocator keeps these bytes adjacent in ordinary memory. The verifier checks accesses through `next` against its declared word width, so the other three locals can use ZP. [Alias declaration](../../../samples/toolkit/modern/KALSCOPE.DEM#L101) · [Address control](../../../src/mir6502/analysis/storage_ownership/source_objects.rs) · [Local-width check](../../../src/mir6502/verify.rs)

MIR6502 automatically omits all four inline `x` and `y` bytes from `Plot8` and `Erase8`. It decodes each entry's `STA $A0` and `STX $A1`, checks that the rest of the routine leaves the frame unexposed, and checks the original slot addresses against the final layouts. Both entries still receive `x` in A and `y` in X and store them in `$A0/$A1`. [Pixel entries](../../../samples/toolkit/modern/KALSCOPE.DEM#L171-L196) · [Parameter-home elision](../../../src/mir6502/parameter_homes/abi_only.rs)

The acyclic call analysis composes the two register stores with the native
pixel code. The paired row tables establish an ordinary program pointer for
the indirect write. Together these facts let `Kal3` keep `s` and `i` in zero
page across `GenP`, saving three inline bytes and ten instruction bytes.
[Write and home proofs](../../MIR6502_UNEXPOSED_OBJECT_STORAGE_DESIGN.md#ordinary-pointer-writes-across-calls)

The trace reports `no candidate source objects` for `GenP`, `GenE` and `Params`. The generators' coordinate aliases have no independent frame storage, and `Params` has no parameters or locals.

## Experimental CARD formatter

`actionc --mode mir6502 --integer-card-output` selects a compiler-owned
formatter for `PrintC` and `PrintCE`. It converts the value with 6502 decimal
arithmetic, restores binary mode, and sends the counted digits through SYS
CIO. It links when selected code references either entry. The returning path
preserves the SArgs home pool subject to the selected error handler’s writes.
With this option, the six-byte `GetParam` SArgs frame occupies `$E0–$E5` on
both runtimes. The pairs start at `$E0` for `param`, `$E2` for `cur` and
`$E4` for `initial`. `resultC` occupies `$E6–$E7`. Moving the frame saves
52 bytes on both runtimes compared with the integer formatter and inline
frame. The resulting standalone XEX is one byte larger than the default.

The boundary fixture runs 21 CARD conversions plus their separators and
line endings. VM cycles are measured from entry until the fixture signals
completion. The KALSCOPE columns cover the complete XEX on each runtime.
[VM fixture](../../../fixtures/runtime/card_output_boundaries.act)

| Runtime | Boundary fixture XEX, default → integer | Boundary fixture cycles, default → integer | KALSCOPE XEX, default → integer |
| --- | ---: | ---: | ---: |
| ActionCart | 222 → 332 bytes | 27,524 → 23,311 | 3,101 → 3,159 bytes |
| Standalone | 466 → 537 bytes | 27,167 → 23,017 | 4,022 → 4,023 bytes |

```sh
cargo test --manifest-path tools/vm-runtime-tests/Cargo.toml --locked --lib \
  integer_card_output_matches_rom_at_decimal_boundaries -- --nocapture
```

## Full-sample VM regression

The VM regression runs the original demo from its entry on ActionCart and standalone. It checks every byte of the 4 KiB framebuffer at the first `GenE` entry and after it returns, along with all 129 row addresses and 256 shift-table values. A host reference computes the pixels set by the initial plotting loop and cleared by the first erase. The test then checks that the joystick increases and decreases persistence by exactly one point in separate iterations. The headless CIO bridge opens the keyboard channel as queued input. The test stops before the demo reads that channel. [Full-sample VM test](../../../tools/vm-runtime-tests/tests/kalscope.rs)

```sh
cargo test --manifest-path tools/vm-runtime-tests/Cargo.toml --locked --test kalscope
```

## Reproducing the default measurements

The source selects origin `$5000`. The cart XEX is **3,101 bytes**, SHA-256 `d6e7702e7902e1f7647e9172dbc275316104106513d5a3669d7170d5da22aa04`. Standalone is **4,022 bytes**, SHA-256 `21699f1af675f7c9f38ca699613430b866c46c3e92df5f5d22c0a180c38afc36`. Each image saves 114 bytes over the inline baseline.

Run from the repository root using a fresh trace directory for each runtime.

```sh
cargo build --locked --bin actionc-emit
out=$(mktemp -d)
src=samples/toolkit/modern/KALSCOPE.DEM
emit() {
  target/debug/actionc-emit --profile modern --backend mir6502 --runtime "$rt" "$@" "$src"
}
for rt in cart standalone; do
  emit --emit-map --trace-mir6502 "$out/$rt.trace" --trace-max-bytes 50000000 > "$out/$rt.map"
  emit --emit-optimized-nir > "$out/$rt.nir"
  emit --emit-listing > "$out/$rt.asm"
  emit --emit-load > "$out/$rt.xex"
done
```

For each completed trace, `manifest.json` identifies the `final_layout` event in `events.jsonl`. Join its `storage_symbols` to the optimized NIR parameters and locals by routine, role and name. Resolve global aliases through their NIR base and offset. The `abi-only-parameter-home-result` event records the accepted pixel parameter elision. In the CSV, `layout_bytes` is the declared width and `home_bytes` is the additional storage the declaration occupies. The `final-home` events for `virtual-zp` and `spill` give the physical addresses of compiler temporaries.
