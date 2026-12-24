//! Follow at most one tail jump to the returning caller. The ordinary
//! acyclic entry proof supplies ABI dependencies. Liveness below also
//! accounts for placed aliases and the ordering of library buffer reads.
use super::*;
use crate::mir6502::{
    analysis::home_liveness::{MirHomeBlockTransfers, MirHomeLiveness, MirHomeTransfer},
    runtime_contracts,
};

type Checked<T> = Result<T, &'static str>;

pub(super) struct Analysis<'a> {
    pub(super) entries: MirAcyclicEntryAnalysis<'a>,
    program: &'a MirProgram,
    memory: &'a MirPhysicalMemory,
    live: BTreeMap<Key, Checked<MirHomeLiveness>>,
}

impl<'a> Analysis<'a> {
    pub(super) fn new(p: &'a MirProgram, memory: &'a MirPhysicalMemory, origin: u16) -> Self {
        Self {
            entries: MirAcyclicEntryAnalysis::at_origin(p, origin),
            program: p,
            memory,
            live: BTreeMap::new(),
        }
    }

    pub(super) fn prove(
        &mut self,
        calls: &Calls<'_>,
        edges: &[Edge<'_>],
        target: RoutineId,
        slot: MirFixedZpSlot,
        forwarded: &branching::Changes,
    ) -> Checked<()> {
        for &edge in edges {
            if edge.tail() {
                if !forwarded.forwarded(edge.caller.id, edge.block.id, target) {
                    return Err("uncertified-tail");
                }
                for &site in calls.edges(edge.caller).ok_or("open-dispatcher")? {
                    self.continuation(site, slot)?;
                }
            } else {
                self.continuation(edge, slot)?;
            }
        }
        Ok(())
    }

    fn continuation(&mut self, edge: Edge<'_>, slot: MirFixedZpSlot) -> Checked<()> {
        let r = edge.caller;
        if edge.tail()
            || r.abi != MirRoutineAbi::Action
            || !r
                .direct_result_abi
                .is_some_and(|abi| abi::direct_result_slots(abi).contains(&slot.0))
        {
            return Err("caller-boundary");
        }
        if !self
            .entries
            .analyze(r.id)
            .is_some_and(|f| f.defined_results.contains(&slot.0))
        {
            return Err("caller-result");
        }
        if self
            .liveness(r, slot)?
            .live_after(MirHomeByte::FixedZeroPage(slot), edge.site())
            != Ok(false)
        {
            return Err("caller-read");
        }
        Ok(())
    }

    fn liveness(&mut self, r: &MirRoutine, slot: MirFixedZpSlot) -> Checked<&MirHomeLiveness> {
        let key = (r.id, slot.0);
        if !self.live.contains_key(&key) {
            self.live.insert(key, Err("recursive-call"));
            let result = self.analyze(r, slot);
            self.live.insert(key, result);
        }
        self.live[&key].as_ref().map_err(|&e| e)
    }

    fn analyze(&mut self, r: &MirRoutine, slot: MirFixedZpSlot) -> Checked<MirHomeLiveness> {
        let cfg = MirCfg::from_routine(r).map_err(|_| "invalid-cfg")?;
        let results = abi::direct_result_slots(r.direct_result_abi.ok_or("unknown-result")?);
        let mut blocks = BTreeMap::new();
        for b in &r.blocks {
            if !closed(b) {
                return Err("unknown-exit");
            }
            let mut transfers = MirHomeBlockTransfers::default();
            for op in &b.ops {
                transfers.ops.push(self.transfer(r, op, slot)?);
            }
            // analyze_transfers starts with empty exit sets. Model the
            // actual result consumer explicitly, even in a terminal block
            // containing the call itself.
            if matches!(b.terminator, MirTerminator::Return) && results.contains(&slot.0) {
                transfers
                    .terminator
                    .reads
                    .insert(MirHomeByte::FixedZeroPage(slot));
            }
            blocks.insert(b.id, transfers);
        }
        Ok(MirHomeLiveness::analyze_transfers(r, &cfg, blocks))
    }

    fn transfer(
        &mut self,
        r: &MirRoutine,
        op: &MirOp,
        slot: MirFixedZpSlot,
    ) -> Checked<MirHomeTransfer> {
        let mut transfer = MirHomeTransfer::default();
        let home = MirHomeByte::FixedZeroPage(slot);
        if reads(op, r.id, slot, self.memory) {
            transfer.reads.insert(home);
        }
        match op {
            MirOp::Store {
                dst: MirAddr::Direct(m),
                src: MirValue::Def(MirDef::Reg(_)),
                width: MirWidth::Byte,
            } => {
                if self.memory.address(r.id, m).ok_or("unknown-store")? == u16::from(slot.0) {
                    transfer.writes.insert(home);
                }
            }
            MirOp::Call {
                target,
                abi: contract,
                args,
                result: None,
                additional_results,
                ..
            } if additional_results.is_empty() => {
                if contract.library.is_some() {
                    let invocation = runtime_contracts::library_invocation(self.program, op)
                        .ok_or("library-binding")?;
                    let effects = invocation.home_transfer();
                    if !effects.writes.contains(&home)
                        || !runtime_contracts::result_before_buffer(self.program, op, slot.0)
                    {
                        return Err("buffer-order");
                    }
                    transfer.reads.extend(effects.reads);
                    transfer.writes.insert(home);
                } else {
                    let MirCallTarget::Routine(id) = target else {
                        return Err("indirect-call");
                    };
                    let fact = self.entries.analyze(*id).ok_or("unknown-callee")?;
                    let callee = &fact.source;
                    if callee.abi != MirRoutineAbi::Action
                        || abi::canonical_call_lanes(callee, args).is_err()
                        || abi::validate_direct_call_result(callee, op).is_err()
                    {
                        return Err("call-abi");
                    }
                    let entry = callee.blocks.first().ok_or("missing-entry")?.id;
                    if fact.observed_zp().any(|a| a == slot.0)
                        || self
                            .liveness(callee, slot)?
                            .live_in(entry)
                            .is_none_or(|s| s.contains(home))
                    {
                        transfer.reads.insert(home);
                    }
                    if fact.defined_results.contains(&slot.0) {
                        transfer.writes.insert(home);
                    }
                }
            }
            // A read-modify-write observes the byte. An indirect store
            // never guarantees its replacement.
            MirOp::UpdateMem { .. } | MirOp::StoreIndirect { .. } => {}
            _ if plain(op) => {}
            _ => return Err("unknown-operation"),
        }
        Ok(transfer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::late_cleanup::tests::{home, imm, load, program};

    fn write() -> MirOp {
        MirOp::Store {
            dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xa1))),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        }
    }

