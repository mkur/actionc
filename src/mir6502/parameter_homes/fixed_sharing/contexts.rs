use super::*;
use crate::mir6502::analysis::effects::MirHomeByte;
use crate::mir6502::analysis::home_liveness::routine_return_home_uses;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug)]
pub(in crate::mir6502) struct Conflict {
    reason: &'static str,
    routine: RoutineId,
    site: Option<MirSite>,
}

impl Conflict {
    fn at(site: &Site, reason: &'static str) -> Self {
        Self {
            reason,
            routine: site.routine,
            site: Some(site.at),
        }
    }
}

fn return_reads(r: &MirRoutine) -> u8 {
    routine_return_home_uses(r)
        .iter()
        .fold(0, |bits, home| match home {
            MirHomeByte::FixedZeroPage(slot) => bits | mask(u16::from(slot.0), 1),
            _ => bits,
        })
}

fn arg_window(home: &MirArgHome) -> u8 {
    match home {
        MirArgHome::Reg(_) | MirArgHome::RegisterPair { .. } => 0,
        MirArgHome::BytePair { lo, hi } => arg_window(lo) | arg_window(hi),
        MirArgHome::FixedZeroPage(s) => mask(u16::from(s.0), 2),
        MirArgHome::Absolute(a) => mask(*a, 2),
        MirArgHome::StackFrame { .. } | MirArgHome::ZeroPage(_) => ALL,
    }
}

fn eligible_bytes(p: &MirProgram) -> u8 {
    let mut claims = [0usize; 4];
    let mut eligible = 0;
    for r in &p.routines {
        for local in &r.frame.fixed_locals {
            for b in local
                .zero_page_bytes()
                .filter(|b| (0xa0..=0xa3).contains(b))
            {
                let i = b - 0xa0;
                claims[usize::from(i)] += 1;
                if local.plain_scalar && local.owner == r.id {
                    eligible |= 1 << i;
                }
            }
        }
        for slot in r.frame.params.iter().chain(&r.frame.locals) {
            if let MirStorageBase::Absolute(a) = slot.base {
                eligible &= !mask(a.wrapping_add(slot.offset), slot.storage_size);
                for b in absolute_zero_page_bytes(
                    a.wrapping_add(slot.offset),
                    u32::from(slot.storage_size),
                )
                .filter(|b| (0xa0..=0xa3).contains(b))
                {
                    claims[usize::from(b - 0xa0)] += 1;
                }
            }
        }
    }
    for (i, n) in claims.into_iter().enumerate() {
        if n != 1 {
            eligible &= !(1 << i);
        }
    }
    if eligible == 0 {
        return 0;
    }
    for g in &p.globals {
        if let Some(a) = fixed_storage_address(
            p,
            &MirMem::Global {
                id: g.id,
                offset: 0,
            },
        ) {
            eligible &= !mask(a, g.storage_size);
        }
    }
    let mut exposed = BTreeSet::new();
    let mut exclude_image = |image: &MirDataImage| {
        for reloc in &image.relocations {
            let address = match reloc.target {
                MirDataRelocationTarget::Absolute(a) => Some(a),
                MirDataRelocationTarget::Global(id) => {
                    fixed_storage_address(p, &MirMem::Global { id, offset: 0 })
                }
                _ => None,
            };
            if let Some(a) = address {
                exposed.insert(a.wrapping_add(reloc.addend as u16));
            }
        }
    };
    for data in &p.statics {
        exclude_image(&data.image);
    }
    for g in &p.globals {
        match &g.init {
            Some(MirGlobalInit::Bytes { image, .. }) => exclude_image(image),
            Some(MirGlobalInit::Descriptor { backing, .. }) => exclude_image(&backing.image),
            _ => {}
        }
    }
    for r in &p.routines {
        for s in r.frame.params.iter().chain(&r.frame.locals) {
            match &s.init {
                Some(MirStorageInit::Bytes { image, .. }) => exclude_image(image),
                Some(MirStorageInit::Descriptor { backing, .. }) => exclude_image(&backing.image),
                _ => {}
            }
        }
    }
    // A volatile cell or an address exported into ordinary memory retains its
    // fixed identity between invocations, even if its owner never runs again.
    for r in &p.routines {
        for op in r.blocks.iter().flat_map(|b| &b.ops) {
            let m = classify_op(op).memory;
            for mem in &m.address_references {
                if let Some(a) = fixed_storage_address(p, mem) {
                    exposed.insert(a);
                }
            }
            if m.ordered_access {
                for range in m.direct_reads.iter().chain(&m.direct_writes) {
                    if let Some(a) = fixed_storage_address(p, &range.base) {
                        eligible &= !mask(a, range.bytes);
                    }
                }
            }
        }
    }
    for local in p.routines.iter().flat_map(|r| &r.frame.fixed_locals) {
        if exposed
            .iter()
            .any(|a| u32::from(a.wrapping_sub(local.address)) < local.bytes)
        {
            for b in local.zero_page_bytes() {
                eligible &= !mask(u16::from(b), 1);
            }
        }
    }
    eligible
}

