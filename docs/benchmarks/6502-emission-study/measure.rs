// Included inside mir6502::emit. Cache lifetime is exactly one PreEmission.
use super::study::{self, Mode};
type MachineRanges = Vec<(
    RoutineId,
    super::ir::MirMachineBlockId,
    std::ops::Range<u16>,
)>;
pub(super) struct Snapshot {
    layout: MirObjectLayout,
    branches: MirBranchRelaxationPlan,
    ranges: MachineRanges,
    emitter: TrackedEmitter,
    summary: MirEmissionSummary,
}
fn restore(
    saved: &Snapshot,
    mir: &MirProgram,
    origin: u16,
    physical: bool,
    references: &[&MirProgram],
    emitter: &mut TrackedEmitter,
    trace: &crate::mir6502::trace::Trace,
) -> MirEmissionSummary {
    *emitter = saved.emitter.clone();
    let mut result = saved.summary.clone();
    if physical {
        let start = study::now();
        let mut ctx =
            MirEmitContext::with_layout(mir, origin, saved.layout.clone(), saved.branches.clone());
        fill_map(&mut ctx, mir, origin, references, trace);
        for (r, id, range) in &saved.ranges {
            ctx.summary
                .physical_memory
                .record_machine_block(*r, *id, range.clone());
        }
        result.storage_layout = ctx.summary.storage_layout;
        result.physical_memory = ctx.summary.physical_memory;
        study::stop(study::MAP, start);
    }
    result
}

#[track_caller]
pub(super) fn emit_input(
    input: &PreEmission<'_>,
    emitter: &mut TrackedEmitter,
    physical: bool,
    refs: &[&MirProgram],
    trace: &crate::mir6502::trace::Trace,
) -> Result<MirEmissionSummary, Vec<MirDiagnostic>> {
    let site = std::panic::Location::caller()
        .file()
        .rsplit("mir6502/")
        .next()
        .unwrap();
    let measure = matches!(
        site,
        "pre_emission.rs"
            | "materialize/address_values.rs"
            | "materialize/register_copies.rs"
            | "materialize/word_load_sharing.rs"
            | "materialize/pointer_retention.rs"
            | "late_cleanup/mod.rs"
    );
    let mode = study::mode();
    let can_keep =
        measure && study::local() && (mode >= Mode::Joint || (mode == Mode::Plain && !physical));
    let hit = can_keep && input.snapshot.borrow().is_some();
    let count = measure && mode >= Mode::Count;
    if count {
        emitter.seek_count(0);
    }
    let start = study::now();
    let mut observed = None;
    let result = run_input(
        input,
        emitter,
        physical,
        refs,
        trace,
        hit,
        can_keep || study::check(),
        &mut observed,
    );
    study::event(|| {
        serde_json::json!([
            "request",
            site,
            input.owner,
            physical,
            refs.len(),
            hit,
            count,
            result.is_ok(),
            emitter.position(),
            input.program().routines.len(),
            start.unwrap().elapsed().as_nanos(),
            study::totals()
        ])
    });
    if study::check() {
        study::reference(|| {
            let original = PreEmission::new(input.program(), input.origin());
            let mut other = TrackedEmitter::with_origin(input.origin());
            let mut expected = None;
            let reference = run_input(
                &original,
                &mut other,
                physical,
                refs,
                &crate::mir6502::trace::Trace::disabled(),
                false,
                true,
                &mut expected,
            );
            assert_eq!(reference, result, "summary or diagnostics at {site}");
            if result.is_ok() {
                let snapshot = input.snapshot.borrow();
                let a = observed.as_ref().or(snapshot.as_ref()).unwrap();
                let b = expected.as_ref().unwrap();
                assert!(
                    a.layout == b.layout && a.branches == b.branches && a.ranges == b.ranges,
                    "layout at {site}"
                );
                assert_eq!(emitter.position(), other.position(), "length at {site}");
                let mut old = other.finish_with_relocations();
                if count && let Ok(x) = &mut old {
                    x.bytes.clear();
                }
                assert_eq!(
                    emitter.clone().finish_with_relocations(),
                    old,
                    "fixups at {site}"
                );
            }
        });
    }
    if can_keep && !hit {
        *input.snapshot.borrow_mut() = observed;
    }
    result
}

// The first walk records fixed regions and the start of each conditional.
// Within one deferred-base round, only conditional tails are lowered again.
struct Tape {
    positions: MirEmissionMeasurements,
    ends: HashMap<(RoutineId, MirBlockId), usize>,
    size: usize,
}
thread_local! { static TAPE:std::cell::RefCell<Option<Tape>>=const{std::cell::RefCell::new(None)}; }
fn replay(tape: &Tape, ctx: &mut MirEmitContext<'_>, out: &mut TrackedEmitter) -> usize {
    let mut delta = 0isize;
    let mut visited = 0;
    for r in &ctx.mir.routines {
        for (i, b) in r.blocks.iter().enumerate() {
            let key = (r.id, b.id);
            let start = tape.positions.block_positions[&key]
                .checked_add_signed(delta)
                .unwrap();
            ctx.measurements.block_positions.insert(key, start);
            out.seek_count(start);
            bind_label(
                ctx,
                out,
                r.id,
                Some(b.id),
                ctx.layout.block_label(r.id, b.id),
            );
            if let Some(pos) = tape.positions.branch_positions.get(&key) {
                out.seek_count(pos.checked_add_signed(delta).unwrap());
                emit_terminator(
                    ctx,
                    r,
                    b.id,
                    r.blocks.get(i + 1).map(|b| b.id),
                    &b.terminator,
                    out,
                );
                delta = out.position() as isize - tape.ends[&key] as isize;
                visited += 1;
            }
        }
    }
    study::add(study::BRANCHES, visited);
    tape.size.checked_add_signed(delta).unwrap()
}
