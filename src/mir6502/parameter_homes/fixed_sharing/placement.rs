use super::*;
use crate::mir6502::analysis::record_bases::SourceObject;

pub(in crate::mir6502) type Candidates = BTreeMap<RoutineId, BTreeSet<u8>>;

fn overlaps(ranges: &[(u16, u16)], address: u16) -> bool {
    ranges
        .iter()
        .any(|&(base, bytes)| address.wrapping_sub(base) < bytes)
}

pub(in crate::mir6502) fn candidates(
    retained: &MirProgram,
    selected: &MirProgram,
    layout: &MirPhysicalMemory,
    trace: &crate::mir6502::trace::Trace,
) -> Candidates {
    let mut result = Candidates::new();
    let Some(before) = Analysis::new(retained, Some(layout)) else {
        return result;
    };
    let Some(after) = Analysis::new(selected, Some(layout)) else {
        return result;
    };
    let residual = std::cell::LazyCell::new(|| {
        let mut ranges = physical::observation_ranges(retained, Some(layout), true).ok()?;
        ranges.extend(physical::observation_ranges(selected, Some(layout), true).ok()?);
        Some(ranges)
    });
    for r in retained
        .routines
        .iter()
        .filter(|r| !r.frame.params.is_empty() && r.frame.parameter_homes.is_none())
    {
        for byte in 0xa0..=0xa3 {
            let retained = before.permits(r.id, byte);
            let selected = after.permits(r.id, byte);
            let available = retained.is_ok()
                && selected.is_ok()
                && residual
                    .as_ref()
                    .is_some_and(|ranges| !overlaps(ranges, u16::from(byte)));
            if trace.wants(r.id) {
                trace.event("fixed-local-sharing-candidate", || {
                    serde_json::json!({
                        "borrower":r.name, "byte":byte, "available":available,
                    "numeric_exclusion":(retained.is_ok() && selected.is_ok()).then(|| residual.as_ref().and_then(|ranges| ranges.iter().find(|&&(a,n)| u16::from(byte).wrapping_sub(a)<n))),
                        "retained_conflict":retained.err().map(|c| format!("{c:?}")),
                        "selected_conflict":selected.err().map(|c| format!("{c:?}"))
                    })
                });
            }
            if available {
                result.entry(r.id).or_default().insert(byte);
            }
        }
    }
    result
}

pub(in crate::mir6502) fn record(r: &mut MirRoutine, allowed: &BTreeSet<u8>) {
    if allowed.is_empty() {
        return;
    }
    r.frame.shared_fixed_parameter_lanes = r
        .frame
        .resident_bytes()
        .into_iter()
        .filter(|(mem, slot)| matches!(mem, MirMem::Param { .. }) && allowed.contains(&slot.0))
        .collect();
}

pub(in crate::mir6502) fn verify_claims(p: &MirProgram) -> Vec<MirDiagnostic> {
    let analysis = std::cell::LazyCell::new(|| Analysis::new(p, None));
    let mut errors = Vec::new();
    for r in p
        .routines
        .iter()
        .filter(|r| !r.frame.shared_fixed_parameter_lanes.is_empty())
    {
        let resident = r.frame.resident_bytes();
        for (mem, slot) in &r.frame.shared_fixed_parameter_lanes {
            let fourth_input_conflict = slot.0 == 0xa3
                && r.frame.abi_parameter_bytes() == Some(4)
                && !matches!(mem, MirMem::Param { id, offset } if {
                    let before: u16 = r.frame.params.iter().take_while(|s| s.base != MirStorageBase::Param(*id))
                        .map(|s| s.abi_byte_width().unwrap_or(0)).sum();
                    before.checked_add(*offset) == Some(3)
                });
            if fourth_input_conflict
                || !matches!(mem, MirMem::Param { .. })
                || !resident.contains(&(mem.clone(), *slot))
                || !analysis
                    .as_ref()
                    .is_some_and(|a| a.permits(r.id, slot.0).is_ok())
            {
                errors.push(MirDiagnostic::routine(
                    &r.name,
                    format!(
                        "invalid fixed-local sharing proof for {mem:?} at ${:02X}",
                        slot.0
                    ),
                ));
            }
        }
    }
    errors
}