pub(in crate::mir6502) struct Analysis {
    eligible: u8,
    ordinary: BTreeSet<RoutineId>,
    flow: Flow,
    live: Vec<u8>,
    calls: BTreeMap<RoutineId, Vec<(RoutineId, usize)>>,
    asynchronous: BTreeSet<RoutineId>,
    by_routine: BTreeMap<RoutineId, Vec<usize>>,
    // The address of a fixed declaration is observable in each of these frames.
    owned: BTreeMap<RoutineId, u8>,
}

impl Analysis {
    pub(in crate::mir6502) fn new(
        p: &MirProgram,
        layout: Option<&MirPhysicalMemory>,
    ) -> Option<Self> {
        let eligible = eligible_bytes(p);
        if eligible == 0 {
            return None;
        }
        let projection = Projection {
            program: p,
            layout,
            logical_parameters: false,
        };
        let logical = Projection {
            logical_parameters: true,
            ..projection
        };
        let mut flow = Flow::new(&projection)?;
        let routines: BTreeMap<_, _> = p.routines.iter().map(|r| (r.id, r)).collect();
        let mut asynchronous = crate::mir6502::materialize::escaped_routines(p);
        // Current-location assembly entries also have a public ABI. Externally
        // invoked routines can run while a seemingly unrelated borrower is live.
        asynchronous.extend(
            p.routines
                .iter()
                .filter(|r| matches!(r.abi, MirRoutineAbi::ActionObservable))
                .map(|r| r.id),
        );
        let mut calls = BTreeMap::<_, Vec<_>>::new();
        let mut by_routine = BTreeMap::<_, Vec<_>>::new();
        let mut owned = BTreeMap::new();
        let mut returns = Vec::new();
        let mut result_consumed = BTreeSet::new();
        for (i, site) in flow.sites.iter_mut().enumerate() {
            by_routine.entry(site.routine).or_default().push(i);
            let r = routines[&site.routine];
            let MirSite::Op { block, op_index } = site.at else {
                continue;
            };
            let b = r.blocks.iter().find(|b| b.id == block)?;
            let op = b.ops.get(op_index)?;
            let MirOp::Call {
                target: MirCallTarget::Routine(id),
                args,
                abi,
                result,
                additional_results,
                ..
            } = op
            else {
                continue;
            };
            if result.is_some()
                || !additional_results.is_empty()
                || abi.result.is_some()
                || !abi.additional_results.is_empty()
            {
                result_consumed.insert(*id);
            }
            let Some(target) = routines.get(id) else {
                continue;
            };
            if abi.library.is_some()
                || !abi.additional_results.is_empty()
                || !matches!(
                    target.abi,
                    MirRoutineAbi::Action | MirRoutineAbi::ActionObservable
                )
                || target.blocks.is_empty()
            {
                continue;
            }
            // Staging feeds the callee even after lowering has removed logical arguments.
            let boundary = abi.params.iter().fold(0, |bits, h| bits | arg_window(h));
            let setup = |projection: &Projection<'_>| {
                let mut a = Access {
                    reads: boundary,
                    writes: boundary,
                    defines: 0,
                };
                for arg in args {
                    let v = projection.memory(r, &classify_value(&arg.value).memory);
                    a.reads |= v.reads | arg_window(&arg.home);
                    a.writes |= v.writes | arg_window(&arg.home);
                }
                a
            };
            site.access = setup(&projection);
            site.logical = setup(&logical);
            let continuation = site.next[0];
            calls.entry(r.id).or_default().push((*id, i));
            site.next = vec![flow.entries[id]];
            returns.push((*id, continuation));
        }
        // Entry capture is implicit before materialization. A descendant can
        // overwrite its own home even when it never loads that parameter.
        for r in &p.routines {
            if let Some(&entry) = flow.entries.get(&r.id) {
                let incoming = r.frame.abi_parameter_bytes().map_or(ALL, |n| {
                    (0..n.min(8)).fold(0, |bits, offset| {
                        bits | arg_window(&crate::mir6502::abi::action_arg_home(
                            offset,
                            MirWidth::Byte,
                        ))
                    })
                });
                flow.sites[entry].access.reads |= incoming;
                for (_, slot) in r.frame.resident_bytes() {
                    flow.sites[entry].access.writes |= mask(u16::from(slot.0), 1);
                }
            }
        }
        // A return may feed any direct caller. The union over callers is
        // conservative for recursion and does not depend on call-string depth.
        for (id, continuation) in returns {
            for &exit in flow.exits.get(&id).into_iter().flatten() {
                flow.sites[exit].next.push(continuation);
            }
        }
        for r in &p.routines {
            let cells = r
                .frame
                .fixed_locals
                .iter()
                .flat_map(MirFixedLocal::zero_page_bytes)
                .fold(0, |bits, b| bits | mask(u16::from(b), 1));
            owned.insert(r.id, cells);
            for &i in flow.exits.get(&r.id).into_iter().flatten() {
                let read = if matches!(
                    r.abi,
                    MirRoutineAbi::ProgramEntry | MirRoutineAbi::ProgramEntryObservable
                ) || asynchronous.contains(&r.id)
                {
                    ALL
                } else if r.abi == MirRoutineAbi::Action
                    && r.direct_result_abi == Some(MirDirectResultAbi::Void)
                    && !result_consumed.contains(&r.id)
                {
                    // A known ordinary procedure has no implicit result consumer.
                    // Numeric reads by the caller still flow back across its return.
                    0
                } else {
                    return_reads(r)
                };
                flow.sites[i].access.reads |= read;
                flow.sites[i].logical.reads |= read;
            }
        }
        let mut pending: Vec<_> = asynchronous.iter().copied().collect();
        while let Some(r) = pending.pop() {
            for &(id, _) in calls.get(&r).into_iter().flatten() {
                if asynchronous.insert(id) {
                    pending.push(id);
                }
            }
        }
        let live = flow.live_in();
        Some(Self {
            eligible,
            ordinary: p
                .routines
                .iter()
                .filter(|r| r.abi == MirRoutineAbi::Action)
                .map(|r| r.id)
                .collect(),
            flow,
            live,
            calls,
            asynchronous,
            by_routine,
            owned,
        })
    }

    pub(in crate::mir6502) fn permits(
        &self,
        borrower: RoutineId,
        byte: u8,
    ) -> Result<(), Conflict> {
        let bit = mask(u16::from(byte), 1);
        let reject = |reason| Conflict {
            reason,
            routine: borrower,
            site: None,
        };
        if !self.ordinary.contains(&borrower)
            || self.eligible & bit == 0
            || self.owned.get(&borrower).copied().unwrap_or(0) & bit != 0
        {
            return Err(reject("exclusive declaration"));
        }
        let mut pending = vec![borrower];
        let mut checked = BTreeSet::new();
        while let Some(id) = pending.pop() {
            if !checked.insert(id) {
                continue;
            }
            for &i in self
                .by_routine
                .get(&id)
                .ok_or_else(|| reject("missing routine body"))?
            {
                let s = &self.flow.sites[i];
                let a = if id == borrower { s.logical } else { s.access };
                if (a.reads | a.writes) & bit != 0 {
                    return Err(Conflict::at(
                        s,
                        "physical byte observed during borrower activation",
                    ));
                }
            }
            for &(target, site) in self.calls.get(&id).into_iter().flatten() {
                if target == borrower {
                    return Err(Conflict::at(
                        &self.flow.sites[site],
                        "borrower can be reentered",
                    ));
                }
                pending.push(target);
            }
        }
        for id in &self.asynchronous {
            if *id == borrower {
                return Err(reject("borrower reachable from escaped entry"));
            }
            for &i in self.by_routine.get(id).into_iter().flatten() {
                let site = &self.flow.sites[i];
                if (site.access.reads | site.access.writes) & bit != 0 {
                    return Err(Conflict::at(
                        site,
                        "escaped entry may observe or clobber byte",
                    ));
                }
            }
        }
        let exits = self
            .flow
            .exits
            .get(&borrower)
            .ok_or_else(|| reject("unresolved borrower return"))?;
        for &idx in exits {
            for &next in &self.flow.sites[idx].next {
                if self.live[next] & bit != 0 {
                    return Err(Conflict::at(
                        &self.flow.sites[next],
                        "byte observable after borrower returns",
                    ));
                }
            }
        }
        Ok(())
    }
}

