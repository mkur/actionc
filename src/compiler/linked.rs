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
    let _mapping = checked_origins(plan, &optimized, semir.entry_routine, origins);
    Ok((raw, optimized))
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
}
