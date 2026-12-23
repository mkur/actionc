# MIR6502 multiplication experiments

[Design](../../MIR6502_MULTIPLICATION_SPECIALIZATION_DESIGN.md) ·
[Implementation plan](../../MIR6502_MULTIPLICATION_SPECIALIZATION_IMPLEMENTATION_PLAN.md)

## Two-set-bit constant trial

Use the combined compiler at `b7e69e76` as the control. Replace the
32-byte generated MultB in a disposable listing with a 30-byte body
shared by ×24 and ×40. The two-byte LDX immediates change to 1 and 2.
The experiment keeps all eight JSRs and the existing branch distances
inside the callers. MADS rebuilds the relocated image. Instruction
comments in trial listings still describe the input.

| Workload | Control bytes | Trial bytes | Control cycles | Trial cycles |
|---|---:|---:|---:|---:|
| Practice cartridge | 12,591 | 12,589 | — | — |
| Practice standalone, zero enemies | 12,937 | 12,935 | 420,857 | 383,225 |
| Practice standalone, four enemies | 12,937 | 12,935 | 885,064 | 842,824 |
| Rectangle corners, either runtime | 301 | 299 | 1,678 | 877.8125 |

Practice uses the [64-tick driver](../6502-codegen-refresh/practice.py),
including its state, stack, screen and peak checks. The [rectangle](rectangle.act)
computes four tile offsets in both row and column order. Measure mean CPU
cycles from Main through RTS across 256 coordinate vectors. Each of the
four coordinates visits every byte. Check all eight word results, stack
and guards. The [isolated results](factors.csv) cover 28 factors, both
carry states and two layouts, one with the loop branch crossing a page.

### Scratch observation

The short body changes the final values of `$82–$84` and `$86–$87`.
A reservation says nothing about a subsequent read through an address.
The following are the first indirect accesses after the multiplies in
the standalone practice listing. None of the paths has already overwritten
all five bytes.

| Caller | JSR addresses | Following access through `($AC),Y` |
|---|---|---|
| ROOM.Change | $3667 | Store at $368E |
| PLAY.MoveEnemy | $3EF2, $4017, $4069 | Loads at $3F23, $4048, $408E |
| PLAY.TakeItem | $4610 | Load at $4639 |
| MACHINE.PrepareSparks | $4E9C | Load at $4EBA |
| MACHINE.Setup | $570F, $575A | Stores at $573B and $5789 |

The five loads through the room and spark pointers lack proven numeric
bounds at the use. An indirect store cannot establish a definite scratch
overwrite. **Keep the general helper for practice.** Its trial gives
an estimate of the potential gain. Lander also fails the common-factor
test. The rectangle has only direct scalar accesses to inputs and outputs
in page six and temporaries at $E0 and $E1. Main returns without further
calls. The helper initializes all its scratch inputs. Proceed with a
conservative proof that rejects unresolved observations and mixed users.

### Reproduce

Use the [audit build instructions](../6502-codegen-refresh/reproduce.md)
with the combined compiler and its clean inputs. Build the VM release
test dependencies before invoking the practice driver. Run from the
source root with MADS on PATH and py65 installed.

```sh
set -eu
out="$(mktemp -d)"
report=docs/benchmarks/6502-multiplication-specializations
audit=docs/benchmarks/6502-codegen-refresh
cargo build --release --locked --bin actionc
python3 -B "$audit/images.py" "$out/images"
mkdir "$out/rect"
for rt in cart standalone; do
    dest="$out/rect/rectangle-$rt"
    target/release/actionc --mode mir6502 --runtime "$rt" --origin 0x3000 \
        --listing "$dest.asm" -o "$dest.xex" "$report/rectangle.act"
done
python3 -B "$report/probe.py" > "$out/factors.csv"
cmp "$report/factors.csv" "$out/factors.csv"
python3 -B "$report/probe.py" "$out/rect" "$out/corners" rectangle
python3 -B "$report/probe.py" "$out/images/mir6502" "$out/practice" robot
python3 -B "$audit/practice.py" "$out" images/mir6502 practice/shared
```