pub(in crate::mir6502) fn diagnose(p: &MirProgram, trace: &crate::mir6502::trace::Trace) {
    let Some(analysis) = Analysis::new(p, None) else {
        return;
    };
    for r in &p.routines {
        if !trace.wants(r.id) || r.frame.params.is_empty() {
            continue;
        }
        for byte in 0xa0..=0xa3 {
            let result = analysis.permits(r.id, byte);
            trace.event("fixed-local-sharing", || serde_json::json!({
                "borrower": r.name,"byte":byte,"permitted":result.is_ok(),
                "parameters": r.frame.params.iter().map(|s| (&s.name,s.storage_size)).collect::<Vec<_>>(),
                "fixed_declarations":p.routines.iter().flat_map(|owner| owner.frame.fixed_locals.iter()
                    .filter(|l| l.zero_page_bytes().any(|b| b==byte))
                    .map(move |l| (&owner.name,l.local.0,u16::from(byte).wrapping_sub(l.address)))).collect::<Vec<_>>(),
                "blocking_routine": result.as_ref().err().and_then(|c| p.routines.iter().find(|r| r.id==c.routine).map(|r| &r.name)),
                "operation": result.as_ref().err().and_then(|c| {
                    let r = p.routines.iter().find(|r| r.id == c.routine)?;
                    let MirSite::Op {block, op_index} = c.site? else { return Some("return boundary".to_owned()); };
                    let op = r.blocks.iter().find(|b| b.id==block)?.ops.get(op_index)?;
                    Some(format!("{op:?}"))
                }),
                "site":result.as_ref().err().and_then(|c| c.site).map(|s|format!("{s:?}")),
                "reason":result.err().map(|c|c.reason)
            }));
        }
    }
}