/// Replay the exact proposed lanes in each revision's own layout. Check every
/// byte of the former inline parameter, including bytes moved into registers.
pub(in crate::mir6502) fn replay(
    claims: &MirProgram,
    sources: &[(&MirProgram, &MirPhysicalMemory)],
) -> Result<(), Vec<MirDiagnostic>> {
    if !claims
        .routines
        .iter()
        .any(|r| !r.frame.shared_fixed_parameter_lanes.is_empty())
    {
        return Ok(());
    }
    let fail = |r: &MirRoutine, byte: u8, why: &str| {
        vec![MirDiagnostic::routine(
            &r.name,
            format!("fixed-local sharing at ${byte:02X}: {why}"),
        )]
    };
    let mut observations = Vec::new();
    for &(p, layout) in sources {
        observations
            .extend(physical::numeric_observations(p, Some(layout)).map_err(|e| e.diagnostics())?);
    }
    for &(p, layout) in sources {
        let analysis = Analysis::new(p, Some(layout));
        let residual =
            physical::observation_ranges(p, Some(layout), true).map_err(|e| e.diagnostics())?;
        for r in claims
            .routines
            .iter()
            .filter(|r| !r.frame.shared_fixed_parameter_lanes.is_empty())
        {
            for (mem, slot) in &r.frame.shared_fixed_parameter_lanes {
                let MirMem::Param { id, offset } = *mem else {
                    return Err(fail(r, slot.0, "nonparameter binding"));
                };
                if !analysis
                    .as_ref()
                    .is_some_and(|a| a.permits(r.id, slot.0).is_ok())
                    || overlaps(&residual, u16::from(slot.0))
                {
                    return Err(fail(r, slot.0, "unproved physical observation"));
                }
                let records = layout
                    .source_storage()
                    .ok_or_else(|| fail(r, slot.0, "missing source inventory"))?;
                if records.iter().any(|s| s.contains(u16::from(slot.0))
                    && !matches!(s.object, SourceObject::Routine { owner, base: MirStorageBase::Param(param), .. } if owner == r.id && param == id)
                    && !matches!(s.binding, Some(crate::mir6502::analysis::record_bases::SourceBinding::Parameter(MirParamHome::Lanes(_) | MirParamHome::ZeroPage(_)))
                        | Some(crate::mir6502::analysis::record_bases::SourceBinding::Local(MirLocalHome::ZeroPage(_))))) {
                    return Err(fail(r,slot.0,"overlapping physical source declaration"));
                }
                let mut located = false;
                for location in records.iter().filter(|s| matches!(s.object,SourceObject::Routine {owner,base:MirStorageBase::Param(param),..} if owner==r.id && param==id)) {
                    if offset.wrapping_sub(location.offset) < location.bytes {
                        located = true;
                        // A bound revision must agree with the physical inventory.
                        if p.routines.iter().find(|f| f.id == r.id).is_some_and(|f| f.frame.shared_fixed_parameter_lanes.contains(&(mem.clone(), *slot))) &&
                            location.address.wrapping_add(offset-location.offset) != u16::from(slot.0) {
                            return Err(fail(r,slot.0,"layout disagrees with bound parameter lane"));
                        }
                    }
                    if location.binding.is_none() || matches!(location.binding,Some(crate::mir6502::analysis::record_bases::SourceBinding::Parameter(MirParamHome::Inline))) {
                        if (0..location.bytes).any(|i| overlaps(&observations,location.address.wrapping_add(i))) {
                            return Err(fail(r,slot.0,"former inline address observed"));
                        }
                    }
                }
                if !located {
                    return Err(fail(r, slot.0, "missing parameter lane in layout"));
                }
            }
        }
    }
    Ok(())
}
