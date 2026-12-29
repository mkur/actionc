# Standalone MIR6502 compiler performance

29 December 2026 · [Refactor](../../MIR6502_COMPILER_PERFORMANCE_REFACTOR.md)
· [Plan](../../MIR6502_COMPILER_PERFORMANCE_IMPLEMENTATION_PLAN.md)
· [Paired timings](timing.csv) · [Work per build](work.csv)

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

In G, 1,387 game and 539 TN worker samples were inside a resumed
placement image. The table counts inclusive frames within proposals.
Verification can run during emission, so the columns overlap.

| Standalone `-O2` | Resume core | Callee exits | Verify bindings | Emit with layout | Prefix hits / executions |
|---|---:|---:|---:|---:|---:|
| Full game | 439 | 328 | 229 | 250 | 581 / 429 |
| TN | 161 | 199 | 138 | 118 | 66 / 225 |

Prefix counts cover the full compile. The game accepted a parameter
placement and a cross-call placement. TN accepted a cross-call placement.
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
