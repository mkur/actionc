#![allow(dead_code)] // Matchers migrate to this snapshot in Slice 8.

use crate::mir6502::analysis::cfg::{MirCfg, MirCfgError};
use crate::mir6502::analysis::home_definitions::MirHomeDefinitions;
use crate::mir6502::analysis::home_liveness::MirHomeLiveness;
use crate::mir6502::analysis::known_callees::MirKnownCalleeSummaries;
use crate::mir6502::analysis::machine_liveness::MirMachineLiveness;
use crate::mir6502::analysis::machine_values::{MirMachineMemoryMap, MirMachineValueAvailability};
use crate::mir6502::analysis::param_availability::MirParamRegisterAvailability;
use crate::mir6502::analysis::sites::{MirRoutineGeneration, MirRoutineSnapshot};
use crate::mir6502::ir::{MirCallTarget, MirOp, MirRoutine, RoutineId};
use std::cell::OnceCell;
use std::collections::BTreeSet;

/// Immutable, generation-scoped fact bundle for post-home rewrites.
/// Validate the CFG on construction. Compute each dataflow result only
/// when discovery or validation first needs it in this snapshot.
#[derive(Debug)]
pub(in crate::mir6502) struct PostHomeAnalysisSnapshot<'a> {
    source: &'a MirRoutine,
    routine: MirRoutineSnapshot<'a>,
    home_definitions: OnceCell<MirHomeDefinitions>,
    home_liveness: OnceCell<MirHomeLiveness>,
    machine_liveness: MirMachineLiveness,
    machine_values: MirMachineValueAvailability,
    param_availability: OnceCell<MirParamRegisterAvailability>,
    scalar_entries_ignoring_flags: BTreeSet<RoutineId>,
    entry_flags: std::collections::BTreeMap<RoutineId, super::entry_flags::MirCalleeEntryFlagFact>,
}

impl<'a> PostHomeAnalysisSnapshot<'a> {
    pub(in crate::mir6502) fn new(
        routine: &'a MirRoutine,
        generation: MirRoutineGeneration,
    ) -> Result<Self, Vec<MirCfgError>> {
        Self::new_with_known_callees(routine, generation, &MirKnownCalleeSummaries::default())
    }

    pub(in crate::mir6502) fn new_with_known_callees(
        routine: &'a MirRoutine,
        generation: MirRoutineGeneration,
        known_callees: &MirKnownCalleeSummaries,
    ) -> Result<Self, Vec<MirCfgError>> {
        Self::new_with_known_callees_and_memory_map(
            routine,
            generation,
            known_callees,
            &MirMachineMemoryMap::default(),
        )
    }

    pub(in crate::mir6502) fn new_with_known_callees_and_memory_map(
        routine: &'a MirRoutine,
        generation: MirRoutineGeneration,
        known_callees: &MirKnownCalleeSummaries,
        memory_map: &MirMachineMemoryMap,
    ) -> Result<Self, Vec<MirCfgError>> {
        let routine_snapshot = MirRoutineSnapshot::new(routine, generation)?;
        let cfg = routine_snapshot.cfg();
        Ok(Self {
            source: routine,
            entry_flags: routine
                .blocks
                .iter()
                .flat_map(|b| &b.ops)
                .filter_map(|op| match op {
                    MirOp::Call {
                        target: MirCallTarget::Routine(id),
                        ..
                    } => known_callees
                        .entry_flag_fact(*id)
                        .cloned()
                        .map(|f| (*id, f)),
                    _ => None,
                })
                .collect(),
            scalar_entries_ignoring_flags: routine
                .blocks
                .iter()
                .flat_map(|b| &b.ops)
                .filter_map(|o| match o {
                    MirOp::Call {
                        target: MirCallTarget::Routine(id),
                        ..
                    } if known_callees.scalar_entry_ignores_flags(*id) => Some(*id),
                    _ => None,
                })
                .collect(),
            home_definitions: OnceCell::new(),
            home_liveness: OnceCell::new(),
            machine_liveness: MirMachineLiveness::analyze_with_known_callees(
                routine,
                cfg,
                known_callees,
            ),
            machine_values: MirMachineValueAvailability::analyze_with_known_callees_and_memory_map(
                routine,
                cfg,
                known_callees,
                memory_map,
            ),
            param_availability: OnceCell::new(),
            routine: routine_snapshot,
        })
    }

