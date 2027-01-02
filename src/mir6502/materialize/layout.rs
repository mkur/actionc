use crate::mir6502::ir::{
    MirGlobalBacking, MirGlobalInit, MirMem, MirProgram, MirSpillId, MirStorageBase,
    MirStorageInit, MirStorageSlot, MirWidth, RoutineId,
};
use crate::nir::{LocalId, ParamId, SymbolId};

mod ordinary;
pub(super) mod reads;
mod movement;
use ordinary::OrdinaryStorageBounds;

#[derive(Clone)]
pub(in crate::mir6502) struct MaterializeLayout {
    origin: u16,
    globals: Vec<(SymbolId, MirGlobalBacking, bool, u16)>,
    statics: Vec<(SymbolId, u16, u16)>,
    routine_storage: Vec<(RoutineId, MaterializeRoutineStorage)>,
    ordinary_bounds: OrdinaryStorageBounds,
    local_frame: bool,
    capture: Option<reads::Capture>,
    census: Option<(crate::mir6502::trace::Trace, &'static str)>,
}

// Diagnostic capabilities never affect the allocation-equality guard.
impl PartialEq for MaterializeLayout {
    fn eq(&self, other: &Self) -> bool {
        self.origin == other.origin
            && self.globals == other.globals
            && self.statics == other.statics
            && self.routine_storage == other.routine_storage
            && self.local_frame == other.local_frame
            && self.ordinary_bounds == other.ordinary_bounds
    }
}
impl Eq for MaterializeLayout {}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct MaterializeRoutineStorage {
    params: Vec<(ParamId, u16, u16, Option<MirWidth>)>,
    param_lanes: std::collections::BTreeMap<(ParamId, u16), u16>,
    locals: Vec<(LocalId, u16, u16, Option<MirWidth>)>,
    spills: Vec<(MirSpillId, u16, u16)>,
    descriptor_params: Vec<ParamId>,
    descriptor_locals: Vec<LocalId>,
}

impl MaterializeLayout {
    // Per-routine lowering can query global/static objects and the frame
    // of the current routine. Call-site analysis runs again in the driver.
    pub(super) fn matches_for(&self,other:&Self,id:RoutineId)->bool {
        self.origin==other.origin && self.globals==other.globals && self.statics==other.statics
            && self.local_frame == other.local_frame
            && self.routine_storage(id)==other.routine_storage(id)
            && self.ordinary_bounds.matches_for(&other.ordinary_bounds,self.origin,id)
    }

    pub(super) fn detached(&self) -> Self {
        Self { census: None, capture: None, ..self.clone() }
    }


    pub(in crate::mir6502) fn census_candidate(
        &self, routine: RoutineId, family: &'static str,
        block: crate::mir6502::MirBlockId, start: usize,
    ) -> crate::mir6502::trace::layout::CandidateGuard {
        self.census.as_ref().map_or_else(Default::default, |(trace, _)|
            trace.layout_candidate(routine, family, block, start))
    }

    pub(super) fn with_census(
        mut self,
        trace: &crate::mir6502::trace::Trace,
        epoch: &'static str,
    ) -> Self {
        if trace.layout_census_enabled() {
            self.census = Some((trace.clone(), epoch));
        }
        self
    }

    #[track_caller]
    pub(in crate::mir6502) fn observe_predicate(
        &self,
        routine: RoutineId,
        predicate: crate::mir6502::trace::layout::Predicate,
        result: bool,
        inputs: &[(&MirMem, Option<u16>, u16)],
    ) {
        if let Some((trace, epoch)) = &self.census {
            trace.layout_observation(epoch, Some(routine), predicate, Some(result), || {
                inputs
                    .iter()
                    .map(|(mem, address, bytes)| self.census_input(routine, mem, *address, *bytes))
                    .collect()
            });
        }
    }

