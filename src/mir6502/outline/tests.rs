use super::*;
use crate::mir6502::{Mir6502Config, select_image, trace::Mir6502Trace};
use crate::runtime::Runtime;
const SOURCE: &str = "CARD POINTER table
        BYTE k=$600 CARD out=$604, other=$606
        PROC Touch() k==+1 RETURN
        PROC Read() Touch() out=table(k) RETURN
        PROC Main() table=$70F1 Read() other=table(k) table(k)=out+1 RETURN";

fn nir(src: &str) -> crate::nir::NirProgram {
    let ast = crate::parser::parse(&crate::lexer::tokenize(src).unwrap()).unwrap();
    let model =
        crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
            .unwrap();
    let sem = crate::semantic::ir::lower_program(&ast, &model);
    crate::nir::optimize_program(&crate::nir::lower_program(&sem)).unwrap()
}
fn image(src: &str) -> Executable {
    select_image(
        &nir(src),
        0x3000,
        &Mir6502Config::optimized(),
        Runtime::Standalone,
        &Trace::disabled(),
    )
    .unwrap()
}
#[test]
fn typed_group_requires_stack_space_and_valid_relocations() {
    let trace = Trace::disabled();
    let mut control = image(SOURCE);
    let plan = discover(&control, &nir(SOURCE), &trace).unwrap();
    assert_eq!(plan.sites.len(), 3);
    assert_eq!(Pattern::Scale2.savings(1), None);
    assert_eq!(Pattern::Scale2.savings(2), Some(7));
    assert_eq!(Pattern::Scale2.savings(21), Some(216));
    let offset = control
        .layout
        .as_ref()
        .unwrap()
        .outline_sites
        .values()
        .next()
        .unwrap()
        .replaced
        .as_ref()
        .unwrap()
        .start;
    let owner = plan.bodies[0].first.0;
    let mut recipe = plan.bodies[0].recipe.clone();
    recipe.pair = 0xae;
    assert!(!recipe.matches(&control, owner, offset));
    recipe.pair = plan.bodies[0].recipe.pair;
    recipe.id = SymbolId(recipe.id.0 + 1);
    assert!(!recipe.matches(&control, owner, offset));
    control.output.relocations[0].target_offset = offset as u16 + 1;
    assert!(!plan.bodies[0].recipe.matches(&control, owner, offset));
    assert!(
        discover(
            &image(&SOURCE.replace("Read() other", "other")),
            &nir(&SOURCE.replace("Read() other", "other")),
            &trace
        )
        .is_none()
    );
    assert!(
        discover(
            &image(&SOURCE.replace("$604", "$17A")),
            &nir(&SOURCE.replace("$604", "$17A")),
            &trace
        )
        .is_none()
    );
}

#[atari_test::case]
fn one_group_reuses_the_selected_baseline() {
    use crate::mir6502::trace::Mir6502Trace;
    let n = nir(SOURCE);
    for runtime in atari_test::runtimes!(Runtime).into_iter().rev() {
        let mut cfg = Mir6502Config::optimized();
        cfg.optimization_goal = OptimizationGoal::Size;
        let run = |cfg: &Mir6502Config| {
            let mut trace = Mir6502Trace::default();
            let out =
                crate::mir6502::generate_output_with_trace(&n, 0x3000, cfg, runtime, &mut trace)
                    .unwrap();
            (out, trace)
        };
        cfg.enable_address_outlining = false;
        let (old, baseline) = run(&cfg);
        cfg.enable_address_outlining = true;
        let (new, trace) = run(&cfg);
        assert_eq!(trace.manifest()["work"]["outline_trials"], 1);
        let emissions = |t: &Mir6502Trace| {
            t.manifest()["work"]["emission_invocations"]
                .as_u64()
                .unwrap()
        };
        assert_eq!(emissions(&trace), emissions(&baseline) + 1);
        assert_eq!(
            old.bytes.len(),
            new.bytes.len() + 18,
            "{:?}",
            trace
                .events()
                .iter()
                .filter(|e| e.kind == "goal-comparison")
                .collect::<Vec<_>>()
        );
        assert!(new.routine_addresses.iter().any(|r| r.name == LABEL));
        let mut short = Mir6502Trace::new(crate::mir6502::trace::TraceOptions {
            routines: vec!["Read".into()],
            max_bytes: 32,
            ..Default::default()
        });
        assert_eq!(
            crate::mir6502::generate_output_with_trace(&n, 0x3000, &cfg, runtime, &mut short)
                .unwrap(),
            new
        );
        assert_eq!(short.manifest()["status"], "truncated");
        assert_eq!(short.manifest()["work"], trace.manifest()["work"]);
        assert!(!trace.manifest()["final_snapshot"].is_null());
        for goal in [OptimizationGoal::Balanced, OptimizationGoal::Speed] {
            cfg.optimization_goal = goal;
            let (out, t) = run(&cfg);
            assert_eq!(out, old);
            assert!(t.manifest()["work"]["outline_trials"].is_null());
        }
        cfg.optimization_goal = OptimizationGoal::Size;
        cfg.enable_peepholes = false;
        assert!(run(&cfg).1.manifest()["work"]["outline_trials"].is_null());
    }
}

#[test]
fn failed_replay_keeps_the_control_and_its_trace() {
    let n = nir(SOURCE);
    let runtime = Runtime::ActionCart;
    let cfg = Mir6502Config {
        enable_address_outlining: true,
        optimization_goal: OptimizationGoal::Size,
        ..Mir6502Config::optimized()
    };
    let session = crate::mir6502::trace::Mir6502Trace::default();
    let trace = session.context();
    let control = select_image(&n, 0x3000, &cfg, runtime, &trace).unwrap();
    let (mut trial, selected) = select(control.clone(), &n, &cfg, runtime, &trace);
    let plan = &selected.unwrap().plan;
    let jsr = trial.layout.as_ref().unwrap().outline_sites[&plan.bodies[0].first]
        .full
        .end
        - 2;
    let fix = trial
        .output
        .relocations
        .iter_mut()
        .find(|r| usize::from(r.value_offset) == jsr)
        .unwrap();
    fix.addend = 1;
    assert!(plan.realized(&control, &trial).is_err());
    let mut invalid = select_image(&n, 0x3000, &cfg, runtime, &trace).unwrap();
    // An impossible retained product binding must fail even with a saving.
    Arc::get_mut(invalid.outline_proof.as_mut().unwrap())
        .unwrap()
        .shared_shift = Some(3);
    let (unchanged, rejected) = select(invalid, &n, &cfg, runtime, &trace);
    assert!(rejected.is_none());
    assert_eq!(unchanged.output, control.output);
    let mut bad = select_image(&n, 0x3000, &cfg, runtime, &trace).unwrap();
    Arc::get_mut(bad.layout.as_mut().unwrap())
        .unwrap()
        .occupied_end = None;
    let original = bad.trace_snapshot.unwrap();
    let (retained, accepted) = select(bad, &n, &cfg, runtime, &trace);
    assert!(accepted.is_none());
    assert_eq!(retained.output, control.output);
    assert_eq!(retained.trace_snapshot, Some(original));
    trace.select_final_artifact(retained.trace_snapshot);
    assert_eq!(session.manifest()["final_snapshot"], original);
    assert!(
        session
            .events()
            .iter()
            .any(|e| e.kind == "goal-comparison" && e.data["reason"] == "declined-occupied-extent")
    );
}

