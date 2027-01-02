use super::*;
use crate::{compiler::OptimizationGoal, runtime::Runtime};

fn scheduled(trace: Trace) -> Trace {
    let mut trace = ordered(trace, Some(Capture::default()));
    trace.callee_first = true;
    trace
}

#[atari_test::case]
fn standalone_callee_first_size_relinks_once_per_group_and_checks_the_winner() {
    // Repeated indexed accesses, two long branches to a common exit and a
    // loop with a movable test each admit one linked group.
    let n = mir::selection::transaction_tests::source(&format!(
        "CARD POINTER table
         BYTE k=$600,a=$601 CARD out=$604,other=$606
         BYTE ARRAY flags(8192)=$8000
         CARD first=$610, stride=$612, j=$E4
         PROC Touch() k==+1 RETURN
         PROC Read() Touch() out=table(k) RETURN
         PROC Main() table=$70F1 Read() other=table(k) table(k)=out+1
           IF k#1 AND k#2 THEN {} FI a==+3
           j=first WHILE j<=8191 DO flags(j)=0 j==+stride OD
         RETURN",
        "a==+1 ".repeat(56)
    ));
    let cfg = Mir6502Config {
        optimization_goal: OptimizationGoal::Size,
        ..Mir6502Config::optimized()
    };
    let mut stock = Trace::disabled();
    stock.planned = true;
    let reference = mir::run_request(&n, 0x3000, &cfg, Runtime::Standalone, &stock).unwrap();
    for fault in [None, Some("late-conflict")] {
        let session = Mir6502Trace::default();
        let trace = scheduled(session.context());
        let tx = trace.transaction.as_ref().unwrap();
        tx.fault.set(fault);
        let out = mir::generate_request(&n, 0x3000, &cfg, Runtime::Standalone, &trace).unwrap();
        let w = &session.manifest()["work"];
        assert!(tx.fault.get().is_none());
        if fault.is_some() {
            assert_eq!(w["zp_fallbacks"], 1);
            assert!(out == reference);
        } else {
            assert_eq!(w["zp_verified_images"], 1);
            assert_eq!(w["materializations"], 1);
            assert_eq!(w["callee_first_visits"], n.routines.len());
            for pass in [
                "outline_trials",
                "branch_sharing_trials",
                "loop_layout_trials",
            ] {
                assert_eq!(w[pass], 1, "{pass}");
            }
            assert_eq!(w["plan_layout_solves"], 4);
            assert_eq!(w["byte_encodings"], 4);
        }
    }
}

#[atari_test::case]
fn standalone_callee_first_size_plans_widened_byte_products_before_lowering() {
    use MirRuntimeHelper::{Mul, MulByte};
    use OptimizationGoal::{Balanced, Size};

    for (goal, enabled, product, expected) in [
        (Size, true, "CARD(a)*CARD(b)", MulByte),
        (Size, true, "w*CARD(b)", Mul),
        (Size, false, "CARD(a)*CARD(b)", Mul),
        (Balanced, true, "CARD(a)*CARD(b)", Mul),
    ] {
        let n = mir::selection::transaction_tests::source(&format!(
            "BYTE a=$6E0,b=$6E2 CARD w=$6E4,p=$600,answer=$604
             CARD FUNC Hold(CARD keep) p={product} RETURN(keep+1)
             PROC Main() answer=Hold(w) RETURN"
        ));
        let cfg = Mir6502Config {
            optimization_goal: goal,
            enable_widened_byte_products: enabled,
            ..Mir6502Config::optimized()
        };
        let session = Mir6502Trace::default();
        let trace = scheduled(session.context());
        mir::run_request(&n, 0x3000, &cfg, Runtime::Standalone, &trace).unwrap();
        let tx = trace.transaction.as_ref().unwrap();
        let image = tx.homes.as_ref().unwrap().final_program.get().unwrap();
        let hold = &image.routines[0];
        assert!(
            tx.assignment
                .get()
                .unwrap()
                .arithmetic
                .contains_key(&hold.id)
        );
        let helpers: Vec<_> = hold
            .blocks
            .iter()
            .flat_map(|b| &b.ops)
            .filter_map(|op| match op {
                MirOp::RuntimeHelper { helper, .. } => Some(*helper),
                _ => None,
            })
            .collect();
        assert_eq!(helpers, [expected], "{goal:?} {product}");
        let w = &session.manifest()["work"];
        assert_eq!(w["materializations"], 1);
        assert!(w["widened_byte_product_trials"].is_null());
        assert_eq!(
            w["planned_widened_products"].as_u64().unwrap_or(0),
            u64::from(expected == MulByte)
        );
    }
}

