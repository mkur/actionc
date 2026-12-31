# Early SArgs placement on standalone MIR6502

31 December 2026 · [Design](../../MIR6502_BRANCH_CONDITION_STORAGE_DESIGN.md#sargs-capture)
· [Slices 1–5](../../MIR6502_BRANCH_CONDITION_STORAGE_IMPLEMENTATION_PLAN.md#capture-placement-results)
· [Previous qualification](../6502-callee-first/README.md#standalone-qualification)

**Planning the destination of the generic copy recovered 49 bytes in TN
and 50 bytes in Mr. Robot practice.** Full Mr. Robot produced the same
XEX as the callee-first control. The experiment remains private.
Branch condition handling and the release default are unchanged.

## Linked sizes

All figures are bytes in the [complete standalone XEX](images.csv).
The two controls use `a33860a2`. The release build (`base`) leaves the
selector unset. The experimental control (`control`) and capture build
(`candidate`, `55ed70d6`) set `ACTIONC_MIR6502_SELECTION=callee-first`
at build time. The saving compares the two experimental builds.

| Modern `-O2` | Release | Control | Capture | Saved | Still above release |
|---|---:|---:|---:|---:|---:|
| TN | 9,193 | 9,393 | 9,344 | 49 | 151 |
| Full Mr. Robot | 25,200 | 25,351 | 25,351 | 0 | 151 |
| Mr. Robot practice | 15,690 | 15,876 | 15,826 | 50 | 136 |

All 18 control images matched the [previous hashes](../6502-callee-first/images.csv).
All six capture images at `-O3` and `-Os` matched release. The emitted
diagnostics agreed across the three builds in each case.

## Where the bytes went

The [assembly measurements](listings.csv) separate procedure lengths from
the rest of the file. Both changed procedures call the same generic
`SArgs` in all three builds. Both descriptors still copy five bytes.
No other procedure changed length between control and capture.

- **TN.** [`Range`](../../../samples/tn/modern/LIB.ACT#L779-L796) moved
  from `$2F44–$2F48` to `$EA–$EE`. This removed four pointer copies to
  `$AC–$AD` (40 bytes including eight absolute loads), shortened the
  absolute comparison with `max` by one byte and brought one long branch
  back into range (three bytes). The procedure shrank from 166 to 122
  bytes, matching release. Removing the ordinary frame saved another five.
- **Practice.** [`ARTWORK.Letter`](../../../samples/mr-robot/practice/artwork.act#L122)
  moved from `$371D–$3721` to `$E0–$E4`. Its four locals occupy
  `$E5–$E9`. Two pointer copies disappeared, and absolute accesses to
  parameters and locals fell from 24 to zero, including the loads in
  those copies. The procedure shrank from 117 to 77 bytes, matching
  release. The parameters and locals freed ten more bytes outside code.
- **Full game.** The linked image has no generic `SArgs` binding.
  Its hash matches the callee-first control.

## Verification and execution

The [fixed replay](../../../src/mir6502/selection/fixed/workload.rs#L552)
rebuilt all three applications from the same assigned frames with recovery
disabled. Fresh lowering agreed on instructions, bytes, maps, relocations
and listings. The original [reverse copy tests](../../../tools/vm-runtime-tests/tests/parameter_pointer_homes.rs#L457-L487)
now both pass, including the `CopyBytes.src` placement assertion.
The [standalone descriptor test](../../../tools/vm-runtime-tests/tests/cross_call_homes.rs#L407-L447)
checks a complete zero-page frame and a fragmented pool that forces ordinary
storage. Both preserve the five input bytes, guard bytes, stack balance
and return past the descriptor.

All nine [standalone VM runs](vm.csv) passed the application checks.
Against the callee-first control, TN panel setup took 285 fewer cycles,
swaps were unchanged and each measured `Copy` took five more cycles.
Practice drawing with four enemies took 80 fewer cycles over 64 ticks.
The other recorded game counters were unchanged. These are workload
measurements. They do not isolate time spent in `Range` or `Letter`.

## Compilation cost

The [work counters](work.csv) show one program scan, one placement decision,
one materialization, one layout solve, one encoding and no recovery per
experimental build. Each retained routine was bound, visited and lowered
once. Structural and inline counts agreed with the control.

| `-O2` | Routines | Callee analysis visits, control → capture | Late relinks, both | New routines with homes |
|---|---:|---:|---:|---:|
| TN | 97 | 6,666 → 6,667 | 7 | 1 |
| Full Mr. Robot | 101 | 4,777 → 4,777 | 5 | 0 |
| Practice | 99 | 4,862 → 4,863 | 5 | 1 |

The [CLI samples](timing.csv) use an Apple M4 Pro, macOS 15.8.5,
Rust 1.99.0 and release builds with the default allocator. Each compiler
ran once to warm up before six pairs per comparison, alternating which
compiler ran first. Every timed invocation reproduced the expected image
and diagnostics. The table gives median wall times in milliseconds.
The two comparisons use separate samples of the capture build.

| `-O2` | Control → capture | Change | Release → capture | Change |
|---|---:|---:|---:|---:|
| TN | 569.9 → 575.7 | +1.0% | 654.6 → 575.0 | −12.2% |
| Full Mr. Robot | 1,015.7 → 1,023.3 | +0.8% | 1,490.3 → 1,000.9 | −32.8% |
| Practice | 893.9 → 898.1 | +0.5% | 1,319.3 → 899.3 | −31.8% |

Capture planning improved code size. The speed advantage over release
was already present in the callee-first control. For each workload the
six paired differences against that control include both faster and
slower samples. The small median increases warrant caution in attributing
a precise time cost to the change.

## Reproduction

Run from the repository root on macOS with the original Mr. Robot
assets prepared as in the [callee-first study](../6502-callee-first/README.md).
The [driver](measure.py) uses detached worktrees and separate build
directories. Set `SARGS_WORK` to change the build location. The commands
regenerate the CSV files in this directory.

```sh
python3 -B docs/benchmarks/6502-sargs-placement/measure.py build images listings vm work
python3 -B docs/benchmarks/6502-sargs-placement/measure.py timing
```

The focused checks use standalone filters. The library tests select
the private path internally. For the VM tests, set the selector when
building the compiler dependency.

```sh
cargo test --lib -- standalone_callee_first_
cargo test --lib -- --ignored standalone_callee_first_range_capture standalone_callee_first_fixed_workloads
cargo test --test actionc_cli -- standalone_sargs_local_override standalone_rejects_absolute_sargs_override
ACTIONC_MIR6502_SELECTION=callee-first cargo test --manifest-path tools/vm-runtime-tests/Cargo.toml \
  --test parameter_pointer_homes --test cross_call_homes -- standalone
```
