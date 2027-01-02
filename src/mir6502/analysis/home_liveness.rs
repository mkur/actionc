#![allow(dead_code)] // Post-home rewrite consumers arrive in later workflow slices.

use std::collections::{BTreeMap, BTreeSet};

use crate::analysis::dataflow::{DataflowDirection, DataflowProblem, solve_dataflow};
use crate::mir6502::analysis::cfg::MirCfg;
use crate::mir6502::analysis::effects::{
    MirHomeByte, MirHomeEffects, classify_posthome_op, classify_terminator,
};
use crate::mir6502::analysis::sites::MirSite;
use crate::mir6502::ir::{
    MirBlockId, MirCond, MirDef, MirFixedZpSlot, MirRoutine, MirSpillId, MirTerminator, MirValue,
};

const ACTION_RETURN_HOME_BASE: u8 = 0xA0;
const ACTION_RETURN_HOME_BYTES: u8 = 2;

/// Backward may-liveness for compiler-managed byte homes after temp
/// materialization. A byte is live when some path can read its current value
/// before a definite overwrite.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct MirHomeLiveSet {
    homes: BTreeSet<MirHomeByte>,
}

impl MirHomeLiveSet {
    pub(in crate::mir6502) fn contains(&self, home: MirHomeByte) -> bool {
        self.homes.contains(&home)
    }

