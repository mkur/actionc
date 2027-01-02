# Compile-time generators for Action!

**Implemented in the modern profile.** A typed `GENERATOR` produces a sequence.
Each `YIELD` contributes one value. The first consumer is a bracketed array
initializer, which runs the generator during compilation. The
[writable display list](../../fixtures/runtime/compile_time_generators.act)
and [integer sine tables](../../fixtures/runtime/generated_sine.act)
use ordinary writable storage. [Kefrens Mode D](../../samples/demoscene/kefrens.act)
combines `CONST` arrays and `AT` placement in an Atari XEX.

The [implementation plan](COMPILE_TIME_GENERATORS_IMPLEMENTATION_PLAN.md)
covers the evaluator, storage and [inferred array lengths](#inferred-array-lengths).

The first applications are ANTIC display lists and sine tables. A display
list mixes repeated instructions with a reference to its own address. A
sine table computes successive samples from local state. Both should be as
cheap to use at run time as handwritten data.

| Question | Language feature | Independent choice |
| --- | --- | --- |
| How are the elements produced? | `GENERATOR` and `YIELD` | Mix generated values and ordinary initializer items. |
| How many elements are there? | Optional bound | Infer the count from the expanded list or specify it explicitly. |
| May the program change them? | `CONST` on an array | Omit it for a writable table. |
| Where do the elements live? | `AT` on initialized storage | Omit it to let the normal layout choose. |

There is one generator declaration. The consuming context determines when
it runs. This leaves room for a later `FOR ... IN` consumer without a second
declaration syntax or a new meaning for `YIELD`.

## A display list with a self-reference

The pure Action! Kefrens demo uses ANTIC mode D. Its display list starts
with three blank instructions. Each of the next 96 instructions tells ANTIC
to fetch the same 40-byte row. ANTIC displays each row twice, giving the
CPU a scanline to paint the next stroke.

```action
USE ATARI.ANTIC

CONST CARD DATA_BASE=$5000
CONST CARD LIST_BASE=DATA_BASE, LINE_BASE=DATA_BASE+$0400
CONST BYTE ROWS=96

BYTE GENERATOR RepeatedRows(BYTE count, CARD screen)
  BYTE i
  FOR i=1 TO count DO
    YIELD(ANTIC.MODE_D+ANTIC.DL_LMS)
    YIELD(BYTE(screen))
    YIELD(BYTE(screen RSH 8))
  OD
RETURN

CONST BYTE ARRAY displayList AT LIST_BASE=[
  ANTIC.BLANK_8 ANTIC.BLANK_8 ANTIC.BLANK_8
  RepeatedRows(ROWS,LINE_BASE)
  ANTIC.JVB <displayList >displayList
]
```

The generator takes a **numeric** screen address. It deliberately emits the
two bytes in the order ANTIC reads them. The initializer owns the final
jump. Its existing [low and high address selectors](../RELOCATABLE_STATIC_INITIALIZER_IMPLEMENTATION_PLAN.md#boundary-ownership)
refer to the first element of the completed list, even if the compiler
also allocates a descriptor for the array.

| Offsets | Count | Bytes after layout at `$5000` |
| --- | ---: | --- |
| 0–2 | 3 | `70 70 70` |
| 3–290 | 288 | `4D 00 54` repeated 96 times |
| 291–293 | 3 | `41 00 50` |

Changing `DATA_BASE` to `$6000` moves the row to `$6400`. The generator
then emits `4D 00 64` for each row, and the address selectors change the
last three bytes to `41 00 60`. The generator only needs the row address.

At the original base of `$5000`, the last byte is at `$5125`. The entire list fits in one 1 KiB ANTIC
display-list region. Checking that hardware constraint belongs to the
demo or a display-list library. Ordinary arrays can cross such boundaries.
With the placement fixed, the program can install the list with
`OS.SDLST=LIST_BASE` and omit the startup call to `BuildList()`.

For a scrolling display, use a mutable `BYTE ARRAY` with the same initializer
and update the screen address bytes during play. The existing
[fine scroller](../../samples/inline-asm-fine-scroll.act) demonstrates why
generated data must remain writable when the declaration permits it.

## A sine table with a natural period

```action
BYTE GENERATOR SineWave(BYTE stride,radius)
  BYTE phase
  phase=0
  DO
    YIELD(BYTE(INT(radius)+SIN256(phase,radius)))
    phase==+stride
  UNTIL phase=0
  OD
RETURN

BYTE ARRAY height(32)=[SineWave(8,4)]
BYTE ARRAY sine64(64)=[SineWave(4,48)]
```

The phase is an eight-bit local. Addition wraps at 256 even though the
compiler knows every input. An odd stride visits all 256 phases. A stride
of eight produces 32 samples. A zero stride yields the first sample once
and stops. The radius is also the vertical offset. Radii through 127 keep
the entire wave in byte range. The explicit `BYTE` cast wraps larger sums.

These arrays reproduce the literal bytes in [manual listing 9–4](../../manual/chapters/09-arrays.md#plotting-an-enemy-flight-path)
and the [original Plasma table](../../fixtures/runtime/plasma_startup.act). To duplicate a period,
write `[SineWave(13,22) SineWave(13,22)]` in a 512-element array.
Each call starts with fresh locals.

[Plasma](../../samples/demoscene/plasma.act) generates a full page of four
64-sample cycles so its two byte indices can wrap independently. It also
generates the two luminance ramps and hue page as `CONST` arrays. Both
display lists use the same generator for the rows, then each initializer
appends a jump to the other list. The lists remain writable so the CPU
can change the address on each scanline of the inactive list.

[Unlimited Bobs](../../samples/demoscene/unlimited-bobs.act) combines a
`CARD GENERATOR` for the 192 bitmap row offsets with byte generators for
the lists, aligned sprites, paths and fades. Each fixed display list
references the same movable status string with `<status+1 >status+1` to
skip its length byte. Relocating the program changes those operands while
each list's final jump still points back to its own fixed start.

Kefrens places its two sine tables at page-aligned offsets from `DATA_BASE`.

```action
CONST BYTE ARRAY fast AT DATA_BASE+$0500=[SineWave(13,22)]
CONST BYTE ARRAY slow AT DATA_BASE+$0700=[SineWave(3,46)]
```

### Integer trigonometry

`SIN256` and `COS256` take a `BYTE` phase and a `BYTE` amplitude and
return a signed `INT`. One turn is 256 units. For phase `p` and amplitude
`a`, define the results mathematically as follows.

```text
SIN256(p,a) = round(a × sin(2πp / 256))
COS256(p,a) = SIN256((p + 64) mod 256, a)
```

Round once to the nearest integer, with exact halves away from zero.
For amplitude 100, the sine at phases 0, 64, 128 and 192 is 0, 100, 0
and −100. The signed result matters when adding a bias.

Both operations run during compilation. Generator arguments and locals
can supply the inputs. Elsewhere both inputs must be constant, even in a
routine. For example, `CONST low=SIN256(192,255)` gives −255.
Use an explicit `BYTE` cast to narrow a wider argument. Existing declarations
named `SIN256` or `COS256` take precedence.

The compiler reflects a 65-entry quarter wave scaled by `2^24`, multiplies
by the amplitude, rounds the magnitude and applies the sign. The
[table generator](../../tools/generate_trig256.py) builds the samples by
bisecting arcs. Its `--check` mode compares the Rust evaluator with direct
high-precision sine and cosine series for every input pair. Compilation
uses integer arithmetic throughout and adds no target REAL dependency.

### Motion and cost in Kefrens

The original `BuildWave` computed a slope-limited parabola. A mathematical
sine changes the artwork. At the old radii of 23 and 45, 18 of the 24,320
adjacent pairs across 256 frames move by 12 pixels. A 13-pixel stroke then
overlaps the preceding stroke by only one pixel. Radii **22 and 46** keep
the range 0–136 and limit the step to 11 pixels, preserving at least two
pixels of overlap. The [VM test](../../tools/vm-runtime-tests/tests/kefrens.rs)
checks the full cycle against an independent sine calculation.

With one period per table, use two wrapping byte indices in `PrepareFrame`.
The raster loop still reads the same 96 prepared positions.

```action
  f=fastPhase
  g=frame
  FOR i=0 TO ROWS-1 DO
    positions(i)=fast(f)+slow(g)
    f==+1
    g==+1
  OD
```

Here `i`, `f` and `g` are `BYTE` locals. Keep the original phase advances
of 59 and 1 per frame. The two tables replace the runtime wave builder,
its 256-byte scratch array and the two zero-page window pointers.

The [continuous demo](../KEFRENS_MODE_D.md#timing-and-checks) occupies
1,395 XEX bytes with standalone MIR6502 at `-O2`. The two 256-byte tables
and the 294-byte list load directly into their final locations.

The following **literal-array experiments** used the Mode D sample at
`95d277a6` on `feature/kefrens-bars`.
The display list was still built at startup. The compiler chose the literal
tables' addresses. These results isolate the wave-table decision and give
no size guarantee for the final placed program.

| Wave storage | Standalone `-O2` XEX | First-frame setup, maximum CPU cycles | Repeat / fetch cycles |
| --- | ---: | ---: | ---: |
| Original runtime builder | 1,157 bytes | 3,919 | 65 / 41 |
| Two 512-byte tables with duplicate periods | 1,824 bytes | 3,967 | 65 / 40 |
| Two 351-byte tables with 95 trailing samples | 1,502 bytes | 3,967 | 65 / 40 |
| Two 256-byte tables with wrapping indices | 1,268 bytes | 4,572 | 65 / 40 |

The VM ran cartridge and standalone builds at `-O2` and `-O3` for 256 frames.
It counts CPU cycles without ANTIC DMA. Explicitly incrementing the two
indices kept setup within 5,200 cycles. Recomputing both indices from phase
plus row on every iteration exceeded that budget in a separate trial.

## Language contract

Generated initializers, `CONST` arrays and initialized `AT` arrays apply
to one-dimensional arrays at module scope. A bound is optional.

```text
generator       := scalar GENERATOR name "(" parameters? ")" body RETURN
yield-statement := YIELD "(" expression ")"
array           := CONST? scalar ARRAY name ("(" count ")")? (AT address)? "=" "[" items "]"
item            := existing-initializer-item | generator-name "(" arguments? ")"
scalar          := BYTE | CHAR | CARD | INT
```

- Recognize `GENERATOR`, `YIELD` and `AT` contextually. Keep existing
  identifier uses, list separators, qualified names and ordinary routine
  syntax. A generator follows routine declaration and visibility rules.
  An array declaration after the routine belongs to the enclosing module.
- Resolve each call by symbol identity. A generator invocation occupies
  one item syntactically and contributes zero or more elements in source
  order. Require the generator result type to match the element type.
  Ordinary function calls and array indexing cannot supply sequences.
- Use `[SineWave(8,4)]` even for a single call. This keeps `=address` available
  for existing array views and allows mixed lists without a second form
  for generator calls. Arguments must be compile-time scalar expressions.
- Evaluate arguments once and give each invocation fresh parameter and
  local storage. `YIELD(expr)` evaluates the expression once, applies the
  declared result conversion, appends one element and continues at the
  following statement. A bare `RETURN` ends this invocation, including
  from inside a loop. A return value is invalid.

### Inferred array lengths

Count **elements after expansion**. Each literal, constant, address
selector or executed `YIELD` contributes one element. A call may yield
none. The Kefrens display list has three blanks, 288 row bytes and three jump
bytes. Both `ELEMENTS(displayList)` and `SIZEOF(displayList)` give 294.
Each sine table has 256 elements. Writing `fast(256)` remains useful
when the algorithm requires a full period. A change to an even stride
would then produce a compile-time error for a short table.

| Initializer | Bound omitted | Bound supplied |
| --- | --- | --- |
| Generated list, `CONST` array or initialized `AT` array | Infer the final count. | Require an exact match. Report the first excess element or a short result at the closing bracket. |
| Ordinary writable scalar array with a literal list | Infer the count from the list. | Keep existing initialization rules, including zero fill for a short list. |

The [manual’s example](../../manual/chapters/09-arrays.md#declaring-a-buffer)
`CARD ARRAY goals=[250 600 900]` allocates three words.
`ELEMENTS(goals)` gives 3 and `SIZEOF(goals)` gives 6.
Both queries fold at compile time. They describe the original backing
even if a writable array is later rebound. They give no guarantee about
the capacity of the new destination.

For generated, `CONST` and placed arrays, use the same storage and
rebinding rules as if the inferred count had been written explicitly.
For ordinary lists, preserve existing programs. For example, a writable
`BYTE ARRAY colors=[2 4 6]` retains its assignable base even though
`ELEMENTS(colors)` now gives 3.

Inference applies to one-dimensional scalar arrays with bracketed
initializers wherever that form is legal. The existing element types
and module-scope restriction on generators, `CONST` and `AT` stay in force.
An explicit bound must still be valid. A failed bound expression cannot
fall back to inference. Leave compatibility mode, uninitialized pointer
cells, `=address` views, parameters, strings, aggregate initializers and
multidimensional shapes unchanged.

Expand each invocation once, in source order, under the same work budget.
For an omitted bound, check the growing byte extent before appending
each element. Reject an empty expansion and retain the 1–65,535 byte
limit for generated, read-only and placed arrays. Apply the target's
size limits and validate the entire `AT` range using the final count.
Discard partial results on failure.

The array's identity is available before its length. This permits
`<displayList` and `>displayList` because each selector reserves one
byte regardless of its eventual value. Diagnose a circular dependency
if expansion needs the very count it is computing, as in
`BYTE ARRAY a=[Fill(ELEMENTS(a))]`.

### What may execute during compilation

Allow scalar parameters, local scalar variables, visible numeric constants,
assignments, compound updates, integer expressions, comparisons, casts,
`SIN256`, `COS256`, `IF`, `FOR`, `WHILE`, `DO ... UNTIL`, `EXIT`, `YIELD`
and bare `RETURN`.
Use the existing [integer semantics](../SEMANTIC_INVARIANTS.md#arithmetic-migration-policy)
and [loop rules](../SEMANTIC_INVARIANTS.md#control-flow-scope). A `FOR` assigns
the start before evaluating the inclusive limit once. Require a constant
nonzero step initially. `EXIT` leaves the innermost loop.

Reject reads of uninitialized locals, mutable globals, array contents,
volatile storage, pointers, addresses, assembly, ordinary runtime calls,
recursion and nested generator calls. Check the entire body for unsupported
constructs. Evaluate only the selected control-flow path. A fault during
evaluation, such as a zero divisor, fails the initializer.

Bound the work of **each complete initializer**, including invocations that
never yield. Charge statement execution, expression evaluation and every
loop test or backedge against a deterministic limit. The limit must be
independent of host speed, optimization level and target instruction count.
The current limit is 1,000,000 units, with one unit per operation above.
On failure discard the partial image. Point to the offending statement
and the call site, with the array name and next zero-based output index.

For example, `BYTE ARRAY short(31)=[SineWave(8,4)]` fails on the 32nd
yield. A useful diagnostic is `SineWave would write short[31] beyond the
declared 31 elements`. A 33-element destination instead fails after the
whole list ends. Another item could have supplied the missing element.

## Storage and addresses

### Read-only arrays

An ordinary generated array is writable. `CONST BYTE ARRAY` introduces
addressable, initialized storage with a read-only binding and read-only
elements. [Scalar constants](CONST_EXPRESSIONS_IMPLEMENTATION_PLAN.md#language-contract)
remain storage-free. An indexed read at run time is legal. An element
assignment, compound update, descriptor rebinding or use as a writable
argument is an error.

Allow low and high address selectors in static initializers and use of
the backing address as a numeric hardware address. Reject implicit decay
to a writable pointer or mutable array parameter. Raw addresses, aliases,
DMA and machine code can still change physical RAM. Preserve conservative
memory effects across these operations. The declaration alone gives no
proof that a load may be folded or hoisted. ROM placement and general
read-only pointer types are separate decisions.

### Initialized placement

On Atari, `BYTE ARRAY page(256)=$6000` views existing memory. It emits
no initial page contents. `BYTE ARRAY page(256) AT $6000=[...]` owns an
initialized range whose first element loads at `$6000`. The same placement
rules apply with `CONST`. Any descriptor lives separately. The range
length is the element count times the target element width.

Resolve `AT` from a constant address. Check the full range without
wrapping, reject overlapping owned images and conflicts with code or
reserved loader ranges, and preserve explicit addresses when the program
origin moves. An existing view creates no second load range. An explicitly
placed image remains observable even when hardware is given only its
numeric address. Retain it when eliminating unused declarations.

The first placement contract is for Atari XEX output. Put the initialized
bytes in the load image, with matching map and listing ranges. Keep the
program entry and loader vectors intact. For formats that cannot represent
the requested placement, issue an explicit diagnostic. Unplaced generated
arrays follow each target's existing initialized-array layout.

`CodegenOutput.bytes` contains the main segment. References within it
keep their original offset convention. `additional.segments` stores fixed
images in ascending address order. Cross-record relocations identify both
endpoints as offsets in the main segment or absolute addresses. A launcher
shifts only the offsets. The XEX writer emits one marker, the main segment,
each fixed image and finally `RUNAD`. The measured size includes four
header bytes per fixed image. No bytes are emitted for gaps.

`--emit-map` reports the fixed ranges. MADS listings use a separate `ORG`
for each one and retain references to `ACTIONC_ORIGIN` where required.
Use `--emit-load` to write the full XEX. `--emit-code` cannot represent
these records and reports an error. On Atari, `$FFFF` is a header marker
and cannot start a record. A record starting earlier can end at `$FFFF`.

## Compiler boundaries

1. **Parser and semantic analysis.** Preserve generator declarations,
   yield expressions and initializer calls as structured syntax with spans.
   Resolve names, bind stable identities, check types and effects, and
   distinguish placement, mutability and extent. Bind an array's identity
   before resolving references to its own backing.
2. **Semantic analysis and SemIR.** The evaluator uses typed operations
   with locals keyed by symbol identity. Named modules resolve dependencies
   on array lengths, constants and generator bodies on demand. Record the
   validated count with the expansion by destination symbol. Reuse it for
   layout queries, SemIR and the backing extent. For ordinary literal lists,
   preserve [existing rebinding rules](../SEMANTIC_INVARIANTS.md#array-semantics)
   and [descriptor layout](../NIR_TARGET_SHAPE.md#static-data) for previously
   unsized initialized arrays. Knowing their count must never add a
   runtime size word or remove an assignable pointer cell. SemIR builds the
   ordinary static image from the checked expansion. Keep the producing span for
   diagnostics. Compute symbolic item offsets from the expanded sequence.
   In the example the two selectors land at offsets 292 and 293. A
   generator has no runtime entry, ABI or frame.
3. **NIR.** Receive the resolved backing, image and storage facts.
   [Data images](../NIR_TARGET_SHAPE.md#static-data) retain logical integer
   and address fragments until target projection. Distinguish an owned
   placed image from an absolute view. Verify extents, fragment bounds,
   target identities and consistent placement. No executable generator
   call, yield, source expression or unresolved name may survive.
4. **Backends and emission.** Classic codegen and NIR lowering consume the
   same resolved initializer. MIR uses verified storage facts. Emission
   binds final addresses, applies target byte order and writes the load
   ranges. Keep all evaluation and language rules out of the backends.

## Evidence required for acceptance

- For inferred bounds, compare the Kefrens display list and both waves
  with their explicitly sized versions. Require identical backing bytes,
  relocations and XEX load ranges. Check `ELEMENTS` and `SIZEOF` on byte
  and word lists, including ordinary writable arrays before and after
  rebinding. Preserve existing descriptor sizes and short-list padding.
- Cover a zero-yield call inside a nonempty list, an empty expansion,
  a circular length dependency, the last legal element and the first
  overflowing one. Check an inferred placed image ending at `$FFFF` and
  one extending past it. Keep explicit count mismatches as errors.
- Compare generated and literal forms for the manual and Plasma tables,
  mixed lists, repeated calls, zero yields, early returns, integer wrap
  and word elements on targets with different byte order. Exercise the
  same inputs with LF and CRLF line endings.
- Check errors for wrong element type or count, illegal effects, arithmetic
  faults, unbounded execution, forbidden writes and placement conflicts.
  Ensure a failed expansion cannot silently become zero-filled storage.
- Inspect the Mode D list at `$5000` and at a second placement. Check the
  two relocation offsets, the final jump target, all 96 row addresses,
  lack of overlapping load segments and absence of runtime generator code.
- Recheck the combined demo over 256 frames on both Atari runtimes at
  `-O2` and `-O3`. Verify each pixel against an independent sine reference,
  the two-pixel overlap, display restoration and four ordered row writes
  during each paint with none during fetch. Keep the existing 5,200-cycle
  setup budget and 85/45-cycle repeat/fetch limits. Check PAL and NTSC
  output before publishing new timing or visual claims.

## Future consumers

The same typed sequence could later feed a [labeled DATA block](../SYNTAX_EXTENSIONS.md#labeled-data-blocks),
another generator or a runtime `FOR ... IN` loop. Each consumer needs its
own rules for encoding, permitted effects and lifetime. Runtime iteration
does not follow automatically from compile-time evaluation, especially for
intrinsics with no target implementation. Symbolic generator arguments,
resumable instances and general compile-time functions remain open extensions.