    fn census_input(
        &self,
        routine: RoutineId,
        mem: &MirMem,
        address: Option<u16>,
        bytes: u16,
    ) -> crate::mir6502::trace::layout::Input {
        crate::mir6502::trace::layout::Input::new(
            routine,
            mem,
            address,
            bytes,
            !self.mem_has_absolute_backing(mem)
                && !matches!(mem, MirMem::ZeroPage(_) | MirMem::FixedZeroPage(_)),
        )
    }
    /// Preserve all storage except deleted spills and one caller-certified
    /// private byte's address. Attributes and all source placements stay exact.
    pub(in crate::mir6502) fn preserves_surviving_storage(
        &self,
        candidate: &Self,
        removed: &std::collections::BTreeMap<RoutineId, std::collections::BTreeSet<MirSpillId>>,
        moved: Option<(RoutineId, MirSpillId)>,
    ) -> bool {
        let mut expected = self.clone();
        for (id, storage) in &mut expected.routine_storage {
            if let Some(ids) = removed.get(id) {
                storage.spills.retain(|(id, _, _)| !ids.contains(id));
            }
        }
        if let Some((owner, spill)) = moved {
            let Some((_, storage)) = expected
                .routine_storage
                .iter_mut()
                .find(|(r, _)| *r == owner)
            else {
                return false;
            };
            let Some((_, address, 1)) = storage.spills.iter_mut().find(|(id, _, _)| *id == spill)
            else {
                return false;
            };
            let Some(new_address) = candidate.mem_address(
                owner,
                &MirMem::Spill {
                    id: spill,
                    offset: 0,
                },
            ) else {
                return false;
            };
            *address = new_address;
        }
        expected
            .ordinary_bounds
            .remove_spills(removed.values().map(|ids| ids.len()).sum());
        expected == *candidate
    }

    /// A declaration/bounds proof, independent of individual planning addresses.
    /// Only complete inline scalar roots qualify; aliases and descriptors need
    /// separate proofs. A false result grants no new placement authority.
    pub(super) fn ordinary_range_is_outside_zero_page(
        &self,
        routine: RoutineId,
        mem: &MirMem,
        bytes: u16,
    ) -> bool {
        self.check_owner(routine);
        let moved_to_zp = self.local_frame && matches!(mem, MirMem::Param { .. } | MirMem::Local { .. })
            && self.mem_address(routine, mem).is_some();
        let proven = !moved_to_zp && self
            .ordinary_bounds
            .range_is_outside_zero_page(self.origin, routine, mem, bytes);
        self.observe_predicate(
            routine,
            crate::mir6502::trace::layout::Predicate::OrdinaryRangeOutsideZeroPage,
            proven,
            &[(mem, None, bytes)],
        );
        proven
    }
    /// Emission places generated code and ordinary frames at/above the main origin.
    /// This bound, unlike tentative individual addresses, survives placement.
    pub(super) fn ordinary_storage_is_above_zero_page(&self) -> bool {
        self.origin >= 0x0100
    }

    // A declaration can reserve a byte even if its last access went away.
    pub(super) fn inline_storage_observed(&self, ranges: &[(u16, u16)]) -> bool {
        let overlaps = |start, size| self.ordinary_bounds.may_overlap(self.origin, start, size);
        ranges.iter().any(|&(start, size)| overlaps(start, size))
            || self.globals.iter().any(|(_, backing, _, size)| {
                matches!(backing, MirGlobalBacking::Absolute(start) if overlaps(*start, *size))
            })
    }

    /// Exact fixed RAM backing only; ordinary/virtual placement is not evidence.
    pub(super) fn fixed_zero_page_address(&self, mem: &MirMem) -> Option<u16> {
        let address = match mem {
            MirMem::Absolute(address) => Some(*address),
            MirMem::FixedZeroPage(slot) => Some(u16::from(slot.0)),
            MirMem::Global { id, offset } if self.global_has_absolute_backing(*id) => {
                self.global_address(*id)?.checked_add(*offset)
            }
            _ => None,
        }?;
        (address < 0x0100).then_some(address)
    }

    pub(in crate::mir6502) fn new(program: &MirProgram, origin: u16) -> Self {
        let global_bytes = program
            .globals
            .iter()
            .filter_map(|global| match global.backing {
                MirGlobalBacking::Ordinary { offset } => Some(offset.saturating_add(
                    global.init.as_ref().map_or(global.storage_size, |init| {
                        global_init_object_size(init, global.storage_size)
                    }),
                )),
                MirGlobalBacking::Absolute(_) | MirGlobalBacking::Alias { .. } => None,
            })
            .max()
            .unwrap_or(0);
        let mut static_base = origin.saturating_add(global_bytes);
        let statics = program
            .statics
            .iter()
            .map(|static_data| {
                let start = static_base;
                static_base = static_base.saturating_add(static_data.image.bytes.len() as u16);
                (static_data.id, start, static_data.image.bytes.len() as u16)
            })
            .collect();
        let mut cursor = static_base;
        let mut routine_storage = Vec::new();
        for routine in &program.routines {
            let storage = Self::frame(routine, &mut cursor);
            routine_storage.push((routine.id, storage));
        }
        Self {
            ordinary_bounds: OrdinaryStorageBounds::new(program),
            local_frame: false,
            capture: None,
            census: None,
            origin,
            globals: program
                .globals
                .iter()
                .map(|global| {
                    (
                        global.id,
                        global.backing.clone(),
                        matches!(global.init, Some(MirGlobalInit::Descriptor { .. })),
                        global.storage_size,
                    )
                })
                .collect(),
            statics,
            routine_storage,
        }
    }

