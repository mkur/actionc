//! General block selection. A bound label resets the CPU tracker. Keep
//! block-local offsets until the transfer solver has placed its labels.
use super::*;
use crate::mir6502::{branch_sharing, outline};
use std::ops::Range;
use std::sync::Arc;

type Result<T> = std::result::Result<T, Vec<MirDiagnostic>>;

mod regional;

/// A bound block starts a fresh CPU tracker. The two other pieces of
/// incoming state cross that boundary. In particular a jump to a newly
/// empty successor can change tail selection without changing this block.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Entry {
    owner: (RoutineId, MirBlockId),
    counter: u32,
    scaled: Option<u16>,
    tail: bool,
    collect: bool,
    calls: bool,
}

impl Entry {
    fn new(
        ctx: &MirEmitContext<'_>,
        r: &MirRoutine,
        b: &MirBlock,
        collect: bool,
        calls: bool,
    ) -> Self {
        Self {
            owner: (r.id, b.id),
            counter: ctx.indirect_call_counter,
            scaled: ctx.scaled_y_offset,
            tail: is_tail_call(r, b),
            collect,
            calls,
        }
    }
}

#[derive(Clone)]
pub(in crate::mir6502::emit) struct Body {
    entry: Entry,
    stream: TrackedEmitter,
    calls: outline::CallLayout,
    sites: outline::Sites,
    sharing: Option<outline::Operations>,
    offsets: Vec<(usize, usize, bool)>,
    redirect: Option<usize>,
    counter: u32,
    scaled: Option<u16>,
    machine: bool,
}

impl Body {
    fn select(
        ctx: &mut MirEmitContext<'_>,
        r: &MirRoutine,
        b: &MirBlock,
        collect: bool,
        calls: bool,
        observe: bool,
    ) -> Self {
        let mut stream = TrackedEmitter::planning(ctx.origin);
        ctx.operation_ranges = observe.then(Vec::new);
        let entry = Entry::new(ctx, r, b, collect, calls);
        let redirect = select_body(ctx, r, b, &mut stream, entry.tail, collect, calls);
        let summary = &mut ctx.summary;
        Self {
            entry,
            stream,
            redirect,
            calls: std::mem::take(&mut summary.calls),
            sites: std::mem::take(&mut summary.outline_sites),
            sharing: summary.sharing.as_mut().map(std::mem::take),
            offsets: ctx.operation_ranges.take().unwrap_or_default(),
            counter: ctx.indirect_call_counter,
            scaled: ctx.scaled_y_offset,
            machine: b
                .ops
                .iter()
                .any(|o| matches!(o, MirOp::MachineBlock { .. })),
        }
    }

    pub(in crate::mir6502::emit) fn link(
        self,
        ctx: &mut MirEmitContext<'_>,
        r: &MirRoutine,
        b: &MirBlock,
        out: &mut TrackedEmitter,
        tail: bool,
        collect: bool,
        calls: bool,
    ) -> Option<usize> {
        // Current-address expressions and inline literals require their
        // final PC. Do not retain provisional machine observations.
        if self.machine {
            return select_body(ctx, r, b, out, tail, collect, calls);
        }
        let base = out.position();
        let shift = |range: Range<usize>| base + range.start..base + range.end;
        ctx.indirect_call_counter = self.counter;
        ctx.scaled_y_offset = self.scaled;
        ctx.summary.calls.direct.extend(
            self.calls
                .direct
                .into_iter()
                .map(|(key, (id, range))| (key, (id, shift(range)))),
        );
        ctx.summary.outline_sites.extend(
            self.sites
                .into_iter()
                .map(|(key, site)| (key, site.shifted(base))),
        );
        if let (Some(all), Some(sites)) = (&mut ctx.summary.sharing, self.sharing) {
            all.extend(sites.into_iter().map(|(key, range)| (key, shift(range))));
        }
        for (i, (start, end, tail)) in self.offsets.into_iter().enumerate() {
            ctx.op_range(r.id, b.id, Some(i), base + start, base + end, tail);
        }
        if let Err(d) = out.append_forms(self.stream) {
            ctx.diagnostics
                .push(MirDiagnostic::block(&r.name, &b.label, d.message));
        }
        self.redirect.map(|pc| base + pc)
    }
}

