# MIR6502 local branch sharing results

26 December 2026 · Atari 6502 · `-Os`
· [Design](../../../MIR6502_BRANCH_DESTINATION_SHARING_DESIGN.md)
· [Implementation plan](../../../archive/implementation-plans/mir6502/MIR6502_BRANCH_DESTINATION_SHARING_IMPLEMENTATION_PLAN.md)
· [Audit](../README.md)

**All 58 predicted deletions survived the production selector.** The
[62-image comparison](production.csv) saved 174 bytes across 16 images.
The remaining 46 XEX files matched their controls byte for byte. The
matrix includes related programs and two runtimes, so the aggregate
counts the same source more than once.

| Program | Control cart / standalone | Final cart / standalone | Saving per image |
|---|---:|---:|---:|
| TN | 8,882 / 8,896 | 8,864 / 8,878 | 18 |
| TNDBG | 11,521 / 11,535 | 11,506 / 11,520 | 15 |
| Full suite | 6,801 / 7,512 | 6,786 / 7,497 | 15 |
| MrRobot | 11,602 / 11,896 | 11,590 / 11,884 | 12 |
| Compatibility suite | 4,994 / 5,705 | 4,982 / 5,693 | 12 |
| PRINTF.DM1 | 2,241 / 2,692 | 2,232 / 2,683 | 9 |
| Nongraphics suite | 4,007 / 4,493 | 4,004 / 4,490 | 3 |
| Lander | 7,335 / 8,335 | 7,332 / 8,332 | 3 |

## Linked results

The 50 single-jump branches and eight two-jump branches use 54 retained
jumps. All eight two-jump wins remove the second arm. The compiler tests
also exercise deleting the first arm while keeping the second as a
destination. TN saves 15 bytes in `Handle` and three in `Copy`.
The outlined returns in `Fnamecmp` remain intact.

Fourteen changed XEX files match the audit's local trial exactly. The
other two have identical savings. Production selects sharing before
pricing rotations, whereas the audit edited the final listing. In the
compatibility suite the new addresses would introduce a page crossing
outside one rotated loop. Both compiler traces record `outside-page`
for header 6. The cart build drops a rotation in `Sieve1028` (routine
30, 36 differing bytes). Standalone drops one in `Sieve1899` (routine
31, 47 differing bytes). All differences from the projections are
inside those routines. Each image still accepts three rotations.

MADS reproduced all 16 changed XEX files from LF and CRLF listings at
the original origin and at an origin increased by `$0200`. The second
origin was checked against independent relocation of the audit control
for the 14 exact matches and fresh compiler output for the two changed
loop layouts.

The [CPU checker](../check.py) ran the production transfers with 64
flag combinations each, giving 3,712 paired executions. Both successors,
A, X, Y, status and SP matched. For single-jump branches the redirected
path cost one extra cycle at 46 sites and two at four sites. The skip
path saved one cycle at 49 sites and two at one site. For the other
eight branches, three redirected paths cost one extra cycle and the
rest were unchanged. These measurements use py65 because the pinned
actionc-vm revision omits the taken-page penalty.

## TN workloads

The [production runs](workloads.csv) passed the maintained directory,
panel, copy, menu and dispatch checks with stubbed I/O. The stack peak
remained ten bytes. The table shows cycle changes from the
[control runs](../timings.csv) in actionc-vm. The copy arena moves
earlier by exactly the XEX reduction.

| Build | New arena | Open 64 files | Swap | Copy 256 | Copy 512 |
|---|---:|---:|---:|---:|---:|
| TN cart | `$5974` | +24 | 0 | +1 | −2 |
| TN standalone | `$5982` | +36 | 0 | +1 | −2 |
| TNDBG cart | `$63C6` | +44 | 0 | 0 | 0 |
| TNDBG standalone | `$63D4` | −48 | 0 | 0 | +23 |

## Compiler work

The 16 changed images each required one extra finalization. The other
46 required none. Across all cases emission invocations rose from
817 to 833 and internal probes from 4,046 to 4,130. TN went from 24
to 25 invocations and 144 to 150 probes on each runtime. The totals
for materializations (163), parameter home trials (77), cross-call
home trials (54), outlining trials (27) and rotation trials (16)
stayed unchanged.

The [three-run medians](compile.csv) below are wall times in seconds
for untraced release CLI builds without a listing. Runs alternated
between the two compilers with no other test jobs running. Each XEX
matched its corresponding matrix build. TN took about 0.22 seconds
longer, roughly 7% on this machine.

| Build | Control | With sharing | Increase |
|---|---:|---:|---:|
| TN cart | 3.147 | 3.380 | 7.4% |
| TN standalone | 3.103 | 3.318 | 6.9% |
| MrRobot cart | 9.647 | 10.039 | 4.1% |
| MrRobot standalone | 9.821 | 10.232 | 4.2% |
| Lander cart | 5.509 | 5.669 | 2.9% |
| Lander standalone | 5.669 | 5.781 | 2.0% |

## Verification

The [reproduction instructions](REPRODUCE.md) compare clean release
builds of `70bc9fdb` and `c769fd6e`. TN and Lander were byte-identical
to their controls with the default, `-O2` and `-O3` on both runtimes.
Disabled peepholes are covered by checking that the selector leaves
a prepared image intact and the pipeline preserves any preparation
diagnostics. Filtered and truncated traces produced the same image
as untraced compilation.

The combined release run passed 2,857 library tests covering MIR6502,
code generation and compiler artifacts, 229 integration tests and 19
opt-in MADS tests. The full 6502 VM suite passed 676 standard tests.
The opt-in TN directory, panel and copy matrix also passed. Other
ignored tests were outside this qualification.