    // A scheduled visit knows this frame's types, descriptors and ZP
    // bindings. Ordinary offsets can move until callers have been bound.
    // Use the ordinary part only for shape queries. Never expose its cursor.
    pub(super) fn select_frame(&mut self, r: &crate::mir6502::ir::MirRoutine) {
        self.local_frame = true;
        self.routine_storage.clear();
        let mut cursor = 0x100;
        self.routine_storage.push((r.id, Self::frame(r, &mut cursor)));
    }

    fn frame(routine: &crate::mir6502::ir::MirRoutine, cursor: &mut u16) -> MaterializeRoutineStorage {
        let mut storage = MaterializeRoutineStorage::default();
        for param in &routine.frame.params {
            if let MirStorageBase::Param(id) = param.base
                && routine.frame.parameter_homes.is_some()
                && !routine.frame.inline_parameter(id)
            {
                if let Some(crate::mir6502::ir::MirParamHome::ZeroPage(start)) = routine.frame.parameter_home(id) {
                    storage.params.push((id, u16::from(start.0), param.storage_size, param.scalar_width));
                } else if let Some(lanes) = routine.frame.parameter_lanes(id) {
                    for (offset, lane) in lanes.into_iter().enumerate() {
                        if let crate::mir6502::ir::MirParamLane::ZeroPage(slot) = lane {
                            storage.param_lanes.insert((id, offset as u16), u16::from(slot.0));
                        }
                    }
                }
                continue;
            }
            if matches!(param.base, MirStorageBase::ParamAbiOnly(_)) {
                continue;
            }
            place_materialize_slot(&mut storage, param, cursor);
        }
        for local in &routine.frame.locals {
            if let MirStorageBase::Local(id) = local.base
                && routine.frame.local_homes.is_some() && !routine.frame.inline_local(id)
            {
                if let Some(start) = routine.frame.local_home(id).and_then(crate::mir6502::ir::MirLocalHome::slot) {
                    storage.locals.push((id, u16::from(start.0), local.storage_size, local.scalar_width));
                }
                continue;
            }
            place_materialize_slot(&mut storage, local, cursor);
        }
        for spill in &routine.frame.spills {
            let address = *cursor;
            let size = 1;
            *cursor = cursor.saturating_add(size);
            storage.spills.push((*spill, address, size));
        }
        storage
    }

    #[track_caller]
    pub(in crate::mir6502) fn mem_address(
        &self,
        routine_id: RoutineId,
        mem: &MirMem,
    ) -> Option<u16> {
        let address = match mem {
            MirMem::Absolute(address) => Some(*address),
            MirMem::Global { id, offset } => {
                self.global_address_raw(*id).map(|addr| addr + *offset)
            }
            MirMem::Static { id, offset } => self.static_address(*id).map(|addr| addr + *offset),
            MirMem::Local { id, offset } => self
                .routine_storage(routine_id)
                .and_then(|storage| storage.local_address(*id, *offset)),
            MirMem::Param { id, offset } => self
                .routine_storage(routine_id)
                .and_then(|storage| storage.param_address(*id, *offset)),
            MirMem::Spill { id, offset } => self
                .routine_storage(routine_id)
                .and_then(|storage| storage.spill_address(*id, *offset)),
            MirMem::ZeroPage(_) | MirMem::FixedZeroPage(_) => None,
        };
        let address = if self.local_frame && matches!(mem, MirMem::Param { .. } | MirMem::Local { .. } | MirMem::Spill { .. }) {
            address.filter(|&a| a < 0x100)
        } else { address };
        self.observe_address(mem, address);
        if let Some((trace, epoch)) = &self.census {
            trace.layout_observation(
                epoch,
                Some(routine_id),
                crate::mir6502::trace::layout::Predicate::AddressQuery,
                None,
                || vec![self.census_input(routine_id, mem, address, 0)],
            );
        }
        address
    }

