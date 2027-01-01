//! Remove dead callback arguments from closed, directly called routines.
//! Work on logical arguments, before hidden aggregate pointers or ABI lanes
//! exist. Surviving parameters keep their storage IDs and evaluation order.
use super::*;
use analysis::storage_references::routine_references;

pub(super) fn eliminate(
    program: &mut NirProgram,
    resolved: &BTreeMap<RoutineId, BTreeSet<ParamId>>,
) {
    // All entries and the actual RoutineAddr at every incoming call were
    // checked before resolution. A use that survived cleanup keeps the slot.
    let mut remove = BTreeMap::new();
    for r in &program.routines {
        let Some(params) = resolved.get(&r.id) else {
            continue;
        };
        if r.convention != NirCallConvention::TargetPublic
            || r.entry.external_symbol.is_some()
            || r.signature.variadic.is_some()
            || r.blocks
                .iter()
                .flat_map(|b| &b.ops)
                .any(|op| matches!(op, NirOp::ForeignCode { .. } | NirOp::Unsupported { .. }))
        {
            continue;
        }
        let refs = routine_references(r);
        let slots: Vec<_> = r
            .params
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                (params.contains(&p.id) && !refs.contains(&NirStorageId::Param(p.id))).then_some(i)
            })
            .collect();
        if !slots.is_empty() {
            remove.insert(r.id, slots);
        }
    }
    if remove.is_empty() {
        return;
    }

    // A scalar call may omit trailing arguments. Keep the whole interface
    // if any edge is incomplete. Reserve all verified signature IDs, even
    // those that occur only at indirect calls.
    let mut used = BTreeSet::new();
    for r in &program.routines {
        used.insert(r.signature.id);
        for op in r.blocks.iter().flat_map(|b| &b.ops) {
            if let NirOp::Call {
                callee,
                args,
                signature,
                ..
            } = op
            {
                if let Some(sig) = signature {
                    used.insert(sig.id);
                }
                if let NirCallee::User { id, .. } = callee
                    && let Some(slots) = remove.get(id)
                    && (signature
                        .as_ref()
                        .is_none_or(|sig| args.len() != sig.params.len())
                        || slots
                            .iter()
                            .any(|&i| !matches!(args.get(i), Some(NirValue::RoutineAddr { .. }))))
                {
                    remove.remove(id);
                }
            }
        }
    }
    if remove.is_empty() {
        return;
    }

    // Two routines can share a source signature but lose different slots.
    // Allocate a fresh internal identity per projection and use it at both
    // ends. No public routine address can refer to this private interface.
    let mut fresh = (0..=u32::MAX)
        .map(SignatureId)
        .filter(|id| !used.contains(id));
    let mut intern = BTreeMap::new();
    let mut signatures = BTreeMap::new();
    for r in &mut program.routines {
        let Some(slots) = remove.get(&r.id) else {
            continue;
        };
        let id = intern
            .entry((r.signature.id, slots))
            .or_insert_with(|| fresh.next().expect("exhausted NIR signature IDs"));
        r.signature.id = *id;
        r.signature.convention = NirCallConvention::TargetInternal;
        r.convention = NirCallConvention::TargetInternal;
        for &i in slots.iter().rev() {
            r.params.remove(i);
            r.signature.params.remove(i);
        }
        signatures.insert(r.id, r.signature.clone());
    }
    for op in program
        .routines
        .iter_mut()
        .flat_map(|r| &mut r.blocks)
        .flat_map(|b| &mut b.ops)
    {
        if let NirOp::Call {
            callee: NirCallee::User { id, .. },
            args,
            signature,
            ..
        } = op
            && let Some(slots) = remove.get(id)
        {
            for &i in slots.iter().rev() {
                args.remove(i);
            }
            *signature = Some(signatures[id].clone());
        }
    }
}