#[atari_test::case]
fn shortening_an_if_arm_relaxes_the_branch_over_the_group() {
    let src = SOURCE.replace(
        "other=table(k) table(k)=out+1",
        &format!("IF k#0 THEN {} FI k==+1", "other=table(k) ".repeat(6)),
    );
    let n = nir(&src);
    let generate = |enabled| {
        let config = Mir6502Config {
            optimization_goal: OptimizationGoal::Size,
            enable_address_outlining: enabled,
            ..Mir6502Config::optimized()
        };
        crate::mir6502::generate_output_with_config_and_runtime(
            &n,
            0x30f7,
            &config,
            Runtime::Standalone,
        )
        .unwrap()
    };
    let (before, after) = (generate(false), generate(true));
    assert!(after.routine_addresses.iter().any(|r| r.name == LABEL));
    assert_eq!(
        before.bytes.len() - after.bytes.len(),
        Pattern::Scale2.savings(7).unwrap() + 3
    );
}

#[test]
#[ignore = "requires MADS assembler on PATH or ACTIONC_MADS"]
fn outlined_mads_reconstruction_relocation_lf_crlf() {
    use crate::runtime::Runtime;
    let dir = std::env::temp_dir().join(format!("actionc-outline-mads-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (source, origins) in [
        (SOURCE, [0x3000, 0x41c7]),
        (MIXED, [0x2c00, 0x2e00]),
        (ALL_FORMS, [0x2c00, 0x2e00]),
        (BYTE_CALL, [0x2c00, 0x2e00]),
        (FIXED_LANES, [0x2c00, 0x2e00]),
        (WORDS, [0x2c00, 0x2e00]),
        (ZP_HOMES, [0x2c00, 0x2e00]),
        (SHIFTS, [0x2c00, 0x2e00]),
    ] {
        let n = nir(source);
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            let config = Mir6502Config {
                enable_address_outlining: true,
                optimization_goal: OptimizationGoal::Size,
                ..Mir6502Config::optimized()
            };
            let outputs = origins.map(|origin| {
                let out = crate::mir6502::generate_output_with_config_and_runtime(
                    &n, origin, &config, runtime,
                )
                .unwrap();
                if [SOURCE, MIXED, ALL_FORMS].contains(&source) {
                    assert!(out.routine_addresses.iter().any(|r| r.name == LABEL));
                } else {
                    assert!(
                        out.routine_addresses
                            .iter()
                            .any(|r| r.name.starts_with("ACTIONC.OUTLINE."))
                    );
                }
                if source == MIXED {
                    assert!(out.routine_addresses.iter().any(|r| r.name == COPY_LABEL));
                }
                out
            });
            for (index, origin) in origins.into_iter().enumerate() {
                let listing =
                    crate::compiler::artifacts::format_listing_with_source(&outputs[0], "")
                        .replace("\r\n", "\n")
                        .replace(
                            &format!("ACTIONC_ORIGIN = ${:04X}", origins[0]),
                            &format!("ACTIONC_ORIGIN = ${origin:04X}"),
                        );
                for crlf in [false, true] {
                    let name = format!("{runtime:?}-{origin:x}-{crlf}");
                    let asm = dir.join(format!("{name}.asm"));
                    let xex = dir.join(format!("{name}.xex"));
                    std::fs::write(
                        &asm,
                        if crlf {
                            listing.replace('\n', "\r\n")
                        } else {
                            listing.clone()
                        },
                    )
                    .unwrap();
                    let result = std::process::Command::new(
                        std::env::var_os("ACTIONC_MADS").unwrap_or_else(|| "mads".into()),
                    )
                    .arg(&asm)
                    .arg(format!("-o:{}", xex.display()))
                    .arg("-s")
                    .output()
                    .unwrap();
                    assert!(
                        result.status.success(),
                        "{} {}",
                        String::from_utf8_lossy(&result.stdout),
                        String::from_utf8_lossy(&result.stderr)
                    );
                    assert_eq!(
                        std::fs::read(&xex).unwrap(),
                        crate::codegen::format_load_file(&outputs[index])
                    );
                }
            }
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}
fn size() -> Mir6502Config {
    Mir6502Config {
        optimization_goal: OptimizationGoal::Size,
        ..Mir6502Config::optimized()
    }
}

#[atari_test::case]
fn retained_call_requires_original_key_block_target_opcode_and_unique_fixup() {
    let n = nir(SOURCE);
    let cfg = size();
    let runtime = Runtime::Standalone;
    let trace = Trace::disabled();
    let control = select_image(&n, 0x3000, &cfg, runtime, &trace).unwrap();
    for fault in 0..9 {
        let (mut trial, selected) = select(control.clone(), &n, &cfg, runtime, &trace);
        let plan = &selected.unwrap().plan;
        let (&(owner, _, _), site) = plan.sites.first_key_value().unwrap();
        let witness = site.witness;
        let MirSite::Op { block, op_index } = witness.site else {
            panic!()
        };
        let key = (owner, block, op_index);
        let layout = Arc::get_mut(trial.layout.as_mut().unwrap()).unwrap();
        let pc = layout.calls.direct[&key].1.start;
        let fix = trial
            .output
            .relocations
            .iter()
            .position(|f| usize::from(f.value_offset) == pc + 1)
            .unwrap();
        match fault {
            0 => {
                layout.calls.direct.remove(&key);
            }
            1 => layout.calls.direct.get_mut(&key).unwrap().0 = owner,
            2 => trial.output.bytes[pc] = 0x4c,
            3 => trial.output.bytes[pc + 1] ^= 1,
            4 => trial.output.relocations[fix].target_offset ^= 1,
            5 => trial.output.relocations[fix].addend = 1,
            6 => trial.output.relocations.push(trial.output.relocations[fix]),
            7 => {
                layout
                    .blocks
                    .iter_mut()
                    .find(|(r, b, _)| (*r, *b) == (owner, block))
                    .unwrap()
                    .2
                    .start = pc + 1
            }
            _ => {
                layout.calls.entries.remove(&witness.target);
            }
        }
        assert_eq!(
            plan.realized(&control, &trial),
            Err("invalid-linked-call"),
            "fault {fault}"
        );
    }
    let mut broken = control;
    Arc::get_mut(broken.layout.as_mut().unwrap())
        .unwrap()
        .calls
        .direct
        .clear();
    let session = Mir6502Trace::default();
    let (unchanged, selection) = select(broken.clone(), &n, &cfg, runtime, &session.context());
    assert!(selection.is_none());
    assert_eq!(unchanged.output, broken.output);
    assert_eq!(unchanged.trace_snapshot, broken.trace_snapshot);
    assert!(
        session
            .events()
            .iter()
            .any(|e| e.kind == "outline-discovery"
                && e.data["invalid_linked_call"] == 3
                && e.data["no_stack_witness"] == 3)
    );
}

#[atari_test::case]
fn rotation_with_a_missing_original_call_keeps_the_outlined_image() {
    use crate::mir6502::{FinalImage, finalize_image, loop_layout};
    let n = nir(&format!(
        "BYTE ARRAY flags(8192)=$8000
        CARD first=$0608, stride=$060A, cursor=$E4
        {} cursor=first
        WHILE cursor<=8191 DO flags(cursor)=0 cursor==+stride OD RETURN",
        TWO_TABLES.strip_suffix("RETURN").unwrap()
    ));
    let cfg = size();
    let rt = Runtime::Standalone;
    let session = Mir6502Trace::default();
    let trace = session.context();
    let control = select_image(&n, 0x3000, &cfg, rt, &trace).unwrap();
    let plan = discover(&control, &n, &trace).unwrap();
    assert_eq!(plan.bodies.len(), 2);
    let (outlined, selection) = try_plan(control, &n, &cfg, rt, &trace, Arc::new(plan));
    let selection = selection.unwrap();
    for corrupt in [false, true] {
        let result = loop_layout::select(
            outlined.clone(),
            cfg.optimization_goal,
            &trace,
            Some(&selection.plan),
            None,
            |p, t| {
                let mut trial =
                    finalize_image(&n, p, 0x3000, rt, t, FinalImage::Outlined(&selection))?;
                if corrupt {
                    Arc::get_mut(trial.layout.as_mut().unwrap())
                        .unwrap()
                        .calls
                        .direct
                        .clear();
                }
                Ok(trial)
            },
        );
        if corrupt {
            assert_eq!(result.output, outlined.output);
            assert_eq!(result.trace_snapshot, outlined.trace_snapshot);
            assert!(session.events().iter().any(
                |e| e.kind == "loop-layout-group" && e.data["reason"] == "invalid-linked-call"
            ));
        } else {
            assert_ne!(result.output.bytes, outlined.output.bytes);
            selection.plan.check_image(&result).unwrap();
        }
    }
}

#[test]
fn observable_commands_require_verified_empty_entry_and_dominating_call() {
    use crate::nir::{NirRoutinePlacement, ParamId};
    let src = SOURCE.replace("PROC Read()", "PROC Read=*()");
    let n = nir(&src);
    let img = image(&src);
    let r = img
        .program
        .routines
        .iter()
        .find(|r| r.abi == MirRoutineAbi::ActionObservable)
        .unwrap();
    let trace = Trace::disabled();
    assert_eq!(discover(&img, &n, &trace).unwrap().sites.len(), 3);
    let typed = nir(&src
        .replace("Read=*()", "Read=*(BYTE x)")
        .replace(" Read() other", " Read(0) other"));
    let byte = typed
        .routines
        .iter()
        .find_map(|r| r.signature.params.first())
        .unwrap();
    for fault in 0..10 {
        let mut r = r.clone();
        let mut n = n.clone();
        let decl = n.routines.iter_mut().find(|d| d.id.0 == r.id.0).unwrap();
        match fault {
            0 => {
                decl.entry.placement =
                    NirRoutinePlacement::Absolute(crate::target::AddressValue::code(0x4000))
            }
            1 => decl.entry.placement = NirRoutinePlacement::Relocatable,
            2 => decl.entry.external = true,
            3 => decl.entry.program = true,
            4 => decl.signature.params.push(byte.clone()),
            5 => decl.signature.variadic = Some(byte.clone()),
            6 => n.routines.clear(),
            7 => r.frame.direct_parameter_abi = None,
            8 => r.frame.contains_source_asm = true,
            _ => r.blocks[0].ops.push(MirOp::SArgsCapture {
                generated: None,
                first_param: ParamId(0),
                byte_count: 1,
                effects: MirEffects::default(),
            }),
        }
        assert!(!entry::command(&n, &r), "fault {fault}");
    }
    let bypass = src.replace("Touch() out=", "IF k#0 THEN Touch() FI out=");
    assert_eq!(
        discover(&image(&bypass), &nir(&bypass), &trace)
            .unwrap()
            .sites
            .len(),
        2
    );
}

#[atari_test::case]
fn entry_references_reject_interior_targets_stale_bytes_and_missing_halves() {
    let source = SOURCE.replace("PROC Read()", "PROC Read=*()").replace(
        "PROC Main()",
        "BYTE ARRAY refs(2)=[ <@Read >@Read ]\nPROC Main()",
    );
    let n = nir(&source);
    let cfg = size();
    let runtime = Runtime::Standalone;
    let trace = Trace::disabled();
    let control = select_image(&n, 0x3000, &cfg, runtime, &trace).unwrap();
    let (trial, selection) = select(control.clone(), &n, &cfg, runtime, &trace);
    let plan = &selection.unwrap().plan;
    let id = control
        .program
        .routines
        .iter()
        .find(|r| r.abi == MirRoutineAbi::ActionObservable)
        .unwrap()
        .id;
    let entry = trial.layout.as_ref().unwrap().calls.entries[&id];
    for fault in 0..5 {
        let mut bad = trial.clone();
        let out = &mut bad.output;
        let index = out
            .relocations
            .iter()
            .position(|f| {
                usize::from(f.target_offset) == entry && f.kind == CodegenRelocationKind::Low8
            })
            .unwrap();
        let fix = &mut out.relocations[index];
        match fault {
            0 => fix.addend = 1,
            1 => fix.target_offset += 1,
            2 => out.bytes[usize::from(fix.value_offset)] ^= 1,
            3 => fix.kind = CodegenRelocationKind::Relative8,
            _ => {
                out.relocations.remove(index);
            }
        }
        assert_eq!(
            plan.realized(&control, &bad),
            Err("changed-entry-references"),
            "fault {fault}"
        );
    }
}

const ARGUMENTS: &str = "CARD POINTER table
    BYTE k=$600 CARD out=$604, other=$606
    PROC Consume=*(CARD x,y) out=x other=y RETURN
    PROC Read=*() Consume(table(k),table(k+1)) k==+1 RETURN
    PROC Main() table=$70F1 Read() RETURN";

#[atari_test::case]
fn two_setups_share_one_later_call_even_inside_a_skippable_loop() {
    let repeated = ARGUMENTS
        .replace("Read=*() Consume", "Read=*() WHILE k#0 DO Consume")
        .replace("k==+1 RETURN", "k==-1 OD RETURN");
    for src in [ARGUMENTS, &repeated] {
        let n = nir(src);
        let trace = Trace::disabled();
        let control = select_image(&n, 0x3000, &size(), Runtime::Standalone, &trace).unwrap();
        let plan = discover(&control, &n, &trace)
            .unwrap_or_else(|| panic!("{:?}", control.layout.as_ref().unwrap().outline_sites));
        let calls: Vec<_> = plan.sites.values().map(|s| s.witness).collect();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0], calls[1]);
        assert_eq!(calls[0].kind, stack::Kind::Later);
        let (trial, selection) = select(control.clone(), &n, &size(), Runtime::Standalone, &trace);
        assert!(selection.is_some());
        assert_eq!(control.output.bytes.len(), trial.output.bytes.len() + 7);
        let second = plan.sites.last_key_value().unwrap().0;
        let end = trial.layout.as_ref().unwrap().outline_sites[second]
            .full
            .end;
        for fault in 0..4 {
            let mut bad = trial.clone();
            match fault {
                0 => bad.output.bytes[end - 2] ^= 1,
                1 => bad
                    .output
                    .relocations
                    .retain(|fix| usize::from(fix.value_offset) != end - 2),
                2 => {
                    let MirSite::Op { block, op_index } = calls[0].site else {
                        panic!()
                    };
                    let call = bad.layout.as_ref().unwrap().calls.direct
                        [&(second.0, block, op_index)]
                        .1
                        .start;
                    bad.output.bytes[call..call + 3].fill(0xea);
                }
                _ => bad.output.bytes[end] = 0x48,
            }
            assert!(plan.realized(&control, &bad).is_err(), "fault {fault}");
        }
    }
}

