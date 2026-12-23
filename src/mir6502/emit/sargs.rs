//! Emit out-of-line entry copies directly from the verified MIR bindings.
//! Keep the owner's parameter relocations, even when the descriptor is gone.
use super::*;
use crate::mir6502::sargs::{Capture, Form};

pub(super) fn label(owner: RoutineId) -> String {
    format!("mir_capture_r{}", owner.0)
}

fn begin(
    ctx: &mut MirEmitContext<'_>,
    out: &mut TrackedEmitter,
    id: RoutineId,
    name: String,
    label: String,
) {
    let start = current_address(ctx, out);
    bind_label(ctx, out, id, None, label);
    ctx.summary.routine_addresses.push(RoutineAddress {
        name: name.clone(),
        address: start,
    });
    ctx.summary
        .routine_signatures
        .push(CodegenRoutineSignature {
            name: name.clone(),
            kind: "PROC".into(),
            params: vec![],
            return_type: None,
            return_width: None,
        });
    ctx.summary.routine_ranges.push(RoutineRange {
        name,
        start,
        end: start,
    });
}

fn end(ctx: &mut MirEmitContext<'_>, out: &TrackedEmitter) {
    let end = current_address(ctx, out);
    let r = ctx.summary.routine_ranges.last_mut().unwrap();
    r.end = end;
    ctx.summary.source_ranges.push(CodegenSourceRange {
        kind: CodegenSourceRangeKind::Routine,
        name: Some(r.name.clone()),
        source_span: SYNTHETIC_SPAN,
        start: r.start,
        end,
    });
}

pub(super) fn entries(ctx: &mut MirEmitContext<'_>, out: &mut TrackedEmitter) {
    let mut entries = ctx
        .mir
        .routines
        .iter()
        .filter_map(|r| {
            let b = r.blocks.first()?;
            let MirOp::SArgsCapture {
                generated: Some(g),
                first_param,
                byte_count,
                ..
            } = b.ops.first()?
            else {
                return None;
            };
            Some((r.id, b.id, *first_param, *byte_count, g.as_ref()))
        })
        .peekable();
    let mut tail: Option<(RoutineId, MirBlockId, &Capture)> = None;
    const BREAK: &str = "mir_capture_break";
    while let Some((id, block, param, n, g)) = entries.next() {
        if tail.is_some_and(|(_, _, t)| t.handler() != g.handler()) {
            unsupported(ctx, id, block, "inconsistent capture BREAK targets");
            return;
        }
        tail = Some((id, block, g));
        begin(
            ctx,
            out,
            id,
            format!("ACTION.RUNTIME.ACTIONC::Capture_r{}", id.0),
            label(id),
        );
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
        if entries.peek().is_some() {
            out.emit_jmp_label(BREAK, SYNTHETIC_SPAN);
        }
        end(ctx, out);
    }
    let Some((id, block, g)) = tail else {
        return;
    };
    begin(
        ctx,
        out,
        id,
        "ACTION.RUNTIME.ACTIONC::CaptureBreak".into(),
        BREAK.into(),
    );
    // CLC / CLV / LDA BRKKEY / BNE return / INC BRKKEY / JMP Break
    for x in [0x18, 0xb8, 0xa5, 0x11, 0xd0, 5, 0xe6, 0x11] {
        out.emit_u8(x);
    }
    match *g.handler() {
        MirRuntimeHelperTarget::Routine(t) => {
            out.emit_jmp_label(ctx.layout.routine_label(t), SYNTHETIC_SPAN)
        }
        MirRuntimeHelperTarget::KnownAbsolute(a) => out.emit_jmp_abs(a),
        MirRuntimeHelperTarget::Deferred => {
            unsupported(ctx, id, block, "unbound capture BREAK target")
        }
    }
    out.emit_u8(0x60);
    end(ctx, out);
}
