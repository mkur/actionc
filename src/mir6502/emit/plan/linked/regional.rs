//! Only intra-routine transfers can change width. Reuse the selected forms
//! and branch decisions of other routines, then rebind addresses and fixups.
//! All physical checks still consume the replacement program's own map.
use super::*;
mod operands;

pub(super) struct Index {
    pub bodies: Vec<Arc<Body>>,
    pub branches: MirBranchRelaxationPlan,
}

fn charge_block(b: &MirBlock, trace: &Trace) {
    trace.count("regional_blocks", 1);
    trace.count("regional_ops", b.ops.len());
}

fn select(ctx: &mut MirEmitContext<'_>, r: &MirRoutine, b: &MirBlock, trace: &Trace) -> Body {
    charge_block(b, trace);
    trace.count("binding_block_selections", 1);
    let collect = outline::candidate(r);
    let calls = collect
        || r.blocks
            .iter()
            .any(|b| (0..b.ops.len()).any(|i| outline::Recipe::at(&b.ops, i).is_some()));
    Body::select(ctx, r, b, collect, calls, true)
}

fn context(
    mir: &MirProgram,
    origin: u16,
    layout: MirObjectLayout,
    branches: MirBranchRelaxationPlan,
) -> MirEmitContext<'_> {
    let mut ctx = MirEmitContext::with_layout(mir, origin, layout, branches);
    ctx.summary.storage_layout = Some(MirStorageLayoutProof::from_layout(&ctx.layout));
    ctx.summary.sharing = Some(Default::default());
    ctx.summary.replay = Some(Vec::new());
    ctx.record_machine_blocks = true;
    ctx
}