    /// The complete byte-indexed span, including the page of a possible
    /// preliminary read, must be in ordinary Atari RAM. This only certifies
    /// addressing. Fixed storage still has observable reads and aliases.
    pub(super) fn byte_array_address(&self, mem: &MirMem) -> Option<u16> {
        let address = match mem {
            MirMem::Global { id, offset } => {
                let (_, _, descriptor, size) = self.globals.iter().find(|g| g.0 == *id)?;
                if *descriptor || offset >= size {
                    return None;
                }
                self.global_address(*id)?.checked_add(*offset)?
            }
            MirMem::Absolute(address) => *address,
            MirMem::Static { id, offset } => self.static_address(*id)?.checked_add(*offset)?,
            _ => return None,
        };
        (0x0400..=0x7f00).contains(&address).then_some(address)
    }

    pub(super) fn mem_has_absolute_backing(&self, mem: &MirMem) -> bool {
        match mem {
            MirMem::Absolute(_) => true,
            MirMem::Global { id, .. } => self.global_has_absolute_backing(*id),
            MirMem::Static { .. }
            | MirMem::Local { .. }
            | MirMem::Param { .. }
            | MirMem::Spill { .. }
            | MirMem::ZeroPage(_)
            | MirMem::FixedZeroPage(_) => false,
        }
    }

    #[track_caller]
    pub(super) fn global_address(&self, id: SymbolId) -> Option<u16> {
        let address = self.global_address_raw(id);
        if let Some((trace, epoch)) = &self.census {
            trace.layout_observation(
                epoch,
                None,
                crate::mir6502::trace::layout::Predicate::AddressQuery,
                None,
                || {
                    vec![self.census_input(
                        RoutineId(0),
                        &MirMem::Global { id, offset: 0 },
                        address,
                        0,
                    )]
                },
            );
        }
        address
    }

    fn global_address_raw(&self, id: SymbolId) -> Option<u16> {
        for (global_id, backing, ..) in &self.globals {
            if *global_id == id {
                return match backing {
                    MirGlobalBacking::Ordinary { offset } => {
                        Some(self.origin.saturating_add(*offset))
                    }
                    MirGlobalBacking::Absolute(address) => Some(*address),
                    MirGlobalBacking::Alias { target, offset } => self
                        .global_address_raw(*target)
                        .map(|address| address.saturating_add(*offset)),
                };
            }
        }
        None
    }

    pub(super) fn global_allows_idempotent_store_removal(&self, id: SymbolId) -> bool {
        for (global_id, backing, ..) in &self.globals {
            if *global_id == id {
                return match backing {
                    MirGlobalBacking::Ordinary { .. } => true,
                    MirGlobalBacking::Absolute(address) => *address < 0x0100,
                    MirGlobalBacking::Alias { target, .. } => {
                        self.global_allows_idempotent_store_removal(*target)
                    }
                };
            }
        }
        false
    }

    fn global_has_absolute_backing(&self, id: SymbolId) -> bool {
        self.globals
            .iter()
            .find(|(global_id, ..)| *global_id == id)
            .is_some_and(|(_, backing, ..)| match backing {
                MirGlobalBacking::Absolute(_) => true,
                MirGlobalBacking::Alias { target, .. } => self.global_has_absolute_backing(*target),
                MirGlobalBacking::Ordinary { .. } => false,
            })
    }

    pub(super) fn mem_allows_deferred_direct_read(&self, mem: &MirMem) -> bool {
        match mem {
            MirMem::Local { .. } | MirMem::Param { .. } | MirMem::Static { .. } => true,
            MirMem::Global { id, .. } => self.global_has_ordinary_backing(*id),
            MirMem::Absolute(_)
            | MirMem::Spill { .. }
            | MirMem::ZeroPage(_)
            | MirMem::FixedZeroPage(_) => false,
        }
    }

    /// NMOS 6502 read/modify/write instructions perform observable bus writes,
    /// so only select indexed INC/DEC for ordinary compiler-owned storage.
    pub(super) fn mem_allows_direct_indexed_update(&self, mem: &MirMem) -> bool {
        match mem {
            MirMem::Local { .. } | MirMem::Param { .. } | MirMem::Static { .. } => true,
            MirMem::Global { id, .. } => self.global_has_ordinary_backing(*id),
            MirMem::Absolute(_)
            | MirMem::Spill { .. }
            | MirMem::ZeroPage(_)
            | MirMem::FixedZeroPage(_) => false,
        }
    }

