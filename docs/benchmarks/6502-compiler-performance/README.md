# Standalone MIR6502 compiler performance

29 December 2026 · [Refactor](../../MIR6502_COMPILER_PERFORMANCE_REFACTOR.md)
· [Plan](../../MIR6502_COMPILER_PERFORMANCE_IMPLEMENTATION_PLAN.md)
· [Paired timings](timing.csv) · [Work per build](work.csv)

## Standalone results

Build H (`b95bc4a2`) produced the same [nine standalone outputs](controls.csv)
as A (`9d66a132`). Full and practice Mr. Robot and TN match at `-O2`,
`-O3` and `-Os`. XEX files, listings, diagnostics, ordered decision hashes
and phase counters agree. All 21 Mr. Robot VM tests passed, as did the
standalone TN tagging, panel and file-copy test.

| Standalone | Goal | A median (range), s | H median (range), s | Time saved |
|---|---|---:|---:|---:|
| Full game | `-O2` | 6.135 (6.117–6.145) | 5.478 (5.475–5.492) | 10.7% |
| Full game | `-O3` | 6.116 (6.089–6.116) | 5.484 (5.459–5.487) | 10.3% |
| Full game | `-Os` | 6.243 (6.239–6.244) | 5.581 (5.572–5.582) | 10.6% |
| TN | `-O2` | 1.736 (1.729–1.739) | 1.560 (1.559–1.563) | 10.1% |
| TN | `-O3` | 1.738 (1.738–1.739) | 1.564 (1.564–1.567) | 10.0% |
| TN | `-Os` | 1.902 (1.900–1.903) | 1.706 (1.700–1.713) | 10.3% |
| Practice | `-O2` | 5.372 (5.365–5.378) | 4.743 (4.741–4.747) | 11.7% |
| Practice | `-O3` | 5.369 (5.366–5.381) | 4.749 (4.745–4.761) | 11.6% |
| Practice | `-Os` | 5.497 (5.495–5.528) | 4.841 (4.836–4.848) | 11.9% |

The table uses fresh paired measurements of A and H. See
[timing.csv](timing.csv) for the full ranges, CPU times, maximum
resident memory in KiB and intermediate pairs. Time reductions use A as
the denominator. The intermediate targets of 3.0 s for the full game
and 0.8 s for TN remain open.

| Compiler work at `-O2` | Full game A → H | TN A → H |
|---|---:|---:|
| Allocation requests | 112,838,054 → 77,610,151 | 32,058,684 → 22,638,438 |
| Requested bytes | 15,676,532,871 → 14,026,869,947 | 5,175,248,052 → 4,732,614,714 |
| Peak live bytes | 115,005,204 unchanged | 63,916,217 unchanged |
| Base classifications | 20,393,439 → 17,918,359 | 5,803,991 → 5,151,304 |
| Replayed operations | 2,556,375 → 1,862,985 | 451,496 → 242,232 |
| Dataflow solves | 124,421 → 122,145 | 61,936 → 60,808 |

Inline storage for effect lists accounts for 31.2 million of the 35.2
million requests removed from the game and 8.5 million of the 9.4
million removed from TN. Many of these allocations were small. Requests
fell by 31.2% and 29.4%, while cumulative bytes fell by 10.5% and 8.6%.

Process memory varied more than the live allocation count. At `-O2` the
game's maximum RSS fell from 237,344 to 213,120 KiB. TN's maximum rose
from 115,232 to 131,776 KiB in the first pair and fell from 124,336 to
108,848 KiB in reverse order. Across 21 measured TN runs per build,
including all goals and repeats, median peak RSS fell from 110,672 to
108,288 KiB. The highest single observation rose from 129,120 to 131,776
KiB. The increase was not consistent across runs.

