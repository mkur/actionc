//! Forward reaching-definition analysis for post-home MIR.
//!
//! Home liveness deliberately answers whether a physical byte home is live.
//! This analysis keeps that policy unchanged and additionally attributes every
//! observable read to the concrete store definitions that can reach it.

use std::collections::{BTreeMap, BTreeSet};

use crate::analysis::dataflow::{
    DataflowDirection, DataflowProblem, DataflowResult, solve_dataflow,
};
use crate::mir6502::analysis::cfg::MirCfg;
use crate::mir6502::analysis::effects::MirHomeByte;
use crate::mir6502::analysis::home_liveness::{
    MirHomeBlockTransfers, routine_return_home_uses, collect_home_inputs,
};
use crate::mir6502::analysis::sites::MirSite;
use crate::mir6502::ir::{MirAddr, MirBlockId, MirFixedZpSlot, MirMem, MirOp, MirRoutine, MirTerminator, MirWidth};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct MirHomeDefinition {
    home: MirHomeByte,
    store: MirSite,
}

/// Forward may-fact. Each home maps to all concrete store definitions that can
/// provide its current value on at least one structurally reachable path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct MirHomeDefinitionState {
    definitions: BTreeMap<MirHomeByte, BTreeSet<MirHomeDefinition>>,
    /// Unlike private initialization diagnostics, this includes public homes:
    /// an entry byte is readable, but does not certify a locally defined pair.
    possibly_unwritten: BTreeSet<MirHomeByte>,
    /// A path from routine entry has not yet defined this private byte. This
    /// may-fact must survive a join even when another path provides a store.
    possibly_undefined: BTreeSet<MirHomeByte>,
}

impl MirHomeDefinitionState {
    fn definitions(&self, home: MirHomeByte) -> impl Iterator<Item = MirHomeDefinition> + '_ {
        self.definitions
            .get(&home)
            .into_iter()
            .flat_map(|definitions| definitions.iter().copied())
    }

    fn join(&mut self, other: &Self) {
        self.possibly_unwritten.extend(&other.possibly_unwritten);
        self.possibly_undefined.extend(&other.possibly_undefined);
        for (home, definitions) in &other.definitions {
            self.definitions
                .entry(*home)
                .or_default()
                .extend(definitions);
        }
    }

    fn define(&mut self, home: MirHomeByte, store: MirSite) {
        self.possibly_undefined.remove(&home);
        self.definitions
            .insert(home, BTreeSet::from([MirHomeDefinition { home, store }]));
    }
}

struct HomeDefinitionProblem<'a> {
    transfers: &'a BTreeMap<MirBlockId, MirHomeBlockTransfers>,
    entry: Option<MirBlockId>,
    private_homes: BTreeSet<MirHomeByte>,
    all_homes: BTreeSet<MirHomeByte>,
    explicit_writes: &'a BTreeMap<MirBlockId, Vec<BTreeSet<MirHomeByte>>>,
    private_aliases: &'a BTreeMap<MirHomeByte, BTreeSet<MirHomeByte>>,
}

impl DataflowProblem<MirCfg> for HomeDefinitionProblem<'_> {
    type State = MirHomeDefinitionState;

    fn direction(&self) -> DataflowDirection {
        DataflowDirection::Forward
    }

    fn bottom(&self) -> Self::State {
        Self::State::default()
    }

    fn boundary(&self, node: MirBlockId) -> Option<Self::State> {
        (Some(node) == self.entry).then(|| MirHomeDefinitionState {
            definitions: BTreeMap::new(),
            possibly_unwritten: self.all_homes.clone(),
            possibly_undefined: self.private_homes.clone(),
        })
    }

    fn join(&self, into: &mut Self::State, other: &Self::State) {
        into.join(other);
    }

    fn transfer(&self, node: MirBlockId, state: &Self::State) -> Self::State {
        let mut state = state.clone();
        let Some(transfers) = self.transfers.get(&node) else {
            return state;
        };
        for (op_index, transfer) in transfers.ops.iter().enumerate() {
            let site = MirSite::Op {
                block: node,
                op_index,
            };
            apply_writes(&mut state, &transfer.writes, site);
            for home in &self.explicit_writes[&node][op_index] { state.possibly_unwritten.remove(home); }
            define_private_aliases(&mut state, &transfer.writes, self.private_aliases);
        }
        apply_writes(
            &mut state,
            &transfers.terminator.writes,
            MirSite::Terminator { block: node },
        );
        define_private_aliases(
            &mut state,
            &transfers.terminator.writes,
            self.private_aliases,
        );
        state
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::mir6502) enum MirHomeDefinitionError {
    UnknownBlock(MirBlockId),
    UnreachableBlock(MirBlockId),
    OpOutOfBounds {
        block: MirBlockId,
        op_index: usize,
        op_count: usize,
    },
    StoreSiteIsNotOperation(MirSite),
    InvalidWindow {
        store: MirSite,
        end: MirSite,
    },
    HomeNotWrittenAtStore {
        home: MirHomeByte,
        store: MirSite,
    },
}

