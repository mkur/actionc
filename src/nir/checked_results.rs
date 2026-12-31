//! Partial inlining before aggregate ABI expansion. Only the successful
//! edge bypasses the call. A miss runs the original dispatch, faults and all.
use super::*;
use analysis::{
    cfg::NirCfg,
    dominance::NirDominance,
    storage_references::{op_references, terminator_references},
    use_def::NirUseDef,
};
use std::collections::{BTreeMap, BTreeSet};

mod producer;
#[cfg(test)]
mod tests;

pub(crate) struct Site {
    pub caller: RoutineId,
    pub callee: RoutineId,
    pub block: BlockId,
}

pub(crate) struct Expansion {
    pub helper: Option<RoutineId>,
    pub result_bytes: u32,
    pub guard: Vec<NirOp>,
    pub hit: Vec<NirOp>,
    pub value: Option<NirValue>,
    condition: NirValue,
    on_true: bool,
}

struct Consumer<'a> {
    index: usize,
    call: usize,
    capture: &'a NirType,
    tag: &'a NirValue,
    success: usize,
    field: Option<(u32, &'a NirType)>,
}

struct Facts {
    cfg: NirCfg,
    dom: NirDominance,
    uses: NirUseDef,
}
impl Facts {
    fn new(r: &NirRoutine) -> Self {
        let cfg = NirCfg::from_routine(r);
        Self {
            dom: NirDominance::from_cfg(&cfg),
            cfg,
            uses: NirUseDef::from_routine(r),
        }
    }
}

fn temp(id: TempId, ty: &NirType) -> NirValue {
    NirValue::Temp { id, ty: ty.clone() }
}

fn data_addresses(r: &NirRoutine) -> BTreeSet<NirStorageId> {
    let mut exposed = BTreeSet::new();
    for init in r.locals.iter().filter_map(|l| l.init.as_ref()) {
        analysis::storage::storage_init_relocation_targets(init, &mut exposed);
    }
    exposed
}

fn private_local(r: &NirRoutine, place: &NirPlace, purpose: NirLocalPurpose) -> Option<LocalId> {
    let NirPlaceKind::Local { id, .. } = place.kind else {
        return None;
    };
    let local = r.locals.iter().find(|l| l.id == id)?;
    (local.purpose == purpose
        && local.backing == NirLocalBacking::Ordinary
        && local.init.is_none()
        && !data_addresses(r).contains(&NirStorageId::Local(id))
        && local.ty.kind == place.ty.as_ref()?.kind
        && Some(local.layout.size) == local.ty.width
        && !r
            .locals
            .iter()
            .any(|l| matches!(l.backing,NirLocalBacking::Alias{target,..} if target==id)))
    .then_some(id)
}

fn field(place: &NirPlace, storage: LocalId, ty: &NirType) -> Option<u32> {
    let NirPlaceKind::Field {
        base,
        offset,
        ty: field_ty,
    } = &place.kind
    else {
        return None;
    };
    (direct_storage_id(base) == Some(NirStorageId::Local(storage))
        && field_ty.kind == ty.kind
        && place.ty.as_ref()?.kind == ty.kind
        && offset.get().checked_add(ty.width?.get())? <= base.ty.as_ref()?.width?.get())
    .then_some(offset.get())
}

