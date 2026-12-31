//! One immutable input to the bound pre-emission verifier. A borrow cannot
//! outlive an edit and the origin travels with it, including into emission.
use super::{MirDiagnostic, MirPhase, MirProgram, verify};
use std::cell::{Cell, OnceCell};

#[cfg(test)]
thread_local! {
    pub(super) static VERIFICATIONS: Cell<usize> = const { Cell::new(0) };
}

/// Verification can succeed even when a later emission or fixup fails.
#[derive(Default)]
struct Evidence {
    verified: Cell<bool>,
    measurement: OnceCell<Box<super::emit::SelectorMeasurement>>,
}

/// Only a move preserves this program's evidence. Taking the MIR out for
/// editing drops every cell, even if the caller restores an equal program.
pub(super) struct LateProgram {
    program: MirProgram,
    origin: u16,
    evidence: Evidence,
    rewrite: OnceCell<Box<super::analysis::known_callees::MirKnownCalleeSummaries>>,
}

impl LateProgram {
    pub fn new(program: MirProgram, origin: u16) -> Self {
        Self {
            program,
            origin,
            evidence: Evidence::default(),
            rewrite: OnceCell::new(),
        }
    }

    pub fn rewrite_cell(&self) -> &OnceCell<Box<super::analysis::known_callees::MirKnownCalleeSummaries>> {
        &self.rewrite
    }

    pub fn proposal(&self, program: MirProgram) -> Self {
        Self::new(program, self.origin)
    }

    pub fn program(&self) -> &MirProgram {
        &self.program
    }

    pub fn origin(&self) -> u16 {
        self.origin
    }

    pub fn into_program(self) -> MirProgram {
        self.program
    }

    #[cfg(test)]
    pub fn verified(&self) -> bool {
        self.evidence.verified.get()
    }

    /// Post-materialization always has its own verdict. Only the normal
    /// binding context can share pre-emission verification with late edits.
    pub fn after_resolution(
        &self,
        trace: &super::trace::Trace,
    ) -> Result<PreEmission<'_>, Vec<MirDiagnostic>> {
        let homes = super::parameter_homes::BoundHomes::new(self.program(), self.origin, trace);
        verify::verify_with_binding_phase(
            self.program(),
            MirPhase::PostMaterialization,
            true,
            self.origin,
            homes.as_deref(),
        )?;
        if homes.is_some() {
            let mut input = PreEmission::new(self.program(), self.origin);
            input.homes = homes;
            Ok(input)
        } else {
            Ok(self.view())
        }
    }

    pub fn view(&self) -> PreEmission<'_> {
        PreEmission {
            program: &self.program,
            origin: self.origin,
            plan: false,
            homes: None,
            evidence: InputEvidence::Shared(&self.evidence),
        }
    }
}

impl std::borrow::Borrow<MirProgram> for LateProgram {
    fn borrow(&self) -> &MirProgram {
        self.program()
    }
}

enum InputEvidence<'a> {
    Local(Evidence),
    Shared(&'a Evidence),
}

pub(super) struct PreEmission<'a> {
    program: &'a MirProgram,
    origin: u16,
    evidence: InputEvidence<'a>,
    homes: Option<Box<super::parameter_homes::BoundHomes<'a>>>,
    plan: bool,
}

impl<'a> PreEmission<'a> {
    pub fn new(program: &'a MirProgram, origin: u16) -> Self {
        Self {
            program,
            origin,
            plan: false,
            homes: None,
            evidence: InputEvidence::Local(Evidence::default()),
        }
    }

