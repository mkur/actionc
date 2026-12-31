//! Allocate from typed operations and the scratch lanes already required by
//! the selected addressing forms. Scheduled callers also see compiled callees.
pub(in crate::mir6502) use super::cross_call::Schedule;
use super::*;
use std::collections::BTreeMap;

pub(in crate::mir6502) struct Assignment {
    pub(super) input: Option<Arc<MirProgram>>,
    #[cfg(test)]
    pub(super) provisional: Vec<(usize, MirFrame)>,
    pub(super) promoted: std::cell::OnceCell<Vec<spills::Placement>>,
    pub(super) arithmetic: BTreeMap<RoutineId, crate::mir6502::materialize::arithmetic_homes::scheduled::Plan>,
    pub(super) captures: BTreeMap<RoutineId, capture::Bound>,
    // The local spill allocator uses the remaining E0..EF window. Freeze
    // that capacity after named assignment, even if an object later dies.
    spare: BTreeMap<RoutineId, u16>,
}

fn mask(byte: u8) -> u16 {
    if (0xe0..=0xef).contains(&byte) {
        1 << (byte - 0xe0)
    } else {
        0
    }
}

impl Assignment {
    fn capacity(p: &MirProgram, source: &[MirFixedZpSlot], fpp_callers: &BTreeSet<RoutineId>) -> BTreeMap<RoutineId, u16> {
        let reserved = source.iter().fold(0, |m, slot| m | mask(slot.0));
        p.routines
            .iter()
            .map(|r| {
                // The FPP workspace covers the whole E0..EF scratch window.
                if fpp_callers.contains(&r.id) {
                    return (r.id, 0);
                }
                let used = r
                    .frame
                    .fixed_zero_page
                    .iter()
                    .chain(&r.frame.named_zp_reservations)
                    .fold(reserved, |m, slot| m | mask(slot.0));
                (r.id, !used)
            })
            .collect()
    }

    pub(super) fn check(
        &self,
        image: &MirProgram,
        trace: &Trace,
    ) -> Result<(), Vec<MirDiagnostic>> {
        self.check_captures(image, false)?;
        // A late edit can remove a call or select a different implementation.
        // Require an actual provider for every surviving arithmetic site.
        // Residence and spill checks below the edit boundary independently
        // validate the replacement's own inputs, writes and live values.
        for r in &image.routines {
            if self.arithmetic.contains_key(&r.id) && r.blocks.iter().flat_map(|b| &b.ops)
                .any(|op| matches!(op, MirOp::RuntimeHelper { .. })
                    && mir::runtime_contracts::helper_invocation(image, op).is_none())
            {
                return Err(vec![MirDiagnostic::routine(&r.name, "unverified replacement helper")]);
            }
        }
        let mut unused = 0;
        for r in &image.routines {
            let mut available = self.spare.get(&r.id).copied().unwrap_or_default();
            for byte in zero_page::scratch_bytes(r) {
                let bit = mask(byte);
                if bit & available == 0 {
                    return Err(vec![MirDiagnostic::routine(
                        &r.name,
                        "scratch outside assigned spill capacity",
                    )]);
                }
                available &= !bit;
            }
            unused += available.count_ones() as usize;
        }
        trace.count("ordered_unused_spill_lanes", unused);
        Ok(())
    }
}

pub(in crate::mir6502) fn assign(
    p: &mut MirProgram,
    cfg: &Mir6502Config,
    origin: u16,
    pool: &Pool,
    trace: &Trace,
) -> Result<Assignment, Vec<MirDiagnostic>> {
    assign_with(p, cfg, origin, pool, trace, None)
}