    /// NMOS read/modify/write instructions are safe for compiler-owned scalar
    /// RAM. Source-declared zero-page absolute variables also denote RAM unless
    /// volatility inserted explicit barriers around the access.
    pub(super) fn mem_allows_direct_update(&self, mem: &MirMem) -> bool {
        match mem {
            MirMem::Local { .. }
            | MirMem::Param { .. }
            | MirMem::Static { .. }
            | MirMem::Spill { .. }
            | MirMem::ZeroPage(_) => true,
            MirMem::Global { id, .. } => self.global_allows_idempotent_store_removal(*id),
            MirMem::Absolute(address) => *address < 0x0100,
            MirMem::FixedZeroPage(_) => false,
        }
    }

    /// Reordering the two byte stores of a word is only valid for
    /// compiler-owned, non-volatile storage. In particular, absolute-backed
    /// globals retain source order because their writes may be observable by
    /// hardware or the operating system.
    pub(super) fn mem_allows_word_lane_store_reordering(&self, mem: &MirMem) -> bool {
        match mem {
            MirMem::Local { .. } | MirMem::Param { .. } => true,
            MirMem::Global { id, .. } => self.global_has_ordinary_backing(*id),
            MirMem::Absolute(_)
            | MirMem::Static { .. }
            | MirMem::Spill { .. }
            | MirMem::ZeroPage(_)
            | MirMem::FixedZeroPage(_) => false,
        }
    }

    /// Reading compiler-owned storage or zero-page RAM out of source order has
    /// no externally observable effect. Higher absolute addresses remain
    /// excluded, including when reached through an absolute-backed global.
    pub(in crate::mir6502) fn mem_allows_pure_read_reordering(&self, mem: &MirMem) -> bool {
        match mem {
            MirMem::Local { .. }
            | MirMem::Param { .. }
            | MirMem::Static { .. }
            | MirMem::Spill { .. }
            | MirMem::ZeroPage(_)
            | MirMem::FixedZeroPage(_) => true,
            MirMem::Global { id, .. } => self.global_allows_idempotent_store_removal(*id),
            MirMem::Absolute(address) => *address < 0x0100,
        }
    }

    /// Reversing a comparison changes which operand is read first.
    pub(super) fn mem_allows_compare_operand_reordering(&self, mem: &MirMem) -> bool {
        self.mem_allows_pure_read_reordering(mem)
    }

    /// Includes fields in ordinary records, which have no scalar width.
    /// Descriptor payloads and aliases do not share the declared byte extent.
    pub(super) fn ordinary_global_byte_in_bounds(&self, id: SymbolId, offset: u16) -> bool {
        self.globals.iter().any(|(global_id, backing, descriptor, size)| {
            *global_id == id && !descriptor && offset < *size
                && matches!(backing, MirGlobalBacking::Ordinary { offset: base }
                    if self.origin.checked_add(*base).and_then(|a| a.checked_add(offset)).is_some())
        })
    }

    fn global_has_ordinary_backing(&self, id: SymbolId) -> bool {
        self.globals
            .iter()
            .find_map(|(global_id, backing, ..)| {
                (*global_id == id).then(|| match backing {
                    MirGlobalBacking::Ordinary { .. } => true,
                    MirGlobalBacking::Alias { target, .. } => {
                        self.global_has_ordinary_backing(*target)
                    }
                    MirGlobalBacking::Absolute(_) => false,
                })
            })
            .unwrap_or(false)
    }

    pub(in crate::mir6502) fn is_descriptor_storage(&self, routine_id: RoutineId, mem: &MirMem) -> bool {
        match mem {
            MirMem::Global { id, offset } if *offset == 0 => self
                .globals
                .iter()
                .find_map(|(global_id, _, descriptor, _)| (*global_id == *id).then_some(*descriptor))
                .unwrap_or(false),
            MirMem::Local { id, offset } if *offset == 0 => self
                .routine_storage(routine_id)
                .is_some_and(|storage| storage.is_descriptor_local(*id)),
            MirMem::Param { id, offset } if *offset == 0 => self
                .routine_storage(routine_id)
                .is_some_and(|storage| storage.is_descriptor_param(*id)),
            _ => false,
        }
    }

    pub(super) fn static_address(&self, id: SymbolId) -> Option<u16> {
        self.statics
            .iter()
            .find(|(static_id, _, _)| *static_id == id)
            .map(|(_, address, _)| *address)
    }

