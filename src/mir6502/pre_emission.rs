//! One immutable input to the bound pre-emission verifier. A borrow cannot
//! outlive an edit and the origin travels with it, including into emission.
use super::{MirDiagnostic, MirPhase, MirProgram, verify};
use std::borrow::Cow;
use std::cell::{Cell, OnceCell};

/// One selected program in one late pipeline. Only a move preserves its
/// bound verification. Taking the MIR out for editing ends that guarantee.
pub(super) struct LateProgram {
    program: MirProgram,
    origin: u16,
    verified: Cell<bool>,
}

impl LateProgram {
    pub fn new(program: MirProgram, origin: u16) -> Self {
        Self {
            program,
            origin,
            verified: Cell::new(false),
        }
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
        self.verified.get()
    }

    pub fn view(&self) -> PreEmission<'_> {
        PreEmission {
            program: &self.program,
            origin: self.origin,
            verified: Cow::Borrowed(&self.verified),
            measurement: OnceCell::new(),
        }
    }
}

impl std::borrow::Borrow<MirProgram> for LateProgram {
    fn borrow(&self) -> &MirProgram {
        self.program()
    }
}

pub(super) struct PreEmission<'a> {
    program: &'a MirProgram,
    origin: u16,
    // Both variants use Cell's shared-reference API. Never clone the flag.
    verified: Cow<'a, Cell<bool>>,
    measurement: OnceCell<Box<super::emit::SelectorMeasurement<'a>>>,
}

impl<'a> PreEmission<'a> {
    pub fn new(program: &'a MirProgram, origin: u16) -> Self {
        Self {
            program,
            origin,
            verified: Cow::Owned(Cell::new(false)),
            measurement: OnceCell::new(),
        }
    }

    pub fn program(&self) -> &'a MirProgram {
        self.program
    }

    pub fn origin(&self) -> u16 {
        self.origin
    }

    pub fn verify(&self) -> Result<(), Vec<MirDiagnostic>> {
        if !self.verified.get() {
            verify::verify_program_at_origin(self.program, MirPhase::PreEmission, self.origin)?;
            self.verified.set(true);
        }
        Ok(())
    }

    pub fn measured(&self) -> bool {
        self.measurement.get().is_some()
    }

    /// Only selector cost and map requests share this successful emission.
    /// The caller still supplies the witnesses for each physical view.
    pub fn measure(
        &self,
        trace: &super::trace::Trace,
    ) -> Option<&super::emit::SelectorMeasurement<'a>> {
        if !self.measured() {
            let measured = super::emit::measure_selector(self, trace)?;
            self.measurement.set(Box::new(measured)).ok()?;
        }
        self.measurement.get().map(Box::as_ref)
    }

    pub fn image_size(
        &self,
        runtime: crate::runtime::Runtime,
        trace: &super::trace::Trace,
    ) -> Option<usize> {
        let invocation = trace.child("emission-request", "load-image");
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

    #[test]
    fn only_a_complete_success_on_this_borrow_is_reusable() {
        let p = MirProgram {
            statics: vec![],
            globals: vec![],
            routines: vec![],
            machine_blocks: vec![],
            runtime_helpers: vec![],
        };
        let input = PreEmission::new(&p, 0x3000);
        assert!(!input.verified.get());
        input.verify_prepared().unwrap();
        assert!(input.verified.get());
        input.verify().unwrap();
        assert!(!PreEmission::new(&p, 0x3100).verified.get());
        assert!(!PreEmission::new(&p.clone(), 0x3000).verified.get());

        let owner = LateProgram::new(p, 0x3000);
        assert!(!owner.verified());
        let trace = super::super::trace::Trace::disabled();
        let first = owner.view();
        first.measure(&trace).unwrap();
        assert!(first.measured());
        let moved = owner;
        let next = moved.view();
        assert!(next.verified.get());
        assert!(!next.measured());
        next.measure(&trace).unwrap();
        assert!(!moved.proposal(moved.program().clone()).verified());
        let mut p = moved.into_program();
        assert!(!LateProgram::new(p.clone(), 0x3100).verified());
        assert!(!LateProgram::new(p.clone(), 0x3000).verified());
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
        for _ in 0..2 {
            let input = invalid.view();
            assert_eq!(input.verify().unwrap_err(), fresh);
            assert!(input.measure(&trace).is_none());
            assert!(!input.measured());
            assert!(!input.verified.get());
        }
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
}