fn error(message: &str) -> Vec<MirDiagnostic> {
    vec![MirDiagnostic {
        routine: None,
        block: None,
        message: message.into(),
    }]
}

/// A linked sharing proposal has already frozen some transfers. Its
/// direct branches neither participate in nor seed ordinary relaxation.
fn frozen(
    layout: &MirObjectLayout,
    r: &MirRoutine,
    b: &MirBlock,
    next: Option<MirBlockId>,
) -> Result<Option<usize>> {
    let Some(plan) = &layout.branches else {
        return Ok(None);
    };
    let key = (r.id, b.id);
    match &b.terminator {
        MirTerminator::Jump(e) => Ok(plan.carry_opcode(key, e, next).map_err(error)?.map(|_| 2)),
        MirTerminator::Branch {
            cond,
            then_edge,
            else_edge,
        } => Ok(plan
            .redirect(key, cond, then_edge, else_edge, next)
            .map_err(error)?
            .map(|d| {
                2 + d.remaining.map_or(0, |t| {
                    if edge_is_pure_return(
                        r,
                        if t == then_edge.target {
                            then_edge
                        } else {
                            else_edge
                        },
                    ) {
                        1
                    } else {
                        3
                    }
                })
            })),
        _ => Ok(None),
    }
}

fn build(
    input: &PreEmission<'_>,
    view: View<'_>,
    trace: &Trace,
    outline: Option<&Arc<outline::Plan>>,
    branches: Option<&Arc<branch_sharing::Plan>>,
    mut capture: Option<&mut Option<regional::Index>>,
) -> Result<(TrackedEmitter, MirEmissionSummary, MirObjectLayout)> {
    input.verify()?;
    let mir = input.program();
    let origin = input.origin();
    let mut diagnostics = Vec::new();
    let inline = MirObjectLayout::new(mir, origin, Some(origin), &mut diagnostics);
    let mut base = inline.storage_end;
    let storage = usize::from(base.saturating_sub(origin));
    let mut bodies: Vec<Body> = Vec::new();
    let mut regions = Vec::new();
    trace.work("plan_layout_solves");
    for iteration in 0..16 {
        trace.count("plan_layout_iterations", 1);
        let mut errors = Vec::new();
        let mut layout = MirObjectLayout::new(mir, origin, Some(base), &mut errors);
        layout.outline = outline.cloned();
        layout.branches = branches.cloned();
        let mut ctx = MirEmitContext::with_layout(mir, origin, layout, Default::default());
        let physical = matches!(view, View::Physical(..));
        if physical {
            ctx.summary.storage_layout = Some(MirStorageLayoutProof::from_layout(&ctx.layout));
            ctx.summary.sharing = matches!(view, View::Physical(_, true)).then(Default::default);
        }
        let mut index = 0;
        regions.clear();
        if iteration == 0 {
            trace.work("plan_form_passes");
        }
        for r in &mir.routines {
            ctx.begin_routine();
            let collect = ctx.summary.sharing.is_some() && outline::candidate(r);
            let calls = collect
                || (physical
                    && r.blocks.iter().any(|b| {
                        (0..b.ops.len()).any(|i| outline::Recipe::at(&b.ops, i).is_some())
                    }));
            let mut prologue = TrackedEmitter::planning(origin);
            select_prologue(mir, r, &mut prologue);
            for (j, b) in r.blocks.iter().enumerate() {
                if iteration != 0 {
                    trace.count("plan_dependency_visits", 1);
                }
                let new_body = index == bodies.len();
                if new_body
                    || bodies[index].entry != Entry::new(&ctx, r, b, collect, calls)
                    || bodies[index].stream.depends_on_deferred(inline.storage_end)
                {
                    let body = Body::select(
                        &mut ctx,
                        r,
                        b,
                        collect,
                        calls,
                        trace.transaction.is_some() || trace.final_artifact() && trace.wants(r.id),
                    );
                    if trace.policy == crate::mir6502::selection::planning::Policy::Observe {
                        trace.count("planning_form_operations", b.ops.len());
                    }
                    if new_body {
                        bodies.push(body)
                    } else {
                        trace.count("plan_reselected_blocks", 1);
                        bodies[index] = body;
                    }
                } else {
                    ctx.scaled_y_offset = bodies[index].scaled;
                    ctx.indirect_call_counter = bodies[index].counter;
                }
                let body = &bodies[index];
                let end = frozen(&ctx.layout, r, b, r.blocks.get(j + 1).map(|b| b.id))?;
                regions.push(Region {
                    routine: r,
                    block: b,
                    items: Vec::new(),
                    entry: if j == 0 { prologue.position() } else { 0 },
                    width: body.stream.position() + end.unwrap_or(0),
                    tail: is_tail_call(r, b) || body.redirect.is_some() || end.is_some(),
                });
                index += 1;
            }
        }
        let mut helpers = TrackedEmitter::planning(origin);
        emit_outline(&mut ctx, &mut helpers);
        if !ctx.diagnostics.is_empty() {
            errors.extend(ctx.diagnostics);
        }
        let positions = layout::relax(mir, &regions, storage, trace)
            .map_err(|_| error("MIR forward-branch relaxation did not converge"))?;
        let size = positions.payload + helpers.position();
        let next = origin.saturating_add(size as u16);
        if next > base {
            // Provisional diagnostics are retried at the new placement.
            // A failed selection may have emitted only part of a block,
            // so retry its instructions along with its diagnostics.
            if !errors.is_empty() {
                bodies.clear();
            }
            base = next;
            continue;
        }
        diagnostics.append(&mut errors);
        let mut layout = ctx.layout;
        layout.plan.push(
            MirSegmentKind::Code,
            layout.storage_end,
            next.saturating_sub(layout.storage_end),
        );
        let mut ctx = MirEmitContext::with_layout(mir, origin, layout, positions.branches);
        ctx.summary.occupied_end = ctx.layout.plan.checked_end(origin);
        ctx.diagnostics = diagnostics;
        if trace.transaction.is_some() {
            ctx.summary.replay = Some(Vec::new());
        } else if trace.final_artifact() {
            ctx.trace = trace.clone();
            trace_final_layout(&ctx);
        }
        if let View::Physical(references, sharing) = view {
            ctx.summary.sharing = sharing.then(Default::default);
            ctx.summary.storage_layout = Some(MirStorageLayoutProof::from_layout(&ctx.layout));
            if trace.transaction.is_none() {
                populate_physical_memory(
                    &mut ctx.summary.physical_memory,
                    mir,
                    origin,
                    &ctx.layout,
                    references,
                    trace,
                );
            }
        }
        ctx.record_machine_blocks = !matches!(view, View::Plain);
        if let Some(slot) = capture.take() {
            *slot = Some(regional::Index {
                branches: ctx.branch_plan.clone(),
                bodies: bodies.iter().cloned().map(Arc::new).collect(),
            });
        }
        ctx.bodies = bodies.into_iter();
        let mut out = TrackedEmitter::planning(origin);
        emit_storage(&mut ctx, &mut out);
        let boundary = trace.transaction.as_ref().and_then(|tx| {
            (!trace.policy.regional()
                && tx.plans.borrow().is_empty()
                && mir.machine_blocks.is_empty()
                && ctx
                    .layout
                    .plan
                    .allocations
                    .iter()
                    .all(|a| a.segment != MirSegmentKind::DeferredData))
            .then(|| boundary(mir))
            .flatten()
        });
        for (index, routine) in mir.routines.iter().enumerate() {
            if boundary == Some(index) {
                trace
                    .transaction
                    .as_ref()
                    .unwrap()
                    .prefix
                    .replace(Some(Prefix {
                        index,
                        stream: out.clone(),
                        summary: ctx.summary.clone(),
                        counter: ctx.indirect_call_counter,
                    }));
            }
            emit_routine(&mut ctx, routine, &mut out);
        }
        emit_outline(&mut ctx, &mut out);
        if !ctx.diagnostics.is_empty() {
            return Err(ctx.diagnostics);
        }
        if size != out.position()
            || positions.ranges != ctx.summary.block_ranges
            || !ctx.bodies.as_slice().is_empty()
        {
            return Err(error(
                "internal MIR6502 plan disagreement: linked block boundary",
            ));
        }
        return Ok((out, ctx.summary, ctx.layout));
    }
    diagnostics.extend(error(
        "MIR layout did not converge while placing deferred storage",
    ));
    Err(diagnostics)
}