#[atari_test::case]
fn standalone_callee_first_size_accounts_for_shared_multipliers() {
    use MirRuntimeHelper::{Mul, MulByte};

    let cfg = Mir6502Config {
        optimization_goal: OptimizationGoal::Size,
        ..Mir6502Config::optimized()
    };
    for (other, want_byte, want_word) in [
        ("d=w*40", false, true),
        ("d=w*40 e=a*b", true, true),
        ("d=w*40 e=CARD(b)*40", true, true),
        ("d=w*8", true, false),
    ] {
        let n = mir::selection::transaction_tests::source(&format!(
            "BYTE a=$6e0,b=$6e1 CARD w=$6e2,c=$600,d=$602,e=$604
             PROC Calc() c=CARD(a)*40 RETURN
             PROC Main() Calc() {other} RETURN"
        ));
        let trace = scheduled(Trace::disabled());
        mir::run_request(&n, 0x3000, &cfg, Runtime::Standalone, &trace).unwrap();
        let tx = trace.transaction.as_ref().unwrap();
        let image = tx.homes.as_ref().unwrap().final_program.get().unwrap();
        let uses = |helper| {
            image
                .runtime_helpers
                .iter()
                .any(|decl| decl.helper == helper)
        };
        assert_eq!(uses(MulByte), want_byte, "{other}");
        assert_eq!(uses(Mul), want_word, "{other}");
    }
}

#[atari_test::case]
fn standalone_callee_first_literal_capture_keeps_other_frames_eligible() {
    let n = mir::selection::transaction_tests::source(
        "BYTE saved=$E0,src=$680,out=$681
         PROC Save=*(BYTE a) [$85 $E0] RETURN
         PROC Copy(BYTE value) out=src-value RETURN
         PROC Main() Save(src) Copy(saved) RETURN",
    );
    let trace = scheduled(Trace::disabled());
    mir::run_request(
        &n,
        0x3000,
        &Mir6502Config::optimized(),
        Runtime::Standalone,
        &trace,
    )
    .unwrap();
    let tx = trace.transaction.as_ref().unwrap();
    let image = tx.homes.as_ref().unwrap().final_program.get().unwrap();
    let copy = &image.routines[1];
    let homes = copy.frame.resident_bytes();
    assert_eq!(homes.len(), 1);
    assert_ne!(homes[0].1, MirFixedZpSlot(0xe0));
}

#[atari_test::case]
fn standalone_callee_first_kalscope_preserves_locals_across_split_table_writes() {
    use crate::codegen::CodegenSymbolScope;
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("samples/toolkit/modern/KALSCOPE.DEM");
    let source = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
    let cfg = Mir6502Config {
        optimization_goal: OptimizationGoal::Size,
        default_error_vector: true,
        ..Mir6502Config::optimized()
    };
    // A different index for the high lane breaks the proof for both pixel
    // routines. Neither can then preserve a private word in their caller.
    let mismatched = source.replace("yLocH(i)=high", "yLocH(low)=high");
    assert_ne!(source, mismatched);
    for (text, paired) in [(&source, true), (&mismatched, false)] {
        let n = mir::selection::transaction_tests::source(text);
        let session = Mir6502Trace::default();
        let trace = scheduled(session.context());
        let out = mir::run_request(&n, 0x5000, &cfg, Runtime::Standalone, &trace).unwrap();
        let work = &session.manifest()["work"];
        assert_eq!(work["zp_verified_images"], 1);
        assert_eq!(work["materializations"], 1);
        let capture = trace.transaction.as_ref().unwrap().homes.as_ref().unwrap();
        let routines = capture.input.get().unwrap().0.routines.len();
        assert_eq!(work["callee_first_visits"], routines);
        assert_eq!(work["callee_first_publications"], routines);
        let in_zp = |routine: &str, name: &str| {
            let scope = CodegenSymbolScope::Routine(routine.into());
            let slot = out
                .map
                .storage_symbols
                .iter()
                .find(|slot| slot.scope == scope && slot.name == name)
                .unwrap_or_else(|| panic!("missing {routine}.{name}"));
            u32::from(slot.address) + u32::from(slot.size) <= 256
        };
        assert_eq!(in_zp("Kal3", "i"), paired);
        if paired {
            for (routine, name) in [
                ("InitGr8", "i"),
                ("InitGr8", "j"),
                ("InitGr8", "dl"),
                ("GetParam", "resultC"),
                ("Kal3", "init"),
                ("Kal3", "c"),
                ("Kal3", "s"),
            ] {
                assert!(in_zp(routine, name), "{routine}.{name}");
            }
        }
    }
}

