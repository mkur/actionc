//! Keep a captured byte in its original storage when its value is
//! invariant. Move only the final direct load, never its computation.
use super::stats::MirPeepholeStats;
use crate::mir6502::{
    analysis::{
        comparison_loops::same_object,
        effects::classify_op,
        loop_motion::natural_loop,
        prehome::PreHomeAnalysisSnapshot,
        private_cells,
        sites::{MirRoutineGeneration, MirSite},
    },
    ir::*,
    rewrite::context::PreHomeRewriteContext,
};

fn ordinary_byte(r: &MirRoutine, mem: &MirMem) -> bool {
    let base = match mem {
        MirMem::Param { id, offset: 0 } => MirStorageBase::Param(*id),
        MirMem::Local { id, offset: 0 } => MirStorageBase::Local(*id),
        _ => return false,
    };
    r.frame.params.iter().chain(&r.frame.locals).any(|s| {
        s.base == base
            && s.storage == MirStorageClass::Scalar
            && s.scalar_width == Some(MirWidth::Byte)
            && s.storage_size == 1
    })
}

fn unexposed(p: &MirProgram, r: &MirRoutine) -> bool {
    !r.frame.contains_source_asm
        && !r
            .frame
            .locals
            .iter()
            .any(|s| matches!(s.base, MirStorageBase::LocalAlias { .. }))
        && !private_cells::frame_exposed_in_data(p, r.id)
        && !r.blocks.iter().flat_map(|b| &b.ops).any(|op| {
            classify_op(op)
                .memory
                .address_references
                .iter()
                .any(|m| matches!(m, MirMem::Local { .. } | MirMem::Param { .. }))
        })
}

fn preserves(p: &MirProgram, op: &MirOp, mem: &MirMem) -> bool {
    if matches!(
        op,
        MirOp::Call { .. }
            | MirOp::RuntimeHelper { .. }
            | MirOp::SArgsCapture { .. }
            | MirOp::MachineBlock { .. }
            | MirOp::Barrier { .. }
            | MirOp::ReadVolatileByte { .. }
            | MirOp::WriteVolatileByte { .. }
    ) {
        return false;
    }
    let effects = classify_op(op).memory;
    !effects.blocks_motion()
        && !effects.indirect_writes
        && !effects.may_write(mem)
        && effects.direct_writes.iter().all(|w| match &w.base {
            MirMem::Param { .. } | MirMem::Local { .. } => !same_object(&w.base, mem),
            MirMem::Global { id, .. } => p
                .globals
                .iter()
                .any(|g| g.id == *id && matches!(g.backing, MirGlobalBacking::Ordinary { .. })),
            _ => false,
        })
}

fn plans(p: &MirProgram, r: &MirRoutine) -> Vec<(usize, usize)> {
    let mut plans = Vec::new();
    let mut snapshot = None;
    for (pre_index, pre) in r.blocks.iter().enumerate() {
        let MirTerminator::Jump(edge) = &pre.terminator else {
            continue;
        };
        let Some(MirOp::Load {
            src: MirAddr::Direct(mem),
            dst: MirDef::VTemp(limit),
            width: MirWidth::Byte,
        }) = pre.ops.last()
        else {
            continue;
        };
        if !ordinary_byte(r, mem) {
            continue;
        }
        if snapshot.is_none() {
            let Ok(s) = PreHomeAnalysisSnapshot::new(r, MirRoutineGeneration::initial()) else {
                break;
            };
            snapshot = Some(s);
        }
        let ctx = PreHomeRewriteContext::new(snapshot.as_ref().unwrap());
        let Some(header_index) = ctx.cfg().block_index(edge.target) else {
            continue;
        };
        let header = &r.blocks[header_index];
        let [
            MirOp::Load {
                dst: MirDef::VTemp(counter),
                width: MirWidth::Byte,
                src: MirAddr::Direct(_),
            },
            MirOp::Compare {
                op: MirCompareOp::Le | MirCompareOp::Ge | MirCompareOp::Lt,
                width: MirWidth::Byte,
                signed: false,
                left: MirValue::Def(MirDef::VTemp(left)),
                right: MirValue::Def(MirDef::VTemp(right)),
                ..
            },
        ] = header.ops.as_slice()
        else {
            continue;
        };
        if counter != left
            || limit != right
            || !matches!(header.terminator, MirTerminator::Branch { .. })
        {
            continue;
        }
        let Some(region) = natural_loop(r, &ctx, header.id) else {
            continue;
        };
        if region.preheader != pre.id
            || !ctx
                .exclusive_byte_temp_flow(
                    *limit,
                    MirSite::Op {
                        block: pre.id,
                        op_index: pre.ops.len() - 1,
                    },
                    MirSite::Op {
                        block: header.id,
                        op_index: 1,
                    },
                )
                .is_proven()
        {
            continue;
        }
        if r.blocks
            .iter()
            .filter(|b| region.nodes.contains(&b.id))
            .flat_map(|b| &b.ops)
            .all(|op| preserves(p, op, mem))
        {
            plans.push((pre_index, header_index));
        }
    }
    if !plans.is_empty() && !unexposed(p, r) {
        plans.clear();
    }
    plans
}

