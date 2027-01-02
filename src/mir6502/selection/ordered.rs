//! Structural choices on verified, resolved MIR. Only the result can reach lowering.
use super::{
    Family, Mir6502Config, MirDiagnostic, MirPhase, MirProgram, Trace, materialize, verify,
};

pub(super) fn prepare(
    input: &mut MirProgram,
    families: &[Family],
    config: &Mir6502Config,
    ordinary: &mut Mir6502Config,
    origin: u16,
    trace: &Trace,
) -> Result<(), Vec<MirDiagnostic>> {
    let checks = &trace.transaction.as_ref().unwrap().structural;
    for &family in families {
        if !family.enabled(config) {
            continue;
        }
        let changed = match family {
            Family::Motion => materialize::loop_motion::plan(input),
            Family::Comparison => materialize::comparison_loops::plan(input, origin, checks),
            Family::Call => materialize::call_predicates::plan(input, origin, trace, checks)?,
            Family::Address => materialize::address_values::plan(input, origin, trace, checks)?,
            Family::Copy => materialize::copy_values::plan(input, config),
            Family::Scalar => materialize::scalar_captures::plan(input, config, origin),
            Family::Captured => materialize::captured_comparisons::plan(input, trace)?,
            Family::Inline => continue,
        };
        trace.count("planned_structural_routines", changed);
        trace.event(
            "structural-plan",
            || serde_json::json!({"family":format!("{family:?}"),"changed":changed}),
        );
        if changed != 0 {
            if matches!(family, Family::Call | Family::Address) {
                family.configure(ordinary, Some(config));
            }
            verify::verify_program(input, MirPhase::PreMaterialization)?;
        }
    }
    Ok(())
}
