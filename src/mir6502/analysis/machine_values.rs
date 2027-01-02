use std::collections::BTreeMap;

use crate::analysis::dataflow::{DataflowDirection, DataflowProblem, solve_dataflow};
use crate::mir6502::analysis::cfg::MirCfg;
use crate::mir6502::analysis::effects::{MirFlagSet, classify_op};
use crate::mir6502::analysis::known_callees::MirKnownCalleeSummaries;
use crate::mir6502::analysis::sites::MirSite;
use crate::mir6502::ir::{
    MirAddr, MirBlock, MirBlockId, MirCond, MirDef, MirFixedZpSlot, MirMem, MirMemoryEffect, MirOp,
    MirReg, MirRoutine, MirTerminator, MirValue, MirWidth,
};

/// A value known to occupy a physical 6502 register.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::mir6502) enum MirMachineValue {
    ConstU8(u8),
    DirectMem(MirMem),
    /// A byte read from `base[index]` while the index had an exact value.
    ///
    /// The index value, rather than only the physical register, makes this a
    /// stable value identity across CFG edges and harmless register reloads.
    IndexedMem {
        base: MirMem,
        index: Box<MirMachineValue>,
    },
}

/// Result in A and provenance of N/Z at the end of paged setup. Both come
/// from the final LDA #0, followed only by STA pair.low. Keep this local
/// to the consumer proof so generic propagation retains its old boundary.
pub(in crate::mir6502) fn paged_y_result(
    op: &MirOp,
) -> Option<(crate::mir6502::ir::MirAddressConsumer, MirMachineValue)> {
    let MirOp::MaterializeIndexedAddress { consumer, scale: 1, .. } = op else {
        return None;
    };
    consumer.uses_paged_y().then_some((*consumer, MirMachineValue::ConstU8(0)))
}

/// Structural Y provenance for the first consumer after a paged store.
/// Whether the store aliases the word is a separate physical obligation.
pub(in crate::mir6502) struct PagedIndex<'a> {
    pub base: u16,
    pub pair: u8,
    pub lo: &'a MirMem,
    pub hi: &'a MirMem,
    pub next: usize,
}

pub(in crate::mir6502) fn paged_index(ops: &[MirOp]) -> Option<PagedIndex<'_>> {
    use crate::mir6502::ir::{MirAddressConsumer, MirPointerPair};
    let MirOp::MaterializeIndexedAddress {
        consumer:
            prepared @ MirAddressConsumer::PagedIndirectIndexedY(MirPointerPair::Fixed { lo: pair }),
        base: MirValue::ConstU16(base),
        index: MirValue::Word { lo, hi },
        scale: 1,
    } = ops.first()?
    else {
        return None;
    };
    if base & 255 != 0 || pair.0 == 255 {
        return None;
    }
    let (MirValue::PointerCell(lo), MirValue::PointerCell(hi)) = (&**lo, &**hi) else {
        return None;
    };
    let (MirMem::Global { id: a, offset: x }, MirMem::Global { id: b, offset: y }) = (lo, hi)
    else {
        return None;
    };
    if a != b || x.checked_add(1) != Some(*y) {
        return None;
    }
    let store = if matches!(
        ops.get(1),
        Some(MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            width: MirWidth::Byte,
            value: 0
        })
    ) {
        2
    } else {
        1
    };
    let MirOp::StoreIndirect {
        consumer,
        offset: 0,
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
    } = ops.get(store)?
    else {
        return None;
    };
    (consumer == prepared).then_some(PagedIndex {
        base: *base,
        pair: pair.0,
        lo,
        hi,
        next: store + 1,
    })
}

/// Optional final-layout addresses used to disambiguate memory writes.
///
/// The generic analysis remains conservative when this map is empty or an
/// identity cannot be resolved. Post-home clients may supply final physical
/// addresses once storage and zero-page allocation are fixed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct MirMachineMemoryMap {
    addresses: Vec<(MirMem, u16)>,
    // Fixed array addresses certify disjointness from a placed zero-page
    // cell only. Never use them to speculate about movable inline storage.
    fixed_arrays: Vec<(MirMem, u16)>,
}

impl MirMachineMemoryMap {
    pub(in crate::mir6502) fn from_routine(
        routine: &MirRoutine,
        mut resolve: impl FnMut(&MirMem) -> Option<u16>,
    ) -> Self {
        let mut addresses = Vec::new();
        for block in &routine.blocks {
            for op in &block.ops {
                let effects = classify_op(op);
                for mem in effects.memory.direct_references.into_iter().chain(
                    effects
                        .memory
                        .direct_writes
                        .into_iter()
                        .map(|range| range.base),
                ) {
                    if addresses
                        .iter()
                        .any(|(existing, _): &(MirMem, u16)| existing == &mem)
                    {
                        continue;
                    }
                    if let Some(address) = resolve(&mem) {
                        addresses.push((mem, address));
                    }
                }
            }
        }
        Self { addresses, fixed_arrays: Vec::new() }
    }

    pub(in crate::mir6502) fn record_fixed_array(&mut self, mem: &MirMem, address: u16) {
        if !self.fixed_arrays.iter().any(|(base, _)| base == mem) {
            self.fixed_arrays.push((mem.clone(), address));
        }
    }

