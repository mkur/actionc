//! A generated multiplier is shared by the whole image. A single cartridge
//! site rarely pays for it, and standalone can keep MultI for other callers.
//! Ordinary selection compares complete images. With a current placement
//! checkpoint the trial changes product selection and reruns the core tail.
pub(super) mod factors;
mod inline;
pub(super) mod scales;

use super::materialize::{inline_products, stats};
pub(super) use inline::Check;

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
    retained: impl Fn(&C) -> &MirProgram,
    resume: impl Fn(&C, &T, &Mir6502Config, Option<&MirProgram>) -> Result<T, Vec<MirDiagnostic>>,
    program: impl Fn(&T) -> &MirProgram,
    size: impl Fn(&T) -> Option<usize>,
    prove: impl Fn(&T, Check) -> Result<(), &'static str>,
) -> Result<T, Vec<MirDiagnostic>> {
    let mut off = config.clone();
    off.enable_widened_byte_products = false;
    off.byte_product_shift = None;
    if !config.enable_peepholes || !config.select_runtime_helpers {
        return build(source, &off, false).map(|(output, _)| output);
    }
    if trace.scheduled_size(config.optimization_goal) {
        // Decide before planning storage so the plan and the one lowering
        // agree on the helper inputs. No candidates need to be retained.
        let selected = if config.enable_widened_byte_products
            && super::materialize::prefer_widened_products(&source)
        {
            trace.count("planned_widened_products", 1);
            config
        } else {
            trace.count("planned_ordinary_products", 1);
            &off
        };
        return build(source, selected, false).map(|(output, _)| output);
    }
    let candidates: std::collections::BTreeSet<_> = source
        .routines
        .iter()
        .filter(|r| {
            config.enable_widened_byte_products && super::materialize::has_widened_byte_product(r)
        })
        .map(|r| r.id)
        .collect();
    let inline = config.enable_inline_byte_products && inline_products::possible(&source);
    let constants = config.enable_widened_byte_products
        && config.enable_constant_byte_products
        && factors::possible(&source);
    if candidates.is_empty() && !constants && !inline {
        return build(source, &off, false).map(|(output, _)| output);
    }
    if trace.ordered() {
        trace.count("planned_ordinary_products", 1);
        return build(source, &off, false).map(|(output, _)| output);
    }
    use super::selection::transaction::{Edit, Proposal};
    trace.discovered(Edit::Product);
    trace.offer(Edit::Product, candidates.iter().copied(), None, None);
    let report = off.peephole_report;
    let buffered = super::selection::BOUNDED && stats::reporting_enabled(config);
    if !buffered { off.peephole_report = MirPeepholeReportMode::Off; }
    let (result, mut messages) = stats::capture(buffered, || build(source.clone(), &off, true));
    let (baseline, checkpoint) = result?;
    let old = program(&baseline);
    let mut on = off.clone();
    on.enable_widened_byte_products = true;
    let remains = old
        .routines
        .iter()
        .filter(|r| candidates.contains(&r.id))
        .flat_map(|r| &r.blocks)
        .flat_map(|b| &b.ops)
        .any(|op| {
            matches!(
                op,
                MirOp::RuntimeHelper {
                    helper: MirRuntimeHelper::Mul,
                    ..
                }
            )
        });
    let alternative = |config: &Mir6502Config| {
        if let Some(checkpoint) = &checkpoint {
            resume(checkpoint, &baseline, config, None)
        } else {
            // A guarded rewrite can make the earlier proofs inseparable from
            // their original materialization. Reconstruct from source only here.
            trace.work("product_checkpoint_fallbacks");
            build(source.clone(), config, false).map(|(output, _)| output)
        }
    };
    let selected = if !remains || !trace.permit(|| Proposal::routines(
        Edit::Product, old, candidates.iter().copied().collect(),
    )) {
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
        let (result, report) = stats::capture(buffered, || {
            trace.work_scope("widened-byte-products", || alternative(&on))
        });
        let candidate = result.ok().filter(|candidate| {
            let new = program(candidate);
            calls(new, MirRuntimeHelper::MulByte) > calls(old, MirRuntimeHelper::MulByte)
                && matches!((size(candidate), size(&baseline)), (Some(a), Some(b)) if a < b)
        });
        if candidate.is_some() { messages = report; }
        candidate
    };
    if !candidates.is_empty() {
        trace.decision("widened-byte-products", candidates, |_| selected.is_some());
    }

    let winner = selected.as_ref().unwrap_or(&baseline);
    let mut policy = if selected.is_some() { on } else { off };
    let mut shared = None;
    if constants && trace.may_try(Edit::Product) {
        let stage = "constant-byte-products";
        let trial = || -> Result<_, &'static str> {
            let group = factors::group(program(winner), MirRuntimeHelper::MulByte)?;
            let checkpoint = checkpoint.as_ref().ok_or("no continuation")?;
            prove(winner, Check::Shared(MirRuntimeHelper::MulByte))?;
            let old = size(winner).ok_or("missing control cost")?;
            let mut special = policy.clone();
            special.byte_product_shift = Some(group.shift);
            trace.event("constant-byte-product-group", || {
                serde_json::json!({
                    "shift": group.shift, "calls": group.sites.len(), "widened": selected.is_some()
                })
            });
            if !trace.permit(|| Proposal::routines(Edit::Product, program(winner),
                program(winner).routines.iter().map(|r| r.id).collect())) {
                return Err("comparison unavailable");
            }
            trace.count("constant_byte_product_trials", 1);
            trace.count("constant_byte_product_resumes", 1);
            let candidate = trace.work_scope("constant-byte-products", || {
                resume(checkpoint, winner, &special, None)
            }).map_err(|_| "replay failed")?;
            let helper = MirRuntimeHelper::MulByteShiftAdd { shift: group.shift };
            if factors::group(program(&candidate), helper)? != group {
                return Err("changed factor sequence");
            }
            prove(&candidate, Check::Shared(helper))?;
            let new = size(&candidate).ok_or("missing candidate cost")?;
            if new >= old {
                return Err("no linked saving");
            }
            trace.event("constant-byte-product-result", || {
                serde_json::json!({
                    "outcome": "accepted", "before": old, "after": new,
                })
            });
            Ok((candidate, special))
        };
        let (result, report) = stats::capture(buffered, trial);
        match result {
            Ok((candidate, special)) => {
                messages = report;
                policy = special;
                shared = Some(candidate);
            }
            Err(reason) => trace.skipped(stage, reason),
        }
    }

    let control = shared.as_ref().unwrap_or(winner);
    if inline && trace.may_try(Edit::Product) {
        let trial =
            || -> Result<_, &'static str> {
                let checkpoint = checkpoint.as_ref().ok_or("no continuation")?;
                let input = retained(checkpoint);
                let plan = inline::propose(input, program(control), trace)?;
                prove(control, plan.check)?;
                let before = size(control).ok_or("missing control cost")?;
                let changed = inline_products::apply(input, &plan.sites).ok_or("changed sites")?;
                if !trace.permit(|| Proposal::new(Edit::Product, input, &changed)) {
                    return Err("comparison unavailable");
                }
                trace.count("inline_byte_product_trials", 1);
                trace.count("inline_byte_product_resumes", 1);
                let candidate = trace.work_scope("inline-byte-products", || {
                    resume(checkpoint, control, &policy, Some(&changed))
                }).map_err(|_| "replay failed")?;
                if !plan.replayed(program(control), program(&candidate)) {
                    return Err("changed calls or tables");
                }
                prove(&candidate, plan.check)?;
                let after = size(&candidate).ok_or("missing candidate cost")?;
                trace.event("inline-byte-product-result",||serde_json::json!({
                "before":before,"after":after,"sites":plan.sites.len(),"accepted":after<before
            }));
                if after >= before {
                    return Err("no linked saving");
                }
                trace.count("inline_byte_product_selected", plan.sites.len());
                Ok((candidate, checkpoint, changed))
            };
        let (result, inline_report) = stats::capture(buffered, trial);
        match result {
            Ok((candidate, checkpoint, changed)) => {
                if buffered {
                    trace.count("inline_byte_product_reports", 1);
                    stats::publish(&inline_report);
                    return Ok(candidate);
                }
                if report == MirPeepholeReportMode::Off {
                    return Ok(candidate);
                }
                trace.count("inline_byte_product_reports", 1);
                policy.peephole_report = report;
                return resume(checkpoint, control, &policy, Some(&changed));
            }
            Err(reason) => trace.skipped("inline-byte-products", reason),
        }
    }
    if buffered {
        if shared.is_some() { trace.count("constant_byte_product_reports", 1); }
        stats::publish(&messages);
        return Ok(shared.or(selected).unwrap_or(baseline));
    }
    // Replay diagnostics from the same input with the same winning policy.
    if report != MirPeepholeReportMode::Off {
        policy.peephole_report = report;
        if shared.is_some()
            && let Some(checkpoint) = &checkpoint
        {
            trace.count("constant_byte_product_reports", 1);
            return resume(checkpoint, winner, &policy, None);
        }
        if selected.is_some() {
            return alternative(&policy);
        }
        return build(source, &policy, true).map(|(output, _)| output);
    }
    Ok(shared.or(selected).unwrap_or(baseline))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::mir6502::{self, trace::Mir6502Trace};
    use crate::runtime::Runtime::{self, ActionCart, Standalone};

    pub(in crate::mir6502) fn nir(body: &str) -> crate::nir::NirProgram {
        lower(&format!(
            "BYTE a,b CARD c,d,e,f,g,w PROC Main() {body} RETURN"
        ))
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

    #[atari_test::case]
    fn shift_add_uses_one_checked_body_for_both_operand_orders() {
        let config = Mir6502Config {
            byte_product_shift: Some(3),
            ..Mir6502Config::optimized()
        };
        let build = |source, runtime| {
            let input = mir6502::lower_program(&lower(source)).unwrap();
            let trace = Trace::disabled();
            let program = mir6502::materialize_program_with_origin_and_runtime_preserving(
                input,
                &config,
                0x3000,
                runtime,
                &trace,
                &mut mir6502::late_cleanup::preservation::Preservation::new(false),
                None,
            )
            .unwrap()
            .into_program();
            let view = mir6502::PreEmission::new(&program, 0x3000);
            let memory = view
                .measure(&trace)
                .unwrap()
                .physical_memory(&[&program], &trace);
            (program, memory)
        };
        let helper = MirRuntimeHelper::MulByteShiftAdd { shift: 3 };
        for runtime in [Standalone, ActionCart] {
            if atari_test::standalone_only!() && runtime != Standalone {
                continue;
            }
            let (mut p, memory) = build(
                "BYTE a,b CARD c,d PROC Main() c=CARD(a)*40 d=24*CARD(b)+1 RETURN",
                runtime,
            );
            assert_eq!(calls(&p, helper), 2);
            assert!(factors::scratch_private(&p, helper, &memory));
            let ops = &mut p.routines[0].blocks[0].ops;
            let at = ops
                .iter()
                .position(|op| matches!(op, MirOp::RuntimeHelper { .. }))
                .unwrap();
            ops[at - 1] = MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::X),
                value: 1,
                width: MirWidth::Byte,
            };
            assert!(mir6502::verify_program_at_origin(&p, MirPhase::PreEmission, 0x3000).is_err());
        }
        let (mut p, memory) = build(
            "BYTE a,b CARD c,d PROC Main() c=CARD(a)*40 d=CARD(b)*8 RETURN",
            Standalone,
        );
        assert!(factors::scratch_private(&p, helper, &memory));
        let mem = p
            .routines
            .iter_mut()
            .flat_map(|r| &mut r.blocks)
            .flat_map(|b| &mut b.ops)
            .find_map(|op| match op {
                MirOp::UpdateMem {
                    op: MirUpdateOp::Asl,
                    mem,
                    ..
                } => Some(mem),
                _ => None,
            })
            .expect("private left shift");
        *mem = MirMem::FixedZeroPage(MirFixedZpSlot(0x82));
        assert!(!factors::scratch_private(&p, helper, &memory));
        for source in [
            "BYTE a,b=$82 CARD c,d PROC Main() c=CARD(a)*40 d=b RETURN",
            "BYTE a BYTE POINTER ptr CARD c,d PROC Main() c=CARD(a)*40 d=ptr^ RETURN",
        ] {
            let (p, memory) = build(source, Standalone);
            assert_eq!(calls(&p, helper), 1);
            assert!(!factors::scratch_private(&p, helper, &memory));
        }
    }

    fn constants() -> Mir6502Config {
        Mir6502Config {
            enable_constant_byte_products: true,
            enable_inline_byte_products: false,
            ..Mir6502Config::optimized()
        }
    }

    #[atari_test::case]
    fn one_group_replays_the_generic_winner_without_another_home_search() {
        for (body, runtime, widened) in [
            ("c=a*40 d=24*b", Standalone, false),
            ("c=CARD(a)*40 d=24*CARD(b)", Standalone, true),
            (
                "c=CARD(a)*40 d=24*CARD(b) e=CARD(a)*24 f=CARD(b)*40",
                ActionCart,
                true,
            ),
        ] {
            if atari_test::standalone_only!() && runtime != Standalone {
                continue;
            }
            let config = constants();
            let n = nir(body);
            let generic = Mir6502Config {
                enable_constant_byte_products: false,
                ..config.clone()
            };
            let mut reference = Mir6502Trace::default();
            let before =
                mir6502::generate_output_with_trace(&n, 0x3000, &generic, runtime, &mut reference)
                    .unwrap();
            let mut trace = Mir6502Trace::default();
            let after =
                mir6502::generate_output_with_trace(&n, 0x3000, &config, runtime, &mut trace)
                    .unwrap();
            let old = &reference.manifest()["work"];
            let new = &trace.manifest()["work"];
            let events = trace
                .events()
                .into_iter()
                .filter(|e| {
                    e.kind.starts_with("constant-byte")
                        || e.data["stage"] == "constant-byte-products"
                })
                .collect::<Vec<_>>();
            assert_eq!(new["constant_byte_product_trials"], 1, "{body} {events:?}");
            assert_eq!(new["constant_byte_product_resumes"], 1);
            assert_eq!(new["widened_byte_product_trials"].is_number(), widened);
            assert_eq!(new["parameter_home_trials"], old["parameter_home_trials"]);
            assert_eq!(
                new["materializations"],
                old["materializations"].as_u64().unwrap() + 1
            );
            assert!(
                crate::codegen::format_load_file(&after).len()
                    < crate::codegen::format_load_file(&before).len(),
                "{body} {events:?}"
            );
            let program = mir6502::materialize_program_with_origin_and_runtime(
                mir6502::lower_program(&n).unwrap(),
                &config,
                0x3000,
                runtime,
            )
            .unwrap();
            assert_eq!(calls(&program, MirRuntimeHelper::MulByte), 0);
            let helper = MirRuntimeHelper::MulByteShiftAdd { shift: 3 };
            assert_eq!(
                calls(&program, helper),
                if runtime == Standalone { 2 } else { 4 }
            );
            let reported = Mir6502Config {
                peephole_report: MirPeepholeReportMode::Aggregate,
                ..config.clone()
            };
            let mut reports = Mir6502Trace::default();
            assert_eq!(
                after,
                mir6502::generate_output_with_trace(&n, 0x3000, &reported, runtime, &mut reports)
                    .unwrap()
            );
            assert_eq!(
                reports.manifest()["work"]["constant_byte_product_reports"],
                1
            );
            let mut short = Mir6502Trace::new(mir6502::trace::TraceOptions {
                max_bytes: 32,
                ..Default::default()
            });
            assert_eq!(
                after,
                mir6502::generate_output_with_trace(&n, 0x3000, &config, runtime, &mut short)
                    .unwrap()
            );
            assert_eq!(
                after,
                mir6502::generate_output_with_config_and_runtime(&n, 0x3000, &config, runtime)
                    .unwrap()
            );
        }
    }

    #[atari_test::case]
    fn ineligible_groups_keep_the_generic_program_without_replay() {
        for (body, runtime) in [
            ("c=CARD(a)*40", ActionCart),
            ("c=a*40 d=b*12", Standalone),
            ("c=a*48", Standalone),
            ("c=a*40 d=b*a", Standalone),
            ("c=CARD(a)*40 d=w*40", Standalone),
            ("c=a*40 d=w*40", Standalone),
        ] {
            if atari_test::standalone_only!() && runtime != Standalone {
                continue;
            }
            let config = constants();
            let input = nir(body);
            let mut trace = Mir6502Trace::default();
            let output =
                mir6502::generate_output_with_trace(&input, 0x3000, &config, runtime, &mut trace)
                    .unwrap();
            assert!(
                trace.manifest()["work"]["constant_byte_product_trials"].is_null(),
                "{body}"
            );
            let generic = Mir6502Config {
                enable_constant_byte_products: false,
                ..config
            };
            assert_eq!(
                output,
                mir6502::generate_output_with_config_and_runtime(&input, 0x3000, &generic, runtime)
                    .unwrap()
            );
        }
    }

    #[atari_test::case]
    fn incomplete_reordered_or_uncosted_replays_cannot_replace_the_winner() {
        let n = nir("c=a*40 d=b*24");
        let source = mir6502::lower_program(&n).unwrap();
        let lower = |enabled| {
            mir6502::materialize_program_with_origin_and_runtime(
                source.clone(),
                &Mir6502Config {
                    enable_constant_byte_products: enabled,
                    ..constants()
                },
                0x3000,
                Standalone,
            )
            .unwrap()
        };
        let baseline = lower(false);
        let candidate = lower(true);
        assert_eq!(calls(&baseline, MirRuntimeHelper::MulByte), 2);
        let helper = MirRuntimeHelper::MulByteShiftAdd { shift: 3 };
        assert_eq!(calls(&candidate, helper), 2);
        let run = |alternative: Option<&MirProgram>, cost, checkpoint: bool| {
            select(
                source.clone(),
                &constants(),
                &Trace::disabled(),
                |_, _, _| Ok(((&baseline, Some(100)), checkpoint.then_some(&source))),
                |input| input,
                |_, _, _, _| Ok((alternative.ok_or_else(Vec::new)?, cost)),
                |(p, _)| p,
                |(_, bytes)| *bytes,
                |_, _| Ok(()),
            )
            .unwrap()
            .0 == &baseline
        };
        assert!(!run(Some(&candidate), Some(99), true));
        assert!(run(Some(&candidate), Some(99), false));
        assert!(run(None, Some(99), true));
        for cost in [None, Some(100), Some(101)] {
            assert!(run(Some(&candidate), cost, true));
        }
        let mut partial = candidate.clone();
        let ops = &mut partial.routines[0].blocks[0].ops;
        let sites = ops
            .iter()
            .enumerate()
            .filter_map(|(i, op)| matches!(op, MirOp::RuntimeHelper { .. }).then_some(i))
            .collect::<Vec<_>>();
        let [a, b] = sites[..] else { panic!() };
        ops.swap(a, b);
        ops.swap(a - 1, b - 1);
        assert!(run(Some(&partial), Some(99), true));
        partial.routines[0].blocks[0].ops.remove(b);
        assert!(run(Some(&partial), Some(99), true));
    }

    fn paired(body: &str, runtime: Runtime, general: usize, byte: usize, saves: bool) {
        let n = nir(body);
        let on = Mir6502Config {
            enable_constant_byte_products: false,
            ..Mir6502Config::optimized()
        };
        let off = Mir6502Config {
            enable_widened_byte_products: false,
            ..on.clone()
        };
        let baseline =
            mir6502::generate_output_with_config_and_runtime(&n, 0x3000, &off, runtime).unwrap();
        let mut session = Mir6502Trace::new(Default::default());
        let output =
            mir6502::generate_output_with_trace(&n, 0x3000, &on, runtime, &mut session).unwrap();
        assert_eq!(session.manifest()["work"]["widened_byte_product_trials"], 1);
        assert_eq!(
            session.manifest()["work"]["widened_byte_product_resumes"],
            1
        );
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
        assert_eq!(
            calls(&program, MirRuntimeHelper::Mul),
            general,
            "{body} {runtime:?}"
        );
        assert_eq!(
            calls(&program, MirRuntimeHelper::MulByte),
            byte,
            "{body} {runtime:?}"
        );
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

    #[atari_test::case]
    fn captured_peer_uses_the_same_grouped_trial_as_a_redundant_cast() {
        for runtime in [Standalone, ActionCart] {
            if atari_test::standalone_only!() && runtime != Standalone {
                continue;
            }
            let config = Mir6502Config::optimized();
            let build = |rhs: &str| {
                let mut trace = Mir6502Trace::default();
                let n = nir(&format!(
                    "c=CARD(a)*{rhs} d=CARD(b)*{rhs} e=CARD(a+1)*{rhs} f=CARD(b+1)*{rhs}"
                ));
                let output =
                    mir6502::generate_output_with_trace(&n, 0x3000, &config, runtime, &mut trace)
                        .unwrap();
                assert_eq!(trace.manifest()["work"]["widened_byte_product_trials"], 1);
                crate::codegen::format_load_file(&output)
            };
            assert_eq!(build("b"), build("CARD(b)"));
        }
    }

    #[atari_test::case]
    fn one_core_replay_preserves_accepted_placement_and_reported_output() {
        let n = lower(
            "BYTE a CARD result
             BYTE FUNC Scan(BYTE POINTER p,q BYTE k) p==+1 q==+1 RETURN(p^+q^+k)
             CARD FUNC Hold(CARD keep) Scan(1536,1600,1) RETURN(keep+1)
             PROC Main() result=Hold(1)+CARD(a)*40 RETURN",
        );
        let config = Mir6502Config {
            enable_small_leaf_inlining: false,
            ..Mir6502Config::optimized()
        };
        let mut control = Mir6502Trace::default();
        let off = Mir6502Config {
            enable_widened_byte_products: false,
            ..config.clone()
        };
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
        assert_eq!(
            b["materializations"],
            a["materializations"].as_u64().unwrap() + 1
        );
        assert_eq!(b["parameter_home_trials"], a["parameter_home_trials"]);
        assert!(
            crate::codegen::format_load_file(&after).len()
                < crate::codegen::format_load_file(&before).len()
        );
        let report = Mir6502Config {
            peephole_report: MirPeepholeReportMode::Aggregate,
            ..config
        };
        let reported =
            mir6502::generate_output_with_config_and_runtime(&n, 0x41c7, &report, Standalone)
                .unwrap();
        assert_eq!(after, reported);
    }

    #[atari_test::case]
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
            if atari_test::standalone_only!() && runtime != Standalone {
                continue;
            }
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

    #[atari_test::case]
    fn without_a_checkpoint_rebuild_from_the_original_source() {
        let n = nir("c=CARD(a)*40");
        let config = Mir6502Config {
            enable_parameter_home_selection: false,
            ..constants()
        };
        let mut trial = Mir6502Trace::default();
        let output =
            mir6502::generate_output_with_trace(&n, 0x3000, &config, Standalone, &mut trial)
                .unwrap();
        assert_eq!(trial.manifest()["work"]["widened_byte_product_rebuilds"], 1);
        assert!(trial.manifest()["work"]["constant_byte_product_trials"].is_null());
        let reference = mir6502::generate_output_with_config_and_runtime(
            &n,
            0x3000,
            &Mir6502Config {
                enable_constant_byte_products: false,
                ..Mir6502Config::optimized()
            },
            Standalone,
        )
        .unwrap();
        assert_eq!(output, reference);
    }

    #[atari_test::case]
    fn disabled_and_strength_reduced_products_do_not_start_a_trial() {
        for (body, enabled) in [
            ("c=CARD(a)*8", true),
            ("c=CARD(a)*511", true),
            ("c=w*CARD(a)", true),
            ("c=CARD(a)*40", false),
        ] {
            let config = Mir6502Config {
                enable_peepholes: enabled,
                ..Mir6502Config::optimized()
            };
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

    fn inline() -> Mir6502Config {
        Mir6502Config {
            enable_inline_byte_products: true,
            ..constants()
        }
    }

    #[atari_test::case]
    fn inline_compares_once_against_the_current_winner() {
        for (body, runtime) in [
            ("c=a*7", Standalone),
            ("c=7*a", Standalone),
            ("b=a*20+1", Standalone),
            ("b=CARD(a)*20+1", ActionCart),
            ("b=CARD(a)*20+1 d=w*a", ActionCart),
        ] {
            if atari_test::standalone_only!() && runtime != Standalone {
                continue;
            }
            let config = inline();
            let input = nir(body);
            let mut reference = Mir6502Trace::default();
            let baseline = mir6502::generate_output_with_trace(
                &input,
                0x4101,
                &Mir6502Config {
                    enable_inline_byte_products: false,
                    ..config.clone()
                },
                runtime,
                &mut reference,
            )
            .unwrap();
            let mut trace = Mir6502Trace::default();
            let after =
                mir6502::generate_output_with_trace(&input, 0x4101, &config, runtime, &mut trace)
                    .unwrap();
            let work = &trace.manifest()["work"];
            let events = trace
                .events()
                .into_iter()
                .filter(|e| {
                    e.kind.starts_with("inline-byte") || e.data["stage"] == "inline-byte-products"
                })
                .collect::<Vec<_>>();
            assert_eq!(work["inline_byte_product_trials"], 1, "{body} {events:?}");
            assert!(
                work["inline_byte_product_selected"].as_u64().unwrap_or(0) > 0,
                "{body} {events:?}"
            );
            assert_eq!(
                work["parameter_home_trials"],
                reference.manifest()["work"]["parameter_home_trials"]
            );
            assert!(
                crate::codegen::format_load_file(&after).len()
                    < crate::codegen::format_load_file(&baseline).len()
            );
            let p = mir6502::materialize_program_with_origin_and_runtime(
                mir6502::lower_program(&input).unwrap(),
                &config,
                0x4101,
                runtime,
            )
            .unwrap();
            assert_eq!(calls(&p, MirRuntimeHelper::MulByte), 0, "{body}");
            assert_eq!(
                calls(&p, MirRuntimeHelper::Mul),
                usize::from(body.contains("w*a")),
                "{body}"
            );
            let mut report = Mir6502Trace::new(mir6502::trace::TraceOptions {
                max_bytes: 1,
                ..Default::default()
            });
            let reported = mir6502::generate_output_with_trace(
                &input,
                0x4101,
                &Mir6502Config {
                    peephole_report: MirPeepholeReportMode::Aggregate,
                    ..config
                },
                runtime,
                &mut report,
            )
            .unwrap();
            assert_eq!(after, reported);
            assert_eq!(report.manifest()["work"]["inline_byte_product_reports"], 1);
        }
    }

    #[atari_test::case]
    fn inline_skips_live_workspace_and_unprofitable_groups() {
        for src in [
            "BYTE a,b=$82 CARD c,d PROC Main() c=a*7 d=b RETURN",
            "BYTE a,b CARD c,d PROC Main() c=a*7 d=a*b RETURN",
            "BYTE a,b CARD c,d PROC Main() c=a*40 d=b*24 RETURN",
            "BYTE a,b CARD c,d PROC Main() c=a*7 d=7*b RETURN",
            "BYTE a,b CARD c,d PROC Main() c=CARD(a)*8 RETURN",
        ] {
            let input = lower(src);
            let mut trace = Mir6502Trace::default();
            let result = mir6502::generate_output_with_trace(
                &input,
                0x3000,
                &inline(),
                Standalone,
                &mut trace,
            )
            .unwrap();
            assert!(
                trace.manifest()["work"]["inline_byte_product_trials"].is_null(),
                "{src}"
            );
            assert_eq!(
                result,
                mir6502::generate_output_with_config_and_runtime(
                    &input,
                    0x3000,
                    &Mir6502Config {
                        enable_inline_byte_products: false,
                        ..inline()
                    },
                    Standalone
                )
                .unwrap()
            );
        }
    }

    #[atari_test::case]
    fn inline_profitability_accounts_for_direct_word_results() {
        let n = nir("c=a*7 d=b*255");
        for direct in [false, true] {
            let config = Mir6502Config {
                enable_direct_word_results: direct,
                ..inline()
            };
            let mut trace = Mir6502Trace::default();
            let after =
                mir6502::generate_output_with_trace(&n, 0x4101, &config, Standalone, &mut trace)
                    .unwrap();
            assert_eq!(trace.manifest()["work"]["inline_byte_product_trials"], 1);
            let before = mir6502::generate_output_with_config_and_runtime(
                &n,
                0x4101,
                &Mir6502Config {
                    enable_inline_byte_products: false,
                    ..config
                },
                Standalone,
            )
            .unwrap();
            let selected = &trace.manifest()["work"]["inline_byte_product_selected"];
            if direct {
                assert_eq!(selected, 2);
                assert!(crate::codegen::format_load_file(&after).len()
                    < crate::codegen::format_load_file(&before).len());
            } else {
                assert!(selected.is_null());
                assert_eq!(before, after);
            }
        }
    }

    #[atari_test::case]
    fn inline_requires_continuation_replacement_and_two_physical_proofs() {
        let n = nir("c=a*7");
        let source = mir6502::lower_program(&n).unwrap();
        let lower = |enabled| {
            mir6502::materialize_program_with_origin_and_runtime(
                source.clone(),
                &Mir6502Config {
                    enable_inline_byte_products: enabled,
                    ..inline()
                },
                0x3000,
                Standalone,
            )
            .unwrap()
        };
        let old = lower(false);
        let new = lower(true);
        assert_ne!(old, new);
        let wins = |checkpoint: bool, replay: Option<&MirProgram>, bytes, sound| {
            let result = select(
                source.clone(),
                &inline(),
                &Trace::disabled(),
                |_, _, _| Ok(((&old, Some(100)), checkpoint.then_some(&source))),
                |input| input,
                |_, _, _, changed| {
                    assert!(changed.is_some());
                    Ok((replay.ok_or_else(Vec::new)?, bytes))
                },
                |(p, _)| p,
                |(_, n)| *n,
                |(p, _), _| {
                    if *p == &old || sound {
                        Ok(())
                    } else {
                        Err("alias")
                    }
                },
            )
            .unwrap();
            result.0 == &new
        };
        assert!(wins(true, Some(&new), Some(99), true));
        assert!(!wins(false, Some(&new), Some(99), true));
        assert!(!wins(true, Some(&new), Some(99), false));
        assert!(!wins(true, None, None, true));
        assert!(!wins(true, Some(&old), Some(99), true));
        for n in [None, Some(100), Some(101)] {
            assert!(!wins(true, Some(&new), n, true));
        }
    }
}

/// Resolve a source opportunity against the actual helper boundary. An
/// arbitrary multiply or an unrelated captured literal cannot occupy a slot.
pub(super) fn estimate(
    source: Option<&MirProgram>, image: &MirProgram, sites: &[RoutineId],
    config: &Mir6502Config, trace: &Trace,
) -> Option<(Vec<RoutineId>, i64)> {
    let calls: Vec<_> = image.routines.iter().filter(|r| sites.contains(&r.id))
        .flat_map(|r| r.blocks.iter().flat_map(|b| &b.ops)
            .filter(|op| matches!(op, MirOp::RuntimeHelper { helper: MirRuntimeHelper::Mul, .. }))
            .map(move |_| r.id)).collect();
    if !calls.is_empty() {
        // At most one redundant high-byte immediate per widened input.
        // Do not assume the previous implementation disappears.
        let bytes = 2 * calls.len() as i64;
        return Some((calls, bytes));
    }
    let input = source?;
    if config.enable_constant_byte_products &&
        let Ok(group) = factors::group(image, MirRuntimeHelper::MulByte) {
        return Some((group.sites.iter().map(|s| s.0).collect(), group.sites.len() as i64 * 2));
    }
    if config.enable_inline_byte_products && let Ok(plan) = inline::propose(input,image,trace) {
        return Some((plan.sites.iter().map(|s| s.owner).collect(), plan.sites.len() as i64 * 3));
    }
    None
}