#[test]
fn optional_and_tail_calls_do_not_establish_capacity() {
    let optional = ARGUMENTS.replace(
        "Consume(table(k),table(k+1)) k==+1",
        "out=table(k) other=table(k+1) IF k#0 THEN Consume(out,other) k==+1 FI",
    );
    let tail = ARGUMENTS.replace(" k==+1 RETURN", " RETURN");
    for src in [optional, tail] {
        let control = image(&src);
        assert_eq!(control.layout.as_ref().unwrap().outline_sites.len(), 2);
        assert!(discover(&control, &nir(&src), &Trace::disabled()).is_none());
    }
}

#[test]
fn later_witness_requires_instruction_boundaries_and_stack_neutral_fallthrough() {
    let n = nir(ARGUMENTS);
    let control = image(ARGUMENTS);
    let plan = discover(&control, &n, &Trace::disabled()).unwrap();
    let (&key, site) = plan.sites.last_key_value().unwrap();
    let witness = site.witness;
    let end = control.layout.as_ref().unwrap().outline_sites[&key]
        .full
        .end;
    let MirSite::Op { block, op_index } = witness.site else {
        panic!()
    };
    let call = control.layout.as_ref().unwrap().calls.direct[&(key.0, block, op_index)]
        .1
        .start;
    for op in [0x02, 0xd0, 0x4c, 0x60, 0x48, 0x28, 0x9a, 0xba, 0x20] {
        let mut bad = control.clone();
        bad.output.bytes[end] = op;
        assert!(
            plan.check_calls(&bad, &BTreeSet::new()).is_err(),
            "opcode {op:#x}"
        );
    }
    // A JSR opcode in the operand of an absolute load is not an instruction.
    let mut bad = control.clone();
    bad.output.bytes[end..call].fill(0xc8);
    bad.output.bytes[call - 1] = 0xad;
    assert!(plan.check_calls(&bad, &BTreeSet::new()).is_err());
    let owner = control
        .program
        .routines
        .iter()
        .find(|r| r.id == key.0)
        .unwrap();
    for fault in 0..3 {
        let mut r = owner.clone();
        let ops = &mut r.blocks.iter_mut().find(|b| b.id == block).unwrap().ops;
        let MirOp::Call { effects, .. } = &mut ops[op_index] else {
            panic!()
        };
        match fault {
            0 => effects.clobbers.sp = true,
            1 => effects.stack_depth_delta = Some(1),
            _ => ops.insert(
                op_index,
                MirOp::SArgsCapture {
                    generated: None,
                    first_param: crate::nir::ParamId(0),
                    byte_count: 1,
                    effects: MirEffects::default(),
                },
            ),
        }
        assert!(stack::Owner::new(&r, &n, &control).is_none());
    }
}