    fn address(&self, mem: &MirMem) -> Option<u16> {
        self.addresses
            .iter()
            .find_map(|(candidate, address)| (candidate == mem).then_some(*address))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct MirMachineValueState {
    reachable: bool,
    a: Option<MirMachineValue>,
    x: Option<MirMachineValue>,
    y: Option<MirMachineValue>,
    /// Must-equality independent of the byte's identity. In particular an
    /// incoming parameter in X or Y need not have an allocated memory home.
    a_equals_index: Option<MirReg>,
    /// The byte value whose most recent load/result established both Z and N.
    ///
    /// This is deliberately an exact provenance fact, not a general model of
    /// flag values.  Any operation that writes or clobbers either flag without
    /// a known byte result drops the fact.
    zn: Option<MirMachineValue>,
    /// Register whose current byte established Z/N, even when the byte itself
    /// has no stable memory or constant identity yet.
    zn_register: Option<MirReg>,
    fixed_zero_page: BTreeMap<MirFixedZpSlot, MirMachineValue>,
}

impl MirMachineValueState {
    fn reachable_unknown() -> Self {
        Self {
            reachable: true,
            a: None,
            x: None,
            y: None,
            zn: None,
            zn_register: None,
            a_equals_index: None,
            fixed_zero_page: BTreeMap::new(),
        }
    }

    fn meet_with(&mut self, other: &Self) {
        if !other.reachable {
            return;
        }
        if !self.reachable {
            *self = other.clone();
            return;
        }
        if self.a != other.a {
            self.a = None;
        }
        if self.x != other.x {
            self.x = None;
        }
        if self.y != other.y {
            self.y = None;
        }
        if self.a_equals_index != other.a_equals_index {
            self.a_equals_index = None;
        }
        if self.zn != other.zn {
            self.zn = None;
        }
        if self.zn_register != other.zn_register {
            self.zn_register = None;
        }
        self.fixed_zero_page
            .retain(|slot, value| other.fixed_zero_page.get(slot) == Some(value));
    }

    fn register(&self, reg: MirReg) -> Option<&MirMachineValue> {
        match reg {
            MirReg::A => self.a.as_ref(),
            MirReg::X => self.x.as_ref(),
            MirReg::Y => self.y.as_ref(),
        }
    }

    fn set_register(&mut self, reg: MirReg, value: Option<MirMachineValue>) {
        match reg {
            MirReg::A => self.a = value,
            MirReg::X => self.x = value,
            MirReg::Y => self.y = value,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct MirMachineValueBlock {
    pub accumulator_in: Option<MirMachineValue>,
    pub accumulator_out: Option<MirMachineValue>,
    pub x_in: Option<MirMachineValue>,
    pub x_out: Option<MirMachineValue>,
    pub y_in: Option<MirMachineValue>,
    pub y_out: Option<MirMachineValue>,
    zn_in: Option<MirMachineValue>,
    zn_out: Option<MirMachineValue>,
    zn_register_in: Option<MirReg>,
    a_equals_index_in: Option<MirReg>,
    zn_register_out: Option<MirReg>,
    pub reachable: bool,
    fixed_zero_page_in: BTreeMap<MirFixedZpSlot, MirMachineValue>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::mir6502) enum MirMachineValueError {
    UnknownBlock(MirBlockId),
    OpOutOfBounds {
        block: MirBlockId,
        op_index: usize,
        op_count: usize,
    },
}

/// Forward, must-agree value facts for physical machine registers.
///
/// A block-entry fact exists only when every reachable predecessor supplies
/// the same value. Transfer is conservative around calls, opaque operations,
/// memory writes, edge arguments, and terminators that may require late
/// accumulator materialization.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct MirMachineValueAvailability {
    blocks: Vec<MirMachineValueBlock>,
    block_indices: BTreeMap<MirBlockId, usize>,
    ops: BTreeMap<MirBlockId, Vec<MirOp>>,
    known_callees: MirKnownCalleeSummaries,
    memory_map: MirMachineMemoryMap,
    evaluations: usize,
}

impl MirMachineValueAvailability {
    #[allow(dead_code)] // Default-summary analysis remains useful to focused tests and callers.
    pub(in crate::mir6502) fn analyze(routine: &MirRoutine, cfg: &MirCfg) -> Self {
        Self::analyze_with_known_callees(routine, cfg, &MirKnownCalleeSummaries::default())
    }

    pub(in crate::mir6502) fn analyze_with_known_callees(
        routine: &MirRoutine,
        cfg: &MirCfg,
        known_callees: &MirKnownCalleeSummaries,
    ) -> Self {
        Self::analyze_with_known_callees_and_memory_map(
            routine,
            cfg,
            known_callees,
            &MirMachineMemoryMap::default(),
        )
    }

    pub(in crate::mir6502) fn analyze_with_known_callees_and_memory_map(
        routine: &MirRoutine,
        cfg: &MirCfg,
        known_callees: &MirKnownCalleeSummaries,
        memory_map: &MirMachineMemoryMap,
    ) -> Self {
        let entry = cfg.entry();
        let result = solve_dataflow(
            cfg,
            &MachineValueProblem {
                routine,
                entry,
                known_callees,
                memory_map,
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
                let input = result.in_state(block.id).cloned().unwrap_or_default();
                let output = result.out_state(block.id).cloned().unwrap_or_default();
                MirMachineValueBlock {
                    accumulator_in: input.a,
                    accumulator_out: output.a,
                    x_in: input.x,
                    x_out: output.x,
                    y_in: input.y,
                    y_out: output.y,
                    zn_in: input.zn,
                    zn_out: output.zn,
                    zn_register_in: input.zn_register,
                    a_equals_index_in: input.a_equals_index,
                    zn_register_out: output.zn_register,
                    reachable: input.reachable,
                    fixed_zero_page_in: input.fixed_zero_page,
                }
            })
            .collect();
        let ops = routine
            .blocks
            .iter()
            .map(|block| (block.id, block.ops.clone()))
            .collect();
        Self {
            blocks,
            block_indices,
            ops,
            known_callees: known_callees.clone(),
            memory_map: memory_map.clone(),
            evaluations: result.evaluations(),
        }
    }

    pub(in crate::mir6502) fn block_by_id(
        &self,
        block: MirBlockId,
    ) -> Option<&MirMachineValueBlock> {
        self.block_indices
            .get(&block)
            .and_then(|index| self.blocks.get(*index))
    }

    /// Return preserves A and N/Z. Its solved outputs are exactly the values
    /// immediately before the terminator, even when either value is unknown.
    pub(super) fn reachable_return_values(
        &self,
        block: &MirBlock,
    ) -> Option<(Option<MirMachineValue>, Option<MirMachineValue>)> {
        if !matches!(block.terminator, MirTerminator::Return) {
            return None;
        }
        let facts = self.block_by_id(block.id).filter(|facts| facts.reachable)?;
        debug_assert!(terminator_preserves_accumulator(&block.terminator));
        debug_assert!(terminator_preserves_flags(&block.terminator));
        #[cfg(test)]
        {
            let site = MirSite::Terminator { block: block.id };
            assert_eq!(facts.accumulator_out, self.accumulator_at(site).unwrap());
            assert_eq!(facts.zn_out, self.zn_value_at(site).unwrap());
        }
        Some((facts.accumulator_out.clone(), facts.zn_out.clone()))
    }

    pub(in crate::mir6502) fn accumulator_equals_index_at(&self, site: MirSite, index: MirReg) -> bool {
        self.state_at(site).is_ok_and(|s| s.reachable && s.a_equals_index == Some(index))
    }

    pub(in crate::mir6502) fn accumulator_at(
        &self,
        site: MirSite,
    ) -> Result<Option<MirMachineValue>, MirMachineValueError> {
        self.register_at(site, MirReg::A)
    }

    pub(in crate::mir6502) fn register_at(
        &self,
        site: MirSite,
        reg: MirReg,
    ) -> Result<Option<MirMachineValue>, MirMachineValueError> {
        Ok(self.state_at(site)?.register(reg).cloned())
    }

    pub(in crate::mir6502) fn zn_value_at(
        &self,
        site: MirSite,
    ) -> Result<Option<MirMachineValue>, MirMachineValueError> {
        Ok(self.state_at(site)?.zn)
    }

    pub(in crate::mir6502) fn fixed_zero_page_value_at(
        &self,
        site: MirSite,
        slot: MirFixedZpSlot,
    ) -> Result<Option<MirMachineValue>, MirMachineValueError> {
        Ok(self.state_at(site)?.fixed_zero_page.get(&slot).cloned())
    }

    fn state_at(&self, site: MirSite) -> Result<MirMachineValueState, MirMachineValueError> {
        let block = site.block();
        let facts = self
            .block_by_id(block)
            .ok_or(MirMachineValueError::UnknownBlock(block))?;
        let ops = self
            .ops
            .get(&block)
            .ok_or(MirMachineValueError::UnknownBlock(block))?;
        let limit = match site {
            MirSite::BlockEntry { .. } => 0,
            MirSite::Op { op_index, .. } => {
                if op_index >= ops.len() {
                    return Err(MirMachineValueError::OpOutOfBounds {
                        block,
                        op_index,
                        op_count: ops.len(),
                    });
                }
                op_index
            }
            MirSite::Terminator { .. } => ops.len(),
        };
        let mut state = MirMachineValueState {
            reachable: facts.reachable,
            a: facts.accumulator_in.clone(),
            x: facts.x_in.clone(),
            y: facts.y_in.clone(),
            zn: facts.zn_in.clone(),
            zn_register: facts.zn_register_in,
            a_equals_index: facts.a_equals_index_in,
            fixed_zero_page: facts.fixed_zero_page_in.clone(),
        };
        for op in &ops[..limit] {
            apply_op(&mut state, op, &self.known_callees, &self.memory_map);
        }
        Ok(state)
    }

    #[cfg(test)]
    pub(in crate::mir6502) fn evaluations(&self) -> usize {
        self.evaluations
    }
}

struct MachineValueProblem<'a> {
    routine: &'a MirRoutine,
    entry: Option<MirBlockId>,
    known_callees: &'a MirKnownCalleeSummaries,
    memory_map: &'a MirMachineMemoryMap,
}

impl DataflowProblem<MirCfg> for MachineValueProblem<'_> {
    type State = MirMachineValueState;

    fn direction(&self) -> DataflowDirection {
        DataflowDirection::Forward
    }

    fn bottom(&self) -> Self::State {
        Self::State::default()
    }

    fn boundary(&self, node: MirBlockId) -> Option<Self::State> {
        (Some(node) == self.entry).then(MirMachineValueState::reachable_unknown)
    }

    fn join(&self, into: &mut Self::State, other: &Self::State) {
        into.meet_with(other);
    }

    fn transfer(&self, node: MirBlockId, input: &Self::State) -> Self::State {
        if !input.reachable {
            return input.clone();
        }
        let Some(block) = self.routine.blocks.iter().find(|block| block.id == node) else {
            return input.clone();
        };
        let mut output = input.clone();
        for op in &block.ops {
            apply_op(&mut output, op, self.known_callees, self.memory_map);
        }
        if !terminator_preserves_accumulator(&block.terminator) {
            output.a = None;
            output.a_equals_index = None;
        }
        if !terminator_preserves_flags(&block.terminator) {
            output.zn = None;
            output.zn_register = None;
        }
        output
    }
}

fn apply_op(
    state: &mut MirMachineValueState,
    op: &MirOp,
    known_callees: &MirKnownCalleeSummaries,
    memory_map: &MirMachineMemoryMap,
) {
    if !state.reachable {
        return;
    }

    let before = state.clone();
    // Only the native register transfer establishes this relation. A byte
    // CMP immediate can change N/Z/C but leaves both bytes intact. Even a
    // call with a known memory summary must prove the relation afresh.
    state.a_equals_index = match op {
        MirOp::Move {
            dst: MirDef::Reg(MirReg::A),
            src: MirValue::Def(MirDef::Reg(reg @ (MirReg::X | MirReg::Y))),
            width: MirWidth::Byte,
        } => Some(*reg),
        MirOp::Compare {
            dst: crate::mir6502::ir::MirCondDest::Flags,
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            right: MirValue::ConstU8(_),
            width: MirWidth::Byte,
            signed: false,
            ..
        } => before.a_equals_index,
        _ => None,
    };
    update_fixed_zero_page_values(state, op, &before, known_callees, memory_map);

    let effects = classify_op(op);
    for reg in [MirReg::A, MirReg::X, MirReg::Y] {
        let Some(value) = state.register(reg) else {
            continue;
        };
        if operation_may_invalidate_value(op, value, &effects, memory_map) {
            state.set_register(reg, None);
        }
    }
    if let Some(value) = &state.zn
        && operation_may_invalidate_value(op, value, &effects, memory_map)
    {
        state.zn = None;
    }

    if let MirOp::Call { target, .. } = op {
        for reg in [MirReg::X, MirReg::Y] {
            let Some(value) = state.register(reg) else {
                continue;
            };
            let invalidated = known_callees.for_target(target).map_or_else(
                || !matches!(value, MirMachineValue::ConstU8(_)),
                |summary| known_call_may_invalidate_value(summary, value, known_callees.fixed_storage(), memory_map),
            );
            if invalidated {
                state.set_register(reg, None);
            }
        }
        if let Some(value) = &state.zn
            && known_callees
                .for_target(target)
                .is_none_or(|summary| known_call_may_invalidate_value(summary, value, known_callees.fixed_storage(), memory_map))
        {
            state.zn = None;
        }
    }

    if let Some(value) = explicit_accumulator_result(op, &before, known_callees) {
        state.a = Some(value);
    } else if !operation_preserves_accumulator(op) {
        state.a = None;
    }

    for reg in [MirReg::X, MirReg::Y] {
        if let Some(value) = explicit_index_register_result(op, reg, &before) {
            state.set_register(reg, Some(value));
        } else if effects.may_clobber_reg_compat(reg)
            && !known_call_preserves_register(op, reg, known_callees)
        {
            state.set_register(reg, None);
        }
    }

    if state
        .zn_register
        .is_some_and(|reg| effects.may_clobber_reg_compat(reg))
    {
        state.zn_register = None;
    }
    let flag_writes = effects.machine.flag_writes;
    let zn_register = explicit_zn_register_result(op, flag_writes, known_callees);
    if let Some(value) = explicit_zn_result(op, flag_writes, &before, known_callees) {
        state.zn = Some(value);
        state.zn_register = zn_register;
    } else if effects.machine.possible_flag_writes().z
        || effects.machine.possible_flag_writes().n
    {
        state.zn = None;
        state.zn_register = zn_register;
    }

    if let MirOp::Store {
        dst: MirAddr::Direct(mem),
        src: MirValue::Def(MirDef::Reg(reg)),
        width: MirWidth::Byte,
    } = op
    {
        state.set_register(*reg, Some(MirMachineValue::DirectMem(mem.clone())));
        // STA/STX/STY preserve flags. Two unknown values at entry
        // cannot establish that the flags describe this register.
        if before.zn_register == Some(*reg)
            || before.zn.as_ref().is_some_and(|zn| before.register(*reg) == Some(zn))
        {
            state.zn = Some(MirMachineValue::DirectMem(mem.clone()));
            state.zn_register = Some(*reg);
        }
    }
}

fn operation_may_invalidate_value(
    op: &MirOp,
    value: &MirMachineValue,
    effects: &crate::mir6502::analysis::effects::MirOpEffectSummary,
    memory_map: &MirMachineMemoryMap,
) -> bool {
    match value {
        MirMachineValue::ConstU8(_) => false,
        MirMachineValue::DirectMem(mem) => operation_may_write_mem(op, mem, effects, memory_map),
        MirMachineValue::IndexedMem { base, index } => {
            operation_may_write_indexed_mem(base, index, effects, memory_map)
                || operation_may_invalidate_value(op, index, effects, memory_map)
        }
    }
}

fn operation_may_write_indexed_mem(
    base: &MirMem,
    index: &MirMachineValue,
    effects: &crate::mir6502::analysis::effects::MirOpEffectSummary,
    memory_map: &MirMachineMemoryMap,
) -> bool {
    let writes_memory = !effects.memory.direct_writes.is_empty()
        || effects.memory.indirect_writes
        || effects.memory.opaque
        || effects.memory.may_write_any
        || effects.memory.blocks_motion()
        || !matches!(&effects.memory.structured_writes, MirMemoryEffect::None);
    if !writes_memory {
        return false;
    }
    if effects.memory.indirect_writes
        || effects.memory.opaque
        || effects.memory.may_write_any
        || effects.memory.blocks_motion()
        || !matches!(&effects.memory.structured_writes, MirMemoryEffect::None)
    {
        return true;
    }

    let (indexed_offset, indexed_bytes) = match index {
        MirMachineValue::ConstU8(value) => (u16::from(*value), 1),
        MirMachineValue::DirectMem(_) | MirMachineValue::IndexedMem { .. } => (0, 256),
    };
    effects.memory.direct_writes.iter().any(|write| {
        memory_ranges_may_overlap(
            base,
            indexed_offset,
            indexed_bytes,
            &write.base,
            0,
            write.bytes,
            memory_map,
        )
    })
}

fn memory_ranges_may_overlap(
    left: &MirMem,
    left_offset: u16,
    left_bytes: u16,
    right: &MirMem,
    right_offset: u16,
    right_bytes: u16,
    memory_map: &MirMachineMemoryMap,
) -> bool {
    let Some(left_address) = memory_map
        .address(left)
        .and_then(|address| address.checked_add(left_offset))
    else {
        return true;
    };
    let Some(right_address) = memory_map
        .address(right)
        .and_then(|address| address.checked_add(right_offset))
    else {
        return true;
    };
    let Some(left_end) = left_address.checked_add(left_bytes.saturating_sub(1)) else {
        return true;
    };
    let Some(right_end) = right_address.checked_add(right_bytes.saturating_sub(1)) else {
        return true;
    };
    left_address <= right_end && right_address <= left_end
}

fn known_call_may_invalidate_value(
    summary: &crate::mir6502::analysis::known_callees::MirKnownCalleeExitSummary,
    value: &MirMachineValue,
    fixed: &crate::mir6502::analysis::known_callees::MirFixedStorage,
    memory_map: &MirMachineMemoryMap,
) -> bool {
    match value {
        MirMachineValue::ConstU8(_) => false,
        MirMachineValue::DirectMem(mem) => {
            let address = fixed.address(mem).or_else(|| memory_map.address(mem));
            let query = address.map(MirMem::Absolute).unwrap_or_else(|| mem.clone());
            summary.writes().may_write_mem(&query, fixed)
        },
        // Callee summaries currently describe named bytes, not indexed
        // regions. Preserve correctness until their write ranges are exposed.
        MirMachineValue::IndexedMem { .. } => true,
    }
}

fn operation_may_write_mem(
    op: &MirOp,
    mem: &MirMem,
    effects: &crate::mir6502::analysis::effects::MirOpEffectSummary,
    memory_map: &MirMachineMemoryMap,
) -> bool {
    let writes_memory = !effects.memory.direct_writes.is_empty()
        || effects.memory.indirect_writes
        || effects.memory.opaque
        || effects.memory.may_write_any
        || effects.memory.blocks_motion()
        || !matches!(&effects.memory.structured_writes, MirMemoryEffect::None);
    if !writes_memory {
        return false;
    }

    match op {
        MirOp::Store {
            dst: MirAddr::AbsoluteIndexedX { base } | MirAddr::AbsoluteIndexedY { base },
            width,
            ..
        } => indexed_write_may_reach_mem(base, *width, mem, memory_map),
        MirOp::UpdateIndexedMem { base, .. } => {
            indexed_write_may_reach_mem(base, MirWidth::Byte, mem, memory_map)
        }
        _ if !effects.memory.indirect_writes
            && !effects.memory.opaque
            && !effects.memory.may_write_any
            && !effects.memory.blocks_motion()
            && matches!(&effects.memory.structured_writes, MirMemoryEffect::None) =>
        {
            effects
                .memory
                .direct_writes
                .iter()
                .any(|range| write_range_may_reach_mem(&range.base, range.bytes, mem, memory_map))
        }
        _ => true,
    }
}

fn indexed_write_may_reach_mem(
    base: &MirMem,
    width: MirWidth,
    mem: &MirMem,
    memory_map: &MirMachineMemoryMap,
) -> bool {
    let bytes = match width {
        MirWidth::Byte => 256,
        MirWidth::Word => 257,
    };
    if let Some(cell) = memory_map.address(mem).filter(|a| *a < 0x100)
        && let Some((_, start)) = memory_map.fixed_arrays.iter().find(|(m, _)| m == base)
    {
        return cell.wrapping_sub(*start) < bytes;
    }
    write_range_may_reach_mem(base, bytes, mem, memory_map)
}

fn write_range_may_reach_mem(
    base: &MirMem,
    bytes: u16,
    mem: &MirMem,
    memory_map: &MirMachineMemoryMap,
) -> bool {
    let Some(base_address) = memory_map.address(base) else {
        return true;
    };
    let Some(mem_address) = memory_map.address(mem) else {
        return true;
    };
    mem_address.wrapping_sub(base_address) < bytes
}

fn known_call_preserves_register(
    op: &MirOp,
    register: MirReg,
    known_callees: &MirKnownCalleeSummaries,
) -> bool {
    let MirOp::Call { target, .. } = op else {
        return false;
    };
    known_callees
        .for_target(target)
        .is_some_and(|summary| summary.preserves_register(register))
}

fn update_fixed_zero_page_values(
    state: &mut MirMachineValueState,
    op: &MirOp,
    before: &MirMachineValueState,
    known_callees: &MirKnownCalleeSummaries,
    memory_map: &MirMachineMemoryMap,
) {
    if matches!(op, MirOp::MaterializeIndexedAddress { scale: 3, .. }) {
        let scratch = MirMem::FixedZeroPage(MirFixedZpSlot(0xAE));
        invalidate_fixed_zero_page_value_dependencies(state, &scratch);
        remove_fixed_zero_page_slot(state, &scratch);
    }
    match op {
        MirOp::ComputeAddress { .. } => {},

        MirOp::Store {
            dst: MirAddr::Direct(mem),
            src,
            width: MirWidth::Byte,
        } => {
            invalidate_fixed_zero_page_value_dependencies(state, mem);
            let Some(slot) = fixed_zero_page_slot(mem) else {
                return;
            };
            state.fixed_zero_page.remove(&slot);
            if let Some(value) = stored_machine_value(src, before) {
                state.fixed_zero_page.insert(slot, value);
            }
        }
        MirOp::Store {
            dst: MirAddr::Direct(mem),
            width: MirWidth::Word,
            ..
        }
        | MirOp::UpdateMem {
            mem,
            width: MirWidth::Word,
            ..
        }
        | MirOp::AddByteToWordMem { mem, .. }
        | MirOp::SubByteFromWordMem { mem, .. }
        | MirOp::OffsetPointerByIndirectByte { dst: mem, .. }
        | MirOp::OffsetPointerByIndirectBytePlusOne { dst: mem, .. } => {
            invalidate_fixed_zero_page_value_dependencies(state, mem);
            invalidate_fixed_zero_page_value_dependencies(state, &offset_mem(mem, 1));
            remove_fixed_zero_page_slot(state, mem);
            remove_fixed_zero_page_slot(state, &offset_mem(mem, 1));
        }
        MirOp::UpdateMem { mem, .. } => {
            invalidate_fixed_zero_page_value_dependencies(state, mem);
            remove_fixed_zero_page_slot(state, mem);
        }
        MirOp::Store { .. }
        | MirOp::CopyBytes { .. }
        | MirOp::UpdateIndexedMem { .. }
        | MirOp::StoreIndirect { .. }
        | MirOp::CopyIndirectWord { .. }
        | MirOp::CopyDirectWordToIndirect { .. }
        | MirOp::CopyIndirectBytesToFixedZp { .. }
        | MirOp::AbsoluteWordSubToIndirect { .. }
        | MirOp::IndirectByteCompound { .. }
        | MirOp::IndirectWordCompound { .. }
        | MirOp::RuntimeHelper { .. }
        | MirOp::SArgsCapture { .. }
        | MirOp::ReadVolatileByte { .. }
        | MirOp::WriteVolatileByte { .. }
        | MirOp::Barrier { .. }
        | MirOp::MachineBlock { .. } => state.fixed_zero_page.clear(),
        MirOp::Call { target, .. } => {
            let Some(summary) = known_callees.for_target(target) else {
                state.fixed_zero_page.clear();
                return;
            };
            state.fixed_zero_page.retain(|slot, value| {
                let destination = MirMem::FixedZeroPage(*slot);
                !summary.writes().may_write_mem(&destination, known_callees.fixed_storage())
                    && match value {
                        MirMachineValue::ConstU8(_) => true,
                        MirMachineValue::DirectMem(source) => {
                            !known_call_may_invalidate_value(summary, &MirMachineValue::DirectMem(source.clone()), known_callees.fixed_storage(), memory_map)
                        }
                        MirMachineValue::IndexedMem { .. } => false,
                    }
            });
        }
        MirOp::MaterializeAddress { consumer, .. }
        | MirOp::MaterializeIndexedAddress { consumer, .. }
        | MirOp::AdvanceAddress { consumer, .. } => {
            let crate::mir6502::ir::MirPointerPair::Fixed { lo } = consumer.pointer_pair() else {
                return;
            };
            state.fixed_zero_page.remove(&lo);
            state
                .fixed_zero_page
                .remove(&MirFixedZpSlot(lo.0.saturating_add(1)));
        }
        MirOp::LoadImm { .. }
        | MirOp::Load { .. }
        | MirOp::Move { .. }
        | MirOp::LeaAddr { .. }
        | MirOp::Extend { .. }
        | MirOp::Truncate { .. }
        | MirOp::Unary { .. }
        | MirOp::Binary { .. }
        | MirOp::BinaryDirectIndexedByte { .. }
        | MirOp::UpdateReg { .. }
        | MirOp::Compare { .. }
        | MirOp::CompareDirectIndexedBytes { .. }
        | MirOp::CompareIndirectBytes { .. }
        | MirOp::CompareIndirectWords { .. }
        | MirOp::PackedRealCompare { .. }
        | MirOp::LoadIndirect { .. } => {}
        MirOp::PackedRealCopy { .. } => state.fixed_zero_page.clear(),
    }
}

fn stored_machine_value(
    value: &MirValue,
    before: &MirMachineValueState,
) -> Option<MirMachineValue> {
    match value {
        MirValue::Def(MirDef::Reg(reg)) => before.register(*reg).cloned(),
        MirValue::ConstU8(value) => Some(MirMachineValue::ConstU8(*value)),
        MirValue::ConstU16(value) => u8::try_from(*value).ok().map(MirMachineValue::ConstU8),
        MirValue::PointerCell(mem) => Some(MirMachineValue::DirectMem(mem.clone())),
        _ => None,
    }
}

fn invalidate_fixed_zero_page_value_dependencies(
    state: &mut MirMachineValueState,
    written: &MirMem,
) {
    if !matches!(
        written,
        MirMem::FixedZeroPage(_) | MirMem::Spill { .. } | MirMem::ZeroPage(_)
    ) {
        // Without final layout, distinct named/absolute storage identities can
        // still be aliases. Preserve only facts independent of memory.
        state
            .fixed_zero_page
            .retain(|_, value| matches!(value, MirMachineValue::ConstU8(_)));
        return;
    }
    state.fixed_zero_page.retain(|_, value| {
        !matches!(value, MirMachineValue::DirectMem(source) if mems_may_be_same(source, written))
    });
}

fn remove_fixed_zero_page_slot(state: &mut MirMachineValueState, mem: &MirMem) {
    if let Some(slot) = fixed_zero_page_slot(mem) {
        state.fixed_zero_page.remove(&slot);
    }
}

fn fixed_zero_page_slot(mem: &MirMem) -> Option<MirFixedZpSlot> {
    match mem {
        MirMem::FixedZeroPage(slot) => Some(*slot),
        MirMem::Absolute(address) => u8::try_from(*address).ok().map(MirFixedZpSlot),
        _ => None,
    }
}

fn mems_may_be_same(left: &MirMem, right: &MirMem) -> bool {
    left == right
        || fixed_zero_page_slot(left)
            .zip(fixed_zero_page_slot(right))
            .is_some_and(|(left, right)| left == right)
}

fn offset_mem(mem: &MirMem, offset: u16) -> MirMem {
    match mem {
        MirMem::Absolute(address) => MirMem::Absolute(address.saturating_add(offset)),
        MirMem::Static {
            id,
            offset: current,
        } => MirMem::Static {
            id: *id,
            offset: current.saturating_add(offset),
        },
        MirMem::Global {
            id,
            offset: current,
        } => MirMem::Global {
            id: *id,
            offset: current.saturating_add(offset),
        },
        MirMem::Local {
            id,
            offset: current,
        } => MirMem::Local {
            id: *id,
            offset: current.saturating_add(offset),
        },
        MirMem::Param {
            id,
            offset: current,
        } => MirMem::Param {
            id: *id,
            offset: current.saturating_add(offset),
        },
        MirMem::Spill {
            id,
            offset: current,
        } => MirMem::Spill {
            id: *id,
            offset: current.saturating_add(offset),
        },
        MirMem::ZeroPage(slot) => MirMem::ZeroPage(*slot),
        MirMem::FixedZeroPage(slot) => MirMem::FixedZeroPage(MirFixedZpSlot(
            slot.0
                .saturating_add(u8::try_from(offset).unwrap_or(u8::MAX)),
        )),
    }
}

fn operation_preserves_accumulator(op: &MirOp) -> bool {
    match op {
        MirOp::Load {
            dst: MirDef::Reg(MirReg::X | MirReg::Y),
            width: MirWidth::Byte,
            ..
        }
        | MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::X | MirReg::Y),
            width: MirWidth::Byte,
            ..
        }
        | MirOp::Move {
            dst: MirDef::Reg(MirReg::X | MirReg::Y),
            width: MirWidth::Byte,
            ..
        }
        | MirOp::Store {
            dst: MirAddr::Direct(_),
            src: MirValue::Def(MirDef::Reg(MirReg::A | MirReg::X | MirReg::Y)),
            width: MirWidth::Byte,
        }
        | MirOp::UpdateMem {
            width: MirWidth::Byte,
            ..
        }
        | MirOp::UpdateIndexedMem { .. }
        | MirOp::Compare {
            dst: crate::mir6502::ir::MirCondDest::Flags,
            left: MirValue::Def(MirDef::Reg(MirReg::A)),
            ..
        } => true,
        _ => false,
    }
}

