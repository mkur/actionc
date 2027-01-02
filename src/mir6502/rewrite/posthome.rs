use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use crate::mir6502::analysis::effects::{MirHomeByte, classify_op};
use crate::mir6502::analysis::sites::MirSite;
use crate::mir6502::ir::{MirAddr, MirBlockId, MirMem, MirOp, MirRoutine, MirWidth};
use crate::mir6502::rewrite::context::{
    MirExitStateChange, MirProof, MirProofBlocker, PostHomeRewriteContext,
};
use crate::mir6502::rewrite::plan::{
    MirChangeSet, MirPostHomeRewritePlan, MirRemovedHomeDefinition,
};

/// Constructs a post-home plan only when every concrete home definition that
/// disappears is dead outside the proposed transaction. Replacement writes
/// preserve the latest original definitions for the same home; any excess
/// earlier writes are transient definitions and must be proven dead.
pub(in crate::mir6502) fn structural_plan(
    routine: &MirRoutine,
    context: &PostHomeRewriteContext<'_, '_>,
    block: MirBlockId,
    range: Range<usize>,
    replacement: Vec<MirOp>,
    mut exit_state_change: MirExitStateChange,
    stat: &'static str,
    family_priority: u16,
) -> Option<MirPostHomeRewritePlan> {
    let block_ops = &routine
        .blocks
        .iter()
        .find(|candidate| candidate.id == block)?
        .ops;
    if range.start >= range.end || range.end > block_ops.len() {
        return None;
    }
    let removed_homes = removed_home_definitions(block, &range, block_ops, &replacement);
    if let Err(blocker) =
        replacement_home_dependencies(&block_ops[range.clone()], &removed_homes, &replacement)
    {
        context.record_blocker(stat, block, range.start, &blocker);
        return None;
    }
    let original_write_counts = home_write_counts(&block_ops[range.clone()]);
    for (home, replacement_count) in home_write_counts(&replacement) {
        if replacement_count > original_write_counts.get(&home).copied().unwrap_or(0) {
            exit_state_change.homes.insert(home);
        }
    }
    let end = context.point(MirSite::Op {
        block,
        op_index: range.end - 1,
    });
    for removed in &removed_homes {
        if let MirProof::Blocked(blocker) =
            context.home_definition_dead_after(removed.home, context.point(removed.store), end)
        {
            context.record_blocker(stat, block, range.start, &blocker);
            return None;
        }
    }
    if let MirProof::Blocked(blocker) =
        context.exit_state_change_is_unobservable(&exit_state_change, end)
    {
        context.record_blocker(stat, block, range.start, &blocker);
        return None;
    }

    let original_cost = estimated_6502_cost(&block_ops[range.clone()]);
    let replacement_cost = estimated_6502_cost(&replacement);

    Some(MirPostHomeRewritePlan {
        witness: None,
        generation: context.generation(),
        block,
        range,
        replacement,
        removed_homes,
        exit_state_change,
        change_set: MirChangeSet::posthome_operation_change(),
        stat,
        observations: Vec::new(),
        family_priority,
        estimated_byte_saving: original_cost.0.saturating_sub(replacement_cost.0),
        estimated_cycle_saving: original_cost.1.saturating_sub(replacement_cost.1),
    })
}

/// A deliberately small 6502 cost model used only to rank already-legal
/// competing plans and report estimated gains. Exact bytes remain a listing
/// measurement; barriers and machine blocks are neutral because their payload
/// cost is not represented by one MIR operation.
pub(in crate::mir6502) fn estimated_6502_cost(ops: &[MirOp]) -> (u16, u16) {
    ops.iter().fold((0u16, 0u16), |(bytes, cycles), op| {
        let (op_bytes, op_cycles) = estimated_op_cost(op);
        (
            bytes.saturating_add(op_bytes),
            cycles.saturating_add(op_cycles),
        )
    })
}

