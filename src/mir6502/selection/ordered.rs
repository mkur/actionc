//! Structural choices on verified, resolved MIR. Only the result can reach lowering.
use super::{
    Family, Mir6502Config, MirDiagnostic, MirPhase, MirProgram, Trace, materialize, verify,
};

pub(super) fn prepare(
    input: &mut MirProgram,
    families: &[Family],
    config: &Mir6502Config,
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
            Family::Scalar => materialize::scalar_captures::plan(input, config, origin),
            Family::Captured => materialize::captured_comparisons::plan(input, trace)?,
            _ => continue,
        };
        trace.count("planned_structural_routines", changed);
        trace.event(
            "structural-plan",
            || serde_json::json!({"family":format!("{family:?}"),"changed":changed}),
        );
        if changed != 0 {
            verify::verify_program(input, MirPhase::PreMaterialization)?;
        }
    }
    Ok(())
}
