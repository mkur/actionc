// Include as a test-only child of nir::optimizer::static_arguments.
// Counterfactual measurements only. No alias, dominance or external-entry proof.
use super::*;
use crate::runtime::Runtime;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

type Choices = BTreeMap<(RoutineId, NirStorageId), NirValue>;

fn ops(r: &NirRoutine) -> impl Iterator<Item = &NirOp> {
    r.blocks.iter().flat_map(|b| &b.ops)
}
// Count bodies losing their last direct caller, separately from routine
// addresses, reachability through other roots, or actual removal.
fn targets(p: &NirProgram) -> BTreeSet<RoutineId> {
    p.routines
        .iter()
        .flat_map(ops)
        .filter_map(|op| match op {
            NirOp::Call {
                callee: NirCallee::User { id, .. },
                ..
            } => Some(*id),
            _ => None,
        })
        .collect()
}
fn lost(before: &NirProgram, after: &NirProgram) -> usize {
    let old = targets(before);
    let new = targets(after);
    after
        .routines
        .iter()
        .filter(|r| {
            !r.entry.external && !r.entry.program && old.contains(&r.id) && !new.contains(&r.id)
        })
        .count()
}

fn counts(p: &NirProgram) -> (usize, usize) {
    (
        p.routines
            .iter()
            .flat_map(|r| &r.blocks)
            .filter(|b| matches!(b.terminator, NirTerminator::Branch { .. }))
            .count(),
        p.routines
            .iter()
            .flat_map(ops)
            .filter(|op| matches!(op, NirOp::Call { .. }))
            .count(),
    )
}

fn substitute(p: &NirProgram, choices: &Choices) -> NirProgram {
    let mut copy = p.clone();
    for r in &mut copy.routines {
        let mut replacements = BTreeMap::new();
        for b in &mut r.blocks {
            b.ops.retain(|op| {
                if let NirOp::Load { dest, place, ty } = op
                    && let Some(s) = direct_storage_id(place)
                    && let Some(v @ NirValue::IntegerConst { ty: t, .. }) = choices.get(&(r.id, s))
                {
                    assert_eq!(ty.kind, NirTypeKind::Integer(*t));
                    replacements.insert(*dest, v.clone());
                    return false;
                }
                true
            });
        }
        if replacements.is_empty() {
            continue;
        }
        for b in &mut r.blocks {
            for op in &mut b.ops {
                super::super::rewrite_op_values(op, &replacements);
            }
            super::super::rewrite_terminator_values(&mut b.terminator, &replacements);
        }
        r.temps = super::super::collect_temps(&r.blocks);
    }
    verify_program(&copy).unwrap();
    super::super::optimize_program(&copy).unwrap()
}

fn candidates(
    p: &NirProgram,
    name: &str,
    details: &mut String,
) -> (Choices, Choices, usize, usize) {
    let st = analyze_program_storage(p);
    let exposed = exposed_entries(p);
    let physical = physical_writers(p);
    let mut params = Choices::new();
    let mut globals = Choices::new();
    let mut ng = 0;
    let mut np = 0;
    let mut calls = BTreeMap::<RoutineId, Vec<&[NirValue]>>::new();
    for op in p.routines.iter().flat_map(ops) {
        if let NirOp::Call {
            callee: NirCallee::User { id, .. },
            args,
            ..
        } = op
        {
            calls.entry(*id).or_default().push(args);
        }
    }
    for (r, facts) in p.routines.iter().zip(&st.routines) {
        let Some(edges) = calls.get(&r.id) else {
            continue;
        };
        if r.entry.program
            || r.entry.external
            || r.entry.placement != NirRoutinePlacement::Relocatable
            || r.entry.callee_review.is_some()
            || r.entry.abi_inputs_only_review.is_some()
            || exposed.contains(&r.id)
            || physical.contains(&r.id)
        {
            continue;
        }
        for (i, param) in r.params.iter().enumerate() {
            let Some(v @ NirValue::IntegerConst { bits, ty }) = edges[0].get(i) else {
                continue;
            };
            let id = NirStorageId::Param(param.id);
            let f = &facts.homes[&id];
            if param.storage != NirStorageClass::Scalar
                || !f.is_value_trackable()
                || f.direct_loads == 0
                || f.direct_stores != 0
                || f.address_required
                || f.address_in_data
                || f.address_taken
                || f.machine_visible
                || param.ty.kind != NirTypeKind::Integer(*ty)
                || f.direct_access_ty
                    .as_ref()
                    .is_none_or(|t| t.kind != param.ty.kind || t.width != param.ty.width)
                || !edges.iter().all(|args| args.get(i) == Some(v))
            {
                continue;
            }
            params.insert((r.id, id), v.clone());
            np += f.direct_loads;
            writeln!(
                details,
                "{name},param,{},{}.{},{bits},{},{}",
                r.name,
                r.name,
                param.name,
                edges.len(),
                f.direct_loads
            )
            .unwrap();
        }
    }
    let mut fields = 0;
    for g in &p.globals {
        if g.array.is_some() || g.backing != NirGlobalBacking::Ordinary {
            continue;
        }
        let Some(NirType {
            kind: NirTypeKind::Integer(t),
            ..
        }) = &g.ty
        else {
            continue;
        };
        let id = NirStorageId::Global(g.id);
        let mut writes = vec![];
        let mut reads = vec![];
        let mut reject = false;
        for (r, facts) in p.routines.iter().zip(&st.routines) {
            if let Some(f) = facts.homes.get(&id) {
                reject |= f.address_required
                    || f.address_taken
                    || f.machine_visible
                    || f.address_in_data
                    || f.blockers.contains(&NirPromotionBlocker::AliasedStorage)
                    || f.blockers
                        .contains(&NirPromotionBlocker::AccessTypeMismatch);
            }
            for op in ops(r) {
                match op {
                    NirOp::Store { place, src, .. } if direct_storage_id(place) == Some(id) => {
                        writes.push((r, src))
                    }
                    NirOp::Load { place, .. } if direct_storage_id(place) == Some(id) => {
                        reads.push(r)
                    }
                    NirOp::VolatileLoad { place, .. } | NirOp::VolatileStore { place, .. }
                        if direct_storage_id(place) == Some(id) =>
                    {
                        reject = true
                    }
                    _ => {}
                }
            }
        }
        let Some((_, v @ NirValue::IntegerConst { bits, ty })) = writes.first().copied() else {
            continue;
        };
        if reject
            || t != ty
            || writes.iter().any(|(_, src)| *src != v)
            || !reads
                .iter()
                .any(|r| writes.iter().any(|(w, _)| w.id != r.id))
        {
            continue;
        }
        fields += 1;
        ng += reads.len();
        let writers = writes
            .iter()
            .map(|(r, _)| r.name.as_str())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>()
            .join("+");
        writeln!(
            details,
            "{name},global,{writers},{},{bits},{},{}",
            g.name,
            writes.len(),
            reads.len()
        )
        .unwrap();
        for r in reads {
            globals.insert((r.id, id), v.clone());
        }
    }
    (params, globals, fields, ng + np)
}