#[test]
fn later_calls_do_not_cross_implicit_call_boundaries_or_cover_unreachable_sites() {
    let n = nir(ARGUMENTS);
    let image = image(ARGUMENTS);
    let plan = discover(&image, &n, &Trace::disabled()).unwrap();
    let (&(owner, block, index), call) = plan.sites.first_key_value().unwrap();
    let MirSite::Op { op_index, .. } = call.witness.site else {
        panic!()
    };
    let mut r = image
        .program
        .routines
        .iter()
        .find(|r| r.id == owner)
        .unwrap()
        .clone();
    r.abi = MirRoutineAbi::Action;
    let here = MirSite::Op {
        block,
        op_index: index,
    };
    let witness = |r: &MirRoutine, site| stack::Owner::new(r, &n, &image).unwrap().witness(site);
    assert_eq!(witness(&r, here), Some(call.witness));
    let mut dead = r.blocks.iter().find(|b| b.id == block).unwrap().clone();
    dead.id = MirBlockId(1000);
    dead.terminator = MirTerminator::Return;
    r.blocks.push(dead);
    assert_eq!(
        witness(
            &r,
            MirSite::Op {
                block: MirBlockId(1000),
                op_index: index
            }
        ),
        None
    );
    for boundary in [
        MirOp::SArgsCapture {
            generated: None,
            first_param: crate::nir::ParamId(0),
            byte_count: 1,
            effects: MirEffects::default(),
        },
        MirOp::RuntimeHelper {
            helper: MirRuntimeHelper::MulByte,
            factor: None,
            args: vec![],
            result: None,
            additional_results: vec![],
            effects: MirEffects::default(),
        },
    ] {
        let mut interrupted = r.clone();
        interrupted
            .blocks
            .iter_mut()
            .find(|b| b.id == block)
            .unwrap()
            .ops
            .insert(op_index, boundary);
        assert_eq!(witness(&interrupted, here), None);
    }
}

const TWO_TABLES: &str = "CARD POINTER table, names
    BYTE k=$600 CARD out=$604, other=$606
    PROC Consume=*(CARD x,y) out=x other=y RETURN
    PROC Read=*() Consume(table(k),names(k+1)) k==+1 RETURN
    PROC Main() table=$70F1 names=$75F0 Read() out=table(k) other=names(k) RETURN";

#[test]
fn indexed_sites_keep_full_extents_and_stable_tie_order() {
    assert_eq!(Extent::indexed(5..19, false).replaced, Some(5..19));
    assert_eq!(Extent::indexed(5..18, false).replaced, None);
    assert_eq!(Extent::indexed(5..11, true).replaced, Some(8..11));
    let control = image(TWO_TABLES);
    let mut plan = discover(&control, &nir(TWO_TABLES), &Trace::disabled()).unwrap();
    let recipes: BTreeSet<_> = control
        .program
        .routines
        .iter()
        .flat_map(|r| &r.blocks)
        .flat_map(|b| (0..b.ops.len()).filter_map(|i| Recipe::at(&b.ops, i)))
        .collect();
    assert_eq!(recipes.len(), 2);
    assert_eq!(&plan.bodies[0].recipe, recipes.first().unwrap());
    assert_eq!(plan.sites.len(), 4);
    let key = plan.bodies[0].first;
    let ops = &control
        .program
        .routines
        .iter()
        .find(|r| r.id == key.0)
        .unwrap()
        .blocks
        .iter()
        .find(|b| b.id == key.1)
        .unwrap()
        .ops;
    assert!(plan.binding(&key, ops).unwrap().is_some());
    plan.sites.get_mut(&key).unwrap().count += 1;
    assert!(plan.binding(&key, ops).is_err());
    let singles = TWO_TABLES.replace("out=table(k) other=names(k)", "");
    assert!(discover(&image(&singles), &nir(&singles), &Trace::disabled()).is_none());
}

#[atari_test::case]
fn separate_bodies_require_their_own_bindings_and_balanced_returns() {
    let n = nir(TWO_TABLES);
    let cfg = size();
    let rt = Runtime::Standalone;
    let session = Mir6502Trace::default();
    let trace = session.context();
    let control = select_image(&n, 0x3000, &cfg, rt, &trace).unwrap();
    let plan = discover(&control, &n, &trace).unwrap();
    assert_eq!(plan.bodies.len(), 2);
    let later: Vec<_> = plan
        .sites
        .iter()
        .filter(|(_, s)| s.witness.kind == stack::Kind::Later)
        .collect();
    assert_eq!(later.len(), 2);
    assert_eq!(later[0].1.witness, later[1].1.witness);
    assert_ne!(later[0].1.body, later[1].1.body);
    let attempt = |p| try_plan(control.clone(), &n, &cfg, rt, &trace, Arc::new(p));
    let (trial, selection) = attempt(plan.clone());
    assert!(
        selection.is_some(),
        "{:?}",
        session
            .events()
            .iter()
            .filter(|e| e.kind == "goal-comparison")
            .collect::<Vec<_>>()
    );
    assert_eq!(trial.output.bytes.len() + 14, control.output.bytes.len());
    let operand = |key: &Key| trial.layout.as_ref().unwrap().outline_sites[key].full.end - 2;
    let (a, b) = (operand(later[0].0), operand(later[1].0));
    for fault in 0..9 {
        let mut bad = trial.clone();
        let out = &mut bad.output;
        let fix = |pc| {
            out.relocations
                .iter()
                .position(|f| usize::from(f.value_offset) == pc)
                .unwrap()
        };
        let (x, y) = (fix(a), fix(b));
        match fault {
            0 => {
                out.bytes.swap(a, b);
                out.bytes.swap(a + 1, b + 1);
                let tmp = out.relocations[x].target_offset;
                out.relocations[x].target_offset = out.relocations[y].target_offset;
                out.relocations[y].target_offset = tmp;
            }
            1 => out.relocations.push(out.relocations[y]),
            2 => out.relocations[y].target_offset += 1,
            3 => *out.bytes.last_mut().unwrap() = 0xea,
            4 => out.map.routine_ranges.last_mut().unwrap().name.push('x'),
            5 => {
                let mut f = out.relocations[y];
                f.value_offset -= 1;
                f.target_offset = 0;
                out.relocations.push(f);
            }
            6 => {
                let mut f = out.relocations[y];
                f.value_offset = 1;
                f.target_offset += 1;
                out.relocations.push(f);
            }
            7 => {
                let mut f = out.relocations[y];
                f.value_offset = out.bytes.len() as u16 - 1;
                f.kind = CodegenRelocationKind::Low8;
                f.target_offset = 0;
                out.relocations.push(f);
            }
            _ => {
                out.relocations.remove(y);
            }
        }
        assert!(plan.realized(&control, &bad).is_err(), "fault {fault}");
    }
    for fault in 0..3 {
        let mut bad = plan.clone();
        match fault {
            0 => bad.bodies[1].label = "actionc_outline_scale2".into(),
            1 => {
                bad.bodies[1].label = control.output.routine_addresses[0]
                    .name
                    .to_ascii_lowercase()
            }
            _ => bad.sites.get_mut(later[1].0).unwrap().body = later[0].1.body,
        }
        let (image, accepted) = attempt(bad);
        assert!(accepted.is_none());
        assert_eq!(image.output, control.output);
        assert_eq!(image.trace_snapshot, control.trace_snapshot);
    }
}

