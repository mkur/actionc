//! Replace complete small snapshots at their original transfer point.
//! Discovery reads a single verified pre-home input. The output is speculative
//! until the linked images have passed the layout and cost checks.
use super::{copies, copy_values, temp_widths, tiny_fills};
use crate::mir6502::{
    Mir6502Config,
    analysis::{
        cfg::MirCfg,
        effects::classify_op,
        sites::MirSite,
        use_def::{MirTempLane, MirTempUseDefIndex},
    },
    ir::*,
};
use crate::nir::LocalId;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
struct Changes {
    fills: usize,
    transfers: usize,
    redirected: bool,
    blocks: BTreeSet<MirBlockId>,
    cells: BTreeSet<LocalId>,
    sites: BTreeSet<MirSite>,
    erased: BTreeSet<MirSite>,
    protected: BTreeMap<LocalId, (MirStorageId, u16)>,
    stores: usize,
    homes: BTreeSet<LocalId>,
}

#[derive(Default)]
struct Batch {
    changes: BTreeMap<RoutineId, Changes>,
}

fn slot(r: &MirRoutine, id: LocalId) -> Option<&MirStorageSlot> {
    r.frame
        .locals
        .iter()
        .find(|s| s.base == MirStorageBase::Local(id) && s.offset == 0)
}

fn global(p: &MirProgram, mem: &MirMem, size: u16) -> Option<MirMem> {
    let MirMem::Global { id, offset } = mem else {
        return None;
    };
    let g = p.globals.iter().find(|g| g.id == *id)?;
    if !matches!(g.backing, MirGlobalBacking::Ordinary { .. })
        || offset.checked_add(size)? > g.storage_size
        || !matches!(
            g.init,
            None | Some(
                MirGlobalInit::Bytes { mutable: true, .. }
                    | MirGlobalInit::ZeroFill { mutable: true, .. }
            )
        )
    {
        return None;
    }
    Some(mem.clone())
}

fn word_def(
    defs: &MirTempUseDefIndex,
    block: MirBlockId,
    before: usize,
    value: &MirValue,
) -> Option<usize> {
    let MirValue::Def(MirDef::VTemp(temp)) = value else {
        return None;
    };
    let site = |byte| {
        Some(
            defs.unique_definition(MirTempLane { temp: *temp, byte })?
                .site,
        )
    };
    let MirSite::Op {
        block: id,
        op_index,
    } = site(0)?
    else {
        return None;
    };
    (block == id && op_index < before && site(1) == site(0)).then_some(op_index)
}

struct Transfer {
    capture: LocalId,
    pointer: Option<LocalId>,
    fill_pointer: Option<LocalId>,
    first: usize,
    stores: Vec<MirOp>,
}