fn estimated_op_cost(op: &MirOp) -> (u16, u16) {
    match op {
        MirOp::ComputeAddress { .. } => (u16::MAX,u16::MAX),

        MirOp::LoadImm { width, .. } => width_cost(*width, (2, 2), (4, 4)),
        MirOp::ReadVolatileByte { source } => address_cost(&MirAddr::Direct(source.clone()), MirWidth::Byte, false),
        MirOp::WriteVolatileByte { destination, .. } => address_cost(&MirAddr::Direct(destination.clone()), MirWidth::Byte, true),
        MirOp::Load { src, width, .. } => address_cost(src, *width, false),
        MirOp::Store { dst, width, .. } => address_cost(dst, *width, true),
        MirOp::CopyBytes { .. } => (0, 0),
        MirOp::Move { width, .. } => width_cost(*width, (1, 2), (4, 6)),
        MirOp::LeaAddr { .. } => (4, 4),
        MirOp::Extend { .. } | MirOp::Truncate { .. } => (3, 4),
        MirOp::Unary { width, .. } => width_cost(*width, (1, 2), (4, 6)),
        MirOp::Binary { width, .. } => width_cost(*width, (2, 2), (8, 12)),
        MirOp::BinaryDirectIndexedByte { source, .. } => match source {
            crate::mir6502::ir::MirByteIndexedSource::Absolute { .. } => (3, 4),
            crate::mir6502::ir::MirByteIndexedSource::FixedIndirectY { .. } => (2, 5),
        },
        MirOp::UpdateMem { mem, width, .. } => {
            let zp = mem_is_zero_page(mem);
            match (width, zp) {
                (MirWidth::Byte, true) => (2, 5),
                (MirWidth::Byte, false) => (3, 6),
                (MirWidth::Word, true) => (6, 10),
                (MirWidth::Word, false) => (8, 12),
            }
        }
        MirOp::UpdateReg { .. } => (1, 2),
        MirOp::UpdateIndexedMem { .. } => (3, 7),
        MirOp::AddByteToWordMem { low: crate::mir6502::MirWordLowInput::Y, .. } => (7, 11),
        MirOp::AddByteToWordMem { .. } | MirOp::SubByteFromWordMem { .. } => (8, 12),
        MirOp::OffsetPointerByIndirectByte { .. } => (15, 24),
        MirOp::OffsetPointerByIndirectBytePlusOne { .. } => (21, 34),
        MirOp::Compare { width, .. } => width_cost(*width, (2, 2), (6, 8)),
        MirOp::CompareDirectIndexedBytes { .. } => (6, 8),
        MirOp::CompareIndirectBytes { .. } => (6, 12),
        MirOp::CompareIndirectWords { .. } => (9, 20),
        MirOp::SArgsCapture { .. } => (6, 6),
        MirOp::Call { .. } | MirOp::RuntimeHelper { .. } => (3, 6),
        MirOp::MaterializeAddress { .. } => (6, 8),
        MirOp::MaterializeIndexedAddress { scale: 3, .. } => (26, 40),
        MirOp::MaterializeIndexedAddress { consumer, .. } if consumer.uses_scaled_y() => (8, 12),
        MirOp::MaterializeIndexedAddress { .. } => (12, 18),
        MirOp::AdvanceAddress { .. } => (8, 12),
        MirOp::LoadIndirect { .. } => (2, 5),
        MirOp::StoreIndirect { .. } => (2, 6),
        MirOp::CopyIndirectWord { .. } => (18, 45),
        MirOp::CopyDirectWordToIndirect { .. } => (17, 35),
        MirOp::CopyIndirectBytesToFixedZp { destinations, .. } => {
            let count = destinations.len() as u16;
            (1 + count.saturating_mul(7), count.saturating_mul(17))
        }
        MirOp::AbsoluteWordSubToIndirect { .. } => (24, 43),
        MirOp::IndirectByteCompound { .. } => (8, 12),
        MirOp::IndirectWordCompound { .. } => (26, 50),
        MirOp::PackedRealCompare { .. } => (85, 150),
        MirOp::PackedRealCopy {
            source,
            destination,
            negate,
            ..
        } if matches!(source, MirAddr::Direct(_)) && matches!(destination, MirAddr::Direct(_)) => {
            if *negate {
                (62, 165)
            } else {
                (11, 85)
            }
        }
        MirOp::PackedRealCopy { negate, .. } => {
            if *negate {
                (76, 280)
            } else {
                (22, 190)
            }
        }
        MirOp::Barrier { .. } | MirOp::MachineBlock { .. } => (0, 0),
    }
}