#[atari_test::case]
fn discovery_prices_only_proved_sites_and_commits_one_trial() {
    let n = nir(TWO_TABLES);
    let cfg = size();
    let rt = Runtime::Standalone;
    let control = select_image(&n, 0x3000, &cfg, rt, &Trace::disabled()).unwrap();
    let session = Mir6502Trace::default();
    let trace = session.context();
    let (trial, selection) = select(control.clone(), &n, &cfg, rt, &trace);
    let selected = selection.unwrap();
    assert_eq!(trial.output.bytes.len() + 14, control.output.bytes.len());
    assert_eq!(session.manifest()["work"]["outline_trials"], 1);
    let events = session.events();
    let data = &events
        .iter()
        .find(|e| e.kind == "outline-discovery")
        .unwrap()
        .data;
    assert_eq!(data["groups"], 2);
    assert_eq!(data["sites"], 4);
    assert_eq!(data["later_sites"], 2);
    assert_eq!(data["estimated_saving"], 14);
    for b in data["bodies"].as_array().unwrap() {
        assert_eq!(b["kind"], "Scale2");
        assert_eq!(b["sites"], 2);
        assert_eq!(b["estimated_saving"], 7);
    }

    let mut reversed = control.clone();
    reversed.program.routines.reverse();
    let reordered = discover(&reversed, &n, &Trace::disabled()).unwrap();
    assert_eq!(reordered.bodies[0].recipe, selected.plan.bodies[0].recipe);

    // Remove the physical evidence for just one site of the first recipe.
    let mut bad = control;
    let key = selected
        .plan
        .sites
        .iter()
        .find(|(_, s)| s.body == 0 && s.witness.kind == stack::Kind::Prior)
        .unwrap()
        .0;
    let start = bad.layout.as_ref().unwrap().outline_sites[key]
        .replaced
        .as_ref()
        .unwrap()
        .start;
    bad.output.bytes[start] ^= 1;
    let remaining = discover(&bad, &n, &Trace::disabled()).unwrap();
    assert_eq!(remaining.bodies.len(), 1);
    assert_eq!(remaining.bodies[0].recipe, selected.plan.bodies[1].recipe);
    assert_eq!(remaining.estimated, 7);
    assert_eq!(Pattern::Scale2.savings(usize::MAX), None);
}

#[test]
fn duplicate_physical_evidence_cancels_the_proposal() {
    let mut control = image(SOURCE);
    let n = nir(SOURCE);
    let plan = discover(&control, &n, &Trace::disabled()).unwrap();
    let mut keys = plan.sites.keys().rev();
    let last = *keys.next().unwrap();
    let previous = *keys.next().unwrap();
    assert_eq!((last.0, last.1), (previous.0, previous.1));
    let sites = &mut Arc::get_mut(control.layout.as_mut().unwrap())
        .unwrap()
        .outline_sites;
    sites.insert(last, sites[&previous].clone());
    assert!(discover(&control, &n, &Trace::disabled()).is_none());
}

const COPIES: &str = "BYTE POINTER p
    BYTE k=$600,out=$601,other=$602
    PROC Touch() k==+1 RETURN
    PROC Read=*() Touch() out=p(1) RETURN
    PROC Main() p=$70FF Read() other=p(2) RETURN";

const MIXED: &str = "CARD POINTER table
    BYTE POINTER p
    BYTE k=$600,u=$601,v=$602 CARD out=$604,other=$606
    PROC Consume=*(CARD x,BYTE y) out=x u=y RETURN
    PROC Read=*() Consume(table(k),p(1)) k==+1 RETURN
    PROC Main() table=$70F1 p=$75FF Read() other=table(k) v=p(2) k=p(3) RETURN";

#[atari_test::case]
fn copies_can_win_alone_or_share_a_later_call_with_an_indexed_group() {
    for source in [COPIES, MIXED] {
        let n = nir(source);
        let cfg = size();
        let rt = Runtime::Standalone;
        let session = Mir6502Trace::default();
        let trace = session.context();
        let control = select_image(&n, 0x3000, &cfg, rt, &trace).unwrap();
        let (trial, selection) = select(control.clone(), &n, &cfg, rt, &trace);
        let plan = &selection
            .unwrap_or_else(|| {
                panic!(
                    "{:?} {:?}",
                    control.layout.as_ref().unwrap().outline_sites,
                    session
                        .events()
                        .iter()
                        .filter(|e| matches!(e.kind, "outline-discovery" | "goal-comparison"))
                        .collect::<Vec<_>>()
                )
            })
            .plan;
        assert_eq!(plan.bodies[0].label, COPY_LABEL);
        if source == MIXED {
            assert_eq!(plan.bodies[1].label, LABEL);
            assert_eq!(plan.estimated, 17);
            let calls: Vec<_> = plan
                .sites
                .values()
                .filter(|s| s.witness.kind == stack::Kind::Later)
                .collect();
            assert_eq!(calls.len(), 2);
            assert_eq!(calls[0].witness, calls[1].witness);
            assert_ne!(calls[0].body, calls[1].body);
        } else {
            assert_eq!(plan.bodies.len(), 1);
            assert_eq!(plan.estimated, 3);
            assert_eq!(trial.output.bytes.len() + 3, control.output.bytes.len());
        }
        for (key, site) in &plan.sites {
            if site.body != 0 {
                continue;
            }
            assert_eq!(site.count, 4);
            assert_eq!(
                control.layout.as_ref().unwrap().outline_sites[key]
                    .full
                    .len(),
                10
            );
            assert_eq!(
                trial.layout.as_ref().unwrap().outline_sites[key].full.len(),
                3
            );
        }
        assert_eq!(session.manifest()["work"]["outline_trials"], 1);
    }
}

