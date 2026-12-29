use super::*;
use crate::codegen::CodegenRelocation;

pub(super) struct Positions {
    pub(super) branches: MirBranchRelaxationPlan,
    pub(super) measurements: MirEmissionMeasurements,
    pub(super) labels: HashMap<Label, usize>,
    pub(super) ranges: Vec<(RoutineId, MirBlockId, std::ops::Range<usize>)>,
    pub(super) ends: Vec<Vec<Form>>,
    pub(super) payload: usize,
}

pub(super) struct Resolved<'a> {
    pub(super) mir: &'a MirProgram,
    pub(super) origin: u16,
    pub(super) regions: Vec<Region<'a>>,
    pub(super) layout: MirObjectLayout,
    pub(super) positions: Positions,
    pub(super) occupied_end: u32,
    pub(super) relocations: Vec<CodegenRelocation>,
}

impl Resolved<'_> {
    pub(super) fn packaged_len(&self) -> usize {
        crate::codegen::load_file_len(self.positions.payload)
    }
}

fn place(mir: &MirProgram, origin: u16, base: u16) -> Result<MirObjectLayout, Unsupported> {
    let mut diagnostics = Vec::new();
    let layout = MirObjectLayout::new(mir, origin, Some(base), &mut diagnostics);
    if !diagnostics.is_empty() {
        return Err(Unsupported::Storage);
    }
    // Never use a saturated cursor as evidence of available address space.
    let mut inline = u32::from(origin);
    let mut deferred = u32::from(base);
    for a in &layout.plan.allocations {
        let cursor = if a.segment == MirSegmentKind::DeferredData {
            &mut deferred
        } else {
            &mut inline
        };
        if *cursor != u32::from(a.start) {
            return Err(Unsupported::Overflow);
        }
        *cursor += u32::from(a.len);
    }
    if inline != u32::from(layout.storage_end) || deferred > 65536 {
        return Err(Unsupported::Overflow);
    }
    Ok(layout)
}

fn positions(
    regions: &[Region<'_>],
    storage: usize,
    branches: &MirBranchRelaxationPlan,
    trace: &Trace,
) -> Result<Positions, Unsupported> {
    let mut measurements = MirEmissionMeasurements::default();
    let mut labels = HashMap::new();
    let mut ranges = Vec::new();
    let mut ends = Vec::new();
    let mut payload = storage;
    for (i, region) in regions.iter().enumerate() {
        trace.count("plan_region_visits", 1);
        let id = region.routine.id;
        let block = region.block.id;
        labels.entry(Label::Routine(id)).or_insert(payload);
        payload += region.entry;
        labels.insert(Label::Block(id, block), payload);
        let start = payload;
        measurements.block_positions.insert((id, block), start);
        payload += region.width;
        if !region.tail && matches!(region.block.terminator, MirTerminator::Branch { .. }) {
            measurements.branch_positions.insert((id, block), payload);
        }
        let next = regions
            .get(i + 1)
            .filter(|r| r.routine.id == id)
            .map(|r| r.block.id);
        let end = branch::transfers(region, next, payload, &measurements, branches)?;
        for form in &end {
            if let Form::Bind(label) = form {
                labels.insert(*label, payload);
            }
            payload += usize::from(form.size_and_cycles().0);
        }
        ends.push(end);
        ranges.push((id, block, start..payload));
    }
    Ok(Positions {
        branches: MirBranchRelaxationPlan::default(),
        measurements,
        labels,
        ranges,
        ends,
        payload,
    })
}

pub(super) fn relax(
    mir: &MirProgram,
    regions: &[Region<'_>],
    storage: usize,
    trace: &Trace,
) -> Result<Positions, Unsupported> {
    let count = regions
        .iter()
        .filter(|r| matches!(r.block.terminator, MirTerminator::Branch { .. }))
        .count();
    let mut plan = MirBranchRelaxationPlan::default();
    for _ in 0..=count.saturating_mul(2) {
        trace.count("plan_relaxation_iterations", 1);
        let current = positions(regions, storage, &plan, trace)?;
        if extend_branch_relaxation_plan(mir, &current.measurements, &mut plan) {
            continue;
        }
        let mut failure = None;
        let target = self_enabling_target(mir, &current.measurements, &plan, |trial| {
            trace.count("plan_shortening_trials", 1);
            match positions(regions, storage, &trial, trace) {
                Ok(p) => p.measurements,
                Err(reason) => {
                    failure = Some(reason);
                    MirEmissionMeasurements::default()
                }
            }
        });
        if let Some(reason) = failure {
            return Err(reason);
        }
        if let Some(target) = target {
            plan.direct_targets.insert(target);
            continue;
        }
        return Ok(Positions {branches: plan, ..current});
    }
    Err(Unsupported::Relaxation)
}

pub(super) fn resolve<'a>(
    mir: &'a MirProgram,
    origin: u16,
    trace: &Trace,
) -> Result<Resolved<'a>, Unsupported> {
    solve(mir, origin, trace, 16)
}

