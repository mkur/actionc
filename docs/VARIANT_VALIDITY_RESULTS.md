# Reusing variant validity on standalone MIR6502

The [six-slice plan](VARIANT_VALIDITY_IMPLEMENTATION_PLAN.md) reduced
checked Run by **219 XEX bytes and 11,681 cycles** at `-O2` and **213
bytes and 10,283 cycles** at `-Os`. All 14 matched Koala builds shrank
and used fewer cycles on `ISLAND.PIC`. The shipped readers, language,
object layout and calling convention are unchanged.

## Where the savings came from

| Checked Run | `-O2` XEX | `-O2` cycles | `-Os` XEX | `-Os` cycles |
| --- | ---: | ---: | ---: | ---: |
| [Baseline](Action_2027/TYPED_RESULT_OPTIMIZATION_RESULTS.md#matched-standalone-builds) `35c13bdf` | 7,310 | 948,152 | 6,796 | 1,410,261 |
| Single nested dispatch `08de2de9` | 7,285 | 937,980 | 6,771 | 1,400,089 |
| Fresh destinations and local intervals `45500572` | 7,142 | 937,869 | 6,631 | 1,399,978 |
| Active fields before forwarding `d70414e3` | 7,142 | 937,869 | 6,631 | 1,399,978 |
| Direct return summaries `f26a3c41` | 7,091 | 936,471 | 6,583 | 1,399,978 |

Checking only the selected payload in `Decode` saved 10,172 cycles
at both goals. Most of the remaining gain was in code size. The
`-O2` selector still accepted both buffered reads in Run. Every byte
read on this input used the buffer directly. At `-Os` both expansions
still increased occupied extent, so the calls remain.

## Copied result

The [compiler test](../tests/nir_subregion_constants.rs) follows
`LET a=Next(mode)`, `LET b=a` and an exhaustive two-arm `CASE b`.
The direct producer constructs `FAILED(37)` for zero and `OK(mode+1)`
otherwise. The indirect version calls through a function pointer.

The VM probe placed output and mode at `$0600` and `$0601` and allowed
a returning Error vector. Counts cover the caller through its output
store at `-O2`. Each pair shows mode 4 followed by mode 0. All three builds
produced 5 and 37 respectively.

| Producer | Comparisons in caller NIR | Executed `CMP` | Executed conditional branches |
| --- | ---: | ---: | ---: |
| Direct, baseline | 6 | 3 / 4 | 5 / 6 |
| Indirect, final | 3 | 2 / 2 | 3 / 3 |
| Direct, final | 1 | 1 / 1 | 1 / 1 |

A zero test can branch on the flags from a load. Counting only `CMP`
would miss that check. The local analysis removes the second pair of
bounds checks and the redundant unmatched test. The direct return proof
removes the first pair too. The call and both outcomes remain.

## Matched Koala builds

The [standalone harness](../tools/vm-runtime-tests/tests/support/typed_koala.rs)
builds the original flag reader and changes one reader boundary at a
time. Deltas use the corresponding [baseline row](Action_2027/TYPED_RESULT_OPTIMIZATION_RESULTS.md#matched-standalone-builds).
Span is the selected final layout's occupied end minus `$3000`, including
deferred arrays. Private bytes count emitted compiler value homes.
Cycles and routine entries are for `ISLAND.PIC` except for the split
length column. Each reader entered `ReadRun` 916 times and `Refill` twice.
Compile times are medians of three release runs through `compile_file`
on the same host. Small timing differences are inconclusive.

| Goal | Reader | XEX | Δ bytes | Span | Private | Cycles | Δ cycles | Split cycles | NextByte / ReadByte | Compile ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `-O2` | Flags | 6,160 | -177 | 8,454 | 159 | 1,126,299 | -11,681 | 95,183 | 0 / 1,398 | 368.0 |
| `-O2` | Header `CASE` | 6,645 | -235 | 8,939 | 187 | 1,127,037 | -11,699 | 95,921 | 0 / 1,398 | 407.2 |
| `-O2` | Header `?` | 6,667 | -201 | 8,961 | 187 | 1,127,027 | -11,681 | 95,911 | 0 / 1,398 | 403.2 |
| `-O2` | Run `CASE` | 6,930 | -287 | 9,224 | 207 | 1,377,713 | -24,281 | 96,279 | 1,398 / 1,398 | 446.7 |
| `-O2` | Run `?` | 7,091 | -219 | 9,385 | 199 | 936,471 | -11,681 | 95,640 | 0 / 0 | 443.6 |
| `-O2` | Length `CASE` | 7,256 | -368 | 9,548 | 229 | 1,377,713 | -24,281 | 96,317 | 1,398 / 1,398 | 488.7 |
| `-O2` | Length `?` | 7,461 | -228 | 9,753 | 213 | 935,603 | -12,549 | 95,336 | 0 / 0 | 477.2 |
| `-Os` | Flags | 5,836 | -174 | 8,130 | 159 | 1,172,698 | -10,283 | 95,388 | 0 / 1,398 | 1,769.4 |
| `-Os` | Header `CASE` | 6,287 | -232 | 8,581 | 187 | 1,173,416 | -10,301 | 96,106 | 0 / 1,398 | 1,943.2 |
| `-Os` | Header `?` | 6,301 | -195 | 8,595 | 187 | 1,173,406 | -10,283 | 96,096 | 0 / 1,398 | 1,955.6 |
| `-Os` | Run `CASE` | 6,557 | -284 | 8,851 | 207 | 1,413,438 | -22,883 | 96,450 | 1,398 / 1,398 | 2,090.1 |
| `-Os` | Run `?` | 6,583 | -213 | 8,877 | 203 | 1,399,978 | -10,283 | 96,422 | 1,398 / 1,398 | 2,091.2 |
| `-Os` | Length `CASE` | 6,873 | -365 | 9,165 | 229 | 1,413,438 | -22,883 | 96,438 | 1,398 / 1,398 | 2,195.0 |
| `-Os` | Length `?` | 6,870 | -210 | 9,162 | 219 | 1,398,966 | -9,463 | 96,372 | 1,398 / 1,398 | 2,154.8 |

## Proof boundaries and checks

- [SemIR](../src/semantic/ir/aggregate.rs) validates active fields before
  binding, including ignored fields. Guards and complex patterns keep early
  checking. The fresh Atari binding receives a whole copy after validation.
- [NIR](../src/nir/subregion_constants.rs) uses unsigned byte intervals
  only in unexposed private captures. It follows at most eight blocks
  back from a comparison along a single predecessor chain, stopping at
  writes and barriers. Checks run before copy forwarding can obscure
  the snapshot. An unknown incoming value loses the fact.
- [Return analysis](../src/nir/subregion_constants/returns.rs) visits
  direct callees first and limits call chains to 16 routines. The proof
  is numeric and per byte. An outer tag supplies no evidence about an
  active nested tag. Calls clear earlier storage facts even when every
  normal return supplies a known result. Unknown, recursive, indirect,
  external and opaque cases keep the necessary checks.
- Four optimized fixtures changed intentionally. `nested_patterns` and
  `typed_checked_payload` drop redundant dispatch edges after local
  validation. `generic_types` and `typed_error_propagation` drop tests
  proved by direct returns. Raw fixture output stayed unchanged.
- Focused compiler tests cover all four layouts for shared operations,
  verifier checks, repeated optimization, joins, loops, independent copies
  and effect barriers. The NIR sweep passed all 54 inputs. The 26 standalone
  VM checks covered both optimization goals, returning Error handlers,
  self-copy, overlap, guard mutations, volatile reads, buffered input,
  truncation, device errors, screen contents and cleanup.

### Routine-static re-entry

Re-entry while evaluating an argument to a fresh initializer passes,
including failure before publication. A separate probe of a recursive
aggregate-returning function reproduced an existing Atari ABI limitation
on both the baseline and final compilers. The inner invocation overwrote
the routine-static hidden result pointer. The outer caller saw an invalid
tag and raised Error 105. Recursive producers receive no return proof.
The plan leaves that calling convention unchanged.
