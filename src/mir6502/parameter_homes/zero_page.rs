//! Deterministic, whole-parameter ZP placement. The frame reservation is shared
//! with existing temporary allocation; final expansion checks the lifetime.
use super::*;
mod contenders;
mod direct;
pub(super) use contenders::allocate;

/// One immutable starting pool for the whole placement proposal. Each routine
/// gets a copy so unrelated callees can reuse the same physical bytes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::mir6502) struct Pool {
    reserved: [u64; 4],
    // Keep the numeric observations from the same scan for ordinary
    // captures. The ZP mask alone cannot rule out an inline observer.
    pub(in crate::mir6502) observations: Arc<[(u16, u16)]>,
    // Local scratch excludes the FPP workspace only in its direct callers.
    pub(in crate::mir6502) scratch: Option<Vec<MirFixedZpSlot>>,
    pub(super) fpp_callers: BTreeSet<RoutineId>,
    pub(super) missing: Option<physical::UnresolvedObservation>,
}

impl Pool {
    pub(super) fn collect(input: &MirProgram, trace: &crate::mir6502::trace::Trace) -> Self {
        Self::scan(input, trace, false)
    }

    pub(in crate::mir6502) fn shared(input: &MirProgram, trace: &crate::mir6502::trace::Trace) -> Self {
        Self::scan(input, trace, true)
    }

    fn scan(input: &MirProgram, trace: &crate::mir6502::trace::Trace, shared: bool) -> Self {
        trace.count("zp_program_scans", 1);
        let mut pool = Self::default();
        let callers = (shared && trace.callee_first()).then_some(&mut pool.fpp_callers);
        let (ranges, missing) = physical::observed_ranges(input, trace, callers);
        let observed = physical::pool_overlap(&ranges);
        if shared && trace.callee_first() {
            pool.observations = ranges.into();
        }
        pool.missing = missing;
        for byte in input.declared_zero_page().into_iter().chain(observed).chain(persistent::slots(input)) {
            pool.reserve(byte);
        }
        // Unknown machine operands may observe any optional scratch byte.
        // Close the spill window before coloring the first scheduled routine.
        if shared && trace.callee_first() && pool.missing.is_some() {
            for byte in 0xe0..=0xef {
                pool.reserve(byte);
            }
        }
        // The local allocator also excludes each routine's fixed call effects.
        // Keep the full reservation for named homes and cross-call spills.
        if shared {
            pool.scratch = Some(pool.slots().map(MirFixedZpSlot).collect());
        }
        if !pool.fpp_callers.is_empty() {
            for byte in MirAtariFppService::workspace() {
                pool.reserve(byte);
            }
        }
        pool
    }

    fn reserve(&mut self, byte: u8) {
        self.reserved[usize::from(byte / 64)] |= 1u64 << (byte % 64);
    }

    pub(in crate::mir6502) fn contains(&self, byte: u8) -> bool {
        self.reserved[usize::from(byte / 64)] & (1u64 << (byte % 64)) != 0
    }

    pub(in crate::mir6502) fn slots(&self) -> impl Iterator<Item = u8> + '_ {
        (0..=u8::MAX).filter(|&b| self.contains(b))
    }

    // With lifetime allocation explicitly disabled, the reference selector
    // defers cross-routine numeric conflicts to the two-layout check.
    pub(super) fn routine_only(input: &MirProgram, routine: &MirRoutine) -> Self {
        let mut pool = Self::default();
        for byte in source_zero_page(input, routine).into_iter().chain(persistent::slots(input)) {
            pool.reserve(byte);
        }
        pool
    }

    pub(super) fn for_routine(&self, routine: &MirRoutine, selected: &MirRoutine, allowed: &BTreeSet<u8>) -> [bool; 256] {
        let mut used = std::array::from_fn(|b| self.contains(b as u8));
        // Only the explicit fixed-local sharing proof may lend a declared byte.
        for &byte in allowed { used[usize::from(byte)] = false; }
        if self.scratch.is_some() {
            for byte in scratch_bytes(selected) {
                used[usize::from(byte)] = true;
            }
        }
        let mut local = BTreeSet::new();
        // The global scan already includes direct operands. Recheck them only
        // when a sharing proof released a byte that this routine may name.
        reserve_routine_bytes(routine, &mut local, !allowed.is_empty());
        excluding(used, &local)
    }
}

#[cfg(test)]
#[atari_test::case]
fn standalone_program_pool_all_byte_positions() {
    for b in 0..=u8::MAX {
        let mut pool = Pool::default();
        pool.reserve(b);
        pool.reserve(b);
        assert!(pool.slots().eq([b]));
    }
}

