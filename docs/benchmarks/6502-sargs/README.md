# MIR6502 argument capture measurements

[Implementation plan](../../archive/implementation-plans/mir6502/MIR6502_SARGS_SPECIALIZATION_IMPLEMENTATION_PLAN.md)
· [Historical listing trials](listing-trials.csv)

## Generic control

Clean revision `7179fa55`, release MIR6502 with the modern profile.
The [image matrix](../6502-codegen-refresh/images.py) produced 28
MIR6502 images. At $3000 the practice image measures 12,238 bytes on
cartridge and 12,584 standalone. The 64-tick standalone VM run took
299,641 cycles without enemies and 754,376 with four. The latter entered
Compose 264 times and DrawRow 136 times. Generic SArgs used 65,560 cycles.
The stage counts below include speculative compilations and exclude
dynamic VM visits.

Use [measure.py](measure.py) with the matching actionc-emit executable and
the fresh matrix directory to compare traced bytes, compiler work and
elapsed seconds. The input hash covers the root source. The revision
pins the included files. Timing uses one sequential run per input.

## Selection results

Optimized MIR6502 selects a copy only when every entry passes the safety
and cycle checks and the linked load file shrinks. **All 28 stock XEX
files were byte-identical across the four configurations.** The
[matrix](matrix.csv) reports the common hashes, sizes and work counts
once. Each configuration performed 84 materializations, 42 parameter
home trials, 28 cross-call trials, 373 emissions and 2,090 inner probes.
No stock image reached a capture trial.

The first refusal explains the difference between the historical
listing edits and the compiler. These are counts of programs. Each
program had the same first refusal on its speculative inputs.

| Standalone programs | Reason for retaining generic capture |
|---|---|
| ALLOCATE | No wide entry |
| MUSIC, Lander | Four and six entries exceed the shared budget even with the shortest copies |
| CIRCLE.DM1, KALSCOPE | The whole-program scratch proof lacks coverage for a provider |
| BENCH, Boing, CIRCLE.DM2, both PMG and SORT demos, Mr. Robot, TN | The launch handler exits, but the reachable code analysis cannot prove that the vector stays unchanged |

Cartridge builds cannot recover the ROM body. A surviving reference in
standalone has the same cost consequence. Either case leaves only three
descriptor bytes per site to pay for a copy of at least 16 bytes.

Two small standalone controls at `$3000` do pass without a vector
declaration. A five-byte [ZP frame](../../../fixtures/runtime/standalone_sargs.act)
shrinks from 122 to 83 XEX bytes. Taking a parameter's address in the
[inline frame](../../../fixtures/listing/mads_generated_capture.act)
keeps the absolute destinations and shrinks the image from 142 to 108
bytes. Both use direct stores. The cartridge versions retain descriptors.

[Untraced command times](timing.csv) totalled 41.547 seconds for generic
and 40.955 for full selection, including process startup and output.
The standalone practice builds took 5.567 and 5.597 seconds. These were
single interleaved runs on a shared machine. The separate traced times
in the matrix include runs concurrent with builds and tests. Neither
measurement establishes a compiler speedup.

## Isolating the BREAK-vector condition

A separate local copy of the practice root added only
`;@actionc error-vector default`. This is a promise about execution
throughout the program. The stock source makes no such promise. The
generic declared-vector image matched the stock image byte for byte.
The following are [measured results](practice.csv) for the declared
vector at `$3000` with four enemies over 64 ticks.

| Enabled forms | Compose, DrawRow | XEX bytes | Logic | Draw | Total | Peak |
|---|---|---:|---:|---:|---:|---:|
| Generic | generic, generic | 12,584 | 224,775 | 529,601 | 754,376 | 13,548 |
| Loop | loop, loop | 12,563 | 224,775 | 506,929 | 731,704 | 12,980 |
| Loop and direct | loop, loop | 12,563 | 224,775 | 506,929 | 731,704 | 12,980 |
| All | unrolled, loop | 12,578 | 224,775 | 494,521 | 719,296 | 12,698 |

The full choice saves **35,080 cycles (4.65%)** and six bytes. The
compositor uses six bytes in ZP starting at `$E0`. Its unrolled copy
takes 32 bytes plus a three-byte jump. DrawRow copies five bytes to an
inline frame with a 17-byte loop and falls through to the shared
12-byte tail. Unrolling both would need 65 copy bytes against a strict
limit of 55. The final direct-store proof reports a physical alias of
the staging area. A five-byte independent procedure exercises direct
stores in [the VM tests](../../../tools/vm-runtime-tests/tests/cross_call_homes.rs).
A [mixed-width test](../../../tools/vm-runtime-tests/tests/wide_abi_homes.rs)
also crosses a page with a pointer split between Y and `$A3`.

