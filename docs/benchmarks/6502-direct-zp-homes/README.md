# Direct indexed access through zero-page pointer homes

> **Historical evidence.** See the [follow-up results](../6502-direct-zp-qualification/README.md) and
> the [MIR6502 release assessment](../6502-release-quality/README.md).

25 December 2026 · MIR6502 at `cd46f259` · [32 images](images.csv) · [Copy sites](sites.csv) · [VM timings](timings.csv) · [Compiler work](work.csv)

**Extend the existing direct-home pass.** The allocator already placed
the useful pointers in adjacent zero-page bytes. Two store patterns can
save 16 bytes in Boing and 24 in KALSCOPE under the existing scratch
privacy check. The larger gain in TN requires proving which uses belong
to a particular scratch definition. The experiment saved **43 bytes**
within individual blocks and **83 bytes** when it followed one branch.

These are linked measurements from a [disposable compiler](probe.patch).
The relaxed scratch check measures opportunity. It is insufficient as a
production safety proof. The maintained compiler and samples are unchanged.

## Linked results

The table gives XEX bytes saved relative to the current compiler, including
the [recent address helpers](../6502-address-outlining/README.md) under
`-Os`. Each column starts from the same baseline. The first two experiments
isolate different causes. The last two combine changes.

| Program | Baseline `-Os`, cart / standalone | Stores with private scratch | Existing patterns with relaxed scope | All same-block | Include one branch | Final `-Os`, cart / standalone |
|---|---:|---:|---:|---:|---:|---:|
| TN | 9,218 / 9,232 | 0 | 16 | 43 | **83** | 9,135 / 9,149 |
| TNDBG | 12,064 / 12,078 | 0 | 16 | 43 | **83** | 11,981 / 11,995 |
| KALSCOPE | 3,016 / 3,859 | 24 | 0 | 24 | **24** | 2,992 / 3,835 |
| Boing | 6,223 / 6,876 | 16 | 0 | 16 | **16** | 6,207 / 6,860 |
| Mr. Robot practice | 11,708 / 11,974 | 0 | 8 | 8 | **16** | 11,692 / 11,958 |
| ALLOCATE fixture | 827 / 1,313 | 0 | 0 | 16 / 0 | **16 / 0** | 811 / 1,313 |

The broadest trial produced the same per-image savings under `-O2` and
`-O3` relative to their own controls. The other 21 XEX files stayed
byte-identical for each goal. Across 32 size builds, 56 of 82 complete
copies disappeared. That accounts for 448 bytes. Four shorter branches
saved another 12. The 460-byte sum counts the same library routines in
multiple builds. Each TN or TNDBG user gains **83 bytes of copy space**.
At origin `$2C00`, TN's buffer moves from `$5AD6` to `$5A83` on cartridge
and from `$5AE4` to `$5A91` standalone.

The [census](measure.py) counts contiguous zero-page
`LDA / STA / LDA / STA` sequences in procedures. The source addresses
must be adjacent and the destination must be `$AA/$AB`, `$AC/$AD` or
`$AE/$AF`. It includes ABI lanes and values that turn out to be arithmetic
operands. It excludes partial, interleaved or register-fed setups. For
example, TN's `Instr` supplies the high byte from X. The physical match
alone says nothing about who owns the bytes or how many uses they have.

## Why the compiler keeps the copies

