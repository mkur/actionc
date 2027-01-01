//! Keep selection evidence local to one lowering. Raw NIR has no link policy.
use crate::linker::{SemLinkNode, SemLinkPlan, SemLinkPolicy};
use crate::nir::{self, NirDiagnostic, NirProgram, RoutineId};
use crate::semantic::{SymbolId, ir::SemProgram};
use std::collections::{BTreeMap, BTreeSet};

fn checked_origins(
    plan: &SemLinkPlan,
    program: &NirProgram,
    entry: Option<SymbolId>,
    origins: Vec<(RoutineId, Option<SymbolId>)>,
) -> Option<BTreeMap<RoutineId, Option<SymbolId>>> {
    if !plan.roots.is_subset(&plan.selection.retained)
        || !plan.selection.retained.is_subset(plan.graph.nodes())
        || !plan.roots.contains(&SemLinkNode::Routine(entry?))
    {
        return None;
    }
    let count = origins.len();
    let map: BTreeMap<_, _> = origins.into_iter().collect();
    let mut seen = BTreeSet::new();
    if map.len() != count || count != program.routines.len() {
        return None;
    }
    for r in &program.routines {
        let origin = *map.get(&r.id)?;
        if !seen.insert(origin) || r.entry.program != (entry.is_some() && origin == entry) {
            return None;
        }
    }
    let expected = plan
        .selection
        .retained
        .iter()
        .filter_map(|n| match n {
            SemLinkNode::Routine(id) => Some(*id),
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    if seen.into_iter().flatten().collect::<BTreeSet<_>>() != expected
        || !expected.contains(&entry?)
    {
        return None;
    }
    Some(map)
}

pub(crate) fn prepare(
    semir: &SemProgram,
    plan: &mut SemLinkPlan,
    modern_mir6502: bool,
) -> Result<(NirProgram, NirProgram), Vec<NirDiagnostic>> {
    if !modern_mir6502 || plan.policy != SemLinkPolicy::EntryReachable {
        let raw = nir::lower_program(semir);
        let optimized = nir::optimize_program(&raw)?;
        return Ok((raw, optimized));
    }
    let (raw, origins) = nir::lower_with_origins(semir);
    let optimized = nir::optimize_program(&raw)?;
    let Some(mapping) = checked_origins(plan, &optimized, semir.entry_routine, origins) else {
        return Ok((raw, optimized));
    };
    let optimized = refine(plan, optimized, &mapping)?;
    Ok((raw, optimized))
}

fn reduced_selection(
    plan: &SemLinkPlan,
    origins: &BTreeMap<RoutineId, Option<SymbolId>>,
    fold: &nir::interprocedural::Fold,
) -> Option<crate::linker::LinkSelection<SemLinkNode>> {
    let mut permanent = BTreeSet::new();
    for r in &fold.program.routines {
        if (fold.exposed.contains(&r.id) || r.entry.external)
            && let Some(source) = origins.get(&r.id)?
        {
            permanent.insert(*source);
        }
    }
    let mut lost = BTreeSet::new();
    for &(from, to) in &fold.lost {
        if let (Some(a), Some(b)) = (*origins.get(&from)?, *origins.get(&to)?) {
            lost.insert((a, b));
        }
    }
    let mut live = BTreeSet::new();
    for &(from, to) in &fold.surviving {
        let target = (*origins.get(&to)?)?;
        if let Some(source) = origins.get(&from)? {
            live.insert((*source, target));
        } else {
            permanent.insert(target);
        }
    }
    plan.after_folding(&lost, &live, &permanent)
}

fn refine(
    plan: &mut SemLinkPlan,
    program: NirProgram,
    origins: &BTreeMap<RoutineId, Option<SymbolId>>,
) -> Result<NirProgram, Vec<NirDiagnostic>> {
    use crate::linker::LinkReason;
    if plan.policy != SemLinkPolicy::EntryReachable {
        return Ok(program);
    }
    let mut independent = BTreeSet::new();
    for (owner, edge) in plan.graph.edges() {
        if plan.selection.retained.contains(owner)
            && edge.reason != LinkReason::DirectCall
            && let SemLinkNode::Routine(id) = edge.target
        {
            independent.insert(id);
        }
    }
    let mut extra: BTreeSet<_> = origins
        .iter()
        .filter_map(|(&id, origin)| {
            origin
                .is_none_or(|s| independent.contains(&s))
                .then_some(id)
        })
        .collect();
    let mut program = program;
    if let Some(mut fold) = nir::interprocedural::fold(
        crate::backend::verify_program(&program)?,
        nir::interprocedural::UnexposedObjects,
        &extra,
    )? {
        if !fold.lost.is_empty() {
            let Some(selection) = reduced_selection(plan, origins, &fold) else {
                return Ok(program);
            };
            fold.program.routines.retain(|r| {
                origins[&r.id]
                    .is_none_or(|id| selection.retained.contains(&SemLinkNode::Routine(id)))
            });
            nir::verify_program(&fold.program)?;
            plan.selection = selection;
        }
        program = fold.program;
    }
    // Both paths have verified the selected program. Keep the original
    // independent entries even if folding removed their last reference.
    extra.extend(origins.iter().filter_map(|(&id, origin)| {
        plan.roots
            .contains(&SemLinkNode::Routine((*origin)?))
            .then_some(id)
    }));
    nir::known_callbacks::resolve(&mut program, &extra)?;
    Ok(program)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        lexer::tokenize,
        parser::parse,
        semantic::{
            SemanticOptions, analyze_with_options,
            ir::{self, SemItem},
        },
    };
    fn source(text: &str) -> SemProgram {
        let ast = parse(&tokenize(text).unwrap()).unwrap();
        let model = analyze_with_options(&ast, SemanticOptions::modern()).unwrap();
        ir::lower_program(&ast, &model)
    }
    fn indirect_count(program: &NirProgram) -> usize {
        program
            .routines
            .iter()
            .flat_map(|r| &r.blocks)
            .flat_map(|b| &b.ops)
            .filter(|op| {
                matches!(
                    op,
                    nir::NirOp::Call {
                        callee: nir::NirCallee::Indirect { .. },
                        ..
                    }
                )
            })
            .count()
    }

    #[test]
    fn known_callback_needs_a_closed_receiver_and_an_unchanged_parameter() {
        let cases = [
            ("", "out=Apply(@Plus,7) out=Apply(@Plus,8)", 0),
            ("", "out=Apply(@Plus,7) out=Apply(@Twice,8)", 1),
            ("", "out=Apply(@Plus,7) out=Apply(dynamic,8)", 1),
            ("", "saved=@Apply out=Apply(@Plus,7)", 1),
            ("cb=@Twice", "out=Apply(@Plus,7)", 1),
            ("IF n=4 THEN Touch() FI", "out=Apply(@Plus,7)", 1),
            ("IF n=4 THEN out=1 FI", "out=Apply(@Plus,7)", 1),
            ("IF out=4 THEN RETURN(0) FI", "out=Apply(@Plus,7)", 1),
        ];
        for (prefix, main, expected) in cases {
            let sem = source(&format!(
                "
                BYTE out=$600
                BYTE FUNC POINTER dynamic(BYTE n)
                BYTE FUNC POINTER saved(BYTE FUNC POINTER fn(BYTE n) BYTE v)
                BYTE FUNC Plus(BYTE n) RETURN(n+1)
                BYTE FUNC Twice(BYTE n) RETURN(n+n)
                PROC Touch() out=2 RETURN
                BYTE FUNC Apply(BYTE FUNC POINTER cb(BYTE v) BYTE n)
                  {prefix}
                RETURN(cb(n))
                PROC Main() {main} RETURN"
            ));
            let (selected, mut plan) =
                crate::linker::select_semir_with_plan(&sem, SemLinkPolicy::EntryReachable).unwrap();
            let (raw, optimized) = prepare(&selected, &mut plan, true).unwrap();
            assert_eq!(indirect_count(&raw), 1);
            assert_eq!(indirect_count(&optimized), expected, "{prefix} {main}");
            let before = routine(&raw, "Apply");
            let after = routine(&optimized, "Apply");
            assert_eq!(before.convention, nir::NirCallConvention::TargetPublic);
            if expected == 0 {
                assert_eq!(after.convention, nir::NirCallConvention::TargetInternal);
                assert_ne!(after.signature.id, before.signature.id);
                assert_eq!(after.params, before.params[1..]);
                let mut calls = 0;
                for op in routine(&optimized, "Main")
                    .blocks
                    .iter()
                    .flat_map(|b| &b.ops)
                {
                    if let nir::NirOp::Call {
                        callee: nir::NirCallee::User { id, .. },
                        args,
                        signature,
                        ..
                    } = op
                        && *id == after.id
                    {
                        calls += 1;
                        assert_eq!(args.len(), 1);
                        assert_eq!(signature.as_ref(), Some(&after.signature));
                    }
                }
                assert_eq!(calls, 2);
                let captures = |p: &NirProgram| {
                    p.routines
                        .iter()
                        .flat_map(|r| &r.locals)
                        .filter(|l| {
                            l.purpose == nir::NirLocalPurpose::ArgumentCapture
                                && matches!(l.ty.kind, nir::NirTypeKind::Callable { .. })
                        })
                        .count()
                };
                assert!(captures(&raw) > 0);
                assert_eq!(captures(&optimized), 0);
                let (_, other) = prepare(&selected, &mut plan, false).unwrap();
                assert_eq!(indirect_count(&other), 1);
                let (_, mut all) =
                    crate::linker::select_semir_with_plan(&sem, SemLinkPolicy::RetainAll).unwrap();
                assert_eq!(indirect_count(&prepare(&sem, &mut all, true).unwrap().1), 1);
            } else {
                assert_eq!(after.signature, before.signature);
                assert_eq!(after.params, before.params);
            }
        }
    }

    fn routine<'a>(program: &'a NirProgram, name: &str) -> &'a nir::NirRoutine {
        program
            .routines
            .iter()
            .find(|r| r.name.eq_ignore_ascii_case(name))
            .unwrap()
    }

    #[test]
    fn callback_slots_are_removed_per_receiver_only_after_their_last_use() {
        let sem = source(
            "BYTE out=$600,seed=$6FF
             BYTE FUNC POINTER saved(BYTE n)
             BYTE FUNC Plus(BYTE n) RETURN(n+1)
             BYTE FUNC Twice(BYTE n) RETURN(n+n)
             BYTE FUNC Choose(BYTE FUNC POINTER a(BYTE v) BYTE FUNC POINTER b(BYTE v) BYTE n)
               IF n=0 THEN RETURN(a(n)) FI
             RETURN(b(n))
             BYTE FUNC Keep(BYTE FUNC POINTER a(BYTE v) BYTE FUNC POINTER b(BYTE v) BYTE n)
               IF n=0 THEN RETURN(a(n)) FI
               LET x=b(n)
               saved=b
             RETURN(x)
             PROC Main()
               out=Choose(@Plus,@Twice,seed)
               out=Keep(@Plus,@Twice,seed)
             RETURN",
        );
        let (selected, mut plan) =
            crate::linker::select_semir_with_plan(&sem, SemLinkPolicy::EntryReachable).unwrap();
        let (raw, optimized) = prepare(&selected, &mut plan, true).unwrap();
        let original = routine(&raw, "Choose");
        let other = routine(&raw, "Keep");
        assert_eq!(original.signature, other.signature);
        assert_eq!(indirect_count(&optimized), 0);
        let choose = routine(&optimized, "Choose");
        let keep = routine(&optimized, "Keep");
        assert_eq!(choose.params, original.params[2..]);
        assert_eq!(keep.params, other.params[1..]);
        assert_ne!(choose.signature.id, keep.signature.id);
    }

    #[test]
    fn partial_scalar_call_keeps_the_interface_at_every_site() {
        let sem = source(
            "BYTE out=$600
             BYTE FUNC Plus(BYTE n) RETURN(n+1)
             BYTE FUNC Apply(BYTE FUNC POINTER cb(BYTE v) BYTE n)
             RETURN(cb(n))
             PROC Main() out=Apply(@Plus,7) out=Apply(@Plus,8) RETURN",
        );
        let mut program = nir::optimize_program(&nir::lower_program(&sem)).unwrap();
        let original = routine(&program, "Apply").signature.clone();
        // The scalar NIR contract permits an omitted trailing argument.
        let args = program
            .routines
            .iter_mut()
            .flat_map(|r| &mut r.blocks)
            .flat_map(|b| &mut b.ops)
            .find_map(|op| match op {
                nir::NirOp::Call {
                    args,
                    signature: Some(sig),
                    ..
                } if sig == &original => Some(args),
                _ => None,
            })
            .unwrap();
        args.pop();
        nir::verify_program(&program).unwrap();
        nir::known_callbacks::resolve(&mut program, &BTreeSet::new()).unwrap();
        assert_eq!(indirect_count(&program), 0);
        assert_eq!(routine(&program, "Apply").signature, original);
    }

    #[test]
    fn callback_return_bounds_require_internal_in_bounds_byte_views() {
        use nir::{NirCallee, NirOp, NirPlace, NirPlaceKind, NirValue};
        let sem = source(
            "TYPE Wide=VARIANT [YES [CARD value] NO [BYTE code]]
             BYTE input=$6FF,out=$600
             BYTE POINTER alias
             Wide FUNC Make(BYTE n)
               IF n=0 THEN RETURN(Wide.NO(42)) FI
             RETURN(Wide.YES(CARD(n)))
             Wide FUNC Via(Wide FUNC POINTER cb(BYTE v) BYTE n)
             RETURN(cb(n))
             PROC Main()
               CASE Via(@Make,input) OF
                 WHEN Wide.YES(v) THEN out=BYTE(v)
                 WHEN Wide.NO(c) THEN out=c
               ESAC
             RETURN",
        );
        let original = nir::optimize_program(&nir::lower_program(&sem)).unwrap();
        let faults = |p: &NirProgram| {
            p.routines
                .iter()
                .flat_map(|r| &r.blocks)
                .flat_map(|b| &b.ops)
                .filter(|op| {
                    matches!(
                        op,
                        NirOp::Call {
                            callee: NirCallee::Fault(_),
                            ..
                        }
                    )
                })
                .count()
        };
        assert!(faults(&original) > 0);
        for case in ["internal", "out of bounds", "escaped"] {
            let mut program = original.clone();
            let block = program
                .routines
                .iter_mut()
                .flat_map(|r| &mut r.blocks)
                .find(|b| {
                    b.ops.iter().any(|op| {
                        matches!(
                            op,
                            NirOp::Store {
                                place: NirPlace {
                                    kind: NirPlaceKind::Index { .. },
                                    ..
                                },
                                ..
                            }
                        )
                    })
                })
                .unwrap();
            let (base, index) = block
                .ops
                .iter_mut()
                .find_map(|op| match op {
                    NirOp::Store {
                        place:
                            NirPlace {
                                kind:
                                    NirPlaceKind::Index {
                                        base_addr, index, ..
                                    },
                                ..
                            },
                        ..
                    } => Some((base_addr.clone(), index)),
                    _ => None,
                })
                .unwrap();
            if case == "out of bounds" {
                let NirValue::IntegerConst { bits, .. } = index else {
                    panic!()
                };
                *bits = 3;
            } else if case == "escaped" {
                let alias = program.globals.iter().find(|g| g.name == "alias").unwrap();
                block.ops.push(NirOp::Store {
                    place: NirPlace {
                        kind: NirPlaceKind::Global {
                            id: alias.id,
                            name: alias.name.clone(),
                        },
                        ty: alias.ty.clone(),
                    },
                    src: base,
                    ty: alias.ty.clone().unwrap(),
                });
            }
            nir::verify_program(&program).unwrap();
            nir::known_callbacks::resolve(&mut program, &BTreeSet::new()).unwrap();
            assert_eq!(indirect_count(&program), 0);
            assert_eq!(faults(&program) == 0, case == "internal", "{case}");
        }
    }

    #[test]
    fn lowering_records_imported_ids_independently_of_display_names() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("samples/toolkit/modern/SORT.DM1");
        let loaded = crate::includes::load_compilation(&path, &Default::default()).unwrap();
        let model =
            crate::semantic::analyze_compilation_with_options(&loaded, SemanticOptions::modern())
                .unwrap();
        let sem = ir::lower_compilation(&loaded, &model);
        let (selected, plan) =
            crate::linker::select_semir_with_plan(&sem, SemLinkPolicy::EntryReachable).unwrap();
        let (mut raw, ids) = nir::lower_with_origins(&selected);
        assert!(raw.routines.iter().any(|r| r.entry.external));
        let map = checked_origins(&plan, &raw, selected.entry_routine, ids.clone()).unwrap();
        for r in &mut raw.routines {
            r.name.clear();
        }
        assert_eq!(
            checked_origins(&plan, &raw, selected.entry_routine, ids),
            Some(map)
        );
    }
    #[test]
    fn both_sort_programs_keep_their_actual_entries() {
        for (demo, removed) in [("SORT.DM1", 8), ("SORT.DM2", 0)] {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("samples/toolkit/modern")
                .join(demo);
            let loaded = crate::includes::load_compilation(&path, &Default::default()).unwrap();
            let model = crate::semantic::analyze_compilation_with_options(
                &loaded,
                SemanticOptions::modern(),
            )
            .unwrap();
            let sem = ir::lower_compilation(&loaded, &model);
            let (selected, mut plan) =
                crate::linker::select_semir_with_plan(&sem, SemLinkPolicy::EntryReachable).unwrap();
            let (raw, ids) = nir::lower_with_origins(&selected);
            let p = nir::optimize_program(&raw).unwrap();
            let origins = checked_origins(&plan, &p, selected.entry_routine, ids).unwrap();
            let result = refine(&mut plan, p.clone(), &origins).unwrap();
            assert_eq!(p.routines.len() - result.routines.len(), removed);
            if removed == 0 {
                assert_eq!(p, result);
            }
        }
    }

    #[test]
    fn selection_survives_synthetic_entry_and_rejects_bad_origins() {
        let mut sem = source("PROC Leaf() RETURN PROC Dead() RETURN PROC Start() Leaf() RETURN");
        let call = sem
            .modules
            .iter()
            .flat_map(|m| &m.items)
            .find_map(|i| match i {
                SemItem::Routine(r) if Some(r.symbol.id) == sem.entry_routine => {
                    Some(r.body[0].clone())
                }
                _ => None,
            })
            .unwrap();
        sem.modules
            .last_mut()
            .unwrap()
            .items
            .push(SemItem::Statement(call));
        for policy in [SemLinkPolicy::EntryReachable, SemLinkPolicy::RetainAll] {
            let (selected, mut plan) = crate::linker::select_semir_with_plan(&sem, policy).unwrap();
            let (raw, ids) = nir::lower_with_origins(&selected);
            let mapping =
                checked_origins(&plan, &raw, selected.entry_routine, ids.clone()).unwrap();
            assert_eq!(mapping[&RoutineId(0)], None);
            assert_eq!(
                mapping[&raw.routines.iter().find(|r| r.entry.program).unwrap().id],
                selected.entry_routine
            );
            let mut duplicate = ids.clone();
            duplicate[0] = ids[1];
            assert!(checked_origins(&plan, &raw, selected.entry_routine, duplicate).is_none());
            assert!(
                checked_origins(&plan, &raw, selected.entry_routine, ids[1..].to_vec()).is_none()
            );
            assert_eq!(
                plan.graph.closure(plan.roots.iter().copied()).unwrap(),
                plan.selection
            );
            let expected = nir::optimize_program(&raw).unwrap();
            assert_eq!(
                prepare(&selected, &mut plan, true).unwrap(),
                (raw, expected)
            );
        }
    }

    #[test]
    fn only_the_last_call_releases_a_body_and_sparse_ids_reach_mir() {
        let sem = source(
            "BYTE mode,out PROC A() out=2 RETURN PROC B() out=3 RETURN PROC Pick() IF mode=1 THEN A() ELSE B() FI RETURN PROC Start() mode=1 Pick() RETURN",
        );
        for policy in [SemLinkPolicy::EntryReachable, SemLinkPolicy::RetainAll] {
            let (selected, mut plan) = crate::linker::select_semir_with_plan(&sem, policy).unwrap();
            let (raw, ids) = nir::lower_with_origins(&selected);
            let optimized = nir::optimize_program(&raw).unwrap();
            let origins = checked_origins(&plan, &optimized, selected.entry_routine, ids).unwrap();
            let dead = optimized
                .routines
                .iter()
                .find(|r| r.name == "B")
                .unwrap()
                .id;
            let ids = optimized
                .routines
                .iter()
                .map(|r| r.id)
                .filter(|id| *id != dead || policy == SemLinkPolicy::RetainAll)
                .collect::<Vec<_>>();
            let result = refine(&mut plan, optimized, &origins).unwrap();
            assert_eq!(
                ids,
                result.routines.iter().map(|r| r.id).collect::<Vec<_>>()
            );
            assert_eq!(
                plan.selection
                    .retained
                    .contains(&SemLinkNode::Routine(origins[&dead].unwrap())),
                policy == SemLinkPolicy::RetainAll
            );
            crate::mir6502::generate_output_with_config_and_runtime(
                &result,
                0x3000,
                &crate::mir6502::Mir6502Config::optimized(),
                crate::runtime::Runtime::ActionCart,
            )
            .unwrap();
        }
    }
}