#[test]
fn copy_windows_require_both_global_lanes_and_private_scratch() {
    use crate::nir::{LocalId, ParamId};
    let mut image = image(COPIES);
    let plan = discover(&image, &nir(COPIES), &Trace::disabled()).unwrap();
    let body = &plan.bodies[0];
    let (owner, block, i) = body.first;
    let ops = &image
        .program
        .routines
        .iter()
        .find(|r| r.id == owner)
        .unwrap()
        .blocks
        .iter()
        .find(|b| b.id == block)
        .unwrap()
        .ops;
    let window = ops[i..i + 4].to_vec();
    let key = |ops: &[MirOp]| Recipe::at(ops, 0);
    assert_eq!(key(&window).unwrap(), body.recipe);
    assert!(key(&window[..3]).is_none());
    let mut adjacent = [window.clone(), window.clone()].concat();
    assert_eq!(Recipe::at(&adjacent, 4), key(&window));
    adjacent.insert(1, window[0].clone());
    assert!(key(&adjacent).is_none());
    for pair in [0xac, 0xae, 0xaa, 0xad] {
        let mut changed = window.clone();
        for lane in [0, 1] {
            let MirOp::Store { dst, .. } = &mut changed[1 + 2 * lane] else {
                panic!()
            };
            *dst = MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(pair + lane as u8)));
        }
        assert_eq!(
            key(&changed).map(|r| r.pair),
            matches!(pair, 0xac | 0xae).then_some(pair)
        );
    }
    for mem in [
        MirMem::Global {
            id: SymbolId(body.recipe.id.0 + 1),
            offset: 1,
        },
        MirMem::Global {
            id: body.recipe.id,
            offset: 0,
        },
        MirMem::Absolute(0x4567),
        MirMem::Spill {
            id: MirSpillId(0),
            offset: 1,
        },
        MirMem::Local {
            id: LocalId(0),
            offset: 1,
        },
        MirMem::Param {
            id: ParamId(0),
            offset: 1,
        },
    ] {
        let mut changed = window.clone();
        let MirOp::Load { src, .. } = &mut changed[2] else {
            panic!()
        };
        *src = MirAddr::Direct(mem);
        assert!(key(&changed).is_none());
    }
    let mut changed = window.clone();
    changed.swap(0, 2);
    assert!(key(&changed).is_none());
    let MirOp::Store { src, .. } = &mut changed[1] else {
        panic!()
    };
    *src = MirValue::Def(MirDef::Reg(MirReg::X));
    changed.swap(0, 2);
    assert!(key(&changed).is_none());
    let start = image.layout.as_ref().unwrap().outline_sites[&body.first]
        .full
        .start;
    for offset in [1, 6] {
        let mut bad = image.clone();
        let fix = bad
            .output
            .relocations
            .iter_mut()
            .find(|r| usize::from(r.value_offset) == start + offset)
            .unwrap();
        fix.addend = 1;
        assert!(!body.recipe.matches(&bad, owner, start));
    }
    image
        .memory
        .global(body.recipe.id, image.output.origin, 2, false);
    assert!(!body.recipe.matches(&image, owner, start));
}

const SCALAR: &str = "BYTE x, y, z
    PROC SetValues() x=3 y=4 z=5 RETURN
    PROC Main() SetValues() x=3 y=4 z=5 SetValues() RETURN";

fn control_image(source: &str) -> Executable {
    select_image(
        &nir(source),
        0x3000,
        &size(),
        Runtime::Standalone,
        &Trace::disabled(),
    )
    .unwrap()
}

#[test]
fn scalar_evidence_belongs_to_the_selected_size_image() {
    use sequence::Index;
    let control = control_image(SCALAR);
    let layout = control.layout.as_ref().unwrap();
    assert!(control.outline_proof.is_some());
    assert!(layout.outline_sites.is_empty());
    assert!(image(SCALAR).layout.unwrap().sharing.is_none());
    let index = Index::new(&control).unwrap();
    let mut verified = 0;
    for (&key, range) in layout.sharing.as_ref().unwrap() {
        let r = control
            .program
            .routines
            .iter()
            .find(|r| r.id == key.0)
            .unwrap();
        let b = r.blocks.iter().find(|b| b.id == key.1).unwrap();
        if let Some(instr) = index.instruction(key, &b.ops[key.2]) {
            assert!(!index.interior(range.clone()));
            assert_eq!(instr.width(), range.len());
            let mut damaged = control.clone();
            damaged.output.bytes[range.start] ^= 1;
            assert!(
                Index::new(&damaged)
                    .unwrap()
                    .instruction(key, &b.ops[key.2])
                    .is_none()
            );
            verified += 1;
        }
    }
    assert!(verified >= 4, "{verified} verified in {:?}", layout.sharing);
}

const TAILS: &str = "BYTE k=$600,out=$601
BYTE FUNC Pick(BYTE v)
  IF v=1 THEN RETURN(0) FI
  IF v=3 THEN RETURN(0) FI
  IF v=5 THEN RETURN(0) FI
  IF v=7 THEN RETURN(0) FI
RETURN(1)
PROC Main() out=Pick(k) RETURN";

#[test]
fn bounded_matcher_retains_a_single_proved_tail_without_address_recipes() {
    let n = nir(TAILS);
    let mut image = control_image(TAILS);
    let find =
        |image: &Executable| sharing::Sharing::discover(image, &n, &Plan::default()).unwrap();
    let result = find(&image);
    assert_eq!(result.groups.len(), 1);
    let group = &result.groups[0];
    assert_eq!((group.count, group.saving), (4, 6));
    let pc = image.layout.as_ref().unwrap().sharing.as_ref().unwrap()[&group.first].start;
    image.output.relocations[0].target_offset = (pc + 1) as u16;
    assert_eq!(find(&image).groups[0].count, 3);
}

fn shared(src: &str) -> (Executable, Executable, Arc<Plan>) {
    let before = control_image(src);
    let (after, selection) = select(
        before.clone(),
        &nir(src),
        &size(),
        Runtime::Standalone,
        &Trace::disabled(),
    );
    (
        before,
        after,
        selection.expect("expected a profitable plan").plan,
    )
}

#[test]
fn shared_returns_redirect_to_the_exact_anchor_without_adding_a_call() {
    let (before, mut after, plan) = shared(TAILS);
    assert_eq!(before.output.bytes.len() - after.output.bytes.len(), 6);
    assert_eq!(
        before.output.routine_addresses.len(),
        after.output.routine_addresses.len()
    );
    let key = plan.extra.sites.keys().nth(1).unwrap();
    let pc = after.layout.as_ref().unwrap().sharing.as_ref().unwrap()[key].start;
    assert_eq!(after.output.bytes[pc], 0x4c);
    after.output.bytes[pc + 1] ^= 1;
    assert_eq!(plan.check_image(&after), Err("invalid-redirect"));
}

const CROSS: &str = "BYTE k=$600,out=$601
BYTE FUNC First(BYTE v)
  IF v=1 THEN RETURN(6) FI
RETURN(1)
BYTE FUNC Second(BYTE v)
  IF v=2 THEN RETURN(6) FI
RETURN(2)
PROC Main() out=First(k) out=Second(k) RETURN";

#[test]
fn cross_routine_returns_preserve_entries_and_require_equal_result_abi() {
    let (mut before, after, plan) = shared(CROSS);
    let g = &plan.extra.groups[0];
    assert!(plan.extra.sites.keys().any(|k| k.0 != g.first.0));
    assert_eq!(
        before.output.map.routine_signatures,
        after.output.map.routine_signatures
    );
    assert_eq!(before.output.bytes.len() - after.output.bytes.len(), 2);
    let r = before
        .program
        .routines
        .iter_mut()
        .find(|r| r.id == g.first.0)
        .unwrap();
    r.direct_result_abi = Some(MirDirectResultAbi::Scalar(MirAbiIntegerWidth::Word));
    assert_eq!(
        plan.extra.check(&before, false),
        Err("changed-sharing-site")
    );
    assert!(discover(&before, &nir(CROSS), &Trace::disabled()).is_none());
}