    pub(super) fn is_synthetic_byte_storage_high(
        &self,
        routine_id: RoutineId,
        mem: &MirMem,
    ) -> bool {
        match mem {
            MirMem::Local { id, offset } if *offset == 1 => self
                .routine_storage(routine_id)
                .is_some_and(|storage| storage.is_byte_scalar_local(*id)),
            MirMem::Param { id, offset } if *offset == 1 => self
                .routine_storage(routine_id)
                .is_some_and(|storage| storage.is_byte_scalar_param(*id)),
            _ => false,
        }
    }

    pub(super) fn is_byte_scalar_storage(&self, routine_id: RoutineId, mem: &MirMem) -> bool {
        match mem {
            MirMem::Local { id, offset } if *offset == 0 => self
                .routine_storage(routine_id)
                .is_some_and(|storage| storage.is_byte_scalar_local(*id)),
            MirMem::Param { id, offset } if *offset == 0 => self
                .routine_storage(routine_id)
                .is_some_and(|storage| storage.is_byte_scalar_param(*id)),
            _ => false,
        }
    }

    fn routine_storage(&self, routine_id: RoutineId) -> Option<&MaterializeRoutineStorage> {
        self.check_owner(routine_id);
        self.routine_storage
            .iter()
            .find_map(|(id, storage)| (*id == routine_id).then_some(storage))
    }
}

fn global_init_object_size(init: &MirGlobalInit, storage_size: u16) -> u16 {
    match init {
        MirGlobalInit::Bytes {
            image, zero_fill, ..
        } => (image.bytes.len() as u16)
            .saturating_add(*zero_fill)
            .max(storage_size),
        MirGlobalInit::ZeroFill { bytes, .. } => (*bytes).max(storage_size),
        MirGlobalInit::Placed { .. } => storage_size,
        MirGlobalInit::ProgramEndWord { .. } => 2.max(storage_size),
        MirGlobalInit::Descriptor {
            backing,
            descriptor_size,
            ..
        } => (backing.image.bytes.len() as u16)
            .saturating_add(backing.zero_fill)
            .saturating_add(*descriptor_size)
            .max(storage_size),
        MirGlobalInit::RoutineAddress {
            descriptor_size, ..
        } => (*descriptor_size).max(storage_size),
    }
}

impl MaterializeRoutineStorage {
    fn param_address(&self, id: ParamId, offset: u16) -> Option<u16> {
        self.param_lanes.get(&(id, offset)).copied().or_else(|| find_materialize_slot(&self.params, id, offset))
    }

    fn is_byte_scalar_param(&self, id: ParamId) -> bool {
        self.params.iter().any(|(candidate, _, size, width)| {
            *candidate == id && *size == 1 && *width == Some(MirWidth::Byte)
        })
    }

    fn is_descriptor_param(&self, id: ParamId) -> bool {
        self.descriptor_params.contains(&id)
    }

    fn local_address(&self, id: LocalId, offset: u16) -> Option<u16> {
        find_materialize_slot(&self.locals, id, offset)
    }

    fn local_base_address(&self, id: LocalId) -> Option<u16> {
        self.locals
            .iter()
            .find_map(|(candidate, address, _, _)| (*candidate == id).then_some(*address))
    }

    fn is_byte_scalar_local(&self, id: LocalId) -> bool {
        self.locals.iter().any(|(candidate, _, size, width)| {
            *candidate == id && *size == 1 && *width == Some(MirWidth::Byte)
        })
    }

    fn is_descriptor_local(&self, id: LocalId) -> bool {
        self.descriptor_locals.contains(&id)
    }