    // The operation at index zero stands for the returning call. Its own
    // effect must never supply the kill on the continuation.
    fn live(loop_ops: Vec<MirOp>, exit: Vec<MirOp>) -> bool {
        let mut p = program(vec![write()]);
        let r = &mut p.routines[0];
        r.direct_result_abi = Some(MirDirectResultAbi::Scalar(MirAbiIntegerWidth::Word));
        let mut body = r.blocks[0].clone();
        body.id = MirBlockId(1);
        body.ops = loop_ops;
        let mut end = body.clone();
        end.id = MirBlockId(2);
        end.ops = exit;
        r.blocks[0].terminator = MirTerminator::Jump(MirEdge::plain(body.id));
        body.terminator = MirTerminator::Branch {
            cond: MirCond::FlagTest(MirFlagTest::ZSet),
            then_edge: MirEdge::plain(body.id),
            else_edge: MirEdge::plain(end.id),
        };
        r.blocks.extend([body, end]);
        let mut map = MirPhysicalMemory::default();
        map.insert(r.id, home(), 0xa1, true);
        map.insert(r.id, MirMem::ZeroPage(MirZpSlot(7)), 0xa0, true);
        let mut analysis = Analysis::new(&p, &map, 0x3000);
        let slot = MirFixedZpSlot(0xa1);
        analysis
            .liveness(&p.routines[0], slot)
            .unwrap()
            .live_after(
                MirHomeByte::FixedZeroPage(slot),
                MirSite::Op {
                    block: MirBlockId(0),
                    op_index: 0,
                },
            )
            .unwrap()
    }

    #[test]
    fn loop_paths_need_a_real_definition_before_each_read_or_return() {
        assert!(!live(vec![imm(1)], vec![write(), load(home())]));
        assert!(live(vec![], vec![]));
        assert!(live(vec![load(home())], vec![write()]));
        assert!(live(vec![], vec![load(MirMem::Absolute(0xa1)), write()]));
        assert!(live(
            vec![MirOp::UpdateMem {
                op: MirUpdateOp::Inc,
                mem: MirMem::Absolute(0xa0),
                width: MirWidth::Word,
            }],
            vec![write()]
        ));
        assert!(live(
            vec![MirOp::StoreIndirect {
                consumer: MirAddressConsumer::IndirectIndexedY(MirPointerPair::Fixed {
                    lo: MirFixedZpSlot(0xac)
                }),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                offset: 0,
            }],
            vec![]
        ));
        for pair in [
            MirPointerPair::Virtual(MirZpSlot(7)),
            MirPointerPair::Fixed {
                lo: MirFixedZpSlot(0xff),
            },
        ] {
            assert!(live(
                vec![MirOp::LoadIndirect {
                    consumer: MirAddressConsumer::IndirectIndexedY(pair),
                    dst: MirDef::Reg(MirReg::A),
                    offset: 0,
                }],
                vec![write()]
            ));
        }
    }
}