fn consumer<'a>(r: &'a NirRoutine, index: usize, facts: &Facts) -> Option<Consumer<'a>> {
    let b = &r.blocks[index];
    let call = b.ops.len().checked_sub(3)?;
    // A residual call always starts its own non-entry block.
    if call == 0 && index != 0 {
        return None;
    }
    let [
        NirOp::Call {
            aggregate_result: Some(place),
            ..
        },
        NirOp::Load {
            dest,
            place: tag_place,
            ty,
        },
        NirOp::Compare {
            dest: test,
            ty: cond,
            op: NirCompareOp::Eq,
            left,
            right: tag,
            ..
        },
    ] = &b.ops[call..]
    else {
        return None;
    };
    let id = private_local(r, place, NirLocalPurpose::AggregateCapture)?;
    let capture = place.ty.as_ref()?;
    if !matches!(
        capture.kind,
        NirTypeKind::Record {
            definition: Some(_),
            size: Some(_),
            ..
        }
    ) || ty.kind != NirTypeKind::Integer(NirIntegerType::U8)
        || field(tag_place, id, ty)? != 0
        || *left != temp(*dest, ty)
        || tag.as_integer_const().is_none()
    {
        return None;
    }
    let NirTerminator::Branch {
        condition,
        then_edge,
        else_edge,
    } = &b.terminator
    else {
        return None;
    };
    let failure = else_edge.target;
    if *condition != temp(*test, cond)
        || facts.uses.use_count(*test) != 1
        || !then_edge.args.is_empty()
        || !else_edge.args.is_empty()
        || failure == then_edge.target
        || !facts.cfg.reachable().contains(&b.id)
        || facts.cfg.predecessors(failure).len() != 1
        || !facts.dom.dominates(b.id, failure)
        || failure == b.id
    {
        return None;
    }
    let mut success = facts.cfg.block_index(then_edge.target)?;
    let first = &r.blocks[success];
    if first.ops.is_empty()
        && let NirTerminator::Goto(edge) = &first.terminator
        && edge.args.is_empty()
        && first.params.is_empty()
    {
        success = facts.cfg.block_index(edge.target)?;
    }
    let continuation = &r.blocks[success];
    if !first.params.is_empty()
        || !continuation.params.is_empty()
        || first.id == b.id
        || success == index
        // A prior expansion leaves its scalar load feeding a typed join.
        || (continuation.ops.len()==1 && matches!(&continuation.terminator,NirTerminator::Goto(edge) if !edge.args.is_empty()))
        || !facts.dom.dominates(first.id, continuation.id)
        || !facts.dom.dominates(b.id, first.id)
        || facts.cfg.predecessors(first.id).len() != 1
        || facts.cfg.predecessors(continuation.id).len() != 1
        || facts.dom.dominates(failure, continuation.id)
    {
        return None;
    }
    let storage = NirStorageId::Local(id);
    // No use of the skipped definition can reach the hit, even on a later
    // iteration. The other arm has a unique incoming edge from the dispatch.
    for site in facts.uses.uses(*dest) {
        if !(site.block() == b.id && site.op_index() == Some(call + 2))
            && !facts.dom.dominates(failure, site.block())
        {
            return None;
        }
    }
    let mut projection = None;
    for block in &r.blocks {
        if block
            .ops
            .iter()
            .any(|op| matches!(op, NirOp::ForeignCode { .. }))
            || terminator_references(&block.terminator).contains(&storage)
        {
            return None;
        }
        for (i, op) in block.ops.iter().enumerate() {
            if block.id == b.id && (i == call || i == call + 1)
                || !op_references(op).contains(&storage)
            {
                continue;
            }
            if block.id == continuation.id
                && i == 0
                && let NirOp::Load { ty, place, .. } = op
            {
                let offset = field(place, id, ty)?;
                if offset == 0 || !matches!(ty.kind, NirTypeKind::Integer(_)) {
                    return None;
                }
                projection = Some((offset, ty));
                continue;
            }
            if !facts.dom.dominates(failure, block.id)
                || !match op {
                    NirOp::Load { place, .. } => facts::root_storage_id(place) == Some(storage),
                    NirOp::CopyBytes {
                        source,
                        destination,
                        ..
                    } => {
                        facts::root_storage_id(source) == Some(storage)
                            && facts::root_storage_id(destination) != Some(storage)
                    }
                    _ => false,
                }
            {
                return None;
            }
        }
    }
    Some(Consumer {
        index,
        call,
        capture,
        tag,
        success,
        field: projection,
    })
}

fn private_argument(r: &NirRoutine, c: &Consumer, facts: &Facts) -> Option<LocalId> {
    let b = &r.blocks[c.index];
    let [
        ..,
        NirOp::AddrOf {
            dest,
            place:
                NirPlace {
                    kind: NirPlaceKind::Global { .. },
                    ..
                },
            pointee_volatile: false,
            ..
        },
        NirOp::Store {
            place,
            src: NirValue::Temp { id, .. },
            ..
        },
    ] = &b.ops[..c.call]
    else {
        return None;
    };
    let local = private_local(r, place, NirLocalPurpose::ArgumentCapture)?;
    if dest != id
        || facts.uses.use_count(*dest) != 2
        || !matches!(&b.ops[c.call],NirOp::Call{args,..} if matches!(args.as_slice(),[NirValue::Temp{id,..}] if id==dest))
    {
        return None;
    }
    let storage = NirStorageId::Local(local);
    r.blocks
        .iter()
        .all(|block| {
            !terminator_references(&block.terminator).contains(&storage)
                && block.ops.iter().enumerate().all(|(i, op)| {
                    (b.id == block.id && i + 1 == c.call) || !op_references(op).contains(&storage)
                })
        })
        .then_some(local)
}

fn edge(target: BlockId, value: Option<NirValue>) -> NirEdge {
    NirEdge {
        target,
        args: value.into_iter().collect(),
    }
}

