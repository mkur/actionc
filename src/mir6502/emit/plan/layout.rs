use super::*;

pub(super) struct Positions {
    pub(super) measurements: MirEmissionMeasurements,
    pub(super) labels: HashMap<Label, usize>,
    pub(super) ranges: Vec<(RoutineId, MirBlockId, std::ops::Range<usize>)>,
    pub(super) ends: Vec<Vec<Form>>,
    pub(super) payload: usize,
}

pub(super) struct Resolved<'a> {
    pub(super) regions: Vec<Region<'a>>,
    pub(super) layout: MirObjectLayout,
    pub(super) positions: Positions,
    pub(super) occupied_end: u32,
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
        labels.insert(Label::Block(id, block), payload);
        let start = payload;
        measurements.block_positions.insert((id, block), start);
        payload += region.width;
        if matches!(region.block.terminator, MirTerminator::Branch { .. }) {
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
        measurements,
        labels,
        ranges,
        ends,
        payload,
    })
}

fn relax(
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
        return Ok(current);
    }
    Err(Unsupported::Relaxation)
}

pub(super) fn resolve<'a>(
    mir: &'a MirProgram,
    origin: u16,
    trace: &Trace,
) -> Result<Resolved<'a>, Unsupported> {
    let layout = place(mir, origin, origin)?;
    trace.count("plan_form_passes", 1);
    let regions = select(mir, &layout)?;
    trace.count("plan_layout_solves", 1);
    let storage = usize::from(layout.storage_end - origin);
    let positions = relax(mir, &regions, storage, trace)?;
    let base = u16::try_from(usize::from(origin) + positions.payload)
        .map_err(|_| Unsupported::Overflow)?;
    let mut layout = place(mir, origin, base)?;
    layout.plan.push(
        MirSegmentKind::Code,
        layout.storage_end,
        base - layout.storage_end,
    );
    let occupied_end = layout
        .plan
        .checked_end(origin)
        .ok_or(Unsupported::Overflow)?;
    Ok(Resolved {
        regions,
        layout,
        positions,
        occupied_end,
    })
}