#[cfg(test)]
#[atari_test::case]
fn standalone_program_pool_keeps_known_bytes_after_an_opaque_block() {
    let n = crate::mir6502::selection::transaction_tests::source(
        "PROC Opaque() [$02] RETURN
         PROC Legacy() [$A5 $E0 $85 $EF] RETURN
         PROC Main() Opaque() Legacy() RETURN",
    );
    let input = crate::mir6502::lower_program(&n).unwrap();
    let pool = Pool::collect(&input, &crate::mir6502::trace::Trace::disabled());
    assert!(pool.missing.is_some());
    assert!(pool.contains(0xe0) && pool.contains(0xef));
    assert!(!pool.contains(0xe1));
    assert!(physical::numeric_observations(&input, None).is_err());
}

pub(super) fn bindings(pool: &Pool, routine: &MirRoutine, selected: &MirRoutine, addresses: &ObjectAddressControl<'_>,
    allowed: &BTreeSet<u8>) -> Option<Vec<MirParamBinding>> {
    // A single read-only byte already has the optimal legacy forwarding path.
    if routine.frame.params.len() == 1 && routine.frame.params[0].storage_size == 1 {
        return None;
    }
    bindings_avoiding(pool, routine, selected, &|_, _| Some(BTreeSet::new()), addresses, allowed)
}

pub(super) fn bindings_avoiding(
    pool: &Pool,
    routine: &MirRoutine,
    selected: &MirRoutine,
    forbidden: &impl Fn(&MirMem, u16) -> Option<BTreeSet<u8>>,
    addresses: &ObjectAddressControl<'_>, allowed: &BTreeSet<u8>,
) -> Option<Vec<MirParamBinding>> {
    let mut used = used_bytes(pool, routine, selected, allowed);
    let total = routine.frame.abi_parameter_bytes()?;
    if total > crate::action_abi::MAX_DIRECT_PARAM_CAPTURE_BYTES {
        return sargs_bindings(routine, selected, used, forbidden, addresses);
    }
    let mut result = Vec::new();
    for param in direct::parameters(routine, selected, addresses)? {
        let mut binding = param.binding;
        if param.promotable {
            let width = param.slot.storage_size;
            // Reuse an incoming fixed lane first, then ABI-window storage and
            // the normal virtual pool. Persistent pointer consumers can also
            // use AA/AB or AE/AF. AC/AD remains the copy-and-rebase scratch pair.
            let incoming = incoming_lane(param.offset, width);
            let start = forbidden(&MirMem::Param { id: binding.param, offset: 0 }, width)
                .and_then(|forbidden| pick(routine, &excluding(used, &forbidden), width, incoming, total, param.offset));
            if let Some(start) = start {
                for lane in 0..width {
                    used[start as usize + lane as usize] = true;
                }
                binding.home = MirParamHome::ZeroPage(MirFixedZpSlot(start));
            }
        }
        result.push(binding);
    }
    result
        .iter()
        .any(|b| matches!(b.home, MirParamHome::ZeroPage(_)))
        .then_some(result)
}

/// SArgs also writes unused parameters, so every byte needs a home.
fn sargs_bindings(
    routine: &MirRoutine,
    selected: &MirRoutine,
    used: [bool; 256],
    forbidden: &impl Fn(&MirMem, u16) -> Option<BTreeSet<u8>>,
    addresses: &ObjectAddressControl<'_>,
) -> Option<Vec<MirParamBinding>> {
    let width = routine.frame.abi_parameter_bytes()?;
    let starts = SARGS_HOME_POOL.clone().filter(|start|
        u16::from(*start) + width <= u16::from(*SARGS_HOME_POOL.end()) + 1);
    let mut slots = Vec::new();
    for slot in &routine.frame.params {
        let MirStorageBase::Param(id) = slot.base else { return None };
        if !eligible_parameter(addresses, routine, slot) || !selected.frame.inline_parameter(id) {
            return None;
        }
        slots.push((id, slot.storage_size, forbidden(&MirMem::Param { id, offset: 0 }, slot.storage_size)?));
    }
    for start in starts {
        let mut cursor = start;
        let mut bindings = Vec::new();
        for (param, width, forbidden) in &slots {
            let end = cursor + u8::try_from(*width).ok()?;
            if (cursor..end).any(|byte| used[usize::from(byte)] || forbidden.contains(&byte)) { break; }
            bindings.push(MirParamBinding { param: *param, home: MirParamHome::ZeroPage(MirFixedZpSlot(cursor)) });
            cursor = end;
        }
        if bindings.len() == slots.len() { return Some(bindings); }
    }
    None
}

