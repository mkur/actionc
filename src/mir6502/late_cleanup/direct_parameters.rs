//! Consume still-live scalar arguments inside the entry block's full-pointer
//! index calculations. All evidence belongs to the current expanded body.
use super::{
    entry::{Capture, RegisterFacts},
    *,
};
use crate::mir6502::{
    abi,
    analysis::{cfg::MirCfg, sites::MirSite, storage_ownership::ObjectAddressControl},
    runtime_contracts::observations::alternate_entries,
};

mod fourth;

struct Plan {
    uses: Vec<Use>,
    copy: Option<fourth::Copy>,
}

struct Use {
    op: usize,
    high: bool,
    capture: Capture,
}

fn index_parts(op: &MirOp) -> Option<(u8, &MirValue, &MirMem, &MirMem)> {
    let MirOp::MaterializeIndexedAddress {
        consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { lo: pair }),
        scale: 1 | 2,
        base,
        index: MirValue::Word { lo, hi },
    } = op
    else {
        return None;
    };
    let (
        MirValue::PointerCell(low @ MirMem::Param { id, offset: 0 }),
        MirValue::PointerCell(
            high @ MirMem::Param {
                id: other,
                offset: 1,
            },
        ),
    ) = (lo.as_ref(), hi.as_ref())
    else {
        return None;
    };
    (id == other && pair.0 != 255).then_some((pair.0, base, low, high))
}

pub(super) fn possible(r: &MirRoutine) -> bool {
    r.abi == MirRoutineAbi::Action
        && r.frame.parameter_handoff.is_none()
        && r.frame.parameter_homes.is_some()
        && matches!(r.frame.abi_parameter_bytes(), Some(2..=4))
        && r.frame.direct_parameter_abi.as_ref().is_some_and(|args| {
            args.iter()
                .all(|p| matches!(p, MirDirectParamAbi::Scalar(_)))
        })
        && r.blocks
            .first()
            .is_some_and(|b| b.ops.iter().any(|op| index_parts(op).is_some()))
}

// These bases always take the emitter's direct ADC path. Neither the low
// pointer store nor the high one may overlap any of the four source bytes.
fn direct_inputs(
    r: &MirRoutine,
    map: &MirPhysicalMemory,
    pair: u8,
    base: &MirValue,
    lo: &MirMem,
    hi: &MirMem,
) -> bool {
    let disjoint = |a: u16| a.wrapping_sub(u16::from(pair)) >= 2 && map.execution_disjoint(a);
    let home = |mem: &MirMem| {
        let Some(MirParamLane::ZeroPage(slot)) = r.frame.object_lane(mem, 0) else {
            return false;
        };
        map.address(r.id, mem) == Some(u16::from(slot.0)) && disjoint(slot.0.into())
    };
    let byte = |value: &MirValue| match value {
        MirValue::ConstU8(_) | MirValue::ConstU16(0..=255) => true,
        MirValue::PointerCell(m @ MirMem::Global { .. }) => {
            map.ordinary(r.id, m) && map.address(r.id, m).is_some_and(disjoint)
        }
        _ => false,
    };
    home(lo)
        && home(hi)
        && match base {
            MirValue::Word { lo, hi } => byte(lo) && byte(hi),
            MirValue::ConstU16(_) => true,
            _ => false,
        }
}

fn discover(
    r: &MirRoutine,
    addresses: &ObjectAddressControl<'_>,
    memory: &MirPhysicalMemory,
    trace: &Trace,
    copies: bool,
) -> Option<Plan> {
    if !abi::direct_parameter_frame_matches(r) {
        return None;
    }
    let cfg = MirCfg::from_routine(r).ok()?;
    let b = r.blocks.first()?;
    if cfg.entry() != Some(b.id) || !cfg.predecessors(b.id).is_empty() || !b.params.is_empty() {
        return None;
    }
    let (prefix, captures) = entry::prologue(r, addresses)?;
    let copy = copies.then(|| fourth::find(r, prefix, memory)).flatten();
    // Removing the ABI copy changes A. Rebuild both availability analyses
    // with all register saves present and the original index operands.
    let mut tentative;
    let (r, prefix) = if let Some(c) = &copy {
        tentative = r.clone();
        c.erase(&mut tentative);
        (&tentative, prefix - 2)
    } else {
        (r, prefix)
    };
    let b = &r.blocks[0];
    let facts = RegisterFacts::new(r, &cfg, memory);
    let mut uses = vec![];
    for (op_index, op) in b.ops.iter().enumerate().skip(prefix) {
        let Some((pair, base, lo, hi)) = index_parts(op) else {
            // The first indirect read in a sequential comparison consumes Y.
            // Allow direct spills but no reassignment of parameters or unknown effects.
            match op {
                MirOp::LoadIndirect { .. }
                | MirOp::LoadImm { .. }
                | MirOp::Store {
                    dst:
                        MirAddr::Direct(
                            MirMem::Spill { .. }
                            | MirMem::ZeroPage(_)
                            | MirMem::Local { .. }
                            | MirMem::FixedZeroPage(_),
                        ),
                    src: MirValue::Def(MirDef::Reg(_)),
                    width: MirWidth::Byte,
                } => continue,
                _ => break,
            }
        };
        if !direct_inputs(r, memory, pair, base, lo, hi) {
            break;
        }
        let site = MirSite::Op {
            block: b.id,
            op_index,
        };
        for (high, mem) in [(false, lo), (true, hi)] {
            let Some(c) = captures.iter().find(|c| &c.mem == mem) else {
                continue;
            };
            // The low addition destroys A. TXA/TYA leave carry intact.
            // For an elided low LDA, ASL (scale two) or ADC (scale one)
            // defines N/Z before any status save or flag consumer.
            let outcome = if high && c.reg == MirReg::A {
                "late-a"
            } else if !facts.available(c, site) {
                "unavailable"
            } else {
                uses.push(Use {
                    op: op_index,
                    high,
                    capture: c.clone(),
                });
                "register"
            };
            trace.event("direct-parameter-index",||serde_json::json!({
                "owner":r.id.0, "block":b.id.0, "op":op_index,
                "high":high, "byte":c.slot.0, "register":format!("{:?}",c.reg), "outcome":outcome
            }));
        }
    }
    Some(Plan { uses, copy })
}