pub(super) fn solve<'a>(
    mir: &'a MirProgram,
    origin: u16,
    trace: &Trace,
    limit: usize,
) -> Result<Resolved<'a>, Unsupported> {
    physical::check_storage(mir)?;
    let inline = place(mir, origin, origin)?;
    let mut base = inline.storage_end;
    let mut layout = place(mir, origin, base)?;
    let storage = usize::from(layout.storage_end - origin);
    trace.work("plan_form_passes");
    let mut regions = select(mir, &layout)?;
    trace.work("plan_layout_solves");
    for _ in 0..limit {
        trace.count("plan_layout_iterations", 1);
        let positions = relax(mir, &regions, storage, trace)?;
        let next = u16::try_from(usize::from(origin) + positions.payload)
            .map_err(|_| Unsupported::Overflow)?;
        if next <= base {
            layout.plan.push(
                MirSegmentKind::Code,
                layout.storage_end,
                next - layout.storage_end,
            );
            let occupied_end = layout
                .plan
                .checked_end(origin)
                .ok_or(Unsupported::Overflow)?;
            let relocations = validate(&regions, &positions, origin, trace)?;
            return Ok(Resolved {
                mir,
                origin,
                regions,
                layout,
                positions,
                occupied_end,
                relocations,
            });
        }
        let moved = place(mir, origin, next)?;
        if moved.storage_end != layout.storage_end {
            return Err(Unsupported::Storage);
        }
        // State is forgotten at each bound label. Re-select the entire block
        // for a changed operand, including any previously omitted load.
        if layout
            .plan
            .allocations
            .iter()
            .any(|a| a.segment == MirSegmentKind::DeferredData)
        {
            for r in &mut regions {
                trace.count("plan_dependency_visits", 1);
                if r.block.ops.iter().any(|op| match op {
                    MirOp::Load {
                        src: MirAddr::Direct(m),
                        ..
                    }
                    | MirOp::Store {
                        dst: MirAddr::Direct(m),
                        ..
                    } => layout.direct_mem(r.routine.id, m) != moved.direct_mem(r.routine.id, m),
                    _ => false,
                }) {
                    trace.count("plan_reselected_blocks", 1);
                    *r = region(mir, r.routine, r.block, &moved)?;
                }
            }
        }
        base = next;
        layout = moved;
    }
    Err(Unsupported::Convergence)
}

pub(super) fn checked_address(base: u16, addend: i32) -> Result<u16, Unsupported> {
    i32::from(base)
        .checked_add(addend)
        .and_then(|v| u16::try_from(v).ok())
        .ok_or(Unsupported::Relocation)
}

fn validate(
    regions: &[Region<'_>],
    p: &Positions,
    origin: u16,
    trace: &Trace,
) -> Result<Vec<CodegenRelocation>, Unsupported> {
    let mut relocations = Vec::new();
    for (i, r) in regions.iter().enumerate() {
        let mut pc = p.ranges[i].2.start;
        for form in r
            .items
            .iter()
            .map(|item| item.form)
            .chain(p.ends[i].iter().copied())
        {
            let fixup = match form {
                Form::Branch(_, label) | Form::Jump(label) | Form::Call(label) => {
                    let target = *p.labels.get(&label).ok_or(Unsupported::Relocation)?;
                    let kind = if matches!(form, Form::Branch(..)) {
                        branch::displacement(pc, target).ok_or(Unsupported::Relocation)?;
                        trace.event("plan-branch", || {
                            serde_json::json!({
                                "pc": pc, "target":target,
                                "taken":branch::branch_cycles(origin,pc,target,true),
                                "untaken":branch::branch_cycles(origin,pc,target,false)
                            })
                        });
                        CodegenRelocationKind::Relative8
                    } else {
                        CodegenRelocationKind::Word16
                    };
                    Some((
                        u16::try_from(target).map_err(|_| Unsupported::Relocation)?,
                        kind,
                    ))
                }
                Form::Byte(Byte::Lda(a) | Byte::Ldx(a) | Byte::Sta(a) | Byte::Stx(a)) => match a {
                    Access::Absolute(addr) if addr.is_output_relative() => Some((
                        addr.address()
                            .checked_sub(origin)
                            .ok_or(Unsupported::Relocation)?,
                        CodegenRelocationKind::Word16,
                    )),
                    Access::Absolute(addr) if addr.address() <= 255 => {
                        return Err(Unsupported::Relocation);
                    }
                    _ => None,
                },
                _ => None,
            };
            if let Some((target_offset, kind)) = fixup {
                checked_address(origin, i32::from(target_offset))?;
                let value_offset = u16::try_from(pc + 1).map_err(|_| Unsupported::Relocation)?;
                if pc + 1 + usize::from(kind.width()) > p.payload {
                    return Err(Unsupported::Relocation);
                }
                relocations.push(CodegenRelocation {
                    value_offset,
                    target_offset,
                    addend: 0,
                    kind,
                });
            }
            pc += usize::from(form.size_and_cycles().0);
        }
        if pc != p.ranges[i].2.end {
            return Err(Unsupported::Relocation);
        }
    }
    Ok(relocations)
}
