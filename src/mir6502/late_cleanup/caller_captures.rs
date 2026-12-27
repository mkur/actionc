//! Remaining register saves after direct index consumption. Prove the
//! entire set on the same body, including earlier decisions about its callers.
use super::{
    entry::{Capture, RegisterFacts},
    row_reads::RowReads,
    *,
};
use crate::mir6502::{
    abi,
    analysis::{
        cfg::MirCfg, effects::MirHomeByte, known_callees::MirAcyclicEntryAnalysis, sites::MirSite,
        storage_ownership::ObjectAddressControl,
    },
    runtime_contracts::observations::alternate_entries,
};

mod continuation;

type Key = (RoutineId, u8);
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(super) enum Proof {
    Equal,
    Dead,
}
pub(super) type Decisions = BTreeMap<Key, Proof>;
type Saves<'a> = BTreeMap<Key, (MirBlockId, &'a Capture)>;

fn closed(b: &MirBlock) -> bool {
    b.params.is_empty()
        && match &b.terminator {
            MirTerminator::Jump(e) => e.args.is_empty(),
            MirTerminator::Branch {
                cond: MirCond::FlagTest(_) | MirCond::FusedCompare { .. },
                then_edge,
                else_edge,
            } => then_edge.args.is_empty() && else_edge.args.is_empty(),
            MirTerminator::Return => true,
            _ => false,
        }
}

// As in the local overwrite proof, ordinary indexed data cannot name an
// unexposed parameter. Account separately for direct operands (including
// spills), actual pointer bytes and every physical observation in RowReads.
fn plain(op: &MirOp) -> bool {
    matches!(
        op,
        MirOp::Store {
            dst: MirAddr::Direct(_),
            src: MirValue::Def(MirDef::Reg(_)),
            width: MirWidth::Byte
        } | MirOp::MaterializeIndexedAddress {
            consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed { .. }),
            scale: 1 | 2,
            ..
        } | MirOp::LoadIndirect { .. }
            | MirOp::CompareIndirectBytes { .. }
            | MirOp::CompareIndirectWords { .. }
            | MirOp::Load {
                src: MirAddr::Direct(_),
                ..
            }
            | MirOp::LoadImm { .. }
            | MirOp::Compare { .. }
            | MirOp::Binary { .. }
    )
}

fn reads(op: &MirOp, owner: RoutineId, slot: MirFixedZpSlot, map: &MirPhysicalMemory) -> bool {
    let effects = crate::mir6502::analysis::effects::classify_posthome_op(op);
    let home = MirHomeByte::FixedZeroPage(slot);
    // A virtual pair shares one allocation identity. direct_reads alone
    // names its base twice and would miss an alias at offset one.
    (!matches!(op, MirOp::Call { .. }) && effects.homes.unknown_reads)
        || effects.addresses.pair_reads.iter().any(|pair| match *pair {
            MirHomeByte::VirtualZeroPage { slot: zp, offset } => map
                .address(owner, &MirMem::ZeroPage(zp))
                .is_none_or(|a| a.wrapping_add(offset) == u16::from(slot.0)),
            MirHomeByte::FixedZeroPage(_) => *pair == home,
            MirHomeByte::Spill { .. } => true,
        })
        || effects.homes.reads.contains(&home)
        || effects.memory.direct_reads.iter().any(|r| {
            map.address(owner, &r.base)
                .is_none_or(|a| u16::from(slot.0).wrapping_sub(a) < r.bytes)
        })
}

fn eligible(r: &MirRoutine, c: &Capture, map: &MirPhysicalMemory) -> bool {
    let Some(b) = r.blocks.first() else {
        return false;
    };
    let a = u16::from(c.slot.0);
    let Some(MirOp::Store {
        dst: MirAddr::Direct(mem),
        src: MirValue::Def(MirDef::Reg(reg)),
        width: MirWidth::Byte,
    }) = b.ops.get(c.index)
    else {
        return false;
    };
    if *mem != c.mem
        || *reg != c.reg
        || map.address(r.id, mem) != Some(a)
        || !map
            .source_storage()
            .is_some_and(|s| entry::owns_byte(r, mem, c.slot, s))
        || r.direct_result_abi
            .is_none_or(|abi| abi::direct_result_slots(abi).contains(&c.slot.0))
    {
        return false;
    }
    // The register and the destination must survive the prefix even
    // when a sibling deletion is refused.
    for op in &b.ops[..c.index] {
        let MirOp::Store {
            dst: MirAddr::Direct(m),
            src: MirValue::Def(MirDef::Reg(_)),
            width: MirWidth::Byte,
        } = op
        else {
            return false;
        };
        if map.address(r.id, m).is_none_or(|address| address == a) {
            return false;
        }
    }
    r.blocks.iter().all(|b| {
        closed(b)
            && b.ops
                .iter()
                .all(|op| plain(op) && !reads(op, r.id, c.slot, map))
    })
}

