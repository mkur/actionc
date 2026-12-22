# MIR6502 runtime provider consistency

22 December 2026 · Atari 6502 · [Implementation plan](../../MIR6502_RUNTIME_PROVIDER_CONSISTENCY_IMPLEMENTATION_PLAN.md)

## Initial controls

At `c1174320` the [shared-index workspace digests](../6502-shared-index/images.csv)
matched all 27 rebuilt XEX files. Both builds in each workspace comparison
include pending changes to NIR, MIR6502 and KALSCOPE. The [whole-call
protocol](../6502-shared-index/README.md#reproduction-and-checks) reproduced
the following cycles at `$3000`.

| Procedure | Runtime | Aligned | Crossing | Observation |
|---|---|---:|---:|---|
| BlitXor | cart | 2,171 | 2,184 | Direct EOR |
| BlitXor | standalone | 3,041 | 3,054 | Linked SArgs leaves an unresolved scratch read |
| Blit | cart | 42,388 | 42,396 | Both pointers in ZP |
| Blit | standalone | 43,807 | 43,816 | Runtime accesses exclude $A0–$A3. The destination remains inline. |

The VM controls exercise an unrelated five-byte capture and an unrelated
MoveBlock with raw and optimized NIR on each runtime. They check XOR access
order, a live value across MoveBlock and a fixed ZP buffer.

## SArgs

After the capture change the standalone BlitXor body is 66 bytes and
takes 2,177 / 2,190 cycles. The final destination copy and the payload
spill are gone. The cartridge image is unchanged. The six remaining
cycles come from copying the fourth argument on entry.

## Block operations

The optimized neutral copy can reuse the argument window on both providers
when another routine calls MoveBlock. With raw NIR the unresolved count can
still cover all of ZP. The VM checks execution in both cases. A numeric
destination that can redirect a block pointer or count loses its range
bound. A second source buffer at $A1 still protects $A1 and $A2.

Neither blitter changes at this step. Boing still has CCIO, PutD, GrIO,
Graphics, Open, In, XIOstr and SetColor operands in that window. Lander
also needs the memory, sound and output routines reviewed.

## Graphics and CIO

The reviewed entry workspaces now cover the remaining Boing operands.
Standalone Blit uses the cartridge placement, with 90 procedure bytes
and 42,388 / 42,396 cycles. The complete standalone file shrinks by 62
bytes. Lander still has Sound at $A2–$A3, Poke at $A0–$A1 and the shared
Peek/PeekC body at $A0–$A3.

The XIOstr control introduces an extra entrance via Open. The shared
descriptor becomes a physical restriction again even with a valid DrawTo
call. The independent character path through CCIO keeps its own proof.

## Sound

Voice 0–3 allows the distortion scratch and fourth argument to be checked
at the call. A second unsupported or unknown voice keeps the linked
operand visible because it can dispatch Error. The memory calls in Lander
still cover all four bytes independently of Sound.
