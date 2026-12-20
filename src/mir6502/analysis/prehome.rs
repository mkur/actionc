#![allow(dead_code)] // Matchers migrate to this snapshot in later slices.

use crate::mir6502::analysis::cfg::{MirCfg, MirCfgError};
use crate::mir6502::analysis::dominance::MirDominance;
use crate::mir6502::analysis::home_liveness::MirHomeLiveness;
use crate::mir6502::analysis::machine_liveness::MirMachineLiveness;
use crate::mir6502::analysis::param_availability::MirParamRegisterAvailability;
use crate::mir6502::analysis::reaching_defs::MirReachingDefinitions;
use crate::mir6502::analysis::sites::{MirRoutineGeneration, MirRoutineSnapshot};
use crate::mir6502::analysis::temp_liveness::MirTempLiveness;
use crate::mir6502::analysis::use_def::MirTempUseDefIndex;
use crate::mir6502::ir::MirRoutine;
use std::cell::OnceCell;

/// Immutable, generation-scoped fact bundle for pre-home rewrites.
#[derive(Debug)]
pub(in crate::mir6502) struct PreHomeAnalysisSnapshot<'a> {
    source: &'a MirRoutine,
    routine: MirRoutineSnapshot<'a>,
    machine_liveness: OnceCell<MirMachineLiveness>,
    use_def: MirTempUseDefIndex,
    reaching_definitions: OnceCell<MirReachingDefinitions>,
    temp_liveness: OnceCell<MirTempLiveness>,
    home_liveness: OnceCell<MirHomeLiveness>,
    param_availability: MirParamRegisterAvailability,
    dominance: MirDominance,
}

impl<'a> PreHomeAnalysisSnapshot<'a> {
    pub(in crate::mir6502) fn new(
        routine: &'a MirRoutine,
        generation: MirRoutineGeneration,
    ) -> Result<Self, Vec<MirCfgError>> {
        let routine_snapshot = MirRoutineSnapshot::new(routine, generation)?;
        let cfg = routine_snapshot.cfg();
        Ok(Self {
            source: routine,
            machine_liveness: OnceCell::new(),
            use_def: MirTempUseDefIndex::from_routine(routine),
            reaching_definitions: OnceCell::new(),
            temp_liveness: OnceCell::new(),
            home_liveness: OnceCell::new(),
            param_availability: MirParamRegisterAvailability::analyze(routine, cfg),
            dominance: MirDominance::from_cfg(cfg),
            routine: routine_snapshot,
        })
    }

    pub(in crate::mir6502) fn routine(&self) -> &MirRoutineSnapshot<'a> {
        &self.routine
    }

    pub(in crate::mir6502) fn cfg(&self) -> &MirCfg {
        self.routine.cfg()
    }

    pub(in crate::mir6502) fn use_def(&self) -> &MirTempUseDefIndex {
        &self.use_def
    }

    pub(in crate::mir6502) fn machine_liveness(&self) -> &MirMachineLiveness {
        self.machine_liveness
            .get_or_init(|| MirMachineLiveness::analyze(self.source, self.cfg()))
    }

    pub(in crate::mir6502) fn reaching_definitions(&self) -> &MirReachingDefinitions {
        self.reaching_definitions
            .get_or_init(|| MirReachingDefinitions::analyze(self.source, self.cfg()))
    }

    pub(in crate::mir6502) fn temp_liveness(&self) -> &MirTempLiveness {
        self.temp_liveness
            .get_or_init(|| MirTempLiveness::analyze(self.source, self.cfg()))
    }

    pub(in crate::mir6502) fn home_liveness(&self) -> &MirHomeLiveness {
        self.home_liveness
            .get_or_init(|| MirHomeLiveness::analyze(self.source, self.cfg()))
    }

    pub(in crate::mir6502) fn dominance(&self) -> &MirDominance {
        &self.dominance
    }

    pub(in crate::mir6502) fn param_availability(&self) -> &MirParamRegisterAvailability {
        &self.param_availability
    }
}

#[cfg(test)]
#[path = "prehome_tests.rs"]
mod tests;