    pub(in crate::mir6502) fn iter(&self) -> impl Iterator<Item = MirHomeByte> + '_ {
        self.homes.iter().copied()
    }

    pub(in crate::mir6502) fn len(&self) -> usize {
        self.homes.len()
    }

    fn insert(&mut self, home: MirHomeByte) {
        self.homes.insert(home);
    }

    fn extend(&mut self, homes: impl IntoIterator<Item = MirHomeByte>) {
        self.homes.extend(homes);
    }

    fn union_with(&mut self, other: &Self) {
        self.homes.extend(other.homes.iter().copied());
    }

    fn subtract(&self, defs: &BTreeSet<MirHomeByte>) -> Self {
        Self {
            homes: self.homes.difference(defs).copied().collect(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct MirHomeBlockLiveness {
    pub uses: MirHomeLiveSet,
    pub defs: MirHomeLiveSet,
    pub live_in: MirHomeLiveSet,
    pub live_out: MirHomeLiveSet,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::mir6502) enum MirHomeLivenessError {
    UnknownBlock(MirBlockId),
    OpOutOfBounds {
        block: MirBlockId,
        op_index: usize,
        op_count: usize,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct MirHomeTransfer {
    pub reads: BTreeSet<MirHomeByte>,
    /// Guaranteed definitions only; possible clobbers cannot kill liveness.
    pub writes: BTreeSet<MirHomeByte>,
}

impl MirHomeTransfer {
    fn apply(&self, live_after: &MirHomeLiveSet) -> MirHomeLiveSet {
        let mut live_before = live_after.subtract(&self.writes);
        live_before.extend(self.reads.iter().copied());
        live_before
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct MirHomeBlockTransfers {
    pub ops: Vec<MirHomeTransfer>,
    pub terminator: MirHomeTransfer,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct MirHomeLiveness {
    blocks: Vec<MirHomeBlockLiveness>,
    block_indices: BTreeMap<MirBlockId, usize>,
    transfers: BTreeMap<MirBlockId, MirHomeBlockTransfers>,
    universe: MirHomeLiveSet,
    evaluations: usize,
}

impl MirHomeLiveness {
    pub(in crate::mir6502) fn analyze(routine: &MirRoutine, cfg: &MirCfg) -> Self {
        Self::with_entry_reads(routine, cfg, &BTreeMap::new())
    }

    /// A call can require fixed inputs in addition to its explicit arguments.
    /// Keep the reaching physical values live up to those particular calls.
    pub(in crate::mir6502) fn with_entry_reads(routine: &MirRoutine, cfg: &MirCfg,
        reads: &BTreeMap<(MirBlockId, usize), BTreeSet<MirHomeByte>>) -> Self {
        let (universe, mut transfers) =
            collect_home_inputs(routine, reads.values().flatten().copied());
        for (&(block, index), inputs) in reads {
            transfers.get_mut(&block).expect("call belongs to the routine").ops[index].reads.extend(inputs);
        }
        let boundaries = routine
            .blocks
            .iter()
            .filter(|block| {
                matches!(
                    block.terminator,
                    MirTerminator::Return | MirTerminator::Exit
                )
            })
            .map(|block| (block.id, routine_return_home_uses(routine)))
            .collect::<BTreeMap<_, _>>();
        Self::solve(routine, cfg, universe, transfers, boundaries)
    }

    /// A caller may supply transfers for a specific storage role. In particular,
    /// a scratch write is not a new definition of a resident parameter value.
    pub(in crate::mir6502) fn analyze_transfers(
        routine: &MirRoutine,
        cfg: &MirCfg,
        transfers: BTreeMap<MirBlockId, MirHomeBlockTransfers>,
    ) -> Self {
        let mut universe = MirHomeLiveSet::default();
        for block in transfers.values() {
            for transfer in block.ops.iter().chain(std::iter::once(&block.terminator)) {
                universe.extend(transfer.reads.iter().chain(&transfer.writes).copied());
            }
        }
        Self::solve(routine, cfg, universe, transfers, BTreeMap::new())
    }

    fn solve(
        routine: &MirRoutine, cfg: &MirCfg, universe: MirHomeLiveSet,
        transfers: BTreeMap<MirBlockId, MirHomeBlockTransfers>,
        boundaries: BTreeMap<MirBlockId, MirHomeLiveSet>,
    ) -> Self {
        let facts = transfers.iter().map(|(block, transfers)|
            (*block, block_uses_and_defs(transfers))).collect::<BTreeMap<_, _>>();
        let result = solve_dataflow(
            cfg,
            &HomeLivenessProblem {
                facts: &facts,
                boundaries: &boundaries,
            },
        );
        let block_indices = routine
            .blocks
            .iter()
            .enumerate()
            .map(|(index, block)| (block.id, index))
            .collect();
        let blocks = routine
            .blocks
            .iter()
            .map(|block| {
                let facts = &facts[&block.id];
                MirHomeBlockLiveness {
                    uses: facts.uses.clone(),
                    defs: MirHomeLiveSet {
                        homes: facts.defs.clone(),
                    },
                    live_in: result
                        .in_state(block.id)
                        .cloned()
                        .unwrap_or_else(|| facts.uses.clone()),
                    live_out: result.out_state(block.id).cloned().unwrap_or_default(),
                }
            })
            .collect();
        Self {
            blocks,
            block_indices,
            transfers,
            universe,
            evaluations: result.evaluations(),
        }
    }

    pub(in crate::mir6502) fn block_by_id(
        &self,
        block: MirBlockId,
    ) -> Option<&MirHomeBlockLiveness> {
        self.block_indices
            .get(&block)
            .and_then(|index| self.blocks.get(*index))
    }

    pub(in crate::mir6502) fn live_in(&self, block: MirBlockId) -> Option<&MirHomeLiveSet> {
        self.block_by_id(block).map(|facts| &facts.live_in)
    }

    pub(in crate::mir6502) fn live_out(&self, block: MirBlockId) -> Option<&MirHomeLiveSet> {
        self.block_by_id(block).map(|facts| &facts.live_out)
    }

    pub(in crate::mir6502) fn universe(&self) -> &MirHomeLiveSet {
        &self.universe
    }

    pub(in crate::mir6502) fn evaluations(&self) -> usize {
        self.evaluations
    }

    /// Walk every instruction once, including its possible paths through the CFG.
    pub(in crate::mir6502) fn visit_sites(
        &self,
        mut visit: impl FnMut(MirSite, &MirHomeTransfer, &MirHomeLiveSet),
    ) {
        for (&block, transfers) in &self.transfers {
            let mut after = self.live_out(block).expect("solved block").clone();
            visit(MirSite::Terminator { block }, &transfers.terminator, &after);
            after = transfers.terminator.apply(&after);
            for (op_index, transfer) in transfers.ops.iter().enumerate().rev() {
                visit(MirSite::Op { block, op_index }, transfer, &after);
                after = transfer.apply(&after);
            }
        }
    }

    /// Whether a home value is live immediately after `site`.
    pub(in crate::mir6502) fn live_after(
        &self,
        home: MirHomeByte,
        site: MirSite,
    ) -> Result<bool, MirHomeLivenessError> {
        let transfers = self.block_transfers(site.block())?;
        let live_out = self
            .live_out(site.block())
            .ok_or(MirHomeLivenessError::UnknownBlock(site.block()))?;
        match site {
            MirSite::BlockEntry { .. } => {
                return Ok(self
                    .live_in(site.block())
                    .is_some_and(|live| live.contains(home)));
            }
            MirSite::Terminator { .. } => {}
            MirSite::Op { op_index, block } => {
                self.validate_op_index(block, op_index, transfers.ops.len())?;
                // For one byte the first read or definite definition decides
                // the answer. A read-modify-write consumes the old value.
                for transfer in transfers.ops[op_index + 1..]
                    .iter()
                    .chain(std::iter::once(&transfers.terminator))
                {
                    if transfer.reads.contains(&home) {
                        return Ok(true);
                    }
                    if transfer.writes.contains(&home) {
                        return Ok(false);
                    }
                }
            }
        }
        Ok(live_out.contains(home))
    }

    fn block_transfers(
        &self,
        block: MirBlockId,
    ) -> Result<&MirHomeBlockTransfers, MirHomeLivenessError> {
        self.transfers
            .get(&block)
            .ok_or(MirHomeLivenessError::UnknownBlock(block))
    }

    fn validate_op_index(
        &self,
        block: MirBlockId,
        op_index: usize,
        op_count: usize,
    ) -> Result<(), MirHomeLivenessError> {
        if op_index < op_count {
            Ok(())
        } else {
            Err(MirHomeLivenessError::OpOutOfBounds {
                block,
                op_index,
                op_count,
            })
        }
    }
}

#[derive(Debug, Clone, Default)]
struct MirHomeBlockFacts {
    uses: MirHomeLiveSet,
    defs: BTreeSet<MirHomeByte>,
}

struct HomeLivenessProblem<'a> {
    facts: &'a BTreeMap<MirBlockId, MirHomeBlockFacts>,
    boundaries: &'a BTreeMap<MirBlockId, MirHomeLiveSet>,
}

impl DataflowProblem<MirCfg> for HomeLivenessProblem<'_> {
    type State = MirHomeLiveSet;

    fn direction(&self) -> DataflowDirection {
        DataflowDirection::Backward
    }

    fn bottom(&self) -> Self::State {
        Self::State::default()
    }

    fn boundary(&self, node: MirBlockId) -> Option<Self::State> {
        self.boundaries.get(&node).cloned()
    }

    fn join(&self, into: &mut Self::State, other: &Self::State) {
        into.union_with(other);
    }

    fn transfer(&self, node: MirBlockId, live_out: &Self::State) -> Self::State {
        let facts = &self.facts[&node];
        let mut live_in = facts.uses.clone();
        live_in.union_with(&live_out.subtract(&facts.defs));
        live_in
    }
}

/// Collect the routine's homes and transfers in one classification pass.
/// Caller-supplied entry reads also belong to the observable universe.
pub(super) fn collect_home_inputs(
    routine: &MirRoutine,
    extra: impl IntoIterator<Item = MirHomeByte>,
) -> (MirHomeLiveSet, BTreeMap<MirBlockId, MirHomeBlockTransfers>) {
    let mut universe = MirHomeLiveSet::default();
    universe.extend(extra);
    if routine
        .blocks
        .iter()
        .any(|b| matches!(b.terminator, MirTerminator::Return | MirTerminator::Exit))
    {
        universe.union_with(&routine_return_home_uses(routine));
    }
    let transfers = build_transfers(routine, HomeUniverse::Collect(&mut universe));
    (universe, transfers)
}

/// Keep the existing conservative two-byte boundary for narrow/unknown entries,
/// and include every declared wide result byte. This is observation, not a proof
/// that any of those bytes has actually been defined.
pub(in crate::mir6502) fn routine_return_home_uses(routine: &MirRoutine) -> MirHomeLiveSet {
    let mut uses = action_return_home_uses();
    if let Some(result) = routine.direct_result_abi {
        uses.extend(crate::mir6502::abi::direct_result_slots(result).iter()
            .map(|s| MirHomeByte::FixedZeroPage(MirFixedZpSlot(*s))));
    }
    uses
}

pub(in crate::mir6502) fn call_return_home_uses(program: &crate::mir6502::ir::MirProgram,
    call: &crate::mir6502::ir::MirOp) -> MirHomeLiveSet {
    use crate::mir6502::ir::{MirOp, MirCallTarget};
    let mut uses = action_return_home_uses();
    if let MirOp::Call { target, abi, .. } = call {
        let callee = match target {
            MirCallTarget::Routine(id) => program.routines.iter().find(|r| r.id == *id),
            _ => None,
        }.or_else(|| abi.library.as_ref().map(|b| b.interface.as_ref()));
        if let Some(callee) = callee { uses.union_with(&routine_return_home_uses(callee)); }
        if !abi.additional_results.is_empty() {
            // The structural verifier validates the public high-word layout.
            uses.extend([0xa2,0xa3].map(|s| MirHomeByte::FixedZeroPage(MirFixedZpSlot(s))));
        }
    }
    uses
}

pub(in crate::mir6502) fn action_return_home_uses() -> MirHomeLiveSet {
    let mut uses = MirHomeLiveSet::default();
    for offset in 0..ACTION_RETURN_HOME_BYTES {
        uses.insert(MirHomeByte::FixedZeroPage(MirFixedZpSlot(
            ACTION_RETURN_HOME_BASE.saturating_add(offset),
        )));
    }
    uses
}

/// Boolean condition identities intentionally survive temp materialization
/// until terminator lowering. Their values already live in the deterministic
/// spill homes used by `materialize_temp_ops`, so post-home liveness must
/// project those logical reads into the corresponding physical byte homes.
fn projected_condition_home_reads(terminator: &MirTerminator) -> BTreeSet<MirHomeByte> {
    let MirTerminator::Branch {
        cond: MirCond::BoolValue(value),
        ..
    } = terminator
    else {
        return BTreeSet::new();
    };
    let mut reads = BTreeSet::new();
    collect_projected_condition_home_reads(value, &mut reads);
    reads
}

fn collect_projected_condition_home_reads(value: &MirValue, reads: &mut BTreeSet<MirHomeByte>) {
    match value {
        MirValue::Def(MirDef::VTemp(id)) => {
            reads.insert(MirHomeByte::Spill {
                id: MirSpillId(id.0.saturating_mul(2)),
                offset: 0,
            });
        }
        MirValue::Def(MirDef::VTempByte { id, byte }) if *byte <= 1 => {
            reads.insert(MirHomeByte::Spill {
                id: MirSpillId(id.0.saturating_mul(2).saturating_add(*byte as u32)),
                offset: 0,
            });
        }
        MirValue::Word { lo, hi } => {
            collect_projected_condition_home_reads(lo, reads);
            collect_projected_condition_home_reads(hi, reads);
        }
        MirValue::ConstU8(_)
        | MirValue::ConstU16(_)
        | MirValue::Def(MirDef::VTempByte { .. } | MirDef::Reg(_))
        | MirValue::PointerCell(_)
        | MirValue::StaticAddr(_)
        | MirValue::GlobalAddr(_)
        | MirValue::StorageAddrByte { .. }
        | MirValue::RoutineAddr(_)
        | MirValue::RoutineAddrByte { .. } => {}
    }
}

/// Specialized clients can supply a narrower set of observable homes.
pub(in crate::mir6502) fn collect_home_transfers(
    routine: &MirRoutine,
    universe: &MirHomeLiveSet,
) -> BTreeMap<MirBlockId, MirHomeBlockTransfers> {
    build_transfers(routine, HomeUniverse::Supplied(universe))
}

enum HomeUniverse<'a> {
    Collect(&'a mut MirHomeLiveSet),
    Supplied(&'a MirHomeLiveSet),
}

fn build_transfers(
    routine: &MirRoutine,
    mut universe: HomeUniverse<'_>,
) -> BTreeMap<MirBlockId, MirHomeBlockTransfers> {
    let mut transfers = BTreeMap::new();
    let mut unknown = Vec::new();
    for block in &routine.blocks {
        let mut transfer = |index: Option<usize>,
                            homes: MirHomeEffects,
                            pair_reads: BTreeSet<MirHomeByte>,
                            pair_writes: BTreeSet<MirHomeByte>| {
            if let HomeUniverse::Collect(set) = &mut universe {
                set.extend(homes.reads.iter().chain(&homes.writes).copied());
                set.extend(pair_reads.iter().chain(&pair_writes).copied());
            }
            if homes.unknown_reads {
                unknown.push((block.id, index));
            }
            // Possible writes belong to the universe but never kill a definition.
            let mut reads = homes.reads;
            let mut writes = homes.definite_writes;
            reads.extend(pair_reads);
            writes.extend(pair_writes);
            MirHomeTransfer { reads, writes }
        };
        let mut ops = Vec::with_capacity(block.ops.len());
        for (index, op) in block.ops.iter().enumerate() {
            let effects = classify_posthome_op(op);
            let mut item = transfer(
                Some(index),
                effects.homes,
                effects.addresses.pair_reads,
                effects.addresses.pair_writes,
            );
            // Compare-to-temp writes its projected spill byte at emission.
            // This projection is not a new externally observable home.
            if matches!(
                effects.kind,
                super::effects::MirOpKind::Compare
                    | super::effects::MirOpKind::CompareIndirectBytes
            ) {
                item.writes
                    .extend(effects.projected_spill_byte_writes.into_iter().map(|byte| {
                        MirHomeByte::Spill {
                            id: byte.id,
                            offset: byte.offset,
                        }
                    }));
            }
            ops.push(item);
        }
        let terminator = transfer(
            None,
            classify_terminator(&block.terminator).homes,
            projected_condition_home_reads(&block.terminator),
            BTreeSet::new(),
        );
        transfers.insert(block.id, MirHomeBlockTransfers { ops, terminator });
    }

    // An early opaque read may observe a fixed slot mentioned only later.
    // Compiler-private spills and virtual zero-page homes never escape.
    let set = match universe {
        HomeUniverse::Collect(set) => &*set,
        HomeUniverse::Supplied(set) => set,
    };
    for (id, index) in unknown {
        let block = transfers
            .get_mut(&id)
            .expect("transfer belongs to this block");
        let item = match index {
            Some(i) => &mut block.ops[i],
            None => &mut block.terminator,
        };
        item.reads.extend(
            set.iter()
                .filter(|h| matches!(h, MirHomeByte::FixedZeroPage(_))),
        );
    }
    transfers
}

fn block_uses_and_defs(transfers: &MirHomeBlockTransfers) -> MirHomeBlockFacts {
    let mut facts = MirHomeBlockFacts::default();
    for transfer in transfers
        .ops
        .iter()
        .chain(std::iter::once(&transfers.terminator))
    {
        for read in &transfer.reads {
            if !facts.defs.contains(read) {
                facts.uses.insert(*read);
            }
        }
        facts.defs.extend(transfer.writes.iter().copied());
    }
    facts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::ir::{
        MirAddr, MirAddressConsumer, MirBlock, MirDef, MirEdge, MirEffects, MirFixedZpSlot,
        MirFrame, MirMem, MirMemoryEffect, MirOp, MirPointerPair, MirReg, MirRoutineAbi,
        MirSpillId, MirTerminator, MirValue, MirWidth, RoutineId,
    };

    fn spill(id: u32) -> MirHomeByte {
        MirHomeByte::Spill {
            id: MirSpillId(id),
            offset: 0,
        }
    }

    fn spill_mem(id: u32) -> MirMem {
        MirMem::Spill {
            id: MirSpillId(id),
            offset: 0,
        }
    }

    fn store(id: u32, value: u8) -> MirOp {
        MirOp::Store {
            dst: MirAddr::Direct(spill_mem(id)),
            src: MirValue::ConstU8(value),
            width: MirWidth::Byte,
        }
    }

    fn load(id: u32) -> MirOp {
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: MirAddr::Direct(spill_mem(id)),
            width: MirWidth::Byte,
        }
    }

    fn block(id: u32, ops: Vec<MirOp>, terminator: MirTerminator) -> MirBlock {
        MirBlock {
            id: MirBlockId(id),
            label: format!("bb{id}"),
            params: Vec::new(),
            ops,
            terminator,
        }
    }

    fn routine(blocks: Vec<MirBlock>) -> MirRoutine {
        MirRoutine {
            direct_result_abi: None,
            scalar_signature: None,
            inline: Default::default(),
            id: RoutineId(0),
            name: "HomeLiveness".to_string(),
            abi: MirRoutineAbi::Action,
            frame: MirFrame {
                spills: vec![MirSpillId(0), MirSpillId(1)],
                ..MirFrame::default()
            },
            temps: Vec::new(),
            blocks,
            effects: MirEffects::default(),
        }
    }

    fn analyze(routine: &MirRoutine) -> MirHomeLiveness {
        let cfg = MirCfg::from_routine(routine).unwrap();
        MirHomeLiveness::analyze(routine, &cfg)
    }

    #[test]
    fn single_byte_queries_match_the_full_backward_walk() {
        let id = MirBlockId(0);
        let routine = routine(vec![block(
            0,
            vec![load(3), store(0, 1), store(1, 2), load(1)],
            MirTerminator::Jump(MirEdge {
                target: id,
                args: vec![],
            }),
        )]);
        let cfg = MirCfg::from_routine(&routine).unwrap();
        let transfer = |reads: &[u32], writes: &[u32]| MirHomeTransfer {
            reads: reads.iter().copied().map(spill).collect(),
            writes: writes.iter().copied().map(spill).collect(),
        };
        // Include a read-modify-write, a kill before the next read, a
        // terminator use and a value carried through the loop backedge.
        let block = MirHomeBlockTransfers {
            ops: vec![
                transfer(&[3], &[]),
                transfer(&[0], &[0]),
                transfer(&[], &[1]),
                transfer(&[1], &[]),
            ],
            terminator: transfer(&[2], &[]),
        };
        let live = MirHomeLiveness::analyze_transfers(&routine, &cfg, [(id, block)].into());
        live.visit_sites(|site, _, after| {
            for byte in (0..5).map(spill) {
                assert_eq!(
                    live.live_after(byte, site),
                    Ok(after.contains(byte)),
                    "{byte:?} {site:?}"
                );
            }
        });
    }

    #[test]
    fn successor_read_keeps_store_live_and_successor_overwrite_kills_it() {
        let read_successor = routine(vec![
            block(
                0,
                vec![store(0, 1)],
                MirTerminator::Jump(MirEdge {
                    target: MirBlockId(1),
                    args: Vec::new(),
                }),
            ),
            block(1, vec![load(0)], MirTerminator::Return),
        ]);
        let liveness = analyze(&read_successor);
        assert!(liveness.live_out(MirBlockId(0)).unwrap().contains(spill(0)));

        let overwrite_successor = routine(vec![
            block(
                0,
                vec![store(0, 1)],
                MirTerminator::Jump(MirEdge {
                    target: MirBlockId(1),
                    args: Vec::new(),
                }),
            ),
            block(1, vec![store(0, 2), load(0)], MirTerminator::Return),
        ]);
        let liveness = analyze(&overwrite_successor);
        assert!(!liveness.live_out(MirBlockId(0)).unwrap().contains(spill(0)));
    }

    #[test]
    fn abstract_condition_temp_reads_its_materialized_spill_home() {
        let routine = routine(vec![
            block(
                0,
                vec![store(0, 1)],
                MirTerminator::Branch {
                    cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(
                        crate::mir6502::ir::MirTempId(0),
                    ))),
                    then_edge: MirEdge {
                        target: MirBlockId(1),
                        args: Vec::new(),
                    },
                    else_edge: MirEdge {
                        target: MirBlockId(1),
                        args: Vec::new(),
                    },
                },
            ),
            block(1, Vec::new(), MirTerminator::Return),
        ]);
        let liveness = analyze(&routine);
        assert!(
            liveness
                .live_after(
                    spill(0),
                    MirSite::Op {
                        block: MirBlockId(0),
                        op_index: 0,
                    },
                )
                .unwrap()
        );
    }

    #[test]
    fn join_and_loop_follow_every_structural_path() {
        let routine = routine(vec![
            block(
                0,
                vec![store(0, 1)],
                MirTerminator::Branch {
                    cond: crate::mir6502::ir::MirCond::BoolValue(MirValue::ConstU8(1)),
                    then_edge: MirEdge {
                        target: MirBlockId(1),
                        args: Vec::new(),
                    },
                    else_edge: MirEdge {
                        target: MirBlockId(2),
                        args: Vec::new(),
                    },
                },
            ),
            block(
                1,
                vec![store(0, 2)],
                MirTerminator::Jump(MirEdge {
                    target: MirBlockId(3),
                    args: Vec::new(),
                }),
            ),
            block(
                2,
                Vec::new(),
                MirTerminator::Jump(MirEdge {
                    target: MirBlockId(3),
                    args: Vec::new(),
                }),
            ),
            block(
                3,
                vec![load(0)],
                MirTerminator::Jump(MirEdge {
                    target: MirBlockId(3),
                    args: Vec::new(),
                }),
            ),
        ]);
        let liveness = analyze(&routine);
        assert!(liveness.live_out(MirBlockId(0)).unwrap().contains(spill(0)));
        assert!(liveness.evaluations() > routine.blocks.len());
    }

    #[test]
    fn local_overwrite_kills_only_the_older_definition() {
        let routine = routine(vec![block(
            0,
            vec![store(0, 1), store(0, 2), load(0)],
            MirTerminator::Return,
        )]);
        let liveness = analyze(&routine);
        assert!(
            !liveness
                .live_after(
                    spill(0),
                    MirSite::Op {
                        block: MirBlockId(0),
                        op_index: 0,
                    }
                )
                .unwrap()
        );
        assert!(
            liveness
                .live_after(
                    spill(0),
                    MirSite::Op {
                        block: MirBlockId(0),
                        op_index: 1,
                    }
                )
                .unwrap()
        );
    }

    #[test]
    fn address_consumer_reads_both_pointer_home_bytes() {
        let lo = MirHomeByte::FixedZeroPage(MirFixedZpSlot(0xAC));
        let hi = MirHomeByte::FixedZeroPage(MirFixedZpSlot(0xAD));
        let consumer = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
            lo: MirFixedZpSlot(0xAC),
        });
        let routine = routine(vec![block(
            0,
            vec![MirOp::LoadIndirect {
                consumer,
                dst: MirDef::Reg(MirReg::A),
                offset: 0,
            }],
            MirTerminator::Return,
        )]);
        let liveness = analyze(&routine);
        let live_in = liveness.live_in(MirBlockId(0)).unwrap();
        assert!(live_in.contains(lo));
        assert!(live_in.contains(hi));
    }

    #[test]
    fn action_return_slot_bytes_are_abi_boundary_uses() {
        let lo = MirHomeByte::FixedZeroPage(MirFixedZpSlot(0xA0));
        let hi = MirHomeByte::FixedZeroPage(MirFixedZpSlot(0xA1));
        let routine = routine(vec![block(0, Vec::new(), MirTerminator::Return)]);
        let liveness = analyze(&routine);
        let live_out = liveness.live_out(MirBlockId(0)).unwrap();
        assert!(live_out.contains(lo));
        assert!(live_out.contains(hi));
    }

    #[test]
    fn early_opaque_read_sees_later_and_extra_fixed_homes_only_in_the_requested_scope() {
        let late = MirFixedZpSlot(0x90);
        let extra = MirHomeByte::FixedZeroPage(MirFixedZpSlot(0x98));
        let r = routine(vec![
            block(
                1,
                vec![MirOp::Barrier {
                    effects: MirEffects {
                        memory_reads: MirMemoryEffect::Unknown,
                        ..Default::default()
                    },
                }],
                MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
            ),
            block(
                3,
                vec![
                    store(0, 7),
                    MirOp::Store {
                        dst: MirAddr::Direct(MirMem::FixedZeroPage(late)),
                        src: MirValue::ConstU8(3),
                        width: MirWidth::Byte,
                    },
                ],
                MirTerminator::Return,
            ),
        ]);
        let (universe, transfers) = collect_home_inputs(&r, [extra]);
        assert!(universe.contains(spill(0)));
        let early = &transfers[&MirBlockId(1)].ops[0];
        assert!(!early.reads.contains(&spill(0)));
        assert!(early.reads.contains(&extra));
        assert!(early.reads.contains(&MirHomeByte::FixedZeroPage(late)));
        assert!(
            early
                .reads
                .contains(&MirHomeByte::FixedZeroPage(MirFixedZpSlot(0xa0)))
        );
        assert_eq!(transfers, collect_home_transfers(&r, &universe));
        let private = collect_home_transfers(&r, &MirHomeLiveSet::default());
        assert!(!private[&MirBlockId(1)].ops[0].reads.contains(&extra));
    }

    #[test]
    fn unknown_reads_expose_fixed_abi_homes_but_not_private_scratch() {
        let opaque_read = MirOp::Barrier {
            effects: MirEffects {
                memory_reads: MirMemoryEffect::Unknown,
                ..MirEffects::default()
            },
        };
        let unknown_write = MirOp::Barrier {
            effects: MirEffects {
                memory_writes: MirMemoryEffect::Unknown,
                ..MirEffects::default()
            },
        };
        let routine = routine(vec![block(
            0,
            vec![
                store(0, 1),
                unknown_write,
                load(0),
                store(1, 2),
                MirOp::Store {
                    dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xAC))),
                    src: MirValue::ConstU8(3),
                    width: MirWidth::Byte,
                },
                opaque_read,
            ],
            MirTerminator::Return,
        )]);
        let liveness = analyze(&routine);
        assert!(
            liveness
                .live_after(
                    spill(0),
                    MirSite::Op {
                        block: MirBlockId(0),
                        op_index: 0,
                    }
                )
                .unwrap()
        );
        assert!(
            !liveness
                .live_after(
                    spill(1),
                    MirSite::Op {
                        block: MirBlockId(0),
                        op_index: 3,
                    }
                )
                .unwrap()
        );
        assert!(
            liveness
                .live_after(
                    MirHomeByte::FixedZeroPage(MirFixedZpSlot(0xAC)),
                    MirSite::Op {
                        block: MirBlockId(0),
                        op_index: 4,
                    }
                )
                .unwrap()
        );
        assert!(liveness.universe().contains(spill(0)));
        assert!(liveness.universe().contains(spill(1)));
    }
}