pub(super) fn revise(previous: &Frozen, input: &PreEmission<'_>, trace: &Trace) -> Option<Frozen> {
    use crate::mir6502::{late_cleanup::preservation::Family, sargs, selection::transaction::Edit};

    let mir = input.program();
    let origin = input.origin();
    let old = &previous.program;
    let (stream, summary, layout) = &previous.linked;
    let decline = |reason: &'static str| {
        trace.count(reason, 1);
        trace.event(
            "regional-dependency",
            || serde_json::json!({"reason":reason}),
        );
        None
    };
    let index = previous.index.as_ref()?;
    if origin != previous.origin
        || mir.globals != old.globals
        || mir.statics != old.statics
        || layout.branches.is_some()
        || layout.outline.is_some()
    {
        return decline("regional_open_inventory");
    }
    let retired = if trace.initial_zp && trace.edit == Some(Edit::Late(Family::SArgs)) {
        let Some(id) = sargs::retired_body(old, mir) else {
            return decline("regional_open_inventory");
        };
        // Removing code can shift deferred data, but the helper itself
        // must not contribute any slots to the retained storage layout.
        if layout.storage_items.iter().any(
            |item| matches!(item, MirStorageItem::RoutineSlot { routine, .. } if *routine == id),
        ) {
            return decline("regional_open_external_storage");
        }
        Some(id)
    } else if mir.routines.len() == old.routines.len()
        && mir.runtime_helpers == old.runtime_helpers
        && mir.machine_blocks == old.machine_blocks
    {
        None
    } else {
        return decline("regional_open_inventory");
    };
    let mut changed = HashSet::new();
    let mut rebound = false;
    let surviving = old.routines.iter().filter(|r| Some(r.id) != retired);
    for (a, b) in surviving.zip(&mir.routines) {
        if a == b {
            continue;
        }
        // A missing entry cannot be treated as a zero-byte replacement.
        // Signatures and other non-emitting interfaces may stay unchanged.
        if a.blocks.is_empty() || b.blocks.is_empty() {
            return decline("regional_missing_entry");
        }
        // The enclosing selector owns allocation legality. For a changed
        // frame require exact outside storage identity before using any body.
        let mut same = a.clone();
        same.blocks.clone_from(&b.blocks);
        rebound |= a.frame != b.frame;
        same.frame.clone_from(&b.frame);
        same.temps.clone_from(&b.temps);
        if trace
            .transaction
            .as_ref()
            .is_some_and(|tx| tx.timed.borrow().contains(&b.id))
            && !(trace.policy.procedures() && trace.edit == Some(Edit::Placement))
        {
            return decline("regional_open_timing");
        }
        if &same != b {
            return decline("regional_open_interface");
        }
        changed.insert(b.id);
    }
    if changed.is_empty() || changed.len() == mir.routines.len() {
        return decline("regional_open_no_partial_region");
    }
    // Include the retired block in the old width and branch accounting.
    // It has no replacement region and contributes no new branch targets.
    changed.extend(retired);
    input.verify().ok()?;
    let mut storage_delta = 0isize;
    let initial = if rebound {
        if crate::mir6502::parameter_homes::persistent::initializers(old).ne(
            crate::mir6502::parameter_homes::persistent::initializers(mir),
        ) {
            return decline("regional_open_entry");
        }
        let deferred = !summary.skipped_ranges.is_empty() || !mir.machine_blocks.is_empty();
        if deferred && !trace.policy.procedures() {
            return decline("regional_open_entry_or_deferred");
        }
        // Compare both maps at the same deferred base. The subsequent
        // width check revisits deferred users after the code size settles.
        // Machine blocks are linked at their final PC in Body::link.
        let prior_end = origin.checked_add(u16::try_from(stream.position()).ok()?)?;
        let mut diagnostics = vec![];
        let candidate = MirObjectLayout::new(mir, origin, Some(prior_end), &mut diagnostics);
        if !diagnostics.is_empty() {
            return decline("regional_open_invalid_storage");
        }
        if trace.policy.procedures() {
            let a = MirStorageLayoutProof::from_layout(layout);
            let b = MirStorageLayoutProof::from_layout(&candidate);
            // Ordinary operands name only their own frame. Machine expressions
            // are always resolved again by the linker at the final address.
            for r in &mir.routines {
                if a.routines.get(&r.id) != b.routines.get(&r.id) && changed.insert(r.id) {
                    if trace.transaction.as_ref()?.timed.borrow().contains(&r.id)
                        && trace.edit != Some(Edit::Placement)
                    {
                        return decline("regional_open_moved_timing");
                    }
                    trace.count("procedure_moved_frames", 1);
                }
            }
        }
        let outside = |layout: &MirObjectLayout| {
            let mut proof = MirStorageLayoutProof::from_layout(layout);
            proof.routines.retain(|id, _| !changed.contains(id));
            proof
                .data
                .retain(|(id, _, _)| id.is_none_or(|id| !changed.contains(&id)));
            proof
        };
        if outside(layout) != outside(&candidate) {
            return decline("regional_open_external_storage");
        }
        storage_delta =
            isize::try_from(i32::from(candidate.storage_end) - i32::from(layout.storage_end))
                .ok()?;
        candidate
    } else {
        layout.clone()
    };
    let storage_end = initial.storage_end;
    let mut ctx = context(mir, origin, initial, Default::default());
    let mut bodies = vec![];
    let mut source = index.bodies.iter();
    let mut regions = vec![];
    let mut current = mir.routines.iter();
    // An edited routine can still share ordinary blocks. Count only those
    // that will also survive the deferred-address rebind below.
    let mut untouched = false;
    let mut share = |body: &Arc<Body>| {
        if !untouched && !summary.skipped_ranges.is_empty() && !body.machine {
            untouched = !body.stream.depends_on_deferred(storage_end);
        }
        Arc::clone(body)
    };
    for a in &old.routines {
        ctx.begin_routine();
        if Some(a.id) == retired {
            let body = source.next()?;
            if !body.machine
                || body.counter != ctx.indirect_call_counter
                || body.scaled != ctx.scaled_y_offset
            {
                return decline("regional_open_processor_state");
            }
            continue;
        }
        let r = current.next()?;
        if changed.contains(&r.id) {
            trace.count("regional_routines", 1);
            let saved = source.as_slice().get(..a.blocks.len())?;
            let last = saved.last()?;
            source.nth(a.blocks.len().checked_sub(1)?)?;
            let collect = outline::candidate(r);
            let calls = collect
                || r.blocks
                    .iter()
                    .any(|b| (0..b.ops.len()).any(|i| outline::Recipe::at(&b.ops, i).is_some()));
            for (i, b) in r.blocks.iter().enumerate() {
                let prior = saved.get(i).filter(|body| {
                    a.temps == r.temps
                        && a.blocks.get(i) == Some(b)
                        && body.entry == Entry::new(&ctx, r, b, collect, calls)
                        && !body.machine
                });
                let body = if let Some(prior) = prior.filter(|_| !rebound) {
                    ctx.indirect_call_counter = prior.counter;
                    ctx.scaled_y_offset = prior.scaled;
                    trace.count("procedure_shared_blocks", 1);
                    share(prior)
                } else {
                    if let Some(tx) = &trace.transaction
                        && !tx.work.borrow_mut().select(r.id, b, mir, trace)
                    {
                        return decline("regional_open_selection_budget");
                    }
                    // Preserve the original coverage charge before consulting
                    // the narrower evidence for a moved frame.
                    let mode = trace.persistence().blocks;
                    let reuse = prior.filter(|_| mode != operands::Strategy::Off)
                        .and_then(|prior| operands::bind(prior, b, layout, &ctx.layout));
                    if let Some(bound) = reuse {
                        if prior.is_some_and(|p| Arc::ptr_eq(p, &bound)) {
                            trace.count("binding_shared_blocks", 1);
                        } else {
                            trace.count("binding_patched_blocks", 1);
                        }
                        if mode == operands::Strategy::Shadow {
                            let fresh = select(&mut ctx, r, b, trace);
                            assert!(operands::same(&fresh, &bound), "changed bound block {:?}", b.id);
                            Arc::new(fresh)
                        } else {
                            charge_block(b, trace);
                            ctx.indirect_call_counter = bound.counter;
                            ctx.scaled_y_offset = bound.scaled;
                            bound
                        }
                    } else {
                        let body = select(&mut ctx, r, b, trace);
                        if body.machine && (!trace.policy.procedures() || a.blocks.get(i) != Some(b)) {
                            return decline("regional_open_machine");
                        }
                        Arc::new(body)
                    }
                };
                regions.push(Region {
                    routine: r,
                    block: b,
                    items: vec![],
                    entry: 0,
                    width: body.stream.position(),
                    tail: is_tail_call(r, b) || body.redirect.is_some(),
                });
                bodies.push(body);
            }
            // Only the indirect-call label counter crosses a routine boundary.
            if ctx.indirect_call_counter != last.counter {
                return decline("regional_open_processor_state");
            }
        } else {
            for _ in &r.blocks {
                let saved = source.next()?;
                ctx.indirect_call_counter = saved.counter;
                ctx.scaled_y_offset = saved.scaled;
                bodies.push(share(saved));
            }
        }
    }
    if source.next().is_some() || !ctx.diagnostics.is_empty() {
        return decline("regional_open_selection");
    }
    let old_width: usize = summary
        .block_ranges
        .iter()
        .filter(|(id, _, _)| changed.contains(id))
        .map(|(_, _, r)| r.len())
        .sum();
    // Displacements are invariant under translation of a whole routine.
    // Prologues precede the first target and are unchanged by this edit.
    let positions = layout::relax(mir, &regions, 0, trace).ok()?;
    let mut branches = index.branches.clone();
    branches
        .direct_targets
        .retain(|(id, _, _)| !changed.contains(id));
    branches
        .direct_targets
        .extend(positions.branches.direct_targets);
    let size = stream
        .position()
        .checked_add_signed(storage_delta)?
        .checked_sub(old_width)?
        .checked_add(positions.payload)?;
    let end = origin.checked_add(u16::try_from(size).ok()?)?;
    let mut diagnostics = vec![];
    let mut next = MirObjectLayout::new(mir, origin, Some(end), &mut diagnostics);
    if !diagnostics.is_empty() || next.storage_end != storage_end {
        return decline("regional_open_storage_end");
    }
    // A changed deferred address can affect omission, operand width and
    // helper sequences. Re-select only its users and reject width changes.
    if size != stream.position() && !summary.skipped_ranges.is_empty() {
        let mut rebind = context(mir, origin, next.clone(), Default::default());
        let mut entries = bodies.iter_mut();
        for r in &mir.routines {
            rebind.begin_routine();
            for b in &r.blocks {
                let body = entries.next()?;
                if body.stream.depends_on_deferred(next.storage_end) {
                    if let Some(tx) = &trace.transaction
                        && !tx.work.borrow_mut().select(r.id, b, mir, trace)
                    {
                        return decline("regional_open_deferred_budget");
                    }
                    let replacement = select(&mut rebind, r, b, trace);
                    if body.stream.position() != replacement.stream.position()
                        || body.redirect != replacement.redirect
                        || body.counter != replacement.counter
                        || body.scaled != replacement.scaled
                    {
                        return decline("regional_open_deferred_width");
                    }
                    *body = Arc::new(replacement);
                } else {
                    rebind.indirect_call_counter = body.counter;
                    rebind.scaled_y_offset = body.scaled;
                }
            }
        }
        if !untouched || !rebind.diagnostics.is_empty() {
            return decline("regional_open_deferred_coverage");
        }
    }
    next.plan.push(
        MirSegmentKind::Code,
        next.storage_end,
        end.checked_sub(next.storage_end)?,
    );
    let mut ctx = context(mir, origin, next, branches.clone());
    ctx.summary.occupied_end = Some(ctx.layout.plan.checked_end(origin)?);
    // The owned linker consumes its stream. Only the new aggregate copy
    // needs to be materialized. Both immutable indices share old bodies.
    ctx.bodies = bodies
        .iter()
        .map(|b| b.as_ref().clone())
        .collect::<Vec<_>>()
        .into_iter();
    let mut out = TrackedEmitter::planning(origin);
    emit_storage(&mut ctx, &mut out);
    for r in &mir.routines {
        emit_routine(&mut ctx, r, &mut out);
    }
    if !ctx.diagnostics.is_empty() || out.position() != size || !ctx.bodies.as_slice().is_empty() {
        return decline("regional_open_relink");
    }
    out.checked_relocations().ok()?;
    trace.regional_copy(mir);
    trace.count("regional_relinks", 1);
    Some(Frozen {
        origin,
        program: mir.clone(),
        linked: (out, ctx.summary, ctx.layout),
        index: Some(Index { bodies, branches }),
    })
}