type Linked = (TrackedEmitter, MirEmissionSummary, MirObjectLayout);

/// No borrowed evidence survives an edit. The cache owns the exact verified
/// input and unpatched forms. A caller supplies its own observation history.
pub(in crate::mir6502) struct Frozen {
    program: MirProgram,
    origin: u16,
    linked: Linked,
    index: Option<regional::Index>,
}

impl Frozen {
    pub(in crate::mir6502) fn revise(
        &self,
        input: &PreEmission<'_>,
        trace: &Trace,
    ) -> Option<Self> {
        let revised = regional::revise(self, input, trace)?;
        // Untimed differential build only. Give a fresh selector the exact
        // edited MIR, never an index, layout or branch choice from the trial.
        if option_env!("ACTIONC_VERIFY_PROCEDURES") == Some("1") {
            let full = build(
                input,
                View::Physical(&[], true),
                &Trace::disabled(),
                None,
                None,
                None,
            )
            .expect("fixed selection failed");
            assert_eq!(revised.linked.1.block_ranges, full.1.block_ranges);
            assert_eq!(revised.linked.1.occupied_end, full.1.occupied_end);
            assert_eq!(
                revised.linked.0.clone().finish_with_relocations().unwrap(),
                full.0.finish_with_relocations().unwrap()
            );
            trace.count("fixed_procedure_links_checked", 1);
        }
        #[cfg(test)]
        if trace.fixed_link(input.program(), input.origin()) {
            let mut index = None;
            let linked = build(
                input, View::Physical(&[], true), &Trace::disabled(), None, None, Some(&mut index),
            ).expect("fresh standalone selection");
            assert_eq!(revised.linked.1.block_ranges, linked.1.block_ranges);
            assert_eq!(revised.linked.1.occupied_end, linked.1.occupied_end);
            assert!(revised.linked.0.finish_with_relocations().unwrap()
                == linked.0.clone().finish_with_relocations().unwrap(), "changed link");
            return Some(Self {
                origin: input.origin(), program: input.program().clone(), linked, index,
            });
        }
        Some(revised)
    }