fn apply_uses(r: &mut MirRoutine, uses: &[Use]) {
    for u in uses {
        let MirOp::MaterializeIndexedAddress {
            index: MirValue::Word { lo, hi },
            ..
        } = &mut r.blocks[0].ops[u.op]
        else {
            unreachable!()
        };
        let value = if u.high { hi } else { lo };
        debug_assert_eq!(
            value.as_ref(),
            &MirValue::PointerCell(u.capture.mem.clone())
        );
        **value = MirValue::Def(MirDef::Reg(u.capture.reg));
    }
}

fn plans(
    p: &MirProgram,
    memory: &MirPhysicalMemory,
    trace: &Trace,
    copies: bool,
) -> BTreeMap<RoutineId, Plan> {
    if !p.routines.iter().any(possible) {
        return BTreeMap::new();
    }
    let alternate = alternate_entries(p);
    let addresses = ObjectAddressControl::new(p);
    p.routines
        .iter()
        .filter(|r| possible(r) && !alternate.contains(&r.id))
        .filter_map(|r| {
            let plan = discover(r, &addresses, memory, trace, copies)?;
            (!plan.uses.is_empty() || plan.copy.is_some()).then_some((r.id, plan))
        })
        .collect()
}

#[cfg(test)]
mod tests;

const PROOF: entry::CaptureProof = entry::CaptureProof {
    event: "direct-parameter-capture",
    overwritten,
};

// A closed path to a definite overwrite also suffices when an unrelated
// opaque provider prevents the whole-program proof. The lane must already
// be private. Ordinary indirect data reads cannot name an unexposed home.
// Direct reads include temporary aliases omitted from the shared inventory.
fn overwritten(
    rows: &row_reads::RowReads<'_>,
    owner: RoutineId,
    byte: u8,
) -> Result<(), &'static str> {
    let a = u16::from(byte);
    if !rows.unexposed(a) {
        return Err("physical-exposure");
    }
    let r = rows
        .program
        .routines
        .iter()
        .find(|r| r.id == owner)
        .ok_or("owner")?;
    let result_byte = r
        .direct_result_abi
        .is_some_and(|abi| abi::direct_result_slots(abi) == [byte]);
    for (read, offset) in rows.lane_observations(a) {
        if read.owner == owner {
            return Err("owner-read");
        }
        // A different routine cannot execute during the call-free interval
        // proved below. Limit the machine exception to a resolved operand
        // overlapping the single return byte. Its actual write is still required.
        match read.origin {
            ObservationOrigin::Operation(_) => {}
            ObservationOrigin::MachineOperand
                if result_byte && read.mem.is_some() && offset.is_some() => {}
            ObservationOrigin::MachineOperand => return Err("machine-read"),
            ObservationOrigin::Unscoped => return Err("unscoped-read"),
        }
    }
    let cfg = MirCfg::from_routine(r).map_err(|_| "invalid-cfg")?;
    let mut safe = BTreeSet::new();
    'blocks: for &id in cfg.postorder() {
        let b = &r.blocks[cfg.block_index(id).unwrap()];
        for op in &b.ops {
            match op {
                MirOp::Store {
                    dst: MirAddr::Direct(m),
                    src: MirValue::Def(MirDef::Reg(_)),
                    width: MirWidth::Byte,
                } => {
                    if rows.memory.address(owner, m) == Some(a) {
                        safe.insert(id);
                        continue 'blocks;
                    }
                }
                MirOp::MaterializeIndexedAddress {
                    consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { .. }),
                    scale: 1 | 2,
                    ..
                }
                | MirOp::LoadIndirect { .. }
                | MirOp::CompareIndirectBytes { .. }
                | MirOp::CompareIndirectWords { .. }
                | MirOp::Load {
                    src: MirAddr::Direct(_),
                    ..
                }
                | MirOp::LoadImm { .. }
                | MirOp::Compare { .. }
                | MirOp::Binary { .. } => {}
                _ => continue 'blocks,
            }
            if classify_op(op).memory.direct_reads.iter().any(|read| {
                rows.memory
                    .address(owner, &read.base)
                    .is_none_or(|base| a.wrapping_sub(base) < read.bytes)
            }) {
                continue 'blocks;
            }
        }
        let plain = match &b.terminator {
            MirTerminator::Jump(e) => e.args.is_empty(),
            MirTerminator::Branch {
                cond: MirCond::FlagTest(_) | MirCond::FusedCompare { .. },
                then_edge,
                else_edge,
            } => then_edge.args.is_empty() && else_edge.args.is_empty(),
            _ => false,
        };
        if plain && cfg.successors(id).is_subset(&safe) {
            safe.insert(id);
        }
    }
    cfg.entry()
        .is_some_and(|id| safe.contains(&id))
        .then_some(())
        .ok_or("missing-overwrite")
}