const LEAF: &str = "BYTE k=$600,out=$601
BYTE x,y,z
PROC Touch() k==+1 RETURN
PROC Main() Touch()
 x=3 y=4 z=5 out=11
 x=3 y=4 z=5 out=12
 x=3 y=4 z=5 out=13
RETURN";

#[test]
fn scalar_leaf_has_its_own_original_stack_witness_and_verified_body() {
    let (before, mut after, plan) = shared(LEAF);
    assert_eq!(plan.helpers().count(), 1);
    assert_eq!(before.output.bytes.len() - after.output.bytes.len(), 20);
    assert!(plan.extra.sites.values().all(|s| s.witness.is_some()));
    let start =
        usize::from(after.output.routine_addresses.last().unwrap().address - after.output.origin);
    after.output.bytes[start] ^= 1;
    assert_eq!(plan.check_image(&after), Err("invalid-scalar-body"));
    let plain = LEAF.replace("Main() Touch()", "Main()");
    assert!(discover(&control_image(&plain), &nir(&plain), &Trace::disabled()).is_none());
}

const DIRECT: &str = "BYTE k=$600,out=$601
BYTE x,y,z
PROC Sink(BYTE a,b,c) x=a y=b z=c RETURN
PROC Main()
 IF k=1 THEN Sink(1,2,3) out=11 FI
 IF k=2 THEN Sink(1,2,3) out=12 FI
 IF k=3 THEN Sink(1,2,3) out=13 FI
RETURN
";

#[test]
fn shared_call_ends_in_the_original_callee_without_an_extra_return() {
    let (before, mut after, plan) = shared(DIRECT);
    let (_, _, _, callee) = plan.helpers().next().unwrap();
    let target = after.layout.as_ref().unwrap().calls.entries[&callee.unwrap()];
    let pc = after.output.bytes.len() - 3;
    assert!(sequence::Index::new(&after).unwrap().word(pc, 0x4c, target));
    assert_eq!(before.output.bytes.len() - after.output.bytes.len(), 9);
    after
        .output
        .relocations
        .iter_mut()
        .find(|f| usize::from(f.value_offset) == pc + 1)
        .unwrap()
        .addend = 1;
    assert_eq!(plan.check_image(&after), Err("invalid-callee-jump"));
}

const ALL_FORMS: &str = include_str!("../../../tests/fixtures/outline_mixed.act");

#[atari_test::case]
fn one_plan_binds_all_forms_and_rolls_back_a_failed_final_group() {
    let (control, after, plan) = shared(ALL_FORMS);
    assert_eq!(plan.bodies.len(), 2);
    let groups = &plan.extra.groups;
    assert!(groups.iter().any(|g| g.sequence.end.tail()));
    assert!(groups.iter().any(|g| g.sequence.end == sharing::End::Leaf));
    assert!(
        groups
            .iter()
            .any(|g| matches!(g.sequence.end, sharing::End::Call(_)))
    );
    assert!(after.output.bytes.len() < control.output.bytes.len());
    let mut broken = (*plan).clone();
    broken
        .extra
        .sites
        .values_mut()
        .find(|s| s.witness.is_some())
        .unwrap()
        .witness = None;
    let (kept, selected) = try_plan(
        control.clone(),
        &nir(ALL_FORMS),
        &size(),
        Runtime::Standalone,
        &Trace::disabled(),
        Arc::new(broken),
    );
    assert!(selected.is_none());
    assert_eq!(kept.output, control.output);
    assert_eq!(kept.trace_snapshot, control.trace_snapshot);
}

#[test]
fn an_open_end_excludes_helpers_before_ranking_retained_tails() {
    let mut image = control_image(ALL_FORMS);
    image
        .program
        .routines
        .last_mut()
        .unwrap()
        .blocks
        .last_mut()
        .unwrap()
        .terminator = MirTerminator::Unreachable;
    let plan = discover(&image, &nir(ALL_FORMS), &Trace::disabled()).unwrap();
    assert!(plan.bodies.is_empty());
    assert_eq!(plan.helpers().count(), 0);
    assert!(plan.extra.groups.iter().any(|g| g.sequence.end.tail()));
}

const BYTE_CALL: &str = include_str!("../../../tests/fixtures/outline_byte_call.act");

#[test]
fn arithmetic_target_is_checked_at_its_linked_entry_on_every_replay() {
    let (before, after, plan) = shared(BYTE_CALL);
    let id = plan.helpers().find_map(|(_, _, _, id)| id).unwrap();
    assert_eq!(before.output.bytes.len() - after.output.bytes.len(), 5);
    let layout = after.layout.as_ref().unwrap();
    let start = layout.calls.entries[&id];
    let end = layout.blocks.iter().find(|b| b.0 == id).unwrap().2.end;
    assert_eq!(after.output.bytes[end - 1], 0x60);
    for (offset, code) in [(start, 0xba), (start, 0x48), (start, 0x20), (end - 1, 0xea)] {
        let mut bad = after.clone();
        bad.output.bytes[offset] = code;
        assert_eq!(plan.check_image(&bad), Err("changed-final-callee"));
    }
    let mut stack = after.clone();
    let store = stack.output.bytes[start..end]
        .windows(3)
        .position(|w| w == [0x8d, 4, 6])
        .unwrap();
    stack.output.bytes[start + store + 2] = 1;
    assert_eq!(plan.check_image(&stack), Err("changed-final-callee"));
    drop(stack);
    let mut bad = after;
    Arc::get_mut(bad.layout.as_mut().unwrap())
        .unwrap()
        .calls
        .entries
        .insert(id, start + 1);
    assert_eq!(plan.check_image(&bad), Err("invalid-callee-jump"));
}

const FIXED_LANES: &str = include_str!("../../../tests/fixtures/outline_fixed_lanes.act");

#[test]
fn shared_argument_lanes_keep_their_slot_owner_and_store_order() {
    let (before, after, plan) = shared(FIXED_LANES);
    let mut helpers = plan.helpers();
    let (_, (r, b, i), n, None) = helpers.next().unwrap() else {
        panic!("expected argument leaf")
    };
    assert!(helpers.next().is_none());
    let routine = before.program.routines.iter().find(|f| f.id == r).unwrap();
    let ops = &routine
        .blocks
        .iter()
        .find(|block| block.id == b)
        .unwrap()
        .ops;
    let index = sequence::Index::new(&before).unwrap();
    let mut lanes = Vec::new();
    for at in i..i + n {
        let op = &ops[at];
        if let MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(slot)),
            ..
        } = op
        {
            lanes.push(slot.0);
            let ins = index.instruction((r, b, at), op).unwrap();
            assert!(ins.accepts(r, op));
            if slot.0 == 0xa4 {
                assert!(!ins.accepts(RoutineId(r.0 + 1), op));
                for other in [
                    MirMem::FixedZeroPage(MirFixedZpSlot(0xa3)),
                    MirMem::Absolute(0xa4),
                ] {
                    let mut bad = op.clone();
                    let MirOp::Store { dst, .. } = &mut bad else {
                        unreachable!()
                    };
                    *dst = MirAddr::Direct(other);
                    assert!(!ins.accepts(r, &bad));
                }
            }
        }
    }
    assert_eq!(lanes, [0xa3, 0xa4]);
    assert!(after.output.bytes.len() < before.output.bytes.len());
}

const WORDS: &str = include_str!("../../../tests/fixtures/outline_words.act");