fn new_block(next: &mut u32, ops: Vec<NirOp>, terminator: NirTerminator) -> NirBlock {
    let id = BlockId(*next);
    *next += 1;
    NirBlock {
        id,
        label: format!("checked{}", id.0),
        params: vec![],
        ops,
        terminator,
    }
}

fn apply(
    r: &mut NirRoutine,
    c: &Consumer,
    expansion: Expansion,
    next_block: &mut u32,
    next_temp: &mut u32,
) {
    let success = &mut r.blocks[c.success];
    let mut target = success.id;
    if c.field.is_some() {
        let rest = success.ops.split_off(1);
        let mut join = new_block(next_block, rest, success.terminator.clone());
        target = join.id;
        let NirOp::Load { dest, ty, .. } = &mut success.ops[0] else {
            unreachable!()
        };
        join.params.push(NirBlockParam {
            dest: *dest,
            ty: ty.clone(),
        });
        *dest = TempId(*next_temp);
        *next_temp += 1;
        success.terminator = NirTerminator::Goto(edge(target, Some(temp(*dest, ty))));
        r.blocks.push(join);
    }
    let hit = new_block(
        next_block,
        expansion.hit,
        NirTerminator::Goto(edge(target, expansion.value)),
    );
    let start = &mut r.blocks[c.index];
    let slow = new_block(
        next_block,
        start.ops.split_off(c.call),
        start.terminator.clone(),
    );
    start.ops.extend(expansion.guard);
    let (yes, no) = if expansion.on_true {
        (hit.id, slow.id)
    } else {
        (slow.id, hit.id)
    };
    start.terminator = NirTerminator::Branch {
        condition: expansion.condition,
        then_edge: edge(yes, None),
        else_edge: edge(no, None),
    };
    r.blocks.extend([hit, slow]);
}

pub(crate) fn select(
    input: crate::backend::VerifiedNir<'_>,
    mut choose: impl FnMut(Site, Result<&Expansion, &'static str>) -> bool,
) -> Result<Option<NirProgram>, Vec<NirDiagnostic>> {
    let p = input.program();
    let mut selected = None;
    let mut next_block = p
        .routines
        .iter()
        .flat_map(|r| &r.blocks)
        .map(|b| b.id.0)
        .max()
        .unwrap_or(0)
        + 1;
    let mut remaining = 64;
    for (ri, r) in p.routines.iter().enumerate() {
        if remaining == 0 {
            break;
        }
        let mut facts = None;
        let mut taken = BTreeSet::new();
        let mut next_temp = r.temps.iter().map(|t| t.id.0).max().unwrap_or(0) + 1;
        for (index, b) in r.blocks.iter().enumerate() {
            let Some(NirOp::Call {
                callee: NirCallee::User { id, .. },
                aggregate_result: Some(_),
                args,
                signature: Some(sig),
                ..
            }) = b.ops.iter().rev().nth(2)
            else {
                continue;
            };
            if remaining == 0 {
                break;
            }
            remaining -= 1;
            let site = Site {
                caller: r.id,
                callee: *id,
                block: b.id,
            };
            let Some(mut c) = consumer(r, index, facts.get_or_insert_with(|| Facts::new(r))) else {
                choose(site, Err("consumer"));
                continue;
            };
            if taken.contains(&index) || taken.contains(&c.success) {
                choose(site, Err("overlap"));
                continue;
            }
            let mut fresh = next_temp;
            let Some(expansion) = producer::expand(p, r, &c, *id, sig, args, &mut fresh) else {
                choose(site, Err("producer"));
                continue;
            };
            if choose(site, Ok(&expansion)) {
                next_temp = fresh;
                let output = selected.get_or_insert_with(|| p.clone());
                // The direct call already takes the SSA address. Discard its
                // write-only private copy and form that address on a miss.
                if expansion.helper.is_some()
                    && let Some(local) = private_argument(r, &c, facts.as_ref().unwrap())
                {
                    let routine = &mut output.routines[ri];
                    routine.blocks[c.index].ops.remove(c.call - 1);
                    routine.locals.retain(|l| l.id != local);
                    c.call -= 2;
                }
                apply(
                    &mut output.routines[ri],
                    &c,
                    expansion,
                    &mut next_block,
                    &mut next_temp,
                );
                taken.extend([index, c.success]);
            }
        }
        if !taken.is_empty() {
            let routine = &mut selected.as_mut().unwrap().routines[ri];
            routine.temps = optimizer::collect_temps(&routine.blocks);
        }
    }
    if let Some(output) = &selected {
        verify_program(output)?;
    }
    Ok(selected)
}