[Pointer retention](../../../src/mir6502/materialize/pointer_retention.rs#L317)
already runs after placement. [Its direct selector](../../../src/mir6502/materialize/pointer_retention/direct.rs#L22)
resolves both lanes of one parameter or local, checks the physical map and
recognizes particular uses of `$AC/$AD`. It tests two different properties.

1. **Can any other code observe the scratch writes?** The
   [ownership analysis](../../../src/mir6502/analysis/storage_ownership.rs#L119)
   starts each block without a local definition. A read of a pair prepared
   in a predecessor can therefore mark the lane as incoming for the
   routine. The [read inventory](../../../src/mir6502/late_cleanup/mod.rs#L213)
   then records fixed-lane reads. The direct selector asks whether either
   byte is read anywhere in the program, with an exception for a
   [complete same-block overwrite](../../../src/mir6502/materialize/pointer_retention/direct.rs#L262).
   Mr. Robot makes this visible. The recorded readers are in `Label`.
   They prevent removal of the final setup in `Compose`, even though the
   earlier copies have qualifying overwrites.
2. **Does this particular definition have another use?** The
   [liveness test](../../../src/mir6502/rewrite/context.rs#L874)
   checks both bytes after the matched access. It correctly rejects a
   rewrite of the first load if a later store or a successor still needs
   that pair. The matcher must account for the complete use sequence.

### TN in detail

In [Range](../../../samples/tn/modern/LIB.ACT#L779), the compiler has
already selected `s` at `$EA/$EB` and `c` at `$ED/$EE`. It uses `c`
directly for the bounds checks. For the length read at `$354C` on
cartridge it emits the following sequence.

```asm
LDA $EA
STA $AC
LDA $EB
STA $AD
LDY #0
LDA ($AC),Y
```

The trial keeps `LDY #0` and uses `LDA ($EA),Y`. The same address, Y,
load result and flags reach the following instruction. Each executed
four-instruction setup costs eight bytes and 12 CPU cycles. The following
table accounts for all eleven copies in each TN image.

| Routine | Copies | What the MIR and linked trials show |
|---|---:|---|
| `Range` | 4 | The length read leaves both lanes dead. The loop's first key read shares its pair with the other key on one branch. The two updates each need the load, add or subtract, and final store redirected together. |
| `InputLine` | 2 | The final length store already matches. The character store computes Y from `curpos+1` and reloads the payload first. Keep both computations. |
| `Print`, `PrintFname` | 2 | A length check and the guarded character read share one setup per loop. The pair dies before the call to `Putchar`. |
| `Convert` | 2 | Each loop tests a byte and reads it again on the path into `Ascii`. Preserve both data reads and their order. |
| `Pull` | 1 | The source is a temporary zero-page allocation. It fails the named object test. Leave it for a separate temporary-lifetime proof. |

The five same-block changes save 40 instruction bytes. In `Range`, the
retry branch now reaches the loop directly, replacing a branch around a
three-byte jump. The five additional setups across edges bring the total
to 83. `Range` alone shrinks from 160 to 125 bytes. The two new groups of
global pointer helpers continue to serve their original callers.

### Other programs and the remaining cases

* [Boing's floating-point routine](../../../embedded/modules/atari/real.act#L105)
  stores zero through a pointer with Y already available or loaded from
  a local. [KALSCOPE](../../../samples/toolkit/modern/KALSCOPE.DEM) has
  three `InitGr8` stores with an intervening `AND #$FF`. The trial keeps
  the mask and removes only the pointer setup. Both programs already pass
  the existing privacy check.
* [Mr. Robot](../../../samples/mr-robot/machine.act#L143) saves eight bytes
  in `Compose` and another eight in the guarded read in `Label`. The
  initial scan missed `Label` because its pointer starts at `$A1`.
* The [ALLOCATE fixture](../../../fixtures/runtime/allocate_word_load_sharing.act)
  contains ten complete copies per runtime. The two useful sites in
  cartridge `Alloc` are the two-lane size comparison and a word read
  feeding addition. The latter stages a result lane in `$AE`. Standalone
  includes `ACTION.RUNTIME.RESIDENT::PrintF` with a machine operand covering
  13 bytes at `$A3–$AF`. The experiment keeps that observation. Determine
  which invocation actually consumes those bytes before changing either
  runtime's treatment. The remaining cases include multiple successors,
  two different pointer pairs, and a count copied as data.
* The two Plasma setups and both benchmark builds' `QR_1D.Run` setups
  feed address arithmetic. Replacing just the final indirect operand
  loses part of the address. These four copies, four `Pull` copies and
  18 ALLOCATE copies account for all 26 left in the final listings.

## Execution and compiler cost

The [VM checks](vm.patch) compare every tested image with the measured
XEX before execution. These are CPU measurements at the matrix origins.
The short calls include the same wrapper in both runs. The directory
counter excludes the wrapper and adds the taken-branch page cycle omitted
by the pinned VM. Other rows use raw VM counts. [All timings](timings.csv)
include the intermediate same-block result.

| Workload | Baseline | One-branch trial | Effect |
|---|---:|---:|---|
| TN cartridge, Copy with 256-byte arena | 39,977 | 39,305 | 672 cycles saved |
| TN cartridge, Copy with 512-byte arena | 262,895 | 257,883 | 5,012 saved |
| TN standalone, Copy with 512-byte arena | 260,364 | 255,403 | 4,961 saved |
| TN, Range increment on either runtime | 2,499 | 2,462 | 37 saved |
| Boing, truncate exponent `$3F` | 295 | 223 | 72 saved across six iterations |
| Mr. Robot, Compose eight bytes | 238 | 226 | 12 saved |
| Mr. Robot, Label four characters | 350 | 290 | 60 saved including the final length check |
| ALLOCATE cartridge, cross the first free block | 399 | 363 | 36 saved |

Opening two 64-file directories entered **none** of the five changed TN
routines in this fixture. Cartridge went from 721,760 to 721,718 cycles.
Standalone went from 721,800 to 722,632, including an increase from 116
to 900 branch page penalties. Layout can move time in either direction.
Both retained a ten-byte peak stack and unchanged panel swap counts.
These stubs cannot measure disk throughput or end-to-end UI latency.

The probes cover `Range` increment, decrement and retry at both bounds,
a key table at `$70FF`, `InputLine` at `$75FF`, and ordered print calls
with lengths 0, 1, 2, 3, 16, 254 and 255. They also cover directory
conversion, menus, copies, KALSCOPE row tables and framebuffer, Boing
writes across a page with guards, and exact, split and second-block
allocations. The Mr. Robot check watches ordered HUD writes because
`$A320` is cartridge ROM in the cartridge VM. It verifies HUD RAM contents
on standalone. The cartridge check establishes the attempted writes only.

[Trace counters](work.csv) show no extra materializations. TN and TNDBG
stay at 24 emissions and 144 inner probes per build. Cartridge ALLOCATE
goes from nine to ten emissions. Both Mr. Robot builds go from 43 to 44
emissions and 344 to 352 inner probes. The diagnostic rebuilds analyses
to simplify measurement. Its elapsed time is unsuitable for predicting
production compile time.

## Recommendation

1. **Extend the existing store matcher first.** Handle direct or immediate
   payloads, the retained mask and an independent Y load. Keep the existing
   checks on both home bytes, flags, Y, final store and scratch privacy.
   This isolates the ten Boing and KALSCOPE sites across both runtimes.
2. **Prove the lifetime of each copied pair.** Use the existing
   [scratch contract](../../MIR6502_POINTER_SCRATCH_OBSERVATION_DESIGN.md)
   and [scoped read analysis](../../../src/mir6502/late_cleanup/scoped.rs#L242)
   as the starting point. Track both lane definitions to all their typed
   consumers. Reject partial kills, exposed homes, unclassified reads,
   ABI or machine observations, and any change to the original pointer
   before its last address fetch. Retarget complete same-block byte
   updates and word reads. A final indirect store may overwrite the
   pointer after its last fetch. A store between fetches needs a separate
   disjointness proof.
3. **Allow one guarded second read.** Require a unique predecessor for
   the consuming successor, both lanes dead on the other edge and after
   the second read, and a stable source pair on the path. Preserve the
   original index operations, including byte wrap. Reject joins with
   competing definitions, backedges, calls, barriers and volatile or
   hardware accesses. Update both blocks atomically, repair fused compare
   references and replay with final placement and the linked cost checks.

Use this for all optimized goals once proved. No new ZP allocation,
helper, whole-program retry or general pointer propagation is needed.
Keep the scope relaxation out of production. It admits a program when the
recorded overlapping reads are individual fixed-lane MIR operations and
the pair is disjoint from source storage and execution. That identifies
the form of an observation without proving its reaching definition,
physical aliases or all caller obligations. Separate the standalone
`PrintF` question from the direct-access change.

## Reproduction

Run from the project root with Rust, Python 3.10 or later, MADS and the
repository ROMs. Use an isolated archive. The patches include experiment
switches and test instrumentation exclusively for that tree.

```sh
set -eu
report="$PWD/docs/benchmarks/6502-direct-zp-homes"
mkdir -p build
work=$(mktemp -d "$PWD/build/direct-zp.XXXXXXXX")
mkdir "$work/tree"
git archive cd46f259 | tar -xf - -C "$work/tree"
export CARGO_TARGET_DIR="$work/target" CARGO_INCREMENTAL=0
(
    cd "$work/tree"
    patch -p1 < "$report/probe.patch"
    patch -p1 < "$report/vm.patch"
    cargo build --release --locked --bin actionc --bin actionc-emit
)
mkdir "$work/trial"
cp "$work/target/release/actionc" "$work/target/release/actionc-emit" "$work/trial/"
python3 "$report/measure.py" "$work"
for mode in base block edge
do
    (
        cd "$work/tree"
        export ZP_MODE="$mode" ZP_IMAGES="$work/trial-$mode-Os" ACTIONC_TN_HOME_CYCLES=1
        cargo test --release --locked --manifest-path tools/vm-runtime-tests/Cargo.toml \
            --test tn_dispatch --test kalscope direct_zp_ -- --nocapture --test-threads=1
    ) > "$work/check-$mode.log" 2>&1
done
python3 "$report/timings.py" "$work"
for table in images sites work timings
do
    cmp "$report/$table.csv" "$work/$table.csv"
done
```

[Measurement](measure.py) checks all size controls against the
[qualification hashes](../6502-address-outlining/qualification.csv),
compares the two other goals with their own controls, and reassembles
baseline and final listings for changed cases with LF and CRLF endings.
Use `--collect` to rebuild the tables from saved images and traces.
[Timing extraction](timings.py) checks both host line endings.

The four experimental columns in [images.csv](images.csv) correspond to
`shapes`, `scope`, `block` and `edge`. Inspect the per-case logs under
`trial-base-Os` for `SITE` records. After routine, block, operation,
home and scratch, they show ownership, scratch disjointness, privacy,
matched length, overwrite, accepted plan and dead/live lanes after
successive operations. `OBSERVER` records identify the inventory entries.
Repeated candidate layouts and proof replay can report a site many times.
The [site table](sites.csv) counts only emitted copies at their actual PCs.