fn explicit_accumulator_result(
    op: &MirOp,
    before: &MirMachineValueState,
    known_callees: &MirKnownCalleeSummaries,
) -> Option<MirMachineValue> {
    match op {
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            value,
            width: MirWidth::Byte,
        } => u8::try_from(*value).ok().map(MirMachineValue::ConstU8),
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src,
            width: MirWidth::Byte,
        } => machine_value_for_load(src, before),
        MirOp::Move {
            dst: MirDef::Reg(MirReg::A),
            src,
            width: MirWidth::Byte,
        } => machine_value_for_value(src, before),
        MirOp::CompareDirectIndexedBytes { left, index, .. } => {
            indexed_machine_value(left, before.register(*index)?.clone())
        }
        MirOp::Call { target, .. } => known_callees
            .for_target(target)
            .and_then(|summary| summary.accumulator().cloned()),
        _ => None,
    }
}

fn explicit_index_register_result(
    op: &MirOp,
    reg: MirReg,
    before: &MirMachineValueState,
) -> Option<MirMachineValue> {
    debug_assert!(matches!(reg, MirReg::X | MirReg::Y));
    match op {
        MirOp::LoadImm {
            dst: MirDef::Reg(dst),
            value,
            width: MirWidth::Byte,
        } if *dst == reg => u8::try_from(*value).ok().map(MirMachineValue::ConstU8),
        MirOp::Load {
            dst: MirDef::Reg(dst),
            src,
            width: MirWidth::Byte,
        } if *dst == reg => machine_value_for_load(src, before),
        MirOp::Move {
            dst: MirDef::Reg(dst),
            src,
            width: MirWidth::Byte,
        } if *dst == reg => machine_value_for_value(src, before),
        _ => None,
    }
}

