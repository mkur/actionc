# MIR6502 constant scaling and widened shifts

24 December 2026 · [Design](../../MIR6502_CONSTANT_SCALING_AND_WIDENED_SHIFTS_DESIGN.md)
· [Implementation plan](../../archive/implementation-plans/mir6502/MIR6502_CONSTANT_SCALING_AND_WIDENED_SHIFTS_IMPLEMENTATION_PLAN.md)

**Mr. Robot saves 491 bytes in both runtimes.** With four enemies,
64 practice ticks take 664,656 cycles, down from 698,428 (4.8%). The peak
falls from 12,161 to 11,518 cycles. Eight of the 30 images shrink and
the other 22 match byte for byte. All sample savings come from widened
shifts and seven-byte record arithmetic. Inlining pays for small programs
that can drop a multiplier or avoid expensive argument preparation.

## Linked programs

The [image matrix](images.csv) records both XEX hashes, intermediate
sizes, helper inventories and inline decisions. Bindings are unchanged
across the matrix. Each delta below applies to **each** runtime.

| Program | Cartridge bytes | Standalone bytes | Shifts | Record offsets |
|---|---:|---:|---:|---:|
| Mr. Robot practice | 12,268 → 11,777 | 12,536 → 12,045 | −176 | −315 |
| Boing | 6,315 → 6,263 | 6,968 → 6,916 | −52 | 0 |
| Lander | 7,798 → 7,771 | 8,520 → 8,493 | −27 | 0 |
| Benchmark suite, LIPSUM | 5,042 → 5,003 | 5,756 → 5,717 | −39 | 0 |

All 19 repeated shifts per runtime use memory ASL and accumulator ROL.
The [site inventory](sites.csv) gives the final PC and counts for the two
standalone practice runs. Shift PCs point to the first ASL. Record PCs
point to the index save. Blank counts mean the image was outside the
practice run. Zero means the timed interval did not reach that instruction.

Of 22 record setups, 21 save 15 bytes each. The first setup in
`PLAY.MoveEnemy` retains its existing bound. The unrestricted form
saves 23 cycles per execution. It runs 256 times with no enemies and
768 times with four. Startup work in `PLAY.StartEnemies` falls outside
the timed ticks. The changes to instruction placement can also affect
page crossing costs.

| Standalone practice over 64 ticks | Play | Draw | Combined | Peak tick |
|---|---:|---:|---:|---:|
| Empty, control and shifts | 173,552 | 126,089 | 299,641 | 5,731 |
| Empty, final | 173,552 | 120,201 | 293,753 | 5,639 |
| Four enemies, control | 224,775 | 473,653 | 698,428 | 12,161 |
| Four enemies, shifts | 224,775 | 457,465 | 682,240 | 11,794 |
| Four enemies, final | 217,415 | 447,241 | 664,656 | 11,518 |

The practice driver compared 320,576 bytes per scenario across all ticks,
including player state, seven bytes per enemy, room data and screen
memory. Both comparisons matched. Each tick also restored the stack.

## Execution costs

These are 6502 CPU cycles. They exclude real I/O latency and do not
establish a raster deadline. The [ReAction VM tests](../../../tools/vm-runtime-tests/tests/reaction.rs)
check bitmap hashes over 120 frames with the same input sequence.

| Workload | Cartridge | Standalone |
|---|---:|---:|
| Boing through first frame | 9,897,288 → 9,724,648 | 9,910,035 → 9,737,395 |
| Boing next 119 updates | 1,957,630 unchanged | 1,958,288 unchanged |
| Lander through first frame | 3,341,657 → 3,312,313 | 3,343,672 → 3,314,332 |
| Lander next 119 updates | 862,718 → 859,958 | 863,035 → 860,315 |
| Lander digit | 11,255 → 11,105 | 11,255 → 11,105 |
| Lander lives | 6,881 → 6,761 | 6,883 → 6,761 |
| LIPSUM row 0 | 118,683 → 116,843 | 118,046 → 116,208 |
| LIPSUM row 23 | 119,017 → 117,177 | 118,380 → 116,541 |
| TN SwapWin at `$2C00` | 1,020 unchanged | 874 unchanged |

Boing changes only `MakeTable` and `MakeFrames`. Lander changes `Pix`,
`Num` and `SPix`. The [graphics probes](../6502-codegen-refresh/graphics.py)
check the resulting pixels and guards. At `$3000` the normal TN Copy
checks took 37,817 and 245,479 cycles on cartridge, 37,019 and 243,004
standalone. The [TN driver](../../../tools/vm-runtime-tests/tests/tn_dispatch.rs)
also exercised both debug builds.

## When to inline

The [leaf procedures](probes.csv) run all 256 inputs with both values of
C and V. Cycles include RTS. The probes check both guards, the untouched
result and stack balance. XEX bytes include the provider when linked.