/// Concrete uses reached by each post-home store definition.
///
/// Unknown reads are expanded through the same conservative externally
/// observable home subset as whole-home liveness. Compiler-private spills and
/// virtual zero-page homes cannot escape. Finite and unknown may-writes do not
/// kill reaching definitions or initialize allocated private aliases.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::mir6502) struct MirHomeDefinitions {
    result: DataflowResult<MirBlockId, MirHomeDefinitionState>,
    transfers: BTreeMap<MirBlockId, MirHomeBlockTransfers>,
    uses: BTreeMap<MirHomeDefinition, BTreeSet<MirSite>>,
    reachable: BTreeSet<MirBlockId>,
    private_aliases: BTreeMap<MirHomeByte, BTreeSet<MirHomeByte>>,
    explicit_writes: BTreeMap<MirBlockId, Vec<BTreeSet<MirHomeByte>>>,
}

impl MirHomeDefinitions {
    pub(in crate::mir6502) fn analyze(routine: &MirRoutine, cfg: &MirCfg) -> Self {
        let (universe, transfers) = collect_home_inputs(routine, []);
        let private_aliases = allocated_private_aliases(routine, universe.iter());
        // A may-write annotation, opaque call or conditional word-high repair
        // cannot initialize an incoming pair. Certify only explicit fixed RAM
        // stores for the first fusion consumer; this proof remains narrower
        // than the general guaranteed definitions used by home liveness.
        let explicit_writes = routine.blocks.iter().map(|b| (b.id,b.ops.iter().map(|op| {
            let mut writes=BTreeSet::new();
            if let MirOp::Store {dst:MirAddr::Direct(MirMem::FixedZeroPage(lo)),width,..}=op {
                writes.insert(MirHomeByte::FixedZeroPage(*lo));
                if *width==MirWidth::Word && lo.0<255 { writes.insert(MirHomeByte::FixedZeroPage(MirFixedZpSlot(lo.0+1))); }
            }
            writes
        }).collect())).collect::<BTreeMap<_,_>>();
        let result = solve_dataflow(
            cfg,
            &HomeDefinitionProblem {
                transfers: &transfers,
                entry: cfg.entry(),
                all_homes: universe.iter().filter(|h|matches!(h,MirHomeByte::FixedZeroPage(_))).collect(),
                explicit_writes: &explicit_writes,
                private_aliases: &private_aliases,
                private_homes: universe
                    .iter()
                    .filter(|home| {
                        matches!(
                            home,
                            MirHomeByte::Spill { .. } | MirHomeByte::VirtualZeroPage { .. }
                        )
                    })
                    .collect(),
            },
        );
        let uses = collect_definition_uses(routine, cfg, &result, &transfers);
        Self {
            result,
            transfers,
            uses,
            reachable: cfg.reachable().clone(),
            private_aliases,
            explicit_writes,
        }
    }

    /// Reads lacking a definite private-home definition on every reachable
    /// entry path. Uses the same byte effects and CFG solver as reaching defs;
    /// possible writes cannot initialize scratch, and public ABI homes are not
    /// compiler-private. Reads precede writes within an operation.
    pub(in crate::mir6502) fn undefined_private_reads(&self) -> Vec<(MirSite, MirHomeByte)> {
        let mut reads = Vec::new();
        for block in &self.reachable {
            let Some(mut state) = self.result.in_state(*block).cloned() else {
                continue;
            };
            let transfers = &self.transfers[block];
            for (site, transfer) in transfers
                .ops
                .iter()
                .enumerate()
                .map(|(op_index, transfer)| {
                    (
                        MirSite::Op {
                            block: *block,
                            op_index,
                        },
                        transfer,
                    )
                })
                .chain(std::iter::once((
                    MirSite::Terminator { block: *block },
                    &transfers.terminator,
                )))
            {
                reads.extend(
                    transfer
                        .reads
                        .intersection(&state.possibly_undefined)
                        .map(|home| (site, *home)),
                );
                apply_writes(&mut state, &transfer.writes, site);
                define_private_aliases(&mut state, &transfer.writes, &self.private_aliases);
            }
        }
        reads
    }