    pub fn program(&self) -> &'a MirProgram {
        self.program
    }

    pub fn origin(&self) -> u16 {
        self.origin
    }

    /// Only X forwarding may request the experimental measurement. The
    /// verified evidence still belongs to this exact program and origin.
    pub fn x_trial(mut self, plan: bool) -> Self {
        self.plan = plan;
        self
    }

    fn evidence(&self) -> &Evidence {
        match &self.evidence {
            InputEvidence::Local(local) => local,
            InputEvidence::Shared(shared) => shared,
        }
    }

    pub fn verify(&self) -> Result<(), Vec<MirDiagnostic>> {
        let verified = &self.evidence().verified;
        if !verified.get() {
            #[cfg(test)]
            VERIFICATIONS.update(|count| count + 1);
            verify::verify_with_binding_phase(self.program, MirPhase::PreEmission, true, self.origin, self.homes.as_deref())?;
            verified.set(true);
        }
        Ok(())
    }

    pub fn measured(&self) -> bool {
        self.evidence().measurement.get().is_some()
    }

    /// Only the emitter can interpret the finalized placement.
    pub(super) fn measurement(
        &self,
        trace: &super::trace::Trace,
    ) -> Option<&super::emit::SelectorMeasurement> {
        let cell = &self.evidence().measurement;
        trace.work("selector_measurement_requests");
        if let Some(measured) = cell.get() {
            trace.work("selector_measurement_hits");
            return Some(measured);
        }
        let measured = if self.plan {
            super::emit::plan::measure(self, trace)?
        } else {
            super::emit::measure_selector(self, trace)?
        };
        cell.set(Box::new(measured)).ok()?;
        cell.get().map(Box::as_ref)
    }

    pub fn image_size(
        &self,
        runtime: crate::runtime::Runtime,
        trace: &super::trace::Trace,
    ) -> Option<usize> {
        let invocation = trace.child("emission-request", "load-image");
        if trace.planned {
            return self.measure(&invocation).map(|view| crate::codegen::load_file_len(view.bytes()));
        }
        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(self.origin);
        let summary =
            super::emit::emit_input(self, &mut emitter, false, &[self.program], &invocation)
                .ok()?;
        let output = super::codegen_output(
            emitter.finish_with_relocations().ok()?,
            self.origin,
            summary,
            runtime,
            self.program,
        );
        Some(crate::codegen::format_load_file(&output).len())
    }

    pub fn verify_prepared(&self) -> Result<(), Vec<MirDiagnostic>> {
        self.verify()
            .map_err(|d| super::phase_diagnostics("pre-emission", d))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::{ir::*, materialize};

    fn empty() -> MirProgram {
        MirProgram {
            statics: vec![],
            globals: vec![],
            routines: vec![],
            machine_blocks: vec![],
            runtime_helpers: vec![],
        }
    }

    #[atari_test::case]
    fn standalone_bound_owner_keeps_phase_and_home_contexts_separate() {
        use crate::mir6502::{
            selection::{persistent::Strategy, planning::Policy},
            trace::Trace,
        };
        for homes in [Strategy::Off, Strategy::Reuse, Strategy::Shadow] {
            let mut trace = Trace::disabled();
            trace.policy = Policy::Strict;
            trace.transaction = Some(Default::default());
            std::rc::Rc::get_mut(trace.transaction.as_mut().unwrap())
                .unwrap()
                .persistence
                .homes = homes;
            let owner = LateProgram::new(empty(), 0x3000);
            let before = VERIFICATIONS.get();
            let bound = owner.after_resolution(&trace).unwrap();
            assert!(
                !owner.verified(),
                "post-materialization is a different phase"
            );
            bound.verify().unwrap();
            bound.verify().unwrap();
            assert_eq!(VERIFICATIONS.get(), before + 1);
            drop(bound);
            assert_eq!(owner.verified(), homes == Strategy::Off);
            owner.view().verify().unwrap();
            assert_eq!(
                VERIFICATIONS.get(),
                before + 1 + usize::from(homes != Strategy::Off)
            );
            assert!(!owner.proposal(owner.program().clone()).verified());
            assert!(!LateProgram::new(owner.into_program(), 0x3200).verified());
        }
    }

    #[test]
    fn only_the_selected_owner_carries_successful_verification_and_layout() {
        let p = empty();
        let input = PreEmission::new(&p, 0x3000);
        assert!(!input.evidence().verified.get());
        let before = VERIFICATIONS.get();
        input.verify_prepared().unwrap();
        assert!(input.evidence().verified.get());
        input.verify().unwrap();
        assert_eq!(VERIFICATIONS.get(), before + 1);
        assert!(!PreEmission::new(&p, 0x3100).evidence().verified.get());
        assert!(
            !PreEmission::new(&p.clone(), 0x3000)
                .evidence()
                .verified
                .get()
        );

        let owner = LateProgram::new(p, 0x3000);
        assert!(!owner.verified());
        let counts = std::rc::Rc::default();
        let trace = super::super::trace::Trace::with_counts(std::rc::Rc::clone(&counts));
        owner.view().verify().unwrap();
        assert!(!owner.view().measured());
        owner.view().measure(&trace).unwrap();
        let moved = owner;
        assert!(moved.verified());
        assert!(moved.view().measured());
        moved.view().measure(&trace).unwrap();
        assert_eq!(counts.borrow()["selector_measurement_requests"], 2);
        assert_eq!(counts.borrow()["selector_measurement_hits"], 1);
        assert_eq!(counts.borrow()["emission_invocations"], 1);

        let local = PreEmission::new(moved.program(), moved.origin());
        assert!(!local.measured());
        local.measure(&trace).unwrap();
        assert_eq!(counts.borrow()["emission_invocations"], 2);
        let clone = moved.proposal(moved.program().clone());
        let mut p = moved.into_program();
        for fresh in [
            clone,
            LateProgram::new(p.clone(), 0x3100),
            LateProgram::new(p.clone(), 0x3000),
        ] {
            assert!(!fresh.verified());
            assert!(!fresh.view().measured());
            fresh.view().measure(&trace).unwrap();
        }
        assert_eq!(counts.borrow()["emission_invocations"], 5);
        p.runtime_helpers.push(MirRuntimeHelperDecl {
            binding: None,
            additional_results: vec![],
            helper: MirRuntimeHelper::Mul,
            target: MirRuntimeHelperTarget::Deferred,
            abi: materialize::helper_abi_for(MirRuntimeHelper::Mul),
            effects: materialize::helper_effects(&MirRuntimeHelper::Mul),
        });
        let invalid = LateProgram::new(p.clone(), 0x3000);
        let fresh =
            verify::verify_program_at_origin(&p, MirPhase::PreEmission, 0x3000).unwrap_err();
        let before = VERIFICATIONS.get();
        for _ in 0..2 {
            let input = invalid.view();
            assert_eq!(input.verify().unwrap_err(), fresh);
            assert!(input.measure(&trace).is_none());
            assert!(!input.measured());
            assert!(!input.evidence().verified.get());
        }
        assert_eq!(VERIFICATIONS.get(), before + 4);
        // Each failed verification charged an invocation, neither started layout.
        assert_eq!(counts.borrow()["emission_invocations"], 7);
        assert_eq!(counts.borrow()["layout_solves"], 5);
        assert_eq!(counts.borrow()["byte_encodings"], 5);
        let mut emitter = crate::codegen::tracked_emitter::TrackedEmitter::with_origin(0x3000);
        assert_eq!(
            crate::mir6502::emit::emit_program(&p, 0x3000, &mut emitter)
                .err()
                .unwrap(),
            fresh
        );
        assert_eq!(
            invalid.view().verify_prepared().unwrap_err(),
            crate::mir6502::phase_diagnostics("pre-emission", fresh)
        );
    }

    #[test]
    #[ignore = "requires full standalone TN and Mr. Robot assets"]
    fn standalone_count_verification_handoffs() {
        use crate::{mir6502, runtime::Runtime};

        mir6502::selection::fixed::workload::applications(|name, input, config, origin| {
            VERIFICATIONS.set(0);
            let output = mir6502::generate_output_with_config_and_runtime(
                input,
                origin,
                config,
                Runtime::Standalone,
            )
            .unwrap();
            let size = crate::codegen::format_load_file(&output).len();
            println!("{name},{size},{}", VERIFICATIONS.get());
        });
    }
}