| Isolated expression | Runtime | XEX bytes | Cycles |
|---|---|---:|---:|
| `CARD(idx) LSH 3` or `CARD(idx)*8` | Standalone | 57 → 40 | 70 → 50 |
| `CARD(idx)*7` | Standalone | 63 → 51 | 199 → 65 |
| Low byte of `idx*20+1` | Standalone | 54 → 31 | 86–90 → 34 |
| `CARD(idx)*255` | Standalone | 63 → 41 | 219 → 45 |
| Low byte of `CARD(idx)*20+1` | Cartridge | 43 → 31 | 169–382 → 34 |
| `7*CARD(idx)` | Cartridge | 39 unchanged | 162–359 unchanged |
| `40*CARD(idx)` | Standalone | 61 unchanged | 99–103 unchanged |

The shift procedure is 28 bytes and writes low first. The standalone
×7 procedure grows from 19 to 39 bytes but drops the 32-byte MultB
body. The low ×20 standalone procedure grows by four bytes and drops
MultBShift2. Full ×40 keeps MultBShift3. A two-site ×7 and ×255 trial
grew from 87 to 95 linked bytes despite a favorable estimate. The
selector rejected it.

* TN has two low ×20 sites, in DrawWinFrame and SwapWin. Standalone
  still needs MultB in Window. Each expansion costs four extra bytes.
  Cartridge saves setup instructions locally, but the physical read
  analysis encounters opaque machine code. Neither build starts a trial.
* Mr. Robot still needs a multiplier for mixed full-width products.
  The recognized ×40 sites would grow by an estimated 53 bytes each.
  Lander and LIPSUM also retain cheaper shared code. Boing has no proved
  byte capture for this proposal. Bobs has no eligible matched invocation.
* The proposal uses a single typed copy of the retained input. Existing
  lowering supplies the word carry chains, helper setup and spill decisions.
  The estimate assumes ordinary ZP temporaries. Only generated byte
  multipliers get removal credit. Resident code and linked dependencies
  without a proved removable body get zero. A missing proof, changed
  helper sequence or changed static tables discards the alternative.

## Qualification and reproduction

The control was the working tree at `a22b3e1d`, including pending
MIR6502 call, placement and runtime-contract changes. The same source
tree and samples were used for all variants. The earlier clean-tree
audit is separate. Build the two release binaries with
`cargo build --locked --release --bin actionc --bin actionc-emit`.
Use modern MIR6502, the runtime and origin in [images.csv](images.csv),
and `--module-path samples/mr-robot/practice` for Mr. Robot. The shifts
column uses the repeated-shift change alone, the records column adds
full-width subtraction and the final column enables the inline comparison.

Run [probes.py](probes.py) from the repository root with Python and
py65, passing paths to the control and final `actionc` binaries.
The implementation check also forced the typed alternative for each of
49 non-power literals in both orders and both result widths. All
200,704 executions passed. A separate boundary check substituted bases
`$50FF`, `$FE7A`, `$FFFF` and displacements 0, 5, 255 into the emitted
seven-byte address sequence. All 9,216 cases produced the expected
wrapped pointer and byte, leaving `$AE/$AF` intact.

Each changed listing assembled with MADS at its original origin and
512 bytes higher. All 16 XEX files matched fresh builds at those origins.
The four isolated probes that dropped a helper also matched at both
`$3000` and `$4101`. LF and CRLF copies of Boing, Lander and the arithmetic controls also
produced identical XEX files on both runtimes.

The [work counters](work.csv) were unchanged on both runtimes. Mr. Robot
took five materializations, 39 emissions, 312 inner probes and two
parameter-home trials. TN took three, 22, 132 and one respectively.
No program in the 30-image matrix started an inline replay.

### Host compile time

Median release wall time in seconds, including the listing and XEX. Each
binary got one warmup, then four runs in alternating order. Every timed
image matched the corresponding matrix hash. The VM suite ran
concurrently on the same host, so small differences are inconclusive.

| Program | Cartridge control → final | Standalone control → final |
|---|---:|---:|
| Mr. Robot | 7.416 → 7.175 | 7.458 → 7.418 |
| TN | 2.857 → 2.893 | 2.874 → 2.935 |

### Test scope

The filtered MIR6502 and codegen library run passed 2,754 tests. The
40 MIR6502 and MADS integration targets passed 218 tests. All 13 optional
MADS checks passed separately. The default VM suite passed 658 tests.
Two additional checks passed separately, the TN panel and copy cycle
matrix and the [changing volatile input](../../../tools/vm-runtime-tests/tests/address_generation.rs)
test. The latter supplies a different byte on the second port read and
checks both the complete product and the next statement for every input.
The optional external Oscar64 reference suite was outside this run.
