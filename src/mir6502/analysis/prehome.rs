#![allow(dead_code)] // Matchers migrate to this snapshot in later slices.

use crate::mir6502::analysis::cfg::{MirCfg, MirCfgError};
use crate::mir6502::analysis::dominance::MirDominance;
use crate::mir6502::analysis::home_liveness::MirHomeLiveness;
use crate::mir6502::analysis::machine_liveness::MirMachineLiveness;
use crate::mir6502::analysis::param_availability::MirParamRegisterAvailability;
use crate::mir6502::analysis::reaching_defs::{MirReachingDefinitionError, MirReachingDefinitions};
use crate::mir6502::analysis::sites::{MirRoutineGeneration, MirRoutineSnapshot, MirSite};
use crate::mir6502::analysis::temp_liveness::MirTempLiveness;
use crate::mir6502::analysis::use_def::{MirDefSite, MirTempLane, MirTempUseDefIndex, MirUseSite};
use crate::mir6502::ir::MirRoutine;
use std::cell::OnceCell;
use std::collections::BTreeSet;

/// Validate the CFG when the snapshot is created. Each analysis is computed
/// on first use and belongs only to this borrowed routine and generation.
#[derive(Debug)]
pub(in crate::mir6502) struct PreHomeAnalysisSnapshot<'a> {
    source: &'a MirRoutine,
    routine: MirRoutineSnapshot<'a>,
    machine_liveness: OnceCell<MirMachineLiveness>,
    use_def: OnceCell<MirTempUseDefIndex>,
    reaching_definitions: OnceCell<MirReachingDefinitions>,
    temp_liveness: OnceCell<MirTempLiveness>,
    home_liveness: OnceCell<MirHomeLiveness>,
    param_availability: OnceCell<MirParamRegisterAvailability>,
    dominance: OnceCell<MirDominance>,
}

impl<'a> PreHomeAnalysisSnapshot<'a> {
    pub(in crate::mir6502) fn new(
        routine: &'a MirRoutine,
        generation: MirRoutineGeneration,
    ) -> Result<Self, Vec<MirCfgError>> {
        let routine_snapshot = MirRoutineSnapshot::new(routine, generation)?;
        Ok(Self {
            source: routine,
            machine_liveness: OnceCell::new(),
            use_def: OnceCell::new(),
            reaching_definitions: OnceCell::new(),
            temp_liveness: OnceCell::new(),
            home_liveness: OnceCell::new(),
            param_availability: OnceCell::new(),
            dominance: OnceCell::new(),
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
        self.use_def
            .get_or_init(|| MirTempUseDefIndex::from_routine(self.source))
    }

    pub(in crate::mir6502) fn machine_liveness(&self) -> &MirMachineLiveness {
        self.machine_liveness
            .get_or_init(|| MirMachineLiveness::analyze(self.source, self.cfg()))
    }

    pub(in crate::mir6502) fn reaching_definitions(&self) -> &MirReachingDefinitions {
        self.reaching_definitions.get_or_init(|| {
            #[cfg(test)]
            study::SOLVES.update(|n| n + 1);
            MirReachingDefinitions::analyze(self.source, self.cfg())
        })
    }

    pub(in crate::mir6502) fn definitions_reaching_site(
        &self,
        site: MirSite,
        lane: MirTempLane,
    ) -> Result<BTreeSet<MirDefSite>, MirReachingDefinitionError> {
        let local_first = matches!(option_env!("ACTIONC_LOCAL_REACHING"), None | Some("local"));
        #[cfg(test)]
        let local_first = study::query(local_first);
        if local_first
            && let Some(def) =
                super::reaching_defs::local_definition(self.source, self.cfg(), site, lane)
        {
            #[cfg(test)]
            if study::compare_hit() {
                let reference = self
                    .reaching_definitions()
                    .definitions_reaching_site(site, lane);
                assert_eq!(
                    reference,
                    Ok(BTreeSet::from([def])),
                    "at {site:?} in {}",
                    self.source.name
                );
                return reference;
            }
            return Ok(BTreeSet::from([def]));
        }
        self.reaching_definitions()
            .definitions_reaching_site(site, lane)
    }

    pub(in crate::mir6502) fn definition_reaches_use(
        &self,
        definition: MirDefSite,
        usage: MirUseSite,
    ) -> Result<bool, MirReachingDefinitionError> {
        if !usage.requirement.requires(definition.lane) {
            return Ok(false);
        }
        Ok(self
            .definitions_reaching_site(usage.site, definition.lane)?
            .contains(&definition))
    }

    pub(in crate::mir6502) fn value_available_at(
        &self,
        definition: MirDefSite,
        site: MirSite,
    ) -> Result<bool, MirReachingDefinitionError> {
        let definitions = self.definitions_reaching_site(site, definition.lane)?;
        Ok(definitions.len() == 1 && definitions.contains(&definition))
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
        self.dominance
            .get_or_init(|| MirDominance::from_cfg(self.cfg()))
    }

    pub(in crate::mir6502) fn param_availability(&self) -> &MirParamRegisterAvailability {
        self.param_availability
            .get_or_init(|| MirParamRegisterAvailability::analyze(self.source, self.cfg()))
    }
}

#[cfg(test)]
#[path = "prehome_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "prehome_study.rs"]
mod study;
