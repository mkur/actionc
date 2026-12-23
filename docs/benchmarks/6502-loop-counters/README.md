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

## Slice 5

The joined store through Plasma's resident pair saved another 8 bytes
and 2,079 cycles. The standalone image is 1,177 bytes, the routine 89
bytes and the update 9,662 cycles. The row still uses X.

Bobs still has two memory counters. Using the resident pair for all 48
masked merges brought the routine to 90 bytes, the image to 4,367 bytes,
the call to 3,412 cycles (3,417 crossing) and the first eight sprites
to 29,823. Removing the pair copy saves 12 cycles per byte. Replacing
the index reload with TAY saves one more. The temporary at $E3 overlaps
BuildShiftedBobs.maskCarry, so the selector cannot prove a private
store. Keeping STA and TAY costs 5 cycles per byte over the fixed-pointer
trial's direct LDY, or 240 cycles per sprite. An independent fixture
with a private temporary selects LDY. Both blitters kept their times.