pub(in crate::mir6502) fn assign_with(
    p: &mut MirProgram,
    cfg: &Mir6502Config,
    origin: u16,
    pool: &Pool,
    trace: &Trace,
    mut schedule: Option<Schedule<'_>>,
) -> Result<Assignment, Vec<MirDiagnostic>> {
    let bad = |reason| vec![MirDiagnostic::routine("<zero-page>", reason)];
    if let Some(missing) = &pool.missing {
        if schedule.is_none() {
            return Err(bad("unresolved program observation"));
        }
        trace.event("zp-incomplete-inventory", || serde_json::json!(missing));
    }
    let source = pool
        .scratch
        .as_deref()
        .ok_or_else(|| bad("missing retained reservations"))?;
    let reservations = pressure::Reservations::collect(p, source);
    #[cfg(test)]
    if let Some(study) = trace.transaction.as_ref().and_then(|tx| tx.homes.as_ref()) {
        assert!(
            study
                .input
                .set((p.clone(), cfg.clone(), pool.clone()))
                .is_ok()
        );
    }
    let mut chosen = None;
    #[cfg(test)]
    let mut provisional = vec![];
    let mut arithmetic = BTreeMap::new();
    let mut captures = BTreeMap::new();
    if pool.missing.is_none()
        && cfg.enable_parameter_home_selection
        && cfg.enable_cross_call_home_selection
        && cfg.acyclic_call_homes_enabled()
        && cfg.enable_zp_home_lifetimes
        && !cfg.enable_fixed_local_parameter_sharing
        && mir::analysis::storage_ownership::local_aliases_bounded(p)
        // Scheduled lowering keeps observable entry frames intact. A
        // possible ABI-only removal must not suppress other routines.
        && (schedule.is_some() || abi_only::propose(p, origin).is_none())
    {
        // Both views have the original CFG. Physical writes created later
        // are checked by residence verification against actual callee effects.
        let mut requests = inventory::Requests::collect_from(
            p,
            p,
            None,
            cfg,
            &Default::default(),
            origin,
            trace,
            Some(pool),
        );
        if let Some(candidate) =
            cross_call::walk(p, p, None, cfg, origin, trace, Some(&requests), schedule.as_mut())?
        {
            #[cfg(test)]
            let candidate = {
                let mut candidate = candidate;
                if let Some((old, new)) = trace
                    .transaction
                    .as_ref()
                    .and_then(|tx| tx.homes.as_ref())
                    .and_then(|study| study.replace.as_ref())
                {
                    let caller = candidate
                        .routines
                        .iter_mut()
                        .find(|r| r.id == old.id)
                        .unwrap();
                    assert!(caller == old && new.id == old.id);
                    caller.frame = new.frame.clone();
                }
                candidate
            };
            for r in &candidate.routines {
                if r.frame.parameter_homes.is_none() && r.frame.local_homes.is_none() {
                    continue;
                }
                if let Some(plan) = requests.captures.remove(&r.id) {
                    let bound = capture::Bound::bind(r, plan).ok_or_else(|| bad("invalid capture binding"))?;
                    captures.insert(r.id, bound);
                }
                if !reservations.allows(r)
                    || zero_page::scratch_bytes(r)
                        .any(|b| r.frame.named_zp_reservations.contains(&MirFixedZpSlot(b)))
                {
                    return Err(bad("invalid home reservation"));
                }
                trace.count("ordered_bound_routines", 1);
            }
            #[cfg(test)]
            if let Some(s) = &mut schedule {
                provisional = std::mem::take(&mut s.provisional);
            }
            chosen = Some(Arc::new(candidate.clone()));
            *p = candidate;
        }
        if let Some(s) = &schedule {
            for (id, expected) in requests.captures {
                if s.published.exits.pending.get(&id).is_some_and(|f| f.capture) {
                    let r = s.program.routines.iter().find(|r| r.id == id).unwrap();
                    let bound = capture::Bound::bind(r, expected).ok_or_else(|| bad("invalid published capture"))?;
                    captures.insert(id, bound);
                }
            }
            // Callers can rely on a child even when that child has no homes.
            for (id, plan) in requests.arithmetic {
                if s.published.exits.pending.get(&id).is_some_and(|f| f.arithmetic) {
                    arithmetic.insert(id, plan.finish());
                }
            }
        }
    } else if let Some(s) = schedule {
        // No named decisions are legal. Every retained routine still needs
        // its normal lowering, including wrappers with no storage of their own.
        for id in mir::selection::graph::Calls::collect(p)
            .components
            .into_iter()
            .flatten()
        {
            let index = p.routines.iter().position(|r| r.id == id).unwrap();
            (s.compile)(s.program, index, None)?;
            s.published.publish(s.program, index, trace);
        }
    }
    trace.count("procedure_scratch_bytes", reservations.scratch_bytes());
    if let Some(tx) = &trace.transaction {
        tx.reservations.replace(reservations);
    }
    Ok(Assignment {
        input: chosen,
        #[cfg(test)]
        provisional,
        captures,
        arithmetic,
        promoted: Default::default(),
        spare: Assignment::capacity(p, source, &pool.fpp_callers),
    })
}

#[cfg(test)]
#[atari_test::case]
fn standalone_ordered_inventory_excludes_fixed_split_and_late_spills() {
    let nir = mir::selection::transaction_tests::source(
        "BYTE cell=$E1 CARD FUNC Add(CARD x) RETURN(x+1) PROC Main() cell=Add(3) RETURN",
    );
    let mut p = mir::lower_program(&nir).unwrap();
    let trace = Trace::disabled();
    let pool = Pool::shared(&p, &trace);
    p.routines[0]
        .frame
        .fixed_zero_page
        .push(MirFixedZpSlot(0xe3));
    let assignment = assign(&mut p, &Mir6502Config::optimized(), 0x3000, &pool, &trace).unwrap();
    assert_eq!(assignment.spare[&p.routines[0].id] & 0b1010, 0);
    let r = &mut p.routines[0];
    r.frame.zero_page_allocations.push(MirZpAllocation {
        slot: MirZpSlot(0),
        start: MirFixedZpSlot(0xe0),
        size: 2,
    });
    assert!(assignment.check(&p, &trace).is_err());
    p.routines[0].frame.zero_page_allocations.clear();
    assignment.check(&p, &trace).unwrap();
}