#[atari_test::case]
fn standalone_callee_first_fpp_workspace_preserves_independent_observers() {
    let n = mir::selection::transaction_tests::source(
        "BYTE pinned=$E1 PROC Work() RETURN PROC Main() Work() pinned=3 RETURN",
    );
    let mut p = mir::lower_program(&n).unwrap();
    let trace = scheduled(Trace::disabled());
    p.routines[0].blocks[0]
        .ops
        .push(MirAtariFppService::Multiply.call());
    let pool = Pool::shared(&p, &trace);
    let reserved = pool.scratch.as_ref().unwrap();
    assert!(pool.fpp_callers.contains(&p.routines[0].id));
    assert!(reserved.contains(&MirFixedZpSlot(0xe1)));
    assert!(!reserved.contains(&MirFixedZpSlot(0xe4)));
    assert!(MirAtariFppService::workspace().all(|b| pool.contains(b)));
    assert!(
        Pool::shared(&p, &Trace::disabled())
            .scratch
            .unwrap()
            .contains(&MirFixedZpSlot(0xe4))
    );

    // The final check must still see calls or operands removed by cleanup.
    let mut output = p.clone();
    output.routines[0].blocks[0].ops.pop();
    let mut memory = mir::analysis::record_bases::MirPhysicalMemory::default();
    memory.protect_source_storage(Some(vec![]));
    let slot = MirZpSlot(0);
    let alloc = MirZpAllocation {
        slot,
        start: MirFixedZpSlot(0xe4),
        size: 1,
    };
    output.routines[1].frame.virtual_zero_page.push(slot);
    output.routines[1]
        .frame
        .zero_page_allocations
        .push(alloc.clone());
    physical::verify_initial(&p, &output, &memory, true).unwrap();
    assert!(physical::verify_initial(&p, &output, &memory, false).is_err());
    let mut same_routine = output.clone();
    same_routine.routines[0].frame.virtual_zero_page.push(slot);
    same_routine.routines[0]
        .frame
        .zero_page_allocations
        .push(alloc);
    assert!(physical::verify_initial(&p, &same_routine, &memory, true).is_err());

    let mut explicit = p.clone();
    explicit.routines[0].blocks[0].ops.push(MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(MirMem::Absolute(0xe4)),
        width: MirWidth::Byte,
    });
    let Some(MirOp::Call { effects, .. }) = p.routines[0].blocks[0].ops.last_mut() else {
        unreachable!()
    };
    effects.memory_writes = MirMemoryEffect::None;
    // The altered call still reads the workspace but no longer matches the contract.
    for retained in [&explicit, &p] {
        let pool = Pool::shared(retained, &trace);
        assert!(pool.scratch.unwrap().contains(&MirFixedZpSlot(0xe4)));
        assert!(physical::verify_initial(retained, &output, &memory, true).is_err());
    }
}

fn linked_sample(file: &str) -> crate::nir::NirProgram {
    use crate::{compiler::linked, includes::load_compilation, linker, semantic};

    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(file);
    let loaded = load_compilation(&path, &Default::default()).unwrap();
    let model =
        semantic::analyze_compilation_with_options(&loaded, semantic::SemanticOptions::modern())
            .unwrap();
    let sem = semantic::ir::lower_compilation(&loaded, &model);
    let (sem, mut plan) =
        linker::select_semir_with_plan(&sem, linker::SemLinkPolicy::EntryReachable).unwrap();
    let (_, n) = linked::prepare(&sem, &mut plan, true).unwrap();
    n
}

#[atari_test::case]
fn standalone_callee_first_keeps_opaque_programs_inline_without_retrying() {
    let n = mir::selection::transaction_tests::source(
        "BYTE result=$600
         PROC Opaque() [$02] RETURN
         PROC Legacy() [$A5 $A2 $85 $EF] RETURN
         BYTE FUNC Read(BYTE POINTER p) RETURN(p^+1)
         PROC Main() Opaque() Legacy() result=Read($601) RETURN",
    );
    let config = Mir6502Config {
        optimization_goal: OptimizationGoal::Size,
        ..Mir6502Config::optimized()
    };
    let session = Mir6502Trace::default();
    let trace = scheduled(session.context());
    mir::run_request(&n, 0x3000, &config, Runtime::Standalone, &trace).unwrap();
    let tx = trace.transaction.as_ref().unwrap();
    let capture = tx.homes.as_ref().unwrap();
    let (_, _, pool) = capture.input.get().unwrap();
    assert!(pool.missing.is_some());
    assert!(pool.contains(0xa2));
    assert!((0xe0..=0xef).all(|b| pool.contains(b)));
    let assignment = tx.assignment.get().unwrap();
    assert!(assignment.input.is_none());
    assert!(assignment.promoted.get().unwrap().is_empty());
    let mut image = capture.final_program.get().unwrap().clone();
    for r in &image.routines {
        assert!(r.frame.resident_bytes().is_empty());
        assert!(r.frame.zero_page_allocations.is_empty());
    }
    image.routines[0].frame.zero_page_allocations.push(MirZpAllocation {
        slot: MirZpSlot(0),
        start: MirFixedZpSlot(0xe4),
        size: 1,
    });
    assert!(assignment.check(&image, &trace).is_err());
    let work = &session.manifest()["work"];
    assert_eq!(work["materializations"], 1);
    assert_eq!(work["zp_verified_images"], 1);
    assert_eq!(work["callee_first_visits"], n.routines.len());
}