/// A saved destination is reloaded from the exact word written at the
/// beginning of this interval. Both cells are bounded ordinary frame slots.
fn transfer(
    p: &MirProgram,
    r: &MirRoutine,
    bi: usize,
    at: usize,
    defs: &MirTempUseDefIndex,
    cfg: &MirCfg,
    widths: &BTreeMap<MirTempId, MirWidth>,
) -> Option<Transfer> {
    let b = &r.blocks[bi];
    let MirOp::CopyBytes {
        destination,
        source: MirAddr::Direct(MirMem::Local { id, offset: 0 }),
        size: size @ 1..=8,
        source_volatile: false,
        destination_volatile: false,
    } = &b.ops[at]
    else {
        return None;
    };
    let capture = slot(r, *id)?;
    if capture.purpose != MirStoragePurpose::AggregateCapture || capture.storage_size != *size {
        return None;
    }
    let mut first = at;
    let mut pointer = None;
    let mut save = None;
    let target = match destination {
        MirAddr::Direct(mem) => global(p, mem, *size)?,
        MirAddr::Deref { ptr, offset } => {
            let mut def = word_def(defs, b.id, at, ptr)?;
            if let MirOp::Load {
                src:
                    MirAddr::Direct(MirMem::Local {
                        id: cell,
                        offset: 0,
                    }),
                width: MirWidth::Word,
                ..
            } = &b.ops[def]
            {
                let s = slot(r, *cell)?;
                if *cell == *id
                    || s.storage_size != 2
                    || s.scalar_width != Some(MirWidth::Word)
                    || s.init.is_some()
                {
                    return None;
                }
                let saved = (at.saturating_sub(64)..def).rev().find(|&i| {
                    matches!(&b.ops[i],
                    MirOp::Store{dst:MirAddr::Direct(MirMem::Local{id,..}),..} if id==cell)
                })?;
                let MirOp::Store {
                    dst: MirAddr::Direct(MirMem::Local { offset: 0, .. }),
                    src,
                    width: MirWidth::Word,
                } = &b.ops[saved]
                else {
                    return None;
                };
                def = word_def(defs, b.id, saved, src)?;
                pointer = Some(*cell);
                save = Some(saved);
            }
            let MirOp::LeaAddr {
                target: MirMem::Global { id, offset: base },
                width: MirWidth::Word,
                ..
            } = &b.ops[def]
            else {
                return None;
            };
            first = def;
            global(
                p,
                &MirMem::Global {
                    id: *id,
                    offset: base.checked_add(*offset)?,
                },
                *size,
            )?
        }
        _ => return None,
    };
    if at - first > 64 {
        return None;
    }
    // Require coverage here even though ordinary copy forwarding can walk
    // through unique predecessors. A missing lane must never imply zero.
    let mut mask = 0u16;
    let mut fill_pointer = None;
    for i in (at.saturating_sub(64)..at).rev() {
        let op = &b.ops[i];
        if let MirOp::Store {
            dst: MirAddr::Direct(MirMem::Local { id: local, offset }),
            width,
            ..
        } = op
        {
            if local == id {
                let n = if *width == MirWidth::Word { 2 } else { 1 };
                if offset.checked_add(n)? > *size {
                    return None;
                }
                mask |= ((1 << n) - 1) << offset;
            } else if Some(i) != save {
                // A singleton fill may save its own address into a *different*
                // ordinary local word before writing the capture.
                let s = slot(r, *local)?;
                if Some(*local) == pointer
                    || *offset != 0
                    || *width != MirWidth::Word
                    || s.storage_size != 2
                    || s.scalar_width != Some(MirWidth::Word)
                    || s.init.is_some()
                    || fill_pointer.replace(*local).is_some()
                {
                    return None;
                }
                let MirOp::Store { src, .. } = op else {
                    unreachable!()
                };
                let moved = word_def(defs, b.id, i, src)?;
                let MirOp::Move { src, .. } = &b.ops[moved] else {
                    return None;
                };
                let address = word_def(defs, b.id, moved, src)?;
                if !matches!(&b.ops[address],MirOp::LeaAddr{target:MirMem::Local{id:target,..},..} if target==id)
                {
                    return None;
                }
            }
        } else {
            // No call, volatile, indirect access, machine input, or helper
            // can intervene between capturing the destination and publishing.
            match op {
                MirOp::LeaAddr { .. }
                | MirOp::Move { .. }
                | MirOp::Load {
                    src: MirAddr::Direct(MirMem::Local { .. } | MirMem::Param { .. }),
                    ..
                }
                | MirOp::Binary {
                    op: MirBinaryOp::Add | MirBinaryOp::Sub,
                    carry_in: None,
                    carry_out: MirCarryOut::Ignore,
                    ..
                } => {}
                MirOp::Load {
                    src: MirAddr::Direct(m @ MirMem::Global { .. }),
                    width,
                    ..
                } => {
                    global(p, m, if *width == MirWidth::Word { 2 } else { 1 })?;
                }
                _ => return None,
            }
            let e = classify_op(op);
            if e.machine.register_reads != MirRegisterSet::default()
                || e.memory.indirect_reads
                || e.memory.blocks_motion()
            {
                return None;
            }
        }
        if mask == (1 << *size) - 1 && i <= first {
            let bytes = copy_values::captured_bytes(r, cfg, defs, widths, bi, at, *id, 0, *size)?;
            return Some(Transfer {
                capture: *id,
                fill_pointer,
                pointer,
                first: i,
                stores: copies::copy_captured_values(&MirAddr::Direct(target), &bytes)?,
            });
        }
    }
    None
}

fn candidates(p: &MirProgram, config: &Mir6502Config) -> Option<(MirProgram, Batch)> {
    if !config.enable_peepholes {
        return None;
    }
    let mut batch = Batch::default();
    let mut trial = None;
    for (ri, source) in p.routines.iter().enumerate() {
        if !matches!(
            source.abi,
            MirRoutineAbi::Action | MirRoutineAbi::ProgramEntry
        ) {
            continue;
        }
        let mut r = None;
        let mut changes = Changes::default();
        if config.enable_tiny_constant_fills {
            let mut index = None;
            for (bi, b) in source.blocks.iter().enumerate() {
                for (i, op) in b.ops.iter().enumerate() {
                    if !matches!(
                        op,
                        MirOp::Store {
                            dst: MirAddr::ComputedIndex {
                                index: MirValue::ConstU8(_) | MirValue::ConstU16(_),
                                elem_size: 1,
                                ..
                            },
                            width: MirWidth::Byte,
                            ..
                        }
                    ) {
                        continue;
                    }
                    let defs =
                        index.get_or_insert_with(|| MirTempUseDefIndex::from_routine(source));
                    if let Some(store) = tiny_fills::singleton(source, b, i, defs) {
                        r.get_or_insert_with(|| source.clone()).blocks[bi].ops[i] = store;
                        changes.fills += 1;
                        changes.blocks.insert(b.id);
                    }
                }
            }
        }
        let current = r.as_ref().unwrap_or(source);
        if config.enable_copy_value_forwarding
            && current.frame.locals.iter().any(|s| {
                s.purpose == MirStoragePurpose::AggregateCapture
                    && (1..=8).contains(&s.storage_size)
            })
        {
            let cfg = MirCfg::from_routine(current).ok()?;
            let defs = MirTempUseDefIndex::from_routine(current);
            let widths = temp_widths::collect_routine_temp_widths(current);
            let mut plans = vec![];
            for (bi, b) in current.blocks.iter().enumerate() {
                let mut next = 0;
                let mut added = 0;
                for at in 0..b.ops.len() {
                    if let Some(plan) = transfer(p, current, bi, at, &defs, &cfg, &widths)
                        && plan.first >= next
                    {
                        let direct = matches!(
                            b.ops[at],
                            MirOp::CopyBytes {
                                destination: MirAddr::Direct(_),
                                ..
                            }
                        );
                        if direct && !config.enable_constructor_store_elision {
                            continue;
                        }
                        changes.redirected |= !direct;
                        next = at + 1;
                        changes
                            .sites
                            .extend(
                                (plan.first + added..at + added).map(|op_index| MirSite::Op {
                                    block: b.id,
                                    op_index,
                                }),
                            );
                        added += plan.stores.len() - 1;
                        changes.blocks.insert(b.id);
                        plans.push((bi, at, plan));
                    }
                }
            }
            changes.transfers = plans.len();
            for (bi, at, plan) in plans.into_iter().rev() {
                changes.cells.insert(plan.capture);
                changes.cells.extend(plan.pointer);
                changes.cells.extend(plan.fill_pointer);
                r.get_or_insert_with(|| source.clone()).blocks[bi]
                    .ops
                    .splice(at..=at, plan.stores);
            }
        }
        if let Some(r) = r {
            trial.get_or_insert_with(|| p.clone()).routines[ri] = r;
            batch.changes.insert(source.id, changes);
        }
    }
    Some((trial?, batch))
}

