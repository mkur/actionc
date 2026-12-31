#![allow(dead_code)] // Post-home rewrite consumers arrive in later workflow slices.

use std::collections::BTreeMap;

use crate::analysis::dataflow::{DataflowDirection, DataflowProblem, solve_dataflow};
use crate::mir6502::analysis::cfg::MirCfg;
use crate::mir6502::analysis::effects::{
    MirFlagSet, MirMachineEffects, MirOpEffectSummary, MirOpKind, MirTerminatorEffectSummary,
    classify_op, classify_terminator,
};
use crate::mir6502::analysis::known_callees::MirKnownCalleeSummaries;
use crate::mir6502::analysis::sites::MirSite;
use crate::mir6502::ir::{
    MirBlockId, MirCallTarget, MirFlag, MirOp, MirReg, MirRegisterSet, MirRoutine, MirTerminator,
};

/// Backward liveness for physical 6502 state represented by MIR. Flags remain
/// independent because a rewrite can preserve one condition code while
/// destroying another.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct MirMachineLiveSet {
    pub registers: MirRegisterSet,
    pub flags: MirFlagSet,
}

impl MirMachineLiveSet {
    pub(in crate::mir6502) fn register_live(self, reg: MirReg) -> bool {
        register_is_set(self.registers, reg)
    }

    pub(in crate::mir6502) fn stack_pointer_live(self) -> bool {
        self.registers.sp
    }

    pub(in crate::mir6502) fn flag_live(self, flag: MirFlag) -> bool {
        self.flags.contains(flag)
    }

    pub(in crate::mir6502) fn flags_live(self, flags: MirFlagSet) -> bool {
        flags_intersect(self.flags, flags)
    }

    fn all() -> Self {
        Self {
            registers: MirRegisterSet {
                a: true,
                x: true,
                y: true,
                flags: false,
                sp: true,
            },
            flags: MirFlagSet::all(),
        }
    }

    fn union_with(&mut self, other: Self) {
        merge_registers(&mut self.registers, other.registers);
        merge_flags(&mut self.flags, other.flags);
    }