fn address_cost(addr: &MirAddr, width: MirWidth, store: bool) -> (u16, u16) {
    let (bytes, cycles) = match addr {
        MirAddr::Direct(mem) if mem_is_zero_page(mem) => (2, 3),
        MirAddr::Direct(_) => (3, 4),
        MirAddr::AbsoluteIndexedX { .. } | MirAddr::AbsoluteIndexedY { .. } => {
            (3, if store { 5 } else { 4 })
        }
        MirAddr::ZeroPageIndexedX { .. }
        | MirAddr::IndirectIndexedY { .. }
        | MirAddr::FixedIndirectIndexedY { .. } => (2, if store { 6 } else { 5 }),
        MirAddr::Label(_) => (3, 4),
        MirAddr::ComputedIndex { .. }
        | MirAddr::PointerCell { .. }
        | MirAddr::PointerIndex { .. }
        | MirAddr::Deref { .. } => (8, 12),
    };
    match width {
        MirWidth::Byte => (bytes, cycles),
        MirWidth::Word => (bytes.saturating_mul(2), cycles.saturating_mul(2)),
    }
}

fn mem_is_zero_page(mem: &MirMem) -> bool {
    matches!(mem, MirMem::ZeroPage(_) | MirMem::FixedZeroPage(_))
}

fn width_cost(width: MirWidth, byte: (u16, u16), word: (u16, u16)) -> (u16, u16) {
    match width {
        MirWidth::Byte => byte,
        MirWidth::Word => word,
    }
}

pub(in crate::mir6502) fn removed_home_definitions(
    block: MirBlockId,
    range: &Range<usize>,
    block_ops: &[MirOp],
    replacement: &[MirOp],
) -> Vec<MirRemovedHomeDefinition> {
    let mut replacement_writes = BTreeMap::<MirHomeByte, usize>::new();
    for op in replacement {
        for home in defined_homes(op) {
            *replacement_writes.entry(home).or_default() += 1;
        }
    }

    let mut preserved = BTreeMap::<MirHomeByte, usize>::new();
    let mut removed = Vec::new();
    for op_index in range.clone().rev() {
        for home in defined_homes(&block_ops[op_index]) {
            let keep = replacement_writes.get(&home).copied().unwrap_or(0);
            let already_preserved = preserved.entry(home).or_default();
            if *already_preserved < keep {
                *already_preserved += 1;
            } else {
                removed.push(MirRemovedHomeDefinition {
                    home,
                    store: MirSite::Op { block, op_index },
                });
            }
        }
    }
    removed.sort();
    removed
}

// A retargeted index load still consumes the original entry byte.
// Keep the exception local to a direct read of the same private slot.
fn preserves_entry_read(original: &MirOp, replacement: &MirOp) -> bool {
    use crate::mir6502::ir::{MirDef, MirReg};
    let slot = |op: &MirOp, reg| match op {
        MirOp::Load {
            dst: MirDef::Reg(dst),
            src: MirAddr::Direct(MirMem::ZeroPage(slot)),
            width: MirWidth::Byte,
        } if *dst == reg => Some(*slot),
        _ => None,
    };
    original == replacement
        || slot(original, MirReg::Y).is_some_and(|id| slot(replacement, MirReg::X) == Some(id))
}