#[derive(Default)]
pub(super) struct Changes {
    pub(super) registers: usize,
    pub(super) copies: usize,
    pub(super) stores: entry::Stores,
    // Only canonical saves whose read was actually replaced. The expanded
    // prefix may no longer be recognizable after the first pruning round.
    pub(super) remaining: BTreeMap<RoutineId, Vec<Capture>>,
}

impl Changes {
    pub(super) fn preserved(
        &self,
        p: &MirProgram,
        memory: &MirPhysicalMemory,
        trace: &Trace,
    ) -> bool {
        self.stores.is_empty()
            || PROOF
                .check_stores(p, &self.stores, memory, trace)
                .is_empty()
    }
}

pub(super) fn consume(
    p: &mut MirProgram,
    memory: &MirPhysicalMemory,
    scoped: bool,
    trace: &Trace,
) -> Changes {
    let edits = plans(p, memory, trace, scoped);
    if edits.values().any(|plan| plan.copy.is_some()) {
        // Keep the copy, the redirected read and the dependent A use
        // atomic. Recheck all dropped bytes on the same candidate.
        let mut candidate = p.clone();
        let changes = apply(&mut candidate, edits, memory, scoped, trace);
        if changes.preserved(&candidate, memory, trace) {
            *p = candidate;
            return changes;
        }
        trace.event(
            "direct-parameter-copy",
            || serde_json::json!({"outcome":"restore"}),
        );
        return apply(p, plans(p, memory, trace, false), memory, scoped, trace);
    }
    apply(p, edits, memory, scoped, trace)
}

fn apply(
    p: &mut MirProgram,
    edits: BTreeMap<RoutineId, Plan>,
    memory: &MirPhysicalMemory,
    scoped: bool,
    trace: &Trace,
) -> Changes {
    let mut changes = Changes::default();
    let mut stores = entry::Stores::new();
    for r in &mut p.routines {
        let Some(plan) = edits.get(&r.id) else {
            continue;
        };
        if let Some(copy) = &plan.copy {
            copy.apply(r, trace);
            changes.copies += 1;
            changes.stores.entry(copy.slot.0).or_default().push((
                r.id,
                r.blocks[0].id,
                copy.load + 1,
            ));
        }
        apply_uses(r, &plan.uses);
        changes.registers += plan.uses.len();
        if scoped && let Some(records) = memory.source_storage() {
            for u in &plan.uses {
                let c = &u.capture;
                let site = (r.id, r.blocks[0].id, c.index);
                if entry::owns_byte(r, &c.mem, c.slot, records) {
                    let sites = stores.entry(c.slot.0).or_default();
                    if !sites.contains(&site) {
                        sites.push(site);
                        changes.remaining.entry(r.id).or_default().push(c.clone());
                    }
                }
            }
        }
    }
    for (byte, sites) in PROOF.prune_captures(p, stores, memory, trace) {
        changes.stores.entry(byte).or_default().extend(sites);
    }
    // Register saves precede the optional fourth-byte copy. Only removed
    // register saves can change their indices.
    changes.remaining.retain(|owner, captures| {
        let mut removed = 0;
        captures.sort_by_key(|c| c.index);
        captures.retain_mut(|c| {
            if changes
                .stores
                .get(&c.slot.0)
                .is_some_and(|sites| sites.iter().any(|&(id, _, i)| id == *owner && i == c.index))
            {
                removed += 1;
                return false;
            }
            c.index -= removed;
            true
        });
        !captures.is_empty()
    });
    changes
}
