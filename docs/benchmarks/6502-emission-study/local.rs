// Diagnostic models only. No relocation or legality claims for these lengths.
pub(super) fn local_lengths(
    mir: &MirProgram,
    origin: u16,
    ids: &[RoutineId],
) -> Option<(usize, usize)> {
    let mut errors = vec![];
    let layout = MirObjectLayout::new(mir, origin, Some(origin), &mut errors);
    let mut ctx = MirEmitContext::with_layout(mir, origin, layout, Default::default());
    let mut out = TrackedEmitter::with_origin(origin);
    out.seek_count(0);
    for r in &mir.routines {
        if ids.contains(&r.id) {
            emit_routine(&mut ctx, r, &mut out);
        }
    }
    if !errors.is_empty() || !ctx.diagnostics.is_empty() {
        return None;
    }
    let tails: usize = ctx
        .summary
        .block_ranges
        .iter()
        .filter_map(|(id, b, r)| {
            ctx.measurements
                .branch_positions
                .get(&(*id, *b))
                .map(|start| r.end - start)
        })
        .sum();
    Some((out.position() - tails, out.position()))
}

pub(super) fn access_score(mir: &MirProgram, origin: u16) -> (usize, usize) {
    let layout = MirObjectLayout::new(mir, origin, Some(origin), &mut vec![]);
    let mut accesses = 0;
    let mut slots = HashSet::new();
    for r in &mir.routines {
        for op in r.blocks.iter().flat_map(|b| &b.ops) {
            let eff = super::analysis::effects::classify_op(op).memory;
            for x in eff.direct_reads.iter().chain(&eff.direct_writes) {
                if let Some(mem) = layout.direct_mem(r.id, &x.base) {
                    let addr = resolved_mem_address(mem);
                    if addr < 256 {
                        accesses += 1;
                        slots.insert(addr);
                    }
                }
            }
        }
    }
    (accesses, slots.len())
}