    /// Test both directions. Each read must get this store alone, and no
    /// other read (including the terminator) may get the store. Callers
    /// check the operands at each site and physical clobbers separately.
    pub(in crate::mir6502) fn supplies_exactly(
        &self, home: MirHomeByte, store: MirSite, consumers: &[MirSite],
    ) -> bool {
        let definition = MirHomeDefinition { home, store };
        let Some(uses) = self.uses.get(&definition) else { return false; };
        !consumers.is_empty()
            && consumers.len() == uses.len()
            && uses.iter().all(|site| {
                let MirSite::Op { block, op_index } = *site else { return false; };
                if !consumers.contains(site) { return false; }
                // A definite write in this block supersedes every incoming
                // path. Otherwise also rule out a path carrying entry state.
                if let Some(i) = self.transfers[&block].ops[..op_index].iter()
                    .rposition(|t| t.writes.contains(&home))
                {
                    return store == MirSite::Op { block, op_index: i };
                }
                self.result.in_state(block).is_some_and(|state| {
                    !state.possibly_unwritten.contains(&home)
                        && state.definitions(home).eq([definition])
                })
            })
    }

    /// A concrete write reaches this point on every entry path. Unknown
    /// may-writes never establish initialization. This does not prove a value
    /// identity or absence of subsequent observers.
    pub(in crate::mir6502) fn definitely_written_before(&self, home: MirHomeByte, site: MirSite) -> bool {
        if !matches!(home,MirHomeByte::FixedZeroPage(_)) { return false; }
        let MirSite::Op { block, op_index } = site else { return false; };
        let Some(transfers) = self.transfers.get(&block) else { return false; };
        if !self.reachable.contains(&block) || op_index >= transfers.ops.len() { return false; }
        let Some(mut state) = self.result.in_state(block).cloned() else { return false; };
        for (i, transfer) in transfers.ops[..op_index].iter().enumerate() {
            apply_writes(&mut state, &transfer.writes, MirSite::Op { block, op_index: i });
            for home in &self.explicit_writes[&block][i] { state.possibly_unwritten.remove(home); }
        }
        !state.possibly_unwritten.contains(&home)
            && state.definitions.contains_key(&home)
    }

    /// Proves that the exact definition at `store_site` has no use outside the
    /// rewrite window. Reads inside the window are ignored because the rewrite
    /// driver validates that transaction separately.
    #[allow(dead_code)]
    pub(in crate::mir6502) fn definition_dead_after(
        &self,
        home: MirHomeByte,
        store_site: MirSite,
        window_end: MirSite,
    ) -> Result<bool, MirHomeDefinitionError> {
        self.definition_dead_after_observed(home, store_site, window_end, |_| {})
    }

    pub(in crate::mir6502) fn definition_dead_after_observed(
        &self,
        home: MirHomeByte,
        store_site: MirSite,
        window_end: MirSite,
        mut observe_live: impl FnMut(MirSite),
    ) -> Result<bool, MirHomeDefinitionError> {
        let MirSite::Op {
            block,
            op_index: store_index,
        } = store_site
        else {
            return Err(MirHomeDefinitionError::StoreSiteIsNotOperation(store_site));
        };
        let transfers = self
            .transfers
            .get(&block)
            .ok_or(MirHomeDefinitionError::UnknownBlock(block))?;
        if !self.reachable.contains(&block) || self.result.in_state(block).is_none() {
            return Err(MirHomeDefinitionError::UnreachableBlock(block));
        }
        let Some(store_transfer) = transfers.ops.get(store_index) else {
            return Err(MirHomeDefinitionError::OpOutOfBounds {
                block,
                op_index: store_index,
                op_count: transfers.ops.len(),
            });
        };
        if !store_transfer.writes.contains(&home) {
            return Err(MirHomeDefinitionError::HomeNotWrittenAtStore {
                home,
                store: store_site,
            });
        }
        if !valid_window(store_site, window_end, transfers.ops.len()) {
            return Err(MirHomeDefinitionError::InvalidWindow {
                store: store_site,
                end: window_end,
            });
        }

        let definition = MirHomeDefinition {
            home,
            store: store_site,
        };
        Ok(self.uses.get(&definition).is_none_or(|uses| {
            uses.iter().all(|usage| {
                let inside = site_inside_window(*usage, store_site, window_end);
                if !inside {
                    observe_live(*usage);
                }
                inside
            })
        }))
    }
}

