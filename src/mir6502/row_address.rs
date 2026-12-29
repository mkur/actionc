//! Selection of byte reads through a word displacement and a byte column.
use super::{ir::*, trace::Trace};

const A: MirDef = MirDef::Reg(MirReg::A);
const PAIR: MirAddressConsumer = MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
    lo: MirFixedZpSlot(0xac),
});

// A shape filter only. Include compact tails where A still holds the low byte.
fn candidate(ops: &[MirOp]) -> bool {
    matches!(
        ops,
        [
            MirOp::MaterializeIndexedAddress {
                base: MirValue::Word { .. },
                index: MirValue::Word { .. },
                scale: 1,
                consumer: PAIR,
            },
            MirOp::LoadIndirect {
                consumer: PAIR,
                dst: A,
                offset: 0
            }
        ]
    )
}

pub(super) fn inventory(p: &MirProgram, trace: &Trace) {
    if !trace.enabled() {
        return;
    }
    let mut loads = 0;
    let mut calls = 0;
    for b in p.routines.iter().flat_map(|r| &r.blocks) {
        loads += b.ops.windows(2).filter(|w| candidate(w)).count();
        calls += b
            .ops
            .iter()
            .filter(|op| {
                matches!(
                    op,
                    MirOp::RuntimeHelper {
                        helper: MirRuntimeHelper::Mul
                            | MirRuntimeHelper::MulByte
                            | MirRuntimeHelper::MulByteShiftAdd { .. },
                        ..
                    }
                )
            })
            .count();
    }
    trace.event(
        "row-address-final",
        || serde_json::json!({"word_index_loads":loads, "multiplications":calls}),
    );
}

#[cfg(test)]
mod tests;

/// Source identities, never a promise that the current machine code still
/// implements this access. Selection rechecks the operands and the live CFG.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Read {
    pub owner: RoutineId,
    pub block: MirBlockId,
    pub base: MirMem,
    pub col: MirMem,
    pub product: Option<Product>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Product {
    pub row: MirMem,
    pub width: MirWidth,
    pub adjustment: i8,
    pub stride: u8,
}

use super::late_cleanup::preservation::Preservation;
use super::{
    LateProgram, Mir6502Config, MirDiagnostic, RewriteInput,
    analysis::{
        effects::{MirFlagSet, MirHomeByte},
        posthome::PostHomeAnalysisSnapshot,
        record_bases::MirPhysicalMemory,
        sites::{MirRoutineGeneration, MirSite},
    },
    late_cleanup::{row_reads::RowReads, scratch_read_aliases},
    late_rewrite::exit_facts_preserved,
    rewrite::context::{MirExitStateChange, MirProof, PostHomeRewriteContext},
};
mod bounds;
mod inline;
pub(super) mod scratch;
mod table;
mod window;
const X: MirDef = MirDef::Reg(MirReg::X);
const Y: MirDef = MirDef::Reg(MirReg::Y);
const BYTE: MirWidth = MirWidth::Byte;

pub(super) fn possible(r: &MirRoutine) -> bool {
    !r.frame.row_reads.is_empty() && r.blocks.iter().any(|b| b.ops.windows(2).any(candidate))
}