fn explicit_zn_result(
    op: &MirOp,
    flag_writes: MirFlagSet,
    before: &MirMachineValueState,
    known_callees: &MirKnownCalleeSummaries,
) -> Option<MirMachineValue> {
    if !matches!(op, MirOp::Call { .. }) && !(flag_writes.z && flag_writes.n) {
        return None;
    }
    match op {
        MirOp::LoadImm {
            dst: MirDef::Reg(_),
            value,
            width: MirWidth::Byte,
        } => u8::try_from(*value).ok().map(MirMachineValue::ConstU8),
        MirOp::Load {
            dst: MirDef::Reg(_),
            src,
            width: MirWidth::Byte,
        } => machine_value_for_load(src, before),
        MirOp::Move {
            dst: MirDef::Reg(_),
            src,
            width: MirWidth::Byte,
        } => machine_value_for_value(src, before),
        MirOp::Call { target, .. } => known_callees
            .for_target(target)
            .and_then(|summary| summary.zn().cloned()),
        _ => None,
    }
}

fn machine_value_for_load(
    source: &MirAddr,
    before: &MirMachineValueState,
) -> Option<MirMachineValue> {
    match source {
        MirAddr::Direct(mem) => Some(MirMachineValue::DirectMem(mem.clone())),
        MirAddr::ZeroPageIndexedX { base } => indexed_machine_value(
            &MirMem::ZeroPage(*base),
            before.register(MirReg::X)?.clone(),
        ),
        MirAddr::AbsoluteIndexedX { base } => {
            indexed_machine_value(base, before.register(MirReg::X)?.clone())
        }
        MirAddr::AbsoluteIndexedY { base } => {
            indexed_machine_value(base, before.register(MirReg::Y)?.clone())
        }
        MirAddr::Label(_)
        | MirAddr::IndirectIndexedY { .. }
        | MirAddr::FixedIndirectIndexedY { .. }
        | MirAddr::ComputedIndex { .. }
        | MirAddr::PointerCell { .. }
        | MirAddr::PointerIndex { .. }
        | MirAddr::Deref { .. } => None,
    }
}

fn indexed_machine_value(base: &MirMem, index: MirMachineValue) -> Option<MirMachineValue> {
    Some(MirMachineValue::IndexedMem {
        base: base.clone(),
        index: Box::new(index),
    })
}

fn explicit_zn_register_result(
    op: &MirOp,
    flag_writes: MirFlagSet,
    known_callees: &MirKnownCalleeSummaries,
) -> Option<MirReg> {
    if !matches!(op, MirOp::Call { .. }) && !(flag_writes.z && flag_writes.n) {
        return None;
    }
    match op {
        MirOp::LoadImm {
            dst: MirDef::Reg(reg),
            width: MirWidth::Byte,
            ..
        }
        | MirOp::Load {
            dst: MirDef::Reg(reg),
            width: MirWidth::Byte,
            ..
        }
        | MirOp::Move {
            dst: MirDef::Reg(reg),
            width: MirWidth::Byte,
            ..
        }
        | MirOp::LoadIndirect {
            dst: MirDef::Reg(reg),
            ..
        } => Some(*reg),
        MirOp::Call { target, .. } => known_callees.for_target(target).and_then(|summary| {
            summary
                .zn()
                .filter(|zn| Some(*zn) == summary.accumulator())
                .map(|_| MirReg::A)
        }),
        _ => None,
    }
}

fn machine_value_for_value(
    value: &MirValue,
    before: &MirMachineValueState,
) -> Option<MirMachineValue> {
    match value {
        MirValue::Def(MirDef::Reg(reg)) => before.register(*reg).cloned(),
        MirValue::ConstU8(value) => Some(MirMachineValue::ConstU8(*value)),
        MirValue::ConstU16(value) => u8::try_from(*value).ok().map(MirMachineValue::ConstU8),
        MirValue::PointerCell(mem) => Some(MirMachineValue::DirectMem(mem.clone())),
        _ => None,
    }
}

fn terminator_preserves_accumulator(terminator: &MirTerminator) -> bool {
    match terminator {
        MirTerminator::Jump(edge) => edge.args.is_empty(),
        MirTerminator::Branch {
            cond,
            then_edge,
            else_edge,
        } => {
            then_edge.args.is_empty()
                && else_edge.args.is_empty()
                && matches!(
                    cond,
                    MirCond::FlagTest(_) | MirCond::AnyFlagTest(_) | MirCond::FusedCompare { .. }
                )
        }
        MirTerminator::Return | MirTerminator::Exit | MirTerminator::Unreachable => true,
    }
}

