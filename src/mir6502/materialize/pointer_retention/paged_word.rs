//! Keep a complete pointer after a paged-Y read when a later indexed store
//! will use the same address. The first read still sees the original setup.
use super::*;
use crate::callee6502::sys_cio::APPLICATION_ZP;
use crate::mir6502::analysis::effects::{
    MirMemoryEffects, MirMemoryRange, classify_op, classify_terminator,
};
use crate::mir6502::analysis::indexed_address::{
    capture_paged_low, has_plain_edges, paged_read, preserves_between, staged_plot, terminal_store,
};
use crate::mir6502::analysis::posthome::PostHomeAnalysisSnapshot;
use crate::mir6502::analysis::sites::MirRoutineGeneration;
use crate::mir6502::ir::MirRoutineAbi;

pub(super) fn has_candidate(routine: &MirRoutine) -> bool {
    if !matches!(
        routine.abi,
        MirRoutineAbi::Action | MirRoutineAbi::ProgramEntry
    ) {
        return false;
    }
    let ops = || routine.blocks.iter().flat_map(|b| &b.ops);
    ops().any(|op| {
        matches!(
            op,
            MirOp::LoadIndirect {
                consumer: MirAddressConsumer::PagedIndirectIndexedY(MirPointerPair::Fixed { .. }),
                offset: 0,
                ..
            }
        )
    }) && ops().any(|op| {
        matches!(
            op,
            MirOp::StoreIndirect {
                consumer: MirAddressConsumer::PagedIndirectIndexedY(MirPointerPair::Fixed { .. }),
                offset: 0,
                ..
            }
        )
    })
}

pub(super) fn retain(
    program: &MirProgram,
    routine: &mut MirRoutine,
    map: &MirPhysicalMemory,
    scratch_is_unobserved: impl Fn(u16) -> bool,
    known: &MirKnownCalleeSummaries,
) -> bool {
    let Some((from, to, lo)) = plan(program, routine, map, scratch_is_unobserved, known) else {
        return false;
    };
    let read_block = routine.blocks[from.0].id;
    let store_block = routine.blocks[to.0].id;
    let store = &mut routine.blocks[to.0].ops;
    store[to.1 + 2] = MirOp::StoreIndirect {
        consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo }),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        offset: 0,
    };
    store.remove(to.1);
    routine.blocks[from.0]
        .ops
        .insert(from.1 + 2, capture_paged_low(lo));
    for block in &mut routine.blocks {
        if let MirTerminator::Branch {
            cond: MirCond::FusedCompare { producer, .. },
            ..
        } = &mut block.terminator
        {
            if producer.block == store_block && producer.op_index > to.1 {
                producer.op_index -= 1;
            }
            if producer.block == read_block && producer.op_index >= from.1 + 2 {
                producer.op_index += 1;
            }
        }
    }
    true
}

type OpIndex = (usize, usize);