/// A virtual pointer may span two separately allocated byte slots. Normalize
/// initialization across their concrete byte aliases once placement exists,
/// without changing the exact logical store identities used by rewrite proofs.
pub(super) fn allocated_private_aliases(
    routine: &MirRoutine,
    homes: impl Iterator<Item = MirHomeByte>,
) -> BTreeMap<MirHomeByte, BTreeSet<MirHomeByte>> {
    let mut bytes = BTreeMap::<u16, BTreeSet<MirHomeByte>>::new();
    for home in homes {
        let MirHomeByte::VirtualZeroPage { slot, offset } = home else {
            continue;
        };
        if let Some(allocation) = routine
            .frame
            .zero_page_allocations
            .iter()
            .find(|allocation| allocation.slot == slot)
        {
            if let Some(address) = u16::from(allocation.start.0)
                .checked_add(offset)
                .filter(|address| *address < 256)
            {
                bytes.entry(address).or_default().insert(home);
            }
        }
    }
    let mut result = BTreeMap::new();
    for (address, aliases) in bytes {
        // Address consumers are resolved to fixed pairs before emission.
        // Their explicit writes still define the allocated private bytes;
        // unknown may-writes and public fixed-home reads remain unchanged.
        result.insert(
            MirHomeByte::FixedZeroPage(crate::mir6502::ir::MirFixedZpSlot(address as u8)),
            aliases.clone(),
        );
        for home in &aliases {
            result.insert(*home, aliases.clone());
        }
    }
    result
}

fn define_private_aliases(
    state: &mut MirHomeDefinitionState,
    writes: &BTreeSet<MirHomeByte>,
    aliases: &BTreeMap<MirHomeByte, BTreeSet<MirHomeByte>>,
) {
    for home in writes {
        if let Some(aliases) = aliases.get(home) {
            for alias in aliases {
                state.possibly_undefined.remove(alias);
            }
        }
    }
}

fn collect_definition_uses(
    routine: &MirRoutine,
    cfg: &MirCfg,
    result: &DataflowResult<MirBlockId, MirHomeDefinitionState>,
    transfers: &BTreeMap<MirBlockId, MirHomeBlockTransfers>,
) -> BTreeMap<MirHomeDefinition, BTreeSet<MirSite>> {
    let mut uses = BTreeMap::<MirHomeDefinition, BTreeSet<MirSite>>::new();
    for block in routine
        .blocks
        .iter()
        .filter(|block| cfg.reachable().contains(&block.id))
    {
        let Some(mut state) = result.in_state(block.id).cloned() else {
            continue;
        };
        let block_transfers = &transfers[&block.id];
        for (op_index, transfer) in block_transfers.ops.iter().enumerate() {
            let site = MirSite::Op {
                block: block.id,
                op_index,
            };
            record_reads(&state, transfer.reads.iter().copied(), site, &mut uses);
            apply_writes(&mut state, &transfer.writes, site);
        }
        let terminator_site = MirSite::Terminator { block: block.id };
        record_reads(
            &state,
            block_transfers.terminator.reads.iter().copied(),
            terminator_site,
            &mut uses,
        );
        if matches!(
            block.terminator,
            MirTerminator::Return | MirTerminator::Exit
        ) {
            record_reads(
                &state,
                routine_return_home_uses(routine).iter(),
                terminator_site,
                &mut uses,
            );
        }
    }
    uses
}

fn record_reads(
    state: &MirHomeDefinitionState,
    reads: impl IntoIterator<Item = MirHomeByte>,
    site: MirSite,
    uses: &mut BTreeMap<MirHomeDefinition, BTreeSet<MirSite>>,
) {
    for home in reads {
        for definition in state.definitions(home) {
            uses.entry(definition).or_default().insert(site);
        }
    }
}

fn apply_writes(state: &mut MirHomeDefinitionState, writes: &BTreeSet<MirHomeByte>, site: MirSite) {
    for home in writes {
        state.define(*home, site);
    }
}

fn valid_window(store: MirSite, end: MirSite, op_count: usize) -> bool {
    let MirSite::Op {
        block,
        op_index: store_index,
    } = store
    else {
        return false;
    };
    match end {
        MirSite::Op {
            block: end_block,
            op_index: end_index,
        } => end_block == block && end_index >= store_index && end_index < op_count,
        MirSite::Terminator { block: end_block } => end_block == block,
        MirSite::BlockEntry { .. } => false,
    }
}