/// A disappearing definition cannot supply a surviving replacement read.
/// Entry values (including a previous loop iteration's value) are not a
/// substitute for a removed in-window store. A replacement must first write
/// the home itself or preserve an original entry-value read. Reads
/// are checked before writes, including address operands
/// and read/modify/write operations. Matchers still own value equivalence for
/// the writes they preserve. This is a dependency check, not an equivalence
/// proof or permission to replace an index with an aliasing source variable.
pub(in crate::mir6502) fn replacement_home_dependencies(
    original: &[MirOp],
    removed: &[MirRemovedHomeDefinition],
    replacement: &[MirOp],
) -> Result<(), MirProofBlocker> {
    let mut unavailable: BTreeSet<_> = removed.iter().map(|definition| definition.home).collect();
    let entry_alias_reads = crate::mir6502::analysis::pointer_byte_plus_one::entry_read_homes(original,replacement);
    // Retain unchanged reads of the window-entry value (e.g. the input to an
    // accumulator chain whose later scratch store is removed). Match each
    // original read at most once, and only before the first possible write:
    // even a conditional clobber may replace the window-entry value.
    let mut written = BTreeSet::new();
    let mut entry_reads = Vec::new();
    for op in original {
        let effects = classify_op(op);
        for home in effects
            .homes
            .reads
            .iter()
            .chain(&effects.addresses.pair_reads)
        {
            if unavailable.contains(home) && !written.contains(home) {
                entry_reads.push((*home, op));
            }
        }
        written.extend(effects.homes.writes);
        written.extend(effects.addresses.pair_writes);
    }
    for (op_index, op) in replacement.iter().enumerate() {
        let effects = classify_op(op);
        for home in effects
            .homes
            .reads
            .iter()
            .chain(&effects.addresses.pair_reads)
        {
            if unavailable.contains(home) {
                if let Some(index) = entry_reads
                    .iter()
                    .position(|(entry_home, entry_op)| {
                        entry_home == home && preserves_entry_read(entry_op, op)
                    })
                {
                    entry_reads.remove(index);
                    continue;
                }
                return Err(MirProofBlocker::ReplacementHomeRead {
                    home: *home,
                    op_index,
                });
            }
        }
        // Unknown readers can observe fixed ABI homes, but private spills and
        // virtual ZP cannot escape. Possible writes do not establish a value.
        if effects.homes.unknown_reads {
            if let Some(home) = unavailable
                .iter()
                .find(|home| matches!(home, MirHomeByte::FixedZeroPage(_))
                    && !entry_alias_reads.is_some_and(|entries| entries.contains(home)))
            {
                return Err(MirProofBlocker::ReplacementHomeRead {
                    home: *home,
                    op_index,
                });
            }
        }
        for home in effects
            .homes
            .definite_writes
            .iter()
            .chain(&effects.addresses.pair_writes)
        {
            unavailable.remove(home);
        }
    }
    Ok(())
}

fn defined_homes(op: &MirOp) -> BTreeSet<MirHomeByte> {
    let effects = classify_op(op);
    effects
        .homes
        .definite_writes
        .into_iter()
        .chain(effects.addresses.pair_writes)
        .collect()
}

