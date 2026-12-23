//! A generated multiplier is shared by the whole image. A single cartridge
//! site rarely pays for it, and standalone can keep MultI for other callers.
//! Compare complete images. When placement owns a current checkpoint, the
//! trial changes only helper selection at that input and reruns the core tail.
pub(super) mod factors;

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

pub(super) fn select<T, C>(
    source: MirProgram,
    config: &Mir6502Config,
    trace: &Trace,
    build: impl Fn(MirProgram, &Mir6502Config, bool) -> Result<(T, Option<C>), Vec<MirDiagnostic>>,
    resume: impl Fn(&C, &T, &Mir6502Config) -> Result<T, Vec<MirDiagnostic>>,
    program: impl Fn(&T) -> &MirProgram,
    size: impl Fn(&T) -> Option<usize>,
) -> Result<T, Vec<MirDiagnostic>> {
    let mut off = config.clone();
    off.enable_widened_byte_products = false;
    off.byte_product_shift = None;
    if !config.enable_widened_byte_products
        || !config.enable_peepholes
        || !config.select_runtime_helpers
    {
        return build(source, &off, false).map(|(output, _)| output);
    }
    let candidates: std::collections::BTreeSet<_> = source
        .routines
        .iter()
        .filter(|r| super::materialize::has_widened_byte_product(r))
        .map(|r| r.id)
        .collect();
    if candidates.is_empty() {
        return build(source, &off, false).map(|(output, _)| output);
    }
    let report = off.peephole_report;
    off.peephole_report = MirPeepholeReportMode::Off;
    let (baseline, checkpoint) = build(source.clone(), &off, true)?;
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
    let alternative = |config: &Mir6502Config| {
        if let Some(checkpoint) = &checkpoint {
            resume(checkpoint, &baseline, config)
        } else {
            // A guarded rewrite can make the earlier proofs inseparable from
            // their original materialization. Reconstruct from source only here.
            build(source.clone(), config, false).map(|(output, _)| output)
        }
    };
    let selected = if !remains {
        None
    } else {
        trace.count("widened_byte_product_trials", 1);
        trace.count(
            if checkpoint.is_some() {
                "widened_byte_product_resumes"
            } else {
                "widened_byte_product_rebuilds"
            },
            1,
        );
        alternative(&on).ok().filter(|candidate| {
            let new = program(candidate);
            calls(new, MirRuntimeHelper::MulByte) > calls(old, MirRuntimeHelper::MulByte)
                && matches!((size(candidate), size(&baseline)), (Some(a), Some(b)) if a < b)
        })
    };
    trace.decision("widened-byte-products", candidates, |_| selected.is_some());
    // Replaying the winning policy from a different input can produce a
    // different executable. Use the same continuation for diagnostics.
    if report != MirPeepholeReportMode::Off {
        if selected.is_some() {
            return alternative(config);
        }
        off.peephole_report = report;
        return build(source, &off, false).map(|(output, _)| output);
    }
    Ok(selected.unwrap_or(baseline))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::{self, trace::Mir6502Trace};
    use crate::runtime::Runtime::{self, ActionCart, Standalone};

    fn nir(body: &str) -> crate::nir::NirProgram {
        lower(&format!("BYTE a,b CARD c,d,e,f,g,w PROC Main() {body} RETURN"))
    }

    fn lower(source: &str) -> crate::nir::NirProgram {
        let ast = crate::parser::parse(&crate::lexer::tokenize(source).unwrap()).unwrap();
        let model =
            crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
                .unwrap();
        crate::nir::optimize_program(&crate::nir::lower_program(
            &crate::semantic::ir::lower_program(&ast, &model),
        ))
        .unwrap()
    }

    #[test]
    fn shift_add_uses_one_checked_body_for_both_operand_orders() {
        let config = Mir6502Config { byte_product_shift: Some(3), ..Mir6502Config::optimized() };
        let build = |source, runtime| {
            let input = mir6502::lower_program(&lower(source)).unwrap();
            let trace = Trace::disabled();
            let program = mir6502::materialize_program_with_origin_and_runtime_preserving(
                input, &config, 0x3000, runtime, &trace,
                &mut mir6502::late_cleanup::preservation::Preservation::new(false), None,
            ).unwrap().into_program();
            let view = mir6502::PreEmission::new(&program, 0x3000);
            let memory = view.measure(&trace).unwrap().physical_memory(&[&program], &trace);
            (program, memory)
        };
        let helper = MirRuntimeHelper::MulByteShiftAdd { shift: 3 };
        for runtime in [Standalone, ActionCart] {
            let (mut p, memory) = build("BYTE a,b CARD c,d PROC Main() c=CARD(a)*40 d=24*CARD(b)+1 RETURN", runtime);
            assert_eq!(calls(&p, helper), 2);
            assert!(factors::scratch_private(&p, helper, &memory));
            let ops = &mut p.routines[0].blocks[0].ops;
            let at = ops.iter().position(|op| matches!(op, MirOp::RuntimeHelper { .. })).unwrap();
            ops[at-1] = MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::X), value: 1, width: MirWidth::Byte,
            };
            assert!(mir6502::verify_program_at_origin(&p, MirPhase::PreEmission, 0x3000).is_err());
        }
        for source in [
            "BYTE a,b=$82 CARD c,d PROC Main() c=CARD(a)*40 d=b RETURN",
            "BYTE a BYTE POINTER ptr CARD c,d PROC Main() c=CARD(a)*40 d=ptr^ RETURN",
        ] {
            let (p, memory) = build(source, Standalone);
            assert_eq!(calls(&p, helper), 1);
            assert!(!factors::scratch_private(&p, helper, &memory));
        }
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
        assert_eq!(session.manifest()["work"]["widened_byte_product_resumes"], 1);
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
    fn captured_peer_uses_the_same_grouped_trial_as_a_redundant_cast() {
        for runtime in [Standalone, ActionCart] {
            let config = Mir6502Config::optimized();
            let build = |rhs: &str| {
                let mut trace = Mir6502Trace::default();
                let n = nir(&format!("c=CARD(a)*{rhs} d=CARD(b)*{rhs} e=CARD(a+1)*{rhs} f=CARD(b+1)*{rhs}"));
                let output = mir6502::generate_output_with_trace(&n, 0x3000, &config, runtime, &mut trace).unwrap();
                assert_eq!(trace.manifest()["work"]["widened_byte_product_trials"], 1);
                crate::codegen::format_load_file(&output)
            };
            assert_eq!(build("b"), build("CARD(b)"));
        }
    }

    #[test]
    fn one_core_replay_preserves_accepted_placement_and_reported_output() {
        let n = lower(
            "BYTE a CARD result
             BYTE FUNC Scan(BYTE POINTER p,q BYTE k) p==+1 q==+1 RETURN(p^+q^+k)
             CARD FUNC Hold(CARD keep) Scan(1536,1600,1) RETURN(keep+1)
             PROC Main() result=Hold(1)+CARD(a)*40 RETURN",
        );
        let config =
            Mir6502Config { enable_small_leaf_inlining: false, ..Mir6502Config::optimized() };
        let mut control = Mir6502Trace::default();
        let off = Mir6502Config { enable_widened_byte_products: false, ..config.clone() };
        let before =
            mir6502::generate_output_with_trace(&n, 0x41c7, &off, Standalone, &mut control)
                .unwrap();
        assert!(
            control
                .events()
                .iter()
                .any(|e| e.kind.ends_with("home-result") && e.data["accepted"] == true)
        );
        let mut trial = Mir6502Trace::default();
        let after =
            mir6502::generate_output_with_trace(&n, 0x41c7, &config, Standalone, &mut trial)
                .unwrap();
        let a = &control.manifest()["work"];
        let b = &trial.manifest()["work"];
        assert_eq!(b["widened_byte_product_resumes"], 1, "{b}");
        assert_eq!(b["materializations"], a["materializations"].as_u64().unwrap() + 1);
        assert_eq!(b["parameter_home_trials"], a["parameter_home_trials"]);
        assert!(
            crate::codegen::format_load_file(&after).len()
                < crate::codegen::format_load_file(&before).len()
        );
        let report = Mir6502Config { peephole_report: MirPeepholeReportMode::Aggregate, ..config };
        let reported =
            mir6502::generate_output_with_config_and_runtime(&n, 0x41c7, &report, Standalone)
                .unwrap();
        assert_eq!(after, reported);
    }

    #[test]
    fn replay_rediscovers_cross_call_spills_and_can_keep_either_image() {
        let fixture =
            include_str!("../../fixtures/runtime/cross_call_spills.act").replace("\r\n", "\n");
        let n = lower(&format!(
            "CARD product\n{fixture}\nPROC Run() Main() product=CARD(total)*40 RETURN"
        ));
        let on = Mir6502Config {
            enable_small_leaf_inlining: false,
            ..Mir6502Config::optimized()
        };
        let off = Mir6502Config {
            enable_widened_byte_products: false,
            ..on.clone()
        };
        for runtime in [Standalone, ActionCart] {
            let control =
                mir6502::generate_output_with_config_and_runtime(&n, 0x3000, &off, runtime)
                    .unwrap();
            let mut trace = Mir6502Trace::default();
            let output =
                mir6502::generate_output_with_trace(&n, 0x3000, &on, runtime, &mut trace).unwrap();
            assert_eq!(trace.manifest()["work"]["widened_byte_product_resumes"], 1);
            let events = trace.events();
            let accepted = events
                .iter()
                .position(|e| e.kind == "cross-call-home-result" && e.data["accepted"] == true)
                .unwrap();
            // The product trial must discover the spill again after placement.
            let hold = |e: &mir6502::trace::TraceEvent| {
                e.kind == "cross-call-spill-home" && e.data["routine"] == "Hold"
            };
            assert!(events[..accepted].iter().any(hold));
            assert!(events[accepted + 1..].iter().any(hold));
            if runtime == Standalone {
                assert!(
                    crate::codegen::format_load_file(&output).len()
                        < crate::codegen::format_load_file(&control).len()
                );
            } else {
                assert_eq!(output, control);
            }
        }
    }

    #[test]
    fn without_a_checkpoint_rebuild_from_the_original_source() {
        let n = nir("c=CARD(a)*40");
        let config =
            Mir6502Config { enable_parameter_home_selection: false, ..Mir6502Config::optimized() };
        let mut trial = Mir6502Trace::default();
        let output =
            mir6502::generate_output_with_trace(&n, 0x3000, &config, Standalone, &mut trial)
                .unwrap();
        assert_eq!(trial.manifest()["work"]["widened_byte_product_rebuilds"], 1);
        let reference = mir6502::generate_output_with_config_and_runtime(
            &n,
            0x3000,
            &Mir6502Config::optimized(),
            Standalone,
        )
        .unwrap();
        assert_eq!(output, reference);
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