fn terminator_preserves_flags(terminator: &MirTerminator) -> bool {
    match terminator {
        MirTerminator::Jump(edge) => edge.args.is_empty(),
        MirTerminator::Branch {
            cond,
            then_edge,
            else_edge,
        } => {
            then_edge.args.is_empty()
                && else_edge.args.is_empty()
                && matches!(
                    cond,
                    MirCond::FlagTest(_) | MirCond::AnyFlagTest(_) | MirCond::FusedCompare { .. }
                )
        }
        MirTerminator::Return | MirTerminator::Exit | MirTerminator::Unreachable => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::ir::{
        MirBlock, MirCallAbi, MirCallTarget, MirCompareOp, MirCondDest, MirEdge, MirEffects,
        MirFlagTest, MirFrame, MirProgram, MirRegisterSet, MirRoutineAbi, MirSpillId, MirTempId,
        RoutineId,
    };

    fn spill(id: u32) -> MirMem {
        MirMem::Spill {
            id: MirSpillId(id),
            offset: 0,
        }
    }

    fn load_a(mem: MirMem) -> MirOp {
        load_reg(MirReg::A, mem)
    }

    fn load_reg(reg: MirReg, mem: MirMem) -> MirOp {
        MirOp::Load {
            dst: MirDef::Reg(reg),
            src: MirAddr::Direct(mem),
            width: MirWidth::Byte,
        }
    }

    fn store_a(mem: MirMem) -> MirOp {
        MirOp::Store {
            dst: MirAddr::Direct(mem),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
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
            name: "MachineValues".to_string(),
            abi: MirRoutineAbi::Action,
            frame: MirFrame::default(),
            temps: Vec::new(),
            blocks,
            effects: MirEffects::default(),
        }
    }

    fn branch(then_block: u32, else_block: u32) -> MirTerminator {
        MirTerminator::Branch {
            cond: MirCond::FlagTest(MirFlagTest::ZSet),
            then_edge: MirEdge::plain(MirBlockId(then_block)),
            else_edge: MirEdge::plain(MirBlockId(else_block)),
        }
    }

    fn analyze(routine: &MirRoutine) -> MirMachineValueAvailability {
        let cfg = MirCfg::from_routine(routine).unwrap();
        MirMachineValueAvailability::analyze(routine, &cfg)
    }

    fn analyze_with_memory_map(
        routine: &MirRoutine,
        resolve: impl FnMut(&MirMem) -> Option<u16>,
    ) -> MirMachineValueAvailability {
        let cfg = MirCfg::from_routine(routine).unwrap();
        let memory_map = MirMachineMemoryMap::from_routine(routine, resolve);
        let known = MirKnownCalleeSummaries::default();
        let eager = MirMachineValueAvailability::analyze_with_known_callees_and_memory_map(
            routine, &cfg, &known, &memory_map,
        );
        let snapshot = crate::mir6502::analysis::posthome::PostHomeAnalysisSnapshot::new_with_known_callees_and_memory_map(
            routine,
            crate::mir6502::analysis::sites::MirRoutineGeneration::initial(),
            &known,
            &memory_map,
        ).unwrap();
        assert_eq!(snapshot.machine_values(), &eager);
        eager
    }

    fn call(routine: u32) -> MirOp {
        MirOp::Call {
            additional_results: Vec::new(),
            target: MirCallTarget::Routine(RoutineId(routine)),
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
        }
    }

    #[test]
    fn finite_machine_clobbers_invalidate_values_without_definitions() {
        let r = routine(vec![block(0, vec![
            MirOp::LoadImm { dst: MirDef::Reg(MirReg::X), value: 7, width: MirWidth::Byte },
            MirOp::MachineBlock {
                id: crate::mir6502::ir::MirMachineBlockId(0),
                effects: MirEffects {
                    clobbers: MirRegisterSet { x: true, flags: true, ..Default::default() },
                    ..Default::default()
                },
            },
        ], MirTerminator::Return)]);
        let effects = classify_op(&r.blocks[0].ops[1]);
        assert!(!effects.machine.register_writes.x && !effects.machine.flag_writes.any());
        assert!(effects.machine.possible_register_writes().x);
        assert!(effects.machine.possible_flag_writes().any());
        let after = MirSite::Terminator { block: MirBlockId(0) };
        let values = analyze(&r);
        assert_eq!(values.register_at(after, MirReg::X), Ok(None));
        assert_eq!(values.zn_value_at(after), Ok(None));
    }

    #[test]
    fn self_move_preserves_prior_zn_provenance_instead_of_claiming_a() {
        let r = routine(vec![block(0, vec![
            MirOp::LoadImm { dst: MirDef::Reg(MirReg::A), value: 7, width: MirWidth::Byte },
            MirOp::LoadImm { dst: MirDef::Reg(MirReg::X), value: 0, width: MirWidth::Byte },
            MirOp::Move { dst: MirDef::Reg(MirReg::A), src: MirValue::Def(MirDef::Reg(MirReg::A)), width: MirWidth::Byte },
        ], MirTerminator::Return)]);
        let values = analyze(&r);
        let after = MirSite::Terminator { block: MirBlockId(0) };
        assert_eq!(values.register_at(after, MirReg::A), Ok(Some(MirMachineValue::ConstU8(7))));
        assert_eq!(values.zn_value_at(after), Ok(Some(MirMachineValue::ConstU8(0))));
        assert_eq!(values.state_at(after).unwrap().zn_register, Some(MirReg::X));
    }

    fn analyze_caller_with_known_callee(
        caller: MirRoutine,
        callee: MirRoutine,
    ) -> MirMachineValueAvailability {
        let program = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![caller, callee],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };
        let summaries = MirKnownCalleeSummaries::analyze(&program);
        let caller = &program.routines[0];
        let cfg = MirCfg::from_routine(caller).unwrap();
        MirMachineValueAvailability::analyze_with_known_callees(caller, &cfg, &summaries)
    }

    #[test]
    fn accumulator_value_flows_across_both_conditional_edges() {
        let value = spill(1);
        let routine = routine(vec![
            block(0, vec![load_a(value.clone())], branch(1, 2)),
            block(1, Vec::new(), MirTerminator::Return),
            block(2, Vec::new(), MirTerminator::Return),
        ]);
        let values = analyze(&routine);

        for block in [MirBlockId(1), MirBlockId(2)] {
            assert_eq!(
                values.accumulator_at(MirSite::BlockEntry { block }),
                Ok(Some(MirMachineValue::DirectMem(value.clone())))
            );
        }
    }

    #[test]
    fn boolean_temp_compare_clobbers_accumulator_value() {
        let value = spill(1);
        let routine = routine(vec![block(
            0,
            vec![
                load_a(value),
                MirOp::Compare {
                    dst: MirCondDest::Temp(MirTempId(0)),
                    op: MirCompareOp::Ge,
                    left: MirValue::Def(MirDef::Reg(MirReg::A)),
                    right: MirValue::ConstU8(0x80),
                    width: MirWidth::Byte,
                    signed: false,
                },
            ],
            MirTerminator::Return,
        )]);
        let values = analyze(&routine);

        assert_eq!(
            values.accumulator_at(MirSite::Terminator {
                block: MirBlockId(0)
            }),
            Ok(None)
        );
    }

    #[test]
    fn flags_compare_with_accumulator_left_preserves_accumulator_value() {
        let value = spill(1);
        let routine = routine(vec![block(
            0,
            vec![
                load_a(value.clone()),
                MirOp::Compare {
                    dst: MirCondDest::Flags,
                    op: MirCompareOp::Ge,
                    left: MirValue::Def(MirDef::Reg(MirReg::A)),
                    right: MirValue::ConstU8(0x80),
                    width: MirWidth::Byte,
                    signed: false,
                },
            ],
            MirTerminator::Return,
        )]);
        let values = analyze(&routine);

        assert_eq!(
            values.accumulator_at(MirSite::Terminator {
                block: MirBlockId(0)
            }),
            Ok(Some(MirMachineValue::DirectMem(value)))
        );
    }

    #[test]
    fn join_retains_only_identical_accumulator_values() {
        let value = spill(1);
        let build = |right| {
            routine(vec![
                block(0, Vec::new(), branch(1, 2)),
                block(
                    1,
                    vec![load_a(value.clone())],
                    MirTerminator::Jump(MirEdge::plain(MirBlockId(3))),
                ),
                block(
                    2,
                    vec![load_a(right)],
                    MirTerminator::Jump(MirEdge::plain(MirBlockId(3))),
                ),
                block(3, Vec::new(), MirTerminator::Return),
            ])
        };

        let same = analyze(&build(value.clone()));
        assert_eq!(
            same.accumulator_at(MirSite::BlockEntry {
                block: MirBlockId(3)
            }),
            Ok(Some(MirMachineValue::DirectMem(value.clone())))
        );

        let different = analyze(&build(spill(2)));
        assert_eq!(
            different.accumulator_at(MirSite::BlockEntry {
                block: MirBlockId(3)
            }),
            Ok(None)
        );
    }

    #[test]
    fn index_register_values_flow_across_diamonds_and_must_agree_at_joins() {
        let x_value = spill(1);
        let y_value = spill(2);
        let build = |right_x| {
            routine(vec![
                block(0, Vec::new(), branch(1, 2)),
                block(
                    1,
                    vec![
                        load_reg(MirReg::X, x_value.clone()),
                        load_reg(MirReg::Y, y_value.clone()),
                    ],
                    MirTerminator::Jump(MirEdge::plain(MirBlockId(3))),
                ),
                block(
                    2,
                    vec![
                        load_reg(MirReg::X, right_x),
                        load_reg(MirReg::Y, y_value.clone()),
                    ],
                    MirTerminator::Jump(MirEdge::plain(MirBlockId(3))),
                ),
                block(3, Vec::new(), MirTerminator::Return),
            ])
        };

        let same = analyze(&build(x_value.clone()));
        let join = MirSite::BlockEntry {
            block: MirBlockId(3),
        };
        assert_eq!(
            same.register_at(join, MirReg::X),
            Ok(Some(MirMachineValue::DirectMem(x_value.clone())))
        );
        assert_eq!(
            same.register_at(join, MirReg::Y),
            Ok(Some(MirMachineValue::DirectMem(y_value.clone())))
        );

        let different = analyze(&build(spill(3)));
        assert_eq!(different.register_at(join, MirReg::X), Ok(None));
        assert_eq!(
            different.register_at(join, MirReg::Y),
            Ok(Some(MirMachineValue::DirectMem(y_value)))
        );
    }

    #[test]
    fn index_register_values_converge_around_loops() {
        let value = spill(1);
        let routine = routine(vec![
            block(
                0,
                vec![load_reg(MirReg::X, value.clone())],
                MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
            ),
            block(1, Vec::new(), branch(1, 2)),
            block(2, Vec::new(), MirTerminator::Return),
        ]);
        let values = analyze(&routine);

        for block in [MirBlockId(1), MirBlockId(2)] {
            assert_eq!(
                values.register_at(MirSite::BlockEntry { block }, MirReg::X),
                Ok(Some(MirMachineValue::DirectMem(value.clone())))
            );
        }
        assert!(values.evaluations() > routine.blocks.len());
    }

    #[test]
    fn unknown_calls_kill_index_register_values() {
        let routine = routine(vec![block(
            0,
            vec![
                load_reg(MirReg::X, spill(1)),
                load_reg(MirReg::Y, spill(2)),
                call(1),
            ],
            MirTerminator::Return,
        )]);
        let values = analyze(&routine);
        let after_call = MirSite::Terminator {
            block: MirBlockId(0),
        };

        assert_eq!(values.register_at(after_call, MirReg::X), Ok(None));
        assert_eq!(values.register_at(after_call, MirReg::Y), Ok(None));
    }

    #[test]
    fn generated_byte_multiply_invalidates_caller_flags() {
        use crate::mir6502::{ir::MirRuntimeHelper, materialize};
        use crate::mir6502::analysis::effects::{MirFlagSet, classify_op};

        let helper = MirRuntimeHelper::MulByte;
        let call = MirOp::RuntimeHelper {
            factor: None,
            helper,
            args: materialize::helper_args(&helper),
            result: None,
            additional_results: materialize::helper_additional_results(helper),
            effects: materialize::helper_effects(&helper),
        };
        // The helper may change V even when its result and scratch match.
        assert_eq!(classify_op(&call).machine.flag_clobbers, MirFlagSet::all());
        let caller = routine(vec![block(
            0,
            vec![
                MirOp::LoadImm { dst: MirDef::Reg(MirReg::A), value: 7, width: MirWidth::Byte },
                MirOp::LoadImm { dst: MirDef::Reg(MirReg::X), value: 3, width: MirWidth::Byte },
                call,
            ],
            MirTerminator::Return,
        )]);
        let values = analyze(&caller);
        let block = MirBlockId(0);
        assert!(values.zn_value_at(MirSite::Op { block, op_index: 2 }).unwrap().is_some());
        assert_eq!(values.zn_value_at(MirSite::Terminator { block }), Ok(None));
    }

    #[test]
    fn unknown_calls_kill_exact_zn_provenance() {
        let routine = routine(vec![block(
            0,
            vec![
                MirOp::LoadImm {
                    dst: MirDef::Reg(MirReg::A),
                    value: 7,
                    width: MirWidth::Byte,
                },
                call(1),
            ],
            MirTerminator::Return,
        )]);
        let values = analyze(&routine);
        assert_eq!(
            values.zn_value_at(MirSite::Terminator {
                block: MirBlockId(0)
            }),
            Ok(None)
        );
    }

    #[test]
    fn storing_an_incoming_register_does_not_define_zn() {
        for reg in [MirReg::A, MirReg::X, MirReg::Y] {
            let home = MirMem::FixedZeroPage(MirFixedZpSlot(0xa0));
            let routine = routine(vec![block(
                0,
                vec![MirOp::Store {
                    dst: MirAddr::Direct(home.clone()),
                    src: MirValue::Def(MirDef::Reg(reg)),
                    width: MirWidth::Byte,
                }],
                MirTerminator::Return,
            )]);
            let values = analyze(&routine);
            let site = MirSite::Terminator { block: MirBlockId(0) };
            assert_eq!(values.register_at(site, reg), Ok(Some(MirMachineValue::DirectMem(home))));
            assert_eq!(values.zn_value_at(site), Ok(None));
            assert_eq!(values.state_at(site).unwrap().zn_register, None);
        }
    }

    #[test]
    fn indirect_load_stored_to_memory_acquires_exact_zn_provenance() {
        let return_slot = MirMem::FixedZeroPage(MirFixedZpSlot(0xA0));
        let routine = routine(vec![block(
            0,
            vec![
                MirOp::LoadIndirect {
                    consumer: crate::mir6502::ir::MirAddressConsumer::IndirectIndexedY(
                        crate::mir6502::ir::MirPointerPair::Fixed {
                            lo: MirFixedZpSlot(0xAC),
                        },
                    ),
                    dst: MirDef::Reg(MirReg::A),
                    offset: 0,
                },
                store_a(return_slot.clone()),
            ],
            MirTerminator::Return,
        )]);
        let values = analyze(&routine);
        assert_eq!(
            values.zn_value_at(MirSite::Terminator {
                block: MirBlockId(0)
            }),
            Ok(Some(MirMachineValue::DirectMem(return_slot)))
        );
    }

    #[test]
    fn unknown_preserving_call_still_invalidates_index_register_memory_aliases() {
        let routine = routine(vec![block(
            0,
            vec![
                load_reg(MirReg::X, spill(1)),
                MirOp::LoadImm {
                    dst: MirDef::Reg(MirReg::Y),
                    value: 7,
                    width: MirWidth::Byte,
                },
                MirOp::Call {
                    additional_results: Vec::new(),
                    target: MirCallTarget::Routine(RoutineId(1)),
                    abi: MirCallAbi {
                        library: None,
                        additional_results: Vec::new(),
                        params: Vec::new(),
                        result: None,
                        clobbers: MirRegisterSet::default(),
                        preserves: MirRegisterSet {
                            x: true,
                            y: true,
                            ..MirRegisterSet::default()
                        },
                    },
                    args: Vec::new(),
                    result: None,
                    effects: MirEffects::default(),
                },
            ],
            MirTerminator::Return,
        )]);
        let values = analyze(&routine);
        let after_call = MirSite::Terminator {
            block: MirBlockId(0),
        };

        assert_eq!(values.register_at(after_call, MirReg::X), Ok(None));
        assert_eq!(
            values.register_at(after_call, MirReg::Y),
            Ok(Some(MirMachineValue::ConstU8(7)))
        );
    }

    #[test]
    fn direct_store_establishes_source_register_alias_and_invalidates_old_aliases() {
        let source = spill(1);
        let destination = spill(2);
        let routine = routine(vec![block(
            0,
            vec![
                load_reg(MirReg::X, source.clone()),
                load_reg(MirReg::Y, destination.clone()),
                MirOp::Store {
                    dst: MirAddr::Direct(destination.clone()),
                    src: MirValue::Def(MirDef::Reg(MirReg::X)),
                    width: MirWidth::Byte,
                },
                load_reg(MirReg::X, destination.clone()),
            ],
            MirTerminator::Return,
        )]);
        let values = analyze(&routine);
        let before_reload = MirSite::Op {
            block: MirBlockId(0),
            op_index: 3,
        };

        assert_eq!(
            values.register_at(before_reload, MirReg::X),
            Ok(Some(MirMachineValue::DirectMem(destination)))
        );
        assert_eq!(values.register_at(before_reload, MirReg::Y), Ok(None));
    }

    #[test]
    fn fixed_pointer_values_flow_across_conditional_edges() {
        let low_source = spill(1);
        let high_source = spill(2);
        let low_slot = MirFixedZpSlot(0xAC);
        let high_slot = MirFixedZpSlot(0xAD);
        let routine = routine(vec![
            block(
                0,
                vec![
                    load_a(low_source.clone()),
                    store_a(MirMem::FixedZeroPage(low_slot)),
                    load_a(high_source.clone()),
                    store_a(MirMem::FixedZeroPage(high_slot)),
                    MirOp::Compare {
                        dst: crate::mir6502::ir::MirCondDest::Flags,
                        op: crate::mir6502::ir::MirCompareOp::Eq,
                        left: MirValue::Def(MirDef::Reg(MirReg::A)),
                        right: MirValue::ConstU8(0),
                        width: MirWidth::Byte,
                        signed: false,
                    },
                ],
                branch(1, 2),
            ),
            block(1, Vec::new(), MirTerminator::Return),
            block(2, Vec::new(), MirTerminator::Return),
        ]);
        let values = analyze(&routine);

        for block in [MirBlockId(1), MirBlockId(2)] {
            assert_eq!(
                values.fixed_zero_page_value_at(MirSite::BlockEntry { block }, low_slot,),
                Ok(Some(MirMachineValue::DirectMem(low_source.clone())))
            );
            assert_eq!(
                values.fixed_zero_page_value_at(MirSite::BlockEntry { block }, high_slot,),
                Ok(Some(MirMachineValue::DirectMem(high_source.clone())))
            );
        }
    }

    #[test]
    fn possible_indirect_write_kills_fixed_pointer_values() {
        let low_slot = MirFixedZpSlot(0xAC);
        let pointer = crate::mir6502::ir::MirAddressConsumer::IndirectIndexedY(
            crate::mir6502::ir::MirPointerPair::Fixed { lo: low_slot },
        );
        let routine = routine(vec![
            block(
                0,
                vec![
                    load_a(spill(1)),
                    store_a(MirMem::FixedZeroPage(low_slot)),
                    MirOp::StoreIndirect {
                        consumer: pointer,
                        src: MirValue::Def(MirDef::Reg(MirReg::A)),
                        offset: 0,
                    },
                ],
                MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
            ),
            block(1, Vec::new(), MirTerminator::Return),
        ]);
        let values = analyze(&routine);

        assert_eq!(
            values.fixed_zero_page_value_at(
                MirSite::BlockEntry {
                    block: MirBlockId(1),
                },
                low_slot,
            ),
            Ok(None)
        );
    }

    #[test]
    fn direct_source_write_invalidates_only_dependent_pointer_byte() {
        let low_source = spill(1);
        let high_source = spill(2);
        let low_slot = MirFixedZpSlot(0xAC);
        let high_slot = MirFixedZpSlot(0xAD);
        let routine = routine(vec![
            block(
                0,
                vec![
                    load_a(low_source.clone()),
                    store_a(MirMem::FixedZeroPage(low_slot)),
                    load_a(high_source.clone()),
                    store_a(MirMem::FixedZeroPage(high_slot)),
                    MirOp::LoadImm {
                        dst: MirDef::Reg(MirReg::A),
                        value: 7,
                        width: MirWidth::Byte,
                    },
                    store_a(low_source),
                ],
                MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
            ),
            block(1, Vec::new(), MirTerminator::Return),
        ]);
        let values = analyze(&routine);

        assert_eq!(
            values.fixed_zero_page_value_at(
                MirSite::BlockEntry {
                    block: MirBlockId(1),
                },
                low_slot,
            ),
            Ok(None)
        );
        assert_eq!(
            values.fixed_zero_page_value_at(
                MirSite::BlockEntry {
                    block: MirBlockId(1),
                },
                high_slot,
            ),
            Ok(Some(MirMachineValue::DirectMem(high_source)))
        );
    }

    #[test]
    fn byte_triple_address_invalidates_cached_scratch_and_dependents() {
        let scratch = MirFixedZpSlot(0xAE);
        let dependent = MirFixedZpSlot(0xA8);
        let routine = routine(vec![
            block(
                0,
                vec![
                    MirOp::LoadImm {
                        dst: MirDef::Reg(MirReg::A),
                        value: 7,
                        width: MirWidth::Byte,
                    },
                    store_a(MirMem::FixedZeroPage(scratch)),
                    load_a(MirMem::FixedZeroPage(scratch)),
                    store_a(MirMem::FixedZeroPage(dependent)),
                    MirOp::MaterializeIndexedAddress {
                        consumer: crate::mir6502::ir::MirAddressConsumer::IndirectIndexedY(
                            crate::mir6502::ir::MirPointerPair::Fixed {
                                lo: MirFixedZpSlot(0xAC),
                            },
                        ),
                        base: MirValue::ConstU16(0x5000),
                        index: MirValue::PointerCell(MirMem::Absolute(0x600)),
                        scale: 3,
                    },
                ],
                MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
            ),
            block(1, Vec::new(), MirTerminator::Return),
        ]);
        let values = analyze(&routine);
        for slot in [scratch, dependent] {
            assert_eq!(
                values.fixed_zero_page_value_at(
                    MirSite::BlockEntry {
                        block: MirBlockId(1)
                    },
                    slot
                ),
                Ok(None)
            );
        }
    }

    #[test]
    fn memory_writes_conservatively_kill_memory_backed_values() {
        let routine = routine(vec![
            block(
                0,
                vec![
                    load_a(spill(1)),
                    MirOp::Store {
                        dst: MirAddr::Direct(spill(2)),
                        src: MirValue::Def(MirDef::Reg(MirReg::X)),
                        width: MirWidth::Byte,
                    },
                ],
                MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
            ),
            block(1, Vec::new(), MirTerminator::Return),
        ]);
        let values = analyze(&routine);

        assert_eq!(
            values.accumulator_at(MirSite::BlockEntry {
                block: MirBlockId(1)
            }),
            Ok(None)
        );
    }

    #[test]
    fn final_layout_preserves_y_across_disjoint_direct_store_and_cfg_edge() {
        let source = spill(1);
        let destination = spill(2);
        let routine = routine(vec![
            block(
                0,
                vec![
                    load_reg(MirReg::Y, source.clone()),
                    store_a(destination.clone()),
                ],
                MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
            ),
            block(1, Vec::new(), MirTerminator::Return),
        ]);
        let values = analyze_with_memory_map(&routine, |mem| {
            if mem == &source {
                Some(0x3000)
            } else if mem == &destination {
                Some(0x3100)
            } else {
                None
            }
        });

        assert_eq!(
            values.register_at(
                MirSite::BlockEntry {
                    block: MirBlockId(1),
                },
                MirReg::Y,
            ),
            Ok(Some(MirMachineValue::DirectMem(source)))
        );
    }

    #[test]
    fn final_layout_invalidates_y_when_distinct_identities_physically_alias() {
        let source = spill(1);
        let destination = spill(2);
        let routine = routine(vec![block(
            0,
            vec![
                load_reg(MirReg::Y, source.clone()),
                store_a(destination.clone()),
            ],
            MirTerminator::Return,
        )]);
        let values = analyze_with_memory_map(&routine, |mem| {
            (mem == &source || mem == &destination).then_some(0x3000)
        });

        assert_eq!(
            values.register_at(
                MirSite::Terminator {
                    block: MirBlockId(0),
                },
                MirReg::Y,
            ),
            Ok(None)
        );
    }

    #[test]
    fn final_layout_bounds_absolute_indexed_store_aliases() {
        let source = spill(1);
        let base = spill(2);
        let build = || {
            routine(vec![block(
                0,
                vec![
                    load_reg(MirReg::Y, source.clone()),
                    MirOp::Store {
                        dst: MirAddr::AbsoluteIndexedY { base: base.clone() },
                        src: MirValue::Def(MirDef::Reg(MirReg::A)),
                        width: MirWidth::Byte,
                    },
                ],
                MirTerminator::Return,
            )])
        };
        let disjoint = build();
        let disjoint_values = analyze_with_memory_map(&disjoint, |mem| {
            if mem == &source {
                Some(0x3000)
            } else if mem == &base {
                Some(0x4000)
            } else {
                None
            }
        });
        let overlapping = build();
        let overlapping_values = analyze_with_memory_map(&overlapping, |mem| {
            if mem == &source {
                Some(0x40ff)
            } else if mem == &base {
                Some(0x4000)
            } else {
                None
            }
        });
        let exit = MirSite::Terminator {
            block: MirBlockId(0),
        };

        assert_eq!(
            disjoint_values.register_at(exit, MirReg::Y),
            Ok(Some(MirMachineValue::DirectMem(source)))
        );
        assert_eq!(overlapping_values.register_at(exit, MirReg::Y), Ok(None));
    }

    #[test]
    fn implicit_accumulator_materialization_does_not_preserve_old_facts() {
        let routine = routine(vec![
            block(
                0,
                vec![
                    load_a(spill(1)),
                    MirOp::Compare {
                        dst: crate::mir6502::ir::MirCondDest::Flags,
                        op: crate::mir6502::ir::MirCompareOp::Eq,
                        left: MirValue::PointerCell(spill(2)),
                        right: MirValue::ConstU8(7),
                        width: MirWidth::Byte,
                        signed: false,
                    },
                ],
                branch(1, 2),
            ),
            block(1, Vec::new(), MirTerminator::Return),
            block(2, Vec::new(), MirTerminator::Return),
        ]);
        let values = analyze(&routine);

        assert_eq!(
            values.accumulator_at(MirSite::BlockEntry {
                block: MirBlockId(1)
            }),
            Ok(None)
        );
    }

    #[test]
    fn constant_store_materialization_does_not_preserve_old_constants() {
        let routine = routine(vec![
            block(
                0,
                vec![
                    MirOp::LoadImm {
                        dst: MirDef::Reg(MirReg::A),
                        value: 1,
                        width: MirWidth::Byte,
                    },
                    MirOp::Store {
                        dst: MirAddr::Direct(spill(2)),
                        src: MirValue::ConstU8(2),
                        width: MirWidth::Byte,
                    },
                ],
                MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
            ),
            block(1, Vec::new(), MirTerminator::Return),
        ]);
        let values = analyze(&routine);

        assert_eq!(
            values.accumulator_at(MirSite::BlockEntry {
                block: MirBlockId(1)
            }),
            Ok(None)
        );
    }

    #[test]
    fn calls_with_unknown_accumulator_effects_kill_values() {
        let pointer_slot = MirFixedZpSlot(0xAC);
        let routine = routine(vec![
            block(
                0,
                vec![
                    load_a(spill(1)),
                    store_a(MirMem::FixedZeroPage(pointer_slot)),
                    MirOp::Call {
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
                    },
                ],
                MirTerminator::Jump(MirEdge::plain(MirBlockId(1))),
            ),
            block(1, Vec::new(), MirTerminator::Return),
        ]);
        let values = analyze(&routine);

        assert_eq!(
            values.accumulator_at(MirSite::BlockEntry {
                block: MirBlockId(1)
            }),
            Ok(None)
        );
        assert_eq!(
            values.fixed_zero_page_value_at(
                MirSite::BlockEntry {
                    block: MirBlockId(1)
                },
                pointer_slot,
            ),
            Ok(None)
        );
    }

    #[test]
    fn fixed_backing_calls_invalidate_cached_sources_and_destinations_by_address() {
        use crate::mir6502::ir::{MirGlobal, MirGlobalBacking};
        use crate::nir::{LocalId, SymbolId};
        let global = MirMem::Global { id: SymbolId(0), offset: 0 };
        let local = MirMem::Local { id: LocalId(0), offset: 0 };
        let slot = MirFixedZpSlot(0xe4);
        for source in [MirMem::Absolute(0x700), local.clone()] {
            for address in [0x600, 0x700, 0xe4] {
                for placed in [false, true] {
                    let caller = routine(vec![block(0, vec![
                        load_a(source.clone()), store_a(MirMem::FixedZeroPage(slot)),
                        load_reg(MirReg::X, source.clone()), call(1),
                    ], MirTerminator::Return)]);
                    let mut callee = routine(vec![block(1, vec![store_a(global.clone())], MirTerminator::Return)]);
                    callee.id = RoutineId(1);
                    let p = MirProgram { routines: vec![caller, callee], statics: vec![], machine_blocks: vec![],
                        runtime_helpers: vec![], globals: vec![MirGlobal {
                            id: SymbolId(0), name: "state".into(), kind: "byte".into(), width: Some(MirWidth::Byte),
                            storage_size: 1, backing: MirGlobalBacking::Absolute(address), init: None,
                        }] };
                    let known = MirKnownCalleeSummaries::analyze_for_rewriting(&p);
                    let caller = &p.routines[0];
                    let map = MirMachineMemoryMap::from_routine(caller, |mem|
                        (placed && mem == &local).then_some(0x700));
                    let cfg = MirCfg::from_routine(caller).unwrap();
                    let values = MirMachineValueAvailability::analyze_with_known_callees_and_memory_map(caller, &cfg, &known, &map);
                    let after = MirSite::Terminator { block: MirBlockId(0) };
                    let source_known = source != local || placed;
                    let expected = (source_known && address != 0x700).then_some(MirMachineValue::DirectMem(source.clone()));
                    assert_eq!(values.register_at(after, MirReg::X), Ok(expected.clone()),
                        "source={source:?} write={address:04x} placed={placed}");
                    let expected = if address == 0xe4 { None } else { expected };
                    assert_eq!(values.fixed_zero_page_value_at(after, slot), Ok(expected),
                        "source={source:?} write={address:04x} placed={placed}");
                }
            }
        }
    }

    #[test]
    fn finite_store_only_reads_do_not_preserve_cached_values_across_unknown_writes() {
        use crate::mir6502::ir::{MirAddressConsumer, MirPointerPair};
        let slot = MirFixedZpSlot(0xe4);
        let caller = routine(vec![block(0, vec![
            MirOp::LoadImm { dst: MirDef::Reg(MirReg::A), value: 7, width: MirWidth::Byte },
            store_a(MirMem::FixedZeroPage(slot)), call(1),
        ], MirTerminator::Return)]);
        let mut callee = routine(vec![block(1, vec![MirOp::StoreIndirect {
            consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo: MirFixedZpSlot(0xac) }),
            src: MirValue::Def(MirDef::Reg(MirReg::A)), offset: 0,
        }], MirTerminator::Return)]);
        callee.id = RoutineId(1);
        let values = analyze_caller_with_known_callee(caller, callee);
        assert_eq!(values.fixed_zero_page_value_at(MirSite::Op { block: MirBlockId(0), op_index: 2 }, slot),
            Ok(Some(MirMachineValue::ConstU8(7))));
        assert_eq!(values.fixed_zero_page_value_at(MirSite::Terminator { block: MirBlockId(0) }, slot), Ok(None));
    }

    #[test]
    fn known_callee_preserves_unwritten_fixed_pointer_values_and_sources() {
        let low_source = spill(1);
        let high_source = spill(2);
        let low_slot = MirFixedZpSlot(0xAC);
        let high_slot = MirFixedZpSlot(0xAD);
        let caller = routine(vec![block(
            0,
            vec![
                load_a(low_source.clone()),
                store_a(MirMem::FixedZeroPage(low_slot)),
                load_a(high_source.clone()),
                store_a(MirMem::FixedZeroPage(high_slot)),
                call(1),
                load_a(low_source.clone()),
                store_a(MirMem::FixedZeroPage(low_slot)),
                load_a(high_source.clone()),
                store_a(MirMem::FixedZeroPage(high_slot)),
            ],
            MirTerminator::Return,
        )]);
        let mut callee = routine(vec![block(
            1,
            vec![
                MirOp::LoadImm {
                    dst: MirDef::Reg(MirReg::A),
                    value: 7,
                    width: MirWidth::Byte,
                },
                store_a(MirMem::FixedZeroPage(MirFixedZpSlot(0xA0))),
            ],
            MirTerminator::Return,
        )]);
        callee.id = RoutineId(1);
        callee.name = "KnownCallee".to_string();
        let values = analyze_caller_with_known_callee(caller, callee);

        assert_eq!(
            values.fixed_zero_page_value_at(
                MirSite::Op {
                    block: MirBlockId(0),
                    op_index: 6,
                },
                low_slot,
            ),
            Ok(Some(MirMachineValue::DirectMem(low_source)))
        );
        assert_eq!(
            values.fixed_zero_page_value_at(
                MirSite::Op {
                    block: MirBlockId(0),
                    op_index: 8,
                },
                high_slot,
            ),
            Ok(Some(MirMachineValue::DirectMem(high_source)))
        );
    }

    #[test]
    fn known_callee_preserves_proven_index_register_values() {
        let caller = routine(vec![block(
            0,
            vec![
                load_reg(MirReg::X, spill(1)),
                MirOp::LoadImm {
                    dst: MirDef::Reg(MirReg::Y),
                    value: 7,
                    width: MirWidth::Byte,
                },
                call(1),
            ],
            MirTerminator::Return,
        )]);
        let mut callee = routine(vec![block(
            1,
            vec![MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::X),
                value: 9,
                width: MirWidth::Byte,
            }],
            MirTerminator::Return,
        )]);
        callee.id = RoutineId(1);
        callee.name = "PreservesY".to_string();

        let values = analyze_caller_with_known_callee(caller, callee);
        let after_call = MirSite::Terminator {
            block: MirBlockId(0),
        };
        assert_eq!(values.register_at(after_call, MirReg::X), Ok(None));
        assert_eq!(
            values.register_at(after_call, MirReg::Y),
            Ok(Some(MirMachineValue::ConstU8(7)))
        );
    }

    #[test]
    fn known_callee_can_establish_zn_from_a_without_explicit_call_flag_writes() {
        let invoke = call(1);
        assert!(!classify_op(&invoke).machine.flag_writes.any());
        let caller = routine(vec![block(0, vec![invoke], MirTerminator::Return)]);
        let mut callee = routine(vec![block(
            1,
            vec![MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::A),
                value: 42,
                width: MirWidth::Byte,
            }],
            MirTerminator::Return,
        )]);
        callee.id = RoutineId(1);

        let values = analyze_caller_with_known_callee(caller, callee);
        let exit = values.block_by_id(MirBlockId(0)).unwrap();
        assert_eq!(exit.zn_out, Some(MirMachineValue::ConstU8(42)));
        assert_eq!(exit.zn_register_out, Some(MirReg::A));
    }

    #[test]
    fn known_callee_establishes_its_exact_accumulator_and_zn_exit_values() {
        let return_slot = MirMem::FixedZeroPage(MirFixedZpSlot(0xA0));
        let caller = routine(vec![block(0, vec![call(1)], MirTerminator::Return)]);
        let mut callee = routine(vec![block(
            1,
            vec![
                MirOp::LoadImm {
                    dst: MirDef::Reg(MirReg::A),
                    value: 1,
                    width: MirWidth::Byte,
                },
                store_a(return_slot.clone()),
                MirOp::LoadImm {
                    dst: MirDef::Reg(MirReg::X),
                    value: 9,
                    width: MirWidth::Byte,
                },
            ],
            MirTerminator::Return,
        )]);
        callee.id = RoutineId(1);
        callee.name = "ExactExit".to_string();

        let values = analyze_caller_with_known_callee(caller, callee);
        let after_call = MirSite::Terminator {
            block: MirBlockId(0),
        };
        assert_eq!(
            values.accumulator_at(after_call),
            Ok(Some(MirMachineValue::DirectMem(return_slot)))
        );
        assert_eq!(
            values.zn_value_at(after_call),
            Ok(Some(MirMachineValue::ConstU8(9)))
        );
        assert_eq!(values.state_at(after_call).unwrap().zn_register, None);
    }

    #[test]
    fn structured_region_callee_writes_invalidate_cached_bytes_at_nonzero_offsets() {
        use crate::mir6502::ir::{MirMemoryRegion, MirMemoryRegionKind};
        use crate::nir::SymbolId;

        let source = |offset| MirMem::Static { id: SymbolId(0), offset };
        let slots = [(2, 0xac), (3, 0xad), (4, 0xae), (5, 0xaf)];
        let mut ops = Vec::new();
        for (offset, slot) in slots {
            ops.push(load_a(source(offset)));
            ops.push(store_a(MirMem::FixedZeroPage(MirFixedZpSlot(slot))));
        }
        ops.push(call(1));
        let caller = routine(vec![block(0, ops, MirTerminator::Return)]);

        // The known native callee forwards a structured external write effect.
        // Its caller must forget cached bytes 3 and 4, but retain neighbors.
        let mut external = call(2);
        let MirOp::Call { target, effects, .. } = &mut external else { unreachable!() };
        *target = MirCallTarget::Runtime { name: "ExternalWriter".into(), address: Some(0x9000) };
        effects.memory_writes = MirMemoryEffect::Regions(vec![MirMemoryRegion {
            kind: MirMemoryRegionKind::Static(SymbolId(0)), offset: 3, size: 2,
        }]);
        let mut callee = routine(vec![block(1, vec![external], MirTerminator::Return)]);
        callee.id = RoutineId(1);
        let values = analyze_caller_with_known_callee(caller, callee);
        let after_call = MirSite::Terminator { block: MirBlockId(0) };
        for (offset, slot) in slots {
            let expected = match offset {
                3 | 4 => None,
                _ => Some(MirMachineValue::DirectMem(source(offset))),
            };
            assert_eq!(values.fixed_zero_page_value_at(after_call, MirFixedZpSlot(slot)),
                Ok(expected), "cached source offset {offset}");
        }
    }

    #[test]
    fn known_callee_invalidates_only_pointer_facts_it_may_write() {
        let low_source = spill(1);
        let high_source = spill(2);
        let low_slot = MirFixedZpSlot(0xAC);
        let high_slot = MirFixedZpSlot(0xAD);
        let caller = routine(vec![block(
            0,
            vec![
                load_a(low_source),
                store_a(MirMem::FixedZeroPage(low_slot)),
                load_a(high_source.clone()),
                store_a(MirMem::FixedZeroPage(high_slot)),
                call(1),
            ],
            MirTerminator::Return,
        )]);
        let mut callee = routine(vec![block(
            1,
            vec![
                MirOp::LoadImm {
                    dst: MirDef::Reg(MirReg::A),
                    value: 7,
                    width: MirWidth::Byte,
                },
                store_a(MirMem::FixedZeroPage(low_slot)),
            ],
            MirTerminator::Return,
        )]);
        callee.id = RoutineId(1);
        callee.name = "PointerWriter".to_string();
        let values = analyze_caller_with_known_callee(caller, callee);
        let after_call = MirSite::Terminator {
            block: MirBlockId(0),
        };

        assert_eq!(
            values.fixed_zero_page_value_at(after_call, low_slot),
            Ok(None)
        );
        assert_eq!(
            values.fixed_zero_page_value_at(after_call, high_slot),
            Ok(Some(MirMachineValue::DirectMem(high_source)))
        );
    }

    #[test]
    fn non_flag_branch_conditions_do_not_export_accumulator_facts() {
        let routine = routine(vec![
            block(
                0,
                vec![load_a(spill(1))],
                MirTerminator::Branch {
                    cond: MirCond::BoolValue(MirValue::ConstU8(1)),
                    then_edge: MirEdge::plain(MirBlockId(1)),
                    else_edge: MirEdge::plain(MirBlockId(2)),
                },
            ),
            block(1, Vec::new(), MirTerminator::Return),
            block(2, Vec::new(), MirTerminator::Return),
        ]);
        let values = analyze(&routine);

        assert_eq!(
            values.accumulator_at(MirSite::BlockEntry {
                block: MirBlockId(1)
            }),
            Ok(None)
        );
    }

    #[test]
    fn site_queries_replay_block_transfer_before_the_requested_op() {
        let value = spill(1);
        let routine = routine(vec![block(
            0,
            vec![
                load_a(value.clone()),
                MirOp::Compare {
                    dst: crate::mir6502::ir::MirCondDest::Flags,
                    op: crate::mir6502::ir::MirCompareOp::Eq,
                    left: MirValue::Def(MirDef::Reg(MirReg::A)),
                    right: MirValue::ConstU8(7),
                    width: MirWidth::Byte,
                    signed: false,
                },
            ],
            MirTerminator::Return,
        )]);
        let values = analyze(&routine);

        assert_eq!(
            values.accumulator_at(MirSite::Op {
                block: MirBlockId(0),
                op_index: 1,
            }),
            Ok(Some(MirMachineValue::DirectMem(value)))
        );
        assert!(values.evaluations() > 0);
    }
}
