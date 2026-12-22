//! A generated multiplier is shared by the whole image. A single cartridge
//! site rarely pays for it, and standalone can keep MultI for other callers.
//! Compare complete alternatives once, outside the placement search.
use super::ir::*;
use super::{Mir6502Config, MirDiagnostic, MirPeepholeReportMode, trace::Trace};

fn calls(program: &MirProgram, kind: MirRuntimeHelper) -> usize {
    program
        .routines
        .iter()
        .flat_map(|r| &r.blocks)
        .flat_map(|b| &b.ops)
        .filter(|op| matches!(op, MirOp::RuntimeHelper { helper, .. } if *helper == kind))
        .count()
}

pub(super) fn select<T>(
    source: MirProgram,
    config: &Mir6502Config,
    trace: &Trace,
    build: impl Fn(MirProgram, &Mir6502Config, &Trace) -> Result<T, Vec<MirDiagnostic>>,
    program: impl Fn(&T) -> &MirProgram,
    size: impl Fn(&T) -> Option<usize>,
) -> Result<T, Vec<MirDiagnostic>> {
    let mut off = config.clone();
    off.enable_widened_byte_products = false;
    if !config.enable_widened_byte_products
        || !config.enable_peepholes
        || !config.select_runtime_helpers
    {
        return build(source, &off, trace);
    }
    let candidates: std::collections::BTreeSet<_> = source
        .routines
        .iter()
        .filter(|r| super::materialize::has_widened_byte_product(r))
        .map(|r| r.id)
        .collect();
    if candidates.is_empty() {
        return build(source, &off, trace);
    }
    let report = off.peephole_report;
    off.peephole_report = MirPeepholeReportMode::Off;
    let baseline = build(source.clone(), &off, trace)?;
    let old = program(&baseline);
    let mut on = off.clone();
    on.enable_widened_byte_products = true;
    let remains = old
        .routines
        .iter()
        .filter(|r| candidates.contains(&r.id))
        .flat_map(|r| &r.blocks)
        .flat_map(|b| &b.ops)
        .any(|op| matches!(op, MirOp::RuntimeHelper { helper: MirRuntimeHelper::Mul, .. }));
    let replay = (report != MirPeepholeReportMode::Off).then(|| source.clone());
    let selected = if !remains {
        None
    } else {
        trace.count("widened_byte_product_trials", 1);
        let trial = build(source, &on, trace);
        trial.ok().filter(|candidate| {
            let new = program(candidate);
            calls(new, MirRuntimeHelper::MulByte) > calls(old, MirRuntimeHelper::MulByte)
                && matches!((size(candidate), size(&baseline)), (Some(a), Some(b)) if a < b)
        })
    };
    trace.decision("widened-byte-products", candidates, |_| selected.is_some());
    // Diagnostics belong to the selected compilation alone.
    if let Some(source) = replay {
        let mut chosen = if selected.is_some() { on } else { off };
        chosen.peephole_report = report;
        return build(source, &chosen, trace);
    }
    Ok(selected.unwrap_or(baseline))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::{self, trace::Mir6502Trace};
    use crate::runtime::Runtime::{self, ActionCart, Standalone};

    fn nir(body: &str) -> crate::nir::NirProgram {
        let source = format!("BYTE a,b CARD c,d,e,f,g,w PROC Main() {body} RETURN");
        let ast = crate::parser::parse(&crate::lexer::tokenize(&source).unwrap()).unwrap();
        let model =
            crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
                .unwrap();
        crate::nir::optimize_program(&crate::nir::lower_program(
            &crate::semantic::ir::lower_program(&ast, &model),
        ))
        .unwrap()
    }

    fn paired(body: &str, runtime: Runtime, general: usize, byte: usize, saves: bool) {
        let n = nir(body);
        let on = Mir6502Config::optimized();
        let off = Mir6502Config { enable_widened_byte_products: false, ..on.clone() };
        let baseline =
            mir6502::generate_output_with_config_and_runtime(&n, 0x3000, &off, runtime).unwrap();
        let mut session = Mir6502Trace::new(Default::default());
        let output =
            mir6502::generate_output_with_trace(&n, 0x3000, &on, runtime, &mut session).unwrap();
        assert_eq!(session.manifest()["work"]["widened_byte_product_trials"], 1);
        assert!(session.manifest()["final_snapshot"].is_number());
        if saves {
            assert!(
                crate::codegen::format_load_file(&output).len()
                    < crate::codegen::format_load_file(&baseline).len()
            );
        } else {
            assert_eq!(output, baseline);
        }
        let program = mir6502::materialize_program_with_origin_and_runtime(
            mir6502::lower_program(&n).unwrap(),
            &on,
            0x3000,
            runtime,
        )
        .unwrap();
        assert_eq!(calls(&program, MirRuntimeHelper::Mul), general, "{body} {runtime:?}");
        assert_eq!(calls(&program, MirRuntimeHelper::MulByte), byte, "{body} {runtime:?}");
    }

    #[test]
    fn charge_the_actual_linked_provider_and_keep_resident_calls_when_smaller() {
        paired("c=CARD(a)*40", ActionCart, 1, 0, false);
        paired("c=CARD(a)*40", Standalone, 0, 1, true);
        paired("c=CARD(a)*40 d=w*40", Standalone, 2, 0, false);
        paired("c=CARD(a)*40 d=w*40 e=a*b", Standalone, 1, 2, true);
        paired(
            "c=CARD(a)*40 d=CARD(a)*CARD(b) e=40*CARD(a+1) f=CARD(b)*255",
            ActionCart,
            0,
            4,
            true,
        );
    }

    #[test]
    fn disabled_and_strength_reduced_products_do_not_start_a_trial() {
        for (body, enabled) in [
            ("c=CARD(a)*8", true),
            ("c=CARD(a)*511", true),
            ("c=w*CARD(a)", true),
            ("c=CARD(a)*40", false),
        ] {
            let config = Mir6502Config { enable_peepholes: enabled, ..Mir6502Config::optimized() };
            let mut session = Mir6502Trace::new(Default::default());
            mir6502::generate_output_with_trace(
                &nir(body),
                0x3000,
                &config,
                Standalone,
                &mut session,
            )
            .unwrap();
            assert!(session.manifest()["work"]["widened_byte_product_trials"].is_null());
        }
    }
}