#[cfg(test)]
#[atari_test::case]
fn standalone_interior_measurement_agrees_with_independent_link() {
    use crate::mir6502::selection::planning::Policy;
    let src = "BYTE left=$0685,right=$0686,source=$0694
        PROC Observe(BYTE first,second) left=first right=second RETURN
        PROC Forward(BYTE tag) Observe(0,tag) RETURN
        PROC Other() left=1 RETURN
        PROC Main() Forward(source) Other() RETURN";
    for origin in [0x3000, 0x41c7] {
        let before = super::super::tests::program(src, false, origin);
        let after = super::super::tests::program(src, true, origin);
        assert!(
            before.routines[1..before.routines.len() - 1]
                != after.routines[1..after.routines.len() - 1]
        );
        let mut t = Trace::disabled();
        t.policy = Policy::Observe;
        t.planned = true;
        t.transaction = Some(Default::default());
        let tx = t.transaction.as_ref().unwrap();
        tx.core().unwrap();
        freeze(&before, origin, &t).unwrap();
        let base = tx.plans.borrow();
        let trial = PreEmission::new(&after, origin);
        let revised = revise(&base[0], &trial, &t).unwrap();
        let full = build(
            &trial,
            View::Physical(&[], true),
            &Trace::disabled(),
            None,
            None,
            None,
        )
        .unwrap();
        let first = &base[0].index.as_ref().unwrap().bodies;
        let second = &revised.index.as_ref().unwrap().bodies;
        assert!(first.iter().zip(second).any(|(a, b)| Arc::ptr_eq(a, b)));
        assert!(first.iter().zip(second).any(|(a, b)| !Arc::ptr_eq(a, b)));
        assert_eq!(revised.linked.1.block_ranges, full.1.block_ranges);
        assert_eq!(revised.linked.1.occupied_end, full.1.occupied_end);
        assert_eq!(
            revised.linked.0.finish_with_relocations().unwrap(),
            full.0.finish_with_relocations().unwrap()
        );
        assert!(revise(&base[0], &PreEmission::new(&after, origin + 1), &t).is_none());
    }
}

