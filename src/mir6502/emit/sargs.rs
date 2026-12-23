//! Emit a verified copy directly at the owning entry, retaining parameter
//! relocations and the current source and machine ranges.
use super::*;
use crate::mir6502::sargs::{Capture, Form};

pub(super) fn inline(
    ctx: &mut MirEmitContext<'_>,
    out: &mut TrackedEmitter,
    id: RoutineId,
    block: MirBlockId,
    param: ParamId,
    n: u16,
    g: &Capture,
) {
    let target = MirInlineAsmTarget::Memory(MirMem::Param {
        id: param,
        offset: 0,
    });
    if g.form != Form::Direct {
        for x in [0x85, 0xa0, 0x86, 0xa1, 0x84, 0xa2] {
            out.emit_u8(x);
        }
    }
    match g.form {
        Form::Direct | Form::Unrolled => {
            let zp = g.zero_page();
            let mut store = |out: &mut TrackedEmitter, opcode: u8, offset: u16| {
                out.emit_u8(if zp { opcode } else { opcode + 8 });
                let kind = if zp {
                    InlineAsmRelocationKind::Byte8
                } else {
                    InlineAsmRelocationKind::Absolute16
                };
                emit_inline_asm_relocation(
                    ctx,
                    id,
                    block,
                    0,
                    kind,
                    &target,
                    i32::from(offset),
                    zp,
                    SYNTHETIC_SPAN,
                    out,
                );
            };
            // Save A before the first load. The disjoint frame proof
            // keeps every outstanding memory input intact.
            let first = if g.form == Form::Direct {
                for (offset, code) in [0x85, 0x86, 0x84].into_iter().enumerate() {
                    store(out, code, offset as u16);
                }
                3
            } else {
                0
            };
            for offset in (first..n).rev() {
                out.emit_u8(0xa5);
                out.emit_u8(0xa0 + offset as u8);
                store(out, 0x85, offset);
            }
            out.emit_u8(0xa0);
            out.emit_u8(0xff);
        }
        Form::Loop => {
            out.emit_u8(0xa0);
            out.emit_u8((n - 1) as u8);
            let lp = format!("mir_capture_copy_r{}", id.0);
            bind_label(ctx, out, id, None, lp.clone());
            // LDA $00A0,Y / STA frame,Y / DEY / BPL
            for x in [0xb9, 0xa0, 0, 0x99] {
                out.emit_u8(x);
            }
            emit_inline_asm_relocation(
                ctx,
                id,
                block,
                0,
                InlineAsmRelocationKind::Absolute16,
                &target,
                0,
                false,
                SYNTHETIC_SPAN,
                out,
            );
            out.emit_u8(0x88);
            out.emit_branch_label(0x10, lp, SYNTHETIC_SPAN);
        }
    }
    if g.restore.c {
        out.emit_u8(0x18); // CLC
    }
    if g.restore.v {
        out.emit_u8(0xb8); // CLV
    }
}