    pub(in crate::mir6502) fn input(&self) -> (&MirProgram, u16) {
        (&self.program, self.origin)
    }
}

pub(in crate::mir6502) fn freeze(program: &MirProgram, origin: u16, trace: &Trace) -> Result<()> {
    let tx = trace.transaction.as_ref().unwrap();
    // A resumed or rebuilt core is already the admitted competitor.
    if !tx.plans.borrow().is_empty() && !(trace.policy.regional() && tx.needs_layout()) {
        return Ok(());
    }
    let request = trace.child("emission-request", "reference-plan");
    let input = PreEmission::new(program, origin);
    input.verify()?;
    tx.solve()?;
    let mut index = None;
    let capture = trace.policy.regional()
        || trace.policy == crate::mir6502::selection::planning::Policy::Observe;
    let mut linked = build(
        &input,
        View::Physical(&[], true),
        &request,
        None,
        None,
        capture.then_some(&mut index),
    )?;
    linked.0.checked_relocations().map_err(patch_errors)?;
    // A resumed core owns a separate executable. Its caller retains the
    // complete reference for rollback, including all proof inputs.
    if !trace.retrying() {
        tx.plans.borrow_mut().clear();
    }
    tx.plans.borrow_mut().push(Frozen {
        program: program.clone(),
        origin,
        linked,
        index,
    });
    tx.freeze();
    Ok(())
}