#[test]
fn arithmetic_ranges_retain_carry_and_relocated_operands() {
    let (before, after, plan) = shared(WORDS);
    let mut found = BTreeSet::new();
    let index = sequence::Index::new(&before).unwrap();
    let ops = before.layout.as_ref().unwrap().sharing.as_ref().unwrap();
    for (_, (id, block, i), n, _) in plan.helpers() {
        let r = before.program.routines.iter().find(|r| r.id == id).unwrap();
        let b = r.blocks.iter().find(|b| b.id == block).unwrap();
        for j in i..i + n {
            let key = (id, block, j);
            let op = &b.ops[j];
            let MirOp::Binary {
                op: kind, carry_in, ..
            } = op
            else {
                continue;
            };
            let chained = *carry_in == Some(MirCarryIn::FromPrevious);
            found.insert((*kind == MirBinaryOp::Add, chained));
            let record = index.instruction(key, op).unwrap();
            let range = &ops[&key];
            assert_eq!(record.width(), range.len());
            assert!(record.accepts(id, op));
            let mut changed = op.clone();
            let MirOp::Binary { carry_out, .. } = &mut changed else {
                unreachable!()
            };
            *carry_out = if *carry_out == MirCarryOut::Produce {
                MirCarryOut::Ignore
            } else {
                MirCarryOut::Produce
            };
            assert!(!record.accepts(id, &changed));
            for pc in range.clone() {
                let mut bad = before.clone();
                bad.output.bytes[pc] ^= 1;
                assert!(
                    sequence::Index::new(&bad)
                        .unwrap()
                        .instruction(key, op)
                        .is_none()
                );
            }
            let mut bad = before.clone();
            let f = bad
                .output
                .relocations
                .iter_mut()
                .find(|f| range.contains(&usize::from(f.value_offset)))
                .unwrap();
            f.addend += 1;
            assert!(
                sequence::Index::new(&bad)
                    .unwrap()
                    .instruction(key, op)
                    .is_none()
            );
        }
    }
    assert_eq!(found.len(), 4, "{found:?}");
    assert!(after.output.bytes.len() < before.output.bytes.len());
}

const ZP_HOMES: &str = include_str!("../../../tests/fixtures/outline_zp_homes.act");

#[test]
fn colored_zp_addresses_never_replace_local_identity() {
    let (before, _, plan) = shared(ZP_HOMES);
    let index = sequence::Index::new(&before).unwrap();
    let storage = &before.layout.as_ref().unwrap().storage;
    let mut matched = 0;
    for (_, (owner, block, i), n, _) in plan.helpers() {
        let r = before
            .program
            .routines
            .iter()
            .find(|r| r.id == owner)
            .unwrap();
        let b = r.blocks.iter().find(|b| b.id == block).unwrap();
        for j in i..i + n {
            let op = &b.ops[j];
            let MirOp::Load {
                src: MirAddr::Direct(m @ MirMem::Local { id, offset }),
                ..
            } = op
            else {
                continue;
            };
            let address = storage.zp_home(owner, m).unwrap();
            let ins = index.instruction((owner, block, j), op).unwrap();
            assert!(!ins.accepts(RoutineId(owner.0 + 1), op));
            let bad = MirMem::Local {
                id: *id,
                offset: u16::MAX,
            };
            assert_eq!(storage.zp_home(owner, &bad), None);
            for other in [
                MirMem::Local {
                    id: *id,
                    offset: *offset ^ 1,
                },
                MirMem::Local {
                    id: crate::nir::LocalId(id.0 + 1),
                    offset: *offset,
                },
                MirMem::FixedZeroPage(MirFixedZpSlot(address)),
                MirMem::Absolute(address.into()),
            ] {
                let mut different = op.clone();
                let MirOp::Load { src, .. } = &mut different else {
                    unreachable!()
                };
                *src = MirAddr::Direct(other);
                assert!(!ins.accepts(owner, &different));
            }
            matched += 1;
        }
    }
    assert!(matched >= 2);
}

const SHIFTS: &str = include_str!("../../../tests/fixtures/outline_shifts.act");

#[test]
fn shared_shifts_match_the_full_count_and_carry_semantics() {
    let (before, _, plan) = shared(SHIFTS);
    let index = sequence::Index::new(&before).unwrap();
    let mut found = BTreeSet::new();
    for (_, (id, block, i), n, _) in plan.helpers() {
        let r = before.program.routines.iter().find(|r| r.id == id).unwrap();
        let b = r.blocks.iter().find(|b| b.id == block).unwrap();
        for j in i..i + n {
            let op = &b.ops[j];
            if let MirOp::Binary { op: kind, .. } = op {
                assert!(!sequence::simple(op));
                let ins = index.instruction((id, block, j), op).unwrap();
                found.insert(*kind as u8);
                if matches!(kind, MirBinaryOp::Lsh | MirBinaryOp::Rsh) {
                    assert_eq!(ins.width(), 2);
                    let mut bad = op.clone();
                    let MirOp::Binary { right, .. } = &mut bad else {
                        unreachable!()
                    };
                    *right = MirValue::ConstU8(0);
                    assert!(!scalar(&bad));
                    for count in [1, 3] {
                        let MirOp::Binary { right, .. } = &mut bad else {
                            unreachable!()
                        };
                        *right = MirValue::ConstU8(count);
                        assert!(!ins.accepts(id, &bad));
                    }
                    let mut rotate = op.clone();
                    let MirOp::Binary { carry_in, .. } = &mut rotate else {
                        unreachable!()
                    };
                    *carry_in = Some(MirCarryIn::FromPrevious);
                    assert!(!ins.accepts(id, &rotate));
                    let key = (id, block, j);
                    let mut changed = before.clone();
                    let pc = before.layout.as_ref().unwrap().sharing.as_ref().unwrap()[&key].start;
                    let code = if *kind == MirBinaryOp::Lsh {
                        0x2a
                    } else {
                        0x6a
                    };
                    changed.output.bytes[pc] = code;
                    assert!(
                        sequence::Index::new(&changed)
                            .unwrap()
                            .instruction(key, &rotate)
                            .is_none()
                    );
                    changed.output.bytes[pc + 1] = code;
                    assert!(
                        sequence::Index::new(&changed)
                            .unwrap()
                            .instruction(key, &rotate)
                            .is_some()
                    );
                }
            }
        }
    }
    assert_eq!(
        found,
        BTreeSet::from([
            MirBinaryOp::And as u8,
            MirBinaryOp::Lsh as u8,
            MirBinaryOp::Rsh as u8
        ])
    );
}

#[test]
fn arithmetic_window_limit_counts_operations_instead_of_encoded_instructions() {
    let repeated = (1..=8).map(|k| format!("v{k}=k+{k} ")).collect::<String>();
    let source = format!(
        "BYTE k,seen=$601,v1,v2,v3,v4,v5,v6,v7,v8
        PROC Init() k=seen RETURN
        PROC Main() Init() {repeated} seen=1 {repeated} seen=2 {repeated} seen=3 RETURN"
    );
    let (before, _, plan) = shared(&source);
    let groups = &plan.extra.groups;
    assert!(groups.iter().all(|g| g.sequence.ops() <= 16));
    let full = groups.iter().find(|g| g.sequence.ops() == 16).unwrap();
    let mut pc = before.layout.as_ref().unwrap().sharing.as_ref().unwrap()[&full.first].start;
    let end = pc + full.sequence.width();
    let mut instructions = 0;
    while pc < end {
        let (_, _, len) = crate::codegen::decode_6502_opcode(before.output.bytes[pc]).unwrap();
        pc += len;
        instructions += 1;
    }
    assert_eq!(pc, end);
    assert!(instructions > 16);
}

#[test]
fn caller_only_shapes_do_not_qualify_the_final_target() {
    for expr in ["a&dx", "a LSH 2"] {
        let source = BYTE_CALL.replace("a+dx", expr);
        let before = control_image(&source);
        let proposed = discover(&before, &nir(&source), &Trace::disabled());
        assert!(!proposed.is_some_and(|p| p.helpers().any(|(_, _, _, target)| target.is_some())));
    }
}
