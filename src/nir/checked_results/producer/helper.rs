//! Translate a two-pointer helper along one edge. Before the split, allow
//! only loads from a known object and assignments to unobservable scratch.
//! After it, preserve memory order and forward one private output store.
use super::*;

fn ordinary_object<'a>(
    p: &NirProgram,
    b: &'a NirBlock,
    call: usize,
    arg: &NirValue,
) -> Option<&'a NirPlace> {
    let NirValue::Temp { id, ty } = arg else {
        return None;
    };
    let place = b.ops[..call].iter().find_map(|op| match op {
        NirOp::AddrOf {
            dest,
            place,
            pointee_volatile: false,
            ..
        } if dest == id => Some(place),
        _ => None,
    })?;
    let NirPlaceKind::Global { id, .. } = place.kind else {
        return None;
    };
    let global = p.globals.iter().find(|g| g.id == id)?;
    let NirTypeKind::Pointer {
        pointee: Some(kind),
        ..
    } = &ty.kind
    else {
        return None;
    };
    let record = place.ty.as_ref()?;
    // Pointer pointees retain nominal identity, but may omit layout.
    // Take the bounds from the concrete object, never from that pointer.
    let NirTypeKind::Record {
        definition: Some(id),
        size: Some(size),
        ..
    } = record.kind
    else {
        return None;
    };
    (global.backing == NirGlobalBacking::Ordinary
        && matches!(kind.as_ref(),NirTypeKind::Record{definition:Some(target),..} if *target==id)
        && global.ty.as_ref()?.kind == record.kind
        && record.width == Some(global.storage_size)
        && size == global.storage_size)
        .then_some(place)
}

fn isolated(r: &NirRoutine, id: NirStorageId, allowed: impl Fn(BlockId, &NirOp) -> bool) -> bool {
    r.blocks.iter().all(|b| {
        !terminator_references(&b.terminator).contains(&id)
            && b.ops
                .iter()
                .all(|op| !op_references(op).contains(&id) || allowed(b.id, op))
    })
}

// Cold calls stay opaque and retain their bodies. Check direct edges
// only for possible re-entry into either of the two static frames.
fn reenters(p: &NirProgram, wrapper: &NirRoutine, helper: &NirRoutine) -> bool {
    let mut work = vec![helper, wrapper];
    let mut seen = BTreeSet::new();
    while let Some(r) = work.pop() {
        if !seen.insert(r.id) {
            continue;
        }
        if seen.len() > 64 {
            return true;
        }
        for op in r.blocks.iter().flat_map(|b| &b.ops) {
            let NirOp::Call { callee, .. } = op else {
                continue;
            };
            match callee {
                NirCallee::Indirect { .. } => return true,
                NirCallee::User { id, .. } => {
                    if *id == wrapper.id || (*id == helper.id && r.id != wrapper.id) {
                        return true;
                    }
                    if !seen.contains(id)
                        && let Some(target) = p.routines.iter().find(|r| r.id == *id)
                    {
                        work.push(target);
                    }
                }
                _ => {}
            }
        }
    }
    false
}

