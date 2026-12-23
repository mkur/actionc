# MIR6502 register-resident loop measurements

[Implementation plan](../../MIR6502_REGISTER_RESIDENT_LOOP_COUNTERS_IMPLEMENTATION_PLAN.md)
· [Original comparison](calls.csv)

The clean compiler at `f63c7a8a` reproduced the standalone measurements
for both blitters and the two experimental demo inputs. The demos use
the local Action! alternatives described in the
[measurement notes](../../MIR6502_REGISTER_RESIDENT_LOOP_COUNTERS_DESIGN.md#measurement-scope).
The [28-image comparison](../6502-codegen-refresh/images.py) uses committed inputs.

## Slice 1

The read-only loop and counter ownership analysis kept all 28 images
byte-identical, including procedure sizes and the classic controls.

## Slice 2

Lander's BlitXor fell from 62 to 58 bytes. The two measured calls fell
from 2,171 to 1,787 cycles and from 2,184 to 1,800 on each runtime.
The cartridge and standalone images fell to 7,751 and 8,551 bytes.
The scratch store remains before the three indirect accesses. The
column now has one write per row. The three other kernels kept
their previous times.

## Slice 3

Boing's blitter fell from 90 to 84 bytes on both runtimes. Aligned calls
fell from 42,388 to 37,396 cycles and crossing calls from 42,396 to
37,404. The cartridge image is 6,296 bytes and standalone is 7,027.
Both address additions and their scratch outputs remain. Tests with
overlapping buffers in both directions preserved sequential copy order.
Lander and the two demo inputs kept their slice 2 results.

## Slice 4

Plasma's Action! update dropped from 102 to 97 bytes and 13,340 to
11,741 cycles using X for the row and Y for display-list offsets.
The standalone image is 1,185 bytes. The pointer setup after the join
is still present. Both lists, all wave bytes and stray pointer bits
passed the VM checks. The other three kernels kept their slice 3 times.