#[derive(Clone, Copy)]
struct Edge<'a> {
    caller: &'a MirRoutine,
    block: &'a MirBlock,
    index: usize,
}

impl Edge<'_> {
    fn site(self) -> MirSite {
        MirSite::Op {
            block: self.block.id,
            op_index: self.index,
        }
    }

    fn tail(self) -> bool {
        self.index + 1 == self.block.ops.len() && emit::is_tail_call(self.caller, self.block)
    }
}

struct Calls<'a> {
    incoming: BTreeMap<RoutineId, Vec<Edge<'a>>>,
    alternate: BTreeSet<RoutineId>,
}

impl<'a> Calls<'a> {
    fn new(p: &'a MirProgram) -> Self {
        let mut incoming = BTreeMap::<_, Vec<_>>::new();
        for caller in &p.routines {
            for block in &caller.blocks {
                for (index, op) in block.ops.iter().enumerate() {
                    if let MirOp::Call {
                        target: MirCallTarget::Routine(id),
                        ..
                    } = op
                    {
                        incoming.entry(*id).or_default().push(Edge {
                            caller,
                            block,
                            index,
                        });
                    }
                }
            }
        }
        Self {
            incoming,
            alternate: alternate_entries(p),
        }
    }

    fn edges(&self, r: &MirRoutine) -> Option<&[Edge<'a>]> {
        let edges = self.incoming.get(&r.id)?;
        if self.alternate.contains(&r.id)
            || r.abi != MirRoutineAbi::Action
            || !abi::direct_parameter_frame_matches(r)
        {
            return None;
        }
        for e in edges {
            let call = &e.block.ops[e.index];
            let MirOp::Call {
                abi: contract,
                args,
                ..
            } = call
            else {
                return None;
            };
            if contract.library.is_some() || e.caller.id == r.id {
                return None;
            }
            abi::canonical_call_lanes(r, args).ok()?;
            abi::validate_direct_call_result(r, call).ok()?;
        }
        Some(edges)
    }
}

// A wide incoming argument can overlap pointer scratch. Require a closed
// set of direct calls, a verified entry capture, and a fresh definition
// on every path to each call. Check all other ABI claims on the lane too.
pub(super) fn fresh_argument(rows: &RowReads<'_>, owner: RoutineId, slot: MirFixedZpSlot) -> bool {
    use crate::mir6502::{analysis::home_liveness::routine_return_home_uses, runtime_contracts};
    let p = rows.program;
    let home = MirHomeByte::FixedZeroPage(slot);
    let mut targets = BTreeSet::new();
    let mut readers = BTreeSet::new();
    for r in &p.routines {
        if routine_return_home_uses(r).contains(home) {
            return false;
        }
        let mut wide = false;
        if let Some(sig) = &r.frame.direct_parameter_abi {
            let Some(lanes) = abi::parameter_bytes(sig).and_then(abi::argument_lanes) else {
                return false;
            };
            wide = lanes.contains(&MirParamLane::ZeroPage(slot));
        }
        let mut captured = false;
        for op in r.blocks.iter().flat_map(|b| &b.ops) {
            match op {
                MirOp::SArgsCapture { byte_count, .. } if u16::from(slot.0).wrapping_sub(0xa0) < *byte_count => {
                    if !wide || captured || r.id == owner
                        || !r.blocks.first().and_then(|b| b.ops.first()).is_some_and(|o| std::ptr::eq(o, op))
                        || runtime_contracts::sargs_capture(p, r, op).is_none()
                    {
                        return false;
                    }
                    captured = true;
                    targets.insert(r.id);
                }
                MirOp::Call { .. } | MirOp::RuntimeHelper { .. } | MirOp::SArgsCapture { .. }
                    if classify_op(op).homes.reads.contains(&home) =>
                {
                    let MirOp::Call { target: MirCallTarget::Routine(id), .. } = op else {
                        return false;
                    };
                    readers.insert(*id);
                }
                _ => {}
            }
        }
        if wide != captured {
            return false;
        }
    }
    let calls = Calls::new(p);
    !targets.is_empty() && readers.is_subset(&targets) && targets.into_iter().all(|id| {
        let Some(r) = p.routines.iter().find(|r| r.id == id) else {
            return false;
        };
        calls.edges(r).is_some_and(|edges| edges.iter().all(|e| {
            rows.fresh_at(e.caller.id, e.site(), u16::from(slot.0))
        }))
    })
}