pub(in crate::mir6502::emit) fn link(
    input: &PreEmission<'_>,
    view: View<'_>,
    trace: &Trace,
    outline: Option<&Arc<outline::Plan>>,
    branches: Option<&Arc<branch_sharing::Plan>>,
) -> Result<Linked> {
    let Some(tx) = &trace.transaction else {
        if let Some(history) = &trace.observation
            && outline.is_none()
            && branches.is_none()
        {
            let prediction = history
                .borrow()
                .as_ref()
                .and_then(|base| regional::revise(base, input, trace));
            let mut index = None;
            let result = build(input, view, trace, None, None, Some(&mut index))?;
            if let Some(expected) = prediction {
                if expected.linked.0.position() != result.0.position()
                    || expected.linked.1.block_ranges != result.1.block_ranges
                    || expected.linked.1.occupied_end != result.1.occupied_end
                {
                    return Err(error(
                        "regional prediction disagrees with complete measurement",
                    ));
                }
                trace.count("regional_predictions_checked", 1);
            }
            history.replace(Some(Frozen {
                origin: input.origin(),
                program: input.program().clone(),
                linked: result.clone(),
                index,
            }));
            return Ok(result);
        }
        return build(input, view, trace, outline, branches, None);
    };
    input.verify()?;
    let mir = input.program();
    let origin = input.origin();
    let plain = outline.is_none() && branches.is_none();
    let cached = tx
        .plans
        .borrow()
        .iter()
        .find(|p| plain && p.origin == origin && p.program == *mir)
        .map(|p| p.linked.clone());
    let (stream, mut summary, layout) = if let Some(linked) = cached {
        trace.work("plan_reuses");
        linked
    } else {
        tx.solve()?;
        let mut linked = build(
            input,
            View::Physical(&[], true),
            trace,
            outline,
            branches,
            None,
        )?;
        linked.0.checked_relocations().map_err(patch_errors)?;
        if plain {
            tx.plans.borrow_mut().push(Frozen {
                program: mir.clone(),
                origin,
                linked: linked.clone(),
                index: None,
            });
        }
        tx.freeze();
        linked
    };
    if trace.final_artifact() {
        let mut ctx = MirEmitContext::with_layout(mir, origin, layout.clone(), Default::default());
        ctx.summary.occupied_end = summary.occupied_end;
        ctx.trace = trace.clone();
        trace_final_layout(&ctx);
        for &(r, b, op, start, end, tail) in summary.replay.as_deref().unwrap_or_default() {
            trace.emitted_range(r, b, op, start, end, tail);
        }
    }
    if let View::Physical(references, sharing) = view {
        if !sharing {
            summary.sharing = None;
        }
        populate_physical_memory(
            &mut summary.physical_memory,
            mir,
            origin,
            &layout,
            references,
            trace,
        );
    }
    Ok((stream, summary, layout))
}

/// A tail of at most four straight-line routines. Entry labels kill
/// tracked CPU state. Only symbolic calls cross the boundary, so resolving
/// their operands again is sufficient even when routine addresses move.
pub(in crate::mir6502) struct Prefix {
    index: usize,
    stream: TrackedEmitter,
    summary: MirEmissionSummary,
    counter: u32,
}

fn boundary(mir: &MirProgram) -> Option<usize> {
    let count = mir
        .routines
        .iter()
        .rev()
        .take(4)
        .take_while(|r| {
            r.blocks.len() == 1
                && matches!(
                    r.blocks[0].terminator,
                    MirTerminator::Return | MirTerminator::Exit
                )
                && r.blocks[0].ops.len() <= 64
        })
        .count()
        .min(mir.routines.len().saturating_sub(1));
    (count > 0).then_some(mir.routines.len() - count)
}

