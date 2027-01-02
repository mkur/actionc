use std::collections::BTreeSet;

use crate::asm6502::InlineAsmRelocationKind;
use crate::nir::{LocalId, ParamId, SymbolId};
use crate::source::Span;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirPhase {
    PreMaterialization,
    PostHome,
    PostMaterialization,
    PreEmission,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RoutineId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MirBlockId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MirTempId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MirSpillId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MirZpSlot(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MirFixedZpSlot(pub u8);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MirLabel(pub String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirProgram {
    pub statics: Vec<MirStatic>,
    pub globals: Vec<MirGlobal>,
    pub routines: Vec<MirRoutine>,
    pub machine_blocks: Vec<MirMachineBlock>,
    pub runtime_helpers: Vec<MirRuntimeHelperDecl>,
}

impl MirProgram {
    pub(super) fn load_file_len(&self, primary: usize) -> usize {
        crate::codegen::load_file_len(primary) + self.globals.iter().filter_map(|g| match &g.init {
            Some(MirGlobalInit::Placed { image, .. }) => Some(4 + image.bytes.len()),
            _ => None,
        }).sum::<usize>()
    }

    /// Fixed source storage can outlive any single activation.
    pub(super) fn declared_zero_page(&self) -> BTreeSet<u8> {
        let mut bytes = BTreeSet::new();
        for global in &self.globals {
            if let MirGlobalBacking::Absolute(start) = global.backing {
                bytes.extend(absolute_zero_page_bytes(start, u32::from(global.storage_size)));
            }
        }
        for routine in &self.routines {
            bytes.extend(routine.frame.fixed_locals.iter().flat_map(MirFixedLocal::zero_page_bytes));
            for slot in routine.frame.params.iter().chain(&routine.frame.locals) {
                if let MirStorageBase::Absolute(start) = slot.base {
                    bytes.extend(absolute_zero_page_bytes(
                        start.wrapping_add(slot.offset),
                        u32::from(slot.storage_size),
                    ));
                }
            }
        }
        bytes
    }
}

pub(super) fn absolute_zero_page_bytes(start: u16, size: u32) -> impl Iterator<Item = u8> {
    const ZERO_PAGE_END: u32 = 0x100;
    const ADDRESS_SPACE_END: u32 = 0x1_0000;
    let start = u32::from(start);
    let end = start + size.min(ADDRESS_SPACE_END);
    (start..end.min(ZERO_PAGE_END))
        .chain(0..end.saturating_sub(ADDRESS_SPACE_END).min(ZERO_PAGE_END))
        .map(|byte| byte as u8)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirStatic {
    pub id: SymbolId,
    pub name: String,
    pub ty: String,
    pub image: MirDataImage,
    pub display: String,
    pub alignment: u16,
    pub mutable: bool,
    pub section: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MirDataImage {
    pub bytes: Vec<u8>,
    pub relocations: Vec<MirDataRelocation>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirDataRelocation {
    pub offset: u16,
    pub kind: MirDataRelocationKind,
    pub target: MirDataRelocationTarget,
    pub addend: i32,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirDataRelocationKind {
    Low8,
    High8,
    Word16,
}

impl MirDataRelocationKind {
    pub fn width(self) -> u16 {
        match self {
            Self::Low8 | Self::High8 => 1,
            Self::Word16 => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirDataRelocationTarget {
    Static(SymbolId),
    Global(SymbolId),
    Local { routine: RoutineId, id: LocalId },
    Param { routine: RoutineId, id: ParamId },
    Routine(RoutineId),
    Absolute(u16),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirGlobal {
    pub id: SymbolId,
    pub name: String,
    pub kind: String,
    pub width: Option<MirWidth>,
    pub storage_size: u16,
    pub backing: MirGlobalBacking,
    pub init: Option<MirGlobalInit>,
}

impl MirGlobal {
    /// Bytes accessible from the logical address, after any descriptor backing.
    pub(super) fn logical_size(&self, object_size: u16) -> u16 {
        match &self.init {
            Some(MirGlobalInit::Descriptor { descriptor_size, .. }
                | MirGlobalInit::RoutineAddress { descriptor_size, .. }) => *descriptor_size,
            _ => object_size,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirArrayGlobalFact {
    pub elem_size: u16,
    pub length: Option<u16>,
    pub pointer_backed: bool,
    pub address_initializer: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirGlobalBacking {
    Ordinary { offset: u16 },
    Absolute(u16),
    Alias { target: SymbolId, offset: u16 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirGlobalInit {
    /// Element bytes have an independent XEX address. A base cell, when
    /// needed, is still part of the ordinary primary segment.
    Placed { address: u16, image: MirDataImage, descriptor: bool },
    Bytes {
        image: MirDataImage,
        zero_fill: u16,
        mutable: bool,
        section: String,
        array: Option<MirArrayGlobalFact>,
    },
    Descriptor {
        backing: MirDataBacking,
        descriptor_size: u16,
        size_word: Option<u16>,
        mutable: bool,
        section: String,
    },
    ZeroFill {
        bytes: u16,
        mutable: bool,
        section: String,
        array: Option<MirArrayGlobalFact>,
    },
    ProgramEndWord {
        mutable: bool,
        section: String,
    },
    RoutineAddress {
        routine: RoutineId,
        descriptor_size: u16,
        size_word: Option<u16>,
        mutable: bool,
        section: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirDataBacking {
    pub owner: SymbolId,
    pub image: MirDataImage,
    pub zero_fill: u16,
    pub section: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirRuntimeHelperDecl {
    pub helper: MirRuntimeHelper,
    pub target: MirRuntimeHelperTarget,
    pub abi: MirCallAbi,
    pub additional_results: Vec<MirHelperResult>,
    pub effects: MirEffects,
    /// Evidence attached only by the runtime resolver for a supported default.
    pub(crate) binding: Option<std::sync::Arc<MirRuntimeImplementation>>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct MirRuntimeImplementation {
    pub helper: Option<MirRuntimeHelper>,
    pub adjacent_entries: Vec<(RoutineId, RoutineId)>,
    pub target: MirRuntimeHelperTarget,
    pub routines: Vec<MirRoutine>,
    pub machines: Vec<MirMachineBlock>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirHelperResult {
    pub home: MirResultHome,
    pub width: MirWidth,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirMachineBlock {
    pub id: MirMachineBlockId,
    /// Debug location, absent for compiler-generated machine code.
    pub source_span: Option<Span>,
    pub items: Vec<MirMachineItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirMachineItem {
    Byte(u8),
    Word(u16),
    StringLiteral(String),
    CharLiteral(char),
    Name(String),
    AddressExpr {
        selector: Option<MirMachineByteSelector>,
        explicit_address: bool,
        atom: MirMachineAtom,
        offset: i32,
        text: String,
    },
    AddressByte {
        high: bool,
        name: String,
    },
    Relocation {
        kind: InlineAsmRelocationKind,
        target: MirInlineAsmTarget,
        addend: i32,
        requires_zero_page: bool,
        /// Typed operand use for literals, local offsets and opaque symbolic references.
        /// A linked system routine lowered to an address loses its symbolic identity.
        symbol_use: Option<crate::foreign::ForeignSymbolUse>,
        span: Span,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirInlineAsmTarget {
    Memory(MirMem),
    Routine(RoutineId),
    Absolute(u16),
    InlineOffset(u16),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirMachineAtom {
    Number(u16),
    Name(String),
    Current,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirMachineByteSelector {
    Low,
    High,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirRuntimeHelperTarget {
    KnownAbsolute(u16),
    Routine(RoutineId),
    Deferred,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirRoutine {
    pub inline: crate::routine_options::InlineHint,
    /// Integer-only logical scalar signature from verified NIR. Pointer,
    /// aggregate, variadic and compiler-owned machine entries have no such facts.
    pub scalar_signature: Option<MirScalarSignature>,
    /// Declared direct result from verified NIR, independent of parameter types.
    /// None is Unknown; a typed declaration alone does not prove a definition.
    pub direct_result_abi: Option<MirDirectResultAbi>,
    pub id: RoutineId,
    pub name: String,
    pub abi: MirRoutineAbi,
    pub frame: MirFrame,
    pub temps: Vec<MirTemp>,
    pub blocks: Vec<MirBlock>,
    pub effects: MirEffects,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirScalarSignature {
    /// One entry per logical source parameter, including both LONG word lanes.
    pub params: Vec<Vec<MirWidth>>,
    pub result: Vec<MirWidth>,
}

/// Logical integer ABI extent, independent of a byte/word machine transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirAbiIntegerWidth { Byte, Word, Long }

impl MirAbiIntegerWidth {
    pub const fn bytes(self) -> u16 {
        match self { Self::Byte => 1, Self::Word => 2, Self::Long => 4 }
    }

    pub const fn transfers(self) -> &'static [MirWidth] {
        match self {
            Self::Byte => &[MirWidth::Byte],
            Self::Word => &[MirWidth::Word],
            Self::Long => &[MirWidth::Word, MirWidth::Word],
        }
    }

    pub const fn machine_width(self) -> Option<MirWidth> {
        match self { Self::Byte => Some(MirWidth::Byte), Self::Word => Some(MirWidth::Word), Self::Long => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirDirectResultAbi {
    Void,
    Scalar(MirAbiIntegerWidth),
    Pointer,
}

impl MirDirectResultAbi {
    pub const fn width(self) -> Option<MirAbiIntegerWidth> {
        match self {
            Self::Void => None,
            Self::Scalar(width) => Some(width),
            Self::Pointer => Some(MirAbiIntegerWidth::Word),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirRoutineAbi {
    /// Ordinary Action ABI entry whose private parameter storage is not part of
    /// an externally observable routine boundary.
    Action,
    /// Ordinary Action ABI plus the stable executable-entry designation.
    ProgramEntry,
    /// Program entry whose physical Action ABI boundary also remains
    /// observable, for example because it was declared at `=*`.
    ProgramEntryObservable,
    /// Action ABI entry whose physical parameter storage remains observable,
    /// for example a system-address or current-location routine.
    ActionObservable,
    /// A signature-only interface that the selected runtime must resolve.
    ExternalInterface,
}

/// Verified direct-argument representation; a pointer is not an arbitrary word
/// or a by-value aggregate. This describes ABI lanes, not source storage class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirDirectParamAbi {
    Scalar(MirAbiIntegerWidth),
    Pointer,
}

impl MirDirectParamAbi {
    pub const fn width(self) -> MirAbiIntegerWidth {
        match self {
            Self::Scalar(width) => width,
            Self::Pointer => MirAbiIntegerWidth::Word,
        }
    }
}

/// Original indexed operand identity and any explicit base pages to
/// recheck after placement. An absent binding supplies no permission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MirIndexedBase {
    pub owner: RoutineId,
    pub storage: MirStorageId,
    pub base: MirStorageBase,
    pub pages: Vec<u16>,
    pub exposed: bool,
}

/// One verified unsigned byte displacement. The original producers identify
/// the proof. Only a unique surviving capture and store may consume it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MirIndirectByteStore {
    pub owner: RoutineId,
    pub block: MirBlockId,
    pub original_op: usize,
    pub base_def: crate::nir::TempId,
    pub index_def: crate::nir::TempId,
    pub base: MirMem,
    pub index: MirMem,
    pub pages: Vec<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MirFrame {
    pub(crate) indirect_byte_stores: Vec<MirIndirectByteStore>,
    pub(crate) indexed_bases: Vec<MirIndexedBase>,
    pub(crate) row_reads: Vec<super::row_address::Read>,
    pub block_reviews: std::collections::BTreeMap<MirMachineBlockId, crate::callee6502::block::Review>,
    /// Optional reviewed caller obligation. Validate against the current body
    /// and ABI before using it in source-home selection or verification.
    pub abi_inputs_only_review: Option<u64>,
    pub contains_source_asm: bool,
    pub callee_review: Option<crate::callee6502::Review<SymbolId>>,
    /// Complete non-variadic integer or pointer parameter ABI from
    /// verified NIR, independent of result support. None is an unknown contract.
    /// This is distinct from the integer-only logical scalar_signature.
    pub direct_parameter_abi: Option<Vec<MirDirectParamAbi>>,
    pub params: Vec<MirStorageSlot>,
    /// None retains legacy parameter placement. Some is the sole placement
    /// authority for every parameter, including parameters with no memory home.
    pub parameter_homes: Option<Vec<MirParamBinding>>,
    /// Revalidated terminal consumption; no pre-expansion instruction index.
    pub parameter_handoff: Option<MirParamHandoff>,
    /// Parameter/offset and physical byte. Every consumer rechecks the lifetime.
    pub shared_fixed_parameter_lanes: BTreeSet<(MirMem, MirFixedZpSlot)>,
    pub locals: Vec<MirStorageSlot>,
    /// Complete bindings for ordinary Local declarations. None retains legacy
    /// layout; locals never acquire ABI capture or register-only residence.
    pub local_homes: Option<Vec<MirLocalBinding>>,
    pub spills: Vec<MirSpillId>,
    pub virtual_zero_page: Vec<MirZpSlot>,
    pub fixed_zero_page: Vec<MirFixedZpSlot>,
    /// Source-declared absolute locals that lower directly to numeric operands.
    pub fixed_locals: Vec<MirFixedLocal>,
    pub zero_page_allocations: Vec<MirZpAllocation>,
    /// Physical bytes first reserved by source-home placement. Pre-existing
    /// fixed and runtime reservations remain exclusive.
    pub named_zp_reservations: Vec<MirFixedZpSlot>,
    /// Virtual slots created for private byte spills after core coloring.
    pub spill_zp_slots: Vec<MirZpSlot>,
}

/// A source declaration keeps its original identity when copied into an inline caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirFixedLocal {
    pub owner: RoutineId,
    pub local: LocalId,
    pub address: u16,
    pub bytes: u32,
    pub plain_scalar: bool,
}

impl MirFixedLocal {
    pub(super) fn zero_page_bytes(&self) -> impl Iterator<Item = u8> {
        absolute_zero_page_bytes(self.address, self.bytes)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirParamHandoff {
    pub target: RoutineId,
    pub argument_bytes: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirParamBinding {
    pub param: ParamId,
    pub home: MirParamHome,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirLocalBinding {
    pub local: LocalId,
    pub home: MirLocalHome,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirLocalHome {
    Inline,
    ZeroPage(MirFixedZpSlot),
    /// Initialized on program entry and reserved across all routine activations.
    PersistentZeroPage(MirFixedZpSlot),
}

impl MirLocalHome {
    pub(crate) fn slot(&self) -> Option<MirFixedZpSlot> {
        match self {
            Self::Inline => None,
            Self::ZeroPage(slot) | Self::PersistentZeroPage(slot) => Some(*slot),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirParamHome {
    Inline,
    Registers(Vec<MirReg>),
    /// One working location per byte in low/high order. Register lanes have no
    /// address; only adjacent memory lanes can form a resident pointer pair.
    Lanes(Vec<MirParamLane>),
    /// Complete adjacent bytes, with width supplied by the parameter declaration.
    ZeroPage(MirFixedZpSlot),
    Absent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirParamLane {
    Reg(MirReg),
    ZeroPage(MirFixedZpSlot),
}

impl MirParamHome {
    pub(crate) fn lanes(&self, width: u16) -> Option<Vec<MirParamLane>> {
        if !(1..=2).contains(&width) { return None; }
        let lanes = match self {
            Self::Registers(regs) => regs.iter().copied().map(MirParamLane::Reg).collect(),
            Self::ZeroPage(start) => (0..width).map(|offset|
                start.0.checked_add(offset as u8).map(|b| MirParamLane::ZeroPage(MirFixedZpSlot(b)))
            ).collect::<Option<Vec<_>>>()?,
            Self::Lanes(lanes) => lanes.clone(),
            Self::Inline | Self::Absent => return None,
        };
        (lanes.len() == usize::from(width)).then_some(lanes)
    }
}

/// Compiler-managed contiguous ZP storage available for an SArgs destination.
pub(super) const SARGS_HOME_POOL: std::ops::RangeInclusive<u8> = 0xe0..=0xef;

impl MirFrame {
    pub(super) fn reserve_named_lane(&mut self, slot: MirFixedZpSlot) {
        if !self.fixed_zero_page.contains(&slot) {
            self.fixed_zero_page.push(slot);
            self.named_zp_reservations.push(slot);
        }
    }

    pub(super) fn abi_parameter_bytes(&self) -> Option<u16> {
        self.params.iter().try_fold(0u16, |n, p| n.checked_add(p.abi_byte_width()?))
    }

    /// The descriptor carries one address and copies the entire ABI byte stream.
    pub(super) fn sargs_layout_valid(&self) -> bool {
        let Some(bindings) = &self.parameter_homes else { return true };
        if bindings.len() != self.params.len() { return false; }
        let mut next = None;
        for slot in &self.params {
            let MirStorageBase::Param(id) = slot.base else { return false };
            let Some(MirParamHome::ZeroPage(start)) = self.parameter_home(id) else { return false };
            if !SARGS_HOME_POOL.contains(&start.0)
                || next.is_some_and(|n| n != u16::from(start.0))
                || !(1..=2).contains(&slot.storage_size)
            {
                return false;
            }
            next = u16::from(start.0).checked_add(slot.storage_size);
            if next.is_none_or(|end| end > u16::from(*SARGS_HOME_POOL.end()) + 1) { return false; }
        }
        next.is_some()
    }

    pub fn local_home(&self, id: LocalId) -> Option<&MirLocalHome> {
        self.local_homes.as_ref()?.iter().find(|b| b.local == id).map(|b| &b.home)
    }

    pub(crate) fn inline_local(&self, id: LocalId) -> bool {
        if self.local_homes.is_some() {
            matches!(self.local_home(id), Some(MirLocalHome::Inline))
        } else {
            self.locals.iter().any(|s| s.base == MirStorageBase::Local(id))
        }
    }

    pub(crate) fn has_object_binding(&self, mem: &MirMem) -> bool {
        match mem {
            MirMem::Param { .. } => self.parameter_homes.is_some(),
            MirMem::Local { .. } => self.local_homes.is_some(),
            _ => false,
        }
    }

    /// Authoritative physical lane for a logical source-object byte. Ordinary
    /// layout remains separate; failure never invents an address for a binding.
    pub(crate) fn object_lane(&self, mem: &MirMem, delta: u16) -> Option<MirParamLane> {
        match mem {
            MirMem::Param { id, offset } => self.parameter_lane(*id, offset.checked_add(delta)?),
            MirMem::Local { id, offset } => {
                let byte = offset.checked_add(delta)?;
                let slot = self.locals.iter().find(|s| s.base == MirStorageBase::Local(*id))?;
                if byte >= slot.storage_size { return None; }
                let start = self.local_home(*id)?.slot()?;
                Some(MirParamLane::ZeroPage(MirFixedZpSlot(start.0.checked_add(u8::try_from(byte).ok()?)?)))
            }
            _ => None,
        }
    }

    pub(crate) fn object_pointer_pair(&self, mem: &MirMem) -> Option<MirFixedZpSlot> {
        match (self.object_lane(mem, 0)?, self.object_lane(mem, 1)?) {
            (MirParamLane::ZeroPage(lo), MirParamLane::ZeroPage(hi)) if lo.0.checked_add(1) == Some(hi.0) => Some(lo),
            _ => None,
        }
    }

    pub(crate) fn resident_bytes(&self) -> Vec<(MirMem, MirFixedZpSlot)> {
        self.params.iter().chain(&self.locals).filter(|s| match s.base {
            MirStorageBase::Param(id) => self.parameter_home(id).is_some_and(|h| matches!(h, MirParamHome::ZeroPage(_) | MirParamHome::Lanes(_))),
            MirStorageBase::Local(id) => self.local_home(id).and_then(MirLocalHome::slot).is_some(),
            _ => false,
        }).flat_map(|s| (0..s.storage_size).filter_map(|offset| {
            let mem = match s.base {
                MirStorageBase::Param(id) => MirMem::Param { id, offset },
                MirStorageBase::Local(id) => MirMem::Local { id, offset },
                _ => return None,
            };
            match self.object_lane(&mem, 0)? {
                MirParamLane::ZeroPage(slot) => Some((mem, slot)),
                _ => None,
            }
        })).collect()
    }

    pub(crate) fn parameter_lanes(&self, id: ParamId) -> Option<Vec<MirParamLane>> {
        let width = self.params.iter().find(|s| s.base == MirStorageBase::Param(id))?.storage_size;
        self.parameter_home(id)?.lanes(width)
    }

    pub(crate) fn parameter_lane(&self, id: ParamId, offset: u16) -> Option<MirParamLane> {
        self.parameter_lanes(id)?.get(usize::from(offset)).copied()
    }

    pub(crate) fn parameter_byte_has_memory(&self, id: ParamId, offset: u16) -> bool {
        self.inline_parameter(id) || matches!(self.parameter_lane(id, offset), Some(MirParamLane::ZeroPage(_)))
    }

    pub(crate) fn parameter_pointer_pair(&self, id: ParamId) -> Option<MirFixedZpSlot> {
        let lanes = self.parameter_lanes(id)?;
        match lanes.as_slice() {
            [MirParamLane::ZeroPage(lo), MirParamLane::ZeroPage(hi)] if lo.0.checked_add(1) == Some(hi.0) => Some(*lo),
            _ => None,
        }
    }

    pub fn parameter_home(&self, id: ParamId) -> Option<&MirParamHome> {
        self.parameter_homes.as_ref()?.iter().find(|b| b.param == id).map(|b| &b.home)
    }

    pub(crate) fn inline_parameter(&self, id: ParamId) -> bool {
        if self.parameter_homes.is_some() {
            matches!(self.parameter_home(id), Some(MirParamHome::Inline))
        } else {
            self.params.iter().any(|s| s.base == MirStorageBase::Param(id))
        }
    }

    pub(crate) fn parameter_has_memory(&self, id: ParamId) -> bool {
        self.inline_parameter(id) || self.parameter_lanes(id).is_some_and(|lanes| lanes.iter().any(|l| matches!(l, MirParamLane::ZeroPage(_))))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirZpAllocation {
    pub slot: MirZpSlot,
    pub start: MirFixedZpSlot,
    pub size: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirTemp {
    pub id: MirTempId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MirStorageId(pub u32);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirStorageSlot {
    /// Verified value provenance. Storage/effect proofs are still required.
    pub purpose: MirStoragePurpose,
    pub id: MirStorageId,
    pub name: Option<String>,
    pub storage: MirStorageClass,
    /// Bytes reserved for this object. This is independent of the width of an
    /// individual 6502 transfer and may be larger than two bytes.
    pub storage_size: u16,
    /// Width of the slot when it participates in the byte/word scalar lane.
    /// Address-only objects such as inline arrays, records, and native REAL
    /// storage do not have a scalar width.
    pub scalar_width: Option<MirWidth>,
    pub base: MirStorageBase,
    pub offset: u16,
    pub mutable: bool,
    pub init: Option<MirStorageInit>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MirStoragePurpose {
    #[default]
    Storage,
    Own,
    ArgumentCapture,
    PatternBinding,
    AggregateCapture,
}

impl MirStorageSlot {
    /// The declared view starts at the descriptor when the allocation includes backing data.
    pub(super) fn logical_size(&self, object_size: u16) -> u16 {
        match &self.init {
            Some(MirStorageInit::Descriptor { descriptor_size, .. }
                | MirStorageInit::RoutineAddress { descriptor_size, .. }) => *descriptor_size,
            _ => object_size,
        }
    }

    pub(super) fn is_deferred_array(&self) -> bool {
        self.storage == MirStorageClass::Array && match &self.init {
            Some(MirStorageInit::ZeroFill { .. }) => true,
            Some(MirStorageInit::Bytes { image, zero_fill, .. }) => {
                image.bytes.is_empty() && *zero_fill > 0 && self.storage_size.max(*zero_fill) > 0x0100
            }
            _ => false,
        }
    }

    /// Scalar ABI extent. A four-byte scalar is legalized into two word lanes;
    /// it does not require a new machine-operation width. Aggregate slots are
    /// not accepted merely because their byte extent happens to be four.
    pub(crate) fn abi_byte_width(&self) -> Option<u16> {
        match self.scalar_width {
            Some(MirWidth::Byte) => Some(1),
            Some(MirWidth::Word) => Some(2),
            None if self.storage == MirStorageClass::Scalar && self.storage_size == 4 => Some(4),
            None => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MirStorageClass {
    Scalar,
    Array,
    Record,
    Type,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirStorageInit {
    Bytes {
        image: MirDataImage,
        zero_fill: u16,
        mutable: bool,
        section: String,
    },
    Descriptor {
        backing: MirStorageBacking,
        descriptor_size: u16,
        size_word: Option<u16>,
        mutable: bool,
        section: String,
    },
    RoutineAddress {
        routine: RoutineId,
        descriptor_size: u16,
        size_word: Option<u16>,
        mutable: bool,
        section: String,
    },
    ZeroFill {
        bytes: u16,
        mutable: bool,
        section: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirStorageBacking {
    pub image: MirDataImage,
    pub zero_fill: u16,
    pub section: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirStorageBase {
    Param(ParamId),
    /// Parameter metadata retained for ABI placement and signature reporting
    /// after its unobservable physical storage has been elided.
    ParamAbiOnly(ParamId),
    Local(LocalId),
    LocalAlias {
        id: LocalId,
        target: LocalId,
    },
    Spill(MirSpillId),
    Global(SymbolId),
    Static(SymbolId),
    Absolute(u16),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirBlock {
    pub id: MirBlockId,
    pub label: String,
    pub params: Vec<MirBlockParam>,
    pub ops: Vec<MirOp>,
    pub terminator: MirTerminator,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirBlockParam {
    pub dest: MirTempId,
    pub width: MirWidth,
}

/// Only late cleanup can select Y, after proving the preceding paged
/// store left the destination's low byte unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirWordLowInput {
    Memory,
    Y,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirOp {
    LoadImm {
        dst: MirDef,
        value: u16,
        width: MirWidth,
    },
    /// Ordered byte read into A. Each execution must issue one bus read.
    ReadVolatileByte { source: MirMem },
    /// Exactly one ordered store. Source-fixed zero page always uses A.
    WriteVolatileByte { destination: MirMem, source: MirReg },
    Load {
        dst: MirDef,
        src: MirAddr,
        width: MirWidth,
    },
    Store {
        dst: MirAddr,
        src: MirValue,
        width: MirWidth,
    },
    /// Copy a complete aggregate value between two lowered addresses.
    ///
    /// This operation is valid only before MIR6502 target-copy selection.
    /// Both effective addresses are evaluated once, every source byte is read
    /// before the first destination write, and arbitrary overlap therefore has
    /// value-copy semantics.
    CopyBytes {
        destination: MirAddr,
        source: MirAddr,
        size: u16,
        destination_volatile: bool,
        source_volatile: bool,
    },
    Move {
        dst: MirDef,
        src: MirValue,
        width: MirWidth,
    },
    LeaAddr {
        dst: MirDef,
        target: MirMem,
        width: MirWidth,
    },
    Extend {
        dst: MirDef,
        src: MirValue,
        from_width: MirWidth,
        to_width: MirWidth,
        signed: bool,
    },
    Truncate {
        dst: MirDef,
        src: MirValue,
        from_width: MirWidth,
        to_width: MirWidth,
    },
    Unary {
        op: MirUnaryOp,
        dst: MirDef,
        src: MirValue,
        width: MirWidth,
    },
    Binary {
        op: MirBinaryOp,
        dst: MirDef,
        left: MirValue,
        right: MirValue,
        width: MirWidth,
        carry_in: Option<MirCarryIn>,
        carry_out: MirCarryOut,
    },
    UpdateMem {
        op: MirUpdateOp,
        mem: MirMem,
        width: MirWidth,
    },
    /// Native byte increment/decrement of an index-register carrier.
    ///
    /// This is selected only after homes and counted-loop structure are known;
    /// unlike byte `Add`/`Sub`, it preserves carry and overflow.
    UpdateReg {
        op: MirUpdateOp,
        reg: MirReg,
    },
    /// Native byte read/modify/write through an absolute base indexed by X.
    /// This is a post-home 6502 operation; X is an implicit input.
    UpdateIndexedMem {
        op: MirUpdateOp,
        base: MirMem,
    },
    /// Native byte arithmetic with A as both the left operand and result and
    /// a directly addressable byte selected through X or Y as the right
    /// operand. Absolute indexing admits addition with ignored output carry;
    /// fixed indirect indexing also admits initialized add/sub carry chains
    /// and carry-free OR/XOR.
    BinaryDirectIndexedByte {
        op: MirBinaryOp,
        source: MirByteIndexedSource,
        carry_in: Option<MirCarryIn>,
        carry_out: MirCarryOut,
    },
    AddByteToWordMem {
        low: MirWordLowInput,
        mem: MirMem,
        value: MirValue,
    },
    SubByteFromWordMem {
        mem: MirMem,
        value: MirValue,
    },
    /// Add or subtract a byte loaded through `source` from the pointer value
    /// held by `source`, writing the word result directly to `dst`.
    ///
    /// This is a post-home 6502 carry-chain operation. Selection must keep the
    /// destination word disjoint from the source pointer pair.
    OffsetPointerByIndirectByte {
        op: MirBinaryOp,
        dst: MirMem,
        source: MirAddressConsumer,
        offset: u16,
    },
    /// Post-home fusion of pointer + indirect byte + 1, modulo 65536.
    /// Reads the byte before either destination write. Source/destination
    /// must be distinct non-wrapping fixed pairs. Clobbers A/X/flags; sets Y.
    OffsetPointerByIndirectBytePlusOne {
        dst: MirMem,
        source: MirAddressConsumer,
        offset: u16,
    },
    /// Copy a word between two prepared pointer pairs.
    ///
    /// Emission reads both source bytes before either destination write, then
    /// preserves low-to-high read and write order. This keeps overlapping
    /// transfers well-defined without transient logical homes.
    CopyIndirectWord {
        source: MirAddressConsumer,
        destination: MirAddressConsumer,
        source_offset: u16,
        destination_offset: u16,
    },
    /// Copy a directly addressable word through a prepared destination pointer.
    ///
    /// Emission reads both source lanes before either destination write, uses
    /// balanced stack staging plus X, and writes the destination low lane
    /// before the high lane.
    CopyDirectWordToIndirect {
        source: MirMem,
        destination: MirAddressConsumer,
        destination_offset: u16,
    },
    /// Copy a bounded indirect byte range into consecutive fixed-ZP homes.
    ///
    /// Emission reads and stack-stages the complete source range before the
    /// first destination write, then restores the bytes into the fixed homes
    /// in source order. The stack is balanced on exit.
    CopyIndirectBytesToFixedZp {
        source: MirAddressConsumer,
        source_offset: u16,
        destinations: Vec<MirFixedZpSlot>,
    },
    /// Subtract an ordinary direct word from an absolute-backed word and store
    /// the result through a prepared pointer.
    ///
    /// The source retains its structured storage identity through rewrite
    /// validation and is resolved to its fixed address only during emission.
    /// Both source lanes and both RHS lanes are read before the first indirect
    /// destination write. Carry/borrow flows from low to high.
    AbsoluteWordSubToIndirect {
        source: MirMem,
        rhs: MirMem,
        destination: MirAddressConsumer,
        destination_offset: u16,
    },
    Compare {
        dst: MirCondDest,
        op: MirCompareOp,
        left: MirValue,
        right: MirValue,
        width: MirWidth,
        signed: bool,
    },
    /// Native byte comparison through two independently materialized pointer
    /// pairs. Both operands use the same constant Y offset.
    CompareIndirectBytes {
        dst: MirCondDest,
        op: MirCompareOp,
        left: MirAddressConsumer,
        right: MirAddressConsumer,
        offset: u16,
        signed: bool,
    },
    /// Compare two directly addressable byte bases through a shared index.
    ///
    /// Selection must prove that any byte-index displacement folded into the
    /// bases cannot wrap. X or Y is an implicit input and A is the compare
    /// accumulator.
    CompareDirectIndexedBytes {
        dst: MirCondDest,
        op: MirCompareOp,
        left: MirMem,
        right: MirMem,
        index: MirReg,
        signed: bool,
    },
    CompareIndirectWords {
        dst: MirCondDest,
        op: MirCompareOp,
        left: MirAddressConsumer,
        right: MirAddressConsumer,
        offset: u16,
        signed: bool,
    },
    /// Compare the two six-byte Atari packed-REAL operands staged in FR0
    /// ($D4..$D9) and FR1 ($E0..$E5).
    ///
    /// The operation leaves A equal to canonical Boolean 0 or 1 for `op`, so
    /// Z is set for false and clear for true. It is a target operation used
    /// when a native REAL comparison feeds a branch directly; this avoids
    /// materializing a Boolean expression for every packed byte.
    PackedRealCompare {
        op: MirCompareOp,
    },
    /// Copy one six-byte Atari packed-REAL value without exposing its lanes as
    /// six simultaneously live MIR temporaries.
    ///
    /// Emission uses a compact descending X-indexed loop for ordinary direct
    /// ranges, with a forward fallback only for a statically known leftward
    /// overlap. It stack-stages the complete source with two compact Y-indexed
    /// loops when either endpoint is indirect. When `negate` is set, emission
    /// toggles the packed sign bit only when the copied magnitude is nonzero,
    /// preserving canonical positive zero.
    PackedRealCopy {
        source: MirAddr,
        destination: MirAddr,
        source_offset: u16,
        destination_offset: u16,
        negate: bool,
    },
    Call {
        target: MirCallTarget,
        abi: MirCallAbi,
        args: Vec<MirCallArg>,
        result: Option<MirCallResult>,
        /// Further logical result lanes, defined by this call, never by a
        /// neighboring public-return-slot load in pre-materialization MIR.
        additional_results: Vec<MirCallResult>,
        effects: MirEffects,
    },
    /// One callee entry. Only the generic binding consumes inline descriptor data.
    SArgsCapture {
        generated: Option<std::sync::Arc<super::sargs::Capture>>,
        first_param: ParamId,
        byte_count: u16,
        effects: MirEffects,
    },
    RuntimeHelper {
        /// Per-invocation evidence for MulByteShiftAdd. The helper is shared by trailing shift.
        factor: Option<MirMulFactor>,
        helper: MirRuntimeHelper,
        args: Vec<MirArgHome>,
        result: Option<MirResultHome>,
        additional_results: Vec<MirHelperResult>,
        effects: MirEffects,
    },
    MaterializeAddress {
        consumer: MirAddressConsumer,
        value: MirValue,
    },
    /// Pure complete 16-bit address value, before physical carrier selection.
    /// Inputs are captured values, never implicit mutable pointer-cell reads.
    ComputeAddress {
        dst: MirDef,
        base: MirValue,
        index: Option<MirValue>,
        elem_size: u16,
        offset: u16,
    },
    /// Scales 1/2 support general word inputs. Scale 3 requires an immediate
    /// base and a byte index; it produces a complete pointer, clobbering A, Y,
    /// flags and reserved scratch $AE. It never truncates the scaled index.
    MaterializeIndexedAddress {
        consumer: MirAddressConsumer,
        base: MirValue,
        index: MirValue,
        scale: u8,
    },
    AdvanceAddress {
        consumer: MirAddressConsumer,
        index: MirValue,
        scale: u8,
    },
    LoadIndirect {
        consumer: MirAddressConsumer,
        dst: MirDef,
        offset: u16,
    },
    StoreIndirect {
        consumer: MirAddressConsumer,
        src: MirValue,
        offset: u16,
    },
    IndirectByteCompound {
        op: MirBinaryOp,
        target: MirAddressConsumer,
        source: MirAddressConsumer,
        offset: u16,
    },
    /// Add a source word to a target word through two prepared pointer pairs.
    ///
    /// Emission reads both target/source lanes before either target write,
    /// carries from low to high, stages both result lanes in reserved fixed
    /// scratch, and writes the target low lane before the high lane.
    IndirectWordCompound {
        op: MirBinaryOp,
        target: MirAddressConsumer,
        source: MirAddressConsumer,
        offset: u16,
    },
    Barrier {
        effects: MirEffects,
    },
    MachineBlock {
        id: MirMachineBlockId,
        effects: MirEffects,
    },
}

/// An emitter-ready byte operand for arithmetic with A.
///
/// This intentionally lists only the indexed addressing forms admitted by the
/// post-home selector and verifier. It is target strategy, not source memory
/// semantics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirByteIndexedSource {
    Absolute { base: MirMem, index: MirReg },
    FixedIndirectY { zp: MirFixedZpSlot },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirDef {
    VTemp(MirTempId),
    VTempByte { id: MirTempId, byte: u8 },
    Reg(MirReg),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirValue {
    ConstU8(u8),
    ConstU16(u16),
    Def(MirDef),
    Word {
        lo: Box<MirValue>,
        hi: Box<MirValue>,
    },
    StaticAddr(SymbolId),
    GlobalAddr(SymbolId),
    RoutineAddr(RoutineId),
    RoutineAddrByte {
        id: RoutineId,
        byte: u8,
    },
    StorageAddrByte {
        mem: MirMem,
        byte: u8,
    },
    PointerCell(MirMem),
}

/// Operand contract for the byte-times-three address recipe. Storage address
/// lanes are relocation constants, not reads of the storage they name.
pub(in crate::mir6502) fn byte_triple_address_inputs(base: &MirValue, index: &MirValue) -> bool {
    fn immediate_byte(value: &MirValue) -> bool {
        matches!(
            value,
            MirValue::ConstU8(_)
                | MirValue::ConstU16(0..=255)
                | MirValue::StorageAddrByte { byte: 0..=1, .. }
                | MirValue::RoutineAddrByte { byte: 0..=1, .. }
        )
    }
    fn byte(value: &MirValue) -> bool {
        immediate_byte(value)
            || matches!(
                value,
                MirValue::Def(MirDef::Reg(_) | MirDef::VTempByte { .. }) | MirValue::PointerCell(_)
            )
    }
    let immediate_base = match base {
        MirValue::ConstU8(_)
        | MirValue::ConstU16(_)
        | MirValue::StaticAddr(_)
        | MirValue::GlobalAddr(_)
        | MirValue::RoutineAddr(_) => true,
        MirValue::Word { lo, hi } => immediate_byte(lo) && immediate_byte(hi),
        _ => false,
    };
    let byte_index = match index {
        MirValue::Word { lo, hi } => {
            byte(lo) && matches!(hi.as_ref(), MirValue::ConstU8(0) | MirValue::ConstU16(0))
        }
        _ => byte(index),
    };
    immediate_base && byte_index
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum MirMem {
    Absolute(u16),
    Static { id: SymbolId, offset: u16 },
    Global { id: SymbolId, offset: u16 },
    Local { id: LocalId, offset: u16 },
    Param { id: ParamId, offset: u16 },
    Spill { id: MirSpillId, offset: u16 },
    ZeroPage(MirZpSlot),
    FixedZeroPage(MirFixedZpSlot),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirAddr {
    Direct(MirMem),
    Label(MirLabel),
    ZeroPageIndexedX {
        base: MirZpSlot,
    },
    AbsoluteIndexedX {
        base: MirMem,
    },
    AbsoluteIndexedY {
        base: MirMem,
    },
    IndirectIndexedY {
        zp: MirZpSlot,
    },
    FixedIndirectIndexedY {
        zp: MirFixedZpSlot,
    },
    ComputedIndex {
        base: MirValue,
        index: MirValue,
        elem_size: u16,
        offset: u16,
    },
    PointerCell {
        ptr: MirMem,
        offset: u16,
    },
    PointerIndex {
        ptr: MirMem,
        index: MirValue,
        elem_size: u16,
        offset: u16,
    },
    Deref {
        ptr: MirValue,
        offset: u16,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirAddressConsumer {
    IndirectIndexedY(MirPointerPair),
    /// Complete prepared base plus the explicit current Y register, modulo
    /// 65536. Byte loads and unsigned flag compares, offset zero; never reloads Y.
    LiveIndirectIndexedY(MirPointerPair),
    /// The pointer pair contains the effective address rounded down to its
    /// 256-byte page and Y contains the effective low byte. This form is used
    /// for an unscaled word index into statically addressable byte storage.
    ///
    /// Only byte offset zero is valid: incrementing Y could wrap without
    /// carrying into the prepared pointer high byte.
    PagedIndirectIndexedY(MirPointerPair),
    /// The pointer pair contains the unindexed base (with the scale carry
    /// folded into its high byte) and Y contains the scaled byte offset.
    /// This form is intentionally 6502-specific and is only valid for a
    /// scale-two indexed materialization followed by byte offsets 0 or 1.
    /// Load consumers may visit those two offsets in either order; emission
    /// adjusts Y with INY or DEY while retaining the scaled index. Store
    /// consumers remain monotone because a trailing DEY would expose flags not
    /// represented by the store operation.
    ScaledIndirectIndexedY(MirPointerPair),
}

impl MirAddressConsumer {
    pub(crate) fn pointer_pair(self) -> MirPointerPair {
        match self {
            Self::IndirectIndexedY(pair)
            | Self::PagedIndirectIndexedY(pair)
            | Self::ScaledIndirectIndexedY(pair)
            | Self::LiveIndirectIndexedY(pair) => pair,
        }
    }

    pub(crate) fn uses_live_y(self) -> bool {
        matches!(self, Self::LiveIndirectIndexedY(_))
    }

    pub(crate) fn uses_paged_y(self) -> bool {
        matches!(self, Self::PagedIndirectIndexedY(_))
    }

    pub(crate) fn uses_scaled_y(self) -> bool {
        matches!(self, Self::ScaledIndirectIndexedY(_))
    }

    pub(crate) fn preserves_index_in_y(self) -> bool {
        matches!(
            self,
            Self::PagedIndirectIndexedY(_) | Self::ScaledIndirectIndexedY(_) | Self::LiveIndirectIndexedY(_)
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirPointerPair {
    Fixed { lo: MirFixedZpSlot },
    Virtual(MirZpSlot),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirWidth {
    Byte,
    Word,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MirReg {
    A,
    X,
    Y,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirFlag {
    C,
    Z,
    N,
    V,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirUnaryOp {
    Neg,
    BitNot,
    /// All bits set iff the input sign bit is set, otherwise zero.
    SignMask,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirBinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    /// Full-range unsigned division/remainder. Div/Mod are signed word ops.
    UDiv,
    UMod,
    Lsh,
    Rsh,
    And,
    Or,
    Xor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirUpdateOp {
    Inc,
    Dec,
    /// Post-home BYTE left shift. Preserves A/X/Y/V and writes C/N/Z.
    Asl,
    /// Post-home BYTE logical right shift. Preserves A/X/Y and writes C/N/Z.
    Lsr,
    /// Post-home BYTE rotate right through incoming C. Writes C/N/Z.
    Ror,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirCompareOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirCondDest {
    Temp(MirTempId),
    Flags,
}

/// Carry input required by a 6502 arithmetic operation.
///
/// Before emission, `Add` must use `Clear` for the low lane or `FromPrevious`
/// for a carry chain. `Sub` must use `Set` for the low lane or `FromPrevious`
/// for a borrow chain. A byte `Lsh`/`Rsh` uses `FromPrevious` for a rotate
/// through carry and `None` for a plain shift. `None` is also valid for
/// operations that do not consume carry, such as logical byte operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirCarryIn {
    Clear,
    Set,
    FromPrevious,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirCarryOut {
    Ignore,
    Produce,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirCallTarget {
    Routine(RoutineId),
    Indirect {
        target: MirValue,
        width: MirWidth,
    },
    Builtin {
        name: String,
        address: Option<u16>,
    },
    Runtime {
        name: String,
        address: Option<u16>,
    },
    /// Fixed Atari OS floating-point package entry point. This is a target
    /// service, not an Action runtime helper or source-level routine.
    AtariFpp(MirAtariFppService),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MirAtariFppService {
    IntegerToFloat,
    FloatToInteger,
    Add,
    Subtract,
    Multiply,
    Divide,
}

impl MirAtariFppService {
    /// First byte of the Atari floating-point package's zero-page workspace.
    pub const WORKSPACE_START: u16 = 0x00D4;
    /// Size of the complete package-owned zero-page workspace ($D4-$FF).
    pub const WORKSPACE_SIZE: u16 = 0x002C;

    pub(super) fn call(self) -> MirOp {
        let effects = self.effects();
        let clobbers = effects.clobbers;
        MirOp::Call {
            additional_results: Vec::new(),
            target: MirCallTarget::AtariFpp(self),
            abi: MirCallAbi {
                library: None,
                additional_results: Vec::new(),
                params: Vec::new(),
                result: None,
                clobbers,
                preserves: MirRegisterSet::default(),
            },
            args: Vec::new(),
            result: None,
            effects,
        }
    }

    /// The workspace holds both implicit operands and scratch between FPP calls.
    pub(super) fn workspace() -> impl Iterator<Item = u8> {
        (Self::WORKSPACE_START..Self::WORKSPACE_START + Self::WORKSPACE_SIZE).map(|byte| byte as u8)
    }

    pub(super) fn from_canonical_call(op: &MirOp) -> Option<Self> {
        let MirOp::Call { target: MirCallTarget::AtariFpp(service), .. } = op else { return None };
        (op == &service.call()).then_some(*service)
    }

    pub const fn address(self) -> u16 {
        match self {
            Self::IntegerToFloat => 0xD9AA,
            Self::FloatToInteger => 0xD9D2,
            Self::Subtract => 0xDA60,
            Self::Add => 0xDA66,
            Self::Multiply => 0xDADB,
            Self::Divide => 0xDB28,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::IntegerToFloat => "IFP",
            Self::FloatToInteger => "FPI",
            Self::Add => "FADD",
            Self::Subtract => "FSUB",
            Self::Multiply => "FMULT",
            Self::Divide => "FDIV",
        }
    }

    /// Audited portable effects for the core Atari FPP services used by
    /// native REAL lowering.
    ///
    /// Individual entry points use smaller subsets, but the complete package
    /// workspace is the stable contract across the original Atari math pack,
    /// AltirraOS, and compatible replacement ROMs. The routines do not make
    /// nested OS calls and return with the hardware stack balanced.
    pub fn effects(self) -> MirEffects {
        let _ = self;
        let clobbers = MirRegisterSet {
            a: true,
            x: true,
            y: true,
            flags: true,
            sp: false,
        };
        let workspace = || {
            MirMemoryEffect::Regions(vec![MirMemoryRegion {
                kind: MirMemoryRegionKind::ZeroPage,
                offset: Self::WORKSPACE_START,
                size: Self::WORKSPACE_SIZE,
            }])
        };
        MirEffects {
            memory_reads: workspace(),
            memory_writes: workspace(),
            clobbers,
            stack_depth_delta: Some(0),
            may_call_os: false,
            opaque: false,
            ..MirEffects::default()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MirLibraryRoutine { SCompare, SCopy, Zero, SetBlock, MoveBlock }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ErrorVectorContract {
    Dynamic,
    InitiallyExits,
    FixedDefault,
}

#[derive(Clone, PartialEq, Eq)]
pub struct MirLibraryBinding {
    pub(crate) error_vector: ErrorVectorContract,
    pub(crate) runtime: crate::runtime::Runtime,
    pub(crate) interface: std::sync::Arc<MirRoutine>,
    pub(crate) kind: Option<MirLibraryRoutine>,
    pub(crate) sys_review: Option<crate::callee6502::sys_review::SysReview>,
    pub(crate) implementation: Option<std::sync::Arc<MirRuntimeImplementation>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirCallAbi {
    /// Resolver-owned SYS binding, retained through physical argument setup.
    pub library: Option<std::sync::Arc<MirLibraryBinding>>,
    pub params: Vec<MirArgHome>,
    pub result: Option<MirResultHome>,
    /// Declared additional ABI lanes, even when their logical values are unused.
    pub additional_results: Vec<MirHelperResult>,
    pub clobbers: MirRegisterSet,
    pub preserves: MirRegisterSet,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirArgHome {
    Reg(MirReg),
    RegisterPair {
        lo: MirReg,
        hi: MirReg,
    },
    BytePair {
        lo: Box<MirArgHome>,
        hi: Box<MirArgHome>,
    },
    ZeroPage(MirZpSlot),
    FixedZeroPage(MirFixedZpSlot),
    Absolute(u16),
    StackFrame {
        base: u16,
        offset: u16,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirCallArg {
    pub value: MirValue,
    pub width: MirWidth,
    pub home: MirArgHome,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirCallResult {
    pub dst: MirDef,
    pub width: MirWidth,
    pub home: MirResultHome,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirResultHome {
    Reg(MirReg),
    RegisterPair { lo: MirReg, hi: MirReg },
    ZeroPage(MirZpSlot),
    FixedZeroPage(MirFixedZpSlot),
    Absolute(u16),
    ReturnSlot { offset: u16 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MirMulFactor {
    pub literal: u8,
    pub count: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MirRuntimeHelper {
    Fault(crate::runtime_fault::RuntimeFault),
    Mul32,
    Div32,
    Mod32,
    UDiv32,
    UMod32,
    Lsh32,
    Rsh32,
    MulByte,
    MulByteShiftAdd { shift: u8 },
    Mul,
    Div,
    Mod,
    UDiv,
    UMod,
    DivU8,
    ModU8,
    DivU16U8,
    ModU16U8,
    DivMod,
    UDivMod,
    Lsh,
    Rsh,
    SArgs,
}

impl MirRuntimeHelper {
    pub(crate) fn is_wide(self) -> bool {
        matches!(self, Self::Mul32 | Self::Div32 | Self::Mod32 | Self::UDiv32
            | Self::UMod32 | Self::Lsh32 | Self::Rsh32)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MirMachineBlockId(pub u32);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirTerminator {
    Jump(MirEdge),
    Branch {
        cond: MirCond,
        then_edge: MirEdge,
        else_edge: MirEdge,
    },
    Return,
    Exit,
    Unreachable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirEdge {
    pub target: MirBlockId,
    pub args: Vec<MirEdgeArg>,
}

impl MirEdge {
    pub fn plain(target: MirBlockId) -> Self {
        Self {
            target,
            args: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirEdgeArg {
    pub value: MirValue,
    pub width: MirWidth,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirCond {
    Deferred,
    BoolValue(MirValue),
    FlagTest(MirFlagTest),
    AnyFlagTest([MirFlagTest; 2]),
    FusedCompare {
        producer: MirOpRef,
        flag_test: MirFlagTest,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirFlagTest {
    ZSet,
    ZClear,
    CSet,
    CClear,
    NSet,
    NClear,
    VSet,
    VClear,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MirOpRef {
    pub block: MirBlockId,
    pub op_index: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MirEffects {
    pub memory_reads: MirMemoryEffect,
    pub memory_writes: MirMemoryEffect,
    /// Machine registers and status flags whose incoming values are observed.
    ///
    /// Calls normally describe their inputs through the ABI. This field is
    /// primarily for structured inline machine code, where a block such as
    /// `STA target` consumes the incoming accumulator without changing it
    /// first.
    pub reads: MirRegisterSet,
    pub clobbers: MirRegisterSet,
    pub preserves: MirRegisterSet,
    pub stack_depth_delta: Option<i8>,
    pub may_call_os: bool,
    pub opaque: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum MirMemoryEffect {
    #[default]
    None,
    Regions(Vec<MirMemoryRegion>),
    Unknown,
    All,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirMemoryRegion {
    pub kind: MirMemoryRegionKind,
    pub offset: u16,
    pub size: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirMemoryRegionKind {
    Local(LocalId),
    Param(ParamId),
    Global(SymbolId),
    Static(SymbolId),
    AbsoluteRange,
    ZeroPage,
    Stack,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct MirRegisterSet {
    pub a: bool,
    pub x: bool,
    pub y: bool,
    pub flags: bool,
    pub sp: bool,
}