fn site_inside_window(site: MirSite, store: MirSite, end: MirSite) -> bool {
    let MirSite::Op {
        block,
        op_index: store_index,
    } = store
    else {
        return false;
    };
    match (site, end) {
        (
            MirSite::Op {
                block: use_block,
                op_index: use_index,
            },
            MirSite::Op {
                block: end_block,
                op_index: end_index,
            },
        ) => {
            use_block == block
                && end_block == block
                && use_index >= store_index
                && use_index <= end_index
        }
        (
            MirSite::Op {
                block: use_block,
                op_index: use_index,
            },
            MirSite::Terminator { block: end_block },
        ) => use_block == block && end_block == block && use_index >= store_index,
        (MirSite::Terminator { block: use_block }, MirSite::Terminator { block: end_block }) => {
            use_block == block && end_block == block
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::ir::{
        MirAddr, MirBlock, MirDef, MirEdge, MirEffects, MirFixedZpSlot, MirFrame, MirMem,
        MirMemoryEffect, MirOp, MirReg, MirRoutineAbi, MirSpillId, MirValue, MirWidth, RoutineId,
    };

    fn spill(id: u32) -> MirHomeByte {
        MirHomeByte::Spill {
            id: MirSpillId(id),
            offset: 0,
        }
    }

    fn store(id: u32, value: u8) -> MirOp {
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::Spill {
                id: MirSpillId(id),
                offset: 0,
            }),
            src: MirValue::ConstU8(value),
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
            src: MirValue::ConstU8(1),
            width: MirWidth::Byte,
        }
    }

    fn block(id: u32, ops: Vec<MirOp>, terminator: MirTerminator) -> MirBlock {
        MirBlock {
            id: MirBlockId(id),
            label: format!("b{id}"),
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
            name: "definitions".to_string(),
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

    fn analyze(routine: &MirRoutine) -> MirHomeDefinitions {
        let cfg = MirCfg::from_routine(routine).unwrap();
        let full = MirHomeDefinitions::analyze(routine, &cfg);
        assert_eq!(
            super::super::private_reads::undefined_private_reads(routine, &cfg),
            full.undefined_private_reads()
        );
        full
    }

    fn op(block: u32, op_index: usize) -> MirSite {
        MirSite::Op {
            block: MirBlockId(block),
            op_index,
        }
    }

    #[test]
    fn attributes_a_read_only_to_the_definition_that_reaches_it() {
        let routine = routine(vec![block(
            0,
            vec![store(0, 1), store(0, 2), load(0)],
            MirTerminator::Return,
        )]);
        let definitions = analyze(&routine);

        assert_eq!(
            definitions.definition_dead_after(spill(0), op(0, 0), op(0, 0)),
            Ok(true)
        );
        assert_eq!(
            definitions.definition_dead_after(spill(0), op(0, 1), op(0, 1)),
            Ok(false)
        );
    }

    #[test]
    fn joins_reaching_definitions_across_cfg_edges() {
        let routine = routine(vec![
            block(
                0,
                Vec::new(),
                MirTerminator::Branch {
                    cond: crate::mir6502::ir::MirCond::BoolValue(MirValue::ConstU8(1)),
                    then_edge: MirEdge::plain(MirBlockId(1)),
                    else_edge: MirEdge::plain(MirBlockId(2)),
                },
            ),
            block(
                1,
                vec![store(0, 1)],
                MirTerminator::Jump(MirEdge::plain(MirBlockId(3))),
            ),
            block(
                2,
                vec![store(0, 2)],
                MirTerminator::Jump(MirEdge::plain(MirBlockId(3))),
            ),
            block(3, vec![load(0)], MirTerminator::Return),
        ]);
        let definitions = analyze(&routine);

        assert_eq!(
            definitions.definition_dead_after(spill(0), op(1, 0), op(1, 0)),
            Ok(false)
        );
        assert_eq!(
            definitions.definition_dead_after(spill(0), op(2, 0), op(2, 0)),
            Ok(false)
        );
    }

    #[test]
    fn follows_a_definition_through_a_loop_backedge() {
        let routine = routine(vec![block(
            0,
            vec![load(0), store(0, 1)],
            MirTerminator::Jump(MirEdge::plain(MirBlockId(0))),
        )]);
        let definitions = analyze(&routine);

        assert_eq!(
            definitions.definition_dead_after(spill(0), op(0, 1), op(0, 1)),
            Ok(false)
        );
    }

    #[test]
    fn ignores_window_local_reads_but_not_later_reads() {
        let routine = routine(vec![block(
            0,
            vec![store(0, 1), load(0), load(0)],
            MirTerminator::Return,
        )]);
        let definitions = analyze(&routine);

        assert_eq!(
            definitions.definition_dead_after(spill(0), op(0, 0), op(0, 1)),
            Ok(false)
        );
        assert_eq!(
            definitions.definition_dead_after(spill(0), op(0, 0), op(0, 2)),
            Ok(true)
        );
    }

    #[test]
    fn finite_may_writes_preserve_old_liveness_and_reaching_definitions() {
        use crate::mir6502::analysis::home_liveness::MirHomeLiveness;
        use crate::mir6502::ir::{
            MirCallAbi, MirCallTarget, MirMachineBlockId, MirMemoryRegion, MirMemoryRegionKind,
            MirResultHome, MirRuntimeHelper,
        };
        let slot = MirFixedZpSlot(0xe4);
        let home = MirHomeByte::FixedZeroPage(slot);
        let effects = MirEffects {
            memory_writes: MirMemoryEffect::Regions(vec![MirMemoryRegion {
                kind: MirMemoryRegionKind::ZeroPage,
                offset: 0xe4,
                size: 1,
            }]),
            ..MirEffects::default()
        };
        let helper = |result| MirOp::RuntimeHelper {
            factor: None,
            helper: MirRuntimeHelper::Mul,
            args: vec![],
            result,
            additional_results: vec![],
            effects: effects.clone(),
        };
        let call = MirOp::Call {
            target: MirCallTarget::Routine(RoutineId(1)),
            abi: MirCallAbi {
                library: None,
                params: vec![],
                result: None,
                additional_results: vec![],
                clobbers: Default::default(),
                preserves: Default::default(),
            },
            args: vec![],
            result: None,
            additional_results: vec![],
            effects: effects.clone(),
        };
        for (writer, definite) in [
            (call, false),
            (
                MirOp::MachineBlock {
                    id: MirMachineBlockId(0),
                    effects: effects.clone(),
                },
                false,
            ),
            (
                MirOp::SArgsCapture {
                    generated: None,
                    first_param: crate::nir::ParamId(0),
                    byte_count: 2,
                    effects: effects.clone(),
                },
                false,
            ),
            (
                MirOp::Barrier {
                    effects: effects.clone(),
                },
                false,
            ),
            (
                MirOp::Barrier {
                    effects: MirEffects {
                        memory_writes: MirMemoryEffect::Unknown,
                        ..MirEffects::default()
                    },
                },
                false,
            ),
            (helper(None), false),
            (helper(Some(MirResultHome::FixedZeroPage(slot))), true),
            (store_fixed(slot.0), true),
        ] {
            let r = routine(vec![block(
                0,
                vec![
                    store_fixed(slot.0),
                    writer.clone(),
                    MirOp::Load {
                        dst: MirDef::Reg(MirReg::A),
                        src: MirAddr::Direct(MirMem::FixedZeroPage(slot)),
                        width: MirWidth::Byte,
                    },
                ],
                MirTerminator::Return,
            )]);
            let cfg = MirCfg::from_routine(&r).unwrap();
            let live = MirHomeLiveness::analyze(&r, &cfg);
            assert_eq!(live.live_after(home, op(0, 0)), Ok(!definite), "{writer:?}");
            assert_eq!(
                analyze(&r).definition_dead_after(home, op(0, 0), op(0, 0)),
                Ok(definite),
                "{writer:?}"
            );
        }
    }

    #[test]
    fn finite_may_write_does_not_initialize_an_allocated_private_alias() {
        use crate::mir6502::ir::{MirMemoryRegion, MirMemoryRegionKind, MirZpAllocation, MirZpSlot};
        let slot = MirZpSlot(0);
        for (writer, initialized) in [
            (
                MirOp::Barrier {
                    effects: MirEffects {
                        memory_writes: MirMemoryEffect::Regions(vec![MirMemoryRegion {
                            kind: MirMemoryRegionKind::ZeroPage,
                            offset: 0xe4,
                            size: 1,
                        }]),
                        ..MirEffects::default()
                    },
                },
                false,
            ),
            (store_fixed(0xe4), true),
        ] {
            let mut r = routine(vec![block(
                0,
                vec![
                    writer,
                    MirOp::Load {
                        dst: MirDef::Reg(MirReg::A),
                        src: MirAddr::Direct(MirMem::ZeroPage(slot)),
                        width: MirWidth::Byte,
                    },
                ],
                MirTerminator::Return,
            )]);
            r.frame.virtual_zero_page.push(slot);
            r.frame.zero_page_allocations.push(MirZpAllocation {
                slot,
                start: MirFixedZpSlot(0xe4),
                size: 1,
            });
            let expected = if initialized {
                vec![]
            } else {
                vec![(op(0, 1), MirHomeByte::VirtualZeroPage { slot, offset: 0 })]
            };
            assert_eq!(analyze(&r).undefined_private_reads(), expected);
        }
    }

    #[test]
    fn opaque_reads_observe_fixed_homes_but_not_private_definitions() {
        let routine = routine(vec![block(
            0,
            vec![
                store(0, 1),
                MirOp::Barrier {
                    effects: MirEffects {
                        memory_writes: MirMemoryEffect::Unknown,
                        ..MirEffects::default()
                    },
                },
                load(0),
                store(1, 2),
                store_fixed(0xAC),
                MirOp::Barrier {
                    effects: MirEffects {
                        memory_reads: MirMemoryEffect::Unknown,
                        ..MirEffects::default()
                    },
                },
            ],
            MirTerminator::Return,
        )]);
        let definitions = analyze(&routine);

        assert_eq!(
            definitions.definition_dead_after(spill(0), op(0, 0), op(0, 0)),
            Ok(false)
        );
        assert_eq!(
            definitions.definition_dead_after(spill(1), op(0, 3), op(0, 3)),
            Ok(true)
        );
        assert_eq!(
            definitions.definition_dead_after(
                MirHomeByte::FixedZeroPage(MirFixedZpSlot(0xAC)),
                op(0, 4),
                op(0, 4),
            ),
            Ok(false)
        );
    }

    #[test]
    fn posthome_call_arguments_keep_overlapping_scratch_definitions_live() {
        use crate::mir6502::ir::{MirArgHome, MirCallAbi, MirCallArg, MirCallTarget};
        let fixed = |slot| MirArgHome::FixedZeroPage(MirFixedZpSlot(slot));
        for homes in [
            vec![(fixed(0xAC), MirWidth::Byte), (fixed(0xAD), MirWidth::Byte)],
            vec![(MirArgHome::BytePair { lo: Box::new(fixed(0xAC)), hi: Box::new(fixed(0xAD)) }, MirWidth::Word)],
            vec![(fixed(0xAC), MirWidth::Word)],
            vec![(MirArgHome::Absolute(0xAC), MirWidth::Word)],
            vec![(MirArgHome::BytePair { lo: Box::new(MirArgHome::Absolute(0xAC)), hi: Box::new(MirArgHome::Absolute(0xAD)) }, MirWidth::Word)],
        ] {
            let call = MirOp::Call {
                target: MirCallTarget::Routine(RoutineId(1)),
                abi: MirCallAbi { library: None, params: homes.iter().map(|(h, _)| h.clone()).collect(),
                    result: None, additional_results: vec![], clobbers: Default::default(), preserves: Default::default() },
                args: homes.into_iter().map(|(home, width)| MirCallArg {
                    home, width, value: if width == MirWidth::Byte { MirValue::ConstU8(0) } else { MirValue::ConstU16(0) },
                }).collect(),
                result: None, additional_results: vec![], effects: MirEffects::default(),
            };
            let routine = routine(vec![block(0, vec![store_fixed(0xAC), store_fixed(0xAD),
                store_fixed(0xAE), call, store_fixed(0xAC), store_fixed(0xAD)], MirTerminator::Return)]);
            let definitions = analyze(&routine);
            for (index, slot, dead) in [(0, 0xAC, false), (1, 0xAD, false), (2, 0xAE, true),
                (4, 0xAC, true), (5, 0xAD, true)] {
                assert_eq!(definitions.definition_dead_after(
                    MirHomeByte::FixedZeroPage(MirFixedZpSlot(slot)), op(0, index), op(0, index)), Ok(dead));
            }
        }
    }

    #[test]
    fn action_return_boundary_observes_public_return_slot_definitions() {
        let routine = routine(vec![block(
            0,
            vec![store_fixed(0xA0), store_fixed(0xA2)],
            MirTerminator::Return,
        )]);
        let definitions = analyze(&routine);

        assert_eq!(
            definitions.definition_dead_after(
                MirHomeByte::FixedZeroPage(MirFixedZpSlot(0xA0)),
                op(0, 0),
                op(0, 0),
            ),
            Ok(false)
        );
        assert_eq!(
            definitions.definition_dead_after(
                MirHomeByte::FixedZeroPage(MirFixedZpSlot(0xA2)),
                op(0, 1),
                op(0, 1),
            ),
            Ok(true)
        );
    }

    #[test]
    fn rejects_invalid_definition_queries() {
        let routine = routine(vec![block(0, vec![store(0, 1)], MirTerminator::Return)]);
        let definitions = analyze(&routine);
        assert!(matches!(
            definitions.definition_dead_after(
                spill(0),
                MirSite::BlockEntry {
                    block: MirBlockId(0)
                },
                op(0, 0),
            ),
            Err(MirHomeDefinitionError::StoreSiteIsNotOperation(_))
        ));
        assert!(matches!(
            definitions.definition_dead_after(spill(1), op(0, 0), op(0, 0)),
            Err(MirHomeDefinitionError::HomeNotWrittenAtStore { .. })
        ));
        assert!(matches!(
            definitions.definition_dead_after(spill(0), op(0, 0), op(1, 0)),
            Err(MirHomeDefinitionError::InvalidWindow { .. })
        ));
    }

    #[test]
    fn private_reads_keep_repeated_sites_in_block_order_across_a_loop() {
        use crate::mir6502::ir::{MirCond, MirTempId};
        let edge = |id| MirEdge::plain(MirBlockId(id));
        let r = routine(vec![
            block(
                9,
                vec![load(1)],
                MirTerminator::Branch {
                    cond: MirCond::BoolValue(MirValue::ConstU8(1)),
                    then_edge: edge(7),
                    else_edge: edge(3),
                },
            ),
            block(
                7,
                vec![store(0, 1), load(0), load(1)],
                MirTerminator::Jump(edge(3)),
            ),
            block(5, vec![load(1)], MirTerminator::Return), // Unreachable.
            block(
                3,
                vec![load(0), load(0)],
                MirTerminator::Branch {
                    cond: MirCond::BoolValue(MirValue::Def(MirDef::VTemp(MirTempId(0)))),
                    then_edge: edge(7),
                    else_edge: edge(8),
                },
            ),
            block(8, vec![], MirTerminator::Return),
        ]);
        assert_eq!(
            analyze(&r).undefined_private_reads(),
            vec![
                (op(3, 0), spill(0)),
                (op(3, 1), spill(0)),
                (
                    MirSite::Terminator {
                        block: MirBlockId(3)
                    },
                    spill(0)
                ),
                (op(7, 2), spill(1)),
                (op(9, 0), spill(1)),
            ]
        );
    }

    #[test]
    fn private_reads_require_the_allocated_byte_on_every_predecessor() {
        use crate::mir6502::ir::{MirCond, MirZpAllocation, MirZpSlot};
        let slot = MirZpSlot(0);
        let join = MirTerminator::Jump(MirEdge::plain(MirBlockId(3)));
        for other in [0xe4, 0xe5] {
            let mut r = routine(vec![
                block(
                    0,
                    vec![],
                    MirTerminator::Branch {
                        cond: MirCond::BoolValue(MirValue::ConstU8(1)),
                        then_edge: MirEdge::plain(MirBlockId(1)),
                        else_edge: MirEdge::plain(MirBlockId(2)),
                    },
                ),
                block(1, vec![store_fixed(0xe4)], join.clone()),
                block(2, vec![store_fixed(other)], join.clone()),
                block(
                    3,
                    vec![MirOp::Load {
                        dst: MirDef::Reg(MirReg::A),
                        src: MirAddr::Direct(MirMem::ZeroPage(slot)),
                        width: MirWidth::Byte,
                    }],
                    MirTerminator::Return,
                ),
            ]);
            r.frame.virtual_zero_page.push(slot);
            r.frame.zero_page_allocations.push(MirZpAllocation {
                slot,
                start: MirFixedZpSlot(0xe4),
                size: 1,
            });
            let missing = analyze(&r).undefined_private_reads();
            if other == 0xe4 {
                assert!(missing.is_empty());
            } else {
                assert_eq!(
                    missing,
                    [(op(3, 0), MirHomeByte::VirtualZeroPage { slot, offset: 0 })]
                );
            }
        }
    }
}
