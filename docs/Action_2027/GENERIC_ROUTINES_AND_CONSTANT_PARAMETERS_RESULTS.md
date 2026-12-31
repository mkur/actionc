# Generic routine qualification on Atari MIR6502

The [design](GENERIC_ROUTINES_AND_CONSTANT_PARAMETERS_DESIGN.md) specializes
routines during semantic analysis. On these examples the resulting stack
and queue operations cost exactly as much as their handwritten equivalents.

## Standalone execution

Each row gives the measurements for **both** builds. The paired programs
agree in all four columns. Sizes are bytes. Operation code sums the listing
ranges for clear, push and pop or put and get. It excludes the driver,
runtime and any separately outlined code. Data counts the linked area from
the $3000 origin to the first routine, including private storage and spills.
It excludes zero page and fixed-address objects.

| Program | Goal | XEX | Operation code | Data | VM cycles |
| --- | --- | ---: | ---: | ---: | ---: |
| Byte and word stacks | -O2 | 1046 | 472 | 40 | 10832 |
| Byte and word stacks | -Os | 1074 | 495 | 47 | 11702 |
| Record stack | -O2 | 747 | 489 | 47 | 890 |
| Record stack | -Os | 726 | 468 | 47 | 890 |
| One-entry ring | -O2 | 802 | 449 | 7 | 1930 |
| One-entry ring | -Os | 802 | 449 | 7 | 1930 |
| 256-entry ring | -O2 | 793 | 449 | 7 | 197463 |
| 256-entry ring | -Os | 793 | 449 | 7 | 197463 |

The [stack driver](../../fixtures/runtime/generics/exercise.act) checks
empty and full transitions, LIFO order, guards and reuse. Its rejected
byte push calls the item producer exactly once. Each stack uses 17 bytes.
The [record case](../../fixtures/runtime/generics/record.act) changes the
original point after pushing it and reads back the saved copy through
another import alias.

The [queue driver](../../fixtures/runtime/generics/fifo.act) uses six bytes
of counters plus one byte per item. It drains in FIFO order after wrapping
and leaves both guards intact. CPU stepping from JSR through RTS on the
256-entry queue gave the same costs in both builds at both goals. The first
put took 350 cycles, the put that wrapped the tail took 367, a full put
took 62, the first successful get took 332 and an empty get took 54.
These figures exclude caller argument preparation.

The record images match byte for byte. The other pairs place routines in
different orders and therefore have different addresses. The signatures
carry the original value arguments only. The listings show direct calls,
with no capacity parameter, wrapper or runtime type descriptor. Both
versions of the mixed stack at -Os include a six-byte outlined routine.
The larger -Os image is common to both versions.

## Repeated requests

The [generator](../../tests/support/generic_scale.rs) stores every result
of a constant-only Next call at $0600 onward. All keys use the same source
body. Semantic counts are taken before optimization. The last two columns
are median milliseconds for nine release compiler invocations per goal
after one warm-up, including process startup and file I/O on Apple silicon.
Times are observations, not test thresholds.

| Calls | Keys | Body checks | XEX | OWN bytes | VM cycles | -O2 ms | -Os ms |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 1 | 1 | 36 | 1 | 51 | 6.65 | 6.68 |
| 32 | 1 | 1 | 222 | 1 | 1012 | 8.83 | 9.34 |
| 32 | 32 | 32 | 625 | 32 | 1012 | 16.11 | 16.41 |

Sizes and cycles agree across goals. Each additional channel costs twelve
bytes of code and one private counter. The repeated calls produce 1 through
32. The distinct calls each produce 1. The 403 extra bytes are exactly 31
more copies of the code and counter. No code sharing between different keys
was attempted.

## Reproduction

The compiler measurements used revision `3b3f3d3c` and the
[standalone fixtures](../../fixtures/runtime/generics). The library now
lives beside the [published game](../../samples/generic-routines/game.act).
Pass `--module-path samples/generic-routines` when building a fixture
that imports `STACKS`. Build the compiler with
`cargo build --locked --release --bin actionc`. Compile each file with
`--mode mir6502 --runtime standalone` and each goal. Use `--listing` in
a separate invocation for layout inspection. The VM loads the XEX and
stops on reaching $07F0. Its cycle counts cover the complete driver.

```sh
python3 tools/test-standalone.py --test generic_routines
cargo test --locked --manifest-path tools/vm-runtime-tests/Cargo.toml \
  --test generic_routines -- --nocapture --test-threads=1
```