pub(super) fn expand(
    p: &NirProgram,
    caller: &NirRoutine,
    c: &Consumer,
    r: &NirRoutine,
    args: &[NirValue],
    next: &mut u32,
) -> Option<Expansion> {
    let [arg] = args else { return None };
    let object = ordinary_object(p, &caller.blocks[c.index], c.call, arg)?;
    let entry = r.blocks.first()?;
    let [
        NirOp::Load {
            dest: input,
            place: parameter,
            ..
        },
        NirOp::AddrOf {
            dest: address,
            pointee_volatile: false,
            place: local,
            ..
        },
        NirOp::Call {
            callee: NirCallee::User { id, .. },
            signature: Some(sig),
            args: actuals,
            result: Some(status),
            ..
        },
        NirOp::Compare {
            left,
            right,
            op,
            operand_ty,
            ..
        },
    ] = entry.ops.as_slice()
    else {
        return None;
    };
    let [
        NirValue::Temp { id: arg0, .. },
        NirValue::Temp { id: arg1, .. },
    ] = actuals.as_slice()
    else {
        return None;
    };
    let output = private_local(r, local, NirLocalPurpose::Storage)?;
    let helper = p.routines.iter().find(|h| h.id == *id)?;
    if helper.id == r.id
        || helper.id == caller.id
        || !defined(helper)
        || helper.params.len() != 2
        || helper.signature.id != sig.id
        || !typed(arg, &helper.params[0].ty)
        || direct_storage_id(parameter) != Some(NirStorageId::Param(r.params.first()?.id))
        || input != arg0
        || address != arg1
        || NirUseDef::from_routine(r).use_count(*address) != 1
        || *left != temp(status.dest, &status.ty)
        || right.as_integer_const().is_none()
        || !typed(right, operand_ty)
        || !matches!(op, NirCompareOp::Eq | NirCompareOp::Ne)
    {
        return None;
    }
    let NirTerminator::Branch {
        then_edge,
        else_edge,
        ..
    } = &entry.terminator
    else {
        return None;
    };
    let start = helper.blocks.first()?;
    let NirTerminator::Branch {
        condition,
        then_edge: yes,
        else_edge: no,
    } = &start.terminator
    else {
        return None;
    };
    let (
        NirOp::Compare {
            dest,
            ty,
            op: test,
            operand_ty: compared,
            left: a,
            right: b,
        },
        prefix,
    ) = start.ops.split_last()?
    else {
        return None;
    };
    if *condition != temp(*dest, ty) || !yes.args.is_empty() || !no.args.is_empty() {
        return None;
    }
    let mut state = State::default();
    let mut guard = vec![];
    for op in prefix {
        state.translate(helper, object, op, true, next, &mut guard)?;
    }
    let test_id = fresh(next);
    guard.push(NirOp::Compare {
        dest: test_id,
        ty: ty.clone(),
        op: *test,
        operand_ty: compared.clone(),
        left: state.values.resolve(a)?,
        right: state.values.resolve(b)?,
    });
    // A hit returns a literal status. Resolve the wrapper's own comparison,
    // without assuming a status convention or constructor order.
    let arm = |edge: &NirEdge| helper.blocks.iter().find(|b| b.id == edge.target);
    let (on_true, body) = [(true, arm(yes)?), (false, arm(no)?)]
        .into_iter()
        .find(|(_, b)| {
            matches!(b.terminator, NirTerminator::Return(_))
                && b.ops.iter().any(|op| {
                    matches!(
                        op,
                        NirOp::Store {
                            place: NirPlace {
                                kind: NirPlaceKind::Deref { .. },
                                ..
                            },
                            ..
                        }
                    )
                })
        })?;
    let NirTerminator::Return(Some(code)) = &body.terminator else {
        return None;
    };
    if !typed(code, operand_ty) || code.as_integer_const().is_none() {
        return None;
    }
    let matched = (code == right) == (*op == NirCompareOp::Eq);
    let edge = if matched { then_edge } else { else_edge };
    let success = r.blocks.iter().find(|b| b.id == edge.target)?;
    // The local is routine-static. A later call returning the same class
    // of status without writing it would observe the skipped store.
    if then_edge.target == else_edge.target
        || NirCfg::from_routine(r).predecessors(success.id).len() != 1
    {
        return None;
    }
    for block in &helper.blocks {
        if block.id == body.id {
            continue;
        }
        if let NirTerminator::Return(value) = &block.terminator {
            let other = value.as_ref()?;
            if !typed(other, operand_ty)
                || other.as_integer_const().is_none()
                || (other == right) == (code == right)
            {
                return None;
            }
        }
    }
    if !isolated(r, NirStorageId::Local(output), |block, op| {
        (block == entry.id && matches!(op,NirOp::AddrOf{dest,..} if dest==address))
            || (block == success.id && matches!(op, NirOp::Load { .. }))
    }) {
        return None;
    }
    let mut hit = vec![];
    // Reload ordinary fields on the hit instead of keeping a word live
    // across the branch. Only the guard's pure loads can be rematerialized.
    for saved in state.scratch.values_mut() {
        if let NirValue::Temp { id, ty } = saved
            && let Some(NirOp::Load { place, .. }) = guard
                .iter()
                .find(|op| matches!(op,NirOp::Load{dest,..} if dest==id))
        {
            *id = fresh(next);
            hit.push(NirOp::Load {
                dest: *id,
                ty: ty.clone(),
                place: place.clone(),
            });
        }
    }
    for op in &body.ops {
        state.translate(helper, object, op, false, next, &mut hit)?;
    }
    let param = helper.params[1].id;
    let pointer = state.destination?;
    if NirUseDef::from_routine(helper).use_count(pointer) != 1
        || !isolated(
            helper,
            NirStorageId::Param(param),
            |_, op| matches!(op,NirOp::Load{dest,..} if *dest==pointer),
        )
    {
        return None;
    }
    for id in state.scratch.keys() {
        if !isolated(helper, NirStorageId::Local(*id), |block, op| match op {
            NirOp::Store { place, .. } => {
                direct_storage_id(place) == Some(NirStorageId::Local(*id))
            }
            NirOp::Load { .. } => block == body.id || block == start.id,
            _ => false,
        }) {
            return None;
        }
    }
    if reenters(p, r, helper) {
        return None;
    }
    let value = state.written?;
    if !typed(&value, local.ty.as_ref()?) {
        return None;
    }
    let bindings = Bindings {
        output: Some((output, value)),
        ..Default::default()
    };
    let value = constructor(r, success, c, args, bindings, next, &mut hit)?;
    Some(Expansion {
        helper: Some(helper.id),
        result_bytes: c.capture.width?.get(),
        guard,
        hit,
        value,
        condition: temp(test_id, ty),
        on_true,
    })
}

