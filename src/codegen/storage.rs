use super::*;

// Extracted from src/codegen.rs: record layouts
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct RecordLayouts {
    pub(super) by_name: HashMap<String, usize>,
    pub(super) layouts: Vec<RecordLayout>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RecordLayout {
    pub(super) size: u16,
    pub(super) fields: HashMap<String, RecordField>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RecordField {
    pub(super) offset: u16,
    /// Complete inline storage extent, including every array element.
    pub(super) size: u16,
    pub(super) record: Option<usize>,
    /// Data-pointer field width is independent of its pointee's complete extent.
    pub(super) pointee_size: Option<u16>,
    pub(super) signed: bool,
    pub(super) array: Option<RecordArrayField>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RecordArrayField {
    pub(super) length: u16,
    pub(super) stride: u16,
}

impl RecordField {
    pub(super) fn apply_to(self, mut slot: StorageSlot) -> StorageSlot {
        slot.size = self.size;
        slot.record = self.record;
        slot.pointee_size = self.pointee_size;
        slot.signed = self.signed;
        slot.array = None;
        slot
    }
}

pub(super) fn record_field_fits_indirect_y(field: RecordField) -> bool {
    field
        .offset
        .checked_add(field.size.saturating_sub(1))
        .is_some_and(|last| last <= u8::MAX as u16)
}

// Extracted from src/codegen.rs: storage slots
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct StorageSlot {
    pub(super) address: u16,
    pub(super) size: u16,
    pub(super) output_relative: bool,
    pub(super) space: AddressSpace,
    pub(super) index_offset: u16,
    pub(super) pointee_size: Option<u16>,
    pub(super) array: Option<ArrayStorage>,
    pub(super) record: Option<usize>,
    pub(super) signed: bool,
    pub(super) is_volatile: bool,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct EffectiveAddress {
    pub(super) base: StorageSlot,
    pub(super) index: StorageSlot,
    pub(super) pointer: ZeroPage,
    pub(super) element_size: u16,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum EffectiveAddressStoreSource {
    Constant(u16),
    Slot(StorageSlot),
    ArrayValue(StorageSlot),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct StorageLayout {
    pub(super) symbols: HashMap<String, StorageSlot>,
    pub(super) machine_caret_values: HashMap<String, u16>,
    pub(super) machine_symbol_addresses: HashMap<String, MachineSymbolAddress>,
    // Sized arrays may retain a physical descriptor for compatibility while
    // modern code addresses their immutable semantic backing directly.
    pub(super) fixed_array_base_targets: Vec<(StorageSlot, MachineSymbolAddress)>,
    // Large fixed-address arrays have a physical compatibility descriptor in
    // output storage, but their source-level address value is the fixed base.
    pub(super) absolute_array_value_addresses: HashMap<String, u16>,
    pub(super) next_address: u16,
    pub(super) storage_size: u16,
    pub(super) initializers: Vec<StorageInit>,
    pub(super) array_backings: Vec<ArrayBacking>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum StorageInit {
    Byte(u8),
    LabelWord(String),
    Relocation {
        kind: StorageRelocationKind,
        target: StorageRelocationTarget,
        addend: i32,
        span: Span,
    },
    Skip(SkippedRange),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ClassicStaticInitializer {
    pub(super) initialized_extent: u16,
    pub(super) initializers: Vec<StorageInit>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct ClassicStaticInitializerFacts {
    pub(super) placed: Vec<(String, u16, Vec<StorageInit>)>,
    by_span: BTreeMap<(usize, usize), ClassicStaticInitializer>,
    // Typed projection marks named shaped arrays whose base is mutable.
    mutable_arrays: HashSet<String>,
}

impl ClassicStaticInitializerFacts {
    pub(super) fn mutable_array(&mut self, name: &str) {
        self.mutable_arrays.insert(normalize_name(name));
    }

    fn needs_mutable_descriptor(&self, entry: &DeclEntry) -> bool {
        self.mutable_arrays.contains(&normalize_name(&entry.name))
    }

    pub(super) fn insert(&mut self, span: Span, initializer: ClassicStaticInitializer) {
        self.by_span.insert((span.start, span.end), initializer);
    }

    pub(super) fn get(&self, entry: &DeclEntry) -> Option<&ClassicStaticInitializer> {
        self.by_span.get(&(entry.span.start, entry.span.end))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StorageRelocationKind {
    Low8,
    High8,
    Word16,
}

impl StorageRelocationKind {
    pub(super) fn width(self) -> u16 {
        match self {
            Self::Low8 | Self::High8 => 1,
            Self::Word16 => 2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum StorageRelocationTarget {
    Name(String),
    Absolute(u16),
    OutputRelative(u16),
    Label(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ArrayBacking {
    pub(super) label: String,
    pub(super) size: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum MachineSymbolAddress {
    Absolute(u16),
    OutputRelative(u16),
    Label(String),
}

// Extracted from src/codegen.rs: array address spaces
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ArrayStorage {
    Inline,
    Pointer,
    Descriptor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AddressSpace {
    Absolute,
    AbsoluteX,
    ZeroPage,
    IndirectIndexedY,
}

impl From<AddressSpace> for CodegenAddressSpace {
    fn from(value: AddressSpace) -> Self {
        match value {
            AddressSpace::Absolute => Self::Absolute,
            AddressSpace::AbsoluteX => Self::AbsoluteX,
            AddressSpace::ZeroPage => Self::ZeroPage,
            AddressSpace::IndirectIndexedY => Self::IndirectIndexedY,
        }
    }
}

impl From<ArrayStorage> for CodegenArrayStorage {
    fn from(value: ArrayStorage) -> Self {
        match value {
            ArrayStorage::Inline => Self::Inline,
            ArrayStorage::Pointer => Self::Pointer,
            ArrayStorage::Descriptor => Self::Descriptor,
        }
    }
}

pub(super) fn codegen_storage_symbol(
    name: String,
    scope: CodegenSymbolScope,
    kind: CodegenSymbolKind,
    slot: StorageSlot,
) -> CodegenStorageSymbol {
    CodegenStorageSymbol {
        name,
        scope,
        kind,
        address: slot.address,
        size: slot.size,
        address_space: slot.space.into(),
        pointee_size: slot.pointee_size,
        array: slot.array.map(Into::into),
        signed: slot.signed,
    }
}

impl RecordLayouts {
    /// Combine independently projected application/runtime layouts. Field record
    /// references are local IDs and must move with their owning layout table.
    pub(super) fn extend(&mut self, other: Self) {
        let base = self.layouts.len();
        for (name, id) in other.by_name {
            self.by_name.insert(name, base + id);
        }
        self.layouts.extend(other.layouts.into_iter().map(|mut layout| {
            for field in layout.fields.values_mut() {
                field.record = field.record.map(|id| base + id);
            }
            layout
        }));
    }

    pub(super) fn get(&self, name: &str) -> Option<(usize, &RecordLayout)> {
        let id = *self.by_name.get(&normalize_name(name))?;
        Some((id, &self.layouts[id]))
    }

    pub(super) fn field(&self, record: usize, field: &str) -> Option<RecordField> {
        self.layouts
            .get(record)?
            .fields
            .get(&normalize_name(field))
            .copied()
    }
}

impl StorageLayout {
    pub(super) fn empty(storage_base: u16) -> Self {
        Self {
            symbols: HashMap::new(),
            machine_caret_values: HashMap::new(),
            machine_symbol_addresses: HashMap::new(),
            fixed_array_base_targets: Vec::new(),
            absolute_array_value_addresses: HashMap::new(),
            next_address: storage_base,
            storage_size: 0,
            initializers: Vec::new(),
            array_backings: Vec::new(),
        }
    }

    pub(super) fn codegen_storage_symbols(&self) -> Vec<CodegenStorageSymbol> {
        let mut symbols = self
            .symbols
            .iter()
            .map(|(name, slot)| {
                codegen_storage_symbol(
                    name.clone(),
                    CodegenSymbolScope::Global,
                    CodegenSymbolKind::Storage,
                    *slot,
                )
            })
            .collect::<Vec<_>>();
        symbols.sort_by(|left, right| left.name.cmp(&right.name));
        symbols
    }

    pub(super) fn from_program(
        program: &Program,
        storage_base: u16,
        compatible: bool,
        record_layouts: &RecordLayouts,
        numeric_defines: &HashMap<String, u16>,
        static_initializers: &ClassicStaticInitializerFacts,
    ) -> Self {
        let mut layout = Self::empty(storage_base);

        for module in &program.modules {
            for item in &module.items {
                if let Item::Declaration(Decl::Var(decl)) = item {
                    layout.add_var_decl_with_static_initializers(
                        decl,
                        compatible,
                        compatible,
                        record_layouts,
                        numeric_defines,
                        static_initializers,
                    );
                }
            }
        }

        layout
    }

    pub(super) fn add_var_decl_with_static_initializers(
        &mut self,
        decl: &VarDecl,
        compatible: bool,
        output_relative: bool,
        record_layouts: &RecordLayouts,
        numeric_defines: &HashMap<String, u16>,
        static_initializers: &ClassicStaticInitializerFacts,
    ) {
        let Some(element_size) = type_size_with_records(&decl.ty, record_layouts) else {
            return;
        };
        let Some(slot_size) = storage_size_with_records(&decl.ty, record_layouts) else {
            return;
        };
        let pointee_size = pointee_size_with_records(&decl.ty, record_layouts);
        let record = record_id_for_type(&decl.ty, record_layouts);
        let array_like = decl_is_array_like(decl);
        let compatible_card_vector_decl = compatible
            && !array_like
            && decl.storage == VarStorage::Plain
            && !decl.ty.pointer
            && matches!(decl.ty.base, TypeBase::Fund(FundType::Card));
        let mut compatible_card_alias_seen = false;

        for entry in &decl.entries {
            let static_initializer = static_initializers.get(entry);
            self.record_machine_caret_value(decl, entry);
            if array_like && compatible {
                self.add_compatible_array_decl(
                    decl,
                    entry,
                    element_size,
                    numeric_defines,
                    static_initializer,
                    record,
                    output_relative,
                    static_initializers.needs_mutable_descriptor(entry),
                );
                continue;
            }

            if compatible
                && !array_like
                && pointee_size.is_none()
                && let Some(initializer) = &entry.initializer
                && let Some(address) = self.absolute_alias_address_initializer(initializer)
            {
                let slot = alias_storage_slot(address, slot_size, pointee_size)
                    .record(record)
                    .signed(slot_signed_for_type(&decl.ty));
                self.symbols.insert(normalize_name(&entry.name), slot);
                if compatible_card_vector_decl {
                    compatible_card_alias_seen = true;
                }
                continue;
            }

            let compatible_card_alias_initialized_padding = compatible_card_vector_decl
                && compatible_card_alias_seen
                && entry.initializer.is_some();
            let total_size = if array_like {
                static_initializer.map_or_else(
                    || array_byte_size_with_defines(entry, element_size, numeric_defines),
                    |initializer| {
                        element_size
                            .saturating_mul(
                                array_len_with_defines(entry, numeric_defines)
                                    .unwrap_or(initializer.initialized_extent / element_size),
                            )
                            .max(initializer.initialized_extent)
                    },
                )
            } else if compatible_card_vector_decl
                && compatible_card_alias_seen
                && entry.initializer.is_none()
            {
                4
            } else {
                static_initializer
                    .map(|initializer| slot_size.max(initializer.initialized_extent))
                    .unwrap_or(slot_size)
            };
            if compatible_card_alias_initialized_padding {
                self.allocate_initialized(3, StorageInit::Byte(0));
            }
            let address = if compatible {
                if let Some(initializer) = static_initializer {
                    self.allocate_storage_initializers(total_size, initializer.initializers.clone())
                } else {
                    self.allocate_entry_initialized(entry, total_size, element_size)
                }
            } else {
                let address = self.next_address;
                self.advance(total_size);
                address
            };
            let slot = if array_like {
                StorageSlot::array(address, element_size, ArrayStorage::Inline)
            } else if let Some(pointee_size) = pointee_size {
                StorageSlot::pointer(address, pointee_size)
            } else {
                StorageSlot::absolute(address, slot_size)
            }
            .output_relative_if(output_relative)
            .record(record)
            .signed(slot_signed_for_type(&decl.ty));
            self.symbols.insert(normalize_name(&entry.name), slot);
        }
        mark_decl_slots_volatile(&mut self.symbols, decl);
    }

    fn record_machine_caret_value(&mut self, decl: &VarDecl, entry: &DeclEntry) {
        if !decl_is_array_like(decl) {
            return;
        }
        let Some(initializer) = &entry.initializer else {
            return;
        };
        let value = absolute_alias_initializer(&self.symbols, initializer)
            .or_else(|| constant_u16(initializer));
        if let Some(value) = value {
            self.machine_caret_values
                .insert(normalize_name(&entry.name), value);
        }
    }

    fn add_compatible_array_decl(
        &mut self,
        decl: &VarDecl,
        entry: &DeclEntry,
        element_size: u16,
        numeric_defines: &HashMap<String, u16>,
        static_initializer: Option<&ClassicStaticInitializer>,
        record: Option<usize>,
        output_relative: bool,
        mutable_descriptor: bool,
    ) {
        let signed = type_is_signed(&decl.ty);
        let descriptor_storage = if mutable_descriptor { ArrayStorage::Pointer } else { ArrayStorage::Descriptor };
        let name = normalize_name(&entry.name);
        if let Some(address) = absolute_array_address_initializer(entry) {
            if mutable_descriptor || array_len_with_defines(entry, numeric_defines).is_some_and(|len| len > 0x0100) {
                let descriptor =
                    self.allocate_initialized_bytes(4, &fixed_array_pointer_storage(address));
                let slot = StorageSlot::array(descriptor, element_size, descriptor_storage)
                    .output_relative_if(output_relative)
                    .record(record)
                    .signed(signed);
                self.symbols.insert(name.clone(), slot);
                if !mutable_descriptor {
                    self.absolute_array_value_addresses.insert(name.clone(), address);
                    self.fixed_array_base_targets.push((slot, MachineSymbolAddress::Absolute(address)));
                }
                self.machine_symbol_addresses
                    .insert(name, MachineSymbolAddress::Absolute(address));
                return;
            }
            self.symbols.insert(
                name,
                StorageSlot::array(address, element_size, ArrayStorage::Inline)
                    .record(record)
                    .signed(signed),
            );
            return;
        }
        if element_size == 1 && !mutable_descriptor
            && let Some(bytes) = string_initializer_storage(entry)
        {
            let total_size = string_initialized_byte_size_with_defines(
                entry,
                bytes.len() as u16,
                numeric_defines,
            );
            let address = self.allocate_initialized_bytes(total_size, &bytes);
            self.symbols.insert(
                name,
                StorageSlot::array(address, element_size, ArrayStorage::Inline)
                    .output_relative_if(output_relative)
                    .record(record)
                    .signed(signed),
            );
            return;
        }

        if let Some(initializers) = static_initializer
            .map(|initializer| initializer.initializers.clone())
            .or_else(|| {
                record
                    .is_none()
                    .then(|| scalar_array_initializer_storage(entry, element_size))
                    .flatten()
            })
            .or_else(|| mutable_descriptor.then(|| string_initializer_storage(entry)).flatten()
                .map(|bytes| bytes.into_iter().map(StorageInit::Byte).collect()))
        {
            let initialized_size = static_initializer.map_or_else(
                || storage_initializers_size(&initializers),
                |initializer| initializer.initialized_extent,
            );
            let len = array_len_with_defines(entry, numeric_defines)
                .unwrap_or(initialized_size / element_size);
            let byte_size = element_size.saturating_mul(len).max(initialized_size);
            if element_size == 1 && entry.size.is_some() && !mutable_descriptor {
                let address = self.allocate_storage_initializers(byte_size, initializers);
                self.symbols.insert(
                    name,
                    StorageSlot::array(address, element_size, ArrayStorage::Inline)
                        .output_relative_if(output_relative)
                        .record(record)
                        .signed(signed),
                );
                return;
            }
            let backing_address = self.allocate_storage_initializers(byte_size, initializers);
            let descriptor_address = self.next_address;
            let descriptor_size = if entry.size.is_some() { 4 } else { 2 };
            self.advance(descriptor_size);
            self.initializers.push(StorageInit::Relocation {
                kind: StorageRelocationKind::Word16,
                target: if output_relative {
                    StorageRelocationTarget::OutputRelative(backing_address)
                } else {
                    StorageRelocationTarget::Absolute(backing_address)
                },
                addend: 0,
                span: entry.span,
            });
            if descriptor_size == 4 {
                self.initializers.push(StorageInit::Byte(0));
                self.initializers.push(StorageInit::Byte(0));
            }
            let slot =
                StorageSlot::array(descriptor_address, element_size, descriptor_storage)
                    .output_relative_if(output_relative)
                    .record(record)
                    .signed(signed);
            self.symbols.insert(name.clone(), slot);
            let backing = if output_relative {
                MachineSymbolAddress::OutputRelative(backing_address)
            } else {
                MachineSymbolAddress::Absolute(backing_address)
            };
            if !mutable_descriptor { self.fixed_array_base_targets.push((slot, backing.clone())); }
            self.machine_symbol_addresses.insert(name, backing);
            return;
        }

        let Some(len) = array_len_with_defines(entry, numeric_defines) else {
            let pointer_bytes = entry
                .initializer
                .as_ref()
                .and_then(constant_u16)
                .map(|address| {
                    let address = Immediate::new(address);
                    [address.low(), address.high()]
                });
            let address = if let Some(bytes) = pointer_bytes {
                self.allocate_initialized_bytes(2, &bytes)
            } else {
                self.allocate_initialized(2, StorageInit::Byte(0))
            };
            self.symbols.insert(
                name,
                StorageSlot::array(address, element_size, ArrayStorage::Pointer)
                    .output_relative_if(output_relative)
                    .record(record)
                    .signed(signed),
            );
            return;
        };

        let byte_size = element_size.saturating_mul(len);
        if element_size == 1 && len <= 0x0100 && !mutable_descriptor {
            let address = self.allocate_sized_byte_array_storage(byte_size, len);
            self.symbols.insert(
                name,
                StorageSlot::array(address, element_size, ArrayStorage::Inline)
                    .output_relative_if(output_relative)
                    .record(record)
                    .signed(signed),
            );
            return;
        }

        let label = format!("array:{}", name);
        let address = self.next_address;
        self.advance(4);
        self.initializers
            .push(StorageInit::LabelWord(label.clone()));
        let size = Immediate::new(byte_size);
        self.initializers.push(StorageInit::Byte(size.low()));
        self.initializers.push(StorageInit::Byte(size.high()));
        self.array_backings.push(ArrayBacking {
            label: label.clone(),
            size: byte_size,
        });
        let slot = StorageSlot::array(address, element_size, descriptor_storage)
            .output_relative_if(output_relative)
            .record(record)
            .signed(signed);
        self.symbols.insert(name.clone(), slot);
        if !mutable_descriptor {
            self.fixed_array_base_targets.push((slot, MachineSymbolAddress::Label(label.clone())));
        }
        self.machine_symbol_addresses
            .insert(name, MachineSymbolAddress::Label(label));
    }

    fn allocate_sized_byte_array_storage(&mut self, byte_size: u16, len: u16) -> u16 {
        let bytes = sized_byte_array_storage_bytes(byte_size, len);
        self.allocate_initialized_bytes(byte_size, &bytes)
    }

    pub(super) fn lookup(&self, name: &str) -> Option<StorageSlot> {
        self.symbols.get(&normalize_name(name)).copied()
    }

    fn absolute_alias_address_initializer(&self, expr: &Expr) -> Option<Absolute> {
        absolute_alias_address_initializer(&self.symbols, expr)
    }

    pub(super) fn allocate(&mut self, size: u16) -> u16 {
        let address = self.next_address;
        self.advance(size);
        address
    }

    fn allocate_initialized(&mut self, size: u16, init: StorageInit) -> u16 {
        let address = self.next_address;
        self.advance(size);
        self.initializers
            .extend(std::iter::repeat_n(init, usize::from(size)));
        address
    }

    fn allocate_entry_initialized(
        &mut self,
        entry: &DeclEntry,
        total_size: u16,
        element_size: u16,
    ) -> u16 {
        let address = self.next_address;
        self.advance(total_size);
        extend_entry_initializers(&mut self.initializers, entry, total_size, element_size);
        address
    }

    fn allocate_initialized_bytes(&mut self, size: u16, bytes: &[u8]) -> u16 {
        let address = self.next_address;
        self.advance(size);
        self.initializers
            .extend(bytes.iter().copied().map(StorageInit::Byte));
        let padding = usize::from(size).saturating_sub(bytes.len());
        self.initializers
            .extend(std::iter::repeat_n(StorageInit::Byte(0), padding));
        address
    }

    fn allocate_storage_initializers(&mut self, size: u16, initializers: Vec<StorageInit>) -> u16 {
        let address = self.next_address;
        self.advance(size);
        let initialized_size = storage_initializers_size(&initializers);
        self.initializers.extend(initializers);
        self.initializers.extend(std::iter::repeat_n(
            StorageInit::Byte(0),
            usize::from(size.saturating_sub(initialized_size)),
        ));
        address
    }

    fn advance(&mut self, size: u16) {
        self.next_address = self.next_address.wrapping_add(size);
        self.storage_size = self.storage_size.wrapping_add(size);
    }
}

pub(super) fn allocate_routine_symbols(
    routine: &Routine,
    base: u16,
    record_layouts: &RecordLayouts,
    compatible_layout: bool,
    numeric_defines: &HashMap<String, u16>,
    outer_symbols: &HashMap<String, StorageSlot>,
    static_initializers: &ClassicStaticInitializerFacts,
) -> RoutineAllocation {
    // Local declarations may name global storage in an address initializer
    // (`BYTE high=word+1`).  Resolve against the enclosing program layout,
    // while returning only routine-owned symbols to the caller.
    let mut symbols = outer_symbols.clone();
    let mut next_address = base;
    let mut initializers = Vec::new();
    let mut array_backings = Vec::new();
    let mut machine_symbol_addresses = HashMap::new();
    let mut fixed_array_base_targets = Vec::new();

    for param in &routine.params {
        let Some(element_size) = type_size_with_records(&param.ty, record_layouts) else {
            continue;
        };
        let slot_size = if decl_is_array_like(param) {
            2
        } else if let Some(slot_size) = storage_size_with_records(&param.ty, record_layouts) {
            slot_size
        } else {
            continue;
        };
        let pointee_size = pointee_size_with_records(&param.ty, record_layouts);
        let record = record_id_for_type(&param.ty, record_layouts);
        for entry in &param.entries {
            let address = next_address;
            next_address = next_address.wrapping_add(slot_size);
            let slot = if decl_is_array_like(param) {
                StorageSlot::array(address, element_size, ArrayStorage::Pointer)
            } else if let Some(pointee_size) = pointee_size {
                StorageSlot::pointer(address, pointee_size)
            } else {
                StorageSlot::absolute(address, slot_size)
            }
            .emitted()
            .record(record)
            .signed(slot_signed_for_type(&param.ty));
            symbols.insert(normalize_name(&entry.name), slot);
            initializers.extend(std::iter::repeat_n(
                StorageInit::Byte(0),
                usize::from(slot_size),
            ));
        }
    }

    for local in &routine.locals {
        if let Decl::Var(decl) = local {
            add_var_decl_to_routine_storage(
                &mut symbols,
                decl,
                &routine.name,
                record_layouts,
                &mut next_address,
                &mut initializers,
                &mut array_backings,
                &mut machine_symbol_addresses,
                &mut fixed_array_base_targets,
                compatible_layout,
                numeric_defines,
                static_initializers,
            );
        }
    }

    let routine_symbols = routine_storage_symbol_names(routine)
        .into_iter()
        .filter_map(|name| symbols.get(&name).copied().map(|slot| (name, slot)))
        .collect();

    RoutineAllocation {
        symbols: routine_symbols,
        initializers,
        array_backings,
        machine_symbol_addresses,
        fixed_array_base_targets,
    }
}

fn routine_storage_symbol_names(routine: &Routine) -> Vec<String> {
    routine
        .params
        .iter()
        .chain(routine.locals.iter().filter_map(|decl| match decl {
            Decl::Var(decl) => Some(decl),
            _ => None,
        }))
        .flat_map(|decl| decl.entries.iter().map(|entry| normalize_name(&entry.name)))
        .collect()
}

fn add_var_decl_to_routine_storage(
    symbols: &mut HashMap<String, StorageSlot>,
    decl: &VarDecl,
    routine_name: &str,
    record_layouts: &RecordLayouts,
    next_address: &mut u16,
    initializers: &mut Vec<StorageInit>,
    array_backings: &mut Vec<ArrayBacking>,
    machine_symbol_addresses: &mut HashMap<String, MachineSymbolAddress>,
    fixed_array_base_targets: &mut Vec<(StorageSlot, MachineSymbolAddress)>,
    compatible_layout: bool,
    numeric_defines: &HashMap<String, u16>,
    static_initializers: &ClassicStaticInitializerFacts,
) {
    let Some(element_size) = type_size_with_records(&decl.ty, record_layouts) else {
        return;
    };
    let Some(slot_size) = storage_size_with_records(&decl.ty, record_layouts) else {
        return;
    };
    let pointee_size = pointee_size_with_records(&decl.ty, record_layouts);
    let record = record_id_for_type(&decl.ty, record_layouts);
    let local_unsized_initialized_word_array_count = if decl_is_array_like(decl) && element_size > 1
    {
        decl.entries
            .iter()
            .filter(|entry| {
                entry.size.is_none()
                    && (static_initializers.get(entry).is_some()
                        || (record.is_none()
                            && scalar_array_initializer_storage(entry, element_size).is_some()))
            })
            .count()
    } else {
        0
    };
    let mut local_unsized_initialized_word_array_seen = false;

    for entry in &decl.entries {
        if !decl_is_array_like(decl)
            && pointee_size.is_none()
            && let Some(initializer) = &entry.initializer
            && let Some(address) = absolute_alias_address_initializer(symbols, initializer)
        {
            let slot = alias_storage_slot(address, slot_size, pointee_size)
                .record(record)
                .signed(slot_signed_for_type(&decl.ty));
            symbols.insert(normalize_name(&entry.name), slot);
            continue;
        }

        let mutable_descriptor = static_initializers.needs_mutable_descriptor(entry);
        if mutable_descriptor && let Some(base) = absolute_array_address_initializer(entry) {
            let address = *next_address;
            *next_address = next_address.wrapping_add(4);
            initializers.extend([StorageInit::Byte(base as u8), StorageInit::Byte((base >> 8) as u8), StorageInit::Byte(0), StorageInit::Byte(0)]);
            symbols.insert(normalize_name(&entry.name), StorageSlot::array(address, element_size, ArrayStorage::Pointer)
                .emitted().record(record).signed(slot_signed_for_type(&decl.ty)));
            machine_symbol_addresses.insert(normalize_name(&entry.name), MachineSymbolAddress::Absolute(base));
            continue;
        }
        let pointer_backed_array = decl_is_array_like(decl)
            && array_entry_is_unsized_pointer_with_defines(entry, element_size, numeric_defines);
        let large_uninitialized_byte_array = decl_is_array_like(decl)
            && uninitialized_sized_byte_array_len_with_defines(
                entry,
                element_size,
                numeric_defines,
            )
            .is_some_and(|len| {
                let threshold = if compatible_layout { 0x0100 } else { 0x00FF };
                len > threshold
            });
        let static_initializer = static_initializers.get(entry);
        let projected_initializers = static_initializer
            .map(|initializer| initializer.initializers.clone())
            .or_else(|| {
                record
                    .is_none()
                    .then(|| scalar_array_initializer_storage(entry, element_size))
                    .flatten()
            })
            .or_else(|| mutable_descriptor.then(|| string_initializer_storage(entry)).flatten()
                .map(|bytes| bytes.into_iter().map(StorageInit::Byte).collect()));
        if decl_is_array_like(decl)
            && (element_size > 1 || mutable_descriptor)
            && let Some(entry_initializers) = projected_initializers.as_ref()
        {
            let entry_initializers = entry_initializers.clone();
            let initialized_size = static_initializer.map_or_else(
                || storage_initializers_size(&entry_initializers),
                |initializer| initializer.initialized_extent,
            );
            let len = array_len_with_defines(entry, numeric_defines)
                .unwrap_or(initialized_size / element_size);
            let byte_size = element_size.saturating_mul(len).max(initialized_size);
            if compatible_layout
                && entry.size.is_none()
                && local_unsized_initialized_word_array_count > 1
                && !local_unsized_initialized_word_array_seen
            {
                *next_address = (*next_address).wrapping_add(2);
                initializers.extend(std::iter::repeat_n(StorageInit::Byte(0), 2));
            }
            local_unsized_initialized_word_array_seen |= entry.size.is_none();
            let backing_address = *next_address;
            *next_address = (*next_address).wrapping_add(byte_size);
            initializers.extend(entry_initializers);
            let padding = usize::from(byte_size.saturating_sub(initialized_size));
            initializers.extend(std::iter::repeat_n(StorageInit::Byte(0), padding));

            let descriptor_address = *next_address;
            let descriptor_size = if entry.size.is_some() { 4 } else { 2 };
            *next_address = (*next_address).wrapping_add(descriptor_size);
            initializers.push(StorageInit::Relocation {
                kind: StorageRelocationKind::Word16,
                target: StorageRelocationTarget::OutputRelative(backing_address),
                addend: 0,
                span: entry.span,
            });
            if descriptor_size == 4 {
                initializers.push(StorageInit::Byte(0));
                initializers.push(StorageInit::Byte(0));
            }
            let slot = StorageSlot::array(descriptor_address, element_size, ArrayStorage::Pointer)
                .emitted()
                .record(record)
                .signed(slot_signed_for_type(&decl.ty));
            let name = normalize_name(&entry.name);
            symbols.insert(name.clone(), slot);
            if !mutable_descriptor {
                fixed_array_base_targets.push((slot, MachineSymbolAddress::OutputRelative(backing_address)));
            }
            machine_symbol_addresses
                .insert(name, MachineSymbolAddress::OutputRelative(backing_address));
            continue;
        }
        if decl_is_array_like(decl)
            && absolute_array_address_initializer(entry).is_none()
            && projected_initializers.is_none()
            && string_initializer_storage(entry).is_none()
            && let Some(initializer) = &entry.initializer
            && let Some(target_address) = absolute_alias_initializer(symbols, initializer)
        {
            let descriptor_size = if entry.size.is_some() { 4 } else { 2 };
            let address = *next_address;
            *next_address = (*next_address).wrapping_add(descriptor_size);
            let target = Immediate::new(target_address);
            initializers.push(StorageInit::Byte(target.low()));
            initializers.push(StorageInit::Byte(target.high()));
            if descriptor_size == 4 {
                initializers.push(StorageInit::Byte(target.low()));
                initializers.push(StorageInit::Byte(target.high()));
            }
            let slot = StorageSlot::array(address, element_size, ArrayStorage::Pointer)
                .emitted()
                .record(record)
                .signed(slot_signed_for_type(&decl.ty));
            symbols.insert(normalize_name(&entry.name), slot);
            continue;
        }
        if decl_is_array_like(decl)
            && absolute_array_address_initializer(entry).is_none()
            && projected_initializers.is_none()
            && string_initializer_storage(entry).is_none()
            && let Some(label) = symbolic_array_address_initializer(entry)
        {
            let descriptor_size = if entry.size.is_some() { 4 } else { 2 };
            let address = *next_address;
            *next_address = (*next_address).wrapping_add(descriptor_size);
            initializers.push(StorageInit::LabelWord(label.clone()));
            if descriptor_size == 4 {
                initializers.push(StorageInit::LabelWord(label));
            }
            let slot = StorageSlot::array(address, element_size, ArrayStorage::Pointer)
                .emitted()
                .record(record)
                .signed(slot_signed_for_type(&decl.ty));
            symbols.insert(normalize_name(&entry.name), slot);
            continue;
        }
        let descriptor_backed_array = decl_is_array_like(decl)
            && !pointer_backed_array
            && absolute_array_address_initializer(entry).is_none()
            && projected_initializers.is_none()
            && (element_size > 1 || large_uninitialized_byte_array || mutable_descriptor);
        if descriptor_backed_array && let Some(len) = array_len_with_defines(entry, numeric_defines)
        {
            let byte_size = element_size.saturating_mul(len);
            let address = *next_address;
            *next_address = (*next_address).wrapping_add(4);
            let label = format!(
                "array:{}:{}",
                normalize_name(routine_name),
                normalize_name(&entry.name)
            );
            initializers.push(StorageInit::LabelWord(label.clone()));
            let size = Immediate::new(byte_size);
            initializers.push(StorageInit::Byte(size.low()));
            initializers.push(StorageInit::Byte(size.high()));
            array_backings.push(ArrayBacking {
                label: label.clone(),
                size: byte_size,
            });
            let slot = StorageSlot::array(address, element_size, if mutable_descriptor { ArrayStorage::Pointer } else { ArrayStorage::Descriptor })
                .emitted()
                .record(record)
                .signed(slot_signed_for_type(&decl.ty));
            let name = normalize_name(&entry.name);
            symbols.insert(name.clone(), slot);
            if !mutable_descriptor { fixed_array_base_targets.push((slot, MachineSymbolAddress::Label(label.clone()))); }
            machine_symbol_addresses.insert(name, MachineSymbolAddress::Label(label));
            continue;
        }

        let absolute_array_address = if decl_is_array_like(decl) {
            absolute_array_address_initializer(entry)
        } else {
            None
        };
        let total_size = if pointer_backed_array {
            2
        } else if decl_is_array_like(decl) {
            array_byte_size_with_defines(entry, element_size, numeric_defines)
        } else {
            slot_size
        };
        let address = *next_address;
        *next_address = (*next_address).wrapping_add(total_size);
        if decl_is_array_like(decl)
            && element_size == 1
            && string_initializer_storage(entry).is_none()
            && projected_initializers.is_none()
            && let Some(len) = array_len_with_defines(entry, numeric_defines)
        {
            let skip_threshold = if compatible_layout { 0x0100 } else { 0x00FF };
            if total_size > skip_threshold {
                initializers.push(StorageInit::Skip(SkippedRange {
                    start: address,
                    len: total_size,
                }));
            } else {
                initializers.extend(
                    sized_byte_array_storage_bytes(total_size, len)
                        .iter()
                        .copied()
                        .map(StorageInit::Byte),
                );
            }
        } else {
            if let Some(initializer) = static_initializer {
                let initialized_size = initializer.initialized_extent;
                initializers.extend(initializer.initializers.clone());
                initializers.extend(std::iter::repeat_n(
                    StorageInit::Byte(0),
                    usize::from(total_size.saturating_sub(initialized_size)),
                ));
            } else {
                extend_entry_initializers(initializers, entry, total_size, element_size);
            }
        }
        let slot = if let Some(address) = absolute_array_address {
            StorageSlot::array(address, element_size, ArrayStorage::Inline)
        } else if pointer_backed_array {
            StorageSlot::array(address, element_size, ArrayStorage::Pointer).emitted()
        } else if decl_is_array_like(decl) {
            StorageSlot::array(address, element_size, ArrayStorage::Inline).emitted()
        } else if let Some(pointee_size) = pointee_size {
            StorageSlot::pointer(address, pointee_size).emitted()
        } else {
            StorageSlot::absolute(address, slot_size).emitted()
        }
        .record(record)
        .signed(slot_signed_for_type(&decl.ty));
        symbols.insert(normalize_name(&entry.name), slot);
    }
    mark_decl_slots_volatile(symbols, decl);
}

pub(super) fn add_var_decl_to_symbols(
    symbols: &mut HashMap<String, StorageSlot>,
    decl: &VarDecl,
    record_layouts: &RecordLayouts,
    numeric_defines: &HashMap<String, u16>,
    place_at_current_location: bool,
    mut allocate: impl FnMut(u16) -> u16,
) {
    let Some(element_size) = type_size_with_records(&decl.ty, record_layouts) else {
        return;
    };
    let Some(slot_size) = storage_size_with_records(&decl.ty, record_layouts) else {
        return;
    };
    let pointee_size = pointee_size_with_records(&decl.ty, record_layouts);
    let record = record_id_for_type(&decl.ty, record_layouts);

    for entry in &decl.entries {
        if place_at_current_location
            && !decl_is_array_like(decl)
            && pointee_size.is_none()
            && let Some(initializer) = &entry.initializer
            && let Some(address) = absolute_alias_address_initializer(symbols, initializer)
        {
            let slot = alias_storage_slot(address, slot_size, pointee_size)
                .record(record)
                .signed(slot_signed_for_type(&decl.ty));
            symbols.insert(normalize_name(&entry.name), slot);
            continue;
        }

        let absolute_array_address = if decl_is_array_like(decl) {
            absolute_array_address_initializer(entry)
        } else {
            None
        };
        let total_size = if decl_is_array_like(decl) {
            array_byte_size_with_defines(entry, element_size, numeric_defines)
        } else {
            slot_size
        };
        let address = allocate(total_size);
        let slot = if let Some(address) = absolute_array_address {
            StorageSlot::array(address, element_size, ArrayStorage::Inline)
        } else if decl_is_array_like(decl) {
            StorageSlot::array(address, element_size, ArrayStorage::Inline)
                .output_relative_if(place_at_current_location)
        } else if let Some(pointee_size) = pointee_size {
            StorageSlot::pointer(address, pointee_size)
                .output_relative_if(place_at_current_location)
        } else {
            StorageSlot::absolute(address, slot_size).output_relative_if(place_at_current_location)
        }
        .record(record)
        .signed(slot_signed_for_type(&decl.ty));
        symbols.insert(normalize_name(&entry.name), slot);
    }
    mark_decl_slots_volatile(symbols, decl);
}

fn mark_decl_slots_volatile(symbols: &mut HashMap<String, StorageSlot>, decl: &VarDecl) {
    if !decl.qualifiers.is_volatile {
        return;
    }
    for entry in &decl.entries {
        if let Some(slot) = symbols.get_mut(&normalize_name(&entry.name)) {
            slot.is_volatile = true;
        }
    }
}

// Extracted from src/codegen.rs: storage slot impl
impl StorageSlot {
    pub(super) fn absolute(address: u16, size: u16) -> Self {
        Self {
            address,
            size,
            output_relative: false,
            space: AddressSpace::Absolute,
            index_offset: 0,
            pointee_size: None,
            array: None,
            record: None,
            signed: false,
            is_volatile: false,
        }
    }

    pub(super) fn from_absolute(absolute: Absolute, size: u16) -> Self {
        let slot = Self::absolute(absolute.address(), size);
        if absolute.is_output_relative() {
            slot.emitted()
        } else {
            slot
        }
    }

    pub(super) fn array(address: u16, element_size: u16, array: ArrayStorage) -> Self {
        Self {
            address,
            size: element_size,
            output_relative: false,
            space: AddressSpace::Absolute,
            index_offset: 0,
            pointee_size: None,
            array: Some(array),
            record: None,
            signed: false,
            is_volatile: false,
        }
    }

    pub(super) const fn zero_page(address: u8, size: u16) -> Self {
        Self {
            address: address as u16,
            size,
            output_relative: false,
            space: AddressSpace::ZeroPage,
            index_offset: 0,
            pointee_size: None,
            array: None,
            record: None,
            signed: false,
            is_volatile: false,
        }
    }

    pub(super) fn pointer(address: u16, pointee_size: u16) -> Self {
        Self {
            address,
            size: 2,
            output_relative: false,
            space: AddressSpace::Absolute,
            index_offset: 0,
            pointee_size: Some(pointee_size),
            array: None,
            record: None,
            signed: false,
            is_volatile: false,
        }
    }

    pub(super) fn zero_page_pointer(address: u8, pointee_size: u16) -> Self {
        Self {
            address: u16::from(address),
            size: 2,
            output_relative: false,
            space: AddressSpace::ZeroPage,
            index_offset: 0,
            pointee_size: Some(pointee_size),
            array: None,
            record: None,
            signed: false,
            is_volatile: false,
        }
    }

    pub(super) fn indirect_indexed_y(pointer: ZeroPage, size: u16) -> Self {
        Self {
            address: u16::from(pointer.address()),
            size,
            output_relative: false,
            space: AddressSpace::IndirectIndexedY,
            index_offset: 0,
            pointee_size: None,
            array: None,
            record: None,
            signed: false,
            is_volatile: false,
        }
    }

    pub(super) fn absolute_x(address: u16, size: u16) -> Self {
        Self {
            address,
            size,
            output_relative: false,
            space: AddressSpace::AbsoluteX,
            index_offset: 0,
            pointee_size: None,
            array: None,
            record: None,
            signed: false,
            is_volatile: false,
        }
    }

    pub(super) fn record(mut self, record: Option<usize>) -> Self {
        self.record = record;
        self
    }

    pub(super) fn signed(mut self, signed: bool) -> Self {
        self.signed = signed;
        self
    }

    pub(super) fn volatile(mut self, is_volatile: bool) -> Self {
        self.is_volatile = is_volatile;
        self
    }

    pub(super) fn emitted(mut self) -> Self {
        self.output_relative = true;
        self
    }

    pub(super) fn output_relative_if(self, output_relative: bool) -> Self {
        if output_relative {
            self.emitted()
        } else {
            self
        }
    }

    pub(super) fn offset_bytes(self, offset: u16) -> Self {
        if self.space == AddressSpace::IndirectIndexedY {
            Self {
                index_offset: self.index_offset.wrapping_add(offset),
                ..self
            }
        } else {
            Self {
                address: self.address.wrapping_add(offset),
                ..self
            }
        }
    }

    pub(super) fn y_index(self, byte_index: u16) -> u8 {
        self.index_offset.wrapping_add(byte_index) as u8
    }

    pub(super) fn with_size(self, size: u16) -> Self {
        Self { size, ..self }
    }

    pub(super) fn byte_address(self, byte_index: u16) -> u16 {
        self.address.wrapping_add(byte_index)
    }

    pub(super) fn absolute_byte(self, byte_index: u16) -> Absolute {
        let address = self.byte_address(byte_index);
        if self.output_relative {
            Absolute::output_relative(address)
        } else {
            Absolute::new(address)
        }
    }

    pub(super) fn absolute_x_operand(self) -> AbsoluteX {
        AbsoluteX::from_absolute(self.absolute_byte(0))
    }

    pub(super) fn address_immediate(self) -> Immediate {
        Immediate::from_absolute(self.absolute_byte(0))
    }

    pub(super) fn zero_page_byte(self, byte_index: u16) -> ZeroPage {
        ZeroPage::new(self.byte_address(byte_index) as u8)
    }
}

// Extracted from src/codegen.rs: addressing wrappers
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Immediate {
    value: u16,
    output_relative: bool,
}

impl Immediate {
    pub fn new(value: u16) -> Self {
        Self {
            value,
            output_relative: false,
        }
    }

    pub(crate) fn output_relative(value: u16) -> Self {
        Self {
            value,
            output_relative: true,
        }
    }

    pub(crate) fn from_absolute(absolute: Absolute) -> Self {
        if absolute.is_output_relative() {
            Self::output_relative(absolute.address())
        } else {
            Self::new(absolute.address())
        }
    }

    pub(crate) fn is_output_relative(self) -> bool {
        self.output_relative
    }

    pub(crate) fn value(self) -> u16 {
        self.value
    }

    pub fn byte(self, byte_index: u16) -> u8 {
        if byte_index >= 2 {
            return 0;
        }
        ((self.value >> (byte_index * 8)) & 0xFF) as u8
    }

    pub fn low(self) -> u8 {
        self.byte(0)
    }

    pub fn high(self) -> u8 {
        self.byte(1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Absolute {
    address: u16,
    output_relative: bool,
}

impl Absolute {
    pub const fn new(address: u16) -> Self {
        Self {
            address,
            output_relative: false,
        }
    }

    pub(crate) const fn output_relative(address: u16) -> Self {
        Self {
            address,
            output_relative: true,
        }
    }

    pub fn address(self) -> u16 {
        self.address
    }

    pub(crate) fn is_output_relative(self) -> bool {
        self.output_relative
    }

    pub fn low(self) -> u8 {
        (self.address & 0xFF) as u8
    }

    pub fn high(self) -> u8 {
        (self.address >> 8) as u8
    }

    pub fn offset(self, offset: u16) -> Self {
        Self {
            address: self.address.wrapping_add(offset),
            ..self
        }
    }
}

impl From<u16> for Absolute {
    fn from(address: u16) -> Self {
        Self::new(address)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AbsoluteX(Absolute);

impl AbsoluteX {
    pub fn new(address: u16) -> Self {
        Self(Absolute::new(address))
    }

    pub fn absolute(self) -> Absolute {
        self.0
    }

    pub(crate) fn from_absolute(absolute: Absolute) -> Self {
        Self(absolute)
    }
}

impl From<u16> for AbsoluteX {
    fn from(address: u16) -> Self {
        Self::new(address)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZeroPage(u8);

impl ZeroPage {
    pub const fn new(address: u8) -> Self {
        Self(address)
    }

    pub fn address(self) -> u8 {
        self.0
    }

    pub fn offset(self, offset: u8) -> Self {
        Self(self.0.wrapping_add(offset))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZeroPageX(ZeroPage);

impl ZeroPageX {
    pub fn new(address: u8) -> Self {
        Self(ZeroPage::new(address))
    }

    pub fn zero_page(self) -> ZeroPage {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexedIndirectX(ZeroPage);

impl IndexedIndirectX {
    pub fn new(pointer: ZeroPage) -> Self {
        Self(pointer)
    }

    pub fn pointer(self) -> ZeroPage {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndirectIndexedY(ZeroPage);

impl IndirectIndexedY {
    pub fn new(pointer: ZeroPage) -> Self {
        Self(pointer)
    }

    pub fn pointer(self) -> ZeroPage {
        self.0
    }
}

// Extracted from src/codegen.rs: record layout collection
pub(super) fn collect_record_layouts(program: &Program) -> RecordLayouts {
    let mut records = RecordLayouts::default();
    for module in &program.modules {
        for item in &module.items {
            match item {
                Item::Declaration(decl) => collect_record_layout_decl(&mut records, decl),
                Item::Routine(routine) => {
                    for local in &routine.locals {
                        collect_record_layout_decl(&mut records, local);
                    }
                }
                _ => {}
            }
        }
    }
    records
}

pub(super) fn collect_record_layout_decl(records: &mut RecordLayouts, decl: &Decl) {
    let (name, fields) = match decl {
        Decl::Type(type_decl) => match &type_decl.definition {
            TypeDefinition::Record(fields) => (&type_decl.name, fields),
            TypeDefinition::Alias(_) | TypeDefinition::Enum(_) | TypeDefinition::Variant(_) | TypeDefinition::Union(_) => return,
        },
        Decl::Record(record_decl) => (&record_decl.name, &record_decl.fields),
        Decl::Var(_) | Decl::Const(_) => return,
    };
    let Some(layout) = build_record_layout_with_records(fields, records) else {
        return;
    };
    let id = records.layouts.len();
    records.by_name.insert(normalize_name(name), id);
    records.layouts.push(layout);
}

fn build_record_layout_with_records(
    fields: &[VarDecl],
    records: &RecordLayouts,
) -> Option<RecordLayout> {
    let mut layout = RecordLayout {
        size: 0,
        fields: HashMap::new(),
    };
    for decl in fields {
        if decl.storage != VarStorage::Plain || decl.ty.pointer {
            return None;
        }
        let size = type_size_with_records(&decl.ty, records)?;
        for entry in &decl.entries {
            if entry.size.is_some() || entry.initializer.is_some() {
                return None;
            }
            layout.fields.insert(
                normalize_name(&entry.name),
                RecordField {
                    offset: layout.size,
                    size,
                    record: record_id_for_type(&decl.ty, records),
                    pointee_size: None,
                    signed: type_is_signed(&decl.ty),
                    array: None,
                },
            );
            layout.size = layout.size.wrapping_add(size);
        }
    }
    Some(layout)
}

// Extracted from src/codegen.rs: runtime zp
pub mod runtime_zp {
    use super::ZeroPage;

    pub const BRKKEY: ZeroPage = ZeroPage::new(0x11);
    pub const AFLAST: ZeroPage = ZeroPage::new(0x82);
    pub const AFCUR: ZeroPage = ZeroPage::new(0x84);
    pub const AFSIZE: ZeroPage = ZeroPage::new(0x86);
    pub const ARGS: ZeroPage = ZeroPage::new(0xA0);
    pub const ARG0: ZeroPage = ARGS;
    pub const VALUE_TEMP: ZeroPage = ZeroPage::new(0xAA);
    pub const ELEMENT_ADDR: ZeroPage = ZeroPage::new(0xAC);
    pub const ARRAY_ADDR: ZeroPage = ZeroPage::new(0xAE);
    pub const DEVICE: ZeroPage = ZeroPage::new(0xB7);
    pub const ADDR: ZeroPage = ZeroPage::new(0xC0);
    pub const TOKEN: ZeroPage = ZeroPage::new(0xC2);
}

// Extracted from src/codegen.rs: record sizing helpers
pub(super) fn type_size_with_records(ty: &TypeRef, record_layouts: &RecordLayouts) -> Option<u16> {
    if ty.pointer {
        return Some(2);
    }
    type_size(ty).or_else(|| {
        let TypeBase::Named(name) = &ty.base else {
            return None;
        };
        record_layouts.get(name).map(|(_, layout)| layout.size)
    })
}

// Extracted from src/codegen.rs: storage sizing helpers
pub(super) fn storage_size_with_records(
    ty: &TypeRef,
    record_layouts: &RecordLayouts,
) -> Option<u16> {
    if ty.pointer {
        Some(2)
    } else {
        type_size_with_records(ty, record_layouts)
    }
}

pub(super) fn pointee_size_with_records(
    ty: &TypeRef,
    record_layouts: &RecordLayouts,
) -> Option<u16> {
    if ty.pointer {
        type_size_with_records(
            &TypeRef {
                base: ty.base.clone(),
                pointer: false,
            },
            record_layouts,
        )
    } else {
        None
    }
}

pub(super) fn record_id_for_type(ty: &TypeRef, record_layouts: &RecordLayouts) -> Option<usize> {
    let TypeBase::Named(name) = &ty.base else {
        return None;
    };
    record_layouts.get(name).map(|(id, _)| id)
}

// Extracted from src/codegen.rs: alias pointer slots
pub(super) fn alias_storage_slot(
    address: Absolute,
    size: u16,
    pointee_size: Option<u16>,
) -> StorageSlot {
    let output_relative = address.is_output_relative();
    let address = address.address();
    if let Some(pointee_size) = pointee_size {
        if address <= 0xFF {
            StorageSlot::zero_page_pointer(address as u8, pointee_size)
        } else {
            StorageSlot::pointer(address, pointee_size)
        }
    } else if address <= 0xFF {
        StorageSlot::zero_page(address as u8, size)
    } else {
        StorageSlot::absolute(address, size)
    }
    .output_relative_if(output_relative)
}

pub(super) fn pointer_pointee_slot(pointer: StorageSlot, addr: ZeroPage) -> Option<StorageSlot> {
    let size = pointer
        .pointee_size
        .or_else(|| pointer.array.map(|_| pointer.size))?;
    let slot = StorageSlot::indirect_indexed_y(addr, size)
        .record(pointer.record)
        .signed(pointer.signed)
        .volatile(pointer.is_volatile);
    debug_assert_pointer_pointee_slot(pointer, slot);
    debug_assert_indirect_slot_pointer(slot, addr, "pointer pointee");
    Some(slot)
}

pub(super) fn debug_assert_pointer_pointee_slot(pointer: StorageSlot, slot: StorageSlot) {
    debug_assert!(
        pointer.pointee_size.is_some() || pointer.array.is_some(),
        "pointer dereference requires a known pointee size"
    );
    debug_assert_eq!(
        slot.size,
        pointer
            .pointee_size
            .or_else(|| pointer.array.map(|_| pointer.size))
            .unwrap_or_default(),
        "pointer dereference slot must use pointee size, not pointer storage size"
    );
    debug_assert_eq!(
        slot.signed, pointer.signed,
        "pointer dereference slot must preserve pointee signedness"
    );
    debug_assert!(
        slot.pointee_size.is_none(),
        "pointer dereference result must be a value slot, not another pointer"
    );
    debug_assert!(
        slot.array.is_none(),
        "pointer dereference result must be a value slot, not an array slot"
    );
}