// Only a dispatcher validated by branching::forward may supply a witness.
// Look for the still-present canonical save on the edited dispatcher.
fn equal(
    edges: &[Edge<'_>],
    target: RoutineId,
    c: &Capture,
    forwarded: &branching::Changes,
    addresses: &ObjectAddressControl<'_>,
    memory: &MirPhysicalMemory,
) -> bool {
    edges.iter().all(|&e| {
        let r = e.caller;
        if !e.tail() || !forwarded.forwarded(r.id, e.block.id, target) {
            return false;
        }
        let Some((_, caps)) = entry::prologue(r, addresses) else {
            return false;
        };
        let Ok(cfg) = MirCfg::from_routine(r) else {
            return false;
        };
        caps.iter().any(|saved| {
            saved.slot == c.slot
                && saved.reg == c.reg
                && RegisterFacts::new(r, &cfg, memory).available(saved, e.site())
        })
    })
}

fn private(rows: &RowReads<'_>, byte: u8) -> bool {
    rows.unexposed(byte.into())
        && crate::mir6502::sargs::private_capture(rows, byte)
        && rows
            .lane_observations(byte.into())
            .all(|(read, offset)| match read.origin {
                ObservationOrigin::Operation(_) => true,
                ObservationOrigin::MachineOperand => read.mem.is_some() && offset.is_some(),
                ObservationOrigin::Unscoped => false,
            })
}

fn check(
    before: &MirProgram,
    p: &MirProgram,
    memory: &MirPhysicalMemory,
    saves: &Saves<'_>,
    forwarded: &branching::Changes,
    trace: &Trace,
) -> Decisions {
    let origin = memory.program_image.as_ref().map_or(0, |m| m.start);
    let mut old = MirAcyclicEntryAnalysis::at_origin(before, origin);
    let mut continuations = continuation::Analysis::new(p, memory, origin);
    let aliases = scratch_read_aliases(p, memory, trace);
    let rows = RowReads::new(p, memory, &aliases);
    let calls = Calls::new(p);
    let addresses = ObjectAddressControl::new(p);
    let mut privacy = BTreeMap::new();
    let mut decisions = Decisions::new();
    for (&key @ (owner, byte), &(_, c)) in saves {
        let proof = (|| {
            if !*privacy.entry(byte).or_insert_with(|| private(&rows, byte)) {
                return Err("exposure");
            }
            if rows
                .lane_observations(byte.into())
                .any(|(r, _)| r.owner == owner)
            {
                return Err("leaf-read");
            }
            let prior = old.analyze(owner).ok_or("old-entry")?;
            let fact = continuations.entries.analyze(owner).ok_or("new-entry")?;
            if fact.inputs != prior.inputs
                || fact.defined_results != prior.defined_results
                || fact
                    .observed_zp()
                    .any(|a| !prior.observed_zp().any(|b| a == b))
            {
                return Err("entry-contract");
            }
            let edges = calls.edges(&fact.source).ok_or("open-entry")?;
            if equal(edges, owner, c, forwarded, &addresses, memory) {
                return Ok(Proof::Equal);
            }
            continuations.prove(&calls, edges, owner, c.slot, forwarded)?;
            Ok(Proof::Dead)
        })();
        trace.event("direct-parameter-caller", || {
            let outcome = match proof {
                Ok(Proof::Equal) => "equal",
                Ok(Proof::Dead) => "dead-after-return",
                Err(reason) => reason,
            };
            serde_json::json!({"owner":owner.0,"byte":byte,"outcome":outcome})
        });
        if let Ok(reason) = proof {
            decisions.insert(key, reason);
        }
    }
    decisions
}

pub(super) fn prune(
    p: &mut MirProgram,
    memory: &MirPhysicalMemory,
    direct: &direct_parameters::Changes,
    forwarded: &branching::Changes,
    trace: &Trace,
) -> Decisions {
    if direct.remaining.is_empty() {
        return Decisions::new();
    }
    let mut saves = Saves::new();
    for r in &p.routines {
        if let Some(captures) = direct.remaining.get(&r.id) {
            for c in captures {
                if eligible(r, c, memory) {
                    saves.insert((r.id, c.slot.0), (r.blocks[0].id, c));
                }
            }
        }
    }
    // Restoring a rejected store changes the evidence for other stores.
    // Rebuild once with the exact remaining set, without searching subsets.
    for _ in 0..2 {
        if saves.is_empty() {
            break;
        }
        let mut edits = entry::Edits::new();
        for (&(id, _), &(block, c)) in &saves {
            edits.entry((id, block)).or_default().insert(c.index);
        }
        let mut candidate = p.clone();
        entry::erase(&mut candidate, &edits);
        let accepted = check(p, &candidate, memory, &saves, forwarded, trace);
        if accepted.len() != saves.len() {
            saves.retain(|key, _| accepted.contains_key(key));
            continue;
        }
        if direct.preserved(&candidate, memory, trace)
            && forwarded.preserved(&candidate, memory, trace)
        {
            *p = candidate;
            return accepted;
        }
        trace.event(
            "direct-parameter-caller",
            || serde_json::json!({"outcome":"restore-earlier-proof"}),
        );
        break;
    }
    Decisions::new()
}

#[cfg(test)]
mod tests;
