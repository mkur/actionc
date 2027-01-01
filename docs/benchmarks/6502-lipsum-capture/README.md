# Lipsum's redundant string pointer capture

1 January 2027 · `36919140` · Standalone MIR6502

**Keep both VM assertions.** At `36919140`, default `-O2` saved a pointer
that the renderer never read. The [fix](#verified-fix) saves **10 bytes
and 264 CPU cycles per screen**.
All 7,680 framebuffer writes still have the correct addresses, values and
order. The missing optimization belongs in MIR6502 entry generation.

## What survives optimization

[Run](../../../samples/benchmarks/bench/lipsum.act#L26-L32) calls
`WriteGraphics8(BYTE x,y, STRING text)` once per row with the same counted
string. Optimized NIR retains the signature and the call argument. Both
reads in the body already use the literal directly. The emitted code loads
the length with `LDA literal` and the character with an indexed absolute load.

The four argument bytes arrive in A, X, Y and `$A3`. The renderer needs
`x` and `y`. In the stock display test at origin `$3000`, it also executes
these three instructions on entry.

```asm
STY $3040     ; low byte of text     3 bytes, 4 cycles
LDA $A3       ; high byte of text    2 bytes, 3 cycles
STA $3041     ;                       3 bytes, 4 cycles
```

The stores occupy eight bytes of code together with the load. Their
destination occupies two more bytes of ordinary RAM. The fixed locals
at `$E0–$E7` retain their declared addresses. Each of the 24 calls pays
11 extra cycles, independent of how many characters are drawn.

## When it changed

The same isolated stock display source at `$3000` produced these results.
The pass count is the trace's `work.materializations`. XEX sizes include
the 12 bytes of load-file overhead.

| Compiler and selection | Trace policy | Passes | Renderer bytes | XEX bytes |
|---|---|---:|---:|---:|
| `d0b5d942` default | Established | 3 | 265 | 845 |
| `d0b5d942` built with `ACTIONC_MIR6502_SELECTION=pool` | InitialZeroPage | 1 | 273 | 855 |
| `9f0adc33` default | InitialZeroPage | 1 | 273 | 855 |
| `0b4c10eb` default | InitialZeroPage | 1 | 273 | 855 |
| `b8516773` default | CalleeFirst | 1 | 273 | 855 |
| `36919140` default | CalleeFirst | 1 | 273 | 855 |
| `36919140` with experimental early removal | CalleeFirst | 1 | 265 | 845 |

`9f0adc33` made the existing pool behavior the default for eligible
standalone `-O2` requests. Switching to callee-first in `b8516773` left
the XEX byte-identical. Neither switch required a fallback for Lipsum.

## Why the two test configurations differ

The [VM tests](../../../tools/vm-runtime-tests/tests/home_admission.rs#L145-L247)
toggle `enable_parameter_home_selection`. Turning it off also fails the
[standard preset check](../../../src/mir6502/parameter_homes/initial.rs#L21-L44)
and changes the placement algorithm.

- [Established placement](../../../src/mir6502/parameter_homes.rs#L216-L235)
  tries [unused capture removal](../../../src/mir6502/parameter_homes/unused.rs)
  even with parameter placement disabled. The trace accepts the trial,
  reducing the stock XEX from 855 to 845 bytes.
- [Initial zero-page discovery](../../../src/mir6502/parameter_homes/initial.rs#L46-L94)
  calls `joint_candidate` directly, bypassing the
  [unused capture alternative](../../../src/mir6502/parameter_homes/inventory.rs#L246-L284).
- The [callee-first walk](../../../src/mir6502/parameter_homes/cross_call.rs#L483-L518)
  uses its own [direct capture cleanup](../../../src/mir6502/parameter_homes/direct.rs#L11-L26)
  for one or two incoming bytes. The [write-only cleanup](../../../src/mir6502/materialize/abi.rs#L102-L124)
  has the same width limit. Neither covers this four-byte frame. The
  scheduled path never applies the existing three- and four-byte rule here.

With small-leaf inlining disabled on both sides to hold the policy at
Established, toggling parameter placement produced identical XEX files.
The stock `-Os` and `-O3` controls at `$3000` also matched that smaller image.

## Standalone checks

```sh
cargo test --locked --release --manifest-path tools/vm-runtime-tests/Cargo.toml \
  --features atari-test/standalone --test home_admission lipsum
```

Both tests stop at the storage assertion on `36919140`. A diagnostic copy
logged the symbol instead, retaining the direct-load checks and VM write
comparisons. Cycles cover the call to the isolated program, including
screen setup where applicable. Traced and untraced output bytes agreed.

| Display and origin | Default `text` | Default cycles | Established cycles | Writes checked per run |
|---|---|---:|---:|---:|
| Fixed screen, `$3000` | `$302E` | 3,809,959 | 3,809,695 | 7,680 |
| Graphics(24), `$3000` | `$3040` | 3,900,868 | 3,900,604 | 7,680 |
| Graphics(24), `$41C7` | `$4207` | 3,900,868 | 3,900,604 | 7,680 |

In an isolated compiler copy, I applied `unused::propose` after MIR lowering
for callee-first requests with bounded local aliases. Both unmodified tests
passed. All three XEX files matched the established images byte for byte
with one materialization and no fallback. The full standalone `-O2` listings
also showed the two stores disappear while both direct reads remained.
[suite.act](../../../samples/benchmarks/suite.act) shrank from 7,528 to
7,518 bytes and [suite-compat.act](../../../samples/benchmarks/suite-compat.act)
from 5,721 to 5,711 bytes. The full runners were compiled only.

## Verified fix

The [scheduler](../../../src/mir6502/parameter_homes/cross_call.rs) now checks
unbound three- and four-byte direct frames after choosing live homes and
before generating entry code. It marks unused private cells `ParamAbiOnly`.
The [capture builder](../../../src/mir6502/abi/param_capture.rs) preserves
later argument offsets. Caller evaluation and the five-byte `SArgs` boundary
stay unchanged.

The initial allocator uses the numeric ranges from the original scan.
While inline frames can still move, a fixed declaration or explicit access
overlapping the ordinary storage budget disables this extra removal for
the program. An incomplete inventory also keeps the captures. The
[integration cases](../../../tests/mir6502_parameter_homes.rs) check
address exposure, fixed declarations, decoded reads and opaque assembly.
The [VM cases](../../../tools/vm-runtime-tests/tests/home_admission.rs)
check argument order, a read at `$3003` and the `SArgs` boundary.

All three scheduled runs matched the established XEX byte for byte with
one materialization and no fallback. Each renderer was 265 bytes and made
7,680 correct writes. The fixed screen took 3,809,695 cycles. Graphics(24)
took 3,900,604 cycles at each origin. Both complete runners reproduced the
experimental size reductions.