fn proposal(
    before: &MirProgram,
    map: &MirPhysicalMemory,
    config: &Mir6502Config,
    trace: &Trace,
) -> Option<MirProgram> {
    let source = RewriteInput::new(before);
    let observations = scratch_read_aliases(before, map, trace);
    let reads = RowReads::new(before, map, &observations);
    let scratch = config
        .enable_bounded_rows
        .then(|| scratch::Scratch::new(&reads));
    let objects = std::cell::LazyCell::new(|| {
        super::analysis::storage_ownership::ObjectAddressControl::new(before)
    });
    let mut edits = vec![];
    for (routine, r) in before.routines.iter().enumerate() {
        if !possible(r) {
            continue;
        }
        let snapshot = PostHomeAnalysisSnapshot::new_with_known_callees(
            r,
            MirRoutineGeneration::initial(),
            source.summaries(),
        )
        .ok()?;
        for (block, b) in r.blocks.iter().enumerate() {
            for (at, w) in b.ops.windows(2).enumerate().rev() {
                if !candidate(w) {
                    continue;
                }
                let matched = window::prove(r, b, at, &snapshot, map, &reads);
                if trace.wants(r.id) {
                    trace.event("row-address-site",||serde_json::json!({"routine":r.id.0,"block":b.id.0,"at":at,"decision":matched.as_ref().err().copied().unwrap_or("index")}));
                }
                let Ok(site) = matched else { continue };
                let product=scratch.as_ref().and_then(|scratch| {
                    let result=(||{
                        scratch.check(&b.ops[..site.start])?;
                        let product=bounds::prove(r,b,&site,snapshot.cfg(),map,source.summaries())?;
                        if !objects.compiler_controls_address(r.id,&product.row){return Err("escaped-row")}
                        if super::byte_products::factors::decode(product.stride).is_none(){return Err("factor")}
                        Ok(product)
                    })();
                    if trace.wants(r.id) {
                        trace.event("row-address-product", || serde_json::json!({"routine":r.id.0,"block":b.id.0,"decision":result.as_ref().err().copied().unwrap_or("bounded"),"maximum":result.as_ref().ok().map(|p|p.maximum)}));
                    }
                    result.ok()
                });
                let c = PostHomeRewriteContext::new(&snapshot);
                let mut exit = MirExitStateChange::default();
                exit.registers.x = true;
                let x_dead = matches!(
                    c.exit_state_change_is_unobservable(
                        &exit,
                        c.point(MirSite::Op {
                            block: b.id,
                            op_index: at + 1
                        })
                    ),
                    MirProof::Proven(())
                );
                edits.push(table::Edit {
                    routine,
                    block,
                    start: product.as_ref().map_or(site.start, |p| p.start),
                    end: at + 2,
                    index_start: site.start,
                    product,
                    x_dead,
                    indexed: site.indexed(),
                });
            }
        }
    }
    table::apply(before, edits, config.enable_row_tables, trace)
}

pub(super) fn replay(
    a: &MirProgram,
    b: &MirProgram,
    map: &MirPhysicalMemory,
    config: &Mir6502Config,
) -> bool {
    if proposal(a, map, config, &Trace::disabled()).as_ref() == Some(b) {
        return table::placed(a, b, map);
    }
    config.enable_bounded_rows
        && a.statics == b.statics
        && proposal(a, map, &index_only(config), &Trace::disabled()).as_ref() == Some(b)
}

fn index_only(config: &Mir6502Config) -> Mir6502Config {
    Mir6502Config {
        enable_bounded_rows: false,
        enable_row_tables: false,
        ..config.clone()
    }
}

fn check(
    input: &LateProgram,
    trial: &LateProgram,
    history: &Preservation,
    config: &Mir6502Config,
    trace: &Trace,
) -> Result<(), &'static str> {
    let old = input.program();
    let new = trial.program();
    trial.view().verify().map_err(|_| "verification")?;
    let cost = input.view().measure(trace).ok_or("baseline")?.bytes();
    let view = trial.view();
    let measured = view.measure(trace).ok_or("emission")?;
    if crate::codegen::load_file_len(measured.bytes()) >= crate::codegen::load_file_len(cost) {
        return Err("linked-size");
    }
    let map = measured.protected_memory(&history.references(old), trace);
    history
        .validate(&map, None, config, input.origin(), trace)
        .map_err(|_| "earlier-decision")?;
    if !replay(old, new, &map, config) {
        return Err("changed-layout");
    }
    let before = RewriteInput::new(old);
    let after = RewriteInput::new(new);
    let a = before.summaries();
    let b = after.summaries();
    if !a.entry_inputs_preserved_by(new, b)
        || !old
            .routines
            .iter()
            .zip(&new.routines)
            .all(|(r, s)| r.id == s.id && r.frame == s.frame && preserved(a, b, r.id))
    {
        return Err("callee");
    }
    Ok(())
}