fn excluding(mut used: [bool; 256], forbidden: &BTreeSet<u8>) -> [bool; 256] {
    for byte in forbidden { used[usize::from(*byte)] = true; }
    used
}

// Include every lane of mandatory scratch and already colored local spills.
// This is routine-local. Sibling calls can still reuse the same bytes.
pub(super) fn scratch_bytes(r: &MirRoutine) -> impl Iterator<Item = u8> + '_ {
    r.frame.zero_page_allocations.iter().flat_map(|a| {
        (0..a.size).map(move |lane| a.start.0.wrapping_add(lane))
    })
}

fn used_bytes(pool: &Pool, routine: &MirRoutine, selected: &MirRoutine, allowed: &BTreeSet<u8>) -> [bool; 256] {
    let mut used = pool.for_routine(routine, selected, allowed);
    for slot in &routine.frame.fixed_zero_page {
        // Result homes are subject to the explicit last-use handoff check.
        if !matches!(slot.0, 0xa0 | 0xa1) {
            used[slot.0 as usize] = true;
        }
    }
    for allocation in &routine.frame.zero_page_allocations {
        for lane in 0..allocation.size {
            used[allocation.start.0.wrapping_add(lane) as usize] = true;
        }
    }
    if let Some(bytes) = routine.frame.abi_parameter_bytes()
        && bytes > crate::action_abi::MAX_DIRECT_PARAM_CAPTURE_BYTES {
        used[0xa0..(0xa0 + usize::from(bytes)).min(256)].fill(true);
    }
    for (_, slot) in routine.frame.resident_bytes() {
        used[usize::from(slot.0)] = true;
    }
    used
}

fn incoming_lane(offset: u16, width: u16) -> Option<u8> {
    (0..width).find_map(|lane| match super::super::abi::action_arg_home(offset + lane, MirWidth::Byte) {
        MirArgHome::FixedZeroPage(slot) => slot.0.checked_sub(lane as u8),
        _ => None,
    })
}

/// Universe of bytes the source-home picker can assign for this ABI.
pub(super) fn pool_bytes() -> impl Iterator<Item = u8> {
    (0xa0..=0xa3).chain(0xaa..=0xab).chain(0xae..=0xaf).chain(SARGS_HOME_POOL)
}

fn pick(
    routine: &MirRoutine,
    used: &[bool; 256],
    width: u16,
    incoming: Option<u8>,
    total: u16,
    offset: u16,
) -> Option<u8> {
    incoming
        .into_iter()
        .chain(0xa0..=0xa3u8)
        .chain(0xe0..=0xef)
        .chain(
            [0xaau8, 0xae]
                .into_iter()
                .filter(|_| width == 2 && has_pointer_reads(routine)),
        )
        .filter(|start| {
            u16::from(*start) + width
                <= match *start {
                    0xa0..=0xa3 => 0xa4,
                    0xaa => 0xac,
                    0xae => 0xb0,
                    _ => 0xf0,
                }
        })
        .find(|start| {
            (0..width).all(|lane| {
                let byte = u16::from(*start) + lane;
                !used[byte as usize] && !(total == 4 && byte == 0xa3 && offset + lane != 3)
            })
        })
}

pub(super) fn local_bindings(
    pool: &Pool,
    routine: &MirRoutine,
    forbidden: &impl Fn(&MirMem, u16) -> Option<BTreeSet<u8>>,
    addresses: &ObjectAddressControl<'_>,
) -> Option<Vec<MirLocalBinding>> {
    let entry = super::locals::entry_dependencies(routine)?;
    let mut used = used_bytes(pool, routine, routine, &BTreeSet::new());
    let total: u16 = routine.frame.params.iter().map(|s| s.storage_size).sum();
    let bindings: Vec<_> = routine
        .frame
        .locals
        .iter()
        .filter_map(|slot| {
            let MirStorageBase::Local(local) = slot.base else {
                return None;
            };
            let start = (super::locals::eligible(addresses, routine, slot)
                && !entry.contains(&local))
            .then(|| forbidden(&MirMem::Local { id: local, offset: 0 }, slot.storage_size))
            .flatten()
            .and_then(|forbidden| pick(routine, &excluding(used, &forbidden), slot.storage_size, None, total, total));
            let home = if let Some(start) = start {
                for lane in 0..slot.storage_size {
                    used[usize::from(start) + usize::from(lane)] = true;
                }
                MirLocalHome::ZeroPage(MirFixedZpSlot(start))
            } else {
                MirLocalHome::Inline
            };
            Some(MirLocalBinding { local, home })
        })
        .collect();
    bindings
        .iter()
        .any(|b| matches!(b.home, MirLocalHome::ZeroPage(_)))
        .then_some(bindings)
}