/// Exact packaged byte delta or unknown. The caller still owes all alias,
/// register, exit, timing and per-routine checks. Never infer legality here.
pub(in crate::mir6502) fn price_suffix(
    before: &PreEmission<'_>,
    after: &PreEmission<'_>,
    trace: &Trace,
) -> Option<isize> {
    let tx = trace.transaction.as_ref()?;
    let Prefix {
        index,
        mut stream,
        summary,
        counter,
    } = tx.prefix.take()?;
    let previous = before.program();
    let mir = after.program();
    let origin = after.origin();
    if origin != before.origin()
        || boundary(mir)? != index
        || previous.routines.len() != mir.routines.len()
    {
        return None;
    }
    // Require identical helpers, storage, frames, signatures and CFG.
    // The local rewrite owns the exact operation changes in this suffix.
    let mut same = previous.clone();
    for (old, new) in same.routines[index..]
        .iter_mut()
        .zip(&mir.routines[index..])
    {
        old.blocks[0].ops.clone_from(&new.blocks[0].ops);
    }
    if same != *mir {
        return None;
    }
    after.verify().ok()?;
    let (layout, old_len) = {
        let plans = tx.plans.borrow();
        let p = plans
            .iter()
            .find(|p| p.program == *previous && p.origin == origin)?;
        (p.linked.2.clone(), p.linked.0.position())
    };
    let mut ctx = MirEmitContext::with_layout(mir, origin, layout, Default::default());
    ctx.summary = summary;
    ctx.indirect_call_counter = counter;
    for routine in &mir.routines[index..] {
        trace.count("local_region_visits", 1);
        emit_routine(&mut ctx, routine, &mut stream);
    }
    if !ctx.diagnostics.is_empty() {
        return None;
    }
    let code = ctx.layout.plan.allocations.last_mut()?;
    if code.segment != MirSegmentKind::Code {
        return None;
    }
    code.len = origin
        .checked_add(u16::try_from(stream.position()).ok()?)?
        .checked_sub(code.start)?;
    let end = ctx.layout.plan.checked_end(origin)?;
    if end > ctx.summary.occupied_end? {
        return None;
    }
    ctx.summary.occupied_end = Some(end);
    stream.checked_relocations().ok()?;
    let delta = crate::codegen::load_file_len(stream.position()) as isize
        - crate::codegen::load_file_len(old_len) as isize;
    tx.plans.borrow_mut().push(Frozen {
        program: mir.clone(),
        origin,
        linked: (stream, ctx.summary, ctx.layout),
        index: None,
    });
    Some(delta)
}

#[cfg(test)]
#[atari_test::case]
fn standalone_symbolic_entry_includes_machine_context_and_owner() {
    let origin = 0x3000;
    let mir = super::tests::program(
        "BYTE dst=$0685 PROC SaveValue() dst=1 RETURN PROC Main() SaveValue() RETURN",
        false,
        origin,
    );
    let r = &mir.routines[0];
    let b = &r.blocks[0];
    let mut diagnostics = Vec::new();
    let layout = MirObjectLayout::new(&mir, origin, Some(origin), &mut diagnostics);
    assert!(diagnostics.is_empty());
    let mut ctx = MirEmitContext::with_layout(&mir, origin, layout, Default::default());
    let body = Body::select(&mut ctx, r, b, false, false, true);
    assert_eq!(body.entry.owner, (r.id, b.id));
    assert_ne!(body.entry, Entry::new(&ctx, r, b, false, true));
    ctx.indirect_call_counter = 1;
    assert_ne!(body.entry, Entry::new(&ctx, r, b, false, false));
    ctx.indirect_call_counter = 0;
    ctx.scaled_y_offset = Some(0);
    assert_ne!(body.entry, Entry::new(&ctx, r, b, false, false));
}