    pub(in crate::mir6502) fn routine(&self) -> &MirRoutineSnapshot<'a> {
        &self.routine
    }

    pub(in crate::mir6502) fn scalar_entry_ignores_flags(&self, id: RoutineId) -> bool {
        self.scalar_entries_ignoring_flags.contains(&id)
    }

    pub(in crate::mir6502) fn entry_flag_fact(
        &self,
        id: RoutineId,
    ) -> Option<&super::entry_flags::MirCalleeEntryFlagFact> {
        self.entry_flags.get(&id)
    }

    pub(in crate::mir6502) fn source(&self) -> &MirRoutine {
        self.source
    }

    pub(in crate::mir6502) fn cfg(&self) -> &MirCfg {
        self.routine.cfg()
    }

    pub(in crate::mir6502) fn home_liveness(&self) -> &MirHomeLiveness {
        self.home_liveness
            .get_or_init(|| MirHomeLiveness::analyze(self.source, self.cfg()))
    }

    pub(in crate::mir6502) fn home_definitions(&self) -> &MirHomeDefinitions {
        self.home_definitions
            .get_or_init(|| MirHomeDefinitions::analyze(self.source, self.cfg()))
    }

    pub(in crate::mir6502) fn machine_liveness(&self) -> &MirMachineLiveness {
        &self.machine_liveness
    }

    pub(in crate::mir6502) fn machine_values(&self) -> &MirMachineValueAvailability {
        &self.machine_values
    }

    pub(in crate::mir6502) fn param_availability(&self) -> &MirParamRegisterAvailability {
        self.param_availability
            .get_or_init(|| MirParamRegisterAvailability::analyze(self.source, self.cfg()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::ir::*;

    fn routine() -> MirRoutine {
        MirRoutine {
            id: RoutineId(0),
            name: "test".into(),
            abi: MirRoutineAbi::Action,
            direct_result_abi: None,
            scalar_signature: None,
            inline: Default::default(),
            frame: MirFrame::default(),
            temps: Vec::new(),
            effects: Default::default(),
            blocks: vec![MirBlock {
                id: MirBlockId(0),
                label: "entry".into(),
                params: vec![],
                ops: vec![],
                terminator: MirTerminator::Return,
            }],
        }
    }

    #[test]
    fn posthome_builds_only_requested_facts_for_this_generation() {
        let mut r = routine();
        let generation = MirRoutineGeneration::initial();
        let snapshot = PostHomeAnalysisSnapshot::new(&r, generation).unwrap();
        assert!(snapshot.home_definitions.get().is_none());
        assert_eq!(
            snapshot.home_definitions(),
            &MirHomeDefinitions::analyze(&r, snapshot.cfg())
        );
        assert!(snapshot.home_definitions.get().is_some());
        assert!(snapshot.home_liveness.get().is_none());
        assert!(snapshot.param_availability.get().is_none());
        assert_eq!(
            snapshot.home_liveness(),
            &MirHomeLiveness::analyze(&r, snapshot.cfg())
        );
        assert_eq!(
            snapshot.param_availability(),
            &MirParamRegisterAvailability::analyze(&r, snapshot.cfg())
        );
        assert!(std::ptr::eq(
            snapshot.home_definitions(),
            snapshot.home_definitions()
        ));
        drop(snapshot);

        r.blocks[0].ops.push(MirOp::Store {
            dst: MirAddr::Direct(MirMem::Absolute(0x600)),
            src: MirValue::ConstU8(1),
            width: MirWidth::Byte,
        });
        let after = PostHomeAnalysisSnapshot::new(&r, generation).unwrap();
        assert!(after.home_definitions.get().is_none());
        assert_eq!(
            after.home_definitions(),
            &MirHomeDefinitions::analyze(&r, after.cfg())
        );
        drop(after);

        r.blocks.push(r.blocks[0].clone());
        assert!(PostHomeAnalysisSnapshot::new(&r, generation).is_err());
    }
}