    fn subtract(self, defs: Self) -> Self {
        Self {
            registers: subtract_registers(self.registers, defs.registers),
            flags: subtract_flags(self.flags, defs.flags),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct MirMachineBlockLiveness {
    pub uses: MirMachineLiveSet,
    pub defs: MirMachineLiveSet,
    pub live_in: MirMachineLiveSet,
    pub live_out: MirMachineLiveSet,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::mir6502) enum MirMachineLivenessError {
    UnknownBlock(MirBlockId),
    OpOutOfBounds {
        block: MirBlockId,
        op_index: usize,
        op_count: usize,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct MirMachineTransfer {
    reads: MirMachineLiveSet,
    writes: MirMachineLiveSet,
}

impl MirMachineTransfer {
    fn apply(self, live_after: MirMachineLiveSet) -> MirMachineLiveSet {
        let mut live_before = live_after.subtract(self.writes);
        live_before.union_with(self.reads);
        live_before
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct MirMachineBlockTransfers {
    ops: Vec<MirMachineTransfer>,
    terminator: MirMachineTransfer,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct MirMachineLiveness {
    blocks: Vec<MirMachineBlockLiveness>,
    block_indices: BTreeMap<MirBlockId, usize>,
    transfers: BTreeMap<MirBlockId, MirMachineBlockTransfers>,
    evaluations: usize,
}

impl MirMachineLiveness {
    pub(in crate::mir6502) fn analyze(routine: &MirRoutine, cfg: &MirCfg) -> Self {
        Self::analyze_with_known_callees(routine, cfg, &MirKnownCalleeSummaries::default())
    }

    pub(in crate::mir6502) fn analyze_with_known_callees(
        routine: &MirRoutine,
        cfg: &MirCfg,
        known_callees: &MirKnownCalleeSummaries,
    ) -> Self {
        Self::analyze_with_return_registers_and_known_callees(
            routine,
            cfg,
            MirRegisterSet::default(),
            known_callees,
        )
    }

    pub(in crate::mir6502) fn analyze_with_return_registers(
        routine: &MirRoutine,
        cfg: &MirCfg,
        return_registers: MirRegisterSet,
    ) -> Self {
        Self::analyze_with_return_registers_and_known_callees(
            routine,
            cfg,
            return_registers,
            &MirKnownCalleeSummaries::default(),
        )
    }

    pub(in crate::mir6502) fn analyze_with_return_registers_and_known_callees(
        routine: &MirRoutine,
        cfg: &MirCfg,
        return_registers: MirRegisterSet,
        known_callees: &MirKnownCalleeSummaries,
    ) -> Self {
        Self::analyze_with_policy(routine, cfg, return_registers, known_callees, false, None)
    }

    /// Incoming flags observed before certified definitions. Calls/helpers and
    /// barriers always observe all flags, independently of callee declarations.
    pub(in crate::mir6502) fn entry_flag_inputs(routine: &MirRoutine, cfg: &MirCfg) -> Option<MirFlagSet> {
        Self::entry_inputs(routine, cfg).map(|live| live.flags)
    }

    /// Requirements beyond the ordinary balanced call/return contract. Unlike
    /// rewrite liveness, an entry query does not expose Return's implicit SP use.
    /// Explicit stack reads, opaque effects and certified flag dependencies stay.
    pub(in crate::mir6502) fn entry_inputs(routine: &MirRoutine, cfg: &MirCfg) -> Option<MirMachineLiveSet> {
        let entry = cfg.entry()?;
        let facts = Self::analyze_with_policy(routine, cfg, MirRegisterSet::default(),
            &MirKnownCalleeSummaries::default(), true, None);
        #[cfg(test)]
        super::entry_flags::record_evaluations(facts.evaluations());
        facts.live_in(entry)
    }

    /// Entry composition supplies certified call observations, independently
    /// of rewrite clobbers. Balanced call/return stack traffic is not an input.
    pub(in crate::mir6502) fn entry_inputs_with_calls(
        routine: &MirRoutine, cfg: &MirCfg,
        calls: &dyn Fn(&MirOp) -> Option<(MirMachineLiveSet, MirMachineLiveSet)>,
    ) -> Option<MirMachineLiveSet> {
        Self::analyze_with_policy(routine, cfg, MirRegisterSet::default(),
            &MirKnownCalleeSummaries::default(), true, Some(calls)).live_in(cfg.entry()?)
    }

    /// For local index selection a byte move from a virtual value defines
    /// its destination even when placement later coalesces the move. No
    /// claim about physical flag writes or register contents across a fence.
    pub(in crate::mir6502) fn for_index_selection(routine: &MirRoutine, cfg: &MirCfg) -> Self {
        use crate::mir6502::ir::{MirDef, MirValue, MirWidth};
        let transfer = |op: &MirOp| {
            let MirOp::Move {
                dst: MirDef::Reg(MirReg::A),
                src: MirValue::Def(MirDef::VTemp(_) | MirDef::VTempByte { .. }),
                width: MirWidth::Byte,
            } = op
            else {
                return None;
            };
            let mut writes = MirMachineLiveSet::default();
            writes.registers.a = true;
            Some((MirMachineLiveSet::default(), writes))
        };
        Self::analyze_with_policy(
            routine,
            cfg,
            MirRegisterSet::default(),
            &MirKnownCalleeSummaries::default(),
            false,
            Some(&transfer),
        )
    }

    /// Liveness across a pre-home Boolean split. No operations move across
    /// the split, so an ordering fence still passes all live state through
    /// but does not itself execute a machine instruction. Keep actual
    /// volatile accesses, machine blocks and explicit observations intact.
    pub(in crate::mir6502) fn for_value_split(routine: &MirRoutine, cfg: &MirCfg) -> Self {
        use crate::mir6502::ir::{
            MirBinaryOp, MirCarryOut, MirCompareOp, MirCondDest, MirDef, MirEffects,
            MirMemoryEffect, MirValue, MirWidth,
        };

        let fence = MirEffects {
            memory_reads: MirMemoryEffect::All,
            memory_writes: MirMemoryEffect::All,
            opaque: true,
            ..MirEffects::default()
        };
        let transfer = |op: &MirOp| {
            let mut writes = MirMachineLiveSet::default();
            match op {
                MirOp::Barrier { effects } if *effects == fence => {}
                // A widened shift explicitly passes its shifted-out bit
                // to the next lane. No carry enters the initial shift.
                MirOp::Binary {
                    op: MirBinaryOp::Lsh | MirBinaryOp::Rsh, width: MirWidth::Byte,
                    left: MirValue::Def(MirDef::VTemp(_) | MirDef::VTempByte { .. }),
                    right: MirValue::ConstU8(1), dst: MirDef::VTempByte { .. },
                    carry_in: None, carry_out: MirCarryOut::Produce,
                } => writes.flags.c = true,
                // These logical flag producers consume a virtual byte, so
                // physical liveness does not recognize the compare yet.
                // Claim only the condition required by this branch recipe.
                MirOp::Compare {
                    dst: MirCondDest::Flags, op, width: MirWidth::Byte, signed: false,
                    left: MirValue::Def(MirDef::VTemp(_)), right: MirValue::ConstU8(_),
                } => match op {
                    MirCompareOp::Lt | MirCompareOp::Ge => writes.flags.c = true,
                    MirCompareOp::Eq | MirCompareOp::Ne => writes.flags.z = true,
                    _ => return None,
                },
                _ => return None,
            }
            Some((MirMachineLiveSet::default(), writes))
        };
        Self::analyze_with_policy(routine, cfg, MirRegisterSet::default(),
            &MirKnownCalleeSummaries::default(), false, Some(&transfer))
    }

    pub(in crate::mir6502) fn value_split_dead(&self, site: MirSite) -> bool {
        self.live_after(site).is_ok_and(|live| {
            !live.flags_live(MirFlagSet::all())
                && ![MirReg::A, MirReg::X, MirReg::Y].into_iter().any(|reg| live.register_live(reg))
        })
    }

    fn analyze_with_policy(
        routine: &MirRoutine, cfg: &MirCfg, return_registers: MirRegisterSet,
        known_callees: &MirKnownCalleeSummaries, entry_flags: bool,
        calls: Option<&dyn Fn(&MirOp) -> Option<(MirMachineLiveSet, MirMachineLiveSet)>>,
    ) -> Self {
        let transfers = routine
            .blocks
            .iter()
            .map(|block| {
                let ops = block
                    .ops
                    .iter()
                    .map(|op| {
                        if let Some((reads, writes)) = calls.and_then(|query| query(op)) {
                            // Only guaranteed definitions belong here, never clobbers.
                            MirMachineTransfer { reads, writes }
                        } else if entry_flags { entry_flag_transfer(op) }
                        else { op_transfer(op, known_callees) }
                    })
                    .collect();
                let terminator = terminator_transfer(&classify_terminator(&block.terminator));
                (block.id, MirMachineBlockTransfers { ops, terminator })
            })
            .collect::<BTreeMap<_, _>>();
        let facts = transfers
            .iter()
            .map(|(block, transfers)| (*block, block_uses_and_defs(transfers)))
            .collect::<BTreeMap<_, _>>();
        let boundaries = routine
            .blocks
            .iter()
            .filter(|block| {
                matches!(
                    block.terminator,
                    MirTerminator::Return | MirTerminator::Exit
                )
            })
            .map(|block| {
                let mut uses = if entry_flags { MirMachineLiveSet::default() } else { action_return_machine_uses() };
                merge_registers(&mut uses.registers, return_registers);
                (block.id, uses)
            })
            .collect::<BTreeMap<_, _>>();
        let result = solve_dataflow(
            cfg,
            &MachineLivenessProblem {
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
                MirMachineBlockLiveness {
                    uses: facts.uses,
                    defs: facts.defs,
                    live_in: result.in_state(block.id).copied().unwrap_or(facts.uses),
                    live_out: result.out_state(block.id).copied().unwrap_or_default(),
                }
            })
            .collect();
        Self {
            blocks,
            block_indices,
            transfers,
            evaluations: result.evaluations(),
        }
    }

    /// Block-local compatibility clients use the same per-flag transfer as
    /// routine entry proofs. Calls remain conservative observation boundaries.
    pub(in crate::mir6502) fn flags_observed_before_tail(
        ops: &[MirOp], terminator: &MirTerminator,
    ) -> MirFlagSet {
        let mut live = terminator_transfer(&classify_terminator(terminator))
            .apply(MirMachineLiveSet::default());
        for op in ops.iter().rev() {
            live = entry_flag_transfer(op).apply(live);
        }
        live.flags
    }

    pub(in crate::mir6502) fn block_by_id(
        &self,
        block: MirBlockId,
    ) -> Option<&MirMachineBlockLiveness> {
        self.block_indices
            .get(&block)
            .and_then(|index| self.blocks.get(*index))
    }

    pub(in crate::mir6502) fn live_in(&self, block: MirBlockId) -> Option<MirMachineLiveSet> {
        self.block_by_id(block).map(|facts| facts.live_in)
    }

    pub(in crate::mir6502) fn live_out(&self, block: MirBlockId) -> Option<MirMachineLiveSet> {
        self.block_by_id(block).map(|facts| facts.live_out)
    }

    pub(in crate::mir6502) fn evaluations(&self) -> usize {
        self.evaluations
    }

    pub(in crate::mir6502) fn live_after(
        &self,
        site: MirSite,
    ) -> Result<MirMachineLiveSet, MirMachineLivenessError> {
        let transfers = self.block_transfers(site.block())?;
        let live_out = self
            .live_out(site.block())
            .ok_or(MirMachineLivenessError::UnknownBlock(site.block()))?;
        match site {
            MirSite::BlockEntry { .. } => self
                .live_in(site.block())
                .ok_or(MirMachineLivenessError::UnknownBlock(site.block())),
            MirSite::Terminator { .. } => Ok(live_out),
            MirSite::Op { block, op_index } => {
                if op_index >= transfers.ops.len() {
                    return Err(MirMachineLivenessError::OpOutOfBounds {
                        block,
                        op_index,
                        op_count: transfers.ops.len(),
                    });
                }
                let mut live = transfers.terminator.apply(live_out);
                for transfer in transfers.ops[op_index + 1..].iter().rev() {
                    live = transfer.apply(live);
                }
                Ok(live)
            }
        }
    }

    pub(in crate::mir6502) fn register_dead_after(
        &self,
        reg: MirReg,
        site: MirSite,
    ) -> Result<bool, MirMachineLivenessError> {
        self.live_after(site).map(|live| !live.register_live(reg))
    }

    pub(in crate::mir6502) fn flags_dead_after(
        &self,
        flags: MirFlagSet,
        site: MirSite,
    ) -> Result<bool, MirMachineLivenessError> {
        self.live_after(site).map(|live| !live.flags_live(flags))
    }

    pub(in crate::mir6502) fn stack_pointer_dead_after(
        &self,
        site: MirSite,
    ) -> Result<bool, MirMachineLivenessError> {
        self.live_after(site).map(|live| !live.stack_pointer_live())
    }

    fn block_transfers(
        &self,
        block: MirBlockId,
    ) -> Result<&MirMachineBlockTransfers, MirMachineLivenessError> {
        self.transfers
            .get(&block)
            .ok_or(MirMachineLivenessError::UnknownBlock(block))
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct MirMachineBlockFacts {
    uses: MirMachineLiveSet,
    defs: MirMachineLiveSet,
}

struct MachineLivenessProblem<'a> {
    facts: &'a BTreeMap<MirBlockId, MirMachineBlockFacts>,
    boundaries: &'a BTreeMap<MirBlockId, MirMachineLiveSet>,
}

impl DataflowProblem<MirCfg> for MachineLivenessProblem<'_> {
    type State = MirMachineLiveSet;

    fn direction(&self) -> DataflowDirection {
        DataflowDirection::Backward
    }

    fn bottom(&self) -> Self::State {
        Self::State::default()
    }

    fn boundary(&self, node: MirBlockId) -> Option<Self::State> {
        self.boundaries.get(&node).copied()
    }

    fn join(&self, into: &mut Self::State, other: &Self::State) {
        into.union_with(*other);
    }

    fn transfer(&self, node: MirBlockId, live_out: &Self::State) -> Self::State {
        let facts = self.facts[&node];
        let mut live_in = live_out.subtract(facts.defs);
        live_in.union_with(facts.uses);
        live_in
    }
}

fn op_transfer(op: &MirOp, known_callees: &MirKnownCalleeSummaries) -> MirMachineTransfer {
    transfer_from_effects(op, &classify_op(op), known_callees)
}

fn transfer_from_effects(
    op: &MirOp,
    effects: &MirOpEffectSummary,
    known_callees: &MirKnownCalleeSummaries,
) -> MirMachineTransfer {
    let mut reads = machine_reads(&effects.machine);
    let mut writes = machine_writes(&effects.machine);
    if let MirOp::Call {
        target: target @ MirCallTarget::Routine(_),
        ..
    } = op
        && let Some(summary) = known_callees.for_target(target)
    {
        for register in [MirReg::X, MirReg::Y] {
            if summary.preserves_register(register) {
                clear_register(&mut writes.registers, register);
            }
        }
    }

    // Conservative clobbers are may-defs: they cannot kill a value that is
    // live after the operation, but they also do not make an otherwise-dead
    // incoming value observable. Keeping them out of both `reads` and the
    // definite `writes` set gives exactly that transfer behavior.
    if effects.machine.uses_previous_carry {
        reads.flags.c = true;
    }
    if matches!(effects.kind, MirOpKind::Call | MirOpKind::RuntimeHelper) {
        reads.registers.sp = true;
    }
    if effects.memory.opaque {
        reads.union_with(MirMachineLiveSet::all());
    }
    MirMachineTransfer { reads, writes }
}

// May-clobbers are not certified definitions for incoming flag proofs.
fn entry_flag_transfer(op: &MirOp) -> MirMachineTransfer {
    let effects = classify_op(op);
    let mut transfer = transfer_from_effects(op, &effects, &MirKnownCalleeSummaries::default());
    if effects.machine.unknown_flag_or_a_effects
        || effects.machine.opaque_flag_or_a_effects
        || matches!(op, MirOp::Call {..} | MirOp::RuntimeHelper {..} | MirOp::SArgsCapture { .. } | MirOp::Barrier {..} | MirOp::MachineBlock {..})
    {
        transfer.reads.flags = MirFlagSet::all();
    }
    transfer
}

fn terminator_transfer(effects: &MirTerminatorEffectSummary) -> MirMachineTransfer {
    MirMachineTransfer {
        reads: machine_reads(&effects.machine),
        writes: machine_writes(&effects.machine),
    }
}

fn machine_reads(effects: &MirMachineEffects) -> MirMachineLiveSet {
    MirMachineLiveSet {
        registers: normalized_registers(effects.register_reads),
        flags: effects.flag_reads,
    }
}

fn machine_writes(effects: &MirMachineEffects) -> MirMachineLiveSet {
    MirMachineLiveSet {
        registers: normalized_registers(effects.register_writes),
        flags: effects.flag_writes,
    }
}

fn block_uses_and_defs(transfers: &MirMachineBlockTransfers) -> MirMachineBlockFacts {
    let mut facts = MirMachineBlockFacts::default();
    for transfer in transfers
        .ops
        .iter()
        .chain(std::iter::once(&transfers.terminator))
    {
        let mut exposed = transfer.reads.subtract(facts.defs);
        facts.uses.union_with(exposed);
        exposed = transfer.writes;
        facts.defs.union_with(exposed);
    }
    facts
}

fn action_return_machine_uses() -> MirMachineLiveSet {
    let mut uses = MirMachineLiveSet::default();
    uses.registers.sp = true;
    uses
}

fn normalized_registers(mut registers: MirRegisterSet) -> MirRegisterSet {
    registers.flags = false;
    registers
}

fn register_is_set(registers: MirRegisterSet, reg: MirReg) -> bool {
    match reg {
        MirReg::A => registers.a,
        MirReg::X => registers.x,
        MirReg::Y => registers.y,
    }
}

fn clear_register(registers: &mut MirRegisterSet, reg: MirReg) {
    match reg {
        MirReg::A => registers.a = false,
        MirReg::X => registers.x = false,
        MirReg::Y => registers.y = false,
    }
}

fn merge_registers(into: &mut MirRegisterSet, other: MirRegisterSet) {
    into.a |= other.a;
    into.x |= other.x;
    into.y |= other.y;
    into.sp |= other.sp;
    into.flags = false;
}

fn subtract_registers(mut live: MirRegisterSet, defs: MirRegisterSet) -> MirRegisterSet {
    live.a &= !defs.a;
    live.x &= !defs.x;
    live.y &= !defs.y;
    live.sp &= !defs.sp;
    live.flags = false;
    live
}

fn merge_flags(into: &mut MirFlagSet, other: MirFlagSet) {
    into.c |= other.c;
    into.z |= other.z;
    into.n |= other.n;
    into.v |= other.v;
}

fn subtract_flags(mut live: MirFlagSet, defs: MirFlagSet) -> MirFlagSet {
    live.c &= !defs.c;
    live.z &= !defs.z;
    live.n &= !defs.n;
    live.v &= !defs.v;
    live
}

fn flags_intersect(left: MirFlagSet, right: MirFlagSet) -> bool {
    left.c && right.c || left.z && right.z || left.n && right.n || left.v && right.v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::ir::{
        MirBlock, MirCallAbi, MirCallTarget, MirCond, MirDef, MirEdge, MirEffects, MirFlagTest,
        MirFrame, MirMachineBlockId, MirOp, MirProgram, MirRoutineAbi, MirValue, MirWidth,
        RoutineId,
    };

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
            name: "MachineLiveness".to_string(),
            abi: MirRoutineAbi::Action,
            frame: MirFrame::default(),
            temps: Vec::new(),
            blocks,
            effects: MirEffects::default(),
        }
    }

    fn analyze(routine: &MirRoutine) -> MirMachineLiveness {
        let cfg = MirCfg::from_routine(routine).unwrap();
        MirMachineLiveness::analyze(routine, &cfg)
    }

    fn op_site(block: u32, op_index: usize) -> MirSite {
        MirSite::Op {
            block: MirBlockId(block),
            op_index,
        }
    }

    fn load_imm(reg: MirReg, value: u16) -> MirOp {
        MirOp::LoadImm {
            dst: MirDef::Reg(reg),
            value,
            width: MirWidth::Byte,
        }
    }

    #[test]
    fn entry_transfers_keep_the_same_flag_inputs_for_block_and_routine_queries() {
        let opaque = MirOp::MachineBlock {
            id: MirMachineBlockId(0),
            effects: MirEffects { opaque: true, ..Default::default() },
        };
        let load = load_imm(MirReg::A, 42);
        for (ops, expected) in [
            (vec![opaque.clone()], MirFlagSet::all()),
            (vec![load, opaque], MirFlagSet { c: true, v: true, ..Default::default() }),
        ] {
            assert_eq!(MirMachineLiveness::flags_observed_before_tail(&ops, &MirTerminator::Return), expected);
            let r = routine(vec![block(0, ops, MirTerminator::Return)]);
            let cfg = MirCfg::from_routine(&r).unwrap();
            assert_eq!(MirMachineLiveness::entry_flag_inputs(&r, &cfg), Some(expected));
        }
    }

    #[test]
    fn callee_facts_compare_entry_definitions_follow_cfg_paths() {
        use crate::mir6502::ir::{MirAddressConsumer as C, MirBinaryOp, MirCarryIn,
            MirCarryOut, MirCompareOp, MirCondDest, MirFixedZpSlot, MirPointerPair, MirTempId};
        let pair = MirPointerPair::Fixed { lo: MirFixedZpSlot(0xac) };
        let compare = |left, right, offset| MirOp::CompareIndirectBytes {
            dst: MirCondDest::Flags, op: MirCompareOp::Eq, left, right, offset, signed: false,
        };
        let ordinary = compare(C::IndirectIndexedY(pair), C::IndirectIndexedY(pair), 0);
        let flags = |r: MirRoutine| {
            let cfg = MirCfg::from_routine(&r).unwrap();
            MirMachineLiveness::entry_flag_inputs(&r, &cfg).unwrap()
        };
        for op in [ordinary.clone(), compare(C::IndirectIndexedY(pair), C::IndirectIndexedY(pair), 255),
            MirOp::Compare { dst: MirCondDest::Flags, op: MirCompareOp::Ge,
                left: MirValue::Def(MirDef::Reg(MirReg::A)),
                right: MirValue::PointerCell(crate::mir6502::ir::MirMem::Absolute(0x7000)),
                width: MirWidth::Byte, signed: false },
            compare(C::LiveIndirectIndexedY(pair), C::LiveIndirectIndexedY(pair), 0)] {
            assert_eq!(entry_flag_transfer(&op).writes.flags,
                MirFlagSet { c: true, z: true, n: true, v: false });
            for test in [MirFlagTest::CSet, MirFlagTest::ZSet, MirFlagTest::NSet, MirFlagTest::VSet] {
                let f = flags(routine(vec![
                    block(0, vec![op.clone()], branch(test.clone(), 1, 2)),
                    block(1, vec![], MirTerminator::Return), block(2, vec![], MirTerminator::Return),
                ]));
                assert_eq!(f, MirFlagSet { v: test == MirFlagTest::VSet, ..Default::default() });
            }
        }
        // A loop does not resurrect the incoming C once every path defines it.
        assert!(!flags(routine(vec![block(0, vec![ordinary.clone()], branch(MirFlagTest::CSet, 0, 1)),
            block(1, vec![], MirTerminator::Return)])).c);
        // A compare on only one arm cannot hide the other arm's incoming C.
        assert!(flags(routine(vec![block(0, vec![], branch(MirFlagTest::ZSet, 1, 2)),
            block(1, vec![ordinary.clone()], MirTerminator::Jump(MirEdge::plain(MirBlockId(2)))),
            block(2, vec![], branch(MirFlagTest::CSet, 3, 3)),
            block(3, vec![], MirTerminator::Return)])).c);
        let adc = MirOp::Binary { op: MirBinaryOp::Add, dst: MirDef::Reg(MirReg::A),
            left: MirValue::Def(MirDef::Reg(MirReg::A)), right: MirValue::ConstU8(0),
            width: MirWidth::Byte, carry_in: Some(MirCarryIn::FromPrevious), carry_out: MirCarryOut::Ignore };
        assert!(flags(routine(vec![block(0, vec![adc, ordinary.clone()], MirTerminator::Return)])).c);
        let mut signed = ordinary.clone();
        if let MirOp::CompareIndirectBytes { signed, .. } = &mut signed { *signed = true; }
        let mut temp = ordinary.clone();
        if let MirOp::CompareIndirectBytes { dst, .. } = &mut temp { *dst = MirCondDest::Temp(MirTempId(0)); }
        for op in [signed, temp,
            compare(C::IndirectIndexedY(pair), C::IndirectIndexedY(pair), 256),
            compare(C::LiveIndirectIndexedY(pair), C::IndirectIndexedY(pair), 0),
            compare(C::LiveIndirectIndexedY(pair), C::LiveIndirectIndexedY(pair), 1),
            compare(C::PagedIndirectIndexedY(pair), C::PagedIndirectIndexedY(pair), 0),
        ] {
            assert_eq!(entry_flag_transfer(&op).writes.flags, MirFlagSet::default(), "{op:?}");
        }
    }

    #[test]
    fn native_indexed_arithmetic_certifies_initialized_carry_at_entry() {
        use crate::mir6502::ir::{MirBinaryOp, MirByteIndexedSource, MirCarryIn, MirCarryOut, MirFixedZpSlot};
        for (op, carry, required) in [
            (MirBinaryOp::Add, Some(MirCarryIn::Clear), false),
            (MirBinaryOp::Sub, Some(MirCarryIn::Set), false),
            (MirBinaryOp::Add, Some(MirCarryIn::FromPrevious), true),
            (MirBinaryOp::And, None, true),
            (MirBinaryOp::Or, None, true),
            (MirBinaryOp::Xor, None, true),
        ] {
            let r = routine(vec![block(0, vec![
                MirOp::BinaryDirectIndexedByte { op,
                    source: MirByteIndexedSource::FixedIndirectY { zp: MirFixedZpSlot(0xe0) },
                    carry_in: carry, carry_out: MirCarryOut::Ignore },
                MirOp::Binary { op: MirBinaryOp::Add, dst: MirDef::Reg(MirReg::A),
                    left: MirValue::Def(MirDef::Reg(MirReg::A)), right: MirValue::ConstU8(0),
                    width: MirWidth::Byte, carry_in: Some(MirCarryIn::FromPrevious), carry_out: MirCarryOut::Ignore },
            ], MirTerminator::Return)]);
            let cfg = MirCfg::from_routine(&r).unwrap();
            assert_eq!(MirMachineLiveness::entry_flag_inputs(&r, &cfg).unwrap().c, required, "{op:?} {carry:?}");
        }
    }

    #[test]
    fn known_callee_preservation_keeps_index_values_live_across_calls() {
        let call = MirOp::Call {
            additional_results: Vec::new(),
            target: MirCallTarget::Routine(RoutineId(1)),
            abi: MirCallAbi {
                library: None,
                additional_results: Vec::new(),
                params: Vec::new(),
                result: None,
                clobbers: MirRegisterSet {
                    a: true,
                    x: true,
                    y: true,
                    flags: true,
                    ..MirRegisterSet::default()
                },
                preserves: MirRegisterSet::default(),
            },
            args: Vec::new(),
            result: None,
            effects: MirEffects::default(),
        };
        let caller = routine(vec![block(
            0,
            vec![
                load_imm(MirReg::Y, 7),
                call,
                MirOp::Store {
                    dst: crate::mir6502::ir::MirAddr::Direct(crate::mir6502::ir::MirMem::Absolute(
                        0x4000,
                    )),
                    src: MirValue::Def(MirDef::Reg(MirReg::Y)),
                    width: MirWidth::Byte,
                },
            ],
            MirTerminator::Return,
        )]);
        let callee = MirRoutine {
            direct_result_abi: None,
            scalar_signature: None,
            inline: Default::default(),
            id: RoutineId(1),
            name: "PreservesY".to_string(),
            abi: MirRoutineAbi::Action,
            frame: MirFrame::default(),
            temps: Vec::new(),
            blocks: vec![block(1, Vec::new(), MirTerminator::Return)],
            effects: MirEffects::default(),
        };
        let program = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![caller.clone(), callee],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };
        let summaries = MirKnownCalleeSummaries::analyze(&program);
        let cfg = MirCfg::from_routine(&caller).unwrap();
        let conservative = MirMachineLiveness::analyze(&caller, &cfg);
        let known = MirMachineLiveness::analyze_with_known_callees(&caller, &cfg, &summaries);

        // ABI clobbers alone cannot kill the preceding value, even without
        // a known callee's explicit preservation fact.
        assert!(
            !conservative
                .register_dead_after(MirReg::Y, op_site(0, 0))
                .unwrap()
        );
        assert!(!known.register_dead_after(MirReg::Y, op_site(0, 0)).unwrap());
    }

    fn branch(test: MirFlagTest, then_block: u32, else_block: u32) -> MirTerminator {
        MirTerminator::Branch {
            cond: MirCond::FlagTest(test),
            then_edge: MirEdge::plain(MirBlockId(then_block)),
            else_edge: MirEdge::plain(MirBlockId(else_block)),
        }
    }

    #[test]
    fn flag_tests_keep_only_their_individual_condition_code_live() {
        let routine = routine(vec![
            block(
                0,
                vec![load_imm(MirReg::A, 1)],
                branch(MirFlagTest::ZSet, 1, 2),
            ),
            block(1, Vec::new(), MirTerminator::Return),
            block(2, Vec::new(), MirTerminator::Return),
        ]);
        let liveness = analyze(&routine);
        let live = liveness.live_after(op_site(0, 0)).unwrap();
        assert!(live.flag_live(MirFlag::Z));
        assert!(!live.flag_live(MirFlag::N));
        assert!(!live.flag_live(MirFlag::C));
        assert!(!live.flag_live(MirFlag::V));
    }

    #[test]
    fn carry_overflow_and_negative_tests_do_not_collapse_together() {
        for (test, expected) in [
            (MirFlagTest::CSet, MirFlag::C),
            (MirFlagTest::VSet, MirFlag::V),
            (MirFlagTest::NSet, MirFlag::N),
        ] {
            let routine = routine(vec![
                block(0, Vec::new(), branch(test, 1, 2)),
                block(1, Vec::new(), MirTerminator::Return),
                block(2, Vec::new(), MirTerminator::Return),
            ]);
            let liveness = analyze(&routine);
            let live = liveness.live_in(MirBlockId(0)).unwrap();
            assert!(live.flag_live(expected));
            for other in [MirFlag::C, MirFlag::Z, MirFlag::N, MirFlag::V] {
                assert_eq!(live.flag_live(other), other == expected);
            }
        }
    }

    #[test]
    fn successor_read_keeps_register_live_and_definite_overwrite_kills_it() {
        let read = routine(vec![
            block(
                0,
                vec![load_imm(MirReg::A, 1)],
                MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
            ),
            block(
                1,
                vec![MirOp::Move {
                    dst: MirDef::Reg(MirReg::X),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    width: MirWidth::Byte,
                }],
                MirTerminator::Return,
            ),
        ]);
        let liveness = analyze(&read);
        assert_eq!(
            liveness.register_dead_after(MirReg::A, op_site(0, 0)),
            Ok(false)
        );

        let overwritten = routine(vec![
            block(
                0,
                vec![load_imm(MirReg::A, 1)],
                MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
            ),
            block(
                1,
                vec![
                    load_imm(MirReg::A, 2),
                    MirOp::Move {
                        dst: MirDef::Reg(MirReg::X),
                        src: MirValue::Def(MirDef::Reg(MirReg::A)),
                        width: MirWidth::Byte,
                    },
                ],
                MirTerminator::Return,
            ),
        ]);
        let liveness = analyze(&overwritten);
        assert_eq!(
            liveness.register_dead_after(MirReg::A, op_site(0, 0)),
            Ok(true)
        );
    }

    #[test]
    fn incomplete_call_clobbers_are_may_defs_not_unconditional_uses() {
        let call = || MirOp::Call {
            additional_results: Vec::new(),
            target: MirCallTarget::Routine(RoutineId(1)),
            abi: MirCallAbi {
                library: None,
                additional_results: Vec::new(),
                params: Vec::new(),
                result: None,
                clobbers: MirRegisterSet::default(),
                preserves: MirRegisterSet::default(),
            },
            args: Vec::new(),
            result: None,
            effects: MirEffects::default(),
        };
        let dead_after_call = routine(vec![block(
            0,
            vec![load_imm(MirReg::A, 1), call()],
            MirTerminator::Return,
        )]);
        assert_eq!(
            analyze(&dead_after_call).register_dead_after(MirReg::A, op_site(0, 0)),
            Ok(true)
        );

        let live_through_call = routine(vec![block(
            0,
            vec![
                load_imm(MirReg::A, 1),
                call(),
                MirOp::Move {
                    dst: MirDef::Reg(MirReg::X),
                    src: MirValue::Def(MirDef::Reg(MirReg::A)),
                    width: MirWidth::Byte,
                },
            ],
            MirTerminator::Return,
        )]);
        assert_eq!(
            analyze(&live_through_call).register_dead_after(MirReg::A, op_site(0, 0)),
            Ok(false)
        );
    }

    #[test]
    fn opaque_machine_blocks_observe_all_incoming_machine_state() {
        let routine = routine(vec![block(
            0,
            vec![
                load_imm(MirReg::A, 1),
                MirOp::MachineBlock {
                    id: MirMachineBlockId(0),
                    effects: MirEffects {
                        opaque: true,
                        ..MirEffects::default()
                    },
                },
            ],
            MirTerminator::Return,
        )]);
        let liveness = analyze(&routine);
        let live = liveness.live_after(op_site(0, 0)).unwrap();
        assert!(live.register_live(MirReg::A));
        assert!(live.register_live(MirReg::X));
        assert!(live.register_live(MirReg::Y));
        assert!(live.stack_pointer_live());
        assert!(live.flags_live(MirFlagSet::all()));
    }

    #[test]
    fn structured_machine_blocks_do_not_observe_unlisted_machine_state() {
        let routine = routine(vec![block(
            0,
            vec![
                load_imm(MirReg::A, 1),
                MirOp::MachineBlock {
                    id: MirMachineBlockId(0),
                    effects: MirEffects {
                        clobbers: MirRegisterSet {
                            a: true,
                            x: true,
                            y: true,
                            flags: true,
                            sp: false,
                        },
                        opaque: false,
                        ..MirEffects::default()
                    },
                },
            ],
            MirTerminator::Unreachable,
        )]);
        let liveness = analyze(&routine);
        let live = liveness.live_after(op_site(0, 0)).unwrap();
        assert!(!live.register_live(MirReg::A));
        assert!(!live.register_live(MirReg::X));
        assert!(!live.register_live(MirReg::Y));
        assert!(!live.stack_pointer_live());
        assert!(!live.flags_live(MirFlagSet::all()));
    }

    #[test]
    fn structured_machine_block_reads_keep_only_listed_incoming_registers_live() {
        let routine = routine(vec![block(
            0,
            vec![
                load_imm(MirReg::A, 1),
                MirOp::MachineBlock {
                    id: MirMachineBlockId(0),
                    effects: MirEffects {
                        reads: MirRegisterSet {
                            a: true,
                            ..MirRegisterSet::default()
                        },
                        opaque: false,
                        ..MirEffects::default()
                    },
                },
            ],
            MirTerminator::Return,
        )]);
        let live = analyze(&routine).live_after(op_site(0, 0)).unwrap();
        assert!(live.register_live(MirReg::A));
        assert!(!live.register_live(MirReg::X));
        assert!(!live.register_live(MirReg::Y));
    }

    #[test]
    fn return_boundary_keeps_stack_pointer_but_not_volatile_registers_live() {
        let routine = routine(vec![block(0, Vec::new(), MirTerminator::Return)]);
        let liveness = analyze(&routine);
        let live_out = liveness.live_out(MirBlockId(0)).unwrap();
        assert!(live_out.stack_pointer_live());
        assert!(!live_out.register_live(MirReg::A));
        assert!(!live_out.register_live(MirReg::X));
        assert!(!live_out.register_live(MirReg::Y));
        assert!(!live_out.flags_live(MirFlagSet::all()));
    }
}