The final worker profiles contain 4,737 samples for the game and 1,309
for TN. Resuming candidate images remains expensive at 46.9% and 43.5%
of samples. Callee exit analysis accounts for 16.4% and 28.7%. Allocator
functions are the leaf frame in 23.8% and 27.1%. These figures overlap.
The [next design proposal](../../MIR6502_SELECTION_AND_LAYOUT_DESIGN.md)
targets the number of candidate builds and emission requests. Sharing
immutable exit summaries between consumers of an unchanged candidate
remains an option if the new profile still warrants it.

## 1. Reference

A and B are independent locked release builds of `9d66a132` on an
M4 Pro with macOS 15.8.5 and Rust 1.99.0. Both use the system allocator
with `MallocNanoZone` unset. The [42 inputs](../6502-inline-profitability/inputs.csv)
and [standalone images](../6502-inline-profitability/images.csv) match
build C of the inline study. The source, listings, diagnostics, ordered
decision hashes, phase counts and allocation counts agree between A and B.

| Standalone `-O2` | A median (range), s | B median (range), s | Requests | Peak live bytes |
|---|---|---|---:|---:|
| Full game | 6.233 (6.178–6.246) | 6.187 (6.158–6.221) | 112,838,054 | 115,005,204 |
| TN | 1.767 (1.758–1.770) | 1.765 (1.759–1.768) | 32,058,684 | 63,916,217 |

The new probe takes one fewer allocation than the original scratch
executable. Counts include process startup. Peak live bytes cover Rust
allocations. The timing table records maximum process RSS in KiB separately.
The accounting test grows, shrinks and frees an allocation alongside a
zeroed one. A deliberately different binary fails the control comparison.

[Full game](robot-full.work.json) and [TN](tn-standalone.work.json)
histograms list counts for zero, one, two and three or more entries,
then maximum length. Sizes are base, post-home, terminator and memory
summary bytes. Post-home calls also enter the base classifier. A single
element covers 86% of nonempty base read lists in the game and 84% in
TN. Two elements cover over 98% in each. Start with one element and
measure overflow. Only 48 of 65,487 game snapshots and 23 of 18,626 TN
post-home snapshots requested both home analyses.

The optional allocation sample attributed every request sampled. Of
110,318 game stacks, 20,682 reached `push_unique_mem` and 13,651 reached
`push_unique_range` as the nearest compiler frame. TN had 5,942 and 3,632
of 31,338. There were 220,550 and 62,646 frames outside the executable's
text, including system thread entry points.

## Reproduction