fn emit(p: &NirProgram, dir: &Path, demo: &str, entry: &str, variant: &str) {
    if std::env::var("ACTIONC_VARIANT").is_ok_and(|wanted| wanted != variant) {
        return;
    }
    let folder = dir.join(variant);
    fs::create_dir_all(&folder).unwrap();
    verify_program(p).unwrap();
    fs::write(folder.join(format!("{demo}.nir")), format_program(p)).unwrap();
    for (runtime, suffix) in [
        (Runtime::ActionCart, "cart"),
        (Runtime::Standalone, "standalone"),
    ] {
        let stem = folder.join(format!("{demo}-{suffix}"));
        let out = crate::mir6502::generate_output_with_config_and_runtime(
            p,
            0x3000,
            &crate::mir6502::Mir6502Config {
                initial_error_handler_exits: true,
                ..crate::mir6502::Mir6502Config::optimized()
            },
            runtime,
        )
        .unwrap();
        let ranges = &out.map.routine_ranges;
        let address = ranges
            .iter()
            .find(|r| r.name.eq_ignore_ascii_case(entry))
            .unwrap()
            .start;
        fs::write(stem.with_extension("entry"), address.to_string()).unwrap();
        fs::write(
            stem.with_extension("xex"),
            crate::codegen::format_load_file(&out),
        )
        .unwrap();
        fs::write(
            stem.with_extension("lst"),
            crate::compiler::artifacts::format_listing_with_boundaries(&out),
        )
        .unwrap();
        fs::write(
            stem.with_extension("routines"),
            ranges
                .iter()
                .map(|r| r.name.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
        )
        .unwrap();
        eprintln!("{} {}", stem.display(), ranges.len());
    }
}

fn sort(p: &NirProgram, dir: &Path, dm1: bool, globals: &Choices) {
    let (demo, entry) = if dm1 {
        ("Sort", "SortB")
    } else {
        ("Sort2", "SortS")
    };
    let kind = p
        .globals
        .iter()
        .find(|g| g.name.eq_ignore_ascii_case("SortKind"))
        .unwrap();
    let changes = globals
        .iter()
        .filter(|((_, s), _)| *s == NirStorageId::Global(kind.id))
        .map(|(k, v)| (*k, v.clone()))
        .collect::<Choices>();
    assert_eq!(changes.len(), 2);
    // Falsify the shortcut "one literal store implies a constant". A copy
    // with the store after QuickSort still passes the candidate screen.
    let mut late = p.clone();
    let writer = late
        .routines
        .iter_mut()
        .find(|r| r.name.eq_ignore_ascii_case(entry))
        .unwrap();
    assert_eq!(writer.blocks.len(), 1);
    let block = &mut writer.blocks[0];
    assert!(
        matches!(&block.ops[0],NirOp::Store{place,..} if direct_storage_id(place)==Some(NirStorageId::Global(kind.id)))
    );
    assert!(matches!(block.ops.last(), Some(NirOp::Call { .. })));
    let store = block.ops.remove(0);
    block.ops.push(store);
    writer.temps = super::super::collect_temps(&writer.blocks);
    verify_program(&late).unwrap();
    assert_eq!(&candidates(&late, "late", &mut String::new()).1, globals);
    emit(p, dir, demo, entry, "base");
    let folded = substitute(p, &changes);
    emit(&folded, dir, demo, entry, "fold");
    // Restricted to the SORT fixture. Erase only the eight now unreferenced
    // comparator/swap leaves. Never use a direct-call census as a linker.
    let mut roots = exposed_entries(&folded);
    roots.extend(targets(&folded));
    let mut pruned = folded.clone();
    pruned.routines.retain(|r| {
        r.entry.program
            || r.entry.external
            || roots.contains(&r.id)
            || ![
                "BAscend", "BDescend", "CAscend", "CDescend", "IAscend", "IDescend", "SAscend",
                "SDescend", "BSwap", "ISwap", "CSwap",
            ]
            .iter()
            .any(|n| r.name.eq_ignore_ascii_case(n))
    });
    assert_eq!(folded.routines.len() - pruned.routines.len(), 8);
    emit(&pruned, dir, demo, entry, "prune");

    // Separate sensitivity control. The remaining Swap passes the very
    // same two arguments in order. Retarget the five call sites in this copy.
    let wrapper = pruned
        .routines
        .iter()
        .find(|r| r.name.eq_ignore_ascii_case("Swap"))
        .unwrap();
    let wrapper_id = wrapper.id;
    let calls = ops(wrapper)
        .filter_map(|op| match op {
            NirOp::Call {
                callee: c @ NirCallee::User { .. },
                ..
            } => Some(c.clone()),
            _ => None,
        })
        .collect::<Vec<_>>();
    let [target] = calls.as_slice() else {
        panic!("expected a single swap call")
    };
    let mut redirected = 0;
    for op in pruned
        .routines
        .iter_mut()
        .flat_map(|r| &mut r.blocks)
        .flat_map(|b| &mut b.ops)
    {
        if let NirOp::Call { callee, .. } = op
            && matches!(callee,NirCallee::User{id,..} if *id==wrapper_id)
        {
            *callee = target.clone();
            redirected += 1;
        }
    }
    assert_eq!(redirected, 5);
    pruned.routines.retain(|r| r.id != wrapper_id);
    emit(&pruned, dir, demo, entry, "direct");
}

#[test]
#[ignore = "writes audit files to ACTIONC_AUDIT_DIR"]
fn audit_interprocedural_constants() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = std::path::PathBuf::from(std::env::var_os("ACTIONC_AUDIT_DIR").unwrap());
    let mut census = String::from(
        "sample,routines,branches,calls,params,globals,loads,param_branches_removed,param_calls_removed,global_branches_removed,global_calls_removed,lost_before_probe,lost_param,lost_global\n",
    );
    let mut details =
        String::from("sample,kind,callee_or_writers,object,bits,calls_or_stores,loads\n");
    let matrix =
        fs::read_to_string(root.join("docs/benchmarks/6502-byte-products/images.csv")).unwrap();
    for row in matrix.lines().skip(1) {
        let c = row.split(',').collect::<Vec<_>>();
        if c[0] != "clean" || c[2] != "standalone" {
            continue;
        }
        let (name, source) = (c[1], c[3]);
        let mut opts = crate::includes::ModuleLoadOptions::default();
        if name == "robot" {
            opts.module_paths
                .push(root.join("samples/mr-robot/practice"));
        }
        let loaded = crate::includes::load_compilation(&root.join(source), &opts).unwrap();
        let model = crate::semantic::analyze_compilation_with_options(
            &loaded,
            crate::semantic::SemanticOptions::modern(),
        )
        .unwrap();
        let sem = crate::semantic::ir::lower_compilation(&loaded, &model);
        let linked =
            crate::linker::select_semir(&sem, crate::linker::SemLinkPolicy::EntryReachable)
                .unwrap();
        let raw = crate::nir::lower_program(&linked);
        let p = crate::nir::optimize_program(&raw).unwrap();
        fs::write(dir.join(format!("{name}.nir")), format_program(&p)).unwrap();
        let (params, globals, fields, loads) = candidates(&p, name, &mut details);
        let (b, c) = counts(&p);
        let plain = substitute(&p, &Choices::new());
        assert_eq!(counts(&plain), counts(&p));
        assert_eq!(targets(&plain), targets(&p));
        let p_param = substitute(&p, &params);
        let p_global = substitute(&p, &globals);
        let (bp, cp) = counts(&p_param);
        let (bg, cg) = counts(&p_global);
        writeln!(
            census,
            "{name},{},{b},{c},{},{fields},{loads},{},{},{},{},{},{},{}",
            p.routines.len(),
            params.len(),
            b - bp,
            c - cp,
            b - bg,
            c - cg,
            lost(&raw, &p),
            lost(&p, &p_param),
            lost(&p, &p_global)
        )
        .unwrap();
        fs::write(dir.join("census.csv"), &census).unwrap();
        fs::write(dir.join("candidates.csv"), &details).unwrap();
        if name.starts_with("sort-") {
            sort(&p, &dir, name == "sort-dm1", &globals);
        }
    }
}