mod cost;
mod storage;
use crate::mir6502::{
    LinkedImage, MirDiagnostic, MirPeepholeReportMode, preparation::Executable, trace::Trace,
    verify_program,
};

type Image = Result<LinkedImage, Vec<MirDiagnostic>>;

/// One outer comparison. Both images run ordinary selection to completion,
/// including home trials, outlining and final branch layout. No site within
/// a speculative inlining or placement trial starts another comparison.
pub(in crate::mir6502) fn select(
    source: MirProgram,
    config: &Mir6502Config,
    trace: &Trace,
    build: impl Fn(MirProgram, &Mir6502Config) -> Image,
) -> Image {
    if !config.enable_peepholes
        || !(config.enable_tiny_constant_fills || config.enable_copy_value_forwarding)
        || !source.routines.iter().any(|r| {
            r.blocks.iter().flat_map(|b| &b.ops).any(|op| {
                matches!(
                    op,
                    MirOp::Store {
                        dst: MirAddr::ComputedIndex {
                            index: MirValue::ConstU8(_) | MirValue::ConstU16(_),
                            elem_size: 1,
                            ..
                        },
                        width: MirWidth::Byte,
                        ..
                    } | MirOp::CopyBytes {
                        source: MirAddr::Direct(MirMem::Local { .. }),
                        size: 1..=8,
                        ..
                    }
                )
            })
        })
    {
        return build(source, config);
    }
    if trace.ordered() {
        trace.count("planned_ordinary_aggregates", 1);
        return build(source, config);
    }
    verify_program(&source, MirPhase::PreMaterialization)?;
    let Some((mut trial, mut batch)) = candidates(&source, config) else {
        return build(source, config);
    };
    if config.enable_constructor_store_elision {
        if storage::remove(&mut trial, &mut batch) {
            if config.enable_constructor_home_elision {
                storage::compact(&mut trial, &mut batch);
            }
        } else {
            (trial, batch) = candidates(&source, config).expect("same verified input");
        }
    }
    // Already-direct copies are covered by ordinary copy forwarding.
    // Price them here only when there is additional work to remove.
    let worth_trying = |batch: &Batch| {
        batch
            .changes
            .values()
            .any(|c| c.redirected || c.fills > 0 || c.stores > 0)
    };
    if !worth_trying(&batch) {
        return build(source, config);
    }
    use crate::mir6502::selection::transaction::{Edit, Proposal};
    trace.discovered(Edit::Aggregate);
    trace.offer(Edit::Aggregate, batch.changes.keys().copied(),
        Some(batch.changes.values().map(|c| (c.fills + c.stores + c.transfers) as i64 * 2).sum()), None);
    let quiet = Mir6502Config {
        peephole_report: MirPeepholeReportMode::Off,
        ..config.clone()
    };
    let buffered = crate::mir6502::selection::BOUNDED && super::stats::reporting_enabled(config);
    let speculative = |p| {
        let (image, report) = super::stats::capture(buffered, || {
            if buffered { build(p, config) }
            else { super::stats::without_env_report(|| build(p, &quiet)) }
        });
        image.map(|linked| (linked, report))
    };
    let (control, control_report) = trace.count_materializations("aggregate_control_core_runs", || speculative(source.clone()))?;
    let attempt = |trial: &MirProgram, batch: &Batch| -> Result<(LinkedImage, String), &'static str> {
        verify_program(trial, MirPhase::PreMaterialization).map_err(|_| "invalid-candidate")?;
        if !trace.permit(|| Proposal::new(Edit::Aggregate, &source, trial)) {
            return Err("comparison-unavailable");
        }
        trace.count("direct_aggregate_trials", 1);
        let (candidate, report) = trace.count_materializations("aggregate_proposal_core_runs", || speculative(trial.clone()))
            .map_err(|_| "trial-failed")?;
        if control.placed && !candidate.placed {
            return Err("placement-unavailable");
        }
        storage::valid(
            &source,
            trial,
            batch,
            &control.executable,
            &candidate.executable,
        )?;
        cost::decide(
            batch,
            &control.executable,
            &candidate.executable,
            config,
            trace,
        )?;
        Ok((candidate, report))
    };
    let mut choice = attempt(&trial, &batch);
    // One weaker batch at most. Never mix a rejected layout or its bindings
    // into the next input. A cost decline simply keeps the control.
    if let Err(
        reason @ ("observed-move"
        | "missing-inventory"
        | "missing-cell"
        | "untracked-cell-layout"
        | "observed-cell"
        | "unknown-observer"
        | "unexpected-cell"),
    ) = choice && trace.transaction.is_none()
    {
        trace.work("direct_aggregate_layout_fallbacks");
        trace.event(
            "aggregate-layout-fallback",
            || serde_json::json!({"reason":reason}),
        );
        (trial, batch) = candidates(&source, config).expect("same verified input");
        if reason == "observed-move" && !storage::remove(&mut trial, &mut batch) {
            (trial, batch) = candidates(&source, config).expect("same verified input");
        }
        if worth_trying(&batch) {
            choice = attempt(&trial, &batch);
        }
    }

    let accepted = choice.is_ok();
    trace.decision("direct-aggregate", batch.changes.keys().copied(), |_| {
        accepted
    });
    let mut totals = [0usize; 4];
    for c in batch.changes.values() {
        for (total, count) in totals
            .iter_mut()
            .zip([c.fills, c.transfers, c.stores, c.homes.len()])
        {
            *total += count;
        }
    }
    let [fills, sites, stores, homes] = totals;
    trace.event("direct-aggregate-result", || {
        serde_json::json!({
            "reason": choice.as_ref().err(), "fills": fills, "sites": sites,
            "stores": stores, "homes": homes,
        })
    });
    if accepted {
        trace.count("direct_aggregate_fills", fills);
        trace.count("direct_aggregate_transfers", sites);
        trace.count("direct_aggregate_stores_removed", stores);
        trace.count("direct_aggregate_homes_removed", homes);
    } else {
        trace.count("direct_aggregate_declined", 1);
    }
    let (winner, report) = choice.unwrap_or((control, control_report));
    if super::stats::reporting_enabled(config) {
        let mut stats = super::MirPeepholeStats::with_trace(trace);
        for (&id, c) in &batch.changes {
            if accepted {
                stats.record_many(id, "singleton-byte-fill", c.fills);
                stats.record_many(id, "direct-aggregate-homes-removed", c.homes.len());
                stats.record_many(id, "direct-aggregate-transfer", c.transfers);
                stats.record_many(id, "direct-aggregate-private-stores-removed", c.stores);
            } else {
                stats.record(id, "direct-aggregate-declined");
            }
        }
        super::maybe_report_peepholes(&source, &stats, config);
        if buffered {
            super::stats::publish(&report);
            return Ok(winner);
        }
        // Diagnostics may replay the winning input, never a rejected trial.
        let replay = trace.count_materializations("aggregate_report_core_runs", || {
            build(if accepted { trial } else { source }, config)
        })?;
        debug_assert_eq!(replay.executable.output, winner.executable.output);
    }
    Ok(winner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        mir6502, nir,
        semantic::{self, SemanticOptions},
    };
    const SOURCE: &str = "TYPE Choice=VARIANT [Empty Found [BYTE value]]
        TYPE Box=[BYTE guard Choice item BYTE pad]
        Box result
        PROC Clear() (@result.item)^=Choice.Empty RETURN
        PROC Fill(BYTE amount) (@result.item)^=Choice.Found(amount-1) RETURN
        PROC Main() Clear() Fill(42) RETURN";
    fn input(text: &str, opt: bool) -> nir::NirProgram {
        let ast = crate::parser::parse(&crate::lexer::tokenize(text).unwrap()).unwrap();
        let m = semantic::analyze_with_options(&ast, SemanticOptions::modern()).unwrap();
        // An indirect destination exercises real staging even when ordinary
        // fields are constructed directly. Collapse just &*(&object) in the
        // fixture to give the selector a known saved destination address.
        use semantic::ir::{SemExprKind, SemItem, SemLValueKind, SemStmt};
        let mut sem = semantic::ir::lower_program(&ast, &m);
        for item in sem.modules.iter_mut().flat_map(|m| &mut m.items) {
            if let SemItem::Routine(r) = item
                && let Some(SemStmt::Assign { value, .. }) = r.body.first_mut()
                && let SemExprKind::AddressOf(place) = &value.kind
                && let SemLValueKind::Deref { pointer } = &place.kind
                && matches!(pointer.kind, SemExprKind::AddressOf(_))
            {
                *value = *pointer.clone();
            }
        }
        let raw = nir::lower_program(&sem);
        nir::verify_program(&raw).unwrap();
        if opt {
            nir::optimize_program(&raw).unwrap()
        } else {
            raw
        }
    }
    #[test]
    fn direct_bytes_follow_payload_evaluation() {
        for opt in [false, true] {
            let original = mir6502::lower_program(&input(SOURCE, opt)).unwrap();
            let config = Mir6502Config::optimized();
            let (changed, batch) = candidates(&original, &config).unwrap();
            mir6502::verify_program(&changed, MirPhase::PreMaterialization).unwrap();
            assert_eq!(batch.changes.len(), 2);
            for (i, c) in batch.changes.values().enumerate() {
                assert_eq!(c.fills, usize::from(i == 0));
                assert_eq!(c.transfers, 1, "{i}, {opt}");
                let ops = &changed.routines[i].blocks[0].ops;
                let final_bytes = &ops[ops.len() - 2..];
                for (j, op) in final_bytes.iter().enumerate() {
                    assert!(
                        matches!(op,MirOp::Store{dst:MirAddr::Direct(MirMem::Global{offset,..}),width:MirWidth::Byte,..} if usize::from(*offset)==1+j)
                    );
                }
                assert!(
                    matches!(
                        &final_bytes[1],
                        MirOp::Store {
                            src: MirValue::ConstU8(0),
                            ..
                        }
                    ) == (i == 0)
                );
                assert_eq!(
                    ops.iter()
                        .filter(|op| matches!(op, MirOp::Binary { .. }))
                        .count(),
                    i
                );
            }
            assert!(candidates(&changed, &config).is_none());
        }
    }

    #[test]
    fn reject_unsafe_or_incomplete_transfers() {
        let src = mir6502::lower_program(&input(SOURCE, true)).unwrap();
        let config = Mir6502Config {
            enable_tiny_constant_fills: false,
            ..Mir6502Config::optimized()
        };
        for mode in 0..7 {
            let mut p = src.clone();
            let b = &mut p.routines[1].blocks[0];
            let end = b.ops.len() - 1;
            let MirOp::CopyBytes {
                size,
                source_volatile,
                destination_volatile,
                ..
            } = &mut b.ops[end]
            else {
                panic!()
            };
            match mode {
                0 => *size = 1,
                1 => *source_volatile = true,
                2 => *destination_volatile = true,
                3 => {
                    b.ops.remove(end - 2);
                }
                4 => {
                    let mut save = b.ops[1].clone();
                    if let MirOp::Store { width, .. } = &mut save {
                        *width = MirWidth::Byte
                    };
                    b.ops.insert(end - 1, save);
                }
                5 => p.globals.last_mut().unwrap().backing = MirGlobalBacking::Absolute(0xd000),
                _ => p.globals.last_mut().unwrap().storage_size = 2,
            }
            assert!(candidates(&p, &config).is_none(), "{mode}");
        }
    }
    fn compile(
        n: &nir::NirProgram,
        cfg: &Mir6502Config,
        rt: crate::runtime::Runtime,
    ) -> (
        crate::codegen::CodegenOutput,
        Vec<mir6502::trace::TraceEvent>,
    ) {
        let mut session = mir6502::trace::Mir6502Trace::new(Default::default());
        let image = mir6502::generate_output_with_trace(n, 0x3000, cfg, rt, &mut session).unwrap();
        (image, session.events())
    }
    #[atari_test::case]
    fn standalone_aggregate_has_one_competing_build_including_inner_search() {
        let n = input(SOURCE, true);
        let config = Mir6502Config {
            enable_peepholes: true, enable_tiny_constant_fills: true,
            enable_copy_value_forwarding: true,
            ..Default::default()
        };
        let session = mir6502::trace::Mir6502Trace::default();
        let mut trace = session.context();
        trace.transaction = Some(Default::default());
        trace.planned = true;
        mir6502::generate_request(&n, 0x3000, &config, crate::runtime::Runtime::Standalone, &trace).unwrap();
        let w = &session.manifest()["work"];
        assert_eq!(w["budget_admissions"], 1);
        assert_eq!(w["materializations"], 2);
        assert!(w["plan_layout_solves"].as_u64().unwrap() <= 2);
        assert!(w["byte_encodings"].as_u64().unwrap() <= 2);
        assert!(w["direct_aggregate_layout_fallbacks"].is_null());
        assert!(w["direct_aggregate_trials"] == 1 || w["direct_aggregate_declined"] == 1);
    }

    #[atari_test::case]
    fn one_linked_trial_for_two_assignments() {
        use crate::{compiler::OptimizationGoal::*, runtime::Runtime::*};
        let n = input(SOURCE, true);
        for runtime in [ActionCart, Standalone] {
            if atari_test::standalone_only!() && runtime != Standalone {
                continue;
            }
            let mut cfg = Mir6502Config::optimized();
            // Price forwarding alone at a fixed placement. The placement
            // case below permits the selector to decline an extra ZP byte.
            cfg.enable_parameter_home_selection = false;
            cfg.enable_constructor_store_elision = false;
            let baseline = mir6502::linked_image(
                &n,
                0x3000,
                &cfg,
                runtime,
                &Trace::disabled(),
                mir6502::lower_program(&n).unwrap(),
            )
            .unwrap()
            .executable;
            for goal in [Speed, Balanced, Size] {
                cfg.optimization_goal = goal;
                let (out, events) = compile(&n, &cfg, runtime);
                let choices: Vec<_> = events
                    .iter()
                    .filter(|e| e.kind == "direct-aggregate-result")
                    .collect();
                assert_eq!(choices.len(), 1);
                assert_eq!(choices[0].data["sites"], 2);
                assert!(
                    choices[0].data["reason"].is_null(),
                    "{goal:?} {runtime:?}: {:?}",
                    events
                        .iter()
                        .filter(
                            |e| e.kind.starts_with("aggregate-") || e.kind.starts_with("direct-")
                        )
                        .collect::<Vec<_>>()
                );
                if goal == Balanced {
                    assert!(out.bytes.len() < baseline.output.bytes.len())
                }
            }
            cfg.enable_copy_value_forwarding = false;
            let (_, events) = compile(&n, &cfg, runtime);
            assert!(events.iter().any(|e| e.kind == "direct-aggregate-result"
                && e.data["sites"] == 0
                && e.data["fills"] == 1));
            cfg.enable_tiny_constant_fills = false;
            let (_, events) = compile(&n, &cfg, runtime);
            assert!(!events.iter().any(|e| e.kind == "direct-aggregate-result"));
        }
    }

    #[atari_test::case]
    fn ordinary_variant_assignments_need_no_linked_trial_or_capture() {
        use crate::{compiler::OptimizationGoal::*, runtime::Runtime::*};
        let n = input(
            "TYPE State=VARIANT [Idle Active [BYTE count]]
             TYPE Item=[BYTE id State mode]
             Item item1
             BYTE total
             PROC Clear() item1.mode=State.Idle RETURN
             PROC Activate(BYTE amount) item1.mode=State.Active(amount-1) RETURN
             BYTE FUNC Sum(BYTE a,b) BYTE t t=a+b RETURN(t+a)
             PROC Main() Clear() Activate(32) total=Sum(item1.id,4) RETURN",
            true,
        );
        for runtime in [ActionCart, Standalone] {
            if atari_test::standalone_only!() && runtime != Standalone {
                continue;
            }
            for optimization_goal in [Balanced, Speed, Size] {
                for enable_peepholes in [false, true] {
                    let config = Mir6502Config {
                        optimization_goal,
                        enable_peepholes,
                        ..Mir6502Config::optimized()
                    };
                    let mut session = mir6502::trace::Mir6502Trace::new(Default::default());
                    let output = mir6502::generate_output_with_trace(
                        &n,
                        0x3000,
                        &config,
                        runtime,
                        &mut session,
                    )
                    .unwrap();
                    let work = &session.manifest()["work"];
                    for key in [
                        "direct_aggregate_trials",
                        "aggregate_control_core_runs",
                        "aggregate_proposal_core_runs",
                    ] {
                        assert_eq!(work[key].as_u64().unwrap_or_default(), 0, "{key}: {work}");
                    }
                    if enable_peepholes {
                        for name in ["a", "b"] {
                            assert!(
                                output
                                    .map
                                    .storage_symbols
                                    .iter()
                                    .any(|symbol| symbol.name == name && symbol.address < 0x100),
                                "{runtime:?} {optimization_goal:?}: Sum.{name}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn no_extra_trial_for_an_unrelated_program() {
        let n = input("BYTE a PROC Main() a=1 RETURN", true);
        let cfg = Mir6502Config::optimized();
        let calls = std::cell::Cell::new(0);
        let _ = select(
            mir6502::lower_program(&n).unwrap(),
            &cfg,
            &Trace::disabled(),
            |_, _| {
                calls.set(calls.get() + 1);
                Err(vec![])
            },
        );
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn rejected_placement_keeps_the_complete_control() {
        use crate::runtime::Runtime;
        let n = input(SOURCE, true);
        let cfg = Mir6502Config {
            enable_constructor_store_elision: false,
            ..Mir6502Config::optimized()
        };
        let baseline = mir6502::linked_image(
            &n,
            0x3000,
            &cfg,
            Runtime::ActionCart,
            &Trace::disabled(),
            mir6502::lower_program(&n).unwrap(),
        )
        .unwrap()
        .executable;
        let (out, events) = compile(&n, &cfg, Runtime::ActionCart);
        assert!(events.iter().any(|e|e.kind=="direct-aggregate-result"&&e.data["reason"]=="additional-zp"));
        assert_eq!(out, baseline.output);
    }

    #[atari_test::case]
    fn private_writes_disappear_with_fixed_homes() {
        use crate::{compiler::OptimizationGoal::Speed, runtime::Runtime::*};
        let n = input(SOURCE, true);
        let cfg = Mir6502Config {
            optimization_goal: Speed,
            enable_parameter_home_selection: false,
            enable_constructor_home_elision: false,
            ..Mir6502Config::optimized()
        };
        let p = mir6502::lower_program(&n).unwrap();
        let (mut trial, mut batch) = candidates(&p, &cfg).unwrap();
        assert!(storage::remove(&mut trial, &mut batch));
        mir6502::verify_program(&trial, MirPhase::PreMaterialization).unwrap();
        for r in &trial.routines[..2] {
            assert_eq!(
                r.frame.locals,
                p.routines
                    .iter()
                    .find(|old| old.id == r.id)
                    .unwrap()
                    .frame
                    .locals
            );
            assert!(
                !r.blocks.iter().flat_map(|b| &b.ops).any(|op| matches!(
                    op,
                    MirOp::Store {
                        dst: MirAddr::Direct(MirMem::Local { .. }),
                        ..
                    }
                )),
                "{:?}",
                r.blocks
            );
        }
        for rt in [ActionCart, Standalone] {
            if atari_test::standalone_only!() && rt != Standalone {
                continue;
            }
            let (out, events) = compile(&n, &cfg, rt);
            let e = events
                .iter()
                .find(|e| e.kind == "direct-aggregate-result")
                .unwrap();
            assert!(e.data["reason"].is_null(), "{e:?}");
            assert_eq!(e.data["stores"], 7);
            let report = Mir6502Config {
                peephole_report: MirPeepholeReportMode::Aggregate,
                ..cfg.clone()
            };
            let (other, _) = compile(&n, &report, rt);
            assert_eq!(other, out);
        }
    }
    #[atari_test::case]
    fn both_layouts_protect_physical_observations() {
        let n = input(SOURCE, true);
        let cfg = Mir6502Config {
            enable_parameter_home_selection: false,
            ..Mir6502Config::optimized()
        };
        let mut p = mir6502::lower_program(&n).unwrap();
        let (mut trial, mut batch) = candidates(&p, &cfg).unwrap();
        assert!(storage::remove(&mut trial, &mut batch));
        let image = |mir| {
            mir6502::linked_image(
                &n,
                0x3000,
                &cfg,
                crate::runtime::Runtime::Standalone,
                &Trace::disabled(),
                mir,
            )
            .unwrap()
            .executable
        };
        let old = image(p.clone());
        let new = image(trial.clone());
        storage::valid(&p, &trial, &batch, &old, &new).unwrap();
        let (&routine, change) = batch.changes.first_key_value().unwrap();
        let &id = change.protected.keys().next().unwrap();
        let address = old
            .memory
            .assembly_address(routine, &MirMem::Local { id, offset: 1 })
            .unwrap();
        let write = MirOp::Store {
            dst: MirAddr::Direct(MirMem::Absolute(address)),
            src: MirValue::ConstU8(7),
            width: MirWidth::Byte,
        };
        for original in [true, false] {
            let program = if original { &mut p } else { &mut trial };
            program.routines.last_mut().unwrap().blocks[0]
                .ops
                .push(write.clone());
            assert_eq!(
                storage::valid(&p, &trial, &batch, &old, &new),
                Err("observed-cell")
            );
            let program = if original { &mut p } else { &mut trial };
            program.routines.last_mut().unwrap().blocks[0].ops.pop();
        }
    }
    #[test]
    fn compact_only_unreferenced_ordinary_slots() {
        let n = input(SOURCE, true);
        let cfg = Mir6502Config::optimized();
        let p = mir6502::lower_program(&n).unwrap();
        let (mut trial, mut batch) = candidates(&p, &cfg).unwrap();
        assert!(storage::remove(&mut trial, &mut batch));
        let all: usize = batch.changes.values().map(|c| c.protected.len()).sum();
        assert_eq!(all, 5);
        let mut observed = trial.clone();
        let local = observed.routines[0].frame.locals[0].base.clone();
        let MirStorageBase::Local(id) = local else {
            unreachable!()
        };
        observed.routines[0].blocks[0].ops.push(MirOp::Store {
            dst: MirAddr::Direct(MirMem::Local { id, offset: 1 }),
            src: MirValue::ConstU8(7),
            width: MirWidth::Byte,
        });
        storage::compact(&mut observed, &mut batch);
        assert!(slot(&observed.routines[0], id).is_some());
        storage::compact(&mut trial, &mut batch);
        assert!(
            trial.routines[..2]
                .iter()
                .all(|r| r.frame.locals.is_empty())
        );
        mir6502::verify_program(&trial, MirPhase::PreMaterialization).unwrap();
    }
    #[test]
    fn coverage_and_discovery_boundaries() {
        let cfg = Mir6502Config::optimized();
        for (fields, values, eligible) in [
            ("", "", true),
            (" [CARD a,b,c BYTE d]", "($1201,$3402,$5603,5)", true),
            (" [CARD a,b,c,d]", "($1201,$3402,$5603,5)", false),
        ] {
            let text = format!(
                "TYPE V=VARIANT [None Some{fields}] V result PROC Run() (@result)^=V.Some{values} RETURN PROC Main() Run() RETURN"
            );
            let p = mir6502::lower_program(&input(&text, true)).unwrap();
            assert_eq!(candidates(&p, &cfg).is_some(), eligible, "{text}");
        }
        let cfg = Mir6502Config {
            enable_tiny_constant_fills: false,
            ..cfg
        };
        for count in [64, 65] {
            let mut p = mir6502::lower_program(&input(SOURCE, true)).unwrap();
            let ops = &mut p.routines[1].blocks[0].ops;
            let first = ops.len() - 3;
            while ops.len() - 1 < count {
                ops.insert(first, ops[first].clone())
            }
            mir6502::verify_program(&p, MirPhase::PreMaterialization).unwrap();
            assert_eq!(candidates(&p, &cfg).is_some(), count == 64);
        }
    }
    #[test]
    fn direct_endpoint_can_still_lose_private_capture_stores() {
        let cfg = Mir6502Config::optimized();
        let mut p = mir6502::lower_program(&input(SOURCE, true)).unwrap();
        let b = &mut p.routines[1].blocks[0];
        let MirOp::LeaAddr { target, .. } = b.ops[0].clone() else {
            panic!()
        };
        let MirOp::CopyBytes { destination, .. } = b.ops.last_mut().unwrap() else {
            panic!()
        };
        *destination = MirAddr::Direct(target);
        mir6502::verify_program(&p, MirPhase::PreMaterialization).unwrap();
        let (mut t, mut batch) = candidates(&p, &cfg).unwrap();
        assert!(storage::remove(&mut t, &mut batch));
        let c = &batch.changes[&p.routines[1].id];
        assert!(!c.redirected);
        assert_eq!(c.stores, 2);
        // The now-unrelated pointer and reload are outside this match.
        assert_eq!(c.protected.len(), 1);
        mir6502::verify_program(&t, MirPhase::PreMaterialization).unwrap();
    }

    #[test]
    fn physical_observation_of_a_relocated_neighbor_disallows_compaction() {
        // A single-use parameter can stay entirely in registers. Give the
        // following routine a persistent local with an observable lifetime.
        let n = input(
            "TYPE V=VARIANT [Empty Found [BYTE value]]
             V result
             PROC Clear() (@result)^=V.Empty RETURN
             PROC Main() BYTE counter=[1] Clear() counter==+1 result=V.Found(counter) RETURN",
            true,
        );
        let cfg = Mir6502Config {
            enable_parameter_home_selection: false,
            ..Mir6502Config::optimized()
        };
        let p = mir6502::lower_program(&n).unwrap();
        let (mut trial, mut batch) = candidates(&p, &cfg).unwrap();
        assert!(storage::remove(&mut trial, &mut batch));
        storage::compact(&mut trial, &mut batch);
        let image = |mir| {
            mir6502::linked_image(
                &n,
                0x3000,
                &cfg,
                crate::runtime::Runtime::ActionCart,
                &Trace::disabled(),
                mir,
            )
            .unwrap()
            .executable
        };
        let old = image(p.clone());
        let new = image(trial.clone());
        storage::valid(&p, &trial, &batch, &old, &new).unwrap();
        let before = old.memory.source_storage().unwrap();
        let neighbor = new
            .memory
            .source_storage()
            .unwrap()
            .iter()
            .find(|b| {
                before
                    .iter()
                    .any(|a| a.object == b.object && a.address != b.address)
            })
            .expect("the initialized local follows the removed slots");
        trial.routines.last_mut().unwrap().blocks[0]
            .ops
            .push(MirOp::Store {
                dst: MirAddr::Direct(MirMem::Absolute(neighbor.address)),
                src: MirValue::ConstU8(7),
                width: MirWidth::Byte,
            });
        assert_eq!(
            storage::valid(&p, &trial, &batch, &old, &new),
            Err("observed-move")
        );
    }

    #[atari_test::case]
    fn initial_placement_keeps_one_image_for_a_constant_pair() {
        let mut session = mir6502::trace::Mir6502Trace::default();
        mir6502::generate_output_with_trace(
            &input(SOURCE, true),
            0x3000,
            &Mir6502Config::optimized(),
            crate::runtime::Runtime::Standalone,
            &mut session,
        )
        .unwrap();
        let manifest = session.manifest();
        let work = &manifest["work"];
        assert_eq!(work["zp_verified_images"], 1);
        assert_eq!(work["materializations"], 1);
        match manifest["selection_policy"].as_str() {
            Some("CalleeFirst" | "DecisionOrder") => {
                assert_eq!(work["planned_ordinary_aggregates"], 1);
                assert!(work["direct_aggregate_declined"].is_null());
            }
            Some("InitialZeroPage") => assert_eq!(work["direct_aggregate_declined"], 1),
            policy => panic!("expected initial placement, got {policy:?}"),
        }
        assert!(work["direct_aggregate_trials"].is_null());
    }

    #[atari_test::case]
    fn placed_constant_pair_has_two_stores_and_no_inline_capture() {
        use crate::{compiler::OptimizationGoal::*, runtime::Runtime::*};
        let n = input(SOURCE, true);
        for runtime in [ActionCart, Standalone] {
            if atari_test::standalone_only!() && runtime != Standalone {
                continue;
            }
            for goal in [Balanced, Speed, Size] {
                let cfg = Mir6502Config {
                    optimization_goal: goal,
                    ..Mir6502Config::optimized()
                };
                let session = mir6502::trace::Mir6502Trace::new(mir6502::trace::TraceOptions {
                    max_bytes: 1,
                    ..Default::default()
                });
                // Exercise the linked comparison for every goal. Initial ZP
                // placement does not admit a second aggregate image.
                let trace = session.context().output_request(runtime, false);
                let out = mir6502::generate_request(&n, 0x3000, &cfg, runtime, &trace).unwrap();
                let work = &session.manifest()["work"];
                assert_eq!(work["direct_aggregate_trials"], 1);
                assert_eq!(
                    work["direct_aggregate_homes_removed"], 5,
                    "{runtime:?} {goal:?} {work}"
                );
                assert!(out.bytes.windows(11).any(|w| matches!(
                    w,
                    [0xa9, 1, 0x8d, _, _, 0xa9, 0, 0x8d, _, _, 0x60]
                ) && u16::from_le_bytes([w[3], w[4]]) + 1
                    == u16::from_le_bytes([w[8], w[9]])));
            }
        }
    }
}