The loop-only cost is `17 × entries − 55` bytes relative to the generic
image. Retiring the whole 64-byte helper removes its ten data bytes,
too. Each removed descriptor pays for a jump, with the final jump
saved by fallthrough. The new tail includes CLC and CLV. The historical
listing trial used a different layout and baseline. Its 22,752-cycle
saving differs from today's 22,672. In this build all of the difference
between generic and loop timing is accounted for by the helper visits.
The loops and shared tail cost 25,608 + 10,880 + 6,400 cycles, versus
65,560 generic, excluding the common caller JSR. The full choice reduces
the first term to 13,200. The cycle gate budgets taken-branch page
penalties even when these layouts avoid them.

With no enemies every configuration took 173,552 logic and 126,089 draw
cycles, peaking at 5,731. In both runs the player state, enemy records,
800 room cells and display RAM at `$A000–$AFFF` matched after every tick.
All five pairs of row-table loads remained. Cartridge practice is a size
control because its screen overlaps ROM. Independent entry probes use
safe RAM and execute both providers.

Each declared-vector selector build made four capture trials across
five materializations, one per eligible input. The first measurements
reused existing layouts. Emissions rose from 35 to 39 and inner probes
from 280 to 312. The two parameter home and one cross-call trials stayed
constant. The final artifact contains two static entries and the VM
counted 264 and 136 visits.

## Reproduction

Use a clean checkout for each build. The baseline uses `7179fa55`.
For intermediate configurations use the final sources and set
`enable_direct_sargs` and `enable_unrolled_sargs` to false in
[optimized configuration](../../../src/mir6502/passes.rs) for loop-only.
Enable just the first of those two options for loop plus direct. The
optimized configuration enables all three. No additional CLI switch is
needed. Set `out` to a fresh directory per build.

```sh
cargo build --locked --release --bin actionc --bin actionc-emit
python3 docs/benchmarks/6502-codegen-refresh/images.py "$out"
python3 docs/benchmarks/6502-sargs/measure.py target/release/actionc-emit "$out"
cargo test --locked --release --manifest-path tools/vm-runtime-tests/Cargo.toml --test mr_robot --no-run
mkdir -p "$out/control"
root=$(mktemp samples/mr-robot/control.XXXXXX)
trap 'rm -f "$root"' EXIT
{ echo ';@actionc error-vector default'; cat samples/mr-robot/main.act; } > "$root"
target/release/actionc --mode mir6502 --runtime standalone --origin 0x3000 \
  --module-path samples/mr-robot/practice --listing "$out/control/robot-standalone.asm" \
  -o "$out/control/robot-standalone.xex" "$root"
target/release/actionc-emit --profile modern --backend mir6502 --runtime standalone \
  --origin 0x3000 --module-path samples/mr-robot/practice --trace-routine r0 \
  --trace-mir6502 "$out/test-trace" --emit-load "$root" > "$out/control/traced.xex"
cmp "$out/control/robot-standalone.xex" "$out/control/traced.xex"
python3 docs/benchmarks/6502-codegen-refresh/practice.py "$out" --state mir6502 control
```

Use the current measurement scripts for the earlier checkout. The VM
driver expects one release library per dependency in the VM test target.
Compare `state-false.bin` and `state-true.bin` with the corresponding
generic files. Inspect `events.jsonl` for `sargs-link` and `sargs-final`.
For [interleaved timing](pair.py), run
`python3 docs/benchmarks/6502-sargs/pair.py "$generic_emit" target/release/actionc-emit`
from the final tree. The script checks each untraced image hash.

## Qualification scope

The release run passed 1,860 MIR6502 unit tests, 316 integration tests
across the MIR6502, listing, CLI, compiler API and native ABI targets,
and 635 Atari VM tests. Two additional focused tests check a join with
one missing scratch overwrite and mixed generated and generic call
payloads. All 16 opt-in MADS tests from the compiler targets passed.
The [listing oracle](../../../tools/check-mads-listings.sh) reconstructed
284 listings across 73 compiler cases. The generated fixture and practice
instrumentation were also checked with CRLF inputs. These are local
backend checks. They exclude unrelated backends and opt-in measurements
requiring frozen artifacts.
