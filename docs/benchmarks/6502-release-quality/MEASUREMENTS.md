# MIR6502 release measurements

27 December 2026 · `23dd30d5` · [Reproduce](REPRODUCE.md) · [Frozen cases](cases.csv)
· [Audit plan](../../MIR6502_RELEASE_AUDIT_AND_CONSOLIDATION_PLAN.md#2-measure-the-release)

**All 186 images matched their reconstructed size and SHA-256 controls.**
Omitting the goal reproduced both the `-O2` XEX and listing in all 62
cases. All 225 bounded paths completed. The 150 balanced and speed
results matched the published [same-page cycle and penalty counts](../6502-size-only/timings.csv).
No failed or unsupported case was scored as a tie.

## Image size

[Images](images.csv) has one row per case and explicit goal. Both size
and cycle deltas are signed differences from the same case at `-O2`.
The totals below count each image once. They describe this collection,
where related programs and the two runtimes often share code.

| Family | Images per goal | `-Os` bytes | `-O2` bytes | `-O3` bytes | Saved at `-Os` |
|---|---:|---:|---:|---:|---:|
| TN | 2 | 17,678 | 18,350 | 18,350 | 672 |
| TNDBG | 2 | 22,962 | 24,384 | 24,384 | 1,422 |
| Mr. Robot practice | 2 | 23,452 | 23,628 | 23,628 | 176 |
| Boing and Lander | 4 | 28,640 | 29,011 | 29,011 | 371 |
| Plasma and Unlimited Bobs | 2 | 5,231 | 5,247 | 5,247 | 16 |
| Toolkit demos including CIRCLE | 20 | 44,230 | 45,044 | 45,044 | 814 |
| Compatibility, full and nongraphics suites | 6 | 33,200 | 33,260 | 33,260 | 60 |
| Runtime fixtures and generated cases | 24 | 11,112 | 11,112 | 11,112 | 0 |
| **Total** | **62** | **186,505** | **190,036** | **190,036** | **3,531** |

Size mode shrank 34 images. The other 28 were byte-identical to balanced.
TN and its debug variant account for 59% of the aggregate saving.
Balanced and speed produced identical bytes in 61 cases. Only
`full-standalone` changed at equal length, 7,459 bytes.

### Reading a layout

Every XEX has one main segment and a two-byte RUNAD segment at
`$02E2–$02E3`. The latter contains the reported entry address. Headers
take ten bytes, so `xex_bytes = main_bytes + 12`. All end columns are
exclusive. The main bytes reconcile exactly as follows.

| Goal | Loaded data | Program procedures | Embedded runtime procedures | Outlined helpers | Packaging and RUNAD |
|---|---:|---:|---:|---:|---:|
| `-Os` | 24,112 | 146,999 | 11,867 | 2,783 | 744 |
| `-O2` and `-O3`, each | 24,112 | 153,313 | 11,867 | 0 | 744 |

[Procedure sizes](procedures.csv) uses the linked listing's exclusive
`PROC` ends. A blank pair means absent, while a zero means a named entry
has no separate bytes. All procedure ranges are contiguous after the
data prefix, with no gaps or overlaps. `ACTION.RUNTIME.*` includes the
resident, SYSLIB and generated runtime procedures. Calls into the
cartridge add no embedded body. `ACTIONC.OUTLINE.*` accounts for the
outlined helpers. Data includes constants, backing bytes and inline
storage initialized by loading the image, including zeros. The listing's
inclusive embedded runtime ranges also cover 1,055 data bytes per goal.
`runtime_data_subset` identifies that overlap.

The final layout after the main segment has 52,020 deferred bytes per
goal across the corpus. [The collector](images.py) checks that the
deferred symbols cover the interval up to `occupied_end_excl` exactly.
Fixed addresses and aliases reserve no additional bytes there. Screen
memory, ROM and dynamic allocations outside this interval need separate
application budgets.

The ZP columns use sets of **physical addresses**. Parameter lanes and
named local homes come from the final storage map. The trace's selected
`final-home` events supply virtual temporary slots. `zp_homes` unions
parameter and local bytes, and `zp_assigned` unions those with the
temporary bytes. Address lists use inclusive hexadecimal ranges.
Named fixed symbols, aliases, fixed-ZP operands and absolute ZP operands
are listed separately. They can overlap one another or reuse home
addresses. These are storage and operand records, without a dynamic
liveness estimate or a scan of opaque machine code.

For example, TN cartridge uses ten distinct home bytes at `$E2–$E5` and
`$EA–$EF`. Its six temporary bytes all reuse those addresses. Mr. Robot
standalone uses 14 home bytes and 16 temporary bytes across 20 addresses.
Both examples hold for all three goals.

### TN at `$2C00`

Each TN image loads **933 data bytes** and each TNDBG image loads 1,446.
Both reserve another **2,784 bytes** after the load image. Six panel
buffers in `SetWin` use 2,696 of them, two each of 47, 1,171 and 130
bytes. The remaining 88 bytes hold `fnam` (40), `lentab` (32) and
`copytab` (16). The two-byte `buffer` pointer itself is loaded. Each
XEX's stored pointer was checked against the exclusive occupied end.

[Copy](../../../samples/tn/modern/TN.ACT) uses `MEMTOP - buffer` bytes
when the top of usable memory is above the buffer. The last two columns
illustrate a fixed `MEMTOP` of `$9C00`. Real capacity depends on the
machine and display configuration.

| Image | `-Os` buffer | `-O2` / `-O3` buffer | `-Os` copy bytes | `-O2` / `-O3` copy bytes |
|---|---:|---:|---:|---:|
| TN cartridge | `$5954` | `$5AA4` | 17,068 | 16,732 |
| TN standalone | `$5962` | `$5AB2` | 17,054 | 16,718 |
| TNDBG cartridge | `$63A6` | `$666D` | 14,426 | 13,715 |
| TNDBG standalone | `$63B4` | `$667B` | 14,412 | 13,701 |

## Bounded CPU paths

[Cycles](cycles.csv) reports py65 NMOS cycles, including each taken
branch's page charge once. `branch_page_cycles` is the included subset
whose destination page differs from the page of `PC + 2`. These CPU
paths omit ANTIC contention, interrupt timing and user or disk delays.
The [workload driver](../6502-loop-alignment/measure.py) ran 157 distinct
inputs. Reuse required the same XEX, listing, procedure and both bounds.
Equal lengths or totals alone never qualify.

| Paths compared with `-O2` | Count | `-Os` faster | Equal | `-Os` slower | `-O3` faster |
|---|---:|---:|---:|---:|---:|
| Related benchmark suites | 54 | 7 | 35 | 12 | 1 |
| TN and TNDBG | 12 | 0 | 4 | 8 | 0 |
| Bobs startup | 3 | 0 | 1 | 2 | 0 |
| Plasma, KALSCOPE and Lander | 6 | 0 | 6 | 0 | 0 |

All other speed paths tied. The one change was full standalone
`SIEVE1899`, from 13,479,746 to 13,149,586 cycles. Its procedure remains
174 bytes. The local VM count fell by 393,090 cycles, of which 62,930
were offset by new branch page costs. At `-Os` this same procedure begins
12 bytes earlier and takes 13,086,656 cycles with no branch page cost.

* The six suite images each run both 8,192-byte sieves ten times, a
  descending 255-byte bubble sort, guessing for targets 1 to 1,000
  and two seven-digit countdowns with two million innermost iterations.
  Sieve calls include JSR and model the fill without the SetBlock body.
  The [54 linked VM runs](ordered-writes.csv) execute the actual helpers
  and check fills, ordered marks or swaps, final memory, guards and stack.
  The pinned VM omits taken branch page costs. Its `vm_local` plus the
  page charge matches py65 exactly. `vm_total` includes helper execution
  with native VM timing.
* Flames pointer and array, QR_1D and YOSHPLUS run 100 iterations where
  present, using screen `$6000` and random byte 9. Nongraphics includes
  only YOSHPLUS from this group. The clock-driven bounds exclude display
  setup. Individual kernel changes can reflect layout alone.
* TN and TNDBG run one Init, one 18-byte directory conversion at
  `$70F8` and one prepared 24 × 40 screen swap. In TN, size mode costs
  226 extra cycles per row on cartridge and 228 standalone. The swap
  costs 554 extra cycles on both.
* Lander XORs 12 rows of four bytes from `$71F0` into `$60F8` at a
  40-byte stride. KALSCOPE runs InitGr8 with five JSRs charged, skipping
  the display calls and supplying the result of 111 × 32.
* Plasma builds both display lists and fills a 256-byte page from 64
  bytes after SArgs and its descriptor. Unlimited Bobs builds 192 row
  offsets, four shifted variants and three display lists. The independent
  [startup checks](bobs.py) match all output bytes and cycles. Size mode
  takes 37,496 cycles for BuildShiftedBobs versus 30,161 at balanced.
  This cost occurs at startup. The bounded set does not time the frame loop.

## Separate VM checks

These are additional workloads, excluded from the 225-path comparison.
[VM replay](vm.py) checked the tested MIR6502 objects byte for byte
against their matrix XEXs. The [CIRCLE replay](REPRODUCE.md#circle-dependency)
checked the same four SHA-256 controls. The figures below use each
test's own CPU counters. Only the TN directory counter explicitly
corrects taken branch page costs here. Treat the other figures as VM
cycles, without a display deadline or real disk latency.

### TN operations

[Directory, panel, menu and file-copy checks](../../../tools/vm-runtime-tests/tests/tn_dispatch.rs)
passed for all eight builds at `$2C00`. InitPanels used the 64-file test
with a peak stack cost of ten bytes throughout. Both panel-swap probes
agreed in every build. The copy harness sets `MEMTOP` relative to the
measured buffer. The 256-byte arena handles files of 700, 64 and zero
bytes, and the 512-byte arena handles twenty 17-byte files.

| Program | Runtime | Goal | InitPanels | SwapWin | Copy 256 | Copy 512 |
|---|---|---|---:|---:|---:|---:|
| TN | Cart | `-O2` | 638,786 | 1,020 | 36,587 | 236,873 |
| TN | Cart | `-Os` | 701,479 | 1,044 | 39,613 | 263,967 |
| TN | Standalone | `-O2` | 638,758 | 874 | 35,789 | 234,365 |
| TN | Standalone | `-Os` | 702,616 | 898 | 38,810 | 261,454 |
| TNDBG | Cart | `-O2` | 639,168 | 1,026 | 39,770 | 250,327 |
| TNDBG | Cart | `-Os` | 701,688 | 1,050 | 44,187 | 283,441 |
| TNDBG | Standalone | `-O2` | 638,566 | 880 | 38,972 | 247,811 |
| TNDBG | Standalone | `-Os` | 701,680 | 904 | 43,389 | 280,961 |

For TN, the 336 bytes of additional space cost about 10% more CPU
cycles in InitPanels and 8–12% in the two copy scripts. These tests
hold the arenas fixed, so they cannot measure whether a larger arena
would save disk transfers.

### Practice and graphics tests

* [Mr. Robot](../../../tools/vm-runtime-tests/tests/mr_robot.rs) ran
  standalone `-O2` for 64 practice updates per case with right held,
  no fire or contact and fixed enemy input. PlayTick to Paint and Paint
  to Sample took 173,552 and 120,101 cycles in total with a 5,627-cycle
  combined peak. With four injected actors the totals were 215,879 and
  443,917 with an 11,410-cycle peak.
* [Boing and Lander](../../../tools/vm-runtime-tests/tests/reaction.rs)
  passed the scripted 120-frame bitmap hashes on cartridge and standalone
  at `-O2`. Boing took 9,651,216 and 9,663,971 cycles respectively to
  the first frame, then 1,957,574 and 1,958,344 for the next 119 updates.
  Lander took 3,261,291 and 3,263,314, then 854,532 and 854,937. The
  tests also exercise classic optimized builds outside the matrix.
* [CIRCLE](../../../tools/vm-runtime-tests/tests/circle.rs) passed all
  16 circles per `-O2` image. DM1 produced 3,488 ordered points on each
  runtime with 651,664 cartridge and 627,248 standalone Circle cycles.
  DM2 produced 1,536 with 289,050 and 278,298 cycles respectively.
* [KALSCOPE](../../../tools/vm-runtime-tests/tests/kalscope.rs) passed
  row table and framebuffer checks through first erase with the original
  options, then at the matrix origin `$5000` for both runtimes at
  `-O2` and `-Os`. [Plasma](../../../tools/vm-runtime-tests/tests/home_admission.rs)
  passed startup and selected display list updates. The cartridge object
  matched `-O2`. The standalone test is additional coverage outside the
  matrix. No extra VM run is inferred from identical speed hashes.

## Compiler work and time

The [serial measurements](compiler-time.csv) include a warm-up and
three XEX-only builds per case and goal. The warm-up is excluded from
the statistics. Each case rotates the first measured goal from `-Os` to
`-O2` to `-O3` across three rounds. All 48 builds matched the pinned
hashes. Wall time uses a monotonic clock. CPU time is child user plus
system time. [Environment and commands](REPRODUCE.md#reproduce-the-measurements)
allow host-specific timings to be repeated.

The fields `wall_s` and `default_wall_s` in [images.csv](images.csv)
are single elapsed measurements with listings and four concurrent
workers. Default timings appear on the corresponding `O2` row.
`materializations` and `emissions` come from separate, byte-checked trace
runs. They count the compiler's recorded materializations and emission
invocations, excluding inner probes from the latter.

| Goal | Matrix materializations | Matrix emissions | TN per runtime | Mr. Robot per runtime |
|---|---:|---:|---:|---:|
| `-Os` | 163 | 860 | 3 / 25 | 5 / 46 |
| `-O2` | 163 | 821 | 3 / 24 | 5 / 45 |
| `-O3` | 175 | 839 | 3 / 24 | 11 / 54 |

The last two columns give materializations / emissions. The extra speed
work in Mr. Robot produced identical XEXs to balanced on both runtimes.

Serial wall seconds below show the median with the minimum and maximum
in parentheses. The CSV also records the CPU measurements and raw runs.

| Case | `-Os` | `-O2` | `-O3` |
|---|---:|---:|---:|
| TN cartridge | 3.703 (3.691–3.787) | 3.335 (3.328–3.348) | 3.347 (3.334–3.433) |
| TN standalone | 3.705 (3.669–3.709) | 3.357 (3.351–3.369) | 3.361 (3.352–3.397) |
| Mr. Robot cartridge | 10.326 (10.208–10.327) | 9.770 (9.670–9.776) | 12.047 (12.014–12.240) |
| Mr. Robot standalone | 10.510 (10.484–10.611) | 9.870 (9.846–10.146) | 12.284 (12.243–12.448) |