#[derive(Default)]
struct State {
    roots: BTreeSet<TempId>,
    destination: Option<TempId>,
    scratch: BTreeMap<LocalId, NirValue>,
    values: Bindings,
    written: Option<NirValue>,
}

impl State {
    fn field(&self, object: &NirPlace, place: &NirPlace, access: &NirType) -> Option<NirPlace> {
        let NirPlaceKind::Field { base, offset, ty } = &place.kind else {
            return None;
        };
        let NirPlaceKind::Deref {
            addr: NirValue::Temp { id, .. },
        } = &base.kind
        else {
            return None;
        };
        if !self.roots.contains(id)
            || ty.kind != access.kind
            || offset.get().checked_add(ty.width?.get())? > object.ty.as_ref()?.width?.get()
        {
            return None;
        }
        let mut result = place.clone();
        let NirPlaceKind::Field { base, .. } = &mut result.kind else {
            unreachable!()
        };
        **base = object.clone();
        Some(result)
    }

    fn translate(
        &mut self,
        r: &NirRoutine,
        object: &NirPlace,
        op: &NirOp,
        guard: bool,
        next: &mut u32,
        out: &mut Vec<NirOp>,
    ) -> Option<()> {
        match op {
            NirOp::Load { place, dest, ty } => {
                let value = match &place.kind {
                    NirPlaceKind::Param { id, .. } if *id == r.params[0].id => {
                        self.roots.insert(*dest);
                        return Some(());
                    }
                    NirPlaceKind::Param { id, .. } if *id == r.params[1].id && !guard => {
                        self.destination = Some(*dest);
                        return Some(());
                    }
                    NirPlaceKind::Local { id, .. } => self.scratch.get(id)?.clone(),
                    _ => {
                        let place = if let NirPlaceKind::Deref { addr } = &place.kind {
                            if guard {
                                return None;
                            }
                            NirPlace {
                                kind: NirPlaceKind::Deref {
                                    addr: self.values.resolve(addr)?,
                                },
                                ty: place.ty.clone(),
                            }
                        } else {
                            self.field(object, place, ty)?
                        };
                        let new = fresh(next);
                        out.push(NirOp::Load {
                            place,
                            dest: new,
                            ty: ty.clone(),
                        });
                        temp(new, ty)
                    }
                };
                if !typed(&value, ty) {
                    return None;
                }
                self.values.temps.insert(*dest, value);
            }
            NirOp::Store { place, src, ty } => {
                let src = self.values.resolve(src)?;
                if !typed(&src, ty) {
                    return None;
                }
                if guard {
                    let id = private_local(r, place, NirLocalPurpose::Storage)?;
                    self.scratch.insert(id, src);
                } else if let NirPlaceKind::Deref {
                    addr: NirValue::Temp { id, .. },
                } = &place.kind
                {
                    if Some(*id) != self.destination || self.written.is_some() {
                        return None;
                    }
                    self.written = Some(src);
                } else {
                    out.push(NirOp::Store {
                        place: self.field(object, place, ty)?,
                        ty: ty.clone(),
                        src,
                    });
                }
            }
            NirOp::PointerOffset {
                dest,
                ty,
                base,
                offset,
                subtract,
            } if !guard => {
                let new = fresh(next);
                out.push(NirOp::PointerOffset {
                    dest: new,
                    ty: ty.clone(),
                    base: self.values.resolve(base)?,
                    offset: self.values.resolve(offset)?,
                    subtract: *subtract,
                });
                self.values.temps.insert(*dest, temp(new, ty));
            }
            _ => return None,
        }
        Some(())
    }
}