#[cfg(test)]
#[atari_test::case]
fn standalone_local_failure_preserves_prior_version_and_sibling_blocks() {
    use crate::mir6502::selection::planning::Policy;
    let src = "BYTE src=$0681,dst=$0682
        PROC Draw() IF src=1 THEN dst=3 ELSE dst=5 FI RETURN
        PROC Main() Draw() RETURN";
    let origin = 0x3000;
    let before = super::super::tests::program(src, false, origin);
    let next = super::super::tests::program(&src.replace("dst=3", "dst=4"), false, origin);
    let mut trace = Trace::disabled();
    trace.planned = true;
    trace.transaction = Some(Default::default());
    trace.policy = Policy::Local;
    let tx = trace.transaction.as_ref().unwrap();
    tx.core().unwrap();
    freeze(&before, origin, &trace).unwrap();
    let plans = tx.plans.borrow();
    let first = revise(&plans[0], &PreEmission::new(&next, origin), &trace).unwrap();
    let a = &plans[0].index.as_ref().unwrap().bodies;
    let b = &first.index.as_ref().unwrap().bodies;
    let n = before.routines[0].blocks.len();
    assert!(a[..n].iter().zip(&b[..n]).any(|(x, y)| Arc::ptr_eq(x, y)));
    let mut broken = next.clone();
    broken.routines[0].blocks.clear();
    assert!(revise(&first, &PreEmission::new(&broken, origin), &trace).is_none());
    let control = build(
        &PreEmission::new(&next, origin),
        View::Physical(&[], true),
        &Trace::disabled(),
        None,
        None,
        None,
    )
    .unwrap();
    assert_eq!(
        first.linked.0.finish_with_relocations().unwrap(),
        control.0.finish_with_relocations().unwrap()
    );
    assert!(tx.available());
}