#[atari_test::case]
fn standalone_callee_first_keeps_unproven_subtraction_inline_before_layout() {
    let n = linked_sample("fixtures/runtime/allocate_word_load_sharing.act");
    let config = Mir6502Config {
        optimization_goal: OptimizationGoal::Size,
        ..Mir6502Config::optimized()
    };
    let session = Mir6502Trace::default();
    let trace = scheduled(session.context());
    mir::run_request(&n, 0x3000, &config, Runtime::Standalone, &trace).unwrap();
    let capture = trace.transaction.as_ref().unwrap().homes.as_ref().unwrap();
    let image = capture.final_program.get().unwrap();
    let find = |name: &str| image.routines.iter().find(|r| r.name == name).unwrap();
    let init = find("AllocInit");
    assert!(init.frame.resident_bytes().is_empty());
    assert!(init.blocks.iter().flat_map(|b| &b.ops).any(|op| {
        matches!(op, MirOp::AbsoluteWordSubToIndirect { .. })
    }));
    for name in ["Alloc", "Free"] {
        assert!(!find(name).frame.resident_bytes().is_empty(), "{name}");
    }
    let work = &session.manifest()["work"];
    assert_eq!(work["materializations"], 1);
    assert_eq!(work["zp_verified_images"], 1);
}

#[atari_test::case]
fn standalone_callee_first_nongraphics_keeps_spills_and_wide_call_homes_in_zero_page() {
    use crate::codegen::{CodegenSymbolKind, CodegenSymbolScope};
    let n = linked_sample("samples/benchmarks/suite-nongraphics.act");
    let config = Mir6502Config {
        optimization_goal: OptimizationGoal::Size,
        ..Mir6502Config::optimized()
    };
    let session = Mir6502Trace::default();
    let trace = scheduled(session.context());
    let out = mir::run_request(&n, 0x2000, &config, Runtime::Standalone, &trace).unwrap();
    let work = &session.manifest()["work"];
    assert_eq!(work["zp_program_scans"], 1);
    assert_eq!(work["materializations"], 1);
    assert_eq!(work["zp_verified_images"], 1);
    let capture = trace.transaction.as_ref().unwrap().homes.as_ref().unwrap();
    let (_, _, pool) = capture.input.get().unwrap();
    assert_eq!(pool.fpp_callers.len(), 3);
    let image = capture.final_program.get().unwrap();
    let mut placements = Vec::new();
    for r in &image.routines {
        let mut bytes: Vec<_> = zero_page::scratch_bytes(r).collect();
        if !bytes.is_empty() {
            assert!(!pool.fpp_callers.contains(&r.id));
            bytes.sort_unstable();
            placements.push(bytes);
        }
    }
    placements.sort();
    assert_eq!(
        placements,
        [vec![0xeb, 0xee], vec![0xeb, 0xee], vec![0xeb, 0xee, 0xef]]
    );
    // Six byte loads and two uses of the same word address both leave
    // the Y staging byte free. Check the actual homes as well as size.
    for (caller, kind) in [
        ("M_BENCH_YOSHPLUS_RUN_", CodegenSymbolKind::Parameter),
        ("M_BENCH_FLOATING_REAL_RUN_", CodegenSymbolKind::Local),
    ] {
        let placed = out.map.storage_symbols.iter().any(|s| {
            s.address == 0xa2 && s.kind == kind
                && matches!(&s.scope, CodegenSymbolScope::Routine(name) if name.starts_with(caller))
        });
        assert!(placed, "missing {kind:?} at $A2 in {caller}");
    }
    assert!(crate::codegen::format_load_file(&out).len() <= 4470);
}