pub(super) fn select(p: &mut MirProgram, stats: &mut MirPeepholeStats) -> bool {
    let mut changed = false;
    for i in 0..p.routines.len() {
        let selected = plans(p, &p.routines[i]);
        if selected.is_empty() {
            continue;
        }
        let r = &mut p.routines[i];
        stats.record_many(r.id, "stable-byte-limit", selected.len());
        // A preheader jumps, a header branches. Each selected pair has
        // a unique entry edge so these edits cannot share a block.
        for (pre, header) in selected {
            let load = r.blocks[pre].ops.pop().unwrap();
            r.blocks[header].ops.insert(0, load);
        }
        changed = true;
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::{MirPhase, analysis::loop_motion::tests::program, verify_program};

    #[test]
    fn stable_capture_moves_into_the_header_once() {
        let mut p = program(include_str!(
            "../../../fixtures/runtime/for_byte_limits.act"
        ));
        let names = p
            .routines
            .iter()
            .filter(|r| !plans(&p, r).is_empty())
            .map(|r| r.name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(names, ["BoundedLoop", "FullLoop"]);
        assert!(select(&mut p, &mut MirPeepholeStats::default()));
        verify_program(&p, MirPhase::PreMaterialization).unwrap();
        assert!(!select(&mut p, &mut MirPeepholeStats::default()));
    }

    #[test]
    fn capture_rejects_an_extra_use_or_a_write_after_capture() {
        let mut p =
            program("BYTE hits PROC Count(BYTE n) BYTE i FOR i=0 TO n DO hits==+1 OD RETURN");
        let (pre, _) = plans(&p, &p.routines[0])[0];
        let b = &mut p.routines[0].blocks[pre];
        let MirOp::Load { dst, src, .. } = b.ops.last().unwrap().clone() else {
            unreachable!()
        };
        b.ops.push(MirOp::Store {
            dst: src,
            src: MirValue::ConstU8(0),
            width: MirWidth::Byte,
        });
        assert!(!select(&mut p, &mut MirPeepholeStats::default()));
        let r = &mut p.routines[0];
        let mut store = r.blocks[pre].ops.pop().unwrap();
        let MirOp::Store { src, .. } = &mut store else {
            unreachable!()
        };
        *src = MirValue::Def(dst);
        r.blocks.last_mut().unwrap().ops.push(store);
        assert!(!select(&mut p, &mut MirPeepholeStats::default()));
    }

    #[test]
    fn loop_mutations_and_frame_exposure_keep_the_snapshot() {
        for body in [
            "IF i=2 THEN n=0 FI",
            "ptr=@n",
            "ptr^=0",
            "Touch()",
            "FOR j=0 TO 2 DO n=0 OD",
        ] {
            let mut p = program(&format!(
                "BYTE hits BYTE POINTER ptr
                 PROC Touch() hits==+1 RETURN
                 PROC Count(BYTE n) BYTE i,j
                 FOR i=0 TO n DO {body} OD RETURN"
            ));
            let before = p.clone();
            assert!(!select(&mut p, &mut MirPeepholeStats::default()), "{body}");
            assert_eq!(p, before);
        }
    }
}