#[cfg(test)]
fn select(
    input: LateProgram,
    config: &Mir6502Config,
    trace: &Trace,
) -> Result<LateProgram, Vec<MirDiagnostic>> {
    select_with_history(input, config, trace, &Preservation::new(false))
}

pub(super) fn select_with_history(
    input: LateProgram,
    config: &Mir6502Config,
    trace: &Trace,
    history: &Preservation,
) -> Result<LateProgram, Vec<MirDiagnostic>> {
    trace.run("row-address", |trace| {
        let p = input.program();
        let view = input.view();
        let Some(m) = view.measure(trace) else {
            return Ok(input);
        };
        let map = m.protected_memory(&[p], trace);
        let fallback = index_only(config);
        for (i, option) in [config, &fallback].into_iter().enumerate() {
            if i != 0 {
                trace.work("row_index_fallbacks");
            }
            let Some(changed) = proposal(p, &map, option, trace) else {
                return Ok(input);
            };
            let trial = input.proposal(changed);
            trace.count("row_address_trials", 1);
            let result = check(&input, &trial, history, option, trace);
            trace.event(
                "row-address-link",
                || serde_json::json!({"outcome":result.err().unwrap_or("accepted")}),
            );
            trace.decision(
                "row-address",
                p.routines
                    .iter()
                    .zip(&trial.program().routines)
                    .filter(|(r, s)| r != s)
                    .map(|(r, _)| r.id),
                |_| result.is_ok(),
            );
            if result.is_ok() {
                return Ok(trial);
            }
            if i != 0 || !config.enable_bounded_rows || products(p) == products(trial.program()) {
                break;
            }
        }
        Ok(input)
    })
}

// Deleting a dead temporary store can shrink the fixed write set of the
// routine and its callers. Only admit that direction after replaying every
// removal, without weakening any caller-visible value or register promise.
fn preserved(
    old: &super::analysis::known_callees::MirKnownCalleeSummaries,
    new: &super::analysis::known_callees::MirKnownCalleeSummaries,
    id: RoutineId,
) -> bool {
    use super::analysis::known_callees::{MirKnownMemoryReads as R, MirKnownMemoryWrites as W};
    if exit_facts_preserved(old, new, id) {
        return true;
    }
    let (Some(a), Some(b)) = (old.get(id), new.get(id)) else {
        return false;
    };
    let mut allowed = a.writes().clone();
    match (&mut allowed, b.writes()) {
        (W::Exact(x), W::Exact(y)) | (W::Pointee { fixed: x, .. }, W::Pointee { fixed: y, .. })
            if y.iter().all(|m| x.contains(m)) =>
        {
            x.clone_from(y)
        }
        _ => {}
    }
    let reads = match (a.reads(), b.reads()) {
        (R::Unknown, _) => true,
        (R::Exact(x), R::Exact(y)) => y.iter().all(|m| x.contains(m)),
        _ => false,
    };
    (matches!(allowed, W::Unknown) || &allowed == b.writes())
        && reads
        && (!old.accumulator_summary_is_observable(id) || a.accumulator() == b.accumulator())
        && [MirReg::X, MirReg::Y]
            .iter()
            .all(|&reg| !a.preserves_register(reg) || b.preserves_register(reg))
}

fn products(p: &MirProgram) -> usize {
    p.routines
        .iter()
        .flat_map(|r| &r.blocks)
        .flat_map(|b| &b.ops)
        .filter(|op| {
            matches!(
                op,
                MirOp::RuntimeHelper {
                    helper: MirRuntimeHelper::MulByte | MirRuntimeHelper::Mul,
                    ..
                }
            )
        })
        .count()
}