    fn spill_address(&self, id: MirSpillId, offset: u16) -> Option<u16> {
        find_spill_slot(&self.spills, id, offset)
    }
}

fn place_materialize_slot(
    storage: &mut MaterializeRoutineStorage,
    slot: &MirStorageSlot,
    cursor: &mut u16,
) {
    if matches!(slot.base, MirStorageBase::ParamAbiOnly(_)) {
        return;
    }
    if let MirStorageBase::LocalAlias { id, target } = slot.base {
        if let Some(address) = storage.local_base_address(target) {
            storage.locals.push((
                id,
                address.saturating_add(slot.offset),
                slot.logical_size(slot.storage_size),
                slot.scalar_width,
            ));
        }
        return;
    }
    let address = *cursor;
    let size = storage_slot_size(slot);
    *cursor = cursor.saturating_add(size);
    match slot.base {
        MirStorageBase::Param(id) => {
            if matches!(slot.init, Some(MirStorageInit::Descriptor { .. })) {
                storage.descriptor_params.push(id);
            }
            storage.params.push((id, address, size, slot.scalar_width));
        }
        MirStorageBase::Local(id) => {
            if matches!(slot.init, Some(MirStorageInit::Descriptor { .. })) {
                storage.descriptor_locals.push(id);
            }
            storage.locals.push((id, address, size, slot.scalar_width));
        }
        MirStorageBase::Spill(id) => storage.spills.push((id, address, size)),
        MirStorageBase::ParamAbiOnly(_)
        | MirStorageBase::LocalAlias { .. }
        | MirStorageBase::Absolute(_)
        | MirStorageBase::Global(_)
        | MirStorageBase::Static(_) => {}
    }
}

fn find_materialize_slot<T: Copy + PartialEq>(
    slots: &[(T, u16, u16, Option<MirWidth>)],
    id: T,
    offset: u16,
) -> Option<u16> {
    slots.iter().find_map(|(candidate, address, size, _)| {
        (*candidate == id && offset < *size).then_some(address.saturating_add(offset))
    })
}

fn find_spill_slot<T: Copy + PartialEq>(
    slots: &[(T, u16, u16)],
    id: T,
    offset: u16,
) -> Option<u16> {
    slots.iter().find_map(|(candidate, address, size)| {
        (*candidate == id && offset < *size).then_some(address.saturating_add(offset))
    })
}

fn storage_slot_size(slot: &MirStorageSlot) -> u16 {
    slot.init.as_ref().map_or(slot.storage_size, |init| {
        storage_init_object_size(init, slot.storage_size)
    })
}

fn storage_init_object_size(init: &MirStorageInit, storage_size: u16) -> u16 {
    match init {
        MirStorageInit::Bytes {
            image, zero_fill, ..
        } => (image.bytes.len() as u16)
            .saturating_add(*zero_fill)
            .max(storage_size),
        MirStorageInit::ZeroFill { bytes, .. } => (*bytes).max(storage_size),
        MirStorageInit::Descriptor {
            backing,
            descriptor_size,
            ..
        } => (backing.image.bytes.len() as u16)
            .saturating_add(backing.zero_fill)
            .saturating_add(*descriptor_size)
            .max(storage_size),
        MirStorageInit::RoutineAddress {
            descriptor_size, ..
        } => (*descriptor_size).max(storage_size),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::ir::{
        MirBlock, MirBlockId, MirEffects, MirFrame, MirRoutine, MirRoutineAbi, MirStorageClass,
        MirStorageId, MirTerminator,
    };

    #[test]
    fn address_only_slots_reserve_their_full_size_and_bound_aliases() {
        let real = MirStorageSlot {
            purpose: crate::mir6502::ir::MirStoragePurpose::Storage,
            id: MirStorageId(0),
            name: Some("real".to_string()),
            storage: MirStorageClass::Scalar,
            storage_size: 6,
            scalar_width: None,
            base: MirStorageBase::Local(LocalId(0)),
            offset: 0,
            mutable: true,
            init: None,
        };
        let tail = MirStorageSlot {
            purpose: crate::mir6502::ir::MirStoragePurpose::Storage,
            id: MirStorageId(4),
            name: Some("tail".to_string()),
            storage: MirStorageClass::Scalar,
            storage_size: 1,
            scalar_width: Some(MirWidth::Byte),
            base: MirStorageBase::Local(LocalId(4)),
            offset: 0,
            mutable: true,
            init: None,
        };
        let record = MirStorageSlot {
            purpose: crate::mir6502::ir::MirStoragePurpose::Storage,
            id: MirStorageId(1),
            name: Some("record".to_string()),
            storage: MirStorageClass::Record,
            storage_size: 4,
            scalar_width: None,
            base: MirStorageBase::Local(LocalId(1)),
            offset: 0,
            mutable: true,
            init: Some(MirStorageInit::ZeroFill {
                bytes: 4,
                mutable: true,
                section: "local".to_string(),
            }),
        };
        let array = MirStorageSlot {
            purpose: crate::mir6502::ir::MirStoragePurpose::Storage,
            id: MirStorageId(2),
            name: Some("array".to_string()),
            storage: MirStorageClass::Array,
            storage_size: 3,
            scalar_width: None,
            base: MirStorageBase::Local(LocalId(2)),
            offset: 0,
            mutable: true,
            init: Some(MirStorageInit::Bytes {
                image: crate::mir6502::MirDataImage {
                    bytes: vec![1, 2],
                    relocations: Vec::new(),
                },
                zero_fill: 1,
                mutable: true,
                section: "local".to_string(),
            }),
        };
        let word = MirStorageSlot {
            purpose: crate::mir6502::ir::MirStoragePurpose::Storage,
            id: MirStorageId(3),
            name: Some("word".to_string()),
            storage: MirStorageClass::Scalar,
            storage_size: 2,
            scalar_width: Some(MirWidth::Word),
            base: MirStorageBase::Local(LocalId(3)),
            offset: 0,
            mutable: true,
            init: None,
        };
        let high_word_alias = MirStorageSlot {
            purpose: crate::mir6502::ir::MirStoragePurpose::Storage,
            id: MirStorageId(5),
            name: Some("high_word".to_string()),
            storage: MirStorageClass::Scalar,
            storage_size: 2,
            scalar_width: Some(MirWidth::Word),
            base: MirStorageBase::LocalAlias {
                id: LocalId(5),
                target: LocalId(0),
            },
            offset: 4,
            mutable: true,
            init: None,
        };
        let program = MirProgram {
            statics: Vec::new(),
            globals: Vec::new(),
            routines: vec![MirRoutine {
                direct_result_abi: None,
                scalar_signature: None,
                inline: Default::default(),
                id: RoutineId(0),
                name: "Main".to_string(),
                abi: MirRoutineAbi::Action,
                frame: MirFrame {
                    locals: vec![real, record, array, word, tail, high_word_alias],
                    ..MirFrame::default()
                },
                temps: Vec::new(),
                blocks: vec![MirBlock {
                    id: MirBlockId(0),
                    label: "entry".to_string(),
                    params: Vec::new(),
                    ops: Vec::new(),
                    terminator: MirTerminator::Return,
                }],
                effects: MirEffects::default(),
            }],
            machine_blocks: Vec::new(),
            runtime_helpers: Vec::new(),
        };

        crate::mir6502::verify_program(&program, crate::mir6502::MirPhase::PreMaterialization)
            .expect("address-only local storage is verifier-clean");
        let layout = MaterializeLayout::new(&program, 0x2000);
        let session = crate::mir6502::trace::Mir6502Trace::new(crate::mir6502::trace::TraceOptions {
            core_layout_census: true,
            ..Default::default()
        });
        let observed = layout.clone().with_census(&session.context(), "test");
        assert!(layout == observed, "diagnostics cannot change allocation equality");
        assert_eq!(observed.mem_address(RoutineId(0), &MirMem::Local { id: LocalId(0), offset: 5 }), Some(0x2005));
        assert_eq!(
            layout.mem_address(
                RoutineId(0),
                &MirMem::Local {
                    id: LocalId(0),
                    offset: 5,
                },
            ),
            Some(0x2005)
        );
        assert_eq!(
            layout.mem_address(
                RoutineId(0),
                &MirMem::Local {
                    id: LocalId(0),
                    offset: 6,
                },
            ),
            None
        );
        assert_eq!(
            layout.mem_address(
                RoutineId(0),
                &MirMem::Local {
                    id: LocalId(1),
                    offset: 0,
                },
            ),
            Some(0x2006)
        );
        assert_eq!(
            layout.mem_address(
                RoutineId(0),
                &MirMem::Local {
                    id: LocalId(2),
                    offset: 2,
                },
            ),
            Some(0x200C)
        );
        assert_eq!(
            layout.mem_address(
                RoutineId(0),
                &MirMem::Local {
                    id: LocalId(3),
                    offset: 1,
                },
            ),
            Some(0x200E)
        );
        assert_eq!(
            layout.mem_address(
                RoutineId(0),
                &MirMem::Local {
                    id: LocalId(4),
                    offset: 0,
                },
            ),
            Some(0x200F)
        );
        assert_eq!(
            layout.mem_address(
                RoutineId(0),
                &MirMem::Local {
                    id: LocalId(5),
                    offset: 1,
                },
            ),
            Some(0x2005)
        );
        assert!(layout.is_byte_scalar_storage(
            RoutineId(0),
            &MirMem::Local {
                id: LocalId(4),
                offset: 0,
            }
        ));
        assert!(!layout.is_byte_scalar_storage(
            RoutineId(0),
            &MirMem::Local {
                id: LocalId(0),
                offset: 0,
            }
        ));
    }
}