fn plan(
    program: &MirProgram,
    routine: &MirRoutine,
    map: &MirPhysicalMemory,
    scratch_is_unobserved: impl Fn(u16) -> bool,
    known: &MirKnownCalleeSummaries,
) -> Option<(OpIndex, OpIndex, MirFixedZpSlot)> {
    let snapshot = PostHomeAnalysisSnapshot::new_with_known_callees(
        routine,
        MirRoutineGeneration::initial(),
        known,
    )
    .ok()?;
    let context = PostHomeRewriteContext::new(&snapshot);
    let ordered_blocks = || routine.blocks.iter().enumerate();
    for (write_block, write) in ordered_blocks() {
        for (write_index, ops) in write.ops.windows(3).enumerate() {
            let [
                setup @ MirOp::MaterializeIndexedAddress {
                    consumer:
                        consumer @ MirAddressConsumer::PagedIndirectIndexedY(MirPointerPair::Fixed {
                            lo,
                        }),
                    base: MirValue::GlobalAddr(_),
                    index:
                        MirValue::Word {
                            lo: index_lo,
                            hi: index_hi,
                        },
                    scale: 1,
                },
                reload @ MirOp::Load {
                    dst: MirDef::Reg(MirReg::A),
                    src: MirAddr::Direct(_),
                    width: MirWidth::Byte,
                },
                MirOp::StoreIndirect {
                    consumer: destination,
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    offset: 0,
                },
            ] = ops
            else {
                continue;
            };
            if consumer != destination || !terminal_store(routine, write, write_index + 2) {
                continue;
            }
            let pair = [u16::from(lo.0), u16::from(lo.0) + 1];
            if !matches!(lo.0, 0xAA | 0xAC | 0xAE)
                || !pair.iter().all(|&a| {
                    routine
                        .frame
                        .fixed_zero_page
                        .contains(&MirFixedZpSlot(a as u8))
                        && map.source_storage_disjoint(a)
                })
            {
                continue;
            }
            let ram = |address| address < 0x100 || (0x400..0x8000).contains(&address);
            let index_addr = |value: &MirValue| {
                let MirValue::PointerCell(mem) = value else {
                    return None;
                };
                let address = map.address(routine.id, mem)?;
                (ram(address) && !pair.contains(&address)).then_some(address)
            };
            let (Some(low), Some(high)) = (index_addr(index_lo), index_addr(index_hi)) else {
                continue;
            };
            let pair_and_index = [pair[0], pair[1], low, high];
            let preserves_memory = |effects: &MirMemoryEffects| {
                let disjoint = |range: &MirMemoryRange, live: &[u16], write: bool| {
                    map.address(routine.id, &range.base).is_some_and(|base| {
                        live.iter().all(|&a| a.wrapping_sub(base) >= range.bytes)
                            && (0..range.bytes).all(|n| {
                                let address = base.wrapping_add(n);
                                ram(address) && (!write || map.execution_disjoint(address))
                            })
                    })
                };
                !effects.blocks_motion()
                    && effects.structured_reads == MirMemoryEffect::None
                    && effects.structured_writes == MirMemoryEffect::None
                    && !effects.indirect_reads
                    && !effects.indirect_writes
                    && !effects.may_write_any
                    && effects
                        .direct_reads
                        .iter()
                        .all(|r| disjoint(r, &pair, false))
                    && effects
                        .direct_writes
                        .iter()
                        .all(|r| disjoint(r, &pair_and_index, true))
            };
            let preserves_op = |op: &MirOp| {
                if matches!(op, MirOp::Call { .. }) {
                    // The reviewed entry consumes already staged registers.
                    // Its default error path exits and its normal return
                    // preserves application zero page outside its workspace.
                    return staged_plot(program, op).is_some_and(|transfer| {
                        pair_and_index.iter().all(|&a| {
                            u8::try_from(a).is_ok_and(|byte| {
                                APPLICATION_ZP.contains(&byte)
                                    && !transfer.scratch.contains(&byte)
                                    && !transfer.successful_result.contains(&byte)
                            })
                        })
                    });
                }
                if matches!(
                    op,
                    MirOp::RuntimeHelper { .. }
                        | MirOp::SArgsCapture { .. }
                        | MirOp::MachineBlock { .. }
                        | MirOp::Barrier { .. }
                ) {
                    return false;
                }
                let effects = classify_op(op);
                effects.addresses.pair_reads.is_empty()
                    && effects.addresses.pair_writes.is_empty()
                    && effects.logical.temp_defs.is_empty()
                    && !effects.homes.unknown_reads
                    && !effects.homes.unknown_writes
                    && preserves_memory(&effects.memory)
            };
            let end = context.point(MirSite::Op {
                block: write.id,
                op_index: write_index + 2,
            });
            let mut exit = MirExitStateChange::default();
            exit.registers.y = true;
            exit.flags = MirFlagSet::all();
            if !preserves_op(reload)
                || !context
                    .exit_state_change_is_unobservable(&exit, end)
                    .is_proven()
                || !context.pointer_pair_dead_after(*consumer, end).is_proven()
            {
                continue;
            }
            for (read_block, read) in ordered_blocks() {
                for (read_index, ops) in read.ops.windows(2).enumerate() {
                    if &ops[0] == setup
                        && paged_read(&ops[1], *consumer)
                        && preserves_between(
                            routine,
                            context.cfg(),
                            (read.id, read_index + 1),
                            (write.id, write_index),
                            preserves_op,
                            |term| {
                                let effects = classify_terminator(term);
                                has_plain_edges(term) && effects.memory.reads.is_empty()
                            },
                        )
                        && pair.iter().copied().all(&scratch_is_unobserved)
                    {
                        return Some(((read_block, read_index), (write_block, write_index), *lo));
                    }
                }
            }
        }
    }
    None
}
