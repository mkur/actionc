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

/// Immutable, generation-scoped fact bundle for post-home rewrites.
/// Validate the CFG on construction. Compute each dataflow result only
/// when discovery or validation first needs it in this snapshot.
#[derive(Debug)]
pub(in crate::mir6502) struct PostHomeAnalysisSnapshot<'a> {
    source: &'a MirRoutine,
    routine: MirRoutineSnapshot<'a>,
    home_definitions: OnceCell<MirHomeDefinitions>,
    home_liveness: OnceCell<MirHomeLiveness>,
    known_callees: Option<&'a MirKnownCalleeSummaries>,
    memory_map: Option<&'a MirMachineMemoryMap>,
    machine_liveness: OnceCell<MirMachineLiveness>,
    machine_values: OnceCell<MirMachineValueAvailability>,
    param_availability: OnceCell<MirParamRegisterAvailability>,
}

impl<'a> PostHomeAnalysisSnapshot<'a> {
    pub(in crate::mir6502) fn new(
        routine: &'a MirRoutine,
        generation: MirRoutineGeneration,
    ) -> Result<Self, Vec<MirCfgError>> {
        Ok(Self {
            source: routine,
            routine: MirRoutineSnapshot::new(routine, generation)?,
            known_callees: None,
            memory_map: None,
            home_definitions: OnceCell::new(),
            home_liveness: OnceCell::new(),
            machine_liveness: OnceCell::new(),
            machine_values: OnceCell::new(),
            param_availability: OnceCell::new(),
        })
    }

    pub(in crate::mir6502) fn new_with_known_callees(
        routine: &'a MirRoutine,
        generation: MirRoutineGeneration,
        known_callees: &'a MirKnownCalleeSummaries,
    ) -> Result<Self, Vec<MirCfgError>> {
        Ok(Self {
            known_callees: Some(known_callees),
            ..Self::new(routine, generation)?
        })
    }

    pub(in crate::mir6502) fn new_with_known_callees_and_memory_map(
        routine: &'a MirRoutine,
        generation: MirRoutineGeneration,
        known_callees: &'a MirKnownCalleeSummaries,
        memory_map: &'a MirMachineMemoryMap,
    ) -> Result<Self, Vec<MirCfgError>> {
        Ok(Self {
            memory_map: Some(memory_map),
            ..Self::new_with_known_callees(routine, generation, known_callees)?
        })
    }

    pub(in crate::mir6502) fn routine(&self) -> &MirRoutineSnapshot<'a> {
        &self.routine
    }

    fn calls(&self, id: RoutineId) -> bool {
        self.source.blocks.iter().flat_map(|b| &b.ops).any(|op| {
            matches!(op, MirOp::Call { target: MirCallTarget::Routine(target), .. } if *target == id)
        })
    }

    pub(in crate::mir6502) fn scalar_entry_ignores_flags(&self, id: RoutineId) -> bool {
        self.known_callees
            .is_some_and(|k| k.scalar_entry_ignores_flags(id))
            && self.calls(id)
    }

    pub(in crate::mir6502) fn entry_flag_fact(
        &self,
        id: RoutineId,
    ) -> Option<&super::entry_flags::MirCalleeEntryFlagFact> {
        self.known_callees?
            .entry_flag_fact(id)
            .filter(|_| self.calls(id))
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
        self.machine_liveness
            .get_or_init(|| match self.known_callees {
                Some(known) => {
                    MirMachineLiveness::analyze_with_known_callees(self.source, self.cfg(), known)
                }
                None => MirMachineLiveness::analyze(self.source, self.cfg()),
            })
    }

    pub(in crate::mir6502) fn machine_values(&self) -> &MirMachineValueAvailability {
        self.machine_values
            .get_or_init(|| match (self.known_callees, self.memory_map) {
                (Some(known), Some(map)) => {
                    MirMachineValueAvailability::analyze_with_known_callees_and_memory_map(
                        self.source,
                        self.cfg(),
                        known,
                        map,
                    )
                }
                (Some(known), None) => MirMachineValueAvailability::analyze_with_known_callees(
                    self.source,
                    self.cfg(),
                    known,
                ),
                (None, _) => MirMachineValueAvailability::analyze(self.source, self.cfg()),
            })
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
    fn home_queries_follow_the_snapshot_in_either_order_after_rollback() {
        let base = routine();
        let generation = MirRoutineGeneration::initial();
        let first = PostHomeAnalysisSnapshot::new(&base, generation).unwrap();
        assert!(first.home_liveness.get().is_none());
        assert!(first.home_definitions.get().is_none());
        for slot in [0x90, 0x92] {
            let mut sibling = base.clone();
            sibling.blocks[0].ops.push(MirOp::Store {
                dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(slot))),
                src: MirValue::ConstU8(1),
                width: MirWidth::Byte,
            });
            let trial = PostHomeAnalysisSnapshot::new(&sibling, generation).unwrap();
            let live = MirHomeLiveness::analyze(&sibling, trial.cfg());
            let defs = MirHomeDefinitions::analyze(&sibling, trial.cfg());
            assert_eq!(trial.home_liveness(), &live);
            assert!(trial.home_definitions.get().is_none());
            assert_eq!(trial.home_definitions(), &defs);
            assert_ne!(first.home_definitions(), &defs);
            assert_ne!(first.home_liveness(), &live);
        }
        let restored = PostHomeAnalysisSnapshot::new(&base, generation).unwrap();
        assert_eq!(first.home_definitions(), restored.home_definitions());
        assert_eq!(first.home_liveness(), restored.home_liveness());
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
        assert!(snapshot.machine_liveness.get().is_none());
        assert!(snapshot.machine_values.get().is_none());
        assert_eq!(
            snapshot.machine_liveness(),
            &MirMachineLiveness::analyze(&r, snapshot.cfg())
        );
        assert!(snapshot.machine_values.get().is_none());
        assert_eq!(
            snapshot.machine_values(),
            &MirMachineValueAvailability::analyze(&r, snapshot.cfg())
        );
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