Run from the root with Python 3.12, Rust 1.99 and the [generated game
modules](../../../samples/mr-robot/README.md#build-and-test). Keep assertions
enabled. The serial driver uses POSIX wait4. Use a fresh work directory.
Prepare once and repeat the build steps with a new letter for each change.

```sh
set -eu
p=docs/benchmarks/6502-compiler-performance
w=build/mir-perf
python3 "$p/run.py" "$w" prepare
label=A
mkdir "$w/$label"
cargo build --locked --release --lib --bin actionc --bin actionc-emit
cp target/release/actionc target/release/actionc-emit target/release/libactionc.rlib "$w/$label/"
python3 "$p/run.py" "$w" identify "$label"
python3 "$p/run.py" "$w" images "$label"
python3 "$p/probes.py" "$w" "$label" alloc
python3 "$p/probes.py" "$w" "$label" work
```

Generate A before B. Collect the probes before changing the compiler source.
For a separate Cargo target directory, pass its `release/deps` path as the
last argument of the allocation probe. On Apple silicon use `sample` in
place of `alloc` for a separate allocation stack sample with Apple nm.
The work probe instruments an isolated copy and checks LF and CRLF edits.
It uses the same fixed input and XEX controls as the normal binaries.

After building B, run the following comparison by itself. Each pair gets
a new name. The first letter identifies the preceding build. A remains
the fixed control for every XEX, listing, diagnostic and decision check.

```sh
python3 "$p/run.py" "$w" compare AB
python3 "$p/report.py" "$w" AB
```

The driver collects selector events with routine details restricted to
r0 and checks for truncation. It measures compiler counters separately
from three timed rounds after warm-up, rotating order. A spread above 5%
or slowdown above 2% triggers a reverse-order repeat. Pass all pair names
to the reporter to retain earlier results. For final qualification use
`compare` with A first and `--final` and append the pair name with suffix
`-final` to the report arguments. All jobs require standalone output.

| Build | Source | Change |
|---|---|---|
| A and B | `9d66a132` | Same compiler, independent builds |
| C | `640c8d0d` | Entry flag classification |
| D | `061c4966` | Storage identities |
| E | `4549f2db` | Memory ranges |
| F | `569c985f` | Post-home transfers |
| G | `cca61837` | Callee return values |
| H | `b95bc4a2` | Deferred residence facts |

Use the current benchmark scripts for all revisions. For example, keep
them in a separate checkout and run them from the source tree under test.
Run the final comparison and publish all pairs with the following commands.

```sh
python3 "$p/run.py" "$w" compare AH --final
python3 "$p/report.py" "$w" AB BC CD DE EF FG GH AH-final
```

For the additional RSS check, the [serial driver](../6502-bounded-selection/measure.py)
ran TN once more at each goal in HA order. The `-Os` repeat exceeded
5% spread, so the driver ran it again in AH order. The reporter picks up
`AH-final-tn-standalone-<goal>-repeat.jsonl` automatically. Append
`AH-rss` to the report arguments to include the last `AH-rss.jsonl`
pair. These observations are separate from the main comparison.

## 2. Entry flags

C passes one classification to the ordinary transfer and the extra
entry-flag check. It saves exactly 704,459 classifications in Mr. Robot
and 224,778 in TN. Requests fall by 1,601,766 and 434,203. Both peak live
counts are unchanged. Timings move from 6.217 to 6.173 s and 1.766 to
1.744 s. These small differences are comparable with variation in the
controls. All other analysis counts, selector decisions and images match.

The 12 machine-liveness tests and the standalone integration and VM
checks cover both entry paths, carry and unknown effects, two origins
and the LF and CRLF source variants.

## 3a. Storage identities

D stores the first item of each point or address list inline. A second
distinct item moves the pair to a vector. The operation and memory
summaries remain 568 and 208 bytes. Collection lengths and peak live
bytes match C. Including overflow, requests fall by 19,055,853 for the
game and 5,359,646 for TN. The paired medians fall from 6.202 to 5.934 s
and 1.751 to 1.686 s. Process RSS varies across runs, so check it again
after the range change.

All 31 effects tests passed, including comparisons with forced vector
storage. The standalone home invalidation integration and VM tests passed
for LF and CRLF. Listings, decisions, diagnostics and XEX bytes match A.

## 3b. Memory ranges

E uses the same representation for ranges and borrows the slices for
reviewed accesses. This saves another 12,117,715 requests in Mr. Robot
and 3,123,878 in TN. Both summary sizes, length distributions, analysis
counts and peak live bytes match D. The paired medians fall from 5.913 to
5.745 s and 1.683 to 1.637 s. RSS moves in opposite directions between
cases. All 32 effects tests and both standalone home invalidation checks
passed. Decisions, listings, XEX files and diagnostics match A.

On macOS, run `python3 "$p/cpu.py" "$w" E` separately from timing.
Of 5,450 game and 1,517 TN worker samples, 23.0% and 26.2% still land
in the allocator. Classification accounts for 10.8% and 10.3% inclusive.
The remaining work includes callee solves (18% and 31%) and placement
proposals (32% and 46%). These stacks overlap.

## 4. Post-home analysis

F builds the observable homes and instruction transfers together. Only
opaque reads need to wait for later fixed slots. The two counter names
for collection still count completed sets and transfer maps. The rare
overlap between consumers does not justify retaining a map per snapshot.

Mr. Robot skips 893,419 post-home classifications and 154,745 terminator
classifications. TN skips 143,595 and 25,115. The base classifier also
loses one call per removed post-home classification. Requests fall by
1,417,654 and 150,089. Peak live bytes stay constant. The paired medians
move from 5.744 to 5.672 s and 1.630 to 1.632 s. TN is within noise.

All 22 focused library checks passed, including opaque reads preceding
fixed slots, restricted callers, overlapping arguments, possible writes,
query order, sibling snapshots and rollback. Both standalone home
invalidation checks passed. All control outputs match.

## 5. Callee returns

G takes option 5b. Every reachable return preserves A and N/Z. Reading
the solved outputs removes 665,234 replayed operations in Mr. Robot and
208,116 in TN. Classifications drop by exactly those counts. The number
of routine summaries, graph constructions, preservation solves and block
evaluations stays constant. Requests fall by 606,209 and 178,448, with
unchanged peak live bytes. Medians fall from 5.710 to 5.622 s and 1.635
to 1.607 s. The general site queries remain available.

The 88 analysis tests include full rounds versus scheduled solves,
cycles, edits, indirect accesses, agreement at joins and an unreachable
return. Both standalone consumer checks passed. In a separate observer
build the test assertions compared both return values with the old site
queries for both applications. The work counts above exclude that check.
All control outputs match.

In 4,378 game and 1,229 TN worker samples, block replay now accounts
for 3.8% and 1.6% inclusive. Graph construction accounts for 5.0% and
4.8% across *all* consumers. Placement proposals account for 32.3% and
44.8%. This favors investigating placement before retaining more solver
state or caching callee graphs.

## 6. Placement trials

The macOS profile of G groups samples under `try_proposal` and
`resume_image`. Replaying an image can also occur outside a proposal.
Each column counts samples that contain the indicated frame, so the
columns overlap. For example, emission can call the verifier.

| Standalone `-O2` scope | Samples | Resume core | Callee exits | Residence calls | Storage checks | Verify MIR | Emit with layout |
|---|---:|---:|---:|---:|---:|---:|---:|
| Game proposals | 1,414 | 439 | 328 | 122 | 17 | 229 | 250 |
| Game resumed images | 2,093 | 664 | 527 | 226 | 30 | 397 | 391 |
| TN proposals | 550 | 161 | 199 | 116 | 13 | 138 | 118 |
| TN resumed images | 539 | 161 | 199 | 116 | 13 | 138 | 118 |

Across the whole compile, the game has 581 routine prefix hits and 429
executions. TN has 66 hits and 225 executions. Both accepted a
cross-call placement. The game also accepted a parameter placement.
A separate run compared the whole MIR program, entry stage and origin at
each construction of `ResidenceCalls`. There were 18 distinct inputs for
33 requests in the game and 14 for 27 in TN. Repeats include different
owners and verification boundaries. These totals overstate how often a
single immutable input could safely serve both clients.

The clearest repeats were two checks of the same candidate with deferred
helpers. The verifier already waits for resolved bindings to validate
residence in this case. H uses that same condition before computing the
call facts. Every structural and storage check still runs. No cache,
program comparison or cross-trial state is needed in the compiler.

H removes four of the 33 constructions in the game and two of 27 in TN.
That saves 796 and 434 routine-summary visits, 428,706 and 173,982
allocation requests, and 107,831,572 and 47,139,922 requested bytes.
Peak live bytes remain unchanged. The paired medians fall from 5.568 to
5.508 s and 1.599 to 1.576 s.

All four focused verifier and placement tests passed. They cover
conflicting reservations with deferred helpers, final helper resolution,
smaller, equal, larger and invalid proposals, and successful selection
followed by rejection. Rollback preserves the selected input, emitted
output, memory, costs and trace snapshot. Both standalone parameter and
cross-call home checks passed, as did the output and decision comparisons.
