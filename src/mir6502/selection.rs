//! Search owns the policy and the lifetime of trials. Fixed evaluation can
//! prepare and verify an input, but has no route back into search.
use super::{
    Mir6502Config, MirDiagnostic, MirPhase, MirProgram, materialize, phase_diagnostics,
    preparation, runtime, trace::Trace, verify,
};
use crate::runtime::Runtime;

type Result = std::result::Result<preparation::PreparedProgram, Vec<MirDiagnostic>>;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Family {
    Inline,
    Motion,
    Comparison,
    Call,
    Address,
    Copy,
    Scalar,
    Captured,
}

impl Family {
    const ORDER: [Self; 7] = [
        Self::Motion,
        Self::Comparison,
        Self::Call,
        Self::Address,
        Self::Copy,
        Self::Scalar,
        Self::Captured,
    ];

    fn enabled(self, config: &Mir6502Config) -> bool {
        match self {
            Self::Inline => false,
            Self::Motion => config.enable_peepholes && config.enable_captured_bound_motion,
            Self::Comparison => config.enable_peepholes && config.enable_comparison_loop_pointers,
            Self::Call => config.enable_peepholes && config.enable_call_predicate_arguments,
            Self::Address => {
                config.enable_peepholes
                    && config.enable_address_values
                    && config.enable_indexed_address_values
            }
            Self::Copy => config.enable_peepholes && config.enable_copy_value_forwarding,
            Self::Scalar => {
                config.enable_peepholes
                    && (config.enable_argument_capture_forwarding
                        || config.enable_pattern_binding_forwarding)
            }
            Self::Captured => config.enable_peepholes && config.enable_captured_byte_comparisons,
        }
    }

    fn select(
        self,
        driver: &Driver,
        program: MirProgram,
        config: &Mir6502Config,
        origin: u16,
        runtime: Runtime,
        report: bool,
        trace: &Trace,
    ) -> Result {
        let select = match self {
            Self::Inline => unreachable!("inlining needs the original census"),
            Self::Motion => materialize::loop_motion::materialize_costed_traced,
            Self::Comparison => materialize::comparison_loops::materialize_costed_traced,
            Self::Call => materialize::call_predicates::materialize_costed_traced,
            Self::Address => materialize::address_values::materialize_costed_traced,
            Self::Copy => materialize::copy_values::materialize_costed_traced,
            Self::Scalar => materialize::scalar_captures::materialize_costed_traced,
            Self::Captured => materialize::captured_comparisons::materialize_costed_traced,
        };
        select(driver, program, config, origin, runtime, report, trace)
    }
}

pub(super) const REUSE: bool = false;

#[derive(Default)]
pub(super) struct Driver {
    reuse: bool,
    seed: std::cell::RefCell<materialize::prefix::Seed>,
}

impl Driver {
    pub fn new(reuse: bool) -> Self {
        Self {
            reuse,
            ..Self::default()
        }
    }

    pub fn after(
        &self,
        family: Family,
        program: MirProgram,
        config: &Mir6502Config,
        origin: u16,
        runtime: Runtime,
        report: bool,
        trace: &Trace,
    ) -> Result {
        // Each nested selector owns its speculative replacements. Its first
        // complete result is the baseline for that selector's siblings.
        let seed = self.seed.borrow().clone();
        let prepared = if let Some(next) = Family::ORDER
            .into_iter()
            .find(|f| *f > family && f.enabled(config))
        {
            let child = Self {
                reuse: self.reuse,
                seed: seed.into(),
            };
            next.select(&child, program, config, origin, runtime, report, trace)?
        } else {
            let mut trial = materialize::prefix::Trial::new(runtime, seed, self.reuse);
            let mut prepared =
                evaluate(&mut trial, program, config, origin, runtime, report, trace)?;
            prepared.prefix = trial.finish();
            prepared
        };
        if self.reuse && self.seed.borrow().is_none() {
            self.seed.replace(prepared.prefix.clone());
        }
        Ok(prepared)
    }
}

fn evaluate(
    trial: &mut materialize::prefix::Trial,
    program: MirProgram,
    config: &Mir6502Config,
    origin: u16,
    runtime: Runtime,
    report: bool,
    trace: &Trace,
) -> Result {
    trace.run("core-with-helpers", |trace| {
        let (mut materialized, input) =
            materialize::materialize_prepared(trial, program, config, origin, report, trace)
                .map_err(|diagnostics| phase_diagnostics("materialization", diagnostics))?;
        verify::verify_before_helper_resolution(
            &materialized,
            MirPhase::PostMaterialization,
            origin,
        )
        .map_err(|diagnostics| phase_diagnostics("post-materialization", diagnostics))?;
        runtime::resolve_helpers(&mut materialized, runtime)
            .map_err(|diagnostics| phase_diagnostics("runtime resolution", diagnostics))?;
        verify::verify_program_at_origin(&materialized, MirPhase::PostMaterialization, origin)
            .map_err(|diagnostics| phase_diagnostics("resolved residence", diagnostics))?;
        trace.snapshot("helper-resolution", &materialized);
        Ok(preparation::PreparedProgram::new(materialized, input))
    })
}