fn home_write_counts(ops: &[MirOp]) -> BTreeMap<MirHomeByte, usize> {
    let mut counts = BTreeMap::new();
    for op in ops {
        // Exit-state changes still include possible clobbers, independently
        // of the guaranteed definitions counted by removal proofs above.
        let effects = classify_op(op);
        let writes: BTreeSet<_> = effects
            .homes
            .writes
            .into_iter()
            .chain(effects.addresses.pair_writes)
            .collect();
        for home in writes {
            *counts.entry(home).or_default() += 1;
        }
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::analysis::posthome::PostHomeAnalysisSnapshot;
    use crate::mir6502::analysis::sites::MirRoutineGeneration;
    use crate::mir6502::ir::{
        MirAddr, MirBlock, MirDef, MirEffects, MirFixedZpSlot, MirFrame, MirMem, MirReg,
        MirRoutineAbi, MirSpillId, MirTerminator, MirValue, MirWidth, RoutineId,
    };

    fn store(id: u32) -> MirOp {
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::Spill {
                id: MirSpillId(id),
                offset: 0,
            }),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        }
    }

    fn load(id: u32) -> MirOp {
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(MirMem::Spill {
                id: MirSpillId(id),
                offset: 0,
            }),
            width: MirWidth::Byte,
        }
    }

    fn store_fixed(slot: u8) -> MirOp {
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(slot))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        }
    }

    fn load_fixed(slot: u8) -> MirOp {
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(slot))),
            width: MirWidth::Byte,
        }
    }

    fn routine(ops: Vec<MirOp>, terminator: MirTerminator) -> MirRoutine {
        MirRoutine {
            direct_result_abi: None,
            scalar_signature: None,
            inline: Default::default(),
            id: RoutineId(0),
            name: "posthome".to_string(),
            abi: MirRoutineAbi::Action,
            frame: MirFrame::default(),
            temps: Vec::new(),
            blocks: vec![MirBlock {
                id: MirBlockId(0),
                label: "entry".to_string(),
                params: Vec::new(),
                ops,
                terminator,
            }],
            effects: MirEffects::default(),
        }
    }

    #[test]
    fn structural_plan_blocks_a_removed_home_definition_used_after_window() {
        let routine = routine(vec![store(0), load(0)], MirTerminator::Return);
        let snapshot =
            PostHomeAnalysisSnapshot::new(&routine, MirRoutineGeneration::initial()).unwrap();
        let context = PostHomeRewriteContext::new(&snapshot);
        assert!(
            structural_plan(
                &routine,
                &context,
                MirBlockId(0),
                0..1,
                Vec::new(),
                MirExitStateChange::default(),
                "remove-store",
                0,
            )
            .is_none()
        );
        let blocked = context.take_blocked_sites();
        assert_eq!(blocked.len(), 1);
        assert_eq!(blocked[0].stat, "remove-store");
        assert_eq!(blocked[0].reason, "home-definition-live");
        assert!(context.take_blocked_sites().is_empty());
    }

    #[test]
    fn structural_plan_accepts_a_transient_home_definition_overwritten_later() {
        let routine = routine(vec![store(0), store(0)], MirTerminator::Return);
        let snapshot =
            PostHomeAnalysisSnapshot::new(&routine, MirRoutineGeneration::initial()).unwrap();
        let context = PostHomeRewriteContext::new(&snapshot);
        let plan = structural_plan(
            &routine,
            &context,
            MirBlockId(0),
            0..1,
            Vec::new(),
            MirExitStateChange::default(),
            "remove-store",
            0,
        )
        .unwrap();
        assert_eq!(plan.removed_homes.len(), 1);
        assert!(plan.estimated_byte_saving > 0);
        assert!(plan.estimated_cycle_saving > 0);
    }

    #[test]
    fn structural_plan_blocks_retargeting_when_old_or_new_pointer_home_is_live() {
        for later_read in [0xA8, 0xAC] {
            let routine = routine(
                vec![store_fixed(0xA8), load_fixed(later_read)],
                MirTerminator::Return,
            );
            let snapshot =
                PostHomeAnalysisSnapshot::new(&routine, MirRoutineGeneration::initial()).unwrap();
            let context = PostHomeRewriteContext::new(&snapshot);
            assert!(
                structural_plan(
                    &routine,
                    &context,
                    MirBlockId(0),
                    0..1,
                    vec![store_fixed(0xAC)],
                    MirExitStateChange::default(),
                    "retarget-pointer-home",
                    0,
                )
                .is_none(),
                "later read of ${later_read:02X} must block pointer-home retargeting"
            );
        }
    }

    #[test]
    fn structural_plan_rejects_removed_staging_used_in_address_operands() {
        use crate::mir6502::ir::{MirAddressConsumer, MirPointerPair};
        let lane = |id| {
            MirValue::PointerCell(MirMem::Spill {
                id: MirSpillId(id),
                offset: 0,
            })
        };
        let word = |lo, hi| MirValue::Word {
            lo: Box::new(lo),
            hi: Box::new(hi),
        };
        for (base, index) in [
            (MirValue::ConstU16(0x5000), word(lane(0), lane(1))),
            (
                MirValue::ConstU16(0x5000),
                word(lane(0), MirValue::ConstU8(0)),
            ),
            (
                MirValue::ConstU16(0x5000),
                word(MirValue::ConstU8(0), lane(1)),
            ),
            (word(lane(0), lane(1)), MirValue::ConstU8(0)),
        ] {
            let address = MirOp::MaterializeIndexedAddress {
                consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                    lo: MirFixedZpSlot(0xA8),
                }),
                base,
                index,
                scale: 2,
            };
            let routine = routine(
                vec![store(0), store(1), address.clone()],
                MirTerminator::Return,
            );
            let snapshot =
                PostHomeAnalysisSnapshot::new(&routine, MirRoutineGeneration::initial()).unwrap();
            let context = PostHomeRewriteContext::new(&snapshot);
            assert!(
                structural_plan(
                    &routine,
                    &context,
                    MirBlockId(0),
                    0..3,
                    vec![address],
                    MirExitStateChange::default(),
                    "staging",
                    0
                )
                .is_none()
            );
            assert_eq!(
                context.take_blocked_sites()[0].reason,
                "replacement-home-read"
            );
        }
    }

    #[test]
    fn finite_may_write_cannot_supply_a_removed_definition() {
        use crate::mir6502::ir::{MirMemoryEffect, MirMemoryRegion, MirMemoryRegionKind};
        let may_write = MirOp::Barrier {
            effects: MirEffects {
                memory_writes: MirMemoryEffect::Regions(vec![MirMemoryRegion {
                    kind: MirMemoryRegionKind::ZeroPage,
                    offset: 0xe4,
                    size: 1,
                }]),
                ..MirEffects::default()
            },
        };
        let definition = MirRemovedHomeDefinition {
            home: MirHomeByte::FixedZeroPage(MirFixedZpSlot(0xe4)),
            store: MirSite::Op {
                block: MirBlockId(0),
                op_index: 1,
            },
        };
        assert!(
            replacement_home_dependencies(&[], &[definition], &[may_write.clone(), load_fixed(0xe4)])
                .is_err()
        );
        assert!(
            replacement_home_dependencies(&[], &[definition], &[store_fixed(0xe4), load_fixed(0xe4)])
                .is_ok()
        );
        // A read following a possible clobber is not an unchanged entry read.
        assert!(
            replacement_home_dependencies(
                &[may_write.clone(), load_fixed(0xe4), store_fixed(0xe4)],
                &[MirRemovedHomeDefinition {
                    store: MirSite::Op {
                        block: MirBlockId(0),
                        op_index: 2,
                    },
                    ..definition
                }],
                &[load_fixed(0xe4)],
            )
            .is_err()
        );
        assert_eq!(
            removed_home_definitions(
                MirBlockId(0),
                &(0..2),
                &[may_write.clone(), store_fixed(0xe4)],
                &[may_write]
            ),
            vec![definition]
        );
    }

    #[test]
    fn replacement_home_reads_require_an_earlier_replacement_write() {
        let removed = vec![MirRemovedHomeDefinition {
            home: MirHomeByte::Spill {
                id: MirSpillId(0),
                offset: 0,
            },
            store: MirSite::Op {
                block: MirBlockId(0),
                op_index: 0,
            },
        }];
        assert!(replacement_home_dependencies(&[], &removed, &[load(0), store(0)]).is_err());
        assert!(replacement_home_dependencies(&[], &removed, &[store(0), load(0)]).is_ok());
        assert!(replacement_home_dependencies(&[], &removed, &[load(1)]).is_ok());
        assert!(
            replacement_home_dependencies(&[load(0), store(0), load(0)], &removed, &[load(0)])
                .is_ok()
        );
        assert!(
            replacement_home_dependencies(
                &[load(0), store(0), load(0)],
                &removed,
                &[load(0), load(0)]
            )
            .is_err()
        );
        let mut read_modify_write = store(0);
        if let MirOp::Store { src, .. } = &mut read_modify_write {
            *src = MirValue::PointerCell(MirMem::Spill {
                id: MirSpillId(0),
                offset: 0,
            });
        }
        assert!(replacement_home_dependencies(&[], &removed, &[read_modify_write]).is_err());
    }

    #[test]
    fn structural_plan_keeps_a_definition_read_on_the_backedge() {
        use crate::mir6502::ir::MirEdge;
        let routine = routine(
            vec![load(0), store(0)],
            MirTerminator::Jump(MirEdge {
                target: MirBlockId(0),
                args: Vec::new(),
            }),
        );
        let snapshot =
            PostHomeAnalysisSnapshot::new(&routine, MirRoutineGeneration::initial()).unwrap();
        let context = PostHomeRewriteContext::new(&snapshot);
        assert!(
            structural_plan(
                &routine,
                &context,
                MirBlockId(0),
                1..2,
                Vec::new(),
                MirExitStateChange::default(),
                "loop-store",
                0
            )
            .is_none()
        );
        assert_eq!(
            context.take_blocked_sites()[0].reason,
            "home-definition-live"
        );
    }
}
