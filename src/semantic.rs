use std::collections::{BTreeMap, HashMap, HashSet};

use crate::ast::*;
use crate::atari_real::AtariReal;
use crate::diagnostic::Diagnostic;
use crate::includes::{LoadedCompilation, ModuleId};
use crate::lexer::{NumberKind, NumberLiteral};
use crate::resident::{RESIDENT_VARIABLES, ResidentVariableKind};
use crate::source::{Span, source_char_byte};
use crate::target::{TargetId, TargetLayout};

pub mod ir;
pub mod layout;
pub(crate) mod materialize;
mod array_places;
mod multidimensional;
#[cfg(test)]
mod multidimensional_tests;
mod algebraic;
#[doc(hidden)]
pub use algebraic::AlgebraicTypeCapabilities;
mod case;
mod propagation;
pub use case::CaseRange;
mod declarations;
mod enums;
pub use enums::{EnumFacts, EnumIdentity, EnumMemberValue, EnumType, EnumValue};
mod variants;
mod unions;
mod patterns;
pub use variants::{VariantConstructorId, VariantConstructor, VariantType, VariantFacts};
mod generics;
mod routine_instances;
pub use generics::{BoundArgument, GenericTypeFacts, GenericTypeInstance};
mod initializers;
mod let_binding;
mod null;
mod selection;
mod static_addresses;
mod data;
mod trig256;
pub use trig256::Trig256;
pub mod subject;
pub mod types;
pub mod integer;

#[cfg(test)]
mod embedded_record_arrays_tests;
#[cfg(test)]
mod compound_tests;

pub use layout::{
    AggregateKind, ArrayLayoutId, RecordLayoutId, SemanticArrayLayout, SemanticArrayOrigin, SemanticLayoutFacts,
    SemanticRecordFieldLayout, SemanticRecordLayout,
};
pub use types::{
    AggregateIdentity, ArrayShape, ArrayType, CallableType, PointerType, RecordFieldStorage, RecordFieldType, RecordIdentity,
    RecordIdentityRef, RecordType, ScalarSignedness, ScalarType, TypeCompatibility, ValueTypeKind,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticModel {
    expanded_initializers: HashMap<SymbolId, Expr>,
    data_initializers: HashMap<SymbolId, ir::SemDataInitializer>,
    pub enums: EnumFacts,
    pub variants: VariantFacts,
    pub generics: GenericTypeFacts,
    resolved_casts: HashMap<ExpressionSite, ValueType>,
    null_pointer_types: HashMap<ExpressionSite, ValueType>,
    for_step_constants: HashMap<ExpressionSite, ConstValue>,
    case_labels: HashMap<ExpressionSite, case::CaseLabels>,
    pub target_layout: TargetLayout,
    pub symbols: SymbolTable,
    /// Named-module scopes and their collected public interfaces. Legacy
    /// programs keep this empty and continue to use `SymbolTable::global_scope`.
    pub modules: Vec<SemanticModuleScope>,
    /// Compatibility/debug projection of expression categories and types.
    ///
    /// The authoritative semantic representation is the typed subject/SemIR
    /// nodes. Codegen and SemIR lowering must not depend on this side table.
    pub expression_observations: Vec<ExpressionObservation>,
    pub callee_reviews: HashMap<SymbolId, crate::callee6502::Review<SymbolId>>,
    pub routine_scopes: Vec<RoutineScope>,
    pub lexical_blocks: Vec<SemanticLexicalBlock>,
    pub array_symbols: HashSet<SymbolId>,
    /// Resolved element counts for statically sized arrays. Unsized array
    /// parameters and pointer-backed arrays deliberately have no entry.
    pub array_lengths: HashMap<SymbolId, u32>,
    pub array_shapes: HashMap<SymbolId, ArrayShape>,
    /// Named arrays whose base is written by the program.
    rebound_arrays: HashSet<SymbolId>,
    pub fields: Vec<SemanticField>,
    pub field_lookup: HashMap<String, HashMap<String, FieldId>>,
    /// Authoritative field lookup; the name-keyed table is a debug projection.
    pub record_fields_by_owner: HashMap<SymbolId, HashMap<String, FieldId>>,
    pub layout: SemanticLayoutFacts,
    pub routine_signatures: HashMap<String, SemanticCallableSignature>,
    /// Authoritative callable facts keyed by the declaration identity. The
    /// name-keyed table above remains a legacy/debug compatibility projection.
    pub routine_signatures_by_symbol: HashMap<SymbolId, SemanticCallableSignature>,
    pub constants: HashMap<SymbolId, ConstValue>,
    pub real_constants: HashMap<SymbolId, RealConstValue>,
    /// Exact numeric backing addresses for sized arrays whose initializer was
    /// proven to be a compile-time scalar expression.
    pub fixed_array_backing_addresses: HashMap<SymbolId, u16>,
    /// Folded intrinsic results, keyed by the semantic scope and
    /// source expression. SemIR consumes these as ordinary constants.
    intrinsic_values: HashMap<ExpressionSite, ConstValue>,
    /// Authoritative array-place shape at a source site, not an observation.
    array_place_types: HashMap<ExpressionSite, ArrayType>,
    /// Proven subobject relocations; never recover their offsets from source in a backend.
    static_subobject_addresses: HashMap<ExpressionSite, static_addresses::StaticSubobjectAddress>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct ExpressionSite {
    scope: ScopeId,
    start: usize,
    end: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LayoutIntrinsic {
    SizeOf,
    Elements,
    AlignOf,
    OffsetOf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticModuleScope {
    pub id: ModuleId,
    pub path: ModulePath,
    pub scope: ScopeId,
    public_symbols: BTreeMap<String, SymbolId>,
    module_aliases: BTreeMap<String, ModuleId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModuleMemberResolution {
    Public(SymbolId),
    Private(SymbolId),
    Absent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemanticNameResolution {
    Symbol(SymbolId),
    PrivateMember { module: ModuleId, symbol: SymbolId },
    MissingMember { module: ModuleId },
    Unknown,
}

impl SemanticModel {
    pub fn module(&self, id: ModuleId) -> Option<&SemanticModuleScope> {
        self.modules.iter().find(|module| module.id == id)
    }

    pub fn resolve_module_member(&self, module_id: ModuleId, name: &str) -> ModuleMemberResolution {
        let Some(module) = self.module(module_id) else {
            return ModuleMemberResolution::Absent;
        };
        if let Some(symbol) = module.public_symbol(name) {
            return ModuleMemberResolution::Public(symbol);
        }
        self.symbols
            .lookup_exact(module.scope, name)
            .map(ModuleMemberResolution::Private)
            .unwrap_or(ModuleMemberResolution::Absent)
    }

    pub fn resolve_name(&self, scope: ScopeId, name: &QualifiedName) -> SemanticNameResolution {
        resolve_semantic_name(&self.symbols, &self.modules, scope, name)
    }

    pub fn lexical_block(
        &self,
        routine: SymbolId,
        syntax_id: LexicalBlockSyntaxId,
    ) -> Option<&SemanticLexicalBlock> {
        self.lexical_blocks
            .iter()
            .find(|block| block.routine == routine && block.syntax_id == syntax_id)
    }

    pub(crate) fn intrinsic_value(&self, scope: ScopeId, span: Span) -> Option<ConstValue> {
        self.intrinsic_values
            .get(&ExpressionSite::new(scope, span))
            .copied()
    }
}

impl ExpressionSite {
    const fn new(scope: ScopeId, span: Span) -> Self {
        Self {
            scope,
            start: span.start,
            end: span.end,
        }
    }
}

impl SemanticModuleScope {
    pub fn public_symbol(&self, name: &str) -> Option<SymbolId> {
        self.public_symbols.get(&normalize_name(name)).copied()
    }

    pub fn module_alias(&self, name: &str) -> Option<ModuleId> {
        self.module_aliases.get(&normalize_name(name)).copied()
    }

    pub fn public_symbols(&self) -> impl Iterator<Item = (&str, SymbolId)> {
        self.public_symbols
            .iter()
            .map(|(name, symbol)| (name.as_str(), *symbol))
    }

    pub fn module_aliases(&self) -> impl Iterator<Item = (&str, ModuleId)> {
        self.module_aliases
            .iter()
            .map(|(name, module)| (name.as_str(), *module))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConstValue {
    pub ty: ScalarType,
    pub bits: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RealConstValue {
    pub source: NumberLiteral,
    pub value: AtariReal,
}

impl ConstValue {
    pub fn cast(self, ty: ScalarType) -> Self {
        self.cast_for_layout(ty, TargetLayout::default())
    }

    fn cast_for_layout(self, ty: ScalarType, layout: TargetLayout) -> Self {
        Self { ty, bits: exact_const_value(self) as u64 & scalar_mask_for_layout(ty, layout) }
    }
    pub fn value_type(self) -> ValueType {
        ValueType::scalar(self.ty)
    }

    pub fn number_literal(self) -> NumberLiteral {
        let kind = match self.ty {
            ScalarType::Byte | ScalarType::Char => NumberKind::Byte,
            ScalarType::Card => NumberKind::Card,
            ScalarType::Int => NumberKind::Int,
            ScalarType::LongInt => NumberKind::LongInt,
            ScalarType::LongCard => NumberKind::LongCard,
            ScalarType::Address | ScalarType::Size => NumberKind::Card,
        };
        let text = match self.ty.width_bytes() {
            1 => format!("${:02X}", self.bits as u8),
            2 => format!("${:04X}", self.bits),
            _ => format!("${:08X}", self.bits),
        };
        NumberLiteral {
            text,
            kind,
            value: Some(self.bits),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoutineScope {
    pub name: String,
    pub scope: ScopeId,
    pub symbol: Option<SymbolId>,
    pub module: Option<ModuleId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticLexicalBlock {
    pub syntax_id: LexicalBlockSyntaxId,
    pub scope: ScopeId,
    pub parent: ScopeId,
    pub routine: SymbolId,
    pub module: Option<ModuleId>,
    pub depth: usize,
    pub ordinal: u32,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FieldId(pub usize);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticField {
    pub id: FieldId,
    pub owner: SymbolId,
    pub name: String,
    pub ty: ValueType,
    pub storage: RecordFieldStorage,
    /// Complete field extent, not just the array element width.
    pub size: u32,
    pub alignment: u32,
    pub offset: u32,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FieldDescriptorFacts {
    id: FieldId,
    owner: SymbolId,
    ty: ValueType,
    offset: u32,
}

/// Source-visible declarations only. Compiler-generated storage, such as loop
/// caches, must be represented by codegen/layout temps instead of SymbolIds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolTable {
    pub scopes: Vec<Scope>,
    pub symbols: Vec<Symbol>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    pub kind: ScopeKind,
    pub parent: Option<ScopeId>,
    symbols: HashMap<String, SymbolId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeKind {
    Builtin,
    Global,
    Module(ModuleId),
    Routine,
    LexicalBlock,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LookupStage {
    Local,
    Module,
    Global,
    Builtin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedSymbol {
    pub id: SymbolId,
    pub stage: LookupStage,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbol {
    pub name: String,
    pub class: SymbolClass,
    pub ty: Option<ValueType>,
    pub is_volatile: bool,
    /// Source binding immutability; does not make pointed-to memory read-only.
    pub is_immutable: bool,
    pub scope: ScopeId,
    pub defining_module: Option<ModuleId>,
    pub visibility: Visibility,
    /// Stable, case-folded identity used below source-level name resolution.
    pub canonical_qualified_key: String,
    /// Readable defining name retained for diagnostics, maps, and listings.
    pub qualified_name: String,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SymbolId(pub usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ScopeId(pub usize);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SymbolClass {
    Generator,
    Data,
    BuiltinProc,
    BuiltinFunc,
    Define,
    Const,
    Type,
    Record,
    Var,
    Array,
    Param,
    Proc,
    Func,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValueType {
    pub base: ValueTypeBase,
    pub pointer: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValueTypeBase {
    /// Canonical read-only byte view; always represented as a data pointer.
    CString,
    Fund(FundType),
    Enum(EnumIdentity),
    Real,
    Named(AggregateIdentity),
    Callable(Box<CallableType>),
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpressionObservation {
    pub span: Span,
    pub class: ExprClass,
    pub ty: Option<ValueType>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExprClass {
    Unknown,
    Value,
    LValue,
    Callable,
    Condition,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticCallableSignature {
    pub kind: RoutineKind,
    pub params: Vec<ValueType>,
    pub variadic: Option<ValueType>,
    pub return_type: Option<ValueType>,
    pub source: SemanticCallableSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemanticCallableSource {
    User,
    Resident,
    Runtime,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoutineControlFlowFacts {
    pub may_fall_through: bool,
    pub always_returns: bool,
    pub contains_return: bool,
    pub contains_exit: bool,
    pub contains_loop: bool,
    pub max_loop_depth: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StmtFlowFacts {
    pub may_continue: bool,
    pub may_return: bool,
    pub always_returns: bool,
    pub may_exit_loop: bool,
    pub contains_loop: bool,
    pub max_loop_depth: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SemanticOptions {
    pub compile_time_generators: bool,
    /// Modern Atari MIR6502 typed result checks and local error handlers.
    pub typed_error_propagation: bool,
    /// Constant parameters and specialized source routines.
    pub generic_parameters: bool,
    /// Modern integer/enum IF values, independent of CASE statement support.
    pub if_expressions: bool,
    /// Modern integer/enum CASE values; variant selectors remain staged.
    pub case_expressions: bool,
    pub let_bindings: bool,
    /// Contextually typed NULL values in the modern profile.
    pub null_values: bool,
    /// Modern-profile CASE statements; independent of enum support.
    pub case_statements: bool,
    /// Modern-profile nominal BYTE enums; independent of CASE support.
    pub enum_types: bool,
    pub native_real: bool,
    pub lexical_blocks: bool,
    pub comparison_values: bool,
    /// Modern-profile fixed-length arrays stored inline inside records.
    pub embedded_record_arrays: bool,
    /// Modern-profile fixed multidimensional arrays.
    pub multidimensional_arrays: bool,
    /// Staged aggregate extensions. Not exposed as command-line switches.
    #[doc(hidden)]
    pub algebraic_types: AlgebraicTypeCapabilities,
    pub target: TargetId,
}

impl SemanticOptions {
    pub const fn modern() -> Self {
        Self {
            compile_time_generators: true,
            typed_error_propagation: true,
            generic_parameters: true,
            if_expressions: true,
            case_expressions: true,
            let_bindings: true,
            null_values: true,
            case_statements: true,
            enum_types: true,
            native_real: true,
            lexical_blocks: true,
            comparison_values: true,
            embedded_record_arrays: true,
            multidimensional_arrays: true,
            algebraic_types: AlgebraicTypeCapabilities {
                aggregate_values: true,
                variants: true,
                aggregate_calls: true,
                indirect_aggregate_calls: true,
                generic_types: true,
                case_guards: true,
                unions: true,
            },
            target: TargetId::Atari6502,
        }
    }

    pub const fn with_target(mut self, target: TargetId) -> Self {
        self.target = target;
        self.generic_parameters &= matches!(target, TargetId::Atari6502);
        self.typed_error_propagation &= matches!(target, TargetId::Atari6502);
        self
    }
}

pub fn analyze(program: &Program) -> Result<SemanticModel, Vec<Diagnostic>> {
    analyze_with_options(program, SemanticOptions::default())
}

pub fn analyze_with_options(
    program: &Program,
    options: SemanticOptions,
) -> Result<SemanticModel, Vec<Diagnostic>> {
    if let SourceUnitKind::Named(module) = &program.source_kind {
        return Err(vec![Diagnostic::new(
            module.span,
            "named-module semantic resolution is not implemented yet",
        )]);
    }

    let mut analyzer = Analyzer::with_options(options);
    analyzer.seed_builtins();
    analyzer.analyze_program(program);

    analyzer.finish()
}

pub fn analyze_compilation(
    compilation: &LoadedCompilation,
) -> Result<SemanticModel, Vec<Diagnostic>> {
    analyze_compilation_with_options(compilation, SemanticOptions::default())
}

pub fn analyze_compilation_with_options(
    compilation: &LoadedCompilation,
    options: SemanticOptions,
) -> Result<SemanticModel, Vec<Diagnostic>> {
    if matches!(
        compilation.root_module().program.source_kind,
        SourceUnitKind::Legacy
    ) {
        let mut analyzer = Analyzer::with_options(options);
        analyzer.seed_builtins();
        analyzer.analyze_legacy_compilation(compilation);
        return analyzer.finish();
    }

    let mut analyzer = Analyzer::with_options(options);
    analyzer.seed_builtins();
    analyzer.analyze_named_compilation(compilation);
    analyzer.finish()
}

impl Analyzer {
    fn finish(mut self) -> Result<SemanticModel, Vec<Diagnostic>> {
        self.check_routine_instances();
        if !self.diagnostics.is_empty() {
            return Err(self.diagnostics);
        }

        let layout = SemanticLayoutFacts::build(
            &self.symbols,
            &self.array_symbols,
            &self.array_lengths,
            &self.array_shapes,
            &self.fields,
            &self.aggregate_kinds,
            TargetLayout::for_target(self.options.target),
        );
        let target_layout = TargetLayout::for_target(self.options.target);
        let size_limit = integer_value_limit(target_layout.size_integer_bits);
        let address_limit = integer_value_limit(target_layout.address_bits);
        let object_limit = size_limit.min(address_limit);
        for record in &layout.records {
            if u64::from(record.size) > object_limit {
                self.diagnostics.push(Diagnostic::new(
                    record.span,
                    format!(
                        "record `{}` requires {} bytes, exceeding the target object limit of {object_limit}",
                        record.name, record.size
                    ),
                ));
            }
        }
        for array in &layout.arrays {
            let Some(length) = array.length else {
                continue;
            };
            if u64::from(length) > size_limit {
                self.diagnostics.push(Diagnostic::new(
                    array.span,
                    format!(
                        "array `{}` has {length} elements, exceeding the target SIZE limit of {size_limit}",
                        array.name
                    ),
                ));
                continue;
            }
            match array.storage_size {
                Some(storage_size) if u64::from(storage_size) <= object_limit => {}
                Some(storage_size) => self.diagnostics.push(Diagnostic::new(
                    array.span,
                    format!(
                        "array `{}` requires {storage_size} bytes, exceeding the target object limit of {object_limit}",
                        array.name
                    ),
                )),
                None => self.diagnostics.push(Diagnostic::new(
                    array.span,
                    format!("array `{}` storage size overflows the compiler layout model", array.name),
                )),
            }
            if array.shape.rank() > 1
                && let Some(&base) = self.fixed_array_backing_addresses.get(&array.symbol)
                && let Some(size) = array.storage_size
                && u64::from(base) + u64::from(size) > address_limit + 1
            {
                self.diagnostics.push(Diagnostic::new(array.span,
                    "multidimensional fixed array endpoint exceeds the target address space"));
            }
        }
        for (owner, review) in &self.callee_reviews {
            if let Some(signature) = self.routines_by_symbol.get(owner) {
                let widths: Vec<_> = signature.params.iter().map(|p| p.value_width_bytes_for_layout(target_layout).unwrap_or(0)).collect();
                if !review.valid_buffer_signature(&widths) {
                    self.diagnostics.push(Diagnostic::new(self.symbols.symbols[owner.0].span, "invalid reviewed pointer or count parameter"));
                }
            }
            for range in review.facts.reads.iter().chain(&review.facts.writes).flatten() {
                if let Some(id) = range.global && !layout.array_for_symbol(id)
                    .and_then(|array| array.storage_size).is_some_and(|size| u32::from(range.end) < size) {
                    self.diagnostics.push(Diagnostic::new(self.symbols.symbols[owner.0].span,
                        format!("reviewed footprint exceeds the known extent of {}", self.symbols.symbols[id.0].name)));
                }
            }
        }
        if !self.diagnostics.is_empty() {
            return Err(self.diagnostics);
        }
        Ok(SemanticModel {
            expanded_initializers: self.expanded_initializers,
            data_initializers: self.data_initializers,
            enums: self.enums,
            variants: self.variants,
            generics: self.generics,
            resolved_casts: self.resolved_casts,
            null_pointer_types: self.null_pointer_types,
            for_step_constants: self.for_step_constants,
            case_labels: self.case_labels,
            target_layout,
            symbols: self.symbols,
            modules: self.modules,
            expression_observations: self.expression_observations,
            callee_reviews: self.callee_reviews,
            routine_scopes: self.routine_scopes,
            lexical_blocks: self.lexical_blocks,
            array_symbols: self.array_symbols,
            array_lengths: self.array_lengths,
            array_shapes: self.array_shapes,
            rebound_arrays: self.rebound_arrays,
            fields: self.fields,
            field_lookup: self.field_lookup,
            record_fields_by_owner: self.record_fields_by_owner,
            layout,
            routine_signatures: self.routines,
            routine_signatures_by_symbol: self.routines_by_symbol,
            constants: self.constants,
            real_constants: self.real_constants,
            fixed_array_backing_addresses: self.fixed_array_backing_addresses,
            intrinsic_values: self.intrinsic_values,
            array_place_types: self.array_place_types,
            static_subobject_addresses: self.static_subobject_addresses,
        })
    }
}

struct Analyzer {
    generators: HashMap<SymbolId, ir::generators::Body>,
    expanded_initializers: HashMap<SymbolId, Expr>,
    handler_flow: Option<propagation::HandlerFlow>,
    in_layout_query: bool,
    in_generator_expression: bool,
    data_initializers: HashMap<SymbolId, ir::SemDataInitializer>,
    enums: EnumFacts,
    variants: VariantFacts,
    aggregate_kinds: HashMap<SymbolId, AggregateKind>,
    generics: GenericTypeFacts,
    resolved_casts: HashMap<ExpressionSite, ValueType>,
    null_pointer_types: HashMap<ExpressionSite, ValueType>,
    for_step_constants: HashMap<ExpressionSite, ConstValue>,
    case_labels: HashMap<ExpressionSite, case::CaseLabels>,
    options: SemanticOptions,
    symbols: SymbolTable,
    builtin_scope: ScopeId,
    global_scope: ScopeId,
    modules: Vec<SemanticModuleScope>,
    active_module: Option<ModuleId>,
    active_routine: Option<String>,
    active_routine_symbol: Option<SymbolId>,
    active_lexical_path: Vec<u32>,
    routines: HashMap<String, SemanticCallableSignature>,
    routines_by_symbol: HashMap<SymbolId, SemanticCallableSignature>,
    static_initializer_targets: HashMap<String, SymbolClass>,
    retargeted_routine_names: HashSet<String>,
    callee_reviews: HashMap<SymbolId, crate::callee6502::Review<SymbolId>>,
    routine_scopes: Vec<RoutineScope>,
    lexical_blocks: Vec<SemanticLexicalBlock>,
    array_symbols: HashSet<SymbolId>,
    array_lengths: HashMap<SymbolId, u32>,
    // Omitted bounds on ordinary lists retain their unsized descriptor and
    // rebindable base. Only layout queries refer to the initial element count.
    literal_array_counts: HashMap<SymbolId, u32>,
    // Single-source declarations are evaluated in place, outside the
    // named-module dependency resolver.
    inferring_array: Option<SymbolId>,
    #[cfg(test)]
    generator_invocations: usize,
    array_shapes: HashMap<SymbolId, ArrayShape>,
    fields: Vec<SemanticField>,
    field_lookup: HashMap<String, HashMap<String, FieldId>>,
    record_fields_by_owner: HashMap<SymbolId, HashMap<String, FieldId>>,
    diagnostics: Vec<Diagnostic>,
    expression_observations: Vec<ExpressionObservation>,
    constants: HashMap<SymbolId, ConstValue>,
    real_constants: HashMap<SymbolId, RealConstValue>,
    fixed_array_backing_addresses: HashMap<SymbolId, u16>,
    layout_intrinsics: HashMap<SymbolId, LayoutIntrinsic>,
    intrinsic_values: HashMap<ExpressionSite, ConstValue>,
    array_place_types: HashMap<ExpressionSite, ArrayType>,
    static_subobject_addresses: HashMap<ExpressionSite, static_addresses::StaticSubobjectAddress>,
    named_layout_declarations: declarations::NamedLayoutDeclarations,
    static_array_backings: HashSet<SymbolId>,
    rebound_arrays: HashSet<SymbolId>,
}

#[derive(Clone, Copy)]
struct ControlContext<'a> {
    loop_depth: usize,
    routine_kind: Option<&'a RoutineKind>,
}

impl<'a> ControlContext<'a> {
    fn routine(routine_kind: &'a RoutineKind) -> Self {
        Self {
            loop_depth: 0,
            routine_kind: Some(routine_kind),
        }
    }

    fn global() -> Self {
        Self {
            loop_depth: 0,
            routine_kind: None,
        }
    }

    fn inside_loop(self) -> Self {
        Self {
            loop_depth: self.loop_depth + 1,
            ..self
        }
    }
}

impl Analyzer {
    #[cfg(test)]
    fn new() -> Self {
        Self::with_options(SemanticOptions::default())
    }

    fn with_options(options: SemanticOptions) -> Self {
        let mut symbols = SymbolTable {
            scopes: Vec::new(),
            symbols: Vec::new(),
        };
        let builtin_scope = symbols.add_scope(ScopeKind::Builtin, None);
        let global_scope = symbols.add_scope(ScopeKind::Global, Some(builtin_scope));

        Self {
            options,
            generators: HashMap::new(),
            expanded_initializers: HashMap::new(),
            data_initializers: HashMap::new(),
            enums: EnumFacts::default(),
            handler_flow: None,
            in_layout_query: false,
            in_generator_expression: false,
            variants: VariantFacts::default(),
            aggregate_kinds: HashMap::new(),
            generics: GenericTypeFacts::default(),
            resolved_casts: HashMap::new(),
            null_pointer_types: HashMap::new(),
            for_step_constants: HashMap::new(),
            case_labels: HashMap::new(),
            symbols,
            builtin_scope,
            global_scope,
            modules: Vec::new(),
            active_module: None,
            active_routine: None,
            active_routine_symbol: None,
            active_lexical_path: Vec::new(),
            routines: HashMap::new(),
            routines_by_symbol: HashMap::new(),
            static_initializer_targets: HashMap::new(),
            retargeted_routine_names: HashSet::new(),
            callee_reviews: HashMap::new(),
            routine_scopes: Vec::new(),
            lexical_blocks: Vec::new(),
            array_symbols: HashSet::new(),
            array_lengths: HashMap::new(),
            literal_array_counts: HashMap::new(),
            inferring_array: None,
            #[cfg(test)]
            generator_invocations: 0,
            array_shapes: HashMap::new(),
            fields: Vec::new(),
            field_lookup: HashMap::new(),
            record_fields_by_owner: HashMap::new(),
            diagnostics: Vec::new(),
            expression_observations: Vec::new(),
            constants: HashMap::new(),
            real_constants: HashMap::new(),
            fixed_array_backing_addresses: HashMap::new(),
            layout_intrinsics: HashMap::new(),
            intrinsic_values: HashMap::new(),
            array_place_types: HashMap::new(),
            static_subobject_addresses: HashMap::new(),
            named_layout_declarations: declarations::NamedLayoutDeclarations::default(),
            static_array_backings: HashSet::new(),
            rebound_arrays: HashSet::new(),
        }
    }

    fn seed_builtins(&mut self) {
        self.declare(
            self.builtin_scope,
            "STRING".to_string(),
            SymbolClass::Type,
            None,
            Span::new(0, 0),
        );

        if self.options.native_real {
            self.declare(
                self.builtin_scope,
                "REAL".to_string(),
                SymbolClass::Type,
                Some(ValueType::real()),
                Span::new(0, 0),
            );
        }

        self.seed_resident_interface();

        for (name, intrinsic) in [
            ("SIZEOF", LayoutIntrinsic::SizeOf),
            ("ELEMENTS", LayoutIntrinsic::Elements),
            ("ALIGNOF", LayoutIntrinsic::AlignOf),
            ("OFFSETOF", LayoutIntrinsic::OffsetOf),
        ] {
            let Some(symbol_id) = self.declare(
                self.builtin_scope,
                name.to_string(),
                SymbolClass::BuiltinFunc,
                Some(fund_value(FundType::Size)),
                Span::new(0, 0),
            ) else {
                continue;
            };
            self.layout_intrinsics.insert(symbol_id, intrinsic);
            self.remember_routine_signature(
                symbol_id,
                SemanticCallableSignature {
                    kind: RoutineKind::Func {
                        return_type: Box::new(fund_type_ref(FundType::Size)),
                    },
                    params: Vec::new(),
                    variadic: None,
                    return_type: Some(fund_value(FundType::Size)),
                    source: SemanticCallableSource::Unknown,
                },
            );
        }

        for variable in RESIDENT_VARIABLES {
            let class = match variable.kind {
                ResidentVariableKind::Byte => SymbolClass::Var,
                ResidentVariableKind::ByteArray { .. } => SymbolClass::Array,
            };
            if let Some(symbol_id) = self.declare(
                self.builtin_scope,
                variable.name.to_string(),
                class,
                Some(fund_value(FundType::Byte)),
                Span::new(0, 0),
            ) && matches!(variable.kind, ResidentVariableKind::ByteArray { .. })
            {
                self.array_symbols.insert(symbol_id);
            }
        }
    }

    fn seed_resident_interface(&mut self) {
        let program = match crate::runtime_bindings::parse_sys_interface() {
            Ok(program) => program,
            Err(diagnostics) => {
                self.diagnostics.extend(diagnostics);
                return;
            }
        };

        for item in program.modules.iter().flat_map(|module| &module.items) {
            let Item::Routine(routine) = item else {
                continue;
            };
            if !routine.is_external || routine.visibility != Visibility::Public {
                continue;
            }
            // Modern SYS extensions must not reserve new routine names
            // in the compatibility prelude. These members are qualified-only,
            // installed through MODULE SYS rather than the legacy prelude.
            if is_qualified_only_sys_extension(&routine.name) {
                continue;
            }
            let (class, ty) = match &routine.kind {
                RoutineKind::Proc => (SymbolClass::BuiltinProc, None),
                RoutineKind::Func { return_type } => (
                    SymbolClass::BuiltinFunc,
                    Some(ValueType::from_type_ref(return_type)),
                ),
            };
            let Some(symbol_id) = self.declare(
                self.builtin_scope,
                routine.name.clone(),
                class,
                ty,
                routine.span,
            ) else {
                continue;
            };
            let mut signature = SemanticCallableSignature::from_routine(routine);
            signature.source = SemanticCallableSource::Resident;
            self.remember_routine_signature(symbol_id, signature);
        }
    }

    fn remember_routine_signature(
        &mut self,
        symbol_id: SymbolId,
        signature: SemanticCallableSignature,
    ) {
        let key = self.symbols.symbols[symbol_id.0]
            .canonical_qualified_key
            .clone();
        self.routines.insert(key, signature.clone());
        self.routines_by_symbol.insert(symbol_id, signature);
    }

    fn validate_pipeline_profile(&mut self, program: &Program) {
        if !self.options.let_bindings && let Some(span) = program.first_pipeline {
            self.diagnostics.push(Diagnostic::new(span, "|> requires the modern profile"));
        }
    }

    fn analyze_program(&mut self, program: &Program) {
        self.validate_pipeline_profile(program);
        self.predeclare_aggregate_types(self.global_scope,
            program.modules.iter().flat_map(|module| &module.items).filter_map(|item| {
                if let Item::Declaration(decl) = item { Some(decl) } else { None }
            }),
        );
        self.retargeted_routine_names = collect_retargeted_routine_names(program);
        self.static_initializer_targets = collect_static_initializer_targets(program);
        for item in program.modules.iter().flat_map(|module| &module.items) {
            if let Item::Data(data) = item {
                self.declare(self.global_scope, data.name.clone(), SymbolClass::Data,
                    Some(fund_value(FundType::Byte)), data.span);
            }
        }
        for module in &program.modules {
            self.analyze_module(module);
        }
        for item in program.modules.iter().flat_map(|module| &module.items) {
            if let Item::Data(data) = item { self.analyze_data(self.global_scope, data); }
        }
        self.validate_program_origin(self.global_scope, program);
    }

    fn analyze_named_compilation(&mut self, compilation: &LoadedCompilation) {
        self.allocate_module_scopes(compilation);
        if self.modules.len() != compilation.modules.len() {
            return;
        }
        self.install_sys_layout_intrinsics();

        // Allocate every defining SymbolId before USE clauses or bodies are
        // resolved. This is the semantic interface boundary: aliases always
        // refer to an existing identity and never copy a declaration.
        for loaded in &compilation.modules {
            self.collect_named_module_identities(loaded.id, &loaded.program);
        }
        self.install_named_uses(compilation);

        // Dependencies precede users. Constants, record layouts, and callable
        // signatures are therefore available when a using module is
        // validated, while source order remains irrelevant to routine bodies.
        for module_id in &compilation.graph_order {
            let program = &compilation.modules[module_id.0 as usize].program;
            self.resolve_named_module_declarations(*module_id, program);
        }
        for module_id in &compilation.graph_order {
            let program = &compilation.modules[module_id.0 as usize].program;
            self.resolve_named_module_bodies(*module_id, program);
        }
        self.reject_dependency_origins(compilation);
        let root = compilation.root_module();
        self.validate_program_origin(self.module_scope(root.id), &root.program);
    }

    fn analyze_legacy_compilation(&mut self, compilation: &LoadedCompilation) {
        for loaded in &compilation.modules {
            if loaded.id == compilation.root {
                // Keep ModuleId-to-index alignment while the implicit named
                // prelude is analyzed. The placeholder is removed before the
                // public semantic model is returned; legacy declarations
                // continue to live in the ordinary global scope.
                self.modules.push(SemanticModuleScope {
                    id: loaded.id,
                    path: ModulePath::new(vec!["<legacy-root>".to_string()], loaded.source_span),
                    scope: self.symbols.global_scope(),
                    public_symbols: BTreeMap::new(),
                    module_aliases: BTreeMap::new(),
                });
            } else if let Some(path) = loaded.declared_path.clone() {
                let scope = self
                    .symbols
                    .add_scope(ScopeKind::Module(loaded.id), Some(self.builtin_scope));
                self.modules.push(SemanticModuleScope {
                    id: loaded.id,
                    path,
                    scope,
                    public_symbols: BTreeMap::new(),
                    module_aliases: BTreeMap::new(),
                });
            } else {
                self.diagnostics.push(Diagnostic::new(
                    loaded.source_span,
                    "a legacy compilation dependency must declare a named module",
                ));
            }
        }
        if self.modules.len() != compilation.modules.len() {
            return;
        }
        self.install_sys_layout_intrinsics();

        for loaded in &compilation.modules {
            if loaded.id != compilation.root {
                self.collect_named_module_identities(loaded.id, &loaded.program);
            }
        }
        self.install_named_uses(compilation);
        for module_id in &compilation.graph_order {
            if *module_id != compilation.root {
                let program = &compilation.modules[module_id.0 as usize].program;
                self.resolve_named_module_declarations(*module_id, program);
            }
        }
        for module_id in &compilation.graph_order {
            if *module_id != compilation.root {
                let program = &compilation.modules[module_id.0 as usize].program;
                self.resolve_named_module_bodies(*module_id, program);
            }
        }

        self.reject_dependency_origins(compilation);

        self.analyze_program(&compilation.root_module().program);
        self.modules.retain(|module| module.id != compilation.root);
    }

    fn reject_dependency_origins(&mut self, compilation: &LoadedCompilation) {
        for loaded in &compilation.modules {
            if loaded.id != compilation.root
                && let Some(origin) = &loaded.program.origin
            {
                self.diagnostics.push(Diagnostic::new(
                    origin.span,
                    "ORG is program placement metadata and is only allowed in the root source module",
                ));
            }
        }
    }

    fn validate_program_origin(&mut self, scope: ScopeId, program: &Program) {
        let Some(origin) = &program.origin else {
            return;
        };
        let expression = self.lower_expr(scope, &origin.address);
        if let Err(message) = self.evaluate_const_expr(&expression) {
            self.diagnostics.push(Diagnostic::new(
                origin.address.span,
                format!("ORG address must be a compile-time scalar constant: {message}"),
            ));
        }
    }

    fn allocate_module_scopes(&mut self, compilation: &LoadedCompilation) {
        for loaded in &compilation.modules {
            let Some(path) = loaded.declared_path.clone() else {
                self.diagnostics.push(Diagnostic::new(
                    loaded.source_span,
                    "a named compilation cannot contain a legacy source unit",
                ));
                continue;
            };
            let scope = self
                .symbols
                .add_scope(ScopeKind::Module(loaded.id), Some(self.builtin_scope));
            self.modules.push(SemanticModuleScope {
                id: loaded.id,
                path,
                scope,
                public_symbols: BTreeMap::new(),
                module_aliases: BTreeMap::new(),
            });
        }
    }

    fn install_sys_layout_intrinsics(&mut self) {
        let Some(module_index) = self
            .modules
            .iter()
            .position(|module| module.path.canonical_name() == "sys")
        else {
            return;
        };
        let module_id = self.modules[module_index].id;
        let scope = self.modules[module_index].scope;
        let module_path = self.modules[module_index].path.clone();
        let intrinsics = self.layout_intrinsics.keys().copied().collect::<Vec<_>>();

        for symbol_id in intrinsics {
            let name = self.symbols.symbols[symbol_id.0].name.clone();
            if let Err(existing) = self.symbols.bind_alias(scope, name.clone(), symbol_id)
                && existing != symbol_id
            {
                self.diagnostics.push(Diagnostic::new(
                    self.symbols.symbols[existing.0].span,
                    format!("SYS layout intrinsic `{name}` conflicts with a declaration"),
                ));
                continue;
            }
            self.modules[module_index]
                .public_symbols
                .insert(normalize_name(&name), symbol_id);
            let symbol = &mut self.symbols.symbols[symbol_id.0];
            symbol.defining_module = Some(module_id);
            symbol.visibility = Visibility::Public;
            symbol.canonical_qualified_key = format!(
                "{}::{}",
                module_path.canonical_name(),
                name.to_ascii_lowercase()
            );
            symbol.qualified_name = format!("{}.{}", module_path.display_name(), name);
        }
    }

    fn collect_named_module_identities(&mut self, module_id: ModuleId, program: &Program) {
        let scope = self.module_scope(module_id);
        for region in &program.modules {
            for item in &region.items {
                match item {
                    Item::Data(data) => { self.declare_module_symbol(module_id, scope, data.name.clone(),
                        SymbolClass::Data, Some(fund_value(FundType::Byte)), data.visibility, data.span); }
                    Item::Define(define) => {
                        for entry in &define.entries {
                            self.declare_module_symbol(
                                module_id,
                                scope,
                                entry.name.clone(),
                                SymbolClass::Define,
                                None,
                                Visibility::Private,
                                entry.span,
                            );
                        }
                    }
                    Item::Declaration(decl) => {
                        self.collect_named_declaration(module_id, scope, decl)
                    }
                    Item::Generator(generator) => {
                        self.declare_module_symbol(module_id, scope, generator.name.clone(),
                            SymbolClass::Generator, None, generator.visibility, generator.span);
                    }
                    Item::Routine(routine) => {
                        let class = match &routine.kind {
                            RoutineKind::Proc => SymbolClass::Proc,
                            RoutineKind::Func { .. } => SymbolClass::Func,
                        };
                        if !routine.parameters.is_empty() {
                            if let Some(id) = self.declare_module_symbol(
                                module_id, scope, routine.name.clone(), class, None,
                                routine.visibility, routine.span,
                            ) {
                                self.register_template(scope, Some(module_id), id, routine);
                            }
                            continue;
                        }
                        let ty = match &routine.kind {
                            RoutineKind::Proc => None,
                            RoutineKind::Func { return_type } => {
                                Some(self.value_type_from_type_ref(scope, return_type))
                            }
                        };
                        let symbol_id = self
                            .coalesce_sys_compatibility_routine(module_id, scope, routine)
                            .or_else(|| {
                                self.declare_module_symbol(
                                    module_id,
                                    scope,
                                    routine.name.clone(),
                                    class,
                                    ty,
                                    routine.visibility,
                                    routine.span,
                                )
                            });
                        if let Some(symbol_id) = symbol_id {
                            self.remember_routine_signature(
                                symbol_id,
                                self.resolved_routine_signature(scope, routine),
                            );
                        }
                    }
                    Item::Include(_)
                    | Item::Set(_)
                    | Item::Unsupported { .. }
                    | Item::Statement(_) => {}
                }
            }
        }
    }

    fn coalesce_sys_compatibility_routine(
        &mut self,
        module_id: ModuleId,
        scope: ScopeId,
        routine: &Routine,
    ) -> Option<SymbolId> {
        let module = &self.modules[module_id.0 as usize];
        if module.path.canonical_name() != "sys" || !routine.is_external {
            return None;
        }
        let symbol_id = self
            .symbols
            .lookup_exact(self.builtin_scope, &routine.name)?;
        let compatible = matches!(
            (&self.symbols.symbols[symbol_id.0].class, &routine.kind),
            (SymbolClass::BuiltinProc, RoutineKind::Proc)
                | (SymbolClass::BuiltinFunc, RoutineKind::Func { .. })
        );
        if !compatible {
            self.diagnostics.push(Diagnostic::new(
                routine.span,
                format!(
                    "SYS external `{}` conflicts with its compatibility-prelude kind",
                    routine.name
                ),
            ));
            return Some(symbol_id);
        }
        if let Err(existing) = self
            .symbols
            .bind_alias(scope, routine.name.clone(), symbol_id)
            && existing != symbol_id
        {
            self.diagnostics.push(Diagnostic::new(
                routine.span,
                format!("duplicate SYS external `{}`", routine.name),
            ));
            return Some(symbol_id);
        }

        let module_path = self.modules[module_id.0 as usize].path.clone();
        let symbol = &mut self.symbols.symbols[symbol_id.0];
        match &routine.kind {
            RoutineKind::Proc => {
                symbol.class = SymbolClass::Proc;
                symbol.ty = None;
            }
            RoutineKind::Func { return_type } => {
                symbol.class = SymbolClass::Func;
                symbol.ty = Some(ValueType::from_type_ref(return_type));
            }
        }
        symbol.defining_module = Some(module_id);
        symbol.visibility = routine.visibility;
        symbol.canonical_qualified_key = format!(
            "{}::{}",
            module_path.canonical_name(),
            routine.name.to_ascii_lowercase()
        );
        symbol.qualified_name = format!("{}.{}", module_path.display_name(), routine.name);
        symbol.span = routine.span;
        if routine.visibility == Visibility::Public {
            self.modules[module_id.0 as usize]
                .public_symbols
                .insert(normalize_name(&routine.name), symbol_id);
        }
        Some(symbol_id)
    }

    fn collect_named_declaration(
        &mut self,
        module_id: ModuleId,
        scope: ScopeId,
        declaration: &Decl,
    ) {
        match declaration {
            Decl::Var(declaration) => {
                let class = if declaration.storage == VarStorage::Array
                    || is_string_type_ref(&declaration.ty)
                {
                    SymbolClass::Array
                } else {
                    SymbolClass::Var
                };
                for entry in &declaration.entries {
                    if let Some(symbol_id) = self.declare_module_symbol(
                        module_id,
                        scope,
                        entry.name.clone(),
                        class.clone(),
                        Some(ValueType::from_type_ref(&declaration.ty)),
                        declaration.visibility,
                        entry.span,
                    ) {
                        self.symbols.symbols[symbol_id.0].is_volatile =
                            declaration.qualifiers.is_volatile;
                        if matches!(class, SymbolClass::Array) {
                            self.symbols.symbols[symbol_id.0].is_immutable = declaration.qualifiers.is_const_array;
                            self.array_symbols.insert(symbol_id);
                        }
                    }
                }
            }
            Decl::Const(declaration) => {
                for entry in &declaration.entries {
                    self.declare_module_symbol(
                        module_id,
                        scope,
                        entry.name.clone(),
                        SymbolClass::Const,
                        None,
                        declaration.visibility,
                        entry.span,
                    );
                }
            }
            Decl::Type(declaration) => {
                self.declare_module_symbol(
                    module_id,
                    scope,
                    declaration.name.clone(),
                    SymbolClass::Type,
                    None,
                    declaration.visibility,
                    declaration.span,
                );
            }
            Decl::Record(declaration) => {
                self.declare_module_symbol(
                    module_id,
                    scope,
                    declaration.name.clone(),
                    SymbolClass::Record,
                    None,
                    declaration.visibility,
                    declaration.span,
                );
            }
        }
    }

    fn install_named_uses(&mut self, compilation: &LoadedCompilation) {
        let module_ids = self
            .modules
            .iter()
            .map(|module| (module.path.canonical_name(), module.id))
            .collect::<HashMap<_, _>>();

        for loaded in &compilation.modules {
            let SourceUnitKind::Named(declaration) = &loaded.program.source_kind else {
                continue;
            };
            self.validate_pipeline_profile(&loaded.program);
            for use_decl in &declaration.uses {
                let Some(target_id) = module_ids.get(&use_decl.path.canonical_name()).copied()
                else {
                    self.diagnostics.push(Diagnostic::new(
                        use_decl.span,
                        format!(
                            "loaded module `{}` has no semantic identity",
                            use_decl.path.display_name()
                        ),
                    ));
                    continue;
                };
                if let Some(name) = &use_decl.selected_type {
                    if !self.options.let_bindings {
                        self.diagnostics.push(Diagnostic::new(use_decl.span, "selective type imports require the modern profile"));
                        continue;
                    }
                    let target = &self.modules[target_id.0 as usize];
                    let Some(id) = target.public_symbol(name) else {
                        self.diagnostics.push(Diagnostic::new(use_decl.span,
                            format!("module `{}` has no public type `{name}`", use_decl.path.display_name())));
                        continue;
                    };
                    if !matches!(self.symbols.symbols[id.0].class, SymbolClass::Type | SymbolClass::Record) {
                        self.diagnostics.push(Diagnostic::new(use_decl.span, format!("`{name}` is not a type")));
                        continue;
                    }
                    let owner = &self.modules[loaded.id.0 as usize];
                    if owner.module_alias(name).is_some()
                        || self.symbols.bind_alias(owner.scope, name.clone(), id).is_err()
                    {
                        self.diagnostics.push(Diagnostic::new(use_decl.span, format!("type import collision for `{name}`")));
                    }
                } else if use_decl.all {
                    self.install_use_all(loaded.id, target_id, use_decl);
                } else if let Some(alias) = &use_decl.alias {
                    self.install_module_alias(loaded.id, target_id, alias, use_decl.span);
                }
            }
        }
    }

    fn install_module_alias(
        &mut self,
        using_module: ModuleId,
        target: ModuleId,
        alias: &str,
        span: Span,
    ) {
        let key = normalize_name(alias);
        let scope = self.module_scope(using_module);
        if self.symbols.lookup_exact(scope, alias).is_some() {
            self.diagnostics.push(Diagnostic::new(
                span,
                format!(
                    "module alias `{alias}` conflicts with a declaration or name from USE ALL FROM"
                ),
            ));
            return;
        }
        let module = &mut self.modules[using_module.0 as usize];
        match module.module_aliases.get(&key).copied() {
            Some(existing) if existing == target => {}
            Some(_) => self.diagnostics.push(Diagnostic::new(
                span,
                format!("module alias `{alias}` refers to more than one module"),
            )),
            None => {
                module.module_aliases.insert(key, target);
            }
        }
    }

    fn install_use_all(&mut self, using_module: ModuleId, target: ModuleId, use_decl: &UseDecl) {
        let target_symbols = self.modules[target.0 as usize]
            .public_symbols
            .values()
            .copied()
            .collect::<Vec<_>>();
        let using_scope = self.module_scope(using_module);
        for symbol_id in target_symbols {
            let name = self.symbols.symbols[symbol_id.0].name.clone();
            let key = normalize_name(&name);
            if self.modules[using_module.0 as usize]
                .module_aliases
                .contains_key(&key)
            {
                self.diagnostics.push(Diagnostic::new(
                    use_decl.span,
                    format!("USE ALL FROM name `{name}` conflicts with a module alias"),
                ));
                continue;
            }
            match self
                .symbols
                .bind_alias(using_scope, name.clone(), symbol_id)
            {
                Ok(()) => {}
                Err(existing) if existing == symbol_id => {}
                Err(_) => self.diagnostics.push(Diagnostic::new(
                    use_decl.span,
                    format!(
                        "USE ALL FROM collision for `{name}`; the name denotes different symbols"
                    ),
                )),
            }
        }
    }

    fn resolve_named_module_declarations(&mut self, module_id: ModuleId, program: &Program) {
        let scope = self.module_scope(module_id);

        for region in &program.modules {
            for item in &region.items {
                if let Item::Define(define) = item {
                    self.validate_predeclared_define(define);
                }
            }
        }
        self.resolve_named_layout_declarations(scope, program);
        for region in &program.modules {
            for item in &region.items {
                if let Item::Declaration(Decl::Var(declaration)) = item {
                    self.validate_predeclared_var(scope, declaration);
                }
            }
        }
        // Keep completed and failed extents through ordinary variable validation.
        self.named_layout_declarations = declarations::NamedLayoutDeclarations::default();
        for region in &program.modules {
            for item in &region.items {
                if let Item::Routine(routine) = item {
                    if routine.parameters.is_empty() {
                        self.resolve_predeclared_routine_signature(scope, routine);
                    } else {
                        self.validate_routine_template(scope, routine);
                    }
                }
            }
        }
    }

    fn resolve_named_module_bodies(&mut self, module_id: ModuleId, program: &Program) {
        let scope = self.module_scope(module_id);
        self.retargeted_routine_names
            .extend(collect_retargeted_routine_names(program));
        self.static_initializer_targets
            .extend(collect_static_initializer_targets(program));
        for region in &program.modules {
            for item in &region.items {
                match item {
                    Item::Data(data) => self.analyze_data(scope, data),
                    Item::Routine(routine) => {
                        if routine.parameters.is_empty() {
                            self.analyze_routine_body(scope, Some(module_id), routine)
                        }
                    }
                    Item::Set(set) => {
                        self.lower_expr(scope, &set.address);
                        self.lower_expr(scope, &set.value);
                    }
                    _ => {}
                }
            }
        }
    }

    fn module_scope(&self, module_id: ModuleId) -> ScopeId {
        self.modules[module_id.0 as usize].scope
    }

    #[allow(clippy::too_many_arguments)]
    fn declare_module_symbol(
        &mut self,
        module_id: ModuleId,
        scope: ScopeId,
        name: String,
        class: SymbolClass,
        ty: Option<ValueType>,
        visibility: Visibility,
        span: Span,
    ) -> Option<SymbolId> {
        let module = &self.modules[module_id.0 as usize];
        let canonical_qualified_key = format!(
            "{}::{}",
            module.path.canonical_name(),
            name.to_ascii_lowercase()
        );
        let qualified_name = format!("{}.{}", module.path.display_name(), name);
        match self.symbols.declare_with_identity(
            scope,
            name.clone(),
            class,
            ty,
            span,
            Some(module_id),
            visibility,
            canonical_qualified_key,
            qualified_name,
        ) {
            Ok(id) => {
                if visibility == Visibility::Public {
                    self.modules[module_id.0 as usize]
                        .public_symbols
                        .insert(normalize_name(&name), id);
                }
                Some(id)
            }
            Err(existing) => {
                let existing = &self.symbols.symbols[existing.0];
                self.diagnostics.push(Diagnostic::new(
                    span,
                    format!(
                        "duplicate symbol `{}`; first declared as {:?}",
                        name, existing.class
                    ),
                ));
                None
            }
        }
    }

    fn analyze_module(&mut self, module: &Module) {
        for item in &module.items {
            match item {
                Item::Data(_) => {},
                Item::Define(define) => self.analyze_define(self.global_scope, define),
                Item::Declaration(decl) => self.analyze_decl(self.global_scope, decl, false),
                Item::Generator(generator) => {
                    if self.declare(self.global_scope, generator.name.clone(), SymbolClass::Generator, None, generator.span).is_some() {
                        self.bind_generator(self.global_scope, generator);
                    }
                }
                Item::Routine(routine) => {
                    self.declare_routine(self.global_scope, routine);
                    if routine.parameters.is_empty() {
                        self.analyze_routine_body(self.global_scope, None, routine);
                    }
                }
                Item::Statement(stmt) => {
                    self.analyze_stmt(self.global_scope, stmt, ControlContext::global())
                }
                Item::Include(_) | Item::Set(_) | Item::Unsupported { .. } => {}
            }
        }
    }

    fn analyze_define(&mut self, scope: ScopeId, define: &DefineDecl) {
        for entry in &define.entries {
            if define_value_contains_define_directive(&entry.value) {
                self.diagnostics.push(Diagnostic::new(
                    entry.span,
                    "nested DEFINE directives are not allowed",
                ));
            }
            self.declare(
                scope,
                entry.name.clone(),
                SymbolClass::Define,
                None,
                entry.span,
            );
        }
    }

    fn declare_routine(&mut self, scope: ScopeId, routine: &Routine) {
        let class = match &routine.kind {
            RoutineKind::Proc => SymbolClass::Proc,
            RoutineKind::Func { .. } => SymbolClass::Func,
        };
        if !routine.parameters.is_empty() {
            if let Some(id) = self.declare(scope, routine.name.clone(), class, None, routine.span) {
                self.register_template(scope, None, id, routine);
                self.validate_routine_template(scope, routine);
            }
            return;
        }
        let ty = match &routine.kind {
            RoutineKind::Proc => None,
            RoutineKind::Func { return_type } => {
                Some(self.value_type_from_type_ref(scope, return_type))
            }
        };

        if let Some(symbol_id) = self.declare(scope, routine.name.clone(), class, ty, routine.span)
        {
            self.remember_routine_signature(
                symbol_id,
                self.resolved_routine_signature(scope, routine),
            );
            self.resolve_predeclared_routine_signature(scope, routine);
        }
    }

    fn analyze_routine_body(
        &mut self,
        parent_scope: ScopeId,
        module: Option<ModuleId>,
        routine: &Routine,
    ) {
        let symbol = self.symbols.lookup_exact(parent_scope, &routine.name);
        self.check_routine_body(parent_scope, module, routine, symbol);
    }

    fn check_routine_body(
        &mut self, parent_scope: ScopeId, module: Option<ModuleId>, routine: &Routine,
        symbol: Option<SymbolId>,
    ) {
        if routine.inline.requested() && routine.is_external {
            self.diagnostics.push(Diagnostic::new(
                routine.inline.span.unwrap_or(routine.span),
                "INLINE cannot qualify an EXTERNAL declaration",
            ));
        }
        let previous_module = self.active_module;
        let previous_routine = self.active_routine.replace(routine.name.clone());
        let previous_routine_symbol = self.active_routine_symbol;
        let previous_lexical_path = std::mem::take(&mut self.active_lexical_path);
        self.active_module = module;
        let routine_scope = self
            .symbols
            .add_scope(ScopeKind::Routine, Some(parent_scope));
        self.active_routine_symbol = symbol;
        self.routine_scopes.push(RoutineScope {
            name: routine.name.clone(),
            scope: routine_scope,
            symbol,
            module,
        });

        for param in &routine.params {
            self.analyze_var_decl(routine_scope, param, true);
        }

        self.predeclare_aggregate_types(routine_scope, &routine.locals);
        for local in &routine.locals {
            self.analyze_decl(routine_scope, local, false);
        }

        for a in &routine.annotations {
            if let ActioncAnnotation::PreservesVia { vector, .. } | ActioncAnnotation::InstalledCallback { vector, .. } = a
                && !self.symbols.resolve_action_name(routine_scope, vector).is_some_and(|s|
                    matches!(s.stage, LookupStage::Global | LookupStage::Module)
                    && self.symbols.symbols[s.id.0].ty.as_ref().and_then(ValueType::as_callable_pointer).is_some())
            {
                self.diagnostics.push(Diagnostic::new(routine.span, format!("callback review requires a global routine pointer: {vector}")));
            }
        }
        match crate::callee6502::declaration(&routine.annotations) {
            Ok(Some(review)) => {
                let resolved = review.map_ids(|name| {
                    let binding = self.symbols.resolve_action_name(routine_scope, name)?;
                    matches!(binding.stage, LookupStage::Global | LookupStage::Module).then_some(binding.id)
                });
                if let (Some(owner), Some(review)) = (symbol, resolved) {
                    self.callee_reviews.insert(owner, review);
                } else {
                    self.diagnostics.push(Diagnostic::new(routine.span, "reviewed footprint requires a resolved global array"));
                }
            }
            Err(message) => self.diagnostics.push(Diagnostic::new(routine.span, message)),
            Ok(None) => {}
        }
        let context = ControlContext::routine(&routine.kind);
        if routine.body.iter().any(|stmt| matches!(stmt, Stmt::Handler { .. })) {
            self.begin_handlers(routine_scope, &routine.locals);
        }
        self.analyze_binding_statements(routine_scope, &routine.body, context);
        self.handler_flow = None;
        self.validate_routine_return_paths(routine_scope, routine);
        self.active_module = previous_module;
        self.active_routine = previous_routine;
        self.active_routine_symbol = previous_routine_symbol;
        self.active_lexical_path = previous_lexical_path;
    }

    fn analyze_stmt(&mut self, scope: ScopeId, stmt: &Stmt, context: ControlContext<'_>) {
        // Loop bodies can be skipped or exited before a later assignment.
        let loop_entry = self.handler_flow.as_ref()
            .filter(|_| matches!(stmt, Stmt::While { .. } | Stmt::For { .. } | Stmt::DoUntil { .. }))
            .map(|flow| flow.pending.clone());
        match stmt {
            Stmt::Handler { .. } => self.analyze_handler(scope, stmt, context),
            Stmt::Check { expr, .. } => { self.analyze_check(scope, expr, true); }
            Stmt::UseVariant { span, .. } => self.diagnostics.push(Diagnostic::new(*span,
                if !self.options.algebraic_types.variants { "local USE ALL FROM requires modern variants" }
                else if self.active_routine_symbol.is_none() { "local USE ALL FROM is only allowed inside routines" }
                else { "local USE ALL FROM in a control-flow body requires an explicit BEGIN/END block" })),
            Stmt::Let { span, .. } => self.diagnostics.push(Diagnostic::new(*span,
                if !self.options.let_bindings { "LET requires the modern profile" }
                else if self.active_routine_symbol.is_none() { "LET is only allowed inside routines" }
                else { "LET in a control-flow body requires an explicit BEGIN/END block" })),
            Stmt::Case { selector, arms, span } => self.analyze_case(scope, selector, arms, *span, context),
            Stmt::LexicalBlock {
                syntax_id,
                declarations,
                body,
                span,
            } => self.analyze_lexical_block(scope, *syntax_id, declarations, body, *span, context),
            Stmt::Define(define) => self.analyze_define(scope, define),
            Stmt::Return { value: expr, .. } => self.validate_return(scope, expr.as_ref(), context.routine_kind),
            Stmt::Exit { span } if context.loop_depth == 0 => {
                self.diagnostics
                    .push(Diagnostic::new(*span, "EXIT outside loop"));
            }
            Stmt::Assign {
                target,
                value,
                span,
            } => {
                if let Some(flow) = &mut self.handler_flow {
                    flow.writing = matches!(target.kind, ExprKind::Name(_)).then_some(target.span);
                }
                self.validate_assignment(scope, target, value, *span);
                if let Some(flow) = &mut self.handler_flow {
                    flow.writing = None;
                    if let ExprKind::Name(name) = &target.kind
                        && let Some(symbol) = self.symbols.resolve_action_name(scope, name)
                    {
                        flow.pending.remove(&symbol.id);
                    }
                }
            }
            Stmt::CompoundAssign {
                target,
                op,
                value,
                span,
            } => self.validate_compound_assignment(scope, target, *op, value, *span),
            Stmt::Call { expr, span } => self.validate_call_statement(scope, expr, *span),
            Stmt::MachineBlock { items, span, .. } => {
                for item in items {
                    let name = match item {
                        MachineItem::Name(name) | MachineItem::AddressByte { name, .. } => {
                            Some(name)
                        }
                        MachineItem::AddressExpr(MachineAddressExpr {
                            atom: MachineAddressAtom::Name(name),
                            ..
                        }) => Some(name),
                        _ => None,
                    };
                    if let Some(name) = name {
                        let resolution =
                            resolve_semantic_name(&self.symbols, &self.modules, scope, name);
                        if let SemanticNameResolution::Symbol(id) = &resolution {
                            if self.reject_binding_address(*id, *span) { continue; }
                            let symbol = &self.symbols.symbols[id.0];
                            if matches!(symbol.class, SymbolClass::Const | SymbolClass::Type)
                                && symbol.ty.as_ref().is_some_and(|ty| ty.as_enum().is_some())
                            {
                                self.diagnostics.push(Diagnostic::new(*span,
                                    "machine data requires an integer CONST bridge, not an enum value or type"));
                                continue;
                            }
                        }
                        let legacy_unknown = matches!(resolution, SemanticNameResolution::Unknown)
                            && name.simple_name().is_some()
                            && module_for_scope(&self.symbols, scope).is_none();
                        if !legacy_unknown {
                            self.resolve_qualified_symbol(scope, name, *span);
                        }
                    }
                }
            }
            Stmt::InlineAsm { program, .. } => {
                for relocation in &program.relocations {
                    let crate::asm6502::InlineAsmRelocationTarget::Symbol(name) =
                        &relocation.target
                    else {
                        continue;
                    };
                    let qualified =
                        QualifiedName::new(name.split('.').map(str::to_string).collect::<Vec<_>>());
                    let symbol_id = match resolve_semantic_name(
                        &self.symbols,
                        &self.modules,
                        scope,
                        &qualified,
                    ) {
                        SemanticNameResolution::Symbol(symbol) => symbol,
                        SemanticNameResolution::Unknown => {
                            self.diagnostics.push(Diagnostic::new(
                                relocation.span,
                                format!("undefined inline assembler symbol `{name}`"),
                            ));
                            continue;
                        }
                        SemanticNameResolution::PrivateMember { .. }
                        | SemanticNameResolution::MissingMember { .. } => {
                            self.resolve_qualified_symbol(scope, &qualified, relocation.span);
                            continue;
                        }
                    };
                    if self.reject_binding_address(symbol_id, relocation.span) { continue; }
                    let symbol = &self.symbols.symbols[symbol_id.0];
                    let valid = match relocation.symbol_use {
                        crate::asm6502::InlineAsmSymbolUse::Call
                        | crate::asm6502::InlineAsmSymbolUse::Control => {
                            matches!(
                                symbol.class,
                                SymbolClass::Proc
                                    | SymbolClass::Func
                                    | SymbolClass::Define
                                    | SymbolClass::Const
                            )
                        }
                        crate::asm6502::InlineAsmSymbolUse::Read
                        | crate::asm6502::InlineAsmSymbolUse::Write
                        | crate::asm6502::InlineAsmSymbolUse::ReadWrite
                        | crate::asm6502::InlineAsmSymbolUse::IndexedRead
                        | crate::asm6502::InlineAsmSymbolUse::IndexedWrite
                        | crate::asm6502::InlineAsmSymbolUse::IndexedReadWrite
                        | crate::asm6502::InlineAsmSymbolUse::PointerRead
                        | crate::asm6502::InlineAsmSymbolUse::IndexedPointerRead => matches!(
                            symbol.class,
                            SymbolClass::Define
                                | SymbolClass::Const
                                | SymbolClass::Data
                                | SymbolClass::Var
                                | SymbolClass::Array
                                | SymbolClass::Param
                        ),
                        crate::asm6502::InlineAsmSymbolUse::Address => matches!(
                            symbol.class,
                            SymbolClass::Define
                                | SymbolClass::Const
                                | SymbolClass::Data
                                | SymbolClass::Var
                                | SymbolClass::Array
                                | SymbolClass::Param
                                | SymbolClass::Proc
                                | SymbolClass::Func
                        ),
                        crate::asm6502::InlineAsmSymbolUse::Constant => {
                            matches!(symbol.class, SymbolClass::Define | SymbolClass::Const)
                        }
                    };
                    if symbol.class == SymbolClass::Const
                        && symbol.ty.as_ref().is_some_and(|ty| ty.as_enum().is_some())
                    {
                        self.diagnostics.push(Diagnostic::new(relocation.span,
                            "inline assembler requires an integer CONST bridge for enum values"));
                    }
                    if !valid {
                        self.diagnostics.push(Diagnostic::new(
                            relocation.span,
                            format!(
                                "inline assembler operand `{name}` is incompatible with {:?}",
                                relocation.symbol_use
                            ),
                        ));
                    }
                    if matches!(relocation.symbol_use, crate::asm6502::InlineAsmSymbolUse::PointerRead | crate::asm6502::InlineAsmSymbolUse::IndexedPointerRead)
                        && symbol
                            .ty
                            .as_ref()
                            .and_then(ValueType::value_width_bytes)
                            .is_some_and(|width| width < 2)
                    {
                        self.diagnostics.push(Diagnostic::new(
                            relocation.span,
                            format!(
                                "inline assembler indirect operand `{name}` requires a two-byte pointer cell"
                            ),
                        ));
                    }
                }
            }
            Stmt::If {
                branches,
                else_body,
                ..
            } => {
                let mut pending = HashSet::new();
                for branch in branches {
                    self.validate_condition(scope, &branch.condition);
                    self.analyze_branch(scope, &branch.body, context, &mut pending);
                }
                self.analyze_branch(scope, else_body, context, &mut pending);
                if let Some(flow) = &mut self.handler_flow { flow.pending = pending; }
            }
            Stmt::While {
                condition, body, ..
            } => {
                self.validate_condition(scope, condition);
                self.analyze_statements(scope, body, context.inside_loop());
            }
            Stmt::DoUntil {
                body, condition, ..
            } => {
                self.analyze_statements(scope, body, context.inside_loop());
                if let Some(condition) = condition {
                    self.validate_condition(scope, condition);
                }
            }
            Stmt::For {
                target,
                start,
                end,
                step,
                body,
                span,
            } => {
                self.validate_for_operands(scope, target, start, end, step.as_ref(), *span);
                self.analyze_statements(scope, body, context.inside_loop());
            }
            Stmt::Exit { .. } | Stmt::Unsupported { .. } | Stmt::RuntimeFault { .. } => {}
        }
        if let (Some(flow), Some(entry)) = (&mut self.handler_flow, loop_entry) {
            flow.pending = entry;
        }
    }

    fn analyze_lexical_block(
        &mut self,
        parent: ScopeId,
        syntax_id: LexicalBlockSyntaxId,
        declarations: &[Decl],
        body: &[Stmt],
        span: Span,
        context: ControlContext<'_>,
    ) {
        if !self.options.lexical_blocks {
            self.diagnostics.push(Diagnostic::new(
                span,
                "lexical blocks require the modern profile",
            ));
            return;
        }

        let scope = self
            .symbols
            .add_scope(ScopeKind::LexicalBlock, Some(parent));
        let depth = self.active_lexical_path.len() + 1;
        if let Some(routine) = self.active_routine_symbol {
            self.lexical_blocks.push(SemanticLexicalBlock {
                syntax_id,
                scope,
                parent,
                routine,
                module: self.active_module,
                depth,
                ordinal: syntax_id.0,
                span,
            });
        } else {
            self.diagnostics.push(Diagnostic::new(
                span,
                "lexical blocks are only allowed inside routines",
            ));
        }

        self.active_lexical_path.push(syntax_id.0);
        self.predeclare_aggregate_types(scope, declarations);
        for declaration in declarations {
            self.analyze_decl(scope, declaration, false);
        }
        self.analyze_binding_statements(scope, body, context);
        self.active_lexical_path.pop();
    }

    fn analyze_statements(
        &mut self,
        scope: ScopeId,
        statements: &[Stmt],
        context: ControlContext<'_>,
    ) {
        for stmt in statements {
            self.analyze_stmt(scope, stmt, context);
        }
    }

    fn validate_condition(&mut self, scope: ScopeId, expr: &Expr) -> subject::SemExpr {
        let diagnostic_count = self.diagnostics.len();
        let condition = self.expect_expr_in_context(scope, expr, expr.span, true);
        if self.contains_union(&condition.ty) {
            self.diagnostics.push(Diagnostic::new(expr.span, "union-containing values are not truth values; select a scalar member"));
        }
        if self.contains_variant(&condition.ty) {
            self.diagnostics.push(Diagnostic::new(expr.span, "variant values are not truth values; use CASE"));
        }
        if condition.ty.as_enum().is_some() {
            self.diagnostics.push(Diagnostic::new(expr.span, "enum values are not truth values; compare explicitly"));
        }
        if self.diagnostics.len() == diagnostic_count {
            self.record_sem_expr(&condition);
        }
        condition
    }

    fn validate_static_real_integer_cast(
        &mut self,
        span: Span,
        target: ScalarType,
        expr: &subject::SemExpr,
    ) {
        let Some(value) = static_subject_real(expr) else {
            return;
        };
        let target_name = match target {
            ScalarType::Byte => "BYTE",
            ScalarType::Char => "CHAR",
            ScalarType::Card => "CARD",
            ScalarType::Int => "INT",
            ScalarType::LongInt => "LONGINT",
            ScalarType::LongCard => "LONGCARD",
            ScalarType::Address => "ADDRESS",
            ScalarType::Size => "SIZE",
        };
        let Some(integer) = value.rounded_integer() else {
            self.diagnostics.push(Diagnostic::new(
                span,
                format!("REAL constant overflows {target_name} conversion"),
            ));
            return;
        };
        if !integer.exact {
            self.diagnostics.push(Diagnostic::new(
                span,
                format!("non-integral REAL constant cannot be converted to {target_name}"),
            ));
            return;
        }
        let in_range = match target {
            ScalarType::Byte | ScalarType::Char => (0..=u8::MAX as i128).contains(&integer.value),
            ScalarType::Card => (0..=u16::MAX as i128).contains(&integer.value),
            ScalarType::Int => (i16::MIN as i128..=i16::MAX as i128).contains(&integer.value),
            ScalarType::LongInt => (i32::MIN as i128..=i32::MAX as i128).contains(&integer.value),
            ScalarType::LongCard => (0..=u32::MAX as i128).contains(&integer.value),
            ScalarType::Address | ScalarType::Size => {
                let layout = TargetLayout::for_target(self.options.target);
                let bits = if target == ScalarType::Address {
                    layout.address_integer_bits
                } else {
                    layout.size_integer_bits
                };
                (0..=((1i128 << bits) - 1)).contains(&integer.value)
            }
        };
        if !in_range {
            self.diagnostics.push(Diagnostic::new(
                span,
                format!("REAL constant overflows {target_name} conversion"),
            ));
        }
    }

    fn validate_return(
        &mut self,
        scope: ScopeId,
        expr: Option<&Expr>,
        routine_kind: Option<&RoutineKind>,
    ) {
        let expected = self.active_routine_symbol
            .and_then(|symbol| self.routines_by_symbol.get(&symbol))
            .and_then(|signature| signature.return_type.clone());
        let before = self.diagnostics.len();
        let typed = expr.map(|expr| self.lower_expr_for_expected_type(scope, expr, expected.as_ref()));

        match (routine_kind, expr, typed.as_ref()) {
            (Some(RoutineKind::Proc), Some(expr), _) => self.diagnostics.push(Diagnostic::new(
                expr.span,
                "procedure RETURN cannot include a value",
            )),
            (Some(RoutineKind::Func { .. }), None, _) => self.diagnostics.push(Diagnostic::new(
                Span::new(0, 0),
                "function RETURN requires a value",
            )),
            (Some(RoutineKind::Func { return_type }), Some(expr), Some(typed)) => {
                let expected = self.active_routine_symbol
                    .and_then(|symbol| self.routines_by_symbol.get(&symbol))
                    .and_then(|signature| signature.return_type.clone())
                    .unwrap_or_else(|| ValueType::unresolved_routine_result(return_type));
                if expected.is_record() && typed.ty.is_error() && self.diagnostics.len() == before {
                    self.diagnostics.push(Diagnostic::new(expr.span, "expected a valid aggregate return expression"));
                }
                if !typed.ty.is_error() && !type_can_assign(&expected, &typed.ty) {
                    self.diagnostics.push(Diagnostic::new(
                        expr.span,
                        format!(
                            "cannot return {:?} from {:?} function",
                            typed.ty, return_type
                        ),
                    ));
                }
            }
            _ => {}
        }
    }

    fn validate_routine_return_paths(&mut self, scope: ScopeId, routine: &Routine) {
        if routine.is_external || !matches!(routine.kind, RoutineKind::Func { .. }) {
            return;
        }
        if routine.body.is_empty()
            && self
                .retargeted_routine_names
                .contains(&normalize_name(&routine.name))
        {
            return;
        }
        let flow = routine_control_flow_with_variants(routine, &self.variants, &self.symbols, scope);
        if flow.may_fall_through {
            self.diagnostics.push(Diagnostic::new(
                routine.span,
                format!("function `{}` may exit without RETURN value", routine.name),
            ));
        }
    }

    fn validate_assignment(
        &mut self,
        scope: ScopeId,
        target: &Expr,
        value_expr: &Expr,
        span: Span,
    ) {
        let target_place = self.expect_place(scope, target, span);
        if self.active_routine_symbol.is_none() && self.contains_variant(&target_place.ty) {
            self.diagnostics.push(Diagnostic::new(span, "variant assignment requires runtime code inside a routine"));
            return;
        }
        if self.reject_read_only_write(&target_place, span) { return; }
        if !self.validate_array_write_target(&target_place, span) {
            return;
        }
        if matches!(
            target_place.access,
            subject::PlaceAccess::ReadOnly | subject::PlaceAccess::Error
        ) {
            return;
        }

        // Nominal element checks must not mistake an enum ARRAY's pointer
        // cell for an element. Reuse the existing compound-target facts;
        // leave legacy non-enum assignment permissiveness unchanged.
        if matches!(target_place.kind, subject::SemPlaceKind::Symbol(id) if self.is_array_symbol(id))
            && self.const_array_expr(scope, value_expr) {
            self.diagnostics.push(Diagnostic::new(value_expr.span, "cannot rebind a writable array to a CONST array"));
            return;
        }
        let shaped_array = self.symbol_id_for_place_expr(scope, target)
            .is_some_and(|id| self.array_shapes.contains_key(&id));
        let enum_storage_type = (shaped_array || target_place.ty.as_enum().is_some())
            .then(|| self.compound_assignment_target_type(scope, target, &target_place)).flatten();
        let expected = enum_storage_type.as_ref().unwrap_or(&target_place.ty);
        self.validate_assignment_value_type(scope, expected, value_expr);
    }

    fn validate_assignment_value_type(&mut self, scope: ScopeId, expected: &ValueType, value_expr: &Expr) {
        if expected.is_error() {
            return;
        }
        let value = self.lower_expr_for_expected_type(scope, value_expr, Some(expected));
        self.validate_typed_assignment(scope, expected, value_expr, &value);
    }

    fn validate_typed_assignment(&mut self, scope: ScopeId, expected: &ValueType, value_expr: &Expr, value: &subject::SemExpr) {
        if value.ty.is_error() { return; }
        if expected.is_record() {
            if matches!(value_expr.kind, ExprKind::Check { .. })
                || matches!(value.kind, subject::SemExprKind::VariantConstructor { .. })
                || (self.options.algebraic_types.aggregate_calls && matches!(value.kind, subject::SemExprKind::Call { .. })) {
                if value.ty != *expected {
                    self.diagnostics.push(Diagnostic::new(value.span, "aggregate assignment requires the exact nominal type"));
                }
                return;
            }
            let Some(source_place) = self.record_assignment_source(scope, value_expr) else {
                return;
            };
            let actual = &source_place.ty;
            if actual.is_error() {
                return;
            }
            if !actual.is_record() || !expected.same_record_family(actual) {
                self.diagnostics.push(Diagnostic::new(
                    value_expr.span,
                    format!("cannot assign record {:?} to {:?}", actual, expected),
                ));
            }
            return;
        }

        let actual = &value.ty;
        if expected.as_callable_pointer().is_some_and(CallableType::has_aggregate_boundary) {
            if expected != actual {
                self.diagnostics.push(Diagnostic::new(value.span, "aggregate callable assignment requires the exact nominal signature; raw addresses have no declared aggregate ABI"));
            }
            return;
        }
        if self.contains_union(actual) && !expected.pointer {
            self.diagnostics.push(Diagnostic::new(value.span,
                "union-containing values require exact nominal aggregate assignment; select a member or take an explicit typed address"));
            return;
        }
        if self.contains_variant(actual) {
            self.diagnostics.push(Diagnostic::new(value.span,
                "variant values require exact nominal aggregate assignment; use an explicit typed pointer for their address"));
            return;
        }
        if !expected.pointer && (expected.as_enum().is_some() || actual.as_enum().is_some()) && expected != actual {
            self.diagnostics.push(Diagnostic::new(value.span, "enum assignment requires the exact enum type; use an explicit integer conversion"));
            return;
        }
        if let (Some(expected), Some(actual)) = (expected.as_callable_pointer(), actual.as_callable_pointer())
            && (expected.return_type.as_ref().is_some_and(|ty| ty.as_enum().is_some())
                || actual.return_type.as_ref().is_some_and(|ty| ty.as_enum().is_some()))
            && expected.return_type != actual.return_type
        {
            self.diagnostics.push(Diagnostic::new(value.span, "callable assignment requires the exact enum result type"));
            return;
        }
        if expected.pointer {
            if !self.pointer_target_accepts_expr(scope, expected, value_expr, actual) {
                self.diagnostics.push(Diagnostic::new(
                    value.span,
                    format!("cannot assign {:?} to {:?}", actual, expected),
                ));
            }
            return;
        }
        if expected.is_real() {
            if !actual.is_numeric_value() {
                self.diagnostics.push(Diagnostic::new(
                    value.span,
                    format!("cannot assign {:?} to REAL", actual),
                ));
            }
            return;
        }
        if actual.is_real() && !expected.is_real() {
            self.diagnostics.push(Diagnostic::new(
                value.span,
                format!(
                    "REAL requires an explicit conversion before assignment to {:?}",
                    expected
                ),
            ));
            return;
        }
        if expected.as_callable_pointer().is_some()
            && actual.as_callable_pointer().is_some()
            && !type_can_assign(expected, actual)
        {
            self.diagnostics.push(Diagnostic::new(
                value.span,
                format!("cannot assign {:?} to {:?}", actual, expected),
            ));
        }
    }

    fn record_assignment_source(
        &mut self,
        scope: ScopeId,
        expr: &Expr,
    ) -> Option<subject::SemPlace> {
        match self.classify_subject(scope, expr) {
            subject::SemSubject::Place(place) => {
                if self.inline_array_type(&place).is_some() {
                    self.diagnostics.push(Diagnostic::new(
                        expr.span,
                        "embedded array field must be indexed before copying a record element",
                    ));
                    None
                } else {
                    Some(place)
                }
            }
            subject::SemSubject::Error(_) => None,
            subject::SemSubject::Expr(_)
            | subject::SemSubject::Callable(_)
            | subject::SemSubject::TypeRef(_)
            | subject::SemSubject::Define(_) => {
                self.diagnostics.push(Diagnostic::new(
                    expr.span,
                    "record assignment source must be addressable record storage",
                ));
                None
            }
        }
    }

    fn validate_compound_assignment(
        &mut self,
        scope: ScopeId,
        target: &Expr,
        op: BinaryOp,
        value_expr: &Expr,
        span: Span,
    ) {
        let target_place = self.expect_place(scope, target, span);
        if self.reject_read_only_write(&target_place, span) { return; }
        if !self.validate_array_write_target(&target_place, span) {
            return;
        }
        let value = self.lower_expr(scope, value_expr);
        if !matches!(target_place.access, subject::PlaceAccess::Assignable) {
            if !matches!(target_place.access, subject::PlaceAccess::Error) {
                self.diagnostics.push(Diagnostic::new(
                    span,
                    "compound assignment target must be assignable",
                ));
            }
            return;
        }

        if target_place.ty.is_record() {
            self.diagnostics.push(Diagnostic::new(
                span,
                "compound assignment is not supported for records",
            ));
            return;
        }
        let Some(target_ty) = self.compound_assignment_target_type(scope, target, &target_place)
        else {
            return;
        };
        if target_ty.as_enum().is_some() || value.ty.as_enum().is_some() {
            self.diagnostics.push(Diagnostic::new(span, "enum arithmetic requires an explicit integer conversion"));
            return;
        }
        let value_ty = &value.ty;
        if value_ty.is_error() {
            return;
        }

        if target_ty.is_pointer() {
            if !matches!(op, BinaryOp::Add | BinaryOp::Sub) {
                self.diagnostics.push(Diagnostic::new(
                    span,
                    "pointer compound assignment only supports + or -",
                ));
            }
            if !is_numeric_scalar(value_ty) {
                self.diagnostics.push(Diagnostic::new(
                    value_expr.span,
                    "pointer compound assignment value must be numeric",
                ));
            }
            return;
        }

        if target_ty.is_real() {
            if !real_binary_operator_supported(op) {
                self.diagnostics.push(Diagnostic::new(
                    span,
                    format!(
                        "operator {} is not supported for REAL",
                        binary_operator_text(op)
                    ),
                ));
            }
            if !value_ty.is_numeric_value() {
                self.diagnostics.push(Diagnostic::new(
                    value_expr.span,
                    "REAL compound assignment value must be numeric",
                ));
            }
            return;
        }

        if !is_numeric_scalar(&target_ty) {
            self.diagnostics.push(Diagnostic::new(
                span,
                "compound assignment target must be numeric or pointer",
            ));
            return;
        }
        if !is_numeric_scalar(value_ty) {
            self.diagnostics.push(Diagnostic::new(
                value_expr.span,
                "compound assignment value must be numeric",
            ));
        }
        if matches!(op, BinaryOp::Div | BinaryOp::Mod)
            && self.evaluate_const_expr(&value).is_ok_and(|value| value.bits == 0)
        {
            self.diagnostics.push(Diagnostic::new(span, if op == BinaryOp::Div {
                "division by zero in constant expression"
            } else {
                "modulo by zero in constant expression"
            }));
        }
    }

    fn compound_assignment_target_type(
        &self,
        scope: ScopeId,
        target: &Expr,
        target_place: &subject::SemPlace,
    ) -> Option<ValueType> {
        if let Some(symbol_id) = self.symbol_id_for_place_expr(scope, target)
            && self.is_array_symbol(symbol_id)
        {
            return self
                .array_element_type(symbol_id)
                .map(ValueType::pointer_to);
        }

        if target_place.ty.is_error() {
            None
        } else {
            Some(target_place.ty.clone())
        }
    }

    fn validate_for_operands(
        &mut self,
        scope: ScopeId,
        target: &Expr,
        start: &Expr,
        end: &Expr,
        step: Option<&Expr>,
        span: Span,
    ) {
        let target_place = self.expect_place(scope, target, span);
        if self.reject_read_only_write(&target_place, span) { return; }
        if !self.validate_array_write_target(&target_place, span) {
            return;
        }
        let diagnostic_count = self.diagnostics.len();
        let start_expr = self.expect_expr(scope, start, start.span);
        if self.diagnostics.len() == diagnostic_count {
            self.lower_expr(scope, start);
        }
        let diagnostic_count = self.diagnostics.len();
        let end_expr = self.expect_expr(scope, end, end.span);
        if self.diagnostics.len() == diagnostic_count {
            self.lower_expr(scope, end);
        }
        let step_expr = step.map(|step| {
            let diagnostic_count = self.diagnostics.len();
            let expr = self.expect_expr(scope, step, step.span);
            if self.diagnostics.len() == diagnostic_count {
                self.lower_expr(scope, step);
            }
            expr
        });
        if let (Some(step), Some(typed)) = (step, step_expr.as_ref())
            && let Ok(value) = self.evaluate_const_expr(typed)
        {
            self.for_step_constants.insert(ExpressionSite::new(scope, step.span), value);
        }

        if !matches!(target_place.access, subject::PlaceAccess::Assignable) {
            if !matches!(target_place.access, subject::PlaceAccess::Error) {
                self.diagnostics
                    .push(Diagnostic::new(span, "FOR target must be assignable"));
            }
            return;
        }

        let target_ty = &target_place.ty;
        if target_ty.is_error() {
            return;
        }

        if !is_numeric_scalar(target_ty) {
            self.diagnostics
                .push(Diagnostic::new(span, "FOR target must be a numeric scalar"));
            return;
        }

        for (expr, typed, role) in [
            (start, &start_expr, "start value"),
            (end, &end_expr, "end value"),
        ] {
            if is_action_reference_expr(expr) {
                continue;
            }
            if !typed.ty.is_error() && !is_numeric_scalar(&typed.ty) {
                self.diagnostics.push(Diagnostic::new(
                    expr.span,
                    format!("FOR {role} must be numeric"),
                ));
            }
        }

        if let (Some(step), Some(typed)) = (step, step_expr.as_ref())
            && !typed.ty.is_error()
            && !is_numeric_scalar(&typed.ty)
        {
            self.diagnostics
                .push(Diagnostic::new(step.span, "FOR STEP must be numeric"));
        }
    }

    fn reject_check(&mut self, span: Span) {
        let message = if self.options.typed_error_propagation {
            "? requires an evaluated expression in a routine"
        } else {
            "typed error propagation requires modern Atari MIR6502"
        };
        self.diagnostics.push(Diagnostic::new(span, message));
    }

    fn classify_subject(&mut self, scope: ScopeId, expr: &Expr) -> subject::SemSubject {
        self.classify_subject_in_context(scope, expr, false, None)
    }

    fn classify_subject_in_context(
        &mut self,
        scope: ScopeId,
        expr: &Expr,
        condition: bool,
        expected: Option<&ValueType>,
    ) -> subject::SemSubject {
        if let Some((name, args, head)) = expr.contextual_member() {
            if let Some(ty) = expected {
                if let Some(owner) = self.variant_for_type(ty).and_then(|v| v.identity.symbol) {
                    return self.variant_constructor_subject(scope, owner, name, args, expr.span);
                }
                if let Some(identity) = ty.as_enum().filter(|_| !ty.pointer && args.is_none()) {
                    return self.resolved_enum_member(scope, identity.clone(), name, expr.span);
                }
            }
            self.diagnostics.push(Diagnostic::new(head, format!(
                "member `.{name}` requires a concrete variant or enum type; annotate the value or qualify the member")));
            return self.subject_error(expr.span);
        }
        if let ExprKind::Call { callee, args } = &expr.kind {
            if let Some(op) = self.trig_intrinsic(scope, callee) {
                return self.classify_trig(scope, op, args, expr.span);
            }
            if let Some((callee, args)) = self.generic_call(scope, callee, args, expr.span) {
                return subject::SemSubject::Expr(subject::SemExpr {
                    ty: self.call_value_type_or_error(&callee, expr.span),
                    kind: subject::SemExprKind::Call { callee: Box::new(callee), args },
                    span: expr.span,
                });
            }
        }
        let subject = match &expr.kind {
            ExprKind::ContextualMember(_) => unreachable!("handled with its expected type"),
            ExprKind::Check { .. } => self.analyze_check(scope, expr, false),
            ExprKind::Selection(selection) => self.classify_selection(scope, selection, expr.span),
            ExprKind::Prepared { .. } => { self.diagnostics.push(Diagnostic::new(expr.span, "compiler-only prepared expression is not source syntax")); self.subject_error(expr.span) }
            ExprKind::Missing => self.subject_error(expr.span),
            ExprKind::Raw => subject::SemSubject::Expr(subject::SemExpr {
                ty: ValueType::error(),
                kind: subject::SemExprKind::Raw(expr.text.clone()),
                span: expr.span,
            }),
            ExprKind::InitializerList(_) => subject::SemSubject::Expr(subject::SemExpr {
                ty: ValueType::error(),
                kind: subject::SemExprKind::Raw(expr.text.clone()),
                span: expr.span,
            }),
            ExprKind::CurrentLocation => subject::SemSubject::Expr(subject::SemExpr {
                ty: fund_value(FundType::Card),
                kind: subject::SemExprKind::CurrentLocation,
                span: expr.span,
            }),
            ExprKind::Number(number) => self.classify_number_subject(number, expr.span),
            ExprKind::CString(value) => {
                self.require_native_cstring(expr.span);
                subject::SemSubject::Expr(subject::SemExpr {
                    ty: ValueType::cstring(),
                    kind: subject::SemExprKind::Literal(subject::SemLiteral::CString(value.clone())), span: expr.span,
                })
            }
            ExprKind::String(value) => subject::SemSubject::Expr(subject::SemExpr {
                ty: string_literal_type(),
                kind: subject::SemExprKind::Literal(subject::SemLiteral::String(value.clone())),
                span: expr.span,
            }),
            ExprKind::Char(value) => subject::SemSubject::Expr(subject::SemExpr {
                ty: fund_value(FundType::Char),
                kind: subject::SemExprKind::Literal(subject::SemLiteral::Char(*value)),
                span: expr.span,
            }),
            ExprKind::RoutineInstance { .. } => {
                self.diagnostics.push(Diagnostic::new(expr.span,
                    "call the specialized routine with (...) or take its address with @"));
                self.subject_error(expr.span)
            }
            ExprKind::TypeRef(ty) => {
                self.validate_type_ref(scope, ty, expr.span);
                subject::SemSubject::TypeRef(subject::SemTypeRef {
                    ty: self.value_type_from_type_ref(scope, ty),
                    kind: subject::SemTypeRefKind::Inline(ty.clone()),
                    span: expr.span,
                })
            },
            ExprKind::Name(name) => {
                if let Some(constructor) = self.opened_variant_constructor(scope, name) {
                    self.variant_constructor_subject(scope, constructor.owner, name, None, expr.span)
                } else {
                    self.classify_name_subject(scope, name, expr.span)
                }
            }
            ExprKind::Cast { ty, expr: inner } => {
                self.validate_type_ref(scope, ty, expr.span);
                let ty = self.value_type_from_type_ref(scope, ty);
                let inner = if self.is_builtin_null(scope, inner) {
                    self.lower_null(scope, inner.span, Some(&ty))
                } else {
                    self.expect_expr(scope, inner, expr.span)
                };
                if self.reject_aggregate_address_conversion(&inner) {
                    return self.subject_error(expr.span);
                }
                if ty.as_callable_pointer().is_some_and(CallableType::has_aggregate_boundary) && ty != inner.ty {
                    self.diagnostics.push(Diagnostic::new(expr.span, "aggregate callable casts require the exact nominal signature; raw addresses have no declared aggregate ABI"));
                }
                if inner.ty.as_enum().is_some() && ty.as_scalar().is_none() {
                    self.diagnostics.push(Diagnostic::new(expr.span, "enum values require an explicit integer conversion"));
                }
                if inner.ty.is_real() {
                    if let Some(target) = ty.as_scalar() {
                        self.validate_static_real_integer_cast(expr.span, target, &inner);
                    } else if !ty.is_real() && !ty.is_error() {
                        self.diagnostics.push(Diagnostic::new(
                            expr.span,
                            "REAL can only be explicitly converted to BYTE, CHAR, CARD, or INT",
                        ));
                    }
                }
                subject::SemSubject::Expr(subject::SemExpr {
                    ty: ty.clone(),
                    kind: subject::SemExprKind::Cast {
                        ty,
                        expr: Box::new(inner),
                    },
                    span: expr.span,
                })
            }
            ExprKind::Unary {
                op: UnaryOp::AddressOf,
                expr: inner,
            } => {
                if let Some(name) = enums::expression_name(inner)
                    && let SemanticNameResolution::Symbol(id) = resolve_semantic_name(&self.symbols, &self.modules, scope, &name)
                    && self.symbols.symbols[id.0].class == SymbolClass::Data {
                    return subject::SemSubject::Expr(subject::SemExpr {
                        ty: ValueType::pointer_to(fund_value(FundType::Byte)),
                        kind: subject::SemExprKind::AddressOfSymbol(id), span: expr.span,
                    });
                }
                let subject = if let ExprKind::RoutineInstance { definition, arguments } = &inner.kind {
                    let Some(id) = self.select_explicit(scope, definition, arguments, inner.span) else {
                        return self.subject_error(expr.span);
                    };
                    self.classify_symbol_subject(id, inner.span)
                } else {
                    self.classify_subject(scope, inner)
                };
                match subject {
                    subject::SemSubject::Place(place) => {
                        if self.reject_read_only_address(&place, expr.span) {
                            return self.subject_error(expr.span);
                        }
                        let ty = ValueType::pointer_to(place.ty.clone());
                        subject::SemSubject::Expr(subject::SemExpr {
                            ty,
                            kind: subject::SemExprKind::AddressOf(Box::new(place)),
                            span: expr.span,
                        })
                    }
                    subject::SemSubject::Callable(callable) => match callable.kind {
                        subject::SemCallableKind::Builtin(symbol_id)
                            if self.layout_intrinsics.contains_key(&symbol_id) =>
                        {
                            self.diagnostics.push(Diagnostic::new(
                                expr.span,
                                "compile-time layout queries have no runtime address",
                            ));
                            subject::SemSubject::Expr(self.error_expr(expr.span))
                        }
                        subject::SemCallableKind::Function(symbol_id)
                        | subject::SemCallableKind::Builtin(symbol_id) => {
                            let ty = ValueType::callable_pointer(callable.ty);
                            subject::SemSubject::Expr(subject::SemExpr {
                                ty,
                                kind: subject::SemExprKind::AddressOfSymbol(symbol_id),
                                span: expr.span,
                            })
                        }
                        subject::SemCallableKind::FunctionValue(_)
                        | subject::SemCallableKind::Error => {
                            self.diagnostics.push(Diagnostic::new(
                                expr.span,
                                "cannot take address of this expression",
                            ));
                            subject::SemSubject::Expr(self.error_expr(expr.span))
                        }
                    },
                    subject::SemSubject::Expr(_)
                    | subject::SemSubject::TypeRef(_)
                    | subject::SemSubject::Define(_) => {
                        self.diagnostics.push(Diagnostic::new(
                            expr.span,
                            "cannot take address of this expression",
                        ));
                        subject::SemSubject::Expr(self.error_expr(expr.span))
                    }
                    subject::SemSubject::Error(_) => {
                        subject::SemSubject::Expr(self.error_expr(expr.span))
                    }
                }
            },
            ExprKind::Unary {
                op: UnaryOp::Deref,
                expr: pointer,
            } => {
                let pointer_expr = pointer;
                let mut pointer = self.expect_expr(scope, pointer_expr, expr.span);
                if pointer.ty.as_pointer().is_none()
                    && let Some(decayed) = self.array_decay_pointer_type(scope, pointer_expr)
                {
                    pointer.ty = decayed;
                }
                let pointer_type = pointer.ty.as_pointer();
                let ty = pointer_type
                    .as_ref()
                    .map(|ty| (*ty.pointee).clone())
                    .unwrap_or_else(ValueType::error);
                if !pointer.ty.is_error() && pointer_type.is_none() {
                    self.diagnostics.push(Diagnostic::new(
                        expr.span,
                        "cannot dereference non-pointer value",
                    ));
                }
                subject::SemSubject::Place(subject::SemPlace {
                    ty,
                    access: if pointer.ty.is_cstring() || self.const_array_expr(scope, pointer_expr) {
                        subject::PlaceAccess::ReadOnly
                    } else if pointer_type.is_some() {
                        subject::PlaceAccess::Assignable
                    } else {
                        subject::PlaceAccess::Error
                    },
                    kind: subject::SemPlaceKind::Deref(Box::new(pointer)),
                    span: expr.span,
                })
            }
            ExprKind::Unary { op, expr: inner } => {
                let inner = self.expect_expr(scope, inner, expr.span);
                if self.reject_aggregate_address_conversion(&inner) {
                    return self.subject_error(expr.span);
                }
                if inner.ty.as_enum().is_some() {
                    self.diagnostics.push(Diagnostic::new(expr.span, "enum arithmetic requires an explicit integer conversion"));
                }
                let ty = if *op == UnaryOp::Neg && inner.ty.as_scalar().is_some_and(|ty| ty.width_bytes() <= 2) {
                    fund_value(FundType::Int)
                } else {
                    inner.ty.clone()
                };
                subject::SemSubject::Expr(subject::SemExpr {
                    ty,
                    kind: subject::SemExprKind::Unary {
                        op: *op,
                        expr: Box::new(inner),
                    },
                    span: expr.span,
                })
            }
            ExprKind::Binary { op, left, right } => {
                if is_condition_op(*op) && !condition && !self.options.comparison_values {
                    self.diagnostics.push(Diagnostic::new(
                        expr.span,
                        "comparison values require the modern profile",
                    ));
                }
                // Only conditional AND/OR propagate predicate context. A
                // comparison's operands, casts, calls and indexes still need
                // ordinary values, even when nested inside an IF condition.
                let predicate_operands = condition && matches!(op, BinaryOp::And | BinaryOp::Or);
                let (left, right) = self.null_comparison_operands(scope, *op, left, right)
                    .unwrap_or_else(|| (
                        self.expect_expr_in_context(scope, left, expr.span, predicate_operands),
                        self.expect_expr_in_context(scope, right, expr.span, predicate_operands),
                    ));
                if self.reject_aggregate_address_conversion(&left)
                    || self.reject_aggregate_address_conversion(&right)
                {
                    return self.subject_error(expr.span);
                }
                if self.generics.checking.is_some() && (left.ty.is_record() || right.ty.is_record()) {
                    self.diagnostics.push(Diagnostic::new(expr.span,
                        "a generic operation on aggregate values requires an explicit field or address"));
                    return self.subject_error(expr.span);
                }
                let uses_real = left.ty.is_real() || right.ty.is_real();
                if (left.ty.as_enum().is_some() || right.ty.as_enum().is_some())
                    && !(is_condition_op(*op) && left.ty == right.ty)
                {
                    self.diagnostics.push(Diagnostic::new(expr.span, "enum operators require comparison of the same enum type; convert to integers for arithmetic"));
                }
                if !uses_real
                    && matches!(op, BinaryOp::Div | BinaryOp::Mod)
                    && self.evaluate_const_expr(&right).is_ok_and(|value| value.bits == 0)
                {
                    self.diagnostics.push(Diagnostic::new(
                        expr.span,
                        if *op == BinaryOp::Div {
                            "division by zero in constant expression"
                        } else {
                            "modulo by zero in constant expression"
                        },
                    ));
                }
                let ty = if uses_real
                    && (!left.ty.is_numeric_value() || !right.ty.is_numeric_value())
                {
                    self.diagnostics.push(Diagnostic::new(
                        expr.span,
                        "REAL operators require numeric operands",
                    ));
                    ValueType::error()
                } else if uses_real && !real_binary_operator_supported(*op) {
                    self.diagnostics.push(Diagnostic::new(
                        expr.span,
                        format!(
                            "operator {} is not supported for REAL",
                            binary_operator_text(*op)
                        ),
                    ));
                    ValueType::error()
                } else if is_condition_op(*op) {
                    fund_value(FundType::Byte)
                } else if let (Some(left_scalar), Some(right_scalar)) =
                    (left.ty.as_scalar(), right.ty.as_scalar())
                    && (left_scalar == ScalarType::Address || right_scalar == ScalarType::Address)
                {
                    match ScalarType::address_arithmetic_result(*op, left_scalar, right_scalar) {
                        Some(result) => ValueType::scalar(result),
                        None => {
                            self.diagnostics.push(Diagnostic::new(
                                expr.span,
                                format!(
                                    "operator {} is not valid for ADDRESS operands",
                                    binary_operator_text(*op)
                                ),
                            ));
                            ValueType::error()
                        }
                    }
                } else {
                    promote_numeric(
                        *op,
                        &left.ty,
                        &right.ty,
                        constant_binary_result(*op, &left, &right),
                    )
                };
                subject::SemSubject::Expr(subject::SemExpr {
                    ty,
                    kind: subject::SemExprKind::Binary {
                        op: *op,
                        left: Box::new(left),
                        right: Box::new(right),
                    },
                    span: expr.span,
                })
            }
            ExprKind::Call { callee, args }
                if self.variant_constructor_head(scope, callee).is_some() =>
            {
                let (owner, name) = self.variant_constructor_head(scope, callee).unwrap();
                self.variant_constructor_subject(scope, owner, &name, Some(args), expr.span)
            }
            ExprKind::Call { callee, args }
                if self.layout_intrinsic_for_callee(scope, callee).is_some() =>
            {
                let intrinsic = self
                    .layout_intrinsic_for_callee(scope, callee)
                    .expect("guarded layout intrinsic");
                let previous = std::mem::replace(&mut self.in_layout_query, true);
                let result = self.classify_layout_query(scope, intrinsic, args, expr.span);
                self.in_layout_query = previous;
                result
            }
            ExprKind::Call { callee, args } if self.enum_type_for_expr(scope, callee).is_some() => {
                let identity = self.enum_type_for_expr(scope, callee).unwrap();
                self.enum_cast_subject(scope, identity, args, expr.span)
            }
            ExprKind::Call { callee, args }
                if enums::expression_name(callee).is_some_and(|name| self.is_cstring_type(scope, &name)) =>
            {
                self.require_native_cstring(expr.span);
                if args.len() != 1 {
                    self.diagnostics.push(Diagnostic::new(expr.span, "CSTRING conversion requires one argument"));
                    return self.subject_error(expr.span);
                }
                let mut inner = if self.is_builtin_null(scope, &args[0]) {
                    self.lower_null(scope, args[0].span, Some(&ValueType::cstring()))
                } else {
                    self.expect_expr(scope, &args[0], args[0].span)
                };
                if let Some(decayed) = self.array_decay_pointer_type(scope, &args[0]) { inner.ty = decayed; }
                if !inner.ty.is_cstring() && !inner.ty.as_pointer().is_some_and(|p| matches!(p.pointee.base, ValueTypeBase::Fund(FundType::Byte | FundType::Char)))
                    && !matches!(self.evaluate_const_expr(&inner), Ok(value) if value.bits == 0) {
                    self.diagnostics.push(Diagnostic::new(expr.span, "CSTRING conversion requires byte storage or zero"));
                }
                let ty = ValueType::cstring();
                self.resolved_casts.insert(ExpressionSite::new(scope, expr.span), ty.clone());
                subject::SemSubject::Expr(subject::SemExpr { ty: ty.clone(), kind: subject::SemExprKind::Cast { ty, expr: Box::new(inner) }, span: expr.span })
            }
            ExprKind::Call { callee, args }
                if args.len() == 1 && self.contextual_scalar_cast_type(scope, callee).is_some() =>
            {
                let scalar = self
                    .contextual_scalar_cast_type(scope, callee)
                    .expect("guarded contextual scalar cast");
                let inner = self.expect_expr(scope, &args[0], args[0].span);
                if self.reject_aggregate_address_conversion(&inner) {
                    return self.subject_error(expr.span);
                }
                let ty = ValueType::scalar(scalar);
                self.resolved_casts.insert(ExpressionSite::new(scope, expr.span), ty.clone());
                subject::SemSubject::Expr(subject::SemExpr {
                    ty: ty.clone(),
                    kind: subject::SemExprKind::Cast {
                        ty,
                        expr: Box::new(inner),
                    },
                    span: expr.span,
                })
            }
            ExprKind::Call { callee, args }
                if self.can_subject_be_indexed(scope, callee) =>
            {
                self.index_subject(scope, callee, args, expr.span)
            }
            ExprKind::Call { callee, args } => {
                let callee = self.expect_callable(scope, callee, expr.span);
                let sem_args = args
                    .iter()
                    .enumerate()
                    .map(|(index, arg)| {
                        self.expect_argument_expr(
                            scope,
                            arg,
                            diagnostic_span(arg.span, expr.span),
                            callee.ty.params.get(index),
                        )
                    })
                    .collect();
                self.validate_callable_args(scope, &callee, args, expr.span);
                let ty = self.call_value_type_or_error(&callee, expr.span);
                subject::SemSubject::Expr(subject::SemExpr {
                    ty,
                    kind: subject::SemExprKind::Call {
                        callee: Box::new(callee),
                        args: sem_args,
                    },
                    span: expr.span,
                })
            }
            ExprKind::Index { base, index } => {
                self.index_subject(scope, base, std::slice::from_ref(index.as_ref()), expr.span)
            }
            ExprKind::Field { .. } if enums::expression_name(expr).is_some_and(|name| self.is_cstring_type(scope, &name)) => {
                self.require_native_cstring(expr.span);
                subject::SemSubject::TypeRef(subject::SemTypeRef {
                    ty: ValueType::cstring(), kind: subject::SemTypeRefKind::Inline(TypeRef {
                        base: TypeBase::Named("SYS.CSTRING".into()), pointer: false }), span: expr.span,
                })
            }
            ExprKind::Field { base, field } => {
                if let Some(owner) = self.variant_type_for_expr(scope, base) {
                    self.variant_constructor_subject(scope, owner, field, None, expr.span)
                } else if let Some(subject) = self.enum_member_subject(scope, base, field, expr.span) {
                    subject
                } else if let Some(subject) =
                    self.classify_module_member_subject(scope, base, field, expr.span)
                {
                    subject
                } else {
                    let base = self.expect_place(scope, base, base.span);
                    if self.inline_array_type(&base).is_some() {
                        self.diagnostics.push(Diagnostic::new(
                            expr.span,
                            "embedded array field must be indexed before selecting a member",
                        ));
                        return self.subject_error(expr.span);
                    }
                    let descriptor = self.record_field_facts_or_diagnostic(
                        typed_ref(&base.ty),
                        field,
                        expr.span,
                    );
                    let ty = descriptor
                        .as_ref()
                        .map(|field| field.ty.clone())
                        .unwrap_or_else(ValueType::error);
                    subject::SemSubject::Place(subject::SemPlace {
                        ty: ty.clone(),
                        access: if base.ty.is_pointer() { subject::PlaceAccess::Assignable } else { base.access },
                        kind: subject::SemPlaceKind::Field {
                            base: Box::new(base),
                            field: subject::SemFieldRef {
                                id: descriptor.as_ref().map(|field| field.id),
                                owner: descriptor.as_ref().map(|field| field.owner),
                                name: field.clone(),
                                ty,
                                offset: descriptor.as_ref().map(|field| field.offset),
                                span: expr.span,
                            },
                        },
                        span: expr.span,
                    })
                }
            }
        };
        if let subject::SemSubject::Place(place) = &subject
            && let Some(array_type) = self.array_place_type(place)
        {
            self.array_place_types
                .insert(ExpressionSite::new(scope, expr.span), array_type);
        }
        subject
    }

    fn trig_intrinsic(&self, scope: ScopeId, callee: &Expr) -> Option<Trig256> {
        let ExprKind::Name(name) = &callee.kind else { return None };
        if !self.options.compile_time_generators {
            return None;
        }
        let op = if name.eq_ignore_ascii_case("SIN256") {
            Trig256::Sin
        } else if name.eq_ignore_ascii_case("COS256") {
            Trig256::Cos
        } else {
            return None;
        };
        self.lookup_symbol(scope, name).is_none().then_some(op)
    }

    fn classify_trig(
        &mut self,
        scope: ScopeId,
        op: Trig256,
        args: &[Expr],
        span: Span,
    ) -> subject::SemSubject {
        let name = match op { Trig256::Sin => "SIN256", Trig256::Cos => "COS256" };
        let [phase, amplitude] = args else {
            self.diagnostics.push(Diagnostic::new(span,
                format!("{name} expects exactly two BYTE arguments, phase and amplitude")));
            return self.subject_error(span);
        };
        let phase = self.expect_expr(scope, phase, phase.span);
        let amplitude = self.expect_expr(scope, amplitude, amplitude.span);
        for (role, arg) in [("phase", &phase), ("amplitude", &amplitude)] {
            if arg.ty.as_scalar() != Some(ScalarType::Byte) {
                self.diagnostics.push(Diagnostic::new(arg.span,
                    format!("{name} {role} must be a BYTE")));
                return self.subject_error(span);
            }
        }
        let expr = subject::SemExpr {
            ty: ValueType::scalar(ScalarType::Int),
            kind: subject::SemExprKind::Trig256 {
                op,
                phase: Box::new(phase),
                amplitude: Box::new(amplitude),
            },
            span,
        };
        // Parameters and locals acquire values only when the generator runs.
        // Keep both operands so the interpreter also charges their work.
        if self.in_generator_expression {
            return subject::SemSubject::Expr(expr);
        }
        match self.evaluate_const_expr(&expr) {
            Ok(value) => {
                self.intrinsic_values.insert(ExpressionSite::new(scope, span), value);
                self.intrinsic_subject(value, span)
            }
            Err(reason) => {
                self.diagnostics.push(Diagnostic::new(span,
                    format!("{name} is compile-time only. {reason}")));
                self.subject_error(span)
            }
        }
    }

    fn layout_intrinsic_for_callee(
        &self,
        scope: ScopeId,
        callee: &Expr,
    ) -> Option<LayoutIntrinsic> {
        let symbol = match &callee.kind {
            ExprKind::Name(name) => self.symbols.lookup(scope, name),
            ExprKind::Field { base, field } => {
                let ExprKind::Name(alias) = &base.kind else {
                    return None;
                };
                let name = QualifiedName::new(vec![alias.clone(), field.clone()]);
                match resolve_semantic_name(&self.symbols, &self.modules, scope, &name) {
                    SemanticNameResolution::Symbol(symbol) => Some(symbol),
                    _ => None,
                }
            }
            _ => None,
        }?;
        self.layout_intrinsics.get(&symbol).copied()
    }

    fn classify_layout_query(
        &mut self,
        scope: ScopeId,
        intrinsic: LayoutIntrinsic,
        args: &[Expr],
        span: Span,
    ) -> subject::SemSubject {
        let key = ExpressionSite::new(scope, span);
        if let Some(value) = self.intrinsic_values.get(&key).copied() {
            return self.intrinsic_subject(value, span);
        }

        let expected = match intrinsic {
            LayoutIntrinsic::OffsetOf => 2,
            LayoutIntrinsic::SizeOf | LayoutIntrinsic::Elements | LayoutIntrinsic::AlignOf => 1,
        };
        if args.len() != expected {
            let name = self.layout_intrinsic_name(intrinsic);
            self.diagnostics.push(Diagnostic::new(
                span,
                format!(
                    "`{name}` expects exactly {expected} argument(s), got {}",
                    args.len()
                ),
            ));
            return subject::SemSubject::Expr(self.error_expr(span));
        }

        let value = match intrinsic {
            LayoutIntrinsic::SizeOf => self.layout_size_of(scope, &args[0]),
            LayoutIntrinsic::Elements => self.layout_elements(scope, &args[0]),
            LayoutIntrinsic::AlignOf => self.layout_align_of(scope, &args[0]),
            LayoutIntrinsic::OffsetOf => self.layout_offset_of(scope, &args[0], &args[1]),
        };
        let Some(value) = value else {
            return subject::SemSubject::Expr(self.error_expr(span));
        };
        let size_bits = TargetLayout::for_target(self.options.target).size_integer_bits;
        let size_limit = integer_value_limit(size_bits);
        if value > size_limit {
            self.diagnostics.push(Diagnostic::new(
                span,
                format!(
                    "{} result {value} does not fit the target's {size_bits}-bit SIZE type",
                    self.layout_intrinsic_name(intrinsic),
                ),
            ));
            return subject::SemSubject::Expr(self.error_expr(span));
        }
        let value = ConstValue {
            ty: ScalarType::Size,
            bits: value,
        };
        self.intrinsic_values.insert(key, value);
        self.intrinsic_subject(value, span)
    }

    fn layout_intrinsic_name(&self, intrinsic: LayoutIntrinsic) -> &'static str {
        match intrinsic {
            LayoutIntrinsic::SizeOf => "SIZEOF",
            LayoutIntrinsic::Elements => "ELEMENTS",
            LayoutIntrinsic::AlignOf => "ALIGNOF",
            LayoutIntrinsic::OffsetOf => "OFFSETOF",
        }
    }

    fn intrinsic_subject(&self, value: ConstValue, span: Span) -> subject::SemSubject {
        subject::SemSubject::Expr(subject::SemExpr {
            ty: value.value_type(),
            kind: subject::SemExprKind::Literal(subject::SemLiteral::Constant(value)),
            span,
        })
    }

    fn array_query_count(&mut self, symbol: SymbolId, span: Span, missing: &str) -> Option<u32> {
        if self.inferring_array == Some(symbol) {
            let name = &self.symbols.symbols[symbol.0].name;
            self.diagnostics.push(Diagnostic::new(
                span,
                format!("cyclic array length dependency: {name} -> {name}"),
            ));
            return None;
        }
        if self.resolve_inferred_array(symbol, span) == Some(false) {
            return None;
        }
        self.array_lengths.get(&symbol)
            .or_else(|| self.literal_array_counts.get(&symbol))
            .copied()
            .or_else(|| {
                self.diagnostics.push(Diagnostic::new(span, missing));
                None
            })
    }

    fn layout_size_of(&mut self, scope: ScopeId, operand: &Expr) -> Option<u64> {
        match self.classify_subject(scope, operand) {
            subject::SemSubject::TypeRef(type_ref) => self
                .complete_layout_width(&type_ref.ty, operand.span)
                .map(u64::from),
            subject::SemSubject::Place(place) => {
                if let Some(array_type) = self.inline_array_type(&place) {
                    let length = array_type.length().expect("fixed inline array bound");
                    return self
                        .complete_layout_width(&array_type.element, operand.span)
                        .map(|width| u64::from(length) * u64::from(width));
                }
                if let subject::SemPlaceKind::Symbol(symbol) = place.kind
                    && self.array_symbols.contains(&symbol)
                {
                    let length = self.array_query_count(
                        symbol,
                        operand.span,
                        "SIZEOF requires a statically sized array object",
                    )?;
                    let width = self.complete_layout_width(&place.ty, operand.span)?;
                    return Some(u64::from(length) * u64::from(width));
                }
                self.complete_layout_width(&place.ty, operand.span)
                    .map(u64::from)
            }
            subject::SemSubject::Error(_) => None,
            _ => {
                self.diagnostics.push(Diagnostic::new(
                    operand.span,
                    "SIZEOF expects a type or addressable object",
                ));
                None
            }
        }
    }

    fn layout_elements(&mut self, scope: ScopeId, operand: &Expr) -> Option<u64> {
        let subject = self.classify_subject(scope, operand);
        let subject::SemSubject::Place(place) = subject else {
            if !matches!(subject, subject::SemSubject::Error(_)) {
                self.diagnostics.push(Diagnostic::new(
                    operand.span,
                    "ELEMENTS expects a statically sized array object",
                ));
            }
            return None;
        };
        if let Some(array_type) = self.inline_array_type(&place) {
            return array_type.length().map(u64::from);
        }
        let subject::SemPlaceKind::Symbol(symbol) = place.kind else {
            self.diagnostics.push(Diagnostic::new(
                operand.span,
                "ELEMENTS expects a direct statically sized array object",
            ));
            return None;
        };
        if !self.array_symbols.contains(&symbol) {
            self.diagnostics.push(Diagnostic::new(
                operand.span,
                "ELEMENTS expects an array object",
            ));
            return None;
        }
        self.array_query_count(
            symbol,
            operand.span,
            "ELEMENTS cannot determine the count of an unsized or pointer-backed array",
        )
        .map(u64::from)
    }

    fn layout_align_of(&mut self, scope: ScopeId, operand: &Expr) -> Option<u64> {
        let ty = match self.classify_subject(scope, operand) {
            subject::SemSubject::TypeRef(type_ref) => type_ref.ty,
            subject::SemSubject::Place(place) => place.ty,
            subject::SemSubject::Error(_) => return None,
            _ => {
                self.diagnostics.push(Diagnostic::new(
                    operand.span,
                    "ALIGNOF expects a type or addressable object",
                ));
                return None;
            }
        };
        self.complete_layout_width(&ty, operand.span)?;
        self.value_storage_alignment(&ty)
            .map(u64::from)
            .or_else(|| {
                self.diagnostics.push(Diagnostic::new(
                    operand.span,
                    "layout alignment is incomplete for this type",
                ));
                None
            })
    }

    fn layout_offset_of(
        &mut self,
        scope: ScopeId,
        record_operand: &Expr,
        field_operand: &Expr,
    ) -> Option<u64> {
        let record = match self.classify_subject(scope, record_operand) {
            subject::SemSubject::TypeRef(type_ref) => type_ref.ty,
            subject::SemSubject::Error(_) => return None,
            _ => {
                self.diagnostics.push(Diagnostic::new(
                    record_operand.span,
                    "OFFSETOF first argument must be a record type",
                ));
                return None;
            }
        };
        let ExprKind::Name(field_name) = &field_operand.kind else {
            self.diagnostics.push(Diagnostic::new(
                field_operand.span,
                "OFFSETOF second argument must be an unqualified field name",
            ));
            return None;
        };
        if !self.ensure_named_record_layout(&record, record_operand.span) {
            return None;
        }
        let Some(field) = self.record_field_descriptor(&record, field_name) else {
            let record_name = record.as_record_base_name().unwrap_or("<non-record>");
            self.diagnostics.push(Diagnostic::new(
                field_operand.span,
                format!("record `{record_name}` has no field `{field_name}`"),
            ));
            return None;
        };
        Some(u64::from(field.offset))
    }

    fn complete_layout_width(&mut self, ty: &ValueType, span: Span) -> Option<u32> {
        if !ty.pointer && !self.ensure_named_record_layout(ty, span) {
            return None;
        }
        self.value_storage_width(ty).or_else(|| {
            self.diagnostics
                .push(Diagnostic::new(span, "layout is incomplete for this type"));
            None
        })
    }

    fn classify_module_member_subject(
        &mut self,
        scope: ScopeId,
        base: &Expr,
        member: &str,
        span: Span,
    ) -> Option<subject::SemSubject> {
        let ExprKind::Name(alias) = &base.kind else {
            return None;
        };
        let name = QualifiedName::new(vec![alias.clone(), member.to_string()]);
        match resolve_semantic_name(&self.symbols, &self.modules, scope, &name) {
            SemanticNameResolution::Symbol(symbol) => {
                Some(self.classify_symbol_subject(symbol, span))
            }
            SemanticNameResolution::PrivateMember { module, .. } => {
                let module = &self.modules[module.0 as usize].path;
                self.diagnostics.push(Diagnostic::new(
                    span,
                    format!(
                        "module `{}` member `{member}` is private",
                        module.display_name()
                    ),
                ));
                Some(self.subject_error(span))
            }
            SemanticNameResolution::MissingMember { module } => {
                let module = &self.modules[module.0 as usize].path;
                self.diagnostics.push(Diagnostic::new(
                    span,
                    format!(
                        "module `{}` has no public member `{member}`",
                        module.display_name()
                    ),
                ));
                Some(self.subject_error(span))
            }
            SemanticNameResolution::Unknown => None,
        }
    }

    fn classify_number_subject(
        &mut self,
        number: &NumberLiteral,
        span: Span,
    ) -> subject::SemSubject {
        if number.kind == NumberKind::Real {
            if !self.options.native_real {
                self.diagnostics.push(Diagnostic::new(
                    span,
                    "native REAL requires the modern profile",
                ));
                return subject::SemSubject::Expr(self.error_expr(span));
            }
            return match AtariReal::from_decimal(&number.text) {
                Ok(value) => subject::SemSubject::Expr(subject::SemExpr {
                    ty: ValueType::real(),
                    kind: subject::SemExprKind::Literal(subject::SemLiteral::Real {
                        source: number.clone(),
                        value,
                    }),
                    span,
                }),
                Err(error) => {
                    self.diagnostics
                        .push(Diagnostic::new(span, error.to_string()));
                    subject::SemSubject::Expr(self.error_expr(span))
                }
            };
        }

        subject::SemSubject::Expr(subject::SemExpr {
            ty: ScalarType::from_number_kind(number.kind)
                .map(ValueType::scalar)
                .unwrap_or_else(ValueType::error),
            kind: subject::SemExprKind::Literal(subject::SemLiteral::Number(number.clone())),
            span,
        })
    }

    fn classify_name_subject(
        &mut self,
        scope: ScopeId,
        name: &str,
        span: Span,
    ) -> subject::SemSubject {
        if self.lookup_symbol(scope, name).is_none() {
            if name.eq_ignore_ascii_case("NULL") {
                return subject::SemSubject::Expr(self.lower_null(scope, span, None));
            }
            if name.eq_ignore_ascii_case("CSTRING") {
                self.require_native_cstring(span);
                return subject::SemSubject::TypeRef(subject::SemTypeRef {
                    ty: ValueType::cstring(),
                    kind: subject::SemTypeRefKind::Inline(TypeRef { base: TypeBase::Named("SYS.CSTRING".into()), pointer: false }), span,
                });
            }
            let scalar = contextual_scalar_type_name(name);
            if let Some(scalar) = scalar {
                return subject::SemSubject::TypeRef(subject::SemTypeRef {
                    ty: ValueType::scalar(scalar),
                    kind: subject::SemTypeRefKind::Inline(TypeRef {
                        base: TypeBase::Fund(scalar.fund_type()),
                        pointer: false,
                    }),
                    span,
                });
            }
        }
        let Some(symbol_id) = self.lookup_symbol(scope, name) else {
            self.diagnostics
                .push(Diagnostic::new(span, format!("undefined symbol `{name}`")));
            return self.subject_error(span);
        };
        self.classify_symbol_subject(symbol_id, span)
    }

    fn contextual_scalar_cast_type(&self, scope: ScopeId, expr: &Expr) -> Option<ScalarType> {
        let name = enums::expression_name(expr)?;
        if let Some(id) = name.simple_name().and_then(|n| self.lookup_symbol(scope, n))
            && let Some(bound) = self.generics.bindings.get(&id) {
            return bound.as_scalar();
        }
        self.builtin_scalar_type(scope, &name)
    }

    fn classify_symbol_subject(&mut self, symbol_id: SymbolId, span: Span) -> subject::SemSubject {
        if self.generics.templates.contains_key(&symbol_id) {
            self.diagnostics.push(Diagnostic::new(span, "generic routine requires specialization"));
            return self.subject_error(span);
        }
        if let Some(flow) = &mut self.handler_flow
            && let Some(reads) = &mut flow.reads
            && flow.pending.contains(&symbol_id) && flow.writing != Some(span)
        {
            reads.entry(symbol_id).or_insert(span);
        }
        if self.symbols.symbols[symbol_id.0].class == SymbolClass::Const
            && !self.ensure_named_constant(symbol_id, span)
        {
            return self.subject_error(span);
        }
        if let Some(value) = self.enums.constants.get(&symbol_id).cloned() {
            return subject::SemSubject::Expr(subject::SemExpr {
                ty: value.value_type(), kind: subject::SemExprKind::Literal(subject::SemLiteral::Enum(value)), span,
            });
        }
        let symbol = &self.symbols.symbols[symbol_id.0];

        match symbol.class {
            SymbolClass::Generator => {
                self.diagnostics.push(Diagnostic::new(span,
                    "a GENERATOR can only be invoked in a bracketed array initializer"));
                self.subject_error(span)
            }
            SymbolClass::Data => {
                self.diagnostics.push(Diagnostic::new(span, "DATA labels require @label; they are not values or callable routines"));
                self.subject_error(span)
            }
            SymbolClass::Var | SymbolClass::Array | SymbolClass::Param => {
                subject::SemSubject::Place(subject::SemPlace {
                    ty: symbol.ty.clone().unwrap_or_else(ValueType::error),
                    access: if symbol.is_immutable { subject::PlaceAccess::ReadOnly } else { subject::PlaceAccess::Assignable },
                    kind: subject::SemPlaceKind::Symbol(symbol_id),
                    span,
                })
            }
            SymbolClass::Proc
            | SymbolClass::Func
            | SymbolClass::BuiltinProc
            | SymbolClass::BuiltinFunc => {
                subject::SemSubject::Callable(self.callable_subject(symbol_id, span))
            }
            SymbolClass::Type | SymbolClass::Record => {
                subject::SemSubject::TypeRef(subject::SemTypeRef {
                    ty: symbol.ty.clone().unwrap_or_else(|| {
                        if symbol.name.eq_ignore_ascii_case("STRING") {
                            fund_value(FundType::Char)
                        } else {
                            ValueType::aggregate(symbol.aggregate_identity(symbol_id))
                        }
                    }),
                    kind: subject::SemTypeRefKind::Symbol(symbol_id),
                    span,
                })
            }
            SymbolClass::Define => subject::SemSubject::Define(subject::SemDefineRef {
                symbol: symbol_id,
                span,
            }),
            SymbolClass::Const => match (
                self.constants.get(&symbol_id).copied(),
                self.real_constants.get(&symbol_id).cloned(),
            ) {
                (Some(value), _) => subject::SemSubject::Expr(subject::SemExpr {
                    ty: value.value_type(),
                    kind: subject::SemExprKind::Literal(subject::SemLiteral::Constant(value)),
                    span,
                }),
                (_, Some(value)) => subject::SemSubject::Expr(subject::SemExpr {
                    ty: ValueType::real(),
                    kind: subject::SemExprKind::Literal(subject::SemLiteral::Real {
                        source: value.source,
                        value: value.value,
                    }),
                    span,
                }),
                (None, None) => {
                    self.diagnostics.push(Diagnostic::new(
                        span,
                        format!(
                            "constant `{}` is not available before its declaration",
                            symbol.name
                        ),
                    ));
                    self.subject_error(span)
                }
            },
        }
    }

    fn callable_subject(&self, symbol_id: SymbolId, span: Span) -> subject::SemCallable {
        let symbol = &self.symbols.symbols[symbol_id.0];
        let signature = self.routines_by_symbol.get(&symbol_id);
        let return_type = signature
            .and_then(|signature| signature.return_type.clone())
            .or_else(|| symbol.ty.clone());
        let kind = signature
            .map(|signature| signature.kind.clone())
            .unwrap_or_else(|| callable_kind_from_symbol(symbol));
        let params = signature
            .map(|signature| signature.params.clone())
            .unwrap_or_default();
        let variadic = signature.and_then(|signature| signature.variadic.clone());
        let callable_kind = match symbol.class {
            SymbolClass::BuiltinProc | SymbolClass::BuiltinFunc => {
                subject::SemCallableKind::Builtin(symbol_id)
            }
            _ => subject::SemCallableKind::Function(symbol_id),
        };

        subject::SemCallable {
            ty: callable_type_from_parts(kind, params, variadic, return_type),
            kind: callable_kind,
            span,
        }
    }

    fn expect_expr(&mut self, scope: ScopeId, expr: &Expr, span: Span) -> subject::SemExpr {
        self.expect_expr_in_context(scope, expr, span, false)
    }

    fn expect_expr_in_context(
        &mut self,
        scope: ScopeId,
        expr: &Expr,
        span: Span,
        condition: bool,
    ) -> subject::SemExpr {
        match self.classify_subject_in_context(scope, expr, condition, None) {
            subject::SemSubject::Expr(expr) => expr,
            subject::SemSubject::Place(place) => self.place_value(place, expr.span, None),
            subject::SemSubject::Define(_) => subject::SemExpr {
                ty: ValueType::error(),
                kind: subject::SemExprKind::Raw(expr.text.clone()),
                span: expr.span,
            },
            subject::SemSubject::Callable(_) | subject::SemSubject::TypeRef(_) => {
                self.diagnostics
                    .push(Diagnostic::new(span, "expected value expression"));
                self.error_expr(expr.span)
            }
            subject::SemSubject::Error(_) => self.error_expr(expr.span),
        }
    }

    // A routine in a callback slot contributes its own signature, even before
    // we know the concrete generic parameter types. Pointer variables and
    // ordinary calls still use normal expression checking.
    fn named_callback(&mut self, scope: ScopeId, arg: &Expr) -> Option<subject::SemExpr> {
        let symbol = if let ExprKind::RoutineInstance { definition, arguments } = &arg.kind {
            let Some(id) = self.select_explicit(scope, definition, arguments, arg.span) else {
                return Some(self.error_expr(arg.span));
            };
            id
        } else {
            let name = enums::expression_name(arg)?;
            let SemanticNameResolution::Symbol(id) =
                resolve_semantic_name(&self.symbols, &self.modules, scope, &name)
            else { return None };
            if !matches!(self.symbols.symbols[id.0].class,
                SymbolClass::Proc | SymbolClass::Func | SymbolClass::BuiltinProc | SymbolClass::BuiltinFunc)
            {
                return None;
            }
            id
        };
        if self.layout_intrinsics.contains_key(&symbol) {
            self.diagnostics.push(Diagnostic::new(arg.span, "compile-time layout queries have no runtime address"));
            return Some(self.error_expr(arg.span));
        }
        let subject::SemSubject::Callable(callable) = self.classify_symbol_subject(symbol, arg.span) else {
            return Some(self.error_expr(arg.span));
        };
        let value = subject::SemExpr {
            ty: ValueType::callable_pointer(callable.ty),
            kind: subject::SemExprKind::AddressOfSymbol(symbol),
            span: arg.span,
        };
        self.record_sem_expr(&value);
        Some(value)
    }

    fn expect_argument_expr(
        &mut self,
        scope: ScopeId,
        expr: &Expr,
        span: Span,
        expected: Option<&ValueType>,
    ) -> subject::SemExpr {
        if expr.contextual_member().is_some() {
            return self.lower_expr_for_expected_type(scope, expr, expected);
        }
        if self.options.generic_parameters && expected.and_then(ValueType::as_callable_pointer).is_some()
            && let Some(callback) = self.named_callback(scope, expr)
        {
            return callback;
        }
        if self.is_builtin_null(scope, expr) {
            return self.lower_null(scope, expr.span, expected);
        }
        let subject = self.classify_subject(scope, expr);
        if let (Some(expected), subject::SemSubject::Callable(callable)) = (expected, &subject)
            && routine_address_can_pass_as(expected)
        {
            if expected.as_callable_pointer().is_some_and(|s| s.has_aggregate_boundary() || callable.ty.has_aggregate_boundary())
                && expected.as_callable_pointer() != Some(&callable.ty) {
                self.diagnostics.push(Diagnostic::new(span, "aggregate callable requires the exact nominal signature"));
                return self.error_expr(expr.span);
            }
            return match &callable.kind {
                subject::SemCallableKind::Function(symbol_id)
                | subject::SemCallableKind::Builtin(symbol_id) => subject::SemExpr {
                    ty: routine_address_value_type(expected),
                    kind: subject::SemExprKind::AddressOfSymbol(*symbol_id),
                    span: expr.span,
                },
                subject::SemCallableKind::FunctionValue(value) => (**value).clone(),
                subject::SemCallableKind::Error => self.error_expr(expr.span),
            };
        }

        match subject {
            subject::SemSubject::Expr(expr) => expr,
            subject::SemSubject::Place(place) => self.place_value(place, expr.span, expected),
            subject::SemSubject::Define(_) => subject::SemExpr {
                ty: ValueType::error(),
                kind: subject::SemExprKind::Raw(expr.text.clone()),
                span: expr.span,
            },
            subject::SemSubject::Callable(_) | subject::SemSubject::TypeRef(_) => {
                self.diagnostics
                    .push(Diagnostic::new(span, "expected value expression"));
                self.error_expr(expr.span)
            }
            subject::SemSubject::Error(_) => self.error_expr(expr.span),
        }
    }

    fn expect_place(&mut self, scope: ScopeId, expr: &Expr, span: Span) -> subject::SemPlace {
        match self.classify_subject(scope, expr) {
            subject::SemSubject::Place(place) => {
                // Destination-only uses still consume their resolved type.
                // Capability checks must see field/index/pointer stores even
                // when no expression ever reads that scalar representation.
                self.record_sem_place_with_class(&place, ExprClass::LValue);
                place
            },
            subject::SemSubject::Callable(callable) => subject::SemPlace {
                ty: ValueType::callable_pointer(callable.ty),
                access: subject::PlaceAccess::RoutineTargetOnly,
                kind: subject::SemPlaceKind::Error,
                span: expr.span,
            },
            subject::SemSubject::Expr(_)
            | subject::SemSubject::TypeRef(_)
            | subject::SemSubject::Define(_) => {
                self.diagnostics
                    .push(Diagnostic::new(span, "invalid assignment target"));
                self.error_place(expr.span)
            }
            subject::SemSubject::Error(_) => self.error_place(expr.span),
        }
    }

    fn expect_callable(&mut self, scope: ScopeId, expr: &Expr, span: Span) -> subject::SemCallable {
        match self.classify_subject(scope, expr) {
            subject::SemSubject::Callable(callable) => callable,
            subject::SemSubject::Place(place) => {
                if self.inline_array_type(&place).is_some() {
                    self.diagnostics.push(Diagnostic::new(
                        span,
                        "embedded array field must be indexed before calling an element",
                    ));
                    return self.error_callable(span);
                }
                if let Some(callable) = place.ty.as_callable_pointer().cloned() {
                    subject::SemCallable {
                        ty: callable,
                        kind: subject::SemCallableKind::FunctionValue(Box::new(subject::SemExpr {
                            ty: place.ty.clone(),
                            kind: subject::SemExprKind::Load(Box::new(place)),
                            span: expr.span,
                        })),
                        span: expr.span,
                    }
                } else {
                    let message = match &expr.kind {
                        ExprKind::Name(name) => format!("`{name}` is not callable"),
                        _ => "invalid call target".to_string(),
                    };
                    self.diagnostics.push(Diagnostic::new(span, message));
                    self.error_callable(expr.span)
                }
            }
            subject::SemSubject::Error(_) => self.error_callable(expr.span),
            _ => {
                let message = match &expr.kind {
                    ExprKind::Name(name) => format!("`{name}` is not callable"),
                    _ => "invalid call target".to_string(),
                };
                self.diagnostics.push(Diagnostic::new(span, message));
                self.error_callable(expr.span)
            }
        }
    }

    fn can_subject_be_indexed(&mut self, scope: ScopeId, expr: &Expr) -> bool {
        match self.classify_subject(scope, expr) {
            subject::SemSubject::Place(place) => self.place_can_be_indexed(&place),
            subject::SemSubject::Expr(expr) => expr.ty.is_pointer(),
            _ => false,
        }
    }

    fn place_can_be_indexed(&self, place: &subject::SemPlace) -> bool {
        self.array_place_type(place).is_some() || place.ty.is_pointer()
    }

    fn indexed_place_type_or_diagnostic(
        &mut self,
        base: &subject::SemPlace,
        index: &subject::SemExpr,
        span: Span,
    ) -> ValueType {
        self.validate_index_type(&index.ty, index.span);
        if let Some(array_type) = self.array_place_type(base) {
            return *array_type.element;
        }
        if base.ty.is_pointer() {
            return indexed_value_type(Some(&base.ty)).unwrap_or_else(ValueType::error);
        }
        if !base.ty.is_error() {
            self.diagnostics.push(Diagnostic::new(
                span,
                "indexing requires an array or pointer",
            ));
        }
        ValueType::error()
    }

    fn validate_index_type(&mut self, ty: &ValueType, span: Span) {
        if !ty.is_error() && !is_numeric_scalar(ty) {
            self.diagnostics
                .push(Diagnostic::new(span, "index must be numeric"));
        }
    }

    fn subject_error(&self, span: Span) -> subject::SemSubject {
        subject::SemSubject::Error(subject::SemErrorSubject { span })
    }

    fn error_expr(&self, span: Span) -> subject::SemExpr {
        subject::SemExpr {
            ty: ValueType::error(),
            kind: subject::SemExprKind::Error,
            span,
        }
    }

    fn error_place(&self, span: Span) -> subject::SemPlace {
        subject::SemPlace {
            ty: ValueType::error(),
            access: subject::PlaceAccess::Error,
            kind: subject::SemPlaceKind::Error,
            span,
        }
    }

    fn error_callable(&self, span: Span) -> subject::SemCallable {
        subject::SemCallable {
            ty: CallableType::unknown_proc(),
            kind: subject::SemCallableKind::Error,
            span,
        }
    }

    fn validate_call_statement(&mut self, scope: ScopeId, expr: &Expr, span: Span) {
        let ExprKind::Call { callee, args } = &expr.kind else {
            // The parser also uses Stmt::Call for a bare statement. A raw
            // expression can have an error type without any prior diagnostic.
            // Do not let it become an indirect callee during SemIR lowering.
            let before = self.diagnostics.len();
            let target = self.classify_subject(scope, expr);
            self.record_subject_types(expr, &target);
            let invalid = match &target {
                subject::SemSubject::Expr(value) => value.ty.is_error(),
                subject::SemSubject::Place(place) => place.ty.is_error(),
                subject::SemSubject::Callable(_) | subject::SemSubject::Define(_) => false,
                subject::SemSubject::Error(_) | subject::SemSubject::TypeRef(_) => true,
            };
            if invalid && self.diagnostics.len() == before {
                self.diagnostics.push(Diagnostic::new(span, "invalid call statement"));
            }
            return;
        };

        if let ExprKind::Name(name) = &callee.kind
            && name.eq_ignore_ascii_case("YIELD") && self.lookup_symbol(scope, name).is_none()
        {
            self.diagnostics.push(Diagnostic::new(span, "YIELD requires a GENERATOR body"));
            return;
        }
        if self.trig_intrinsic(scope, callee).is_some() {
            self.diagnostics.push(Diagnostic::new(span,
                "SIN256 and COS256 are compile-time expressions and cannot be called as statements"));
            return;
        }
        self.validate_call(scope, callee, args, span);
    }

    fn lower_expr(&mut self, scope: ScopeId, expr: &Expr) -> subject::SemExpr {
        self.lower_expr_in_context(scope, expr, false)
    }

    fn lower_expr_in_context(
        &mut self,
        scope: ScopeId,
        expr: &Expr,
        condition: bool,
    ) -> subject::SemExpr {
        self.lower_expr_with_expected_context(scope, expr, condition, None)
    }

    fn lower_expr_for_expected_type(
        &mut self,
        scope: ScopeId,
        expr: &Expr,
        expected: Option<&ValueType>,
    ) -> subject::SemExpr {
        self.lower_expr_with_expected_context(scope, expr, false, expected)
    }

    fn lower_expr_with_expected_context(
        &mut self,
        scope: ScopeId,
        expr: &Expr,
        condition: bool,
        expected: Option<&ValueType>,
    ) -> subject::SemExpr {
        if expected.is_some_and(|ty| ty.pointer) && self.const_array_expr(scope, expr) {
            self.diagnostics.push(Diagnostic::new(expr.span, "cannot convert a CONST array to a writable pointer or array argument"));
            return self.error_expr(expr.span);
        }
        if self.is_builtin_null(scope, expr) {
            let value = self.lower_null(scope, expr.span, expected);
            self.record_sem_expr(&value);
            return value;
        }
        let mut subject = self.classify_subject_in_context(scope, expr, condition, expected);
        if let subject::SemSubject::Callable(callable) = &subject
            && expected.and_then(ValueType::as_callable_pointer)
                .is_some_and(|s| s.has_aggregate_boundary() || callable.ty.has_aggregate_boundary())
            && let subject::SemCallableKind::Function(id) | subject::SemCallableKind::Builtin(id) = callable.kind
        {
            subject = subject::SemSubject::Expr(subject::SemExpr {
                ty: ValueType::callable_pointer(callable.ty.clone()),
                kind: subject::SemExprKind::AddressOfSymbol(id), span: expr.span,
            });
        }
        if let subject::SemSubject::Place(place) = &subject
            && (self.contextual_array_value_type(place).is_some()
                || (place.ty.is_record() && expected.is_some_and(|ty| !ty.is_record())))
        {
            subject = subject::SemSubject::Expr(self.place_value(place.clone(), expr.span, expected));
        }
        if matches!(subject, subject::SemSubject::TypeRef(_)) {
            self.diagnostics
                .push(Diagnostic::new(expr.span, "expected value expression"));
        }
        self.record_subject_types(expr, &subject);
        self.expr_from_subject(expr, &subject)
    }

    fn observe_expr(
        &self,
        span: Span,
        class: ExprClass,
        ty: Option<ValueType>,
    ) -> ExpressionObservation {
        ExpressionObservation { span, class, ty }
    }

    fn expr_from_subject(&self, expr: &Expr, subject: &subject::SemSubject) -> subject::SemExpr {
        match subject {
            subject::SemSubject::Expr(expr_subject) => expr_subject.clone(),
            subject::SemSubject::Place(place) => {
                if matches!(
                    expr.kind,
                    ExprKind::Unary {
                        op: UnaryOp::Deref,
                        ..
                    }
                ) {
                    subject::SemExpr {
                        ty: place.ty.clone(),
                        kind: subject::SemExprKind::Load(Box::new(place.clone())),
                        span: place.span,
                    }
                } else {
                    subject::SemExpr {
                        ty: place.ty.clone(),
                        kind: subject::SemExprKind::Load(Box::new(place.clone())),
                        span: expr.span,
                    }
                }
            }
            subject::SemSubject::Define(_) => subject::SemExpr {
                ty: ValueType::error(),
                kind: subject::SemExprKind::Raw(expr.text.clone()),
                span: expr.span,
            },
            subject::SemSubject::Callable(_)
            | subject::SemSubject::TypeRef(_)
            | subject::SemSubject::Error(_) => self.error_expr(expr.span),
        }
    }

    fn record_subject_types(&mut self, expr: &Expr, subject: &subject::SemSubject) {
        match subject {
            subject::SemSubject::Expr(expr_subject) => self.record_sem_expr(expr_subject),
            subject::SemSubject::Place(place) => {
                let class = if matches!(
                    expr.kind,
                    ExprKind::Unary {
                        op: UnaryOp::Deref,
                        ..
                    }
                ) {
                    ExprClass::Value
                } else {
                    ExprClass::LValue
                };
                self.record_sem_place_with_class(place, class);
            }
            subject::SemSubject::Callable(callable) => self.record_sem_callable(callable),
            subject::SemSubject::TypeRef(type_ref) => self.expression_observations.push(
                self.observe_expr(type_ref.span, ExprClass::Unknown, Some(type_ref.ty.clone())),
            ),
            subject::SemSubject::Define(define_ref) => self
                .expression_observations
                .push(self.observe_expr(define_ref.span, ExprClass::Unknown, None)),
            subject::SemSubject::Error(error) => self
                .expression_observations
                .push(self.observe_expr(error.span, ExprClass::Unknown, Some(ValueType::error()))),
        }
    }

    fn record_sem_expr(&mut self, expr: &subject::SemExpr) {
        match &expr.kind {
            subject::SemExprKind::Check(operand) => self.record_sem_expr(operand),
            subject::SemExprKind::Selection { expressions: args } | subject::SemExprKind::VariantConstructor { args, .. } => {
                for arg in args { self.record_sem_expr(arg); }
            }
            subject::SemExprKind::Load(place) => {
                self.record_sem_place_with_class(place, ExprClass::LValue);
                return;
            }
            subject::SemExprKind::AddressOf(place) => {
                self.record_sem_place_with_class(place, ExprClass::LValue);
            }
            subject::SemExprKind::AddressOfSymbol(_) => {}
            subject::SemExprKind::Cast { expr, .. } => self.record_sem_expr(expr),
            subject::SemExprKind::Unary { expr, .. } => self.record_sem_expr(expr),
            subject::SemExprKind::Trig256 { phase: left, amplitude: right, .. }
            | subject::SemExprKind::Binary { left, right, .. } => {
                self.record_sem_expr(left);
                self.record_sem_expr(right);
            }
            subject::SemExprKind::Call { callee, args } => {
                self.record_sem_callable(callee);
                for arg in args {
                    self.record_sem_expr(arg);
                }
            }
            subject::SemExprKind::Literal(_)
            | subject::SemExprKind::CurrentLocation
            | subject::SemExprKind::Raw(_)
            | subject::SemExprKind::Error => {}
        }

        self.expression_observations.push(self.typed_sem_expr(expr));
    }

    fn record_sem_place_with_class(&mut self, place: &subject::SemPlace, class: ExprClass) {
        match &place.kind {
            subject::SemPlaceKind::Field { base, .. } => {
                self.record_sem_place_with_class(base, ExprClass::LValue);
            }
            subject::SemPlaceKind::Index { base, index } => {
                self.record_sem_place_with_class(base, ExprClass::LValue);
                self.record_sem_expr(index);
            }
            subject::SemPlaceKind::MultiIndex { base, coordinates, .. } => {
                self.record_sem_place_with_class(base, ExprClass::LValue);
                for coordinate in coordinates { self.record_sem_expr(coordinate); }
            }
            subject::SemPlaceKind::Deref(pointer) => self.record_sem_expr(pointer),
            subject::SemPlaceKind::Symbol(_) | subject::SemPlaceKind::Error => {}
        }

        self.expression_observations.push(self.observe_expr(
            place.span,
            class,
            Some(place.ty.clone()),
        ));
    }

    fn record_sem_callable(&mut self, callable: &subject::SemCallable) {
        if let subject::SemCallableKind::FunctionValue(expr) = &callable.kind {
            self.record_sem_expr(expr);
        }
        self.expression_observations.push(self.observe_expr(
            callable.span,
            ExprClass::Callable,
            callable.ty.return_type.clone(),
        ));
    }

    fn typed_sem_expr(&self, expr: &subject::SemExpr) -> ExpressionObservation {
        self.observe_expr(expr.span, sem_expr_class(expr), Some(expr.ty.clone()))
    }

    fn validate_call(&mut self, scope: ScopeId, callee: &Expr, args: &[Expr], span: Span) {
        if self.generic_call(scope,callee,args,span).is_some(){ return; }
        if self.can_subject_be_indexed(scope, callee) {
            self.index_subject(scope, callee, args, span);
            return;
        }

        let callable = self.expect_callable(scope, callee, span);
        self.validate_callable_args(scope, &callable, args, span);
    }

    fn call_value_type_or_error(
        &mut self,
        callable: &subject::SemCallable,
        span: Span,
    ) -> ValueType {
        if matches!(callable.kind, subject::SemCallableKind::Error) {
            return ValueType::error();
        }
        if callable.ty.return_type.is_none() {
            self.diagnostics.push(Diagnostic::new(
                span,
                "procedure call cannot be used as a value",
            ));
            return ValueType::error();
        }

        callable
            .ty
            .return_type
            .clone()
            .unwrap_or_else(ValueType::error)
    }

    fn validate_callable_args(
        &mut self,
        scope: ScopeId,
        callable: &subject::SemCallable,
        args: &[Expr],
        span: Span,
    ) {
        let symbol_id = match &callable.kind {
            subject::SemCallableKind::Function(symbol_id)
            | subject::SemCallableKind::Builtin(symbol_id) => *symbol_id,
            subject::SemCallableKind::Error => return,
            _ => {
                if !self.options.algebraic_types.indirect_aggregate_calls
                    && callable.ty.params.iter().chain(callable.ty.return_type.iter()).any(ValueType::is_record) {
                    self.diagnostics.push(Diagnostic::new(span, "typed indirect aggregate calls are not supported yet"));
                    return;
                }
                self.validate_signature_args(scope, "<function pointer>", &callable.ty, args, span);
                return;
            }
        };
        let name = self.symbols.symbols[symbol_id.0].name.clone();
        self.validate_user_call_args(scope, symbol_id, &name, args, span);
    }

    fn validate_user_call_args(
        &mut self,
        scope: ScopeId,
        symbol_id: SymbolId,
        name: &str,
        args: &[Expr],
        span: Span,
    ) {
        let Some(signature) = self.routines_by_symbol.get(&symbol_id).cloned() else {
            return;
        };

        if self.options.algebraic_types.aggregate_calls
            && signature.params.iter().chain(signature.return_type.iter()).any(ValueType::is_record)
            && args.len() != signature.params.len() {
            self.diagnostics.push(Diagnostic::new(span,
                format!("aggregate call `{name}` requires all {} arguments, got {}", signature.params.len(), args.len())));
            return;
        }

        if signature.variadic.is_none() && args.len() > signature.params.len() {
            self.diagnostics.push(Diagnostic::new(
                span,
                format!(
                    "`{name}` expects at most {} argument(s), got {}",
                    signature.params.len(),
                    args.len()
                ),
            ));
            return;
        }

        for (index, arg) in args.iter().enumerate() {
            let Some(expected) = signature.params.get(index).or(signature.variadic.as_ref()) else {
                continue;
            };
            let actual = self.lower_expr_for_expected_type(scope, arg, Some(expected));
            if !actual.ty.is_error()
                && !self.type_can_pass_arg_expr(scope, expected, arg, &actual.ty)
            {
                self.diagnostics.push(Diagnostic::new(
                    diagnostic_span(arg.span, span),
                    format!(
                        "`{name}` argument {} expects {:?}, got {:?}",
                        index + 1,
                        expected,
                        actual.ty
                    ),
                ));
            }
        }
    }

    fn validate_signature_args(
        &mut self,
        scope: ScopeId,
        name: &str,
        signature: &CallableType,
        args: &[Expr],
        span: Span,
    ) {
        if signature.variadic.is_none() && args.len() != signature.params.len() {
            self.diagnostics.push(Diagnostic::new(
                span,
                format!(
                    "`{name}` expects {} argument(s), got {}",
                    signature.params.len(),
                    args.len()
                ),
            ));
            return;
        }
        if signature.variadic.is_some() && args.len() < signature.params.len() {
            self.diagnostics.push(Diagnostic::new(
                span,
                format!(
                    "`{name}` expects at least {} argument(s), got {}",
                    signature.params.len(),
                    args.len()
                ),
            ));
            return;
        }

        for (index, arg) in args.iter().enumerate() {
            let Some(expected) = signature.params.get(index).or(signature.variadic.as_ref()) else {
                continue;
            };
            let actual = self.lower_expr_for_expected_type(scope, arg, Some(expected));
            if !actual.ty.is_error()
                && !self.type_can_pass_arg_expr(scope, expected, arg, &actual.ty)
            {
                self.diagnostics.push(Diagnostic::new(
                    diagnostic_span(arg.span, span),
                    format!(
                        "`{name}` argument {} expects {:?}, got {:?}",
                        index + 1,
                        expected,
                        actual.ty
                    ),
                ));
            }
        }
    }

    fn type_can_pass_arg_expr(
        &self,
        scope: ScopeId,
        expected: &ValueType,
        arg: &Expr,
        actual: &ValueType,
    ) -> bool {
        if expected.pointer {
            return self.pointer_target_accepts_expr(scope, expected, arg, actual);
        }

        type_can_pass_arg(expected, actual)
    }

    fn is_const_array(&self, id: SymbolId) -> bool {
        self.is_array_symbol(id) && self.symbols.symbols[id.0].is_immutable
    }

    fn const_array_expr(&self, scope: ScopeId, expr: &Expr) -> bool {
        // Preserve read-only access through element addresses and offset
        // arithmetic. An explicit conversion to a numeric address ends it.
        let expr = match &expr.kind {
            ExprKind::Binary { op: BinaryOp::Add | BinaryOp::Sub, left, right } => {
                return self.const_array_expr(scope, left) || self.const_array_expr(scope, right);
            }
            ExprKind::Unary { op: UnaryOp::AddressOf, expr } => match &expr.kind {
                ExprKind::Unary { op: UnaryOp::Deref, expr } => return self.const_array_expr(scope, expr),
                ExprKind::Call { callee, .. } => callee.as_ref(),
                ExprKind::Index { base, .. } => base.as_ref(),
                _ => expr.as_ref(),
            },
            _ => expr,
        };
        enums::expression_name(expr).is_some_and(|name| matches!(
            resolve_semantic_name(&self.symbols, &self.modules, scope, &name),
            SemanticNameResolution::Symbol(id) if self.is_const_array(id)
        ))
    }

    fn pointer_target_accepts_expr(
        &self,
        scope: ScopeId,
        expected: &ValueType,
        expr: &Expr,
        actual: &ValueType,
    ) -> bool {
        debug_assert!(expected.pointer);
        if expected.is_cstring() || actual.is_cstring() { return expected == actual; }
        if actual.pointer {
            return pointer_value_types_compatible(expected, actual);
        }
        if let Some(actual) = self.array_decay_pointer_type(scope, expr) {
            return array_decay_pointer_types_compatible(expected, &actual);
        }
        if self.routine_address_expr_type(scope, expr).is_some() {
            return true;
        }
        if matches!(expr.kind, ExprKind::Number(_)) && actual.as_scalar().is_some() {
            return true;
        }
        if actual.base == ValueTypeBase::Fund(FundType::Card) {
            return true;
        }
        if expected.is_error() {
            return true;
        }
        if !expected.same_record_family(actual) {
            return false;
        }

        if expected.as_record_identity().is_some() {
            self.expr_is_addressable_place(scope, expr)
        } else {
            false
        }
    }

    fn array_decay_pointer_type(&self, scope: ScopeId, expr: &Expr) -> Option<ValueType> {
        if let Some(array_type) = self
            .array_place_types
            .get(&ExpressionSite::new(scope, expr.span))
        {
            return Some(array_type.pointer_type());
        }
        let symbol_id = self.symbol_id_for_place_expr(scope, expr)?;
        self.array_element_type(symbol_id)
            .map(ValueType::pointer_to)
    }

    fn routine_address_expr_type(&self, scope: ScopeId, expr: &Expr) -> Option<ValueType> {
        let ExprKind::Name(name) = &expr.kind else {
            return None;
        };
        let symbol_id = self.lookup_symbol(scope, name)?;
        let symbol = &self.symbols.symbols[symbol_id.0];
        matches!(
            symbol.class,
            SymbolClass::Proc
                | SymbolClass::Func
                | SymbolClass::BuiltinProc
                | SymbolClass::BuiltinFunc
        )
        .then(|| fund_value(FundType::Card))
    }

    fn array_element_type(&self, symbol_id: SymbolId) -> Option<ValueType> {
        if self.is_array_symbol(symbol_id) {
            self.symbols.symbols[symbol_id.0].ty.clone()
        } else {
            None
        }
    }

    fn is_array_symbol(&self, symbol_id: SymbolId) -> bool {
        self.array_symbols.contains(&symbol_id)
    }

    fn expr_is_addressable_place(&self, scope: ScopeId, expr: &Expr) -> bool {
        self.symbol_id_for_place_expr(scope, expr)
            .map(|symbol_id| &self.symbols.symbols[symbol_id.0])
            .is_some_and(|symbol| {
                matches!(
                    symbol.class,
                    SymbolClass::Var | SymbolClass::Array | SymbolClass::Param
                )
            })
    }

    fn symbol_id_for_place_expr(&self, scope: ScopeId, expr: &Expr) -> Option<SymbolId> {
        match &expr.kind {
            ExprKind::Name(name) => self.lookup_symbol(scope, name),
            _ => None,
        }
    }

    fn lookup_symbol(&self, scope: ScopeId, name: &str) -> Option<SymbolId> {
        self.symbols.lookup(scope, name)
    }

    fn resolve_qualified_symbol(
        &mut self,
        scope: ScopeId,
        name: &QualifiedName,
        span: Span,
    ) -> Option<SymbolId> {
        match resolve_semantic_name(&self.symbols, &self.modules, scope, name) {
            SemanticNameResolution::Symbol(symbol) => Some(symbol),
            SemanticNameResolution::PrivateMember { module, .. } => {
                let module_name = self.modules[module.0 as usize].path.display_name();
                let member = name.components.last().map(String::as_str).unwrap_or("");
                self.diagnostics.push(Diagnostic::new(
                    span,
                    format!("module `{module_name}` member `{member}` is private"),
                ));
                None
            }
            SemanticNameResolution::MissingMember { module } => {
                let module_name = self.modules[module.0 as usize].path.display_name();
                let member = name.components.last().map(String::as_str).unwrap_or("");
                self.diagnostics.push(Diagnostic::new(
                    span,
                    format!("module `{module_name}` has no public member `{member}`"),
                ));
                None
            }
            SemanticNameResolution::Unknown => {
                self.diagnostics
                    .push(Diagnostic::new(span, format!("undefined symbol `{name}`")));
                None
            }
        }
    }

    fn analyze_decl(&mut self, scope: ScopeId, decl: &Decl, is_param: bool) {
        if let Decl::Type(declaration) = decl && !declaration.parameters.is_empty() {
            if !self.options.algebraic_types.generic_types {
                self.diagnostics.push(Diagnostic::new(declaration.span, "generic TYPE definitions require the modern generic-types capability"));
            }
            if let Some(id) = self.symbols.lookup_exact(scope, &declaration.name) { self.validate_generic_template(id); }
            return;
        }
        if self.analyze_predeclared_aggregate_type(scope, decl) { return; }
        match decl {
            Decl::Var(var) => self.analyze_var_decl(scope, var, is_param),
            Decl::Const(constants) => self.analyze_const_decl(scope, constants),
            Decl::Type(type_decl) => {
                if matches!(type_decl.definition, TypeDefinition::Alias(_)) {
                    self.diagnostics.push(Diagnostic::new(type_decl.span, "type aliases require the modern profile"));
                    return;
                }
                if let TypeDefinition::Union(fields) = &type_decl.definition {
                    if let Some(owner) = self.declare(scope, type_decl.name.clone(), SymbolClass::Type, None, type_decl.span) {
                        self.define_union(scope, owner, fields, type_decl.span);
                    }
                    return;
                }
                if let TypeDefinition::Variant(alternatives) = &type_decl.definition {
                    if let Some(owner) = self.declare(scope, type_decl.name.clone(), SymbolClass::Type, None, type_decl.span) {
                        self.define_variant(scope, owner, alternatives, type_decl.span);
                    }
                    return;
                }
                if let TypeDefinition::Enum(members) = &type_decl.definition {
                    if let Some(owner) = self.declare(scope, type_decl.name.clone(), SymbolClass::Type, None, type_decl.span) {
                        self.define_enum(scope, owner, members, type_decl.span);
                    }
                    return;
                }
                let TypeDefinition::Record(fields) = &type_decl.definition else {
                    unreachable!()
                };
                if let Some(owner) = self.declare(
                    scope,
                    type_decl.name.clone(),
                    SymbolClass::Type,
                    None,
                    type_decl.span,
                ) {
                    self.remember_record_fields(scope, owner, &type_decl.name, fields);
                }
                for field in fields {
                    self.validate_record_field_decl(scope, field);
                }
            }
            Decl::Record(record_decl) => {
                if let Some(owner) = self.declare(
                    scope,
                    record_decl.name.clone(),
                    SymbolClass::Record,
                    None,
                    record_decl.span,
                ) {
                    self.remember_record_fields(
                        scope,
                        owner,
                        &record_decl.name,
                        &record_decl.fields,
                    );
                }
                for field in &record_decl.fields {
                    self.validate_record_field_decl(scope, field);
                }
            }
        }
    }

    fn analyze_const_decl(&mut self, scope: ScopeId, declaration: &ConstDecl) {
        for entry in &declaration.entries {
            let Some(symbol_id) = self.declare(
                scope,
                entry.name.clone(),
                SymbolClass::Const,
                None,
                entry.span,
            ) else {
                continue;
            };

            self.evaluate_declared_const(scope, symbol_id, declaration.declared_type.clone(), entry);
        }
    }

    fn validate_predeclared_define(&mut self, define: &DefineDecl) {
        for entry in &define.entries {
            if define_value_contains_define_directive(&entry.value) {
                self.diagnostics.push(Diagnostic::new(
                    entry.span,
                    "nested DEFINE directives are not allowed",
                ));
            }
        }
    }

    fn validate_predeclared_record_type(&mut self, scope: ScopeId, name: &str, fields: &[VarDecl]) {
        if let Some(owner) = self.symbols.lookup_exact(scope, name) {
            self.remember_record_fields(scope, owner, name, fields);
        }
        for field in fields {
            self.validate_record_field_decl(scope, field);
        }
    }

    fn evaluate_declared_const(
        &mut self,
        scope: ScopeId,
        symbol_id: SymbolId,
        declared_type: Option<ConstDeclaredType>,
        entry: &ConstEntry,
    ) {
        let expression = self.lower_expr(scope, &entry.value);
        let expected_enum = if let Some(ConstDeclaredType::Named(name)) = &declared_type {
            let ty = TypeRef { base: TypeBase::Named(name.clone()), pointer: false };
            self.validate_type_ref(scope, &ty, entry.span);
            let expected = self.value_type_from_type_ref(scope, &ty);
            if expected.as_enum().is_none() && expected.as_scalar().is_none() {
                self.diagnostics.push(Diagnostic::new(entry.span, "named CONST annotation must be a scalar or enum type"));
                return;
            }
            expected.as_enum().is_some().then_some(expected)
        } else { None };
        if expected_enum.is_some() || expression.ty.as_enum().is_some() {
            let scalar_annotation = declared_type.is_some() && expected_enum.is_none();
            let expected = expected_enum.unwrap_or_else(|| expression.ty.clone());
            if expected != expression.ty || scalar_annotation {
                self.diagnostics.push(Diagnostic::new(entry.span, "enum CONST requires a value of the exact enum type; use an explicit conversion"));
                return;
            }
            match self.evaluate_const_expr(&expression) {
                Ok(value) => {
                    self.enums.constants.insert(symbol_id, EnumValue { identity: expected.as_enum().unwrap().clone(), bits: value.bits as u8 });
                    self.symbols.symbols[symbol_id.0].ty = Some(expected);
                }
                Err(message) => self.diagnostics.push(Diagnostic::new(entry.span, message)),
            }
            return;
        }
        if declared_type == Some(ConstDeclaredType::Real) {
            if !self.options.native_real {
                self.symbols.symbols[symbol_id.0].ty = Some(ValueType::error());
                self.diagnostics.push(Diagnostic::new(
                    entry.value.span,
                    "typed CONST REAL requires the modern profile",
                ));
                return;
            }
            let Some(value) = static_subject_real(&expression) else {
                self.symbols.symbols[symbol_id.0].ty = Some(ValueType::error());
                self.diagnostics.push(Diagnostic::new(
                    entry.value.span,
                    "CONST REAL currently requires a signed REAL literal or earlier CONST REAL",
                ));
                return;
            };
            self.symbols.symbols[symbol_id.0].ty = Some(ValueType::real());
            self.real_constants.insert(
                symbol_id,
                RealConstValue {
                    source: NumberLiteral {
                        text: entry.value.text.clone(),
                        kind: NumberKind::Real,
                        value: None,
                    },
                    value,
                },
            );
            return;
        }

        let declared_scalar = match declared_type.as_ref() {
            Some(ConstDeclaredType::Fund(fund)) => Some(ScalarType::from_fund(*fund)),
            Some(ConstDeclaredType::Named(name)) => self.builtin_scalar_type(scope, name),
            Some(ConstDeclaredType::Real) | None => None,
        };
        match self.evaluate_const_expr(&expression).map(|value| {
            declared_scalar.map_or(value, |ty| value.cast_for_layout(ty, TargetLayout::for_target(self.options.target)))
        }) {
            Ok(value) => {
                self.symbols.symbols[symbol_id.0].ty = Some(value.value_type());
                self.constants.insert(symbol_id, value);
            }
            Err(message) => {
                self.symbols.symbols[symbol_id.0].ty = Some(ValueType::error());
                // Executable-expression checking also diagnoses statically
                // zero divisors. Do not report the same failed CONST twice.
                if !message.contains("by zero") || !self.diagnostics.iter().any(|diagnostic| {
                    diagnostic.span.start >= entry.value.span.start
                        && diagnostic.span.end <= entry.value.span.end
                        && diagnostic.message.contains("by zero")
                }) {
                    self.diagnostics.push(Diagnostic::new(entry.value.span, message));
                }
            }
        }
    }

    fn validate_predeclared_var(&mut self, scope: ScopeId, declaration: &VarDecl) {
        if declaration.qualifiers.is_own {
            self.diagnostics.push(Diagnostic::new(
                declaration.span,
                "OWN requires a routine-local declaration",
            ));
        }
        self.validate_type_ref(scope, &declaration.ty, declaration.span);
        let ty = self.value_type_from_type_ref(scope, &declaration.ty);
        self.validate_variant_storage(&ty, declaration);
        if declaration.qualifiers.is_volatile && declaration.ty.pointer {
            self.diagnostics.push(Diagnostic::new(
                declaration.span,
                "VOLATILE pointer declarations are ambiguous; volatile pointee syntax is not supported yet",
            ));
        }

        for entry in &declaration.entries {
            if let Some(symbol_id) = self.symbols.lookup_exact(scope, &entry.name) {
                self.symbols.symbols[symbol_id.0].ty = Some(ty.clone());
                let inherits_volatile = declaration.storage == VarStorage::Plain
                    && !declaration.ty.pointer
                    && entry
                        .initializer
                        .as_ref()
                        .and_then(storage_alias_source_name)
                        .and_then(|name| self.symbols.lookup(scope, name))
                        .is_some_and(|id| self.symbols.symbols[id.0].is_volatile);
                self.symbols.symbols[symbol_id.0].is_volatile =
                    declaration.qualifiers.is_volatile || inherits_volatile;
                self.record_fixed_array_backing_address(scope, symbol_id, declaration, entry);
                self.record_declared_array_length(scope, symbol_id, declaration, entry);
                if self.resolve_inferred_array(symbol_id, entry.span).is_some() {
                    continue;
                }
            }
            self.validate_initializer_elements(scope, declaration, entry, ty.clone());
        }
    }

    fn resolve_predeclared_routine_signature(&mut self, scope: ScopeId, routine: &Routine) {
        let Some(symbol_id) = self.symbols.lookup_exact(scope, &routine.name) else {
            return;
        };
        self.resolve_signature_for(scope, routine, symbol_id);
    }

    fn resolve_signature_for(&mut self, scope: ScopeId, routine: &Routine, symbol_id: SymbolId) {
        for param in &routine.params { self.prepare_type_applications(scope, &param.ty, param.span); }
        if let RoutineKind::Func { return_type } = &routine.kind {
            self.prepare_type_applications(scope, return_type, routine.span);
        }
        let signature = self.resolved_routine_signature(scope, routine);
        if self.options.algebraic_types.aggregate_calls
            && signature.params.iter().chain(signature.return_type.iter()).any(ValueType::is_record)
            && (routine.is_external || routine.system_address.is_some()) {
            self.diagnostics.push(Diagnostic::new(routine.span,
                "aggregate parameters/results require a typed compiler-defined routine; foreign ABI adapters are not supported"));
        }
        let return_type = signature.return_type.clone();
        if let Some(return_type) = &return_type
            && (return_type.is_real()
                || (return_type.is_record() && !self.options.algebraic_types.aggregate_calls))
        {
            self.diagnostics.push(Diagnostic::new(
                routine.span,
                "function result must be a register-sized scalar or pointer type",
            ));
        }
        self.symbols.symbols[symbol_id.0].ty = return_type;
        self.remember_routine_signature(symbol_id, signature);
        if let Some(address) = &routine.system_address {
            self.lower_expr(scope, address);
        }
    }

    /// Walk inline value types once per nominal aggregate, never through data
    /// pointers. Shared by representation restrictions and variant validation.
    fn any_inline_type(&self, ty: &ValueType, predicate: impl Fn(&ValueType) -> bool) -> bool {
        fn visit(
            this: &Analyzer,
            ty: &ValueType,
            predicate: &impl Fn(&ValueType) -> bool,
            seen: &mut HashSet<SymbolId>,
        ) -> bool {
            if ty.is_pointer() { return false; }
            if predicate(ty) { return true; }
            let Some(owner) = ty.as_aggregate_identity().and_then(|id| id.symbol) else { return false; };
            if !seen.insert(owner) { return false; }
            this.record_fields_by_owner.get(&owner).is_some_and(|fields| {
                fields.values().any(|id| {
                    let field = &this.fields[id.0];
                    let ty = match &field.storage {
                        RecordFieldStorage::Value => &field.ty,
                        RecordFieldStorage::InlineArray { array_type, .. } => &array_type.element,
                    };
                    visit(this, ty, predicate, seen)
                })
            })
        }
        visit(self, ty, &predicate, &mut HashSet::new())
    }

    fn remember_record_fields(
        &mut self,
        scope: ScopeId,
        owner: SymbolId,
        _name: &str,
        fields: &[VarDecl],
    ) {
        self.remember_aggregate_fields(scope, owner, fields, layout::FieldPlacement::Sequential);
    }

    fn remember_aggregate_fields(
        &mut self,
        scope: ScopeId,
        owner: SymbolId,
        fields: &[VarDecl],
        placement: layout::FieldPlacement,
    ) {
        let mut field_ids = HashMap::new();
        let mut offset = 0u32;
        let max_extent = u32::MAX >> (32 - TargetLayout::for_target(self.options.target).size_integer_bits);
        let mut record_alignment = 1;
        for field in fields {
            if field.storage == VarStorage::Array && !self.options.embedded_record_arrays {
                // Preserve the public rejection until all consumers understand
                // inline storage. Do not manufacture scalar-width array fields.
                continue;
            }
            self.prepare_type_applications(scope, &field.ty, field.span);
            if let TypeBase::Named(name) = &field.ty.base
                && let SemanticNameResolution::Symbol(id) = resolve_semantic_name(&self.symbols, &self.modules, scope, name)
                && !self.ensure_named_type_identity(id, field.span)
            { continue; }
            let ty = self.value_type_from_type_ref(scope, &field.ty);
            if !ty.pointer && !self.ensure_named_record_layout(&ty, field.span) {
                continue;
            }
            let Some((element_size, alignment)) = self
                .value_storage_width(&ty)
                .zip(self.value_storage_alignment(&ty))
            else {
                self.diagnostics.push(Diagnostic::new(
                    field.span,
                    "record field requires a complete, non-recursive element layout",
                ));
                continue;
            };
            record_alignment = record_alignment.max(alignment);
            for entry in &field.entries {
                let (storage, size) = if field.storage == VarStorage::Array {
                    let shape = if entry.dimensions.is_empty() {
                        self.embedded_array_length(scope, entry).map(|length| ArrayShape::linear(Some(length)))
                    } else {
                        self.resolve_multidimensional_shape(scope, entry)
                    };
                    let Some(shape) = shape else {
                        continue;
                    };
                    let length = shape.length().expect("fixed inline array shape");
                    // Array indexing and pointer decay advance by the complete
                    // element width. Align the array's start, not each scalar:
                    // native ADDRESS/SIZE elements occupy three bytes.
                    let Some((stride, size)) = Some(element_size)
                        .filter(|stride| *stride != 0)
                        .and_then(|stride| length.checked_mul(stride).filter(|size| *size <= max_extent).map(|size| (stride, size)))
                    else {
                        self.diagnostics.push(Diagnostic::new(
                            entry.span,
                            "embedded array storage extent must fit in 1..65535 bytes",
                        ));
                        continue;
                    };
                    (
                        RecordFieldStorage::InlineArray {
                            array_type: ArrayType::shaped(ty.clone(), shape),
                            stride,
                        },
                        size,
                    )
                } else {
                    (RecordFieldStorage::Value, element_size)
                };
                let start = if placement == layout::FieldPlacement::Overlapping { 0 } else { offset };
                let Some((field_offset, end)) = align_u32(start, alignment)
                    .and_then(|start| start.checked_add(size).filter(|end| *end <= max_extent).map(|end| (start, end)))
                else {
                    self.diagnostics.push(Diagnostic::new(
                        entry.span,
                        "record storage extent exceeds 65535 bytes",
                    ));
                    continue;
                };
                let id = FieldId(self.fields.len());
                self.fields.push(SemanticField {
                    id,
                    owner,
                    name: entry.name.clone(),
                    ty: ty.clone(),
                    storage,
                    size,
                    alignment,
                    offset: field_offset,
                    span: entry.span,
                });
                field_ids.insert(normalize_name(&entry.name), id);
                offset = offset.max(end);
            }
        }
        if align_u32(offset, record_alignment).filter(|end| *end <= max_extent).is_none() {
            self.diagnostics.push(Diagnostic::new(
                self.symbols.symbols[owner.0].span,
                "aligned record storage extent exceeds 65535 bytes",
            ));
        }
        let lookup_name = self.symbols.symbols[owner.0].qualified_name.clone();
        self.record_fields_by_owner.insert(owner, field_ids.clone());
        self.field_lookup
            .insert(normalize_name(&lookup_name), field_ids);
    }

    fn embedded_array_length(&mut self, scope: ScopeId, entry: &DeclEntry) -> Option<u32> {
        let Some(bound) = &entry.size else {
            self.diagnostics.push(Diagnostic::new(
                entry.span,
                "embedded array fields require an explicit constant bound",
            ));
            return None;
        };
        let diagnostic_count = self.diagnostics.len();
        let expression = self.lower_expr(scope, bound);
        if self.diagnostics.len() != diagnostic_count {
            return None;
        }
        match self.evaluate_const_expr(&expression) {
            Ok(value) if exact_const_value(value) > 0 => u32::try_from(value.bits).ok(),
            Ok(_) => {
                self.diagnostics.push(Diagnostic::new(
                    bound.span,
                    "embedded array bound must be a positive constant",
                ));
                None
            }
            Err(message) => {
                self.diagnostics.push(Diagnostic::new(
                    bound.span,
                    format!("embedded array bound must be a scalar constant: {message}"),
                ));
                None
            }
        }
    }

    fn record_field_descriptor(&self, base: &ValueType, field: &str) -> Option<&SemanticField> {
        let owner = base.as_record_identity()?.symbol?;

        let id = self
            .record_fields_by_owner
            .get(&owner)?
            .get(&normalize_name(field))?;
        self.fields.get(id.0)
    }

    fn record_field_facts(&self, base: &ValueType, field: &str) -> Option<FieldDescriptorFacts> {
        self.record_field_descriptor(base, field)
            .map(|field| FieldDescriptorFacts {
                id: field.id,
                owner: field.owner,
                ty: field.ty.clone(),
                offset: field.offset,
            })
    }

    fn record_field_facts_or_diagnostic(
        &mut self,
        base: Option<&ValueType>,
        field: &str,
        span: Span,
    ) -> Option<FieldDescriptorFacts> {
        let base = base?;
        if base.as_aggregate_identity().and_then(|id| id.symbol)
            .is_some_and(|owner| self.variants.types.contains_key(&owner))
        {
            self.diagnostics.push(Diagnostic::new(span, "variant payloads and tags are not fields; use CASE to access a payload"));
            return None;
        }
        if !self.ensure_named_record_layout(base, span) {
            return None;
        }
        if let Some(field) = self.record_field_facts(base, field) {
            return Some(field);
        }

        if let Some(name) = base.as_record_base_name() {
            if base.as_record_identity().and_then(|identity| identity.symbol)
                .is_some_and(|owner| self.record_fields_by_owner.contains_key(&owner))
            {
                self.diagnostics.push(Diagnostic::new(
                    span,
                    format!("unknown field `{field}` for record `{name}`"),
                ));
            } else {
                self.diagnostics.push(Diagnostic::new(
                    span,
                    format!("type `{name}` has no record fields"),
                ));
            }
        } else if !matches!(base.kind(), ValueTypeKind::Error) {
            self.diagnostics
                .push(Diagnostic::new(span, "field access requires record type"));
        }
        None
    }

    fn validate_record_field_decl(&mut self, scope: ScopeId, field: &VarDecl) {
        if field.qualifiers.is_const_array || field.entries.iter().any(|e| e.placement.is_some()) {
            self.diagnostics.push(Diagnostic::new(field.span, "CONST and AT arrays require module scope"));
        }
        if field.qualifiers.is_own {
            self.diagnostics.push(Diagnostic::new(
                field.span,
                "OWN requires a routine-local declaration",
            ));
        }
        self.validate_type_ref(scope, &field.ty, field.span);
        if field.qualifiers.is_volatile {
            self.diagnostics.push(Diagnostic::new(
                field.span,
                "VOLATILE record fields are not supported yet",
            ));
        }
        let valid_value_type = matches!(field.ty.base, TypeBase::Fund(_) | TypeBase::Callable(_))
            || field.ty.pointer
            || self.value_type_from_type_ref(scope, &field.ty).as_enum().is_some()
            || self.value_type_from_type_ref(scope, &field.ty).is_cstring()
            || matches!(&field.ty.base, TypeBase::Named(name) if self.builtin_scalar_type(scope, name).is_some())
            || self.type_ref_is_record(scope, &field.ty);
        let inline_array = field.storage == VarStorage::Array && self.options.embedded_record_arrays;
        if (!inline_array && field.storage != VarStorage::Plain)
            || !valid_value_type
            || field
                .entries
                .iter()
                .any(|entry| (!inline_array && (entry.size.is_some() || !entry.dimensions.is_empty())) || entry.initializer.is_some())
        {
            self.diagnostics.push(Diagnostic::new(
                field.span,
                "record fields must be fundamental variables",
            ));
        }
    }

    fn type_ref_is_record(&self, scope: ScopeId, ty: &TypeRef) -> bool {
        if self.value_type_from_type_ref(scope, ty).is_record() {
            return true;
        }
        let TypeBase::Named(name) = &ty.base else {
            return false;
        };
        match resolve_semantic_name(&self.symbols, &self.modules, scope, name) {
            SemanticNameResolution::Symbol(symbol) => Some(symbol),
            _ => None,
        }
        .and_then(|symbol_id| self.symbols.symbols.get(symbol_id.0))
        .is_some_and(|symbol| matches!(symbol.class, SymbolClass::Type | SymbolClass::Record))
    }

    fn value_storage_width(&self, value: &ValueType) -> Option<u32> {
        value
            .value_width_bytes_for_layout(TargetLayout::for_target(self.options.target))
            .map(u32::from)
            .or_else(|| {
                value
                    .as_record_identity()
                    .and_then(|identity| identity.symbol)
                    .and_then(|owner| self.record_storage_width(owner))
            })
    }

    fn value_storage_alignment(&self, value: &ValueType) -> Option<u32> {
        let layout = TargetLayout::for_target(self.options.target);
        if layout.record_layout == crate::target::RecordLayoutPolicy::Packed {
            return self.value_storage_width(value).map(|_| 1);
        }
        match value.kind() {
            ValueTypeKind::Enum(_) => Some(1),
            ValueTypeKind::Scalar(scalar) => Some(
                scalar
                    .width_bytes()
                    .min(u16::from(layout.natural_word_alignment_bytes))
                    .into(),
            ),
            ValueTypeKind::Real => Some(u32::from(layout.natural_word_alignment_bytes)),
            ValueTypeKind::Pointer(_) => Some(layout.data_pointer.alignment_bytes.get()),
            ValueTypeKind::CallablePointer(_) => Some(layout.code_pointer.alignment_bytes.get()),
            ValueTypeKind::Record(_) => self.record_storage_alignment(value.as_record_identity()?.symbol?),
            ValueTypeKind::Error => None,
        }
    }

    fn record_storage_width(&self, owner: SymbolId) -> Option<u32> {
        let fields = self.record_fields_by_owner.get(&owner)?;
        let size = fields.values().try_fold(0u32, |size, id| {
            let field = self.fields.get(id.0)?;
            Some(size.max(field.offset.checked_add(field.size)?))
        })?;
        align_u32(size, self.record_storage_alignment(owner)?)
    }

    fn record_storage_alignment(&self, owner: SymbolId) -> Option<u32> {
        let fields = self.record_fields_by_owner.get(&owner)?;
        Some(
            fields
                .values()
                .filter_map(|id| self.fields.get(id.0))
                .map(|field| field.alignment)
                .max()
                .unwrap_or(1),
        )
    }

    fn analyze_var_decl(&mut self, scope: ScopeId, decl: &VarDecl, is_param: bool) {
        if decl.qualifiers.is_own
            && (is_param || !matches!(self.symbols.scopes[scope.0].kind, ScopeKind::Routine | ScopeKind::LexicalBlock))
        {
            self.diagnostics.push(Diagnostic::new(
                decl.span,
                "OWN requires a routine-local declaration",
            ));
        }
        self.validate_type_ref(scope, &decl.ty, decl.span);
        let resolved_ty = self.value_type_from_type_ref(scope, &decl.ty);
        if !resolved_ty.pointer && !self.ensure_named_record_layout(&resolved_ty, decl.span) { return; }
        self.validate_variant_storage(&resolved_ty, decl);
        let ty = Some(resolved_ty.clone());

        if is_param && resolved_ty.is_real() {
            self.diagnostics.push(Diagnostic::new(
                decl.span,
                "by-value REAL parameters are not supported yet; use REAL POINTER",
            ));
        }
        if is_param && decl.storage == VarStorage::Plain && resolved_ty.is_record()
            && !self.options.algebraic_types.aggregate_calls
        {
            self.diagnostics.push(Diagnostic::new(decl.span,
                if self.options.algebraic_types.aggregate_values {
                    "by-value aggregate parameters are not supported yet; use an explicit POINTER"
                } else { "by-value aggregate parameters require the modern profile; use an explicit POINTER" }));
        }

        if decl.qualifiers.is_volatile && is_param {
            self.diagnostics.push(Diagnostic::new(
                decl.span,
                "VOLATILE parameters are not supported yet",
            ));
        }
        if decl.qualifiers.is_volatile && decl.ty.pointer {
            self.diagnostics.push(Diagnostic::new(
                decl.span,
                "VOLATILE pointer declarations are ambiguous; volatile pointee syntax is not supported yet",
            ));
        }

        for entry in &decl.entries {
            let class = if is_param {
                SymbolClass::Param
            } else if decl.storage == VarStorage::Array || is_string_type_ref(&decl.ty) {
                SymbolClass::Array
            } else {
                SymbolClass::Var
            };

            if let Some(symbol_id) =
                self.declare(scope, entry.name.clone(), class, ty.clone(), entry.span)
            {
                let inherits_volatile = !is_param
                    && decl.storage == VarStorage::Plain
                    && !decl.ty.pointer
                    && entry
                        .initializer
                        .as_ref()
                        .and_then(storage_alias_source_name)
                        .and_then(|name| self.symbols.lookup(scope, name))
                        .is_some_and(|id| self.symbols.symbols[id.0].is_volatile);
                self.symbols.symbols[symbol_id.0].is_volatile =
                    decl.qualifiers.is_volatile || inherits_volatile;
                if decl.storage == VarStorage::Array || is_string_type_ref(&decl.ty) {
                    self.array_symbols.insert(symbol_id);
                }
                if !is_param {
                    self.record_fixed_array_backing_address(scope, symbol_id, decl, entry);
                }
                self.record_declared_array_length(scope, symbol_id, decl, entry);
            }
            let previous = self.inferring_array;
            if self.options.compile_time_generators && decl.storage == VarStorage::Array
                && entry.has_unbounded_list()
            {
                self.inferring_array = self.symbols.lookup_exact(scope, &entry.name);
            }
            self.validate_initializer_elements(scope, decl, entry, resolved_ty.clone());
            self.inferring_array = previous;
        }
    }

    fn record_declared_array_length(
        &mut self,
        scope: ScopeId,
        symbol: SymbolId,
        declaration: &VarDecl,
        entry: &DeclEntry,
    ) {
        if !entry.dimensions.is_empty() {
            if declaration.storage != VarStorage::Array {
                self.diagnostics.push(Diagnostic::new(entry.span,
                    "multiple dimensions require an ARRAY declaration"));
            } else if matches!(self.symbols.symbols[symbol.0].class, SymbolClass::Param) {
                self.diagnostics.push(Diagnostic::new(entry.span,
                    "multidimensional ARRAY parameters are not supported yet"));
            } else if let Some(shape) = self.resolve_multidimensional_shape(scope, entry) {
                self.array_lengths.insert(symbol, shape.length().unwrap());
                self.array_shapes.insert(symbol, shape);
                self.static_array_backings.insert(symbol);
            }
            return;
        }
        if (declaration.storage == VarStorage::Array || is_string_type_ref(&declaration.ty))
            && (entry.size.is_some() || entry.initializer.as_ref().is_some_and(|expr|
                matches!(expr.kind, ExprKind::InitializerList(_) | ExprKind::String(_)
            | ExprKind::CString(_))))
        {
            self.static_array_backings.insert(symbol);
        }
        if let Some(Expr { kind: ExprKind::CString(bytes), span, .. }) = &entry.initializer {
            self.require_native_cstring(*span);
            if declaration.storage == VarStorage::Array {
                let required = bytes.len() as u32 + 1;
                if entry.size.is_none() { self.array_lengths.insert(symbol, required); }
            }
        }
        let Some(size) = &entry.size else {
            return;
        };
        let expression = self.lower_expr(scope, size);
        if self.reject_static_binding_value(&expression) || self.reject_static_selection(&expression) { return; }
        if expression.ty.as_enum().is_some() {
            self.diagnostics.push(Diagnostic::new(size.span, "array size requires an integer, not an enum; use an explicit conversion"));
            return;
        }
        if declaration.storage != VarStorage::Array && !is_string_type_ref(&declaration.ty) {
            return;
        }
        if let Ok(value) = self.evaluate_const_expr(&expression) {
            let layout = TargetLayout::for_target(self.options.target);
            let limit = integer_value_limit(layout.size_integer_bits);
            if value.bits > limit {
                self.diagnostics.push(Diagnostic::new(
                    size.span,
                    format!(
                        "array length {} does not fit the target's {}-bit SIZE type",
                        value.bits, layout.size_integer_bits
                    ),
                ));
            } else if let Ok(length) = u32::try_from(value.bits) {
                self.array_lengths.insert(symbol, length);
            } else {
                self.diagnostics.push(Diagnostic::new(
                    size.span,
                    format!(
                        "array length {} exceeds the compiler layout range",
                        value.bits
                    ),
                ));
            }
        }
    }

    fn record_fixed_array_backing_address(
        &mut self,
        scope: ScopeId,
        symbol: SymbolId,
        declaration: &VarDecl,
        entry: &DeclEntry,
    ) {
        if declaration.storage != VarStorage::Array || (entry.size.is_none() && entry.dimensions.is_empty()) {
            return;
        }
        let Some(initializer) = &entry.initializer else {
            return;
        };
        if matches!(
            initializer.kind,
            ExprKind::InitializerList(_) | ExprKind::String(_)
            | ExprKind::CString(_) | ExprKind::Raw
        ) {
            return;
        }

        let subject = self.classify_subject(scope, initializer);
        let expression = self.expr_from_subject(initializer, &subject);
        match evaluate_fixed_array_backing_address(&expression) {
            Ok(address) => {
                self.fixed_array_backing_addresses.insert(symbol, address);
            }
            Err(FixedArrayAddressError::Relocatable) => {}
            Err(FixedArrayAddressError::RuntimeDependent) => self.diagnostics.push(
                Diagnostic::new(
                    initializer.span,
                    format!(
                        "fixed array backing address for `{}` must be a compile-time scalar expression",
                        entry.name
                    ),
                ),
            ),
            Err(FixedArrayAddressError::Unsupported) => self.diagnostics.push(Diagnostic::new(
                initializer.span,
                format!(
                    "fixed array backing address for `{}` uses unsupported constant arithmetic",
                    entry.name
                ),
            )),
            Err(FixedArrayAddressError::Overflow) => self.diagnostics.push(Diagnostic::new(
                initializer.span,
                format!(
                    "fixed array backing address for `{}` is outside the 16-bit address space",
                    entry.name
                ),
            )),
            Err(FixedArrayAddressError::Invalid) => {}
        }
    }

    fn validate_initializer_elements(&mut self, scope: ScopeId, decl: &VarDecl, entry: &DeclEntry, element_type: ValueType) {
        let errors_before = self.diagnostics.len();
        let exact_array = decl.qualifiers.is_const_array || entry.placement.is_some();
        let mut placement = None;
        if exact_array {
            if !self.options.compile_time_generators {
                self.diagnostics.push(Diagnostic::new(entry.span, "CONST arrays and initialized AT arrays require the modern profile"));
                return;
            }
            if !matches!(entry.initializer.as_ref().map(|e| &e.kind), Some(ExprKind::InitializerList(_))) {
                self.diagnostics.push(Diagnostic::new(entry.span, "CONST and AT arrays require a bracketed initializer"));
                return;
            }
            let Some(id) = self.symbols.lookup_exact(scope, &entry.name) else { return };
            self.symbols.symbols[id.0].is_immutable = decl.qualifiers.is_const_array;
            if let Some(address) = &entry.placement {
                if self.options.target != TargetId::Atari6502 {
                    self.diagnostics.push(Diagnostic::new(address.span, "initialized AT arrays require Atari XEX output"));
                    return;
                }
                let expr = self.lower_expr(scope, address);
                let Ok(base) = evaluate_fixed_array_backing_address(&expr) else {
                    self.diagnostics.push(Diagnostic::new(address.span, "AT requires a constant 16-bit address"));
                    return;
                };
                placement = Some((base, address.span));
            }
        }
        let Some(initializer) = &entry.initializer else {
            return;
        };
        if matches!(initializer.kind, ExprKind::InitializerList(_) | ExprKind::String(_)
            | ExprKind::CString(_))
            && self.contains_union(&element_type)
        {
            self.diagnostics.push(Diagnostic::new(initializer.span,
                "union-containing storage cannot use positional or string initializers; assign a member at runtime"));
            return;
        }
        if (decl.ty.pointer || decl.storage == VarStorage::Array) && self.const_array_expr(scope, initializer) {
            self.diagnostics.push(Diagnostic::new(initializer.span, "cannot expose a CONST array as writable storage"));
            return;
        }
        if decl.storage == VarStorage::Plain && !decl.ty.pointer
            && let Some(name) = storage_alias_source_name(initializer)
            && let Some(id) = self.lookup_symbol(scope, name)
            && self.reject_binding_address(id, initializer.span)
        {
            return;
        }
        // The declaration head was resolved before introducing its entries.
        // A legal local such as `Holder holder` may now shadow that type name.
        match &initializer.kind {
            ExprKind::InitializerList(elements) => {
                let expansion = if exact_array || elements.iter().any(|e| matches!(e.kind, InitializerElementKind::Invocation { .. })) {
                    let Some(result) = self.expand_generator_list(scope, decl, entry, initializer.span, elements) else {
                        return;
                    };
                    Some(result)
                } else { None };
                let elements = expansion.as_ref().map_or(elements, |(_, values)| values);
                let aggregate_leaves = element_type
                    .is_record()
                    .then(|| self.static_initializer_leaf_types(&element_type))
                    .flatten();
                if decl.storage == VarStorage::Array {
                    let leaves_per_element = aggregate_leaves.as_ref().map_or(1, Vec::len);
                    if let Some(symbol) = self.symbols.lookup(scope, &entry.name)
                        && let Some(shape) = self.array_shapes.get(&symbol)
                        && elements.len() as u64 > u64::from(shape.length().unwrap()) * leaves_per_element as u64
                    {
                        self.diagnostics.push(Diagnostic::new(initializer.span,
                            format!("too many initializer elements for multidimensional array `{}`", entry.name)));
                        return;
                    }
                    if leaves_per_element > 0
                        && let Some(width) = self.value_storage_width(&element_type)
                        && elements.len().div_ceil(leaves_per_element)
                            .checked_mul(width as usize)
                            .is_none_or(|extent| extent > usize::from(u16::MAX))
                    {
                        self.diagnostics.push(Diagnostic::new(initializer.span,
                            "static initializer storage extent exceeds the supported 16-bit size"));
                        return;
                    }
                }
                for (index, element) in elements.iter().enumerate() {
                    let destination_type = aggregate_leaves
                        .as_ref()
                        .and_then(|leaves| {
                            if decl.storage == VarStorage::Array {
                                (!leaves.is_empty()).then(|| &leaves[index % leaves.len()])
                            } else {
                                leaves.get(index)
                            }
                        })
                        .unwrap_or(&element_type);
                    if aggregate_leaves.is_some()
                        && decl.storage != VarStorage::Array
                        && index >= aggregate_leaves.as_ref().map_or(0, Vec::len)
                    {
                        self.diagnostics.push(Diagnostic::new(
                            element.span,
                            format!("too many initializer elements for record `{}`", entry.name),
                        ));
                        continue;
                    }
                    if let InitializerElementKind::Constant { target, negative } = &element.kind
                        && target.simple_name().is_some_and(|name| self.is_builtin_null_name(scope, name))
                    {
                        if *negative {
                            self.diagnostics.push(Diagnostic::new(element.span, "NULL cannot be negated"));
                        } else {
                            self.lower_null(scope, element.span, Some(destination_type));
                        }
                        continue;
                    }
                    let destination_width =
                        self.value_storage_width(destination_type).unwrap_or(0);
                    if self.resolve_routine_initializer(scope, destination_type, element) {
                        continue;
                    }
                    if let Some(signature) = destination_type.as_callable_pointer().filter(|s| s.has_aggregate_boundary()) {
                        let valid = match &element.kind {
                            InitializerElementKind::Literal { value: crate::ast::InitializerLiteral::Nil, negative: false } => true,
                            InitializerElementKind::Address { target, selector: None, addend: 0 } => {
                                match resolve_semantic_name(&self.symbols, &self.modules, scope, target) {
                                    SemanticNameResolution::Symbol(id) if self.routines_by_symbol.contains_key(&id) =>
                                        self.callable_subject(id, element.span).ty == *signature,
                                    _ => false,
                                }
                            }
                            _ => false,
                        };
                        if !valid {
                            self.diagnostics.push(Diagnostic::new(element.span,
                                "aggregate callable initializer requires NIL or a routine address with the exact nominal signature"));
                            continue;
                        }
                    }
                    if self.validate_enum_initializer(scope, destination_type, element) {
                        continue;
                    }
                    match &element.kind {
                        InitializerElementKind::Literal { value, negative } => {
                            if destination_type.is_real() {
                                if let Err(error) = initializer_literal_atari_real(value, *negative)
                                {
                                    self.diagnostics
                                        .push(Diagnostic::new(element.span, error.to_string()));
                                }
                            } else if matches!(
                                value,
                                crate::ast::InitializerLiteral::Number(number)
                                    if number.kind == NumberKind::Real
                            ) {
                                self.diagnostics.push(Diagnostic::new(
                                    element.span,
                                    if aggregate_leaves.is_some() {
                                        "REAL initializer element requires a REAL scalar leaf"
                                    } else {
                                        "REAL initializer element requires REAL array storage"
                                    },
                                ));
                            }
                        }
                        InitializerElementKind::Constant { target, .. } => {
                            let Some(symbol_id) =
                                self.resolve_qualified_symbol(scope, target, element.span)
                            else {
                                continue;
                            };
                            if self.symbols.symbols[symbol_id.0].class == SymbolClass::Const
                                && !self.ensure_named_constant(symbol_id, element.span)
                            {
                                return;
                            }
                            let symbol = &self.symbols.symbols[symbol_id.0];
                            if symbol.class != SymbolClass::Const {
                                self.diagnostics.push(Diagnostic::new(
                                    element.span,
                                    format!(
                                        "initializer element `{}` must name a compile-time CONST",
                                        element.text
                                    ),
                                ));
                            } else if self.real_constants.contains_key(&symbol_id) {
                                self.diagnostics.push(Diagnostic::new(
                                    element.span,
                                    "CONST REAL is not supported in aggregate initializer lists yet",
                                ));
                            } else if !self.constants.contains_key(&symbol_id) {
                                self.diagnostics.push(Diagnostic::new(
                                    element.span,
                                    format!(
                                        "initializer CONST `{target}` has no resolved scalar value"
                                    ),
                                ));
                            }
                        }
                        InitializerElementKind::Address {
                            selector, ..
                        } | InitializerElementKind::SubobjectAddress { selector, .. } => {
                            let target_layout =
                                TargetLayout::for_target(self.options.target);
                            let expected_width: u32 = if selector.is_some() {
                                1
                            } else if destination_type.as_callable_pointer().is_some() {
                                target_layout.code_pointer.size_bytes.get()
                            } else if destination_type.is_pointer() {
                                target_layout.data_pointer.size_bytes.get()
                            } else {
                                2
                            };
                            if selector.is_none()
                                && self.options.target != TargetId::Atari6502
                                && !destination_type.is_pointer()
                                && destination_type.as_callable_pointer().is_none()
                            {
                                self.diagnostics.push(Diagnostic::new(
                                    element.span,
                                    format!(
                                        "initializer address element `{}` requires a pointer or callable-pointer destination on native targets",
                                        element.text
                                    ),
                                ));
                                continue;
                            }
                            if destination_width != expected_width {
                                self.diagnostics.push(Diagnostic::new(
                                    element.span,
                                    if aggregate_leaves.is_some() {
                                        format!(
                                            "initializer address element `{}` requires a {expected_width}-byte scalar leaf",
                                            element.text
                                        )
                                    } else {
                                        format!(
                                            "initializer address element `{}` requires a {expected_width}-byte array element",
                                            element.text
                                        )
                                    },
                                ));
                                continue;
                            }
                            if self.resolve_subobject_initializer(scope, element, &destination_type) {
                                continue;
                            }
                            let InitializerElementKind::Address { target, .. } = &element.kind else {
                                unreachable!("subobject initializer handled above");
                            };
                            if let SemanticNameResolution::Symbol(id) =
                                resolve_semantic_name(&self.symbols, &self.modules, scope, target)
                            {
                                if self.reject_binding_address(id, element.span) {
                                    continue;
                                }
                                if destination_type.is_pointer() && self.is_const_array(id)
                                {
                                    self.diagnostics.push(Diagnostic::new(element.span,
                                        "cannot initialize a writable pointer from a CONST array"));
                                    continue;
                                }
                            }
                            let class = if module_for_scope(&self.symbols, scope).is_some() {
                                self.resolve_qualified_symbol(scope, target, element.span)
                                    .and_then(|id| self.symbols.symbols.get(id.0))
                                    .map(|symbol| symbol.class.clone())
                            } else {
                                target
                                    .simple_name()
                                    .and_then(|target| self.lookup_symbol(scope, target))
                                    .and_then(|id| self.symbols.symbols.get(id.0))
                                    .map(|symbol| symbol.class.clone())
                                    .or_else(|| {
                                        target.simple_name().and_then(|target| {
                                            self.static_initializer_targets
                                                .get(&normalize_name(target))
                                                .cloned()
                                        })
                                    })
                            };
                            if !matches!(
                                class,
                                Some(
                                    SymbolClass::Data
                                        | SymbolClass::Var
                                        | SymbolClass::Array
                                        | SymbolClass::Param
                                        | SymbolClass::Proc
                                        | SymbolClass::Func
                                        | SymbolClass::BuiltinProc
                                        | SymbolClass::BuiltinFunc
                                )
                            ) {
                                self.diagnostics.push(Diagnostic::new(
                                    element.span,
                                    format!(
                                        "initializer address target `{target}` is not addressable storage or a user routine"
                                    ),
                                ));
                            }
                        }
                        InitializerElementKind::Invocation { .. } | InitializerElementKind::Invalid => {
                            self.diagnostics.push(Diagnostic::new(
                                element.span,
                                format!(
                                    "unsupported initializer element in `{}`; expected a constant or static address",
                                    entry.name
                                ),
                            ));
                        }
                    }
                }
                if self.diagnostics.len() != errors_before {
                    return;
                }
                if let Some((symbol, values)) = expansion {
                    // The list now has its final size, including generated values
                    // and address fragments. A last byte at $FFFF is legal.
                    let count = values.len() as u32;
                    if let Some((base, span)) = placement {
                        let width = self.value_storage_width(&element_type)
                            .expect("validated generator element type");
                        if u64::from(base) + u64::from(count) * u64::from(width) > 65536 {
                            self.diagnostics.push(Diagnostic::new(span,
                                "initialized AT array crosses the end of the address space"));
                            return;
                        }
                        self.fixed_array_backing_addresses.insert(symbol, base);
                    }
                    if entry.size.is_none() {
                        self.array_lengths.insert(symbol, count);
                    }
                    self.expanded_initializers.insert(symbol, Expr {
                        kind: ExprKind::InitializerList(values),
                        span: initializer.span,
                        text: initializer.text.clone(),
                    });
                } else if self.options.compile_time_generators
                    && decl.storage == VarStorage::Array
                    && entry.has_unbounded_list()
                    && element_type.as_scalar().is_some()
                    && let Some(id) = self.symbols.lookup_exact(scope, &entry.name)
                    && self.symbols.symbols[id.0].class == SymbolClass::Array
                {
                    // The initializer byte extent was checked above.
                    self.literal_array_counts.insert(id, elements.len() as u32);
                }
            }
            ExprKind::CString(bytes) if decl.storage == VarStorage::Array => {
                self.require_native_cstring(initializer.span);
                if element_type != ValueType::fund(FundType::Byte) {
                    self.diagnostics.push(Diagnostic::new(initializer.span, "C-string array initialization requires BYTE ARRAY"));
                }
                if self.symbols.lookup(scope, &entry.name).and_then(|id| self.array_lengths.get(&id))
                    .is_some_and(|length| (*length as usize) < bytes.len() + 1) {
                    self.diagnostics.push(Diagnostic::new(initializer.span, "C-string initializer including NUL exceeds array capacity"));
                }
            }
            ExprKind::CString(_) => {
                self.require_native_cstring(initializer.span);
                self.diagnostics.push(Diagnostic::new(initializer.span,
                    "a C-string declaration initializer requires BYTE ARRAY; assign a CSTRING view inside a routine or use LET"));
            }
            ExprKind::String(_) if element_type.is_cstring() => self.diagnostics.push(Diagnostic::new(
                initializer.span, "an Action! string cannot initialize a CSTRING view",
            )),
            ExprKind::String(_) if element_type.as_enum().is_some() => self.diagnostics.push(Diagnostic::new(
                initializer.span, "enum storage cannot use a string initializer",
            )),
            ExprKind::Raw => self.diagnostics.push(Diagnostic::new(
                initializer.span,
                format!("unsupported initializer for `{}`", entry.name),
            )),
            ExprKind::Number(number)
                if element_type.is_real() && number.kind == NumberKind::Real =>
            {
                if let Err(error) = AtariReal::from_decimal(&number.text) {
                    self.diagnostics
                        .push(Diagnostic::new(initializer.span, error.to_string()));
                }
            }
            _ => {
                // Validate scalar/address expressions in every profile. In
                // particular, a failed constant fold must not silently turn
                // a divide-by-zero fixed address into ordinary storage.
                if self.is_builtin_null(scope, initializer) {
                    self.diagnostics.push(Diagnostic::new(initializer.span,
                        "NULL is a pointer value, not a storage address; use [NULL] for static initialization"));
                    return;
                }
                let value =
                    self.lower_expr_for_expected_type(scope, initializer, Some(&element_type));
                if self.reject_static_binding_value(&value) || self.reject_static_selection(&value) { return; }
                if value.ty.as_enum().is_some() && self.array_decay_pointer_type(scope, initializer).is_none() {
                    self.diagnostics.push(Diagnostic::new(initializer.span,
                        "a storage address requires an integer; use [Enum.Member] for an initial enum value"));
                }
                if self.expression_uses_inline_array(&value) {
                    if decl.storage != VarStorage::Plain || !element_type.is_pointer() {
                        self.diagnostics.push(Diagnostic::new(initializer.span,
                            "static subobject initializer requires a scalar pointer destination"));
                    } else if !type_can_assign(&element_type, &value.ty) {
                        self.diagnostics.push(Diagnostic::new(initializer.span,
                            "subobject initializer pointer type does not match the destination; use an explicit pointer cast"));
                    } else if let Some(address) = self.static_subobject_address(&value) {
                        self.static_subobject_addresses.insert(
                            ExpressionSite::new(scope, initializer.span), address);
                    } else {
                        self.diagnostics.push(Diagnostic::new(initializer.span,
                            "subobject initializer requires a static storage base and constant indexes; assign runtime addresses in a routine"));
                    }
                }
            }
        }
    }

    fn static_initializer_leaf_types(&self, ty: &ValueType) -> Option<Vec<ValueType>> {
        initializers::static_initializer_leaves(
            ty,
            TargetLayout::for_target(self.options.target),
            &self.fields,
            &self.record_fields_by_owner,
        )
        .map(|leaves| leaves.into_iter().map(|leaf| leaf.ty).collect())
    }

    fn validate_type_ref(&mut self, scope: ScopeId, ty: &TypeRef, span: Span) {
        if let TypeBase::Applied { definition, arguments } = &ty.base {
            let resolved = self.instantiate_generic(scope, definition, arguments, span);
            if resolved.pointer && ty.pointer {
                self.diagnostics.push(Diagnostic::new(span, "a POINTER-qualified alias cannot itself be a pointer"));
            }
            return;
        }
        if let TypeBase::Callable(callable) = &ty.base {
            if let RoutineKind::Func { return_type } = &callable.kind {
                self.resolve_routine_result(scope, return_type, span);
            }
            for param in &callable.params { self.validate_type_ref(scope, &param.ty, span); }
            if !self.options.algebraic_types.indirect_aggregate_calls
                && self.value_type_from_type_ref(scope, ty).as_callable_pointer().is_some_and(|callable|
                    callable.params.iter().chain(callable.return_type.iter()).any(ValueType::is_record)) {
                self.diagnostics.push(Diagnostic::new(span, "typed indirect aggregate calls are not supported yet"));
            }
        }
        let TypeBase::Named(name) = &ty.base else {
            return;
        };

        if self.is_cstring_type(scope, name) {
            self.require_native_cstring(span);
            if ty.pointer { self.diagnostics.push(Diagnostic::new(span, "CSTRING is already a pointer view; POINTER qualification is not supported")); }
            return;
        }
        if self.builtin_scalar_type(scope, name).is_some()
            || self.is_sys_native_real_type(scope, name)
        {
            return;
        }

        match resolve_semantic_name(&self.symbols, &self.modules, scope, name) {
            SemanticNameResolution::Symbol(symbol_id) => {
                if self.generics.definitions.contains_key(&symbol_id) {
                    self.diagnostics.push(Diagnostic::new(span, format!("generic TYPE `{name}` requires explicit type arguments")));
                    return;
                }
                self.ensure_named_type_identity(symbol_id, span);
                if let Some(bound) = self.generics.bindings.get(&symbol_id) {
                    if ty.pointer && bound.pointer {
                        self.diagnostics.push(Diagnostic::new(span, "a POINTER-qualified type parameter cannot itself be a pointer"));
                    }
                    return;
                }
                let symbol = &self.symbols.symbols[symbol_id.0];
                if !matches!(
                    symbol.class,
                    SymbolClass::Type | SymbolClass::Record | SymbolClass::Define
                ) {
                    self.diagnostics
                        .push(Diagnostic::new(span, format!("`{name}` is not a type")));
                }
            }
            SemanticNameResolution::PrivateMember { module, .. } => {
                let module_name = self.modules[module.0 as usize].path.display_name();
                let member = name.components.last().map(String::as_str).unwrap_or("");
                self.diagnostics.push(Diagnostic::new(
                    span,
                    format!("module `{module_name}` member `{member}` is private"),
                ));
            }
            SemanticNameResolution::MissingMember { module } => {
                let module_name = self.modules[module.0 as usize].path.display_name();
                let member = name.components.last().map(String::as_str).unwrap_or("");
                self.diagnostics.push(Diagnostic::new(
                    span,
                    format!("module `{module_name}` has no public member `{member}`"),
                ));
            }
            SemanticNameResolution::Unknown => self
                .diagnostics
                .push(Diagnostic::new(span, format!("unknown type `{name}`"))),
        }
    }

    fn value_type_from_type_ref(&self, scope: ScopeId, ty: &TypeRef) -> ValueType {
        if let TypeBase::Applied { definition, arguments } = &ty.base {
            let mut value = self.generic_application_type(scope, definition, arguments);
            value.pointer |= ty.pointer;
            return value;
        }
        if let TypeBase::Named(name) = &ty.base
            && let SemanticNameResolution::Symbol(id) = resolve_semantic_name(&self.symbols, &self.modules, scope, name)
            && let Some(bound) = self.generics.bindings.get(&id) {
            let mut bound = bound.clone();
            bound.pointer |= ty.pointer;
            return bound;
        }
        if let TypeBase::Callable(callable) = &ty.base {
            let params = callable.params.iter().map(|param| {
                let ty = self.value_type_from_type_ref(scope, &param.ty);
                if param.storage == VarStorage::Array || is_string_type_ref(&param.ty) {
                    ValueType::pointer_to(ty)
                } else {
                    ty
                }
            });
            let return_type = match &callable.kind {
                RoutineKind::Proc => None,
                RoutineKind::Func { return_type } => {
                    Some(self.value_type_from_type_ref(scope, return_type))
                }
            };
            return ValueType::callable_pointer(CallableType::new(
                self.generics.callable_kind(&self.symbols, scope, &callable.kind, return_type.as_ref()),
                params,
                return_type,
            ));
        }
        let mut value = ValueType::from_type_ref(ty);
        let TypeBase::Named(name) = &ty.base else {
            return value;
        };
        if self.is_cstring_type(scope, name) { return ValueType::cstring(); }
        if let Some(scalar) = self.builtin_scalar_type(scope, name) {
            value.base = ValueTypeBase::Fund(scalar.fund_type());
            return value;
        }
        if self.is_sys_native_real_type(scope, name) {
            value.base = ValueTypeBase::Real;
            return value;
        }
        if is_string_type_name(name) {
            return value;
        }
        if let SemanticNameResolution::Symbol(symbol_id) =
            resolve_semantic_name(&self.symbols, &self.modules, scope, name)
            && matches!(
                self.symbols.symbols[symbol_id.0].class,
                SymbolClass::Type | SymbolClass::Record
            )
        {
            let symbol = &self.symbols.symbols[symbol_id.0];
            if value.is_cstring() { value.pointer = ty.pointer; }
            value.base = if let Some(identity) = symbol.ty.as_ref().and_then(ValueType::as_enum) {
                ValueTypeBase::Enum(identity.clone())
            } else if symbol.ty.as_ref().is_some_and(ValueType::is_real) {
                ValueTypeBase::Real
            } else {
                ValueTypeBase::Named(symbol.aggregate_identity(symbol_id))
            };
        }
        value
    }

    fn is_sys_native_real_type(&self, scope: ScopeId, name: &QualifiedName) -> bool {
        if !name.to_string().eq_ignore_ascii_case("REAL") {
            return false;
        }
        let Some(module_id) = module_for_scope(&self.symbols, scope) else {
            return false;
        };
        self.modules
            .get(module_id.0 as usize)
            .is_some_and(|module| module.path.canonical_name() == "sys")
    }

    fn is_cstring_type(&self, scope: ScopeId, name: &QualifiedName) -> bool {
        (name.components.len() == 2 && name.components[0].eq_ignore_ascii_case("SYS") && name.components[1].eq_ignore_ascii_case("CSTRING")) ||
            (name.components.len() == 1 && name.components[0].eq_ignore_ascii_case("CSTRING") && matches!(
                resolve_semantic_name(&self.symbols, &self.modules, scope, name), SemanticNameResolution::Unknown))
    }

    fn require_native_cstring(&mut self, span: Span) {
        if self.options.target != TargetId::Wdc65816Native {
            self.diagnostics.push(Diagnostic::new(span, "CSTRING requires wdc-65816-native"));
        }
    }

    fn builtin_scalar_type(&self, scope: ScopeId, name: &QualifiedName) -> Option<ScalarType> {
        let scalar = match name.components.last()?.to_ascii_uppercase().as_str() {
            "LONGINT" => ScalarType::LongInt,
            "LONGCARD" => ScalarType::LongCard,
            "ADDRESS" => ScalarType::Address,
            "SIZE" => ScalarType::Size,
            _ => return None,
        };
        if name.components.len() == 2 && name.components[0].eq_ignore_ascii_case("SYS") {
            return Some(scalar);
        }
        if name.components.len() != 1 {
            return None;
        }
        matches!(
            resolve_semantic_name(&self.symbols, &self.modules, scope, name),
            SemanticNameResolution::Unknown
        )
        .then_some(scalar)
    }

    fn param_signature_type(&self, scope: ScopeId, parameter: &VarDecl) -> ValueType {
        let ty = self.value_type_from_type_ref(scope, &parameter.ty);
        if parameter.storage == VarStorage::Array || is_string_type_ref(&parameter.ty) {
            ValueType::pointer_to(ty)
        } else {
            ty
        }
    }

    fn resolved_routine_signature(
        &self,
        scope: ScopeId,
        routine: &Routine,
    ) -> SemanticCallableSignature {
        let mut params = Vec::new();
        for declaration in &routine.params {
            let ty = self.param_signature_type(scope, declaration);
            for _ in &declaration.entries {
                params.push(ty.clone());
            }
        }
        let return_type = match &routine.kind {
            RoutineKind::Proc => None,
            RoutineKind::Func { return_type } => {
                Some(self.value_type_from_type_ref(scope, return_type))
            }
        };
        let kind = self.generics.callable_kind(&self.symbols, scope, &routine.kind, return_type.as_ref());
        SemanticCallableSignature {
            kind,
            params,
            variadic: None,
            return_type,
            source: if routine.is_external {
                SemanticCallableSource::Runtime
            } else {
                SemanticCallableSource::User
            },
        }
    }

    fn declare(
        &mut self,
        scope: ScopeId,
        name: String,
        class: SymbolClass,
        ty: Option<ValueType>,
        span: Span,
    ) -> Option<SymbolId> {
        if self.variants.opened.get(&scope)
            .is_some_and(|names| names.contains_key(&normalize_name(&name)))
        {
            self.diagnostics.push(Diagnostic::new(span,
                format!("declaration collision: `{name}` is a locally opened constructor")));
            return None;
        }
        let result = if let Some(module_id) = self.active_module {
            let module = &self.modules[module_id.0 as usize];
            let owner = self.active_routine.as_deref().unwrap_or("<module>");
            let lexical_path = self.lexical_identity_path();
            self.symbols.declare_with_identity(
                scope,
                name.clone(),
                class,
                ty,
                span,
                Some(module_id),
                Visibility::Private,
                format!(
                    "{}::{}{}::{}",
                    module.path.canonical_name(),
                    owner.to_ascii_lowercase(),
                    lexical_path.0,
                    name.to_ascii_lowercase()
                ),
                format!(
                    "{}.{}{}.{}",
                    module.path.display_name(),
                    owner,
                    lexical_path.1,
                    name
                ),
            )
        } else if !self.active_lexical_path.is_empty() {
            let owner = self.active_routine.as_deref().unwrap_or("<routine>");
            let lexical_path = self.lexical_identity_path();
            self.symbols.declare_with_identity(
                scope,
                name.clone(),
                class,
                ty,
                span,
                None,
                Visibility::Private,
                format!(
                    "{}{}::{}",
                    owner.to_ascii_lowercase(),
                    lexical_path.0,
                    name.to_ascii_lowercase()
                ),
                format!("{}{}.{}", owner, lexical_path.1, name),
            )
        } else if matches!(class, SymbolClass::Type | SymbolClass::Record)
            && let Some(owner) = &self.active_routine
        {
            self.symbols.declare_with_identity(
                scope, name.clone(), class, ty, span, None, Visibility::Private,
                format!("{}::{}", owner.to_ascii_lowercase(), name.to_ascii_lowercase()),
                name.clone(),
            )
        } else {
            self.symbols.declare(scope, name.clone(), class, ty, span)
        };
        match result {
            Ok(id) => Some(id),
            Err(existing) => {
                let existing = &self.symbols.symbols[existing.0];
                self.diagnostics.push(Diagnostic::new(
                    span,
                    format!(
                        "duplicate symbol `{}`; first declared as {:?}",
                        name, existing.class
                    ),
                ));
                None
            }
        }
    }

    fn lexical_identity_path(&self) -> (String, String) {
        let canonical = self
            .active_lexical_path
            .iter()
            .map(|ordinal| format!("::block{ordinal}"))
            .collect::<String>();
        let display = self
            .active_lexical_path
            .iter()
            .map(|ordinal| format!(".block{ordinal}"))
            .collect::<String>();
        (canonical, display)
    }
}

impl Symbol {
    pub fn aggregate_identity(&self, id: SymbolId) -> AggregateIdentity {
        AggregateIdentity::resolved(id, self.qualified_name.clone(), self.canonical_qualified_key.clone())
    }
}

impl SymbolTable {
    fn add_scope(&mut self, kind: ScopeKind, parent: Option<ScopeId>) -> ScopeId {
        let id = ScopeId(self.scopes.len());
        self.scopes.push(Scope {
            kind,
            parent,
            symbols: HashMap::new(),
        });
        id
    }

    fn declare(
        &mut self,
        scope: ScopeId,
        name: String,
        class: SymbolClass,
        ty: Option<ValueType>,
        span: Span,
    ) -> Result<SymbolId, SymbolId> {
        let canonical_qualified_key = normalize_name(&name);
        let qualified_name = name.clone();
        self.declare_with_identity(
            scope,
            name,
            class,
            ty,
            span,
            None,
            Visibility::Public,
            canonical_qualified_key,
            qualified_name,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn declare_with_identity(
        &mut self,
        scope: ScopeId,
        name: String,
        class: SymbolClass,
        ty: Option<ValueType>,
        span: Span,
        defining_module: Option<ModuleId>,
        visibility: Visibility,
        canonical_qualified_key: String,
        qualified_name: String,
    ) -> Result<SymbolId, SymbolId> {
        let key = normalize_name(&name);
        if let Some(existing) = self.scopes[scope.0].symbols.get(&key) {
            return Err(*existing);
        }

        let id = SymbolId(self.symbols.len());
        self.symbols.push(Symbol {
            name,
            class,
            ty,
            is_volatile: false,
            is_immutable: false,
            scope,
            defining_module,
            visibility,
            canonical_qualified_key,
            qualified_name,
            span,
        });
        self.scopes[scope.0].symbols.insert(key, id);
        Ok(id)
    }

    pub fn lookup(&self, scope: ScopeId, name: &str) -> Option<SymbolId> {
        let key = normalize_name(name);
        let mut current = Some(scope);

        while let Some(scope_id) = current {
            let scope = &self.scopes[scope_id.0];
            if let Some(symbol_id) = scope.symbols.get(&key) {
                return Some(*symbol_id);
            }
            current = scope.parent;
        }

        None
    }

    fn bind_alias(
        &mut self,
        scope: ScopeId,
        name: String,
        symbol: SymbolId,
    ) -> Result<(), SymbolId> {
        let key = normalize_name(&name);
        match self.scopes[scope.0].symbols.get(&key).copied() {
            Some(existing) if existing == symbol => Ok(()),
            Some(existing) => Err(existing),
            None => {
                self.scopes[scope.0].symbols.insert(key, symbol);
                Ok(())
            }
        }
    }

    pub fn resolve_action_name(&self, scope: ScopeId, name: &str) -> Option<ResolvedSymbol> {
        let mut current = Some(scope);
        while let Some(scope_id) = current {
            let current_scope = self.scopes.get(scope_id.0)?;
            if let Some(id) = self.lookup_exact(scope_id, name) {
                let stage = match current_scope.kind {
                    ScopeKind::Routine | ScopeKind::LexicalBlock => LookupStage::Local,
                    ScopeKind::Module(_) => LookupStage::Module,
                    ScopeKind::Global => LookupStage::Global,
                    ScopeKind::Builtin => LookupStage::Builtin,
                };
                return Some(ResolvedSymbol { id, stage });
            }
            current = current_scope.parent;
        }
        None
    }

    pub fn lookup_exact(&self, scope: ScopeId, name: &str) -> Option<SymbolId> {
        let key = normalize_name(name);
        self.scopes.get(scope.0)?.symbols.get(&key).copied()
    }

    pub fn symbols_in_scope(&self, scope: ScopeId) -> impl Iterator<Item = &Symbol> {
        self.symbols
            .iter()
            .filter(move |symbol| symbol.scope == scope)
    }

    pub fn global_scope(&self) -> ScopeId {
        ScopeId(1)
    }

    pub fn builtin_scope(&self) -> Option<ScopeId> {
        self.scopes
            .iter()
            .position(|scope| scope.kind == ScopeKind::Builtin)
            .map(ScopeId)
    }
}

fn resolve_semantic_name(
    symbols: &SymbolTable,
    modules: &[SemanticModuleScope],
    scope: ScopeId,
    name: &QualifiedName,
) -> SemanticNameResolution {
    if let Some(simple) = name.simple_name() {
        return symbols
            .lookup(scope, simple)
            .map(SemanticNameResolution::Symbol)
            .unwrap_or(SemanticNameResolution::Unknown);
    }

    let Some((alias, member)) = name.module_member() else {
        return SemanticNameResolution::Unknown;
    };

    // A lexical declaration shadows a module alias. This is what preserves
    // the ordinary record-field meaning of `A.B` when `A` is a local value.
    if symbols.lookup(scope, alias).is_some() {
        return SemanticNameResolution::Unknown;
    }
    let Some(owner) = module_for_scope(symbols, scope) else {
        return SemanticNameResolution::Unknown;
    };
    let Some(module) = modules.get(owner.0 as usize) else {
        return SemanticNameResolution::Unknown;
    };
    let Some(target_id) = module.module_alias(alias) else {
        return SemanticNameResolution::Unknown;
    };
    let Some(target) = modules.get(target_id.0 as usize) else {
        return SemanticNameResolution::Unknown;
    };
    if let Some(symbol) = target.public_symbol(member) {
        return SemanticNameResolution::Symbol(symbol);
    }
    if let Some(symbol) = symbols.lookup_exact(target.scope, member) {
        return SemanticNameResolution::PrivateMember {
            module: target_id,
            symbol,
        };
    }
    SemanticNameResolution::MissingMember { module: target_id }
}

fn module_for_scope(symbols: &SymbolTable, scope: ScopeId) -> Option<ModuleId> {
    let mut current = Some(scope);
    while let Some(scope_id) = current {
        let scope = symbols.scopes.get(scope_id.0)?;
        if let ScopeKind::Module(module) = scope.kind {
            return Some(module);
        }
        current = scope.parent;
    }
    None
}

fn is_qualified_only_sys_extension(name: &str) -> bool {
    matches!(
        name.to_ascii_uppercase().as_str(),
        "CHECKBREAK" | "STRR" | "VALR" | "PRINTR" | "PRINTRE" | "PRINTRD" | "PRINTRDE" | "INPUTR" | "INPUTRD"
        | "STRLC" | "STRLI" | "VALLC" | "VALLI"
        | "PRINTLC" | "PRINTLCE" | "PRINTLCD" | "PRINTLCDE"
        | "PRINTLI" | "PRINTLIE" | "PRINTLID" | "PRINTLIDE"
        | "INPUTLC" | "INPUTLCD" | "INPUTLI" | "INPUTLID"
    )
}

fn contextual_scalar_type_name(name: &str) -> Option<ScalarType> {
    match name.to_ascii_uppercase().as_str() {
        "LONGINT" => Some(ScalarType::LongInt),
        "LONGCARD" => Some(ScalarType::LongCard),
        "ADDRESS" => Some(ScalarType::Address),
        "SIZE" => Some(ScalarType::Size),
        _ => None,
    }
}

impl ValueType {
    pub fn error() -> Self {
        Self {
            base: ValueTypeBase::Error,
            pointer: false,
        }
    }

    fn from_type_ref(ty: &TypeRef) -> Self {
        if matches!(&ty.base, TypeBase::Named(name) if name.eq_ignore_ascii_case("CSTRING") || name.to_string().eq_ignore_ascii_case("SYS.CSTRING")) { return Self::cstring(); }
        let base = match &ty.base {
            TypeBase::Applied { .. } => ValueTypeBase::Error,
            TypeBase::Fund(fund) => ValueTypeBase::Fund(*fund),
            TypeBase::NativeReal => ValueTypeBase::Real,
            TypeBase::Named(name) if is_string_type_name(name) => {
                ValueTypeBase::Fund(FundType::Char)
            }
            TypeBase::Named(name) => ValueTypeBase::Named(AggregateIdentity::unresolved(name.to_string())),
            TypeBase::Callable(callable) => {
                ValueTypeBase::Callable(Box::new(CallableType::from_routine_kind(
                    callable.kind.clone(),
                    callable.params.iter().map(|param| {
                        let ty = ValueType::from_type_ref(&param.ty);
                        if param.storage == VarStorage::Array {
                            ValueType::pointer_to(ty)
                        } else {
                            ty
                        }
                    }),
                )))
            }
        };

        Self {
            base,
            pointer: ty.pointer && !matches!(ty.base, TypeBase::Callable(_)),
        }
    }

    pub fn is_error(&self) -> bool {
        matches!(self.base, ValueTypeBase::Error)
    }
}

impl SemanticCallableSignature {
    fn from_routine(routine: &Routine) -> Self {
        let mut params = Vec::new();
        for decl in &routine.params {
            let ty = param_signature_type(decl);
            for _ in &decl.entries {
                params.push(ty.clone());
            }
        }

        let return_type = match &routine.kind {
            RoutineKind::Proc => None,
            RoutineKind::Func { return_type } => Some(match &return_type.base {
                TypeBase::Named(name) if name.to_string().eq_ignore_ascii_case("LONGINT") => {
                    ValueType::scalar(ScalarType::LongInt)
                }
                TypeBase::Named(name) if name.to_string().eq_ignore_ascii_case("LONGCARD") => {
                    ValueType::scalar(ScalarType::LongCard)
                }
                TypeBase::Named(name) if name.to_string().eq_ignore_ascii_case("ADDRESS") => {
                    ValueType::scalar(ScalarType::Address)
                }
                TypeBase::Named(name) if name.to_string().eq_ignore_ascii_case("SIZE") => {
                    ValueType::scalar(ScalarType::Size)
                }
                _ => ValueType::from_type_ref(return_type),
            }),
        };

        Self {
            kind: routine.kind.clone(),
            params,
            variadic: None,
            return_type,
            source: if routine.is_external {
                SemanticCallableSource::Runtime
            } else {
                SemanticCallableSource::User
            },
        }
    }
}

fn callable_kind_from_symbol(symbol: &Symbol) -> RoutineKind {
    match (&symbol.class, symbol.ty.as_ref()) {
        (SymbolClass::Func | SymbolClass::BuiltinFunc, Some(ty)) => match ty.base {
            ValueTypeBase::CString | ValueTypeBase::Fund(_) | ValueTypeBase::Enum(_) => RoutineKind::Func { return_type: ty.routine_result_type().unwrap() },
            ValueTypeBase::Real => RoutineKind::Proc,
            ValueTypeBase::Named(_) => RoutineKind::Proc,
            ValueTypeBase::Callable(_) => RoutineKind::Proc,
            ValueTypeBase::Error => RoutineKind::Proc,
        },
        _ => RoutineKind::Proc,
    }
}

fn fund_value(fund: FundType) -> ValueType {
    ValueType::fund(fund)
}

fn fund_type_ref(fund: FundType) -> TypeRef {
    TypeRef {
        base: TypeBase::Fund(fund),
        pointer: false,
    }
}

fn static_subject_real(expr: &subject::SemExpr) -> Option<crate::atari_real::AtariReal> {
    match &expr.kind {
        subject::SemExprKind::Literal(subject::SemLiteral::Real { value, .. }) => Some(*value),
        subject::SemExprKind::Cast { expr, .. }
        | subject::SemExprKind::Unary {
            op: UnaryOp::Plus,
            expr,
        } => static_subject_real(expr),
        subject::SemExprKind::Unary {
            op: UnaryOp::Neg,
            expr,
        } => static_subject_real(expr).map(crate::atari_real::AtariReal::negated),
        _ => None,
    }
}

fn initializer_literal_atari_real(
    value: &InitializerLiteral,
    negative: bool,
) -> Result<AtariReal, String> {
    let magnitude = match value {
        InitializerLiteral::Number(number) if number.kind == NumberKind::Real => {
            number.text.clone()
        }
        InitializerLiteral::Number(number) => number
            .value
            .map(|value| value.to_string())
            .ok_or_else(|| "REAL initializer requires a numeric literal".to_string())?,
        InitializerLiteral::Char(ch) => source_char_byte(*ch)
            .map(|value| value.to_string())
            .ok_or_else(|| format!("character `{ch}` is outside byte source encoding"))?,
        InitializerLiteral::True => "1".to_string(),
        InitializerLiteral::False | InitializerLiteral::Nil => "0".to_string(),
    };
    let text = if negative {
        format!("-{magnitude}")
    } else {
        magnitude
    };
    AtariReal::from_decimal(&text).map_err(|error| error.to_string())
}

fn string_literal_type() -> ValueType {
    ValueType::pointer_to(fund_value(FundType::Char))
}

fn param_signature_type(param: &VarDecl) -> ValueType {
    let ty = ValueType::from_type_ref(&param.ty);
    if param.storage == VarStorage::Array || is_string_type_ref(&param.ty) {
        ValueType::pointer_to(ty)
    } else {
        ty
    }
}

// Shared by semantic classification and SemIR reconstruction. Pointer offsets
// retain the pointer type so nested operations, casts and LET keep its width.
fn pointer_arithmetic_result(op: BinaryOp, left: &ValueType, right: &ValueType) -> Option<ValueType> {
    let displacement = |ty: &ValueType| ty.is_numeric_scalar() && ty.as_scalar() != Some(ScalarType::Address);
    if matches!(op, BinaryOp::Add | BinaryOp::Sub) && left.is_pointer() && displacement(right) {
        Some(left.clone())
    } else if op == BinaryOp::Add && right.is_pointer() && displacement(left) {
        Some(right.clone())
    } else {
        None
    }
}

fn promote_numeric(
    op: BinaryOp,
    left: &ValueType,
    right: &ValueType,
    constant_result: Option<u16>,
) -> ValueType {
    if left.is_error() || right.is_error() {
        return ValueType::error();
    }
    if let Some(pointer) = pointer_arithmetic_result(op, left, right) {
        return pointer;
    }
    if left.pointer || right.pointer {
        return fund_value(FundType::Card);
    }
    if left.is_real() || right.is_real() {
        return if left.is_numeric_value() && right.is_numeric_value() {
            ValueType::real()
        } else {
            ValueType::error()
        };
    }

    let Some(left) = left.as_scalar() else {
        return ValueType::error();
    };
    let Some(right) = right.as_scalar() else {
        return ValueType::error();
    };

    ValueType::scalar(ScalarType::arithmetic_result(
        op,
        left,
        right,
        constant_result,
    ))
}

fn constant_binary_result(
    op: BinaryOp,
    left: &subject::SemExpr,
    right: &subject::SemExpr,
) -> Option<u16> {
    if !matches!(op, BinaryOp::Add | BinaryOp::Sub) {
        return None;
    }
    let left = evaluate_const_expr(left).ok()?.bits as u16;
    let right = evaluate_const_expr(right).ok()?.bits as u16;
    Some(match op {
        BinaryOp::Add => left.wrapping_add(right),
        BinaryOp::Sub => left.wrapping_sub(right),
        _ => unreachable!("only addition and subtraction reach constant-result typing"),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FixedArrayAddressError {
    Relocatable,
    RuntimeDependent,
    Unsupported,
    Overflow,
    Invalid,
}

fn evaluate_fixed_array_backing_address(
    expr: &subject::SemExpr,
) -> Result<u16, FixedArrayAddressError> {
    let value = evaluate_exact_fixed_address_expr(expr)?;
    u16::try_from(value).map_err(|_| FixedArrayAddressError::Overflow)
}

fn evaluate_exact_fixed_address_expr(
    expr: &subject::SemExpr,
) -> Result<i64, FixedArrayAddressError> {
    if matches!(expr.kind, subject::SemExprKind::Binary { op: BinaryOp::Div | BinaryOp::Mod, .. }) {
        // Division is scalar arithmetic even inside an address expression.
        // Keep the surrounding checked address additions/multiplications exact.
        return evaluate_const_expr(expr).map(exact_const_value)
            .map_err(|_| FixedArrayAddressError::Invalid);
    }
    match &expr.kind {
        subject::SemExprKind::Literal(subject::SemLiteral::Number(number)) => number
            .value
            .and_then(|value| i64::try_from(value).ok())
            .ok_or(FixedArrayAddressError::Invalid),
        subject::SemExprKind::Literal(subject::SemLiteral::Char(ch)) => source_char_byte(*ch)
            .map(i64::from)
            .ok_or(FixedArrayAddressError::Invalid),
        subject::SemExprKind::Literal(subject::SemLiteral::Constant(value)) => {
            Ok(exact_const_value(*value))
        }
        subject::SemExprKind::Literal(subject::SemLiteral::Enum(_)) => Err(FixedArrayAddressError::Invalid),
        subject::SemExprKind::Cast { ty, expr: inner } => {
            let value = if inner.ty.as_enum().is_some() && ty.as_scalar().is_some() {
                exact_const_value(evaluate_const_expr(inner).map_err(|_| FixedArrayAddressError::Invalid)?)
            } else { evaluate_exact_fixed_address_expr(inner)? };
            let scalar = ty.as_scalar().ok_or(FixedArrayAddressError::Invalid)?;
            Ok(exact_scalar_cast(value, scalar))
        }
        subject::SemExprKind::Unary { op, expr: inner } => {
            let value = evaluate_exact_fixed_address_expr(inner)?;
            match op {
                UnaryOp::Plus => Ok(value),
                UnaryOp::Neg => value.checked_neg().ok_or(FixedArrayAddressError::Overflow),
                UnaryOp::AddressOf | UnaryOp::Deref => Err(FixedArrayAddressError::Relocatable),
            }
        }
        subject::SemExprKind::Binary { op, left, right } => {
            let left = evaluate_exact_fixed_address_expr(left);
            let right = evaluate_exact_fixed_address_expr(right);
            let (left, right) = match (left, right) {
                (Err(FixedArrayAddressError::RuntimeDependent), _)
                | (_, Err(FixedArrayAddressError::RuntimeDependent)) => {
                    return Err(FixedArrayAddressError::RuntimeDependent);
                }
                (Err(FixedArrayAddressError::Relocatable), _)
                | (_, Err(FixedArrayAddressError::Relocatable)) => {
                    return Err(FixedArrayAddressError::Relocatable);
                }
                (Err(error), _) | (_, Err(error)) => return Err(error),
                (Ok(left), Ok(right)) => (left, right),
            };
            match op {
                BinaryOp::Add => left
                    .checked_add(right)
                    .ok_or(FixedArrayAddressError::Overflow),
                BinaryOp::Sub => left
                    .checked_sub(right)
                    .ok_or(FixedArrayAddressError::Overflow),
                BinaryOp::Mul => left
                    .checked_mul(right)
                    .ok_or(FixedArrayAddressError::Overflow),
                BinaryOp::Div if right != 0 => Ok(left / right),
                BinaryOp::Mod if right != 0 => Ok(left % right),
                BinaryOp::Div | BinaryOp::Mod => Err(FixedArrayAddressError::Invalid),
                BinaryOp::Lsh | BinaryOp::Rsh => {
                    let shift =
                        u32::try_from(right).map_err(|_| FixedArrayAddressError::Invalid)?;
                    if shift >= 16 {
                        return Ok(0);
                    }
                    let bits = u16::try_from(left).map_err(|_| FixedArrayAddressError::Overflow)?;
                    Ok(i64::from(if *op == BinaryOp::Lsh {
                        bits.wrapping_shl(shift)
                    } else {
                        bits.wrapping_shr(shift)
                    }))
                }
                BinaryOp::And | BinaryOp::Or | BinaryOp::Xor => {
                    let left = u16::try_from(left).map_err(|_| FixedArrayAddressError::Overflow)?;
                    let right =
                        u16::try_from(right).map_err(|_| FixedArrayAddressError::Overflow)?;
                    Ok(i64::from(match op {
                        BinaryOp::And => left & right,
                        BinaryOp::Or => left | right,
                        BinaryOp::Xor => left ^ right,
                        _ => unreachable!("guarded bitwise operator"),
                    }))
                }
                BinaryOp::Eq
                | BinaryOp::Ne
                | BinaryOp::Lt
                | BinaryOp::Le
                | BinaryOp::Gt
                | BinaryOp::Ge => Err(FixedArrayAddressError::Unsupported),
            }
        }
        subject::SemExprKind::Load(_)
        | subject::SemExprKind::AddressOf(_)
        | subject::SemExprKind::AddressOfSymbol(_) => Err(FixedArrayAddressError::Relocatable),
        subject::SemExprKind::Trig256 { .. }
        | subject::SemExprKind::Check(_) | subject::SemExprKind::Selection { .. } | subject::SemExprKind::Call { .. } | subject::SemExprKind::VariantConstructor { .. } => Err(FixedArrayAddressError::RuntimeDependent),
        subject::SemExprKind::Literal(subject::SemLiteral::Real { .. })
        | subject::SemExprKind::Literal(subject::SemLiteral::String(_))
        | subject::SemExprKind::Literal(subject::SemLiteral::CString(_))
        | subject::SemExprKind::CurrentLocation
        | subject::SemExprKind::Raw(_)
        | subject::SemExprKind::Error => Err(FixedArrayAddressError::Invalid),
    }
}

fn exact_const_value(value: ConstValue) -> i64 {
    if value.ty.signedness() == ScalarSignedness::Signed {
        match value.ty.width_bytes() {
            1 => i64::from(value.bits as u8 as i8),
            2 => i64::from(value.bits as u16 as i16),
            _ => i64::from(value.bits as u32 as i32),
        }
    } else if value.ty.width_bytes() == 1 {
        i64::from(value.bits as u8)
    } else {
        value.bits as i64
    }
}

fn exact_scalar_cast(value: i64, target: ScalarType) -> i64 {
    let modulus = match target.width_bytes() {
        1 => 0x100_i64,
        2 => 0x1_0000_i64,
        _ => 0x1_0000_0000_i64,
    };
    let bits = value.rem_euclid(modulus);
    if target.signedness() == ScalarSignedness::Signed && bits >= modulus / 2 {
        bits - modulus
    } else {
        bits
    }
}

fn evaluate_const_expr(expr: &subject::SemExpr) -> Result<ConstValue, String> {
    evaluate_const_expr_for_layout(expr, TargetLayout::default())
}

impl Analyzer {
    fn evaluate_const_expr(&self, expr: &subject::SemExpr) -> Result<ConstValue, String> {
        evaluate_const_expr_for_layout(expr, TargetLayout::for_target(self.options.target))
    }
}

fn evaluate_const_expr_for_layout(expr: &subject::SemExpr, layout: TargetLayout) -> Result<ConstValue, String> {
    evaluate_integer_expr(expr, layout, &mut |_| Ok(None))
}

/// Share conversions, signed comparisons, wrapping and fault behavior with
/// CONST. A generator can charge each visit and supply a typed local load.
fn evaluate_integer_expr(
    expr: &subject::SemExpr,
    layout: TargetLayout,
    visit: &mut impl FnMut(&subject::SemExpr) -> Result<Option<ConstValue>, String>,
) -> Result<ConstValue, String> {
    if let Some(value) = visit(expr)? { return Ok(value); }
    let scalar = expr
        .ty
        .representation_scalar()
        .ok_or_else(|| "CONST expression must produce a scalar value".to_string())?;
    let mask = scalar_mask_for_layout(scalar, layout);
    let bits = match &expr.kind {
        subject::SemExprKind::Literal(subject::SemLiteral::Number(number)) => number
            .value
            .ok_or_else(|| "real values are not supported in CONST expressions".to_string())?,
        subject::SemExprKind::Literal(subject::SemLiteral::Real { .. }) => {
            return Err("real values are not supported in CONST expressions".to_string());
        }
        subject::SemExprKind::Literal(subject::SemLiteral::Char(ch)) => u64::from(
            source_char_byte(*ch)
                .ok_or_else(|| "character cannot be represented as an Action! byte".to_string())?,
        ),
        subject::SemExprKind::Literal(subject::SemLiteral::Constant(value)) => value.bits,
        subject::SemExprKind::Literal(subject::SemLiteral::Enum(value)) => u64::from(value.bits),
        subject::SemExprKind::Literal(subject::SemLiteral::String(_) | subject::SemLiteral::CString(_)) => {
            return Err("strings are not supported in CONST expressions".to_string());
        }
        subject::SemExprKind::Trig256 { op, phase, amplitude } => {
            let phase = evaluate_integer_expr(phase, layout, visit)?;
            let amplitude = evaluate_integer_expr(amplitude, layout, visit)?;
            op.evaluate(phase.bits as u8, amplitude.bits as u8) as u64
        }
        subject::SemExprKind::Cast { expr: inner, .. } => evaluate_integer_expr(inner, layout, visit)?.cast_for_layout(scalar, layout).bits,
        subject::SemExprKind::Unary { op, expr: inner } => {
            let value = evaluate_integer_expr(inner, layout, visit)?.cast_for_layout(scalar, layout).bits;
            match op {
                UnaryOp::Plus => value,
                UnaryOp::Neg => 0u64.wrapping_sub(value),
                UnaryOp::AddressOf | UnaryOp::Deref => {
                    return Err(
                        "address and pointer operations are not supported in CONST expressions"
                            .to_string(),
                    );
                }
            }
        }
        subject::SemExprKind::Binary { op, left, right } => {
            let left_value = evaluate_integer_expr(left, layout, visit)?;
            let right_value = evaluate_integer_expr(right, layout, visit)?;
            let domain = if is_condition_op(*op) {
                ScalarType::promote_binary(left_value.ty, right_value.ty)
            } else { scalar };
            let left_value = left_value.cast_for_layout(domain, layout);
            let right_value = right_value.cast_for_layout(domain, layout);
            let left = left_value.bits;
            let right = right_value.bits;
            let width = scalar_bits_for_layout(domain, layout);
            match op {
                BinaryOp::Add => left.wrapping_add(right),
                BinaryOp::Sub => left.wrapping_sub(right),
                BinaryOp::Mul => left.wrapping_mul(right),
                BinaryOp::Div => integer::divmod_bits(width, domain.signedness() == ScalarSignedness::Signed, left, right)
                    .map_err(|_| "division by zero in CONST expression".to_string())?.quotient,
                BinaryOp::Mod => integer::divmod_bits(width, domain.signedness() == ScalarSignedness::Signed, left, right)
                    .map_err(|_| "modulo by zero in CONST expression".to_string())?.remainder,
                BinaryOp::Lsh => {
                    if right >= u64::from(width) {
                        0
                    } else {
                        left.wrapping_shl(right as u32)
                    }
                }
                BinaryOp::Rsh => {
                    if right >= u64::from(width) {
                        0
                    } else {
                        left.wrapping_shr(right as u32)
                    }
                }
                BinaryOp::And => left & right,
                BinaryOp::Or => left | right,
                BinaryOp::Xor => left ^ right,
                BinaryOp::Eq
                | BinaryOp::Ne
                | BinaryOp::Lt
                | BinaryOp::Le
                | BinaryOp::Gt
                | BinaryOp::Ge => {
                    let (left, right) = (exact_const_value(left_value), exact_const_value(right_value));
                    u64::from(match op {
                        BinaryOp::Eq => left == right,
                        BinaryOp::Ne => left != right,
                        BinaryOp::Lt => left < right,
                        BinaryOp::Le => left <= right,
                        BinaryOp::Gt => left > right,
                        BinaryOp::Ge => left >= right,
                        _ => unreachable!(),
                    })
                }
            }
        }
        subject::SemExprKind::CurrentLocation => {
            return Err("the current location is not supported in CONST expressions".to_string());
        }
        subject::SemExprKind::Load(_)
        | subject::SemExprKind::AddressOf(_)
        | subject::SemExprKind::AddressOfSymbol(_)
        | subject::SemExprKind::VariantConstructor { .. }
        | subject::SemExprKind::Check(_)
        | subject::SemExprKind::Selection { .. }
        | subject::SemExprKind::Call { .. } => {
            return Err("CONST expression depends on a runtime value".to_string());
        }
        subject::SemExprKind::Raw(_) | subject::SemExprKind::Error => {
            return Err("invalid CONST expression".to_string());
        }
    };

    Ok(ConstValue {
        ty: scalar,
        bits: bits & mask,
    })
}

fn scalar_mask(ty: ScalarType) -> u64 {
    scalar_mask_for_layout(ty, TargetLayout::default())
}

fn scalar_bits_for_layout(ty: ScalarType, layout: TargetLayout) -> u8 {
    match ty {
        ScalarType::Address => layout.address_integer_bits,
        ScalarType::Size => layout.size_integer_bits,
        _ => (ty.width_bytes() * 8) as u8,
    }
}

fn scalar_mask_for_layout(ty: ScalarType, layout: TargetLayout) -> u64 {
    u64::MAX >> (64 - scalar_bits_for_layout(ty, layout))
}

fn storage_alias_source_name(expr: &Expr) -> Option<&str> {
    match &expr.kind {
        ExprKind::Name(name) => Some(name),
        ExprKind::Cast { expr, .. } => storage_alias_source_name(expr),
        ExprKind::Binary {
            op: BinaryOp::Add,
            left,
            ..
        } => storage_alias_source_name(left),
        _ => None,
    }
}

fn is_condition_op(op: BinaryOp) -> bool {
    matches!(
        op,
        BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge
    )
}

fn real_binary_operator_supported(op: BinaryOp) -> bool {
    matches!(
        op,
        BinaryOp::Add
            | BinaryOp::Sub
            | BinaryOp::Mul
            | BinaryOp::Div
            | BinaryOp::Eq
            | BinaryOp::Ne
            | BinaryOp::Lt
            | BinaryOp::Le
            | BinaryOp::Gt
            | BinaryOp::Ge
    )
}

fn binary_operator_text(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Mul => "*",
        BinaryOp::Div => "/",
        BinaryOp::Mod => "MOD",
        BinaryOp::Lsh => "LSH",
        BinaryOp::Rsh => "RSH",
        BinaryOp::And => "AND",
        BinaryOp::Or => "OR",
        BinaryOp::Xor => "XOR",
        BinaryOp::Eq => "=",
        BinaryOp::Ne => "#",
        BinaryOp::Lt => "<",
        BinaryOp::Le => "<=",
        BinaryOp::Gt => ">",
        BinaryOp::Ge => ">=",
    }
}

fn diagnostic_span(span: Span, fallback: Span) -> Span {
    if span == Span::new(0, 0) {
        fallback
    } else {
        span
    }
}

fn sem_expr_class(expr: &subject::SemExpr) -> ExprClass {
    match &expr.kind {
        subject::SemExprKind::Raw(_) | subject::SemExprKind::Error => ExprClass::Unknown,
        subject::SemExprKind::Binary { op, .. } if is_condition_op(*op) => ExprClass::Condition,
        _ => ExprClass::Value,
    }
}

fn type_can_assign(expected: &ValueType, actual: &ValueType) -> bool {
    expected.assignment_compatibility(actual).is_allowed()
}

fn type_can_pass_arg(expected: &ValueType, actual: &ValueType) -> bool {
    expected.argument_compatibility(actual).is_allowed()
}

fn callable_type_from_parts(
    kind: RoutineKind,
    params: Vec<ValueType>,
    variadic: Option<ValueType>,
    return_type: Option<ValueType>,
) -> CallableType {
    if let Some(variadic) = variadic {
        CallableType::new_variadic(kind, params, variadic, return_type)
    } else {
        CallableType::new(kind, params, return_type)
    }
}

fn pointer_value_types_compatible(expected: &ValueType, actual: &ValueType) -> bool {
    expected.pointer
        && actual.pointer
        && (expected.base == actual.base
            || matches!(
                (&expected.base, &actual.base),
                (
                    ValueTypeBase::Fund(FundType::Byte),
                    ValueTypeBase::Fund(FundType::Char)
                ) | (
                    ValueTypeBase::Fund(FundType::Char),
                    ValueTypeBase::Fund(FundType::Byte)
                )
            ))
}

fn array_decay_pointer_types_compatible(expected: &ValueType, actual: &ValueType) -> bool {
    pointer_value_types_compatible(expected, actual)
        || expected.pointer
            && actual.pointer
            && matches!(expected.base, ValueTypeBase::Fund(_))
            && matches!(actual.base, ValueTypeBase::Fund(_))
}

fn routine_address_can_pass_as(expected: &ValueType) -> bool {
    expected.pointer
        || expected.as_scalar() == Some(ScalarType::Card)
        || expected.as_callable_pointer().is_some()
}

fn routine_address_value_type(expected: &ValueType) -> ValueType {
    if expected.pointer || expected.as_callable_pointer().is_some() {
        expected.clone()
    } else {
        fund_value(FundType::Card)
    }
}

fn indexed_value_type(base: Option<&ValueType>) -> Option<ValueType> {
    base.map(|ty| {
        if ty.pointer {
            ty.pointee_type()
        } else {
            ty.clone()
        }
    })
}

fn typed_ref(ty: &ValueType) -> Option<&ValueType> {
    if ty.is_error() { None } else { Some(ty) }
}

fn define_value_contains_define_directive(value: &str) -> bool {
    value
        .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
        .any(|word| word.eq_ignore_ascii_case("DEFINE"))
}

fn is_string_type_ref(ty: &TypeRef) -> bool {
    matches!(&ty.base, TypeBase::Named(name) if is_string_type_name(name)) && !ty.pointer
}

fn is_string_type_name(name: &str) -> bool {
    name.eq_ignore_ascii_case("STRING")
}

fn is_numeric_scalar(ty: &ValueType) -> bool {
    ty.is_error() || ty.is_numeric_scalar()
}

fn is_action_reference_expr(expr: &Expr) -> bool {
    matches!(
        expr.kind,
        ExprKind::Call { .. } | ExprKind::Index { .. } | ExprKind::Field { .. }
    )
}

#[cfg(test)]
pub(super) fn routine_control_flow_facts(routine: &Routine) -> RoutineControlFlowFacts {
    routine_control_flow_with_cases(routine, &|_| false)
}

pub(super) fn routine_control_flow_with_variants(
    routine: &Routine, variants: &VariantFacts, symbols: &SymbolTable, scope: ScopeId,
) -> RoutineControlFlowFacts {
    routine_control_flow_with_cases(routine, &|span| variants.matches.keys().any(|site| {
        site.start == span.start && site.end == span.end
            && std::iter::successors(Some(site.scope), |id| symbols.scopes[id.0].parent)
                .any(|owner| owner == scope)
    }))
}

fn routine_control_flow_with_cases(routine: &Routine, exhaustive: &dyn Fn(Span) -> bool) -> RoutineControlFlowFacts {
    if routine_uses_machine_return(routine) {
        let body = statement_list_flow_with_cases(&routine.body, 0, exhaustive);
        return RoutineControlFlowFacts {
            may_fall_through: false,
            always_returns: true,
            contains_return: body.may_return,
            contains_exit: body.may_exit_loop,
            contains_loop: body.contains_loop,
            max_loop_depth: body.max_loop_depth,
        };
    }

    let body = statement_list_flow_with_cases(&routine.body, 0, exhaustive);
    RoutineControlFlowFacts {
        may_fall_through: body.may_continue,
        always_returns: body.always_returns,
        contains_return: body.may_return,
        contains_exit: body.may_exit_loop,
        contains_loop: body.contains_loop,
        max_loop_depth: body.max_loop_depth,
    }
}

fn statement_list_flow_with_cases(statements: &[Stmt], loop_depth: usize, exhaustive: &dyn Fn(Span) -> bool) -> StmtFlowFacts {
    let mut facts = StmtFlowFacts::empty_continuing();
    let mut reachable = true;

    for stmt in statements {
        let stmt = stmt_flow_facts(stmt, loop_depth, exhaustive);
        facts.may_return |= stmt.may_return;
        facts.may_exit_loop |= stmt.may_exit_loop;
        facts.contains_loop |= stmt.contains_loop;
        facts.max_loop_depth = facts.max_loop_depth.max(stmt.max_loop_depth);

        if reachable {
            facts.may_continue = stmt.may_continue;
            reachable = stmt.may_continue;
        }
    }

    facts.always_returns = !facts.may_continue && facts.may_return;
    facts
}

pub(super) fn routine_uses_machine_return(routine: &Routine) -> bool {
    routine.system_address.is_some()
        || routine
            .body
            .iter()
            .any(|stmt| matches!(stmt, Stmt::MachineBlock { .. } | Stmt::InlineAsm { .. }))
}

fn stmt_flow_facts(stmt: &Stmt, loop_depth: usize, exhaustive: &dyn Fn(Span) -> bool) -> StmtFlowFacts {
    match stmt {
        Stmt::RuntimeFault { .. } => StmtFlowFacts {
            may_continue: false, may_return: false, always_returns: false,
            may_exit_loop: false, contains_loop: false, max_loop_depth: loop_depth,
        },
        Stmt::Case { arms, span, .. } => case::case_flow_facts(
            arms.iter().map(|arm| statement_list_flow_with_cases(&arm.body, loop_depth, exhaustive)),
            exhaustive(*span) || arms.iter().any(|arm| arm.labels.is_none()), loop_depth,
        ),
        Stmt::LexicalBlock { body, .. } => statement_list_flow_with_cases(body, loop_depth, exhaustive),
        Stmt::Return { .. } => StmtFlowFacts {
            may_continue: false,
            may_return: true,
            always_returns: true,
            may_exit_loop: false,
            contains_loop: false,
            max_loop_depth: loop_depth,
        },
        Stmt::Exit { .. } => StmtFlowFacts {
            may_continue: false,
            may_return: false,
            always_returns: false,
            may_exit_loop: true,
            contains_loop: false,
            max_loop_depth: loop_depth,
        },
        Stmt::If {
            branches,
            else_body,
            ..
        } => if_flow_facts(branches, else_body, loop_depth, exhaustive),
        Stmt::While { body, .. } | Stmt::For { body, .. } => {
            let body = statement_list_flow_with_cases(body, loop_depth + 1, exhaustive);
            StmtFlowFacts {
                may_continue: true,
                may_return: body.may_return,
                always_returns: false,
                may_exit_loop: body.may_exit_loop,
                contains_loop: true,
                max_loop_depth: body.max_loop_depth.max(loop_depth + 1),
            }
        }
        Stmt::DoUntil {
            body, condition, ..
        } => {
            let body = statement_list_flow_with_cases(body, loop_depth + 1, exhaustive);
            let has_condition = condition.is_some();
            StmtFlowFacts {
                may_continue: body.may_exit_loop || (has_condition && body.may_continue),
                may_return: body.may_return,
                always_returns: body.always_returns && !body.may_exit_loop,
                may_exit_loop: body.may_exit_loop,
                contains_loop: true,
                max_loop_depth: body.max_loop_depth.max(loop_depth + 1),
            }
        }
        Stmt::Let { .. }
        | Stmt::Handler { .. } | Stmt::Check { .. } | Stmt::UseVariant { .. } | Stmt::Define(_)
        | Stmt::Assign { .. }
        | Stmt::CompoundAssign { .. }
        | Stmt::Call { .. }
        | Stmt::MachineBlock { .. }
        | Stmt::InlineAsm { .. }
        | Stmt::Unsupported { .. } => StmtFlowFacts::empty_continuing(),
    }
}

fn if_flow_facts(branches: &[IfBranch], else_body: &[Stmt], loop_depth: usize, exhaustive: &dyn Fn(Span) -> bool) -> StmtFlowFacts {
    let mut facts = StmtFlowFacts {
        may_continue: else_body.is_empty(),
        may_return: false,
        always_returns: false,
        may_exit_loop: false,
        contains_loop: false,
        max_loop_depth: loop_depth,
    };

    for branch in branches {
        let branch = statement_list_flow_with_cases(&branch.body, loop_depth, exhaustive);
        facts.may_continue |= branch.may_continue;
        facts.may_return |= branch.may_return;
        facts.may_exit_loop |= branch.may_exit_loop;
        facts.contains_loop |= branch.contains_loop;
        facts.max_loop_depth = facts.max_loop_depth.max(branch.max_loop_depth);
    }

    let has_else = !else_body.is_empty();
    if has_else {
        let else_facts = statement_list_flow_with_cases(else_body, loop_depth, exhaustive);
        facts.may_continue |= else_facts.may_continue;
        facts.may_return |= else_facts.may_return;
        facts.may_exit_loop |= else_facts.may_exit_loop;
        facts.contains_loop |= else_facts.contains_loop;
        facts.max_loop_depth = facts.max_loop_depth.max(else_facts.max_loop_depth);
    }

    facts.always_returns =
        !branches.is_empty() && has_else && !facts.may_continue && facts.may_return;
    facts
}

impl StmtFlowFacts {
    fn empty_continuing() -> Self {
        Self {
            may_continue: true,
            may_return: false,
            always_returns: false,
            may_exit_loop: false,
            contains_loop: false,
            max_loop_depth: 0,
        }
    }
}

fn normalize_name(name: &str) -> String {
    name.to_ascii_uppercase()
}

fn align_u32(value: u32, alignment: u32) -> Option<u32> {
    if alignment <= 1 {
        return Some(value);
    }
    value
        .checked_add(u32::from(alignment - 1))
        .map(|value| value / u32::from(alignment) * u32::from(alignment))
}

fn integer_value_limit(bits: u8) -> u64 {
    if bits >= 64 {
        u64::MAX
    } else {
        (1_u64 << bits) - 1
    }
}

fn collect_retargeted_routine_names(program: &Program) -> HashSet<String> {
    let routine_names = collect_routine_names(program);
    let mut targets = HashSet::new();
    for module in &program.modules {
        for item in &module.items {
            match item {
                Item::Routine(routine) => {
                    for stmt in &routine.body {
                        collect_retargeted_routine_names_from_stmt(
                            stmt,
                            &routine_names,
                            &mut targets,
                        );
                    }
                }
                Item::Statement(stmt) => {
                    collect_retargeted_routine_names_from_stmt(stmt, &routine_names, &mut targets);
                }
                _ => {}
            }
        }
    }
    targets
}

fn collect_static_initializer_targets(program: &Program) -> HashMap<String, SymbolClass> {
    let mut targets = HashMap::new();
    for module in &program.modules {
        for item in &module.items {
            match item {
                Item::Declaration(Decl::Var(decl)) => {
                    let class = if decl.storage == VarStorage::Array || is_string_type_ref(&decl.ty)
                    {
                        SymbolClass::Array
                    } else {
                        SymbolClass::Var
                    };
                    for entry in &decl.entries {
                        targets.insert(normalize_name(&entry.name), class.clone());
                    }
                }
                Item::Routine(routine) => {
                    let class = match routine.kind {
                        RoutineKind::Proc => SymbolClass::Proc,
                        RoutineKind::Func { .. } => SymbolClass::Func,
                    };
                    targets.insert(normalize_name(&routine.name), class);
                }
                _ => {}
            }
        }
    }
    targets
}

fn collect_routine_names(program: &Program) -> HashSet<String> {
    let mut names = HashSet::new();
    for module in &program.modules {
        for item in &module.items {
            if let Item::Routine(routine) = item {
                names.insert(normalize_name(&routine.name));
            }
        }
    }
    names
}

fn collect_retargeted_routine_names_from_stmt(
    stmt: &Stmt,
    routine_names: &HashSet<String>,
    targets: &mut HashSet<String>,
) {
    match stmt {
        Stmt::Case { arms, .. } => {
            for arm in arms { for stmt in &arm.body {
                collect_retargeted_routine_names_from_stmt(stmt, routine_names, targets);
            } }
        }
        Stmt::Assign { target, value, .. } => {
            if let (ExprKind::Name(target_name), ExprKind::Name(value_name)) =
                (&target.kind, &value.kind)
            {
                let normalized_target = normalize_name(target_name);
                let normalized_value = normalize_name(value_name);
                if routine_names.contains(&normalized_target)
                    && routine_names.contains(&normalized_value)
                {
                    targets.insert(normalized_target);
                }
            }
        }
        Stmt::If {
            branches,
            else_body,
            ..
        } => {
            for branch in branches {
                for stmt in &branch.body {
                    collect_retargeted_routine_names_from_stmt(stmt, routine_names, targets);
                }
            }
            for stmt in else_body {
                collect_retargeted_routine_names_from_stmt(stmt, routine_names, targets);
            }
        }
        Stmt::While { body, .. } | Stmt::DoUntil { body, .. } => {
            for stmt in body {
                collect_retargeted_routine_names_from_stmt(stmt, routine_names, targets);
            }
        }
        Stmt::For { body, .. } => {
            for stmt in body {
                collect_retargeted_routine_names_from_stmt(stmt, routine_names, targets);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::includes::{ModuleLoadOptions, load_compilation_from_provider};
    use crate::lexer::tokenize;
    use crate::parser::parse;
    use crate::source::{InMemorySourceProvider, SourceOrigin};

    #[test]
    fn named_modules_collect_private_and_public_interfaces_with_stable_ownership() {
        let model = analyze_named_sources(&[
            ("project/main.act", "MODULE APP\nUSE LIB.API\nENDMODULE\n"),
            (
                "project/lib/api.act",
                "MODULE LIB.API\n\
                 CONST HiddenC=1\nPUBLIC CONST PublicC=2\n\
                 BYTE hiddenV\nPUBLIC BYTE publicV\n\
                 TYPE HiddenT=[BYTE x]\nPUBLIC TYPE PublicT=[BYTE x]\n\
                 RECORD HiddenR=[BYTE x]\nPUBLIC RECORD PublicR=[BYTE x]\n\
                 PROC HiddenP() RETURN\nPUBLIC PROC PublicP() RETURN\n\
                 ENDMODULE\n",
            ),
        ]);
        let library = named_module(&model, "LIB.API");

        for name in ["PublicC", "publicV", "PublicT", "PublicR", "PublicP"] {
            let symbol_id = library
                .public_symbol(name)
                .unwrap_or_else(|| panic!("{name}"));
            let symbol = &model.symbols.symbols[symbol_id.0];
            assert_eq!(symbol.defining_module, Some(library.id));
            assert_eq!(symbol.visibility, Visibility::Public);
        }
        for name in ["HiddenC", "hiddenV", "HiddenT", "HiddenR", "HiddenP"] {
            assert!(library.public_symbol(name).is_none(), "{name}");
            let symbol_id = model.symbols.lookup_exact(library.scope, name).unwrap();
            assert_eq!(
                model.symbols.symbols[symbol_id.0].visibility,
                Visibility::Private
            );
        }

        let public_value = library.public_symbol("publicV").unwrap();
        assert_eq!(
            model.resolve_module_member(library.id, "publicV"),
            ModuleMemberResolution::Public(public_value)
        );
        assert!(matches!(
            model.resolve_module_member(library.id, "hiddenV"),
            ModuleMemberResolution::Private(_)
        ));
        assert_eq!(
            model.resolve_module_member(library.id, "missing"),
            ModuleMemberResolution::Absent
        );
        assert_eq!(
            model.symbols.symbols[public_value.0].canonical_qualified_key,
            "lib.api::publicv"
        );
        assert_eq!(
            model.symbols.symbols[public_value.0].qualified_name,
            "LIB.API.publicV"
        );
    }

    #[test]
    fn named_uses_bind_module_aliases_and_public_symbols_by_identity() {
        let model = analyze_named_sources(&[
            (
                "project/main.act",
                "MODULE APP\n\
                 USE LIB.DATA\nUSE LIB.DATA AS D\n\
                 USE ALL FROM LIB.DATA\nUSE ALL FROM LIB.DATA\n\
                 Pair item\nPROC Main() BYTE Value Value=Limit item.x=Value RETURN\n\
                 ENDMODULE\n",
            ),
            (
                "project/lib/data.act",
                "MODULE LIB.DATA\nPUBLIC BYTE Value\nBYTE Hidden\n\
                 PUBLIC CONST Limit=7\nPUBLIC TYPE Pair=[BYTE x]\nENDMODULE\n",
            ),
        ]);
        let app = named_module(&model, "APP");
        let data = named_module(&model, "LIB.DATA");
        assert_eq!(app.module_alias("DATA"), Some(data.id));
        assert_eq!(app.module_alias("D"), Some(data.id));
        assert_eq!(
            model.symbols.lookup_exact(app.scope, "Value"),
            data.public_symbol("Value")
        );
        assert!(model.symbols.lookup_exact(app.scope, "Hidden").is_none());
        assert_eq!(
            model.symbols.lookup_exact(app.scope, "Limit"),
            data.public_symbol("Limit")
        );
        assert_eq!(
            model.symbols.lookup_exact(app.scope, "Pair"),
            data.public_symbol("Pair")
        );
        // USE ALL FROM adds bindings but never re-exports them.
        assert!(app.public_symbols().next().is_none());

        let main_scope = model
            .routine_scopes
            .iter()
            .find(|routine| routine.module == Some(app.id))
            .unwrap()
            .scope;
        let local = model.symbols.lookup_exact(main_scope, "Value").unwrap();
        assert_ne!(Some(local), data.public_symbol("Value"));
        assert_eq!(
            model
                .symbols
                .resolve_action_name(main_scope, "Limit")
                .map(|resolved| resolved.stage),
            Some(LookupStage::Module)
        );
    }

    #[test]
    fn sys_external_and_compatibility_names_share_one_symbol_identity() {
        let root = SourceOrigin::host("project/main.act");
        let provider = InMemorySourceProvider::default()
            .with_source(
                root.clone(),
                b"MODULE APP\nUSE SYS\nUSE ALL FROM SYS\n\
                  PROC Main() RETURN\nENDMODULE\n"
                    .to_vec(),
            )
            .with_source(
                SourceOrigin::embedded("sys.act", "<embedded:SYS>"),
                b"MODULE SYS\n\
                  PUBLIC EXTERNAL PROC Zero(BYTE POINTER address,CARD size)\n\
                  ENDMODULE\n"
                    .to_vec(),
            );
        let compilation =
            load_compilation_from_provider(root, &provider, &ModuleLoadOptions::default())
                .expect("load SYS fixture");
        let model = analyze_compilation(&compilation).expect("analyze SYS fixture");
        let app = named_module(&model, "APP");
        let sys = named_module(&model, "SYS");
        let public = sys.public_symbol("Zero").expect("SYS.Zero");
        assert_eq!(model.symbols.symbols[public.0].class, SymbolClass::Proc);
        assert_eq!(model.symbols.lookup_exact(app.scope, "Zero"), Some(public));
        assert_eq!(
            model.resolve_name(
                app.scope,
                &crate::ast::QualifiedName::new(vec!["SYS".to_string(), "Zero".to_string()])
            ),
            SemanticNameResolution::Symbol(public)
        );
        assert_eq!(
            model.symbols.lookup_exact(
                model.symbols.builtin_scope().expect("builtin scope"),
                "Zero"
            ),
            Some(public)
        );
        let signature = &model.routine_signatures_by_symbol[&public];
        assert_eq!(signature.source, SemanticCallableSource::Runtime);
        assert_eq!(
            model.symbols.symbols[public.0].canonical_qualified_key,
            "sys::zero"
        );
    }

    #[test]
    fn named_routine_interfaces_are_available_before_body_resolution() {
        let model = analyze_named_sources(&[(
            "project/main.act",
            "MODULE APP\n\
             PUBLIC PROC First() Later(1) RETURN\n\
             PUBLIC PROC Later(BYTE value) RETURN\n\
             ENDMODULE\n",
        )]);
        let app = named_module(&model, "APP");
        let later = app.public_symbol("Later").unwrap();
        let signature = &model.routine_signatures_by_symbol[&later];
        assert_eq!(signature.params, [fund_value(FundType::Byte)]);
        assert!(
            model
                .routine_scopes
                .iter()
                .all(|routine| routine.module == Some(app.id))
        );
    }

    #[test]
    fn use_all_collisions_are_diagnosed_but_equal_id_bindings_coalesce() {
        analyze_named_sources(&[
            (
                "project/main.act",
                "MODULE APP\nUSE ALL FROM LIB.A\nUSE ALL FROM LIB.A\nENDMODULE\n",
            ),
            (
                "project/lib/a.act",
                "MODULE LIB.A\nPUBLIC BYTE Value\nENDMODULE\n",
            ),
        ]);

        let diagnostics = analyze_named_sources_err(&[
            (
                "project/main.act",
                "MODULE APP\nUSE ALL FROM LIB.A\nUSE ALL FROM LIB.B\nENDMODULE\n",
            ),
            (
                "project/lib/a.act",
                "MODULE LIB.A\nPUBLIC BYTE Value\nENDMODULE\n",
            ),
            (
                "project/lib/b.act",
                "MODULE LIB.B\nPUBLIC BYTE Value\nENDMODULE\n",
            ),
        ]);
        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("USE ALL FROM collision for `Value`")
        }));

        let local_collision = analyze_named_sources_err(&[
            (
                "project/main.act",
                "MODULE APP\nUSE ALL FROM LIB.A\nBYTE Value\nENDMODULE\n",
            ),
            (
                "project/lib/a.act",
                "MODULE LIB.A\nPUBLIC BYTE Value\nENDMODULE\n",
            ),
        ]);
        assert!(local_collision.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("USE ALL FROM collision for `Value`")
        }));
    }

    #[test]
    fn named_modules_cannot_see_private_members_or_members_from_unused_modules() {
        let private = analyze_named_sources_err(&[
            (
                "project/main.act",
                "MODULE APP\nUSE ALL FROM LIB.DATA\nPROC Main() Hidden=1 RETURN\nENDMODULE\n",
            ),
            (
                "project/lib/data.act",
                "MODULE LIB.DATA\nBYTE Hidden\nPUBLIC BYTE Visible\nENDMODULE\n",
            ),
        ]);
        assert!(
            private
                .iter()
                .any(|diagnostic| diagnostic.message.contains("undefined symbol `Hidden`"))
        );

        let unused_module = analyze_named_sources_err(&[
            (
                "project/main.act",
                "MODULE APP\nPROC Main() Visible=1 RETURN\nENDMODULE\n",
            ),
            (
                "project/lib/data.act",
                "MODULE LIB.DATA\nPUBLIC BYTE Visible\nENDMODULE\n",
            ),
        ]);
        assert!(
            unused_module
                .iter()
                .any(|diagnostic| diagnostic.message.contains("undefined symbol `Visible`"))
        );
    }

    #[test]
    fn named_generators_resolve_public_calls_and_use_the_defining_scope() {
        let library = "MODULE LIB.TABLES\nCONST BYTE Bias=7\n\
            PUBLIC BYTE GENERATOR Item(BYTE x) YIELD(x+Bias) RETURN\n\
            BYTE GENERATOR Hidden() RETURN\nENDMODULE\n";
        let sources = |main| load_named_sources(&[("project/main.act", main), ("project/lib/tables.act", library)]);
        let compilation = sources("MODULE APP\nUSE LIB.TABLES\nCONST BYTE Bias=2\n\
            BYTE ARRAY values(2)=[Tables.Item(Bias) Later()]\n\
            BYTE GENERATOR Later() YIELD(Bias) RETURN\nPROC Main() RETURN\nENDMODULE\n");
        let model = analyze_compilation_with_options(&compilation, SemanticOptions::modern()).unwrap();
        let semir = ir::lower_compilation(&compilation, &model);
        let nir = crate::nir::lower_program(&semir);
        crate::nir::verify_program(&nir).unwrap();
        assert_eq!(nir.routines.len(), 1);
        let Some(crate::nir::NirGlobalInit::Bytes { image, .. }) = &nir.globals[0].init else {
            panic!("expected a byte array");
        };
        assert_eq!(image.bytes, [9, 2]);
        let private = sources("MODULE APP\nUSE LIB.TABLES\nBYTE ARRAY values(1)=[Tables.Hidden() 1]\nENDMODULE\n");
        let errors = analyze_compilation_with_options(&private, SemanticOptions::modern()).unwrap_err();
        assert!(errors.iter().any(|e| e.message.contains("private")), "{errors:?}");
    }

    #[test]
    fn named_inferred_lengths_share_one_expansion_across_queries_and_imports() {
        let compilation = load_named_sources(&[
            (
                "project/lib/tables.act",
                "MODULE LIB.TABLES
                 PUBLIC CARD ARRAY goals=[250 600 900]
                 PUBLIC BYTE GENERATOR Item(BYTE x) YIELD(x) RETURN
                 ENDMODULE",
            ),
            (
                "project/main.act",
                "MODULE APP
                 USE LIB.TABLES
                 CONST BYTE ARRAY marks=[Later(ELEMENTS(Tables.goals)) <marks >marks]
                 CONST Count=ELEMENTS(marks), Extent=SIZEOF(marks), GoalBytes=SIZEOF(Tables.goals)
                 BYTE ARRAY slots(Count), copy=[Tables.Item(ELEMENTS(marks))]
                 BYTE GENERATOR Later(BYTE n)
                   BYTE i
                   FOR i=1 TO n DO YIELD(i) OD
                 RETURN
                 PROC Main()
                   BYTE ARRAY marks=[7 8]
                   slots(0)=BYTE(ELEMENTS(marks))+copy(0)
                 RETURN
                 ENDMODULE",
            ),
        ]);
        let mut analyzer = Analyzer::with_options(SemanticOptions::modern());
        analyzer.seed_builtins();
        analyzer.analyze_named_compilation(&compilation);
        assert!(analyzer.diagnostics.is_empty(), "{:?}", analyzer.diagnostics);
        assert_eq!(analyzer.generator_invocations, 2, "one per call site");
        let model = analyzer.finish().unwrap();
        let scope = named_module(&model, "APP").scope;
        let symbol = |name| model.symbols.lookup_exact(scope, name).unwrap();
        for (name, value) in [("Count", 5), ("Extent", 5), ("GoalBytes", 6)] {
            assert_eq!(model.constants[&symbol(name)].bits, value, "{name}");
        }
        assert_eq!(model.array_lengths[&symbol("slots")], 5);
        assert_eq!(model.array_lengths[&symbol("copy")], 1);
        assert!(model.intrinsic_values.iter().any(|(site, value)| {
            site.scope != scope && value.bits == 2
        }), "the local marks array shadows the module array");
        let semir = ir::lower_compilation(&compilation, &model);
        let nir = crate::nir::lower_program(&semir);
        crate::nir::verify_program(&nir).unwrap();
        assert_eq!(nir.routines.len(), 1);
    }

    #[test]
    fn same_named_private_symbols_keep_distinct_module_identities() {
        let model = analyze_named_sources(&[
            (
                "project/main.act",
                "MODULE APP\nUSE LIB.A\nUSE LIB.B\nENDMODULE\n",
            ),
            ("project/lib/a.act", "MODULE LIB.A\nBYTE state\nENDMODULE\n"),
            ("project/lib/b.act", "MODULE LIB.B\nBYTE state\nENDMODULE\n"),
        ]);
        let a = named_module(&model, "LIB.A");
        let b = named_module(&model, "LIB.B");
        let a_state = model.symbols.lookup_exact(a.scope, "state").unwrap();
        let b_state = model.symbols.lookup_exact(b.scope, "state").unwrap();
        assert_ne!(a_state, b_state);
        assert_eq!(
            model.symbols.symbols[a_state.0].canonical_qualified_key,
            "lib.a::state"
        );
        assert_eq!(
            model.symbols.symbols[b_state.0].canonical_qualified_key,
            "lib.b::state"
        );
    }

    #[test]
    fn qualified_module_members_resolve_in_types_values_calls_and_static_addresses() {
        let compilation = load_named_sources(&[
            (
                "project/main.act",
                "MODULE APP\n\
                 USE LIB.DATA\n\
                 DATA.Pair item\n\
                 BYTE ARRAY buffer(DATA.Width)=DATA.Base-31\n\
                 CARD ARRAY refs=[@DATA.Table,@DATA.Touch]\n\
                 SET $4EE=DATA.Touch\n\
                 PROC Handler=DATA.Width() RETURN\n\
                 PROC Main()\n\
                   DATA.Register=DATA.Width\n\
                   item.x=DATA.Width\n\
                   DATA.Touch(DATA.Width)\n\
                   [@DATA.Register]\n\
                   ASM\n lda DATA.Register\n lda #DATA.Width\n jsr DATA.Touch\nENDASM\n\
                 RETURN\n\
                 ENDMODULE\n",
            ),
            (
                "project/lib/data.act",
                "MODULE LIB.DATA\n\
                 PUBLIC CONST BYTE Width=4\n\
                 PUBLIC CONST CARD Base=$8410\n\
                 PUBLIC VOLATILE BYTE Register=$D400\n\
                 PUBLIC TYPE Pair=[BYTE x]\n\
                 PUBLIC BYTE ARRAY Table(4)\n\
                 PUBLIC PROC Touch(BYTE value) RETURN\n\
                 ENDMODULE\n",
            ),
        ]);
        let model = analyze_compilation(&compilation)
            .unwrap_or_else(|diagnostics| panic!("qualified analysis failed: {diagnostics:#?}"));
        let data = named_module(&model, "LIB.DATA");
        let register = data.public_symbol("Register").unwrap();
        assert!(model.symbols.symbols[register.0].is_volatile);
        let app_model = named_module(&model, "APP");
        let buffer = model
            .symbols
            .lookup_exact(app_model.scope, "buffer")
            .unwrap();
        assert_eq!(
            model.fixed_array_backing_addresses.get(&buffer),
            Some(&0x83F1)
        );

        let semir = ir::lower_compilation(&compilation, &model);
        assert_eq!(semir.modules.len(), 2);
        assert!(semir.modules.iter().all(|module| module.id.is_some()));
        assert!(semir.modules.iter().all(|module| module.path.is_some()));
        let text = ir::format_program(&semir);
        assert!(!text.contains("unresolved"), "{text}");
        let app = semir
            .modules
            .iter()
            .find(|module| {
                module
                    .path
                    .as_ref()
                    .is_some_and(|path| path.display_name() == "APP")
            })
            .unwrap();
        assert!(app.items.iter().any(|item| matches!(
            item,
            ir::SemItem::Declaration(ir::SemDeclaration {
                purpose: crate::semantic::ir::SemDeclarationPurpose::Storage,
                symbol,
                storage: ir::SemDeclarationStorage::Array {
                    fixed_address: Some(0x83F1),
                    ..
                },
                ..
            }) if symbol.id == buffer
        )));
        assert!(app.items.iter().any(|item| matches!(
            item,
            ir::SemItem::Routine(routine)
                if routine.body.iter().any(|stmt| matches!(
                    stmt,
                    ir::SemStmt::MachineBlock { resolved_symbols, .. }
                        if resolved_symbols.iter().any(|target|
                            target.symbol.id == register)
                ))
        )));
    }

    #[test]
    fn fixed_array_backing_addresses_reject_overflow_and_runtime_values() {
        let overflow = analyze_source_err(
            "CONST CARD Base=$FFFF BYTE ARRAY data(4)=Base+1 PROC Main() RETURN",
        );
        assert!(
            overflow
                .iter()
                .any(|diagnostic| diagnostic.message.contains(
                    "fixed array backing address for `data` is outside the 16-bit address space"
                )),
            "{overflow:?}"
        );

        let runtime = analyze_source_err(
            "CARD FUNC Address() RETURN($8000) BYTE ARRAY data(4)=Address() PROC Main() RETURN",
        );
        assert!(
            runtime.iter().any(|diagnostic| diagnostic.message.contains(
                "fixed array backing address for `data` must be a compile-time scalar expression"
            )),
            "{runtime:?}"
        );
    }

    #[test]
    fn qualified_lookup_distinguishes_private_missing_and_record_field_access() {
        let private = analyze_named_sources_err(&[
            (
                "project/main.act",
                "MODULE APP\nUSE LIB.DATA\nPROC Main() DATA.Secret=1 RETURN\nENDMODULE\n",
            ),
            (
                "project/lib/data.act",
                "MODULE LIB.DATA\nBYTE Secret\nENDMODULE\n",
            ),
        ]);
        assert!(private.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("module `LIB.DATA` member `Secret` is private")
        }));

        let missing = analyze_named_sources_err(&[
            (
                "project/main.act",
                "MODULE APP\nUSE LIB.DATA\nPROC Main() DATA.Missing=1 RETURN\nENDMODULE\n",
            ),
            ("project/lib/data.act", "MODULE LIB.DATA\nENDMODULE\n"),
        ]);
        assert!(missing.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("module `LIB.DATA` has no public member `Missing`")
        }));

        analyze_named_sources(&[
            (
                "project/main.act",
                "MODULE APP\n\
                 USE LIB.DATA\n\
                 TYPE Pair=[BYTE x]\n\
                 PROC Main() Pair DATA DATA.x=1 RETURN\n\
                 ENDMODULE\n",
            ),
            ("project/lib/data.act", "MODULE LIB.DATA\nENDMODULE\n"),
        ]);
    }

    #[test]
    fn qualified_types_and_initializer_targets_are_structured_in_the_ast() {
        let compilation = load_named_sources(&[
            (
                "project/main.act",
                "MODULE APP\n\
                 USE LIB.DATA\n\
                 DATA.Pair item\n\
                 CARD ARRAY refs=[@DATA.Table]\n\
                 ENDMODULE\n",
            ),
            (
                "project/lib/data.act",
                "MODULE LIB.DATA\nPUBLIC TYPE Pair=[BYTE x]\nPUBLIC BYTE Table\nENDMODULE\n",
            ),
        ]);
        let root = &compilation.root_module().program.modules[0];
        let Item::Declaration(Decl::Var(item)) = &root.items[0] else {
            panic!("expected item declaration");
        };
        let TypeBase::Named(name) = &item.ty.base else {
            panic!("expected named type");
        };
        assert_eq!(name.components, ["DATA", "Pair"]);
        let Item::Declaration(Decl::Var(refs)) = &root.items[1] else {
            panic!("expected refs declaration");
        };
        let ExprKind::InitializerList(elements) =
            &refs.entries[0].initializer.as_ref().unwrap().kind
        else {
            panic!("expected initializer list");
        };
        let InitializerElementKind::Address { target, .. } = &elements[0].kind else {
            panic!("expected address initializer");
        };
        assert_eq!(target.components, ["DATA", "Table"]);
    }

    #[test]
    fn included_declarations_belong_to_the_owning_module_interface() {
        let model = analyze_named_sources(&[
            ("project/main.act", "MODULE APP\nUSE LIB.DATA\nENDMODULE\n"),
            (
                "project/lib/data.act",
                "MODULE LIB.DATA\nINCLUDE \"fields.act\"\nENDMODULE\n",
            ),
            (
                "project/lib/fields.act",
                "BYTE Hidden\nPUBLIC BYTE Shared\n",
            ),
        ]);
        let data = named_module(&model, "LIB.DATA");
        assert!(data.public_symbol("Hidden").is_none());
        let shared = data.public_symbol("Shared").unwrap();
        assert_eq!(
            model.symbols.symbols[shared.0].defining_module,
            Some(data.id)
        );
    }

    #[test]
    fn collects_globals_defines_and_routines() {
        let model = analyze_source("DEFINE S=\"10\" BYTE X CARD ARRAY Buf(4) PROC Main() RETURN");
        let globals: Vec<_> = model
            .symbols
            .symbols_in_scope(model.symbols.global_scope())
            .map(|symbol| (&symbol.name, &symbol.class))
            .collect();

        assert!(globals.contains(&(&"S".to_string(), &SymbolClass::Define)));
        assert!(globals.contains(&(&"X".to_string(), &SymbolClass::Var)));
        assert!(globals.contains(&(&"Buf".to_string(), &SymbolClass::Array)));
        assert!(globals.contains(&(&"Main".to_string(), &SymbolClass::Proc)));
    }

    #[test]
    fn evaluates_typed_global_const_expressions_in_source_order() {
        let model = analyze_source(
            "CONST Width=40, Height=Width+2*4 CONST Page=CARD(Width) LSH 8 PROC Main() BYTE x x=Height RETURN",
        );
        let global = model.symbols.global_scope();

        let width = model.symbols.lookup(global, "Width").expect("Width CONST");
        let height = model
            .symbols
            .lookup(global, "Height")
            .expect("Height CONST");
        let page = model.symbols.lookup(global, "Page").expect("Page CONST");

        assert_eq!(model.symbols.symbols[width.0].class, SymbolClass::Const);
        assert_eq!(
            model.constants[&width],
            ConstValue {
                ty: ScalarType::Byte,
                bits: 40,
            }
        );
        assert_eq!(
            model.constants[&height],
            ConstValue {
                ty: ScalarType::Int,
                bits: 48,
            }
        );
        assert_eq!(
            model.constants[&page],
            ConstValue {
                ty: ScalarType::Card,
                bits: 0x2800,
            }
        );
    }

    #[test]
    fn constant_integer_arithmetic_uses_cartridge_types_and_explicit_truncation() {
        let model = analyze_source(
            "CONST SmallProduct=2*3, Product=20*20, WideSum=250+10, \
             Difference=1-2, FittingSum=250+5, ExplicitSum=BYTE(250+10), \
             ExplicitDifference=BYTE(1-2) \
             CONST BYTE TruncatedProduct=20*20, TruncatedSum=250+10, TruncatedDifference=1-2 \
             PROC Main() RETURN",
        );
        let global = model.symbols.global_scope();
        let value = |name: &str| {
            let symbol = model.symbols.lookup(global, name).expect("CONST symbol");
            model.constants[&symbol]
        };

        assert_eq!(
            value("SmallProduct"),
            ConstValue {
                ty: ScalarType::Int,
                bits: 6,
            }
        );
        assert_eq!(
            value("Product"),
            ConstValue {
                ty: ScalarType::Int,
                bits: 400,
            }
        );
        assert_eq!(
            value("WideSum"),
            ConstValue {
                ty: ScalarType::Int,
                bits: 260,
            }
        );
        assert_eq!(
            value("Difference"),
            ConstValue {
                ty: ScalarType::Int,
                bits: u64::from(u16::MAX),
            }
        );
        assert_eq!(
            value("FittingSum"),
            ConstValue {
                ty: ScalarType::Byte,
                bits: 255,
            }
        );
        assert_eq!(
            value("ExplicitSum"),
            ConstValue {
                ty: ScalarType::Byte,
                bits: 4,
            }
        );
        assert_eq!(
            value("ExplicitDifference"),
            ConstValue {
                ty: ScalarType::Byte,
                bits: u64::from(u8::MAX),
            }
        );
        assert_eq!(
            value("TruncatedProduct"),
            ConstValue {
                ty: ScalarType::Byte,
                bits: 144,
            }
        );
        assert_eq!(
            value("TruncatedSum"),
            ConstValue {
                ty: ScalarType::Byte,
                bits: 4,
            }
        );
        assert_eq!(
            value("TruncatedDifference"),
            ConstValue {
                ty: ScalarType::Byte,
                bits: u64::from(u8::MAX),
            }
        );
    }

    #[test]
    fn declared_const_type_casts_every_entry() {
        let model = analyze_source(
            "CONST BYTE Mask=$1FF, Copy=Mask CONST CHAR Letter='A CONST CARD Screen=$4000 CONST INT Negative=-300 CONST Inferred=$1234 PROC Main() RETURN",
        );
        let global = model.symbols.global_scope();

        let constant = |name: &str| {
            let symbol = model.symbols.lookup(global, name).expect("declared CONST");
            model.constants[&symbol]
        };

        assert_eq!(
            constant("Mask"),
            ConstValue {
                ty: ScalarType::Byte,
                bits: 0x00FF,
            }
        );
        assert_eq!(constant("Copy"), constant("Mask"));
        assert_eq!(
            constant("Letter"),
            ConstValue {
                ty: ScalarType::Char,
                bits: b'A'.into(),
            }
        );
        assert_eq!(
            constant("Screen"),
            ConstValue {
                ty: ScalarType::Card,
                bits: 0x4000,
            }
        );
        assert_eq!(
            constant("Negative"),
            ConstValue {
                ty: ScalarType::Int,
                bits: u64::from((-300i16) as u16),
            }
        );
        assert_eq!(constant("Inferred").ty, ScalarType::Card);
    }

    #[test]
    fn records_volatile_storage_facts_for_globals_arrays_and_locals() {
        let model = analyze_source(
            "VOLATILE BYTE WSYNC=$D40A, VCOUNT=$D40B BYTE Alias=WSYNC VOLATILE BYTE ARRAY Pokey(16)=$D200 PROC Main() VOLATILE CARD Clock=$0012 RETURN",
        );
        let global = model.symbols.global_scope();
        for name in ["WSYNC", "VCOUNT", "Alias", "Pokey"] {
            let symbol = model.symbols.lookup(global, name).expect("volatile global");
            assert!(model.symbols.symbols[symbol.0].is_volatile, "{name}");
        }

        let local = model.routine_scopes[0].scope;
        let clock = model
            .symbols
            .lookup(local, "Clock")
            .expect("volatile local");
        assert!(model.symbols.symbols[clock.0].is_volatile);
    }

    #[test]
    fn diagnoses_unsupported_volatile_declaration_contexts() {
        let parameter = analyze_source_err("PROC P(VOLATILE BYTE value) RETURN");
        assert!(parameter.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("VOLATILE parameters are not supported")
        }));

        let pointer = analyze_source_err("VOLATILE BYTE POINTER p PROC Main() RETURN");
        assert!(pointer.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("VOLATILE pointer declarations are ambiguous")
        }));

        let field = analyze_source_err("TYPE Pair=[VOLATILE BYTE value] PROC Main() RETURN");
        assert!(field.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("VOLATILE record fields are not supported")
        }));
    }

    #[test]
    fn local_const_shadows_global_const_and_keeps_no_storage_class() {
        let model = analyze_source(
            "CONST Value=1 PROC Main() CONST Value=2, Twice=Value*2 BYTE x x=Twice RETURN",
        );
        let local = model.routine_scopes[0].scope;
        let value = model.symbols.lookup(local, "Value").expect("local Value");
        let twice = model.symbols.lookup(local, "Twice").expect("local Twice");

        assert_eq!(model.symbols.symbols[value.0].scope, local);
        assert_eq!(model.symbols.symbols[value.0].class, SymbolClass::Const);
        assert_eq!(model.constants[&value].bits, 2);
        assert_eq!(model.constants[&twice].bits, 4);
        assert!(!model.array_symbols.contains(&value));
    }

    #[test]
    fn rejects_forward_and_runtime_const_dependencies() {
        let forward = analyze_source_err("CONST A=B, B=1");
        assert!(
            forward
                .iter()
                .any(|diagnostic| diagnostic.message.contains("undefined symbol `B`"))
        );

        let runtime = analyze_source_err("BYTE x CONST Bad=x+1");
        assert!(runtime.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("CONST expression depends on a runtime value")
        }));
    }

    #[test]
    fn rejects_const_division_by_zero_and_mutation() {
        let division = analyze_source_err("CONST Bad=10/0");
        assert!(
            division
                .iter()
                .any(|diagnostic| diagnostic.message.contains("division by zero"))
        );

        let assignment = analyze_source_err("CONST Value=1 PROC Main() Value=2 RETURN");
        assert!(
            assignment
                .iter()
                .any(|diagnostic| diagnostic.message.contains("invalid assignment target"))
        );
    }

    #[test]
    fn creates_routine_scope_for_params_and_locals() {
        let model = analyze_source("PROC Copy(BYTE POINTER dest, src, CARD size) BYTE tmp RETURN");
        let routine_scope = model
            .symbols
            .scopes
            .iter()
            .position(|scope| scope.kind == ScopeKind::Routine)
            .map(ScopeId)
            .expect("routine scope");
        let locals: Vec<_> = model
            .symbols
            .symbols_in_scope(routine_scope)
            .map(|symbol| (&symbol.name, &symbol.class))
            .collect();

        assert!(locals.contains(&(&"dest".to_string(), &SymbolClass::Param)));
        assert!(locals.contains(&(&"src".to_string(), &SymbolClass::Param)));
        assert!(locals.contains(&(&"size".to_string(), &SymbolClass::Param)));
        assert!(locals.contains(&(&"tmp".to_string(), &SymbolClass::Var)));
        assert_eq!(model.routine_scopes[0].name, "Copy");
        assert_eq!(model.routine_scopes[0].scope, routine_scope);
    }

    #[test]
    fn compatibility_profile_rejects_lexical_blocks() {
        let diagnostics =
            analyze_source_err("PROC Main()\nBEGIN\nBYTE value\nvalue=1\nEND\nRETURN\n");
        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("lexical blocks require the modern profile")
        }));
    }

    #[test]
    fn modern_lexical_blocks_create_child_scopes_and_distinct_shadow_symbols() {
        let model = analyze_modern_source(
            "BYTE value\n\
             PROC Main(BYTE param)\n\
             BYTE value\n\
             BEGIN\n\
               CARD value\n\
               BYTE param, Print\n\
               value=1000\n\
               BEGIN\n\
                 BYTE value\n\
                 value=2\n\
               END\n\
             END\n\
             value=1\n\
             RETURN\n",
        );

        let routine = &model.routine_scopes[0];
        assert_eq!(model.lexical_blocks.len(), 2);
        let outer = &model.lexical_blocks[0];
        let inner = &model.lexical_blocks[1];
        assert_eq!(outer.parent, routine.scope);
        assert_eq!(inner.parent, outer.scope);
        assert_eq!(outer.depth, 1);
        assert_eq!(inner.depth, 2);
        assert_eq!(
            model.symbols.scopes[outer.scope.0].kind,
            ScopeKind::LexicalBlock
        );

        let routine_value = model.symbols.lookup_exact(routine.scope, "value").unwrap();
        let outer_value = model.symbols.lookup_exact(outer.scope, "value").unwrap();
        let inner_value = model.symbols.lookup_exact(inner.scope, "value").unwrap();
        assert_ne!(routine_value, outer_value);
        assert_ne!(outer_value, inner_value);
        assert_eq!(
            model.symbols.lookup(inner.scope, "value"),
            Some(inner_value)
        );
        assert_eq!(
            model.symbols.lookup(outer.scope, "value"),
            Some(outer_value)
        );
        assert_eq!(
            model.symbols.lookup(routine.scope, "value"),
            Some(routine_value)
        );
        assert_ne!(
            model.symbols.symbols[outer_value.0].canonical_qualified_key,
            model.symbols.symbols[inner_value.0].canonical_qualified_key
        );

        let block_param = model.symbols.lookup_exact(outer.scope, "param").unwrap();
        let routine_param = model.symbols.lookup_exact(routine.scope, "param").unwrap();
        assert_ne!(block_param, routine_param);
        assert_eq!(
            model
                .symbols
                .resolve_action_name(outer.scope, "Print")
                .unwrap()
                .stage,
            LookupStage::Local
        );
    }

    #[test]
    fn sibling_lexical_blocks_may_reuse_names_but_completed_names_do_not_leak() {
        let model = analyze_modern_source(
            "PROC Main()\n\
             BEGIN\nBYTE item\nitem=1\nEND\n\
             BEGIN\nCARD item\nitem=2\nEND\n\
             RETURN\n",
        );
        let first = &model.lexical_blocks[0];
        let second = &model.lexical_blocks[1];
        assert_eq!(first.parent, second.parent);
        assert_ne!(
            model.symbols.lookup_exact(first.scope, "item"),
            model.symbols.lookup_exact(second.scope, "item")
        );

        let diagnostics = analyze_modern_source_err(
            "PROC Main()\nBEGIN\nBYTE hidden\nhidden=1\nEND\nhidden=2\nRETURN\n",
        );
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("undefined symbol `hidden`"))
        );
    }

    #[test]
    fn lexical_block_duplicates_remain_case_insensitive() {
        let diagnostics =
            analyze_modern_source_err("PROC Main()\nBEGIN\nBYTE Value\nCARD value\nEND\nRETURN\n");
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("duplicate symbol `value`"))
        );
    }

    #[test]
    fn shadowed_block_record_types_have_distinct_identities() {
        let model = analyze_modern_source(
            "PROC Main()\n\
             BEGIN\n\
               TYPE Pair=[BYTE field]\n\
               Pair outer\n\
               BEGIN\n\
                 TYPE Pair=[CARD field]\n\
                 Pair inner\n\
               END\n\
             END\n\
             RETURN\n",
        );
        let outer = &model.lexical_blocks[0];
        let inner = &model.lexical_blocks[1];
        let outer_type = model.symbols.lookup_exact(outer.scope, "Pair").unwrap();
        let inner_type = model.symbols.lookup_exact(inner.scope, "Pair").unwrap();
        assert_ne!(outer_type, inner_type);
        assert_ne!(
            model.symbols.symbols[outer_type.0].qualified_name,
            model.symbols.symbols[inner_type.0].qualified_name
        );
        assert_ne!(model.fields[0].owner, model.fields[1].owner);
        assert_ne!(model.fields[0].ty, model.fields[1].ty);
    }

    #[test]
    fn shadowed_block_record_values_cannot_cross_pointer_type_boundaries() {
        let diagnostics = analyze_modern_source_err(
            "PROC Main()\n\
             BEGIN\n\
               TYPE Pair=[BYTE field]\n\
               Pair POINTER outerPointer\n\
               BEGIN\n\
                 TYPE Pair=[CARD field]\n\
                 Pair inner\n\
                 outerPointer=inner\n\
               END\n\
             END\n\
             RETURN\n",
        );
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("cannot assign")),
            "{diagnostics:#?}"
        );
    }

    #[test]
    fn lexical_blocks_preserve_return_and_exit_context() {
        analyze_modern_source("BYTE FUNC F()\nBEGIN\nRETURN(1)\nEND\n");
        analyze_modern_source("PROC Main()\nWHILE 1 DO\nBEGIN\nEXIT\nEND\nOD\nRETURN\n");
        let diagnostics = analyze_modern_source_err("PROC Main()\nBEGIN\nEXIT\nEND\nRETURN\n");
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("EXIT outside loop"))
        );
    }

    #[test]
    fn named_module_lookup_reaches_aliases_through_lexical_scopes() {
        let compilation = load_named_sources(&[
            (
                "project/dep.act",
                "MODULE DEP\nPUBLIC BYTE value\nENDMODULE\n",
            ),
            (
                "project/main.act",
                "MODULE MAIN\n\
                 USE DEP AS D\n\
                 PROC Main()\n\
                 BYTE result\n\
                 BEGIN\n\
                   BYTE value\n\
                   result=D.value\n\
                 END\n\
                 RETURN\n\
                 ENDMODULE\n",
            ),
        ]);
        let model = analyze_compilation_with_options(&compilation, SemanticOptions::modern())
            .expect("modern named-module lexical scope");
        let block = &model.lexical_blocks[0];
        let value = model.symbols.lookup_exact(block.scope, "value").unwrap();
        assert_eq!(model.symbols.symbols[value.0].defining_module, block.module);
        assert!(
            model.symbols.symbols[value.0]
                .canonical_qualified_key
                .contains("::block0::value")
        );
    }

    #[test]
    fn routine_define_before_local_keeps_following_body_in_routine_scope() {
        let model = analyze_source(
            "BYTE ARRAY c_t_sp(25)=[0 0] \
             PROC Throw(BYTE index) \
             DEFINE TXS=\"$9A\" \
             BYTE sp=$A2 \
             IF index>=25 OR sp+2>c_t_sp(index) THEN [] FI \
             RETURN",
        );
        let routine_scope = model.routine_scopes[0].scope;
        let locals: Vec<_> = model
            .symbols
            .symbols_in_scope(routine_scope)
            .map(|symbol| (&symbol.name, &symbol.class))
            .collect();

        assert!(locals.contains(&(&"index".to_string(), &SymbolClass::Param)));
        assert!(locals.contains(&(&"sp".to_string(), &SymbolClass::Var)));
    }

    #[test]
    fn rejects_duplicate_symbols_in_same_scope_case_insensitively() {
        let err = analyze_source_err("BYTE X BYTE x");
        assert!(err[0].message.contains("duplicate symbol"));
    }

    #[test]
    fn validates_named_types() {
        let model = analyze_source("TYPE Pair=[BYTE left, right] Pair value");
        let global = model.symbols.global_scope();
        let pair = model.symbols.lookup(global, "Pair").expect("Pair type");
        let value = model.symbols.lookup(global, "value").expect("value symbol");

        assert_eq!(model.symbols.symbols[pair.0].class, SymbolClass::Type);
        assert_eq!(
            model.symbols.symbols[value.0].ty,
            Some(ValueType {
                base: ValueTypeBase::Named(model.symbols.symbols[pair.0].aggregate_identity(pair)),
                pointer: false,
            })
        );
    }

    #[test]
    fn historical_real_name_is_an_ordinary_six_byte_record_type() {
        let model = analyze_source(
            "TYPE REAL=[CARD r1,r2,r3] REAL value PROC Main() value.r2=$1234 RETURN",
        );
        let global = model.symbols.global_scope();
        let real = model.symbols.lookup(global, "REAL").expect("REAL type");
        let value = model.symbols.lookup(global, "value").expect("REAL value");

        assert_eq!(model.symbols.symbols[real.0].class, SymbolClass::Type);
        assert_eq!(
            model
                .layout
                .record_for_owner(real)
                .map(|layout| layout.size),
            Some(6)
        );
        assert_eq!(
            model.symbols.symbols[value.0].ty,
            Some(ValueType {
                base: ValueTypeBase::Named(model.symbols.symbols[real.0].aggregate_identity(real)),
                pointer: false,
            })
        );
        assert_eq!(
            model
                .fields
                .iter()
                .filter(|field| field.owner == real)
                .map(|field| (field.name.as_str(), field.offset))
                .collect::<Vec<_>>(),
            vec![("r1", 0), ("r2", 2), ("r3", 4)]
        );
    }

    #[test]
    fn modern_profile_seeds_native_real_without_reserving_the_name() {
        let model = analyze_modern_source("REAL value REAL POINTER ptr PROC Main() RETURN");
        let global = model.symbols.global_scope();
        let builtin = model.symbols.lookup(global, "REAL").expect("REAL builtin");
        let value = model.symbols.lookup(global, "value").expect("REAL value");
        let pointer = model.symbols.lookup(global, "ptr").expect("REAL pointer");

        assert_eq!(model.symbols.symbols[builtin.0].class, SymbolClass::Type);
        assert_eq!(model.symbols.symbols[builtin.0].ty, Some(ValueType::real()));
        assert_eq!(model.symbols.symbols[value.0].ty, Some(ValueType::real()));
        assert_eq!(
            model.symbols.symbols[pointer.0].ty,
            Some(ValueType::pointer_to(ValueType::real()))
        );
        assert_eq!(ValueType::real().value_width_bytes(), Some(6));
    }

    #[test]
    fn native_real_is_not_available_in_the_compatibility_semantic_profile() {
        let err = analyze_source_err("REAL value PROC Main() RETURN");
        assert!(
            err.iter()
                .any(|diagnostic| diagnostic.message.contains("unknown type `REAL`"))
        );

        let err = analyze_source_err("BYTE value PROC Main() value=1.25 RETURN");
        assert!(err.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("native REAL requires the modern profile")
        }));
    }

    #[test]
    fn source_real_type_shadows_the_modern_builtin() {
        let model = analyze_modern_source(
            "TYPE REAL=[CARD r1,r2,r3] REAL value PROC Main() value.r2=$1234 RETURN",
        );
        let global = model.symbols.global_scope();
        let real = model.symbols.lookup(global, "REAL").expect("source REAL");
        let value = model.symbols.lookup(global, "value").expect("REAL value");

        assert_eq!(model.symbols.symbols[real.0].scope, global);
        assert_eq!(
            model.symbols.symbols[value.0].ty,
            Some(ValueType {
                base: ValueTypeBase::Named(model.symbols.symbols[real.0].aggregate_identity(real)),
                pointer: false,
            })
        );
        assert_eq!(
            model
                .layout
                .record_for_owner(real)
                .map(|layout| layout.size),
            Some(6)
        );
    }

    #[test]
    fn semir_records_exact_real_literals_and_integer_promotions() {
        let (program, model) =
            analyze_modern_program_source("REAL value PROC Main() value=1.25+2 RETURN");
        let semir = ir::lower_program(&program, &model);
        let main = semir.modules[0]
            .items
            .iter()
            .find_map(|item| match item {
                ir::SemItem::Routine(routine) if routine.symbol.name == "Main" => Some(routine),
                _ => None,
            })
            .expect("Main");
        let ir::SemStmt::Assign { target, value, .. } = &main.body[0] else {
            panic!("expected REAL assignment");
        };
        assert_eq!(target.ty, ValueType::real());
        assert_eq!(value.ty, ValueType::real());
        let ir::SemExprKind::Binary { left, right, .. } = &value.kind else {
            panic!("expected REAL binary expression");
        };
        let ir::SemExprKind::Literal(ir::SemLiteral::Real { source, value }) = &left.kind else {
            panic!("expected exact REAL literal");
        };
        assert_eq!(source.text, "1.25");
        assert_eq!(value.to_bytes(), [0x40, 0x01, 0x25, 0, 0, 0]);
        let ir::SemExprKind::Cast { ty, expr } = &right.kind else {
            panic!("expected explicit integer-to-REAL conversion");
        };
        assert_eq!(*ty, ValueType::real());
        assert_eq!(expr.ty, ValueType::fund(FundType::Byte));
    }

    #[test]
    fn real_comparisons_promote_integer_operands_and_produce_byte() {
        let (program, model) = analyze_modern_program_source(
            "REAL value BYTE result PROC Main() result=value<2 RETURN",
        );
        let semir = ir::lower_program(&program, &model);
        let main = semir.modules[0]
            .items
            .iter()
            .find_map(|item| match item {
                ir::SemItem::Routine(routine) if routine.symbol.name == "Main" => Some(routine),
                _ => None,
            })
            .expect("Main");
        let ir::SemStmt::Assign { value, .. } = &main.body[0] else {
            panic!("expected comparison assignment");
        };
        assert_eq!(value.ty, ValueType::fund(FundType::Byte));
        let ir::SemExprKind::Binary { left, right, .. } = &value.kind else {
            panic!("expected comparison");
        };
        assert_eq!(left.ty, ValueType::real());
        assert_eq!(right.ty, ValueType::real());
        assert!(matches!(right.kind, ir::SemExprKind::Cast { .. }));
    }

    #[test]
    fn scalar_comparisons_widen_negative_literals_before_negation() {
        let (program, model) = analyze_modern_program_source(
            "INT value BYTE result PROC Main() result=value>=-64 RETURN",
        );
        let semir = ir::lower_program(&program, &model);
        let main = semir.modules[0]
            .items
            .iter()
            .find_map(|item| match item {
                ir::SemItem::Routine(routine) if routine.symbol.name == "Main" => Some(routine),
                _ => None,
            })
            .expect("Main");
        let ir::SemStmt::Assign { value, .. } = &main.body[0] else {
            panic!("expected comparison assignment");
        };
        let ir::SemExprKind::Binary { left, right, .. } = &value.kind else {
            panic!("expected comparison");
        };
        let int = ValueType::fund(FundType::Int);
        assert_eq!(left.ty, int);
        assert_eq!(right.ty, int);
        let ir::SemExprKind::Unary {
            op: UnaryOp::Neg,
            expr,
        } = &right.kind
        else {
            panic!("expected widened unary negation");
        };
        assert_eq!(expr.ty, int);
        assert!(matches!(expr.kind, ir::SemExprKind::Cast { .. }));
    }

    #[test]
    fn native_real_rejects_deferred_or_invalid_semantic_forms() {
        let invalid_operator =
            analyze_modern_source_err("REAL value PROC Main() value=value MOD 2 RETURN");
        assert!(invalid_operator.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("operator MOD is not supported for REAL")
        }));

        let narrowing =
            analyze_modern_source_err("REAL value BYTE result PROC Main() result=value RETURN");
        assert!(narrowing.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("REAL requires an explicit conversion")
        }));

        let non_integral =
            analyze_modern_source_err("INT result PROC Main() result=INT(1.5) RETURN");
        assert!(non_integral.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("non-integral REAL constant cannot be converted to INT")
        }));

        let overflow =
            analyze_modern_source_err("BYTE result PROC Main() result=BYTE(256.0) RETURN");
        assert!(overflow.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("REAL constant overflows BYTE conversion")
        }));

        let parameter = analyze_modern_source_err("PROC Consume(REAL value) RETURN");
        assert!(parameter.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("by-value REAL parameters are not supported")
        }));

        let exponent = analyze_modern_source_err("REAL value PROC Main() value=1E100 RETURN");
        assert!(exponent.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("exponent may contain at most two digits")
        }));

        analyze_modern_source(
            "TYPE Sample=[BYTE tag REAL value] REAL ARRAY values(2) REAL POINTER real_ptr \
             Sample box PROC Main() real_ptr=values real_ptr^=box.value RETURN",
        );
    }

    #[test]
    fn action_lookup_reports_global_stage() {
        let model = analyze_source("BYTE value");
        let resolved = model
            .symbols
            .resolve_action_name(model.symbols.global_scope(), "value")
            .expect("value symbol");

        assert_eq!(resolved.stage, LookupStage::Global);
        assert_eq!(model.symbols.symbols[resolved.id.0].name, "value");
    }

    #[test]
    fn action_lookup_finds_resident_builtin_after_global_scope() {
        let model = analyze_source("PROC Main() RETURN");
        let resolved = model
            .symbols
            .resolve_action_name(model.symbols.global_scope(), "Print")
            .expect("Print builtin");

        assert_eq!(resolved.stage, LookupStage::Builtin);
        assert_eq!(
            model.symbols.symbols[resolved.id.0].class,
            SymbolClass::BuiltinProc
        );
    }

    #[test]
    fn action_lookup_global_shadows_resident_builtin() {
        let model = analyze_source("PROC Print() RETURN PROC Main() RETURN");
        let resolved = model
            .symbols
            .resolve_action_name(model.symbols.global_scope(), "Print")
            .expect("Print global");

        assert_eq!(resolved.stage, LookupStage::Global);
        assert_eq!(
            model.symbols.symbols[resolved.id.0].class,
            SymbolClass::Proc
        );
    }

    #[test]
    fn action_lookup_local_scope_shadows_global_and_builtin() {
        let model = analyze_source("BYTE Print PROC Main() BYTE Print RETURN");
        let routine_scope = model.routine_scopes[0].scope;
        let resolved = model
            .symbols
            .resolve_action_name(routine_scope, "Print")
            .expect("local Print");

        assert_eq!(resolved.stage, LookupStage::Local);
        assert_eq!(model.symbols.symbols[resolved.id.0].scope, routine_scope);
        assert_eq!(model.symbols.symbols[resolved.id.0].class, SymbolClass::Var);
    }

    #[test]
    fn local_variable_shadows_global_variable() {
        let model = analyze_source("BYTE x PROC Main() BYTE x x=1 RETURN");
        let routine_scope = model.routine_scopes[0].scope;
        let resolved = model
            .symbols
            .resolve_action_name(routine_scope, "x")
            .expect("local x");

        assert_eq!(resolved.stage, LookupStage::Local);
        assert_eq!(model.symbols.symbols[resolved.id.0].scope, routine_scope);
        assert_eq!(model.symbols.symbols[resolved.id.0].class, SymbolClass::Var);
    }

    #[test]
    fn parameter_shadows_global_variable() {
        let model = analyze_source("BYTE x PROC Main(BYTE x) x=1 RETURN");
        let routine_scope = model.routine_scopes[0].scope;
        let resolved = model
            .symbols
            .resolve_action_name(routine_scope, "x")
            .expect("parameter x");

        assert_eq!(resolved.stage, LookupStage::Local);
        assert_eq!(model.symbols.symbols[resolved.id.0].scope, routine_scope);
        assert_eq!(
            model.symbols.symbols[resolved.id.0].class,
            SymbolClass::Param
        );
    }

    #[test]
    fn global_variable_shadows_predefined_variable() {
        let model = analyze_source("BYTE color PROC Main() color=1 RETURN");
        let resolved = model
            .symbols
            .resolve_action_name(model.symbols.global_scope(), "color")
            .expect("global color");

        assert_eq!(resolved.stage, LookupStage::Global);
        assert_eq!(
            model.symbols.symbols[resolved.id.0].scope,
            model.symbols.global_scope()
        );
        assert_eq!(model.symbols.symbols[resolved.id.0].class, SymbolClass::Var);
    }

    #[test]
    fn local_variable_shadows_predefined_variable() {
        let model = analyze_source("PROC Main() BYTE color color=1 RETURN");
        let routine_scope = model.routine_scopes[0].scope;
        let resolved = model
            .symbols
            .resolve_action_name(routine_scope, "color")
            .expect("local color");

        assert_eq!(resolved.stage, LookupStage::Local);
        assert_eq!(model.symbols.symbols[resolved.id.0].scope, routine_scope);
        assert_eq!(model.symbols.symbols[resolved.id.0].class, SymbolClass::Var);
    }

    #[test]
    fn global_variable_and_proc_share_one_namespace() {
        let err = analyze_source_err("BYTE x PROC x() RETURN");
        assert!(
            err.iter()
                .any(|diagnostic| diagnostic.message.contains("duplicate symbol `x`"))
        );
    }

    #[test]
    fn global_proc_and_variable_share_one_namespace() {
        let err = analyze_source_err("PROC x() RETURN BYTE x");
        assert!(
            err.iter()
                .any(|diagnostic| diagnostic.message.contains("duplicate symbol `x`"))
        );
    }

    #[test]
    fn routine_parameter_and_local_share_one_namespace() {
        let err = analyze_source_err("PROC Main(BYTE x) BYTE x RETURN");
        assert!(
            err.iter()
                .any(|diagnostic| diagnostic.message.contains("duplicate symbol `x`"))
        );
    }

    #[test]
    fn global_type_and_variable_share_one_namespace() {
        let err = analyze_source_err("TYPE x=[BYTE a] BYTE x");
        assert!(
            err.iter()
                .any(|diagnostic| diagnostic.message.contains("duplicate symbol `x`"))
        );
    }

    #[test]
    fn global_define_and_variable_share_one_namespace() {
        let err = analyze_source_err("DEFINE x=\"1\" BYTE x");
        assert!(
            err.iter()
                .any(|diagnostic| diagnostic.message.contains("duplicate symbol `x`"))
        );
    }

    #[test]
    fn accepts_numeric_initializer_list_surface() {
        analyze_source("BYTE ARRAY data(6)=[1 -2 'A TRUE FALSE NIL]");
    }

    #[test]
    fn accepts_symbolic_static_initializer_elements() {
        analyze_source("BYTE ARRAY dlist(3)=[$41 <dlist >dlist] PROC Main() RETURN");
    }

    #[test]
    fn rejects_symbolic_initializer_with_wrong_element_width() {
        let err = analyze_source_err("CARD ARRAY words(1)=[<words]");
        assert!(err.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("requires a 1-byte array element")
        }));
    }

    #[test]
    fn rejects_unknown_raw_initializer_name_instead_of_zero_filling() {
        let err = analyze_source_err("BYTE ARRAY data(1)=[missing]");
        assert!(
            err.iter()
                .any(|diagnostic| { diagnostic.message.contains("undefined symbol `missing`") })
        );
    }

    #[test]
    fn semir_resolves_self_and_forward_static_initializer_targets() {
        let (program, model) = analyze_program_source(
            "BYTE ARRAY dlist(3)=[$41 <dlist >later] BYTE ARRAY later(1)=[0]",
        );
        let ir = ir::lower_program(&program, &model);
        let declarations = ir.modules[0].items.iter().filter_map(|item| match item {
            ir::SemItem::Declaration(declaration) => Some(declaration),
            _ => None,
        });
        let mut declarations = declarations.collect::<Vec<_>>();
        let later = declarations.pop().expect("later declaration");
        let dlist = declarations.pop().expect("dlist declaration");
        let ir::SemExprKind::InitializerList(elements) =
            &dlist.initializer.as_ref().expect("initializer").kind
        else {
            panic!("expected initializer list");
        };

        assert!(matches!(
            &elements[1].kind,
            ir::SemInitializerElementKind::Address {
                selector: Some(AddressByteSelector::Low),
                target,
                addend: 0
            } if target.id == dlist.symbol.id
        ));
        assert!(matches!(
            &elements[2].kind,
            ir::SemInitializerElementKind::Address {
                selector: Some(AddressByteSelector::High),
                target,
                addend: 0
            } if target.id == later.symbol.id
        ));
    }

    #[test]
    fn local_variable_can_shadow_global_proc() {
        let model = analyze_source("PROC x() RETURN PROC Main() BYTE x x=1 RETURN");
        let routine_scope = model.routine_scopes[1].scope;
        let resolved = model
            .symbols
            .resolve_action_name(routine_scope, "x")
            .expect("local x");

        assert_eq!(resolved.stage, LookupStage::Local);
        assert_eq!(model.symbols.symbols[resolved.id.0].scope, routine_scope);
        assert_eq!(model.symbols.symbols[resolved.id.0].class, SymbolClass::Var);
    }

    #[test]
    fn shadowing_variable_call_does_not_fall_through_to_global_proc() {
        let err = analyze_source_err("PROC x() RETURN PROC Main() BYTE x x() RETURN");
        assert!(
            err.iter()
                .any(|diagnostic| diagnostic.message.contains("`x` is not callable"))
        );
    }

    #[test]
    fn action_lookup_routine_scope_falls_back_to_global_then_builtin() {
        let model = analyze_source("BYTE global PROC Main() RETURN");
        let routine_scope = model.routine_scopes[0].scope;
        let global = model
            .symbols
            .resolve_action_name(routine_scope, "global")
            .expect("global from routine");
        let builtin = model
            .symbols
            .resolve_action_name(routine_scope, "Print")
            .expect("builtin from routine");

        assert_eq!(global.stage, LookupStage::Global);
        assert_eq!(builtin.stage, LookupStage::Builtin);
    }

    #[test]
    fn action_lookup_does_not_see_other_routine_locals() {
        let model = analyze_source("PROC One() BYTE hidden RETURN PROC Two() RETURN");
        let one_scope = model.routine_scopes[0].scope;
        let two_scope = model.routine_scopes[1].scope;

        assert_eq!(
            model
                .symbols
                .resolve_action_name(one_scope, "hidden")
                .map(|r| r.stage),
            Some(LookupStage::Local)
        );
        assert!(
            model
                .symbols
                .resolve_action_name(two_scope, "hidden")
                .is_none()
        );
    }

    #[test]
    fn rejects_forward_routine_call() {
        let err = analyze_source_err("PROC First() Second() RETURN PROC Second() RETURN");
        assert!(
            err.iter()
                .any(|diagnostic| diagnostic.message.contains("undefined symbol `Second`"))
        );
    }

    #[test]
    fn accepts_backward_routine_call() {
        analyze_source("PROC Second() RETURN PROC First() Second() RETURN");
    }

    #[test]
    fn rejects_forward_global_variable_use() {
        let err = analyze_source_err("PROC Main() x=1 RETURN BYTE x");
        assert!(
            err.iter()
                .any(|diagnostic| diagnostic.message.contains("undefined symbol `x`"))
        );
    }

    #[test]
    fn rejects_forward_type_use() {
        let err = analyze_source_err("PROC Main() Pair p RETURN TYPE Pair=[BYTE x]");
        assert!(
            err.iter()
                .any(|diagnostic| diagnostic.message.contains("unknown type `Pair`"))
        );
    }

    #[test]
    fn accepts_builtin_use_before_user_declarations() {
        analyze_source("PROC Main() PrintE(\"READY\") RETURN BYTE PrintEValue");
    }

    #[test]
    fn accepts_resident_break_builtin() {
        analyze_source("PROC Main() Break() RETURN");
    }

    #[test]
    fn accepts_resident_error_builtin_with_runtime_disk_arity() {
        analyze_source("PROC Main() Error(71) Error(71,0,71) RETURN");
    }

    #[test]
    fn builtin_signatures_are_available_for_argument_typing() {
        let model =
            analyze_source("PROC Main() PrintE(\"READY\") Position(10,2) Zero($4000,16) RETURN");
        let string = ValueType::pointer_to(fund_value(FundType::Char));

        let print_e = model
            .routine_signatures
            .get(&normalize_name("PrintE"))
            .expect("PrintE signature");
        assert_eq!(print_e.kind, RoutineKind::Proc);
        assert_eq!(print_e.params, vec![string.clone()]);
        assert_eq!(print_e.return_type, None);
        assert_eq!(print_e.source, SemanticCallableSource::Resident);

        let position = model
            .routine_signatures
            .get(&normalize_name("Position"))
            .expect("Position signature");
        assert_eq!(position.kind, RoutineKind::Proc);
        assert_eq!(
            position.params,
            vec![fund_value(FundType::Card), fund_value(FundType::Byte)]
        );
        assert_eq!(position.return_type, None);
        assert_eq!(position.source, SemanticCallableSource::Resident);

        let print_f = model
            .routine_signatures
            .get(&normalize_name("PrintF"))
            .expect("PrintF signature");
        assert_eq!(print_f.kind, RoutineKind::Proc);
        assert_eq!(
            print_f.params,
            vec![
                string,
                fund_value(FundType::Card),
                fund_value(FundType::Card),
                fund_value(FundType::Card),
                fund_value(FundType::Card),
                fund_value(FundType::Card),
            ]
        );
        assert_eq!(print_f.variadic, None);
        assert_eq!(print_f.return_type, None);
        assert_eq!(print_f.source, SemanticCallableSource::Resident);
    }

    #[test]
    fn resident_compatibility_prelude_matches_embedded_sys_interface() {
        let program = crate::runtime_bindings::parse_sys_interface().expect("parse SYS interface");
        let mut analyzer = Analyzer::new();
        analyzer.seed_builtins();
        assert!(
            analyzer.diagnostics.is_empty(),
            "{:?}",
            analyzer.diagnostics
        );

        let routines = program
            .modules
            .iter()
            .flat_map(|module| &module.items)
            .filter_map(|item| match item {
                Item::Routine(routine)
                    if routine.is_external && routine.visibility == Visibility::Public =>
                {
                    Some(routine)
                }
                _ => None,
            });
        let mut interface_count = 0;
        for routine in routines {
            if is_qualified_only_sys_extension(&routine.name) {
                continue;
            }
            interface_count += 1;
            let symbol_id = analyzer
                .lookup_symbol(analyzer.builtin_scope, &routine.name)
                .unwrap_or_else(|| panic!("resident alias for SYS.{}", routine.name));
            let mut expected = SemanticCallableSignature::from_routine(routine);
            expected.source = SemanticCallableSource::Resident;
            assert_eq!(analyzer.routines_by_symbol[&symbol_id], expected);
        }

        let builtin_routine_count = analyzer
            .symbols
            .symbols_in_scope(analyzer.builtin_scope)
            .filter(|symbol| {
                matches!(
                    symbol.class,
                    SymbolClass::BuiltinProc | SymbolClass::BuiltinFunc
                )
            })
            .count();
        assert_eq!(analyzer.layout_intrinsics.len(), 4);
        assert_eq!(builtin_routine_count, interface_count + 4);
    }

    #[test]
    fn user_function_signatures_keep_kind_params_and_return_type() {
        let model = analyze_source("BYTE FUNC F(BYTE x CARD y) RETURN(x)");

        let signature = model
            .routine_signatures
            .get(&normalize_name("F"))
            .expect("F signature");
        assert_eq!(
            signature.kind,
            RoutineKind::Func {
                return_type: Box::new(fund_type_ref(FundType::Byte))
            }
        );
        assert_eq!(
            signature.params,
            vec![fund_value(FundType::Byte), fund_value(FundType::Card)]
        );
        assert_eq!(signature.return_type, Some(fund_value(FundType::Byte)));
        assert_eq!(signature.source, SemanticCallableSource::User);
    }

    #[test]
    fn rejects_builtin_call_with_incompatible_argument_type() {
        let err = analyze_source_err("PROC Main() Graphics(\"X\") RETURN");
        assert!(
            err.iter()
                .any(|diagnostic| diagnostic.message.contains("`Graphics` argument 1 expects")),
            "expected builtin argument diagnostic, got {err:?}"
        );
    }

    #[test]
    fn rejects_builtin_call_with_too_many_arguments() {
        let err = analyze_source_err("PROC Main() PutE(1) RETURN");
        assert!(
            err.iter()
                .any(|diagnostic| diagnostic.message.contains("`PutE` expects at most 0")),
            "expected builtin arity diagnostic, got {err:?}"
        );
    }

    #[test]
    fn print_f_accepts_five_values_but_rejects_a_sixth() {
        analyze_source("PROC Main() PrintF(\"%U%U%U%U%U\",1,2,3,4,5) RETURN");
        let err = analyze_source_err("PROC Main() PrintF(\"%U\",1,2,3,4,5,6) RETURN");
        assert!(
            err.iter()
                .any(|diagnostic| diagnostic.message.contains("`PrintF` expects at most 6")),
            "expected PrintF arity diagnostic, got {err:?}"
        );
    }

    #[test]
    fn predefined_variables_are_available_before_user_declarations() {
        let model =
            analyze_source("PROC Main() BYTE d color=2 d=device LIST=1 TRACE=0 d=EOF(1) RETURN");
        let routine_scope = model.routine_scopes[0].scope;
        let color = model
            .symbols
            .resolve_action_name(routine_scope, "color")
            .expect("predefined color");
        let device = model
            .symbols
            .resolve_action_name(routine_scope, "device")
            .expect("predefined device");
        let eof = model
            .symbols
            .resolve_action_name(routine_scope, "eof")
            .expect("predefined eof");
        let list = model
            .symbols
            .resolve_action_name(routine_scope, "list")
            .expect("predefined list");
        let trace = model
            .symbols
            .resolve_action_name(routine_scope, "trace")
            .expect("predefined trace");

        assert_eq!(color.stage, LookupStage::Builtin);
        assert_eq!(device.stage, LookupStage::Builtin);
        assert_eq!(eof.stage, LookupStage::Builtin);
        assert_eq!(list.stage, LookupStage::Builtin);
        assert_eq!(trace.stage, LookupStage::Builtin);
        assert_eq!(model.symbols.symbols[color.id.0].class, SymbolClass::Var);
        assert_eq!(model.symbols.symbols[device.id.0].class, SymbolClass::Var);
        assert_eq!(model.symbols.symbols[eof.id.0].class, SymbolClass::Array);
        assert_eq!(model.symbols.symbols[list.id.0].class, SymbolClass::Var);
        assert_eq!(model.symbols.symbols[trace.id.0].class, SymbolClass::Var);
        assert!(model.array_symbols.contains(&eof.id));
    }

    #[test]
    fn record_fields_accept_pointer_and_callable_values_but_not_inline_arrays() {
        analyze_source("TYPE Pair=[BYTE tag CHAR POINTER ptr PROC POINTER callback] Pair value");
        let err = analyze_source_err("TYPE Pair=[BYTE ARRAY bytes(4)]");
        assert!(
            err[0]
                .message
                .contains("record fields must be fundamental variables")
        );
    }

    #[test]
    fn records_field_descriptors_with_offsets() {
        let model = analyze_source("TYPE Pair=[BYTE tag CARD word BYTE tail] Pair rec");
        let pair = model
            .symbols
            .lookup(model.symbols.global_scope(), "Pair")
            .expect("Pair type");

        let fields: Vec<_> = model
            .fields
            .iter()
            .filter(|field| field.owner == pair)
            .map(|field| (&field.name, field.ty.clone(), field.offset))
            .collect();

        assert_eq!(
            fields,
            vec![
                (&"tag".to_string(), fund_value(FundType::Byte), 0),
                (&"word".to_string(), fund_value(FundType::Card), 1),
                (&"tail".to_string(), fund_value(FundType::Byte), 3),
            ]
        );
    }

    #[test]
    fn native_real_record_fields_contribute_six_bytes_to_layout() {
        let model = analyze_modern_source("TYPE Sample=[BYTE tag REAL value BYTE tail] Sample box");
        let sample = model
            .symbols
            .lookup(model.symbols.global_scope(), "Sample")
            .expect("Sample type");
        let layout = model
            .layout
            .record_for_owner(sample)
            .expect("record layout");

        assert_eq!(layout.size, 8);
        assert_eq!(
            layout
                .fields
                .iter()
                .map(|field| (field.name.as_str(), field.offset))
                .collect::<Vec<_>>(),
            [("tag", 0), ("value", 1), ("tail", 7)]
        );
    }

    #[test]
    fn typed_real_constants_are_exact_modern_values() {
        let model = analyze_modern_source(
            "CONST REAL Unit=1.25, Negative=-Unit REAL value PROC Main() value=Negative RETURN",
        );
        let unit = model
            .symbols
            .lookup(model.symbols.global_scope(), "Unit")
            .expect("Unit constant");
        let negative = model
            .symbols
            .lookup(model.symbols.global_scope(), "Negative")
            .expect("Negative constant");

        assert_eq!(
            model.real_constants[&unit].value.to_bytes(),
            [0x40, 0x01, 0x25, 0, 0, 0]
        );
        assert_eq!(
            model.real_constants[&negative].value.to_bytes(),
            [0xC0, 0x01, 0x25, 0, 0, 0]
        );

        let diagnostics = analyze_source_err("CONST REAL Unit=1.25 PROC Main() RETURN");
        assert!(diagnostics.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("typed CONST REAL requires the modern profile")
        }));
    }

    #[test]
    fn semantic_layout_records_group_field_ids_and_size() {
        let model = analyze_source("TYPE Pair=[BYTE tag CARD word BYTE tail] Pair rec");
        let pair = model
            .symbols
            .lookup(model.symbols.global_scope(), "Pair")
            .expect("Pair type");
        let tag = model.field_lookup["PAIR"]["TAG"];
        let word = model.field_lookup["PAIR"]["WORD"];
        let tail = model.field_lookup["PAIR"]["TAIL"];
        let layout = model.layout.record_for_owner(pair).expect("Pair layout");

        assert_eq!(layout.name, "Pair");
        assert_eq!(
            layout
                .fields
                .iter()
                .map(|field| field.id)
                .collect::<Vec<_>>(),
            vec![tag, word, tail]
        );
        assert_eq!(
            layout
                .fields
                .iter()
                .map(|field| (&field.name, field.ty.clone(), field.offset))
                .collect::<Vec<_>>(),
            vec![
                (&"tag".to_string(), fund_value(FundType::Byte), 0),
                (&"word".to_string(), fund_value(FundType::Card), 1),
                (&"tail".to_string(), fund_value(FundType::Byte), 3),
            ]
        );
        assert_eq!(layout.size, 4);
    }

    #[test]
    fn semantic_layout_arrays_record_element_pointer_and_origin() {
        let model = analyze_source(
            "BYTE ARRAY global(4) PROC Main(BYTE ARRAY param) CARD ARRAY local(2) RETURN",
        );
        let global = model
            .symbols
            .lookup(model.symbols.global_scope(), "global")
            .expect("global array");
        let routine_scope = model.routine_scopes[0].scope;
        let param = model
            .symbols
            .lookup(routine_scope, "param")
            .expect("array parameter");
        let local = model
            .symbols
            .lookup(routine_scope, "local")
            .expect("local array");

        let global_layout = model
            .layout
            .array_for_symbol(global)
            .expect("global layout");
        let param_layout = model.layout.array_for_symbol(param).expect("param layout");
        let local_layout = model.layout.array_for_symbol(local).expect("local layout");

        assert_eq!(global_layout.element_type, fund_value(FundType::Byte));
        assert_eq!(
            global_layout.pointer_type,
            ValueType::pointer_to(fund_value(FundType::Byte))
        );
        assert_eq!(global_layout.origin, SemanticArrayOrigin::Global);
        assert_eq!(param_layout.origin, SemanticArrayOrigin::Parameter);
        assert_eq!(local_layout.element_type, fund_value(FundType::Card));
        assert_eq!(local_layout.origin, SemanticArrayOrigin::Local);
    }

    #[test]
    fn aggregate_layout_matrix_tracks_target_pointer_width_alignment_and_stride() {
        let source = "TYPE Inner=[BYTE tag CARD word] \
                      TYPE Matrix=[BYTE lead CARD word BYTE POINTER data \
                                   PROC POINTER callback Inner nested BYTE tail] \
                      Matrix ARRAY rows(2)";
        let cases = [
            (TargetId::Atari6502, 11, 1, 0, 1, 3, 5, 7, 10, 11, 22),
            (TargetId::Wdc65816Native, 16, 2, 1, 2, 4, 7, 10, 14, 16, 32),
            (TargetId::Wdc65816Small, 14, 2, 1, 2, 4, 6, 8, 12, 14, 28),
            (TargetId::Motorola68000, 18, 2, 1, 2, 4, 8, 12, 16, 18, 36),
        ];

        for (
            target,
            size,
            alignment,
            tail_padding,
            word,
            data,
            callback,
            nested,
            tail,
            stride,
            total,
        ) in cases
        {
            let model = analyze_source_target(source, target);
            let matrix = model
                .layout
                .record_for_name("Matrix")
                .expect("matrix layout");
            assert_eq!(
                (matrix.size, matrix.alignment, matrix.tail_padding),
                (size, alignment, tail_padding)
            );
            let offset = |name: &str| {
                matrix
                    .fields
                    .iter()
                    .find(|field| field.name.eq_ignore_ascii_case(name))
                    .map(|field| field.offset)
                    .expect("matrix field")
            };
            assert_eq!(
                (
                    offset("word"),
                    offset("data"),
                    offset("callback"),
                    offset("nested"),
                    offset("tail")
                ),
                (word, data, callback, nested, tail),
            );
            let rows = model
                .symbols
                .lookup(model.symbols.global_scope(), "rows")
                .expect("rows");
            let array = model.layout.array_for_symbol(rows).expect("array layout");
            assert_eq!(
                (array.element_size, array.stride, array.storage_size),
                (size, stride, Some(total))
            );
        }
    }

    #[test]
    fn same_named_fields_have_distinct_record_relative_ids() {
        let model = analyze_source("TYPE A=[BYTE tag] TYPE B=[BYTE tag] A av B bv");
        let a_tag = model.field_lookup["A"]["TAG"];
        let b_tag = model.field_lookup["B"]["TAG"];

        assert_ne!(a_tag, b_tag);
        assert_ne!(
            model.fields[a_tag.0].owner, model.fields[b_tag.0].owner,
            "field ownership should stay record-relative"
        );
    }

    #[test]
    fn rejects_unknown_record_field_with_specific_diagnostic() {
        let err =
            analyze_source_err("TYPE Pair=[BYTE tag] Pair rec PROC Main() rec.missing=1 RETURN");
        assert!(
            err.iter().any(|diagnostic| diagnostic
                .message
                .contains("unknown field `missing` for record `Pair`")),
            "expected unknown-field diagnostic, got {err:?}"
        );
    }

    #[test]
    fn rejects_field_access_on_non_record_type() {
        let err = analyze_source_err("BYTE x PROC Main() x.tag=1 RETURN");
        assert!(
            err.iter().any(|diagnostic| diagnostic
                .message
                .contains("field access requires record type")),
            "expected non-record field diagnostic, got {err:?}"
        );
    }

    #[test]
    fn validates_routine_local_named_types() {
        analyze_source(
            "PROC Burst() TYPE IOCB=[BYTE cmd CARD blen] IOCB POINTER iptr iptr.cmd=7 RETURN",
        );
    }

    #[test]
    fn accepts_define_backed_type_aliases() {
        analyze_source("DEFINE STRING=\"CHAR ARRAY\" STRING name");
    }

    #[test]
    fn rejects_nested_define_directives() {
        let err = analyze_source_err("DEFINE BAD=\"DEFINE INNER\"");
        assert!(err[0].message.contains("nested DEFINE"));
    }

    #[test]
    fn allows_define_values_that_merely_contain_define_as_part_of_word() {
        analyze_source("DEFINE REDEFINED=\"BYTE\" REDEFINED value");
    }

    #[test]
    fn accepts_runtime_string_type_without_local_define() {
        analyze_source("PROC Print(STRING s) RETURN");
    }

    #[test]
    fn treats_string_alias_declarations_as_char_arrays() {
        let model = analyze_source("DEFINE STRING=\"CHAR ARRAY\" STRING name(0)=\"A\"");
        let symbol_id = model
            .symbols
            .lookup(model.symbols.global_scope(), "name")
            .expect("name symbol");
        let symbol = &model.symbols.symbols[symbol_id.0];

        assert_eq!(symbol.class, SymbolClass::Array);
        assert_eq!(
            symbol.ty,
            Some(ValueType {
                base: ValueTypeBase::Fund(FundType::Char),
                pointer: false,
            })
        );
    }

    #[test]
    fn string_literal_expressions_have_char_pointer_type() {
        let source = "CHAR POINTER p PROC Main() p=\"HI\" RETURN";
        let model = analyze_source(source);
        let string_expr = model
            .expression_observations
            .iter()
            .find(|expr| source.get(expr.span.start..expr.span.end) == Some("\"HI\""))
            .expect("typed string literal expression");

        assert_eq!(string_expr.class, ExprClass::Value);
        assert_eq!(string_expr.ty, Some(string_literal_type()));
    }

    #[test]
    fn string_literal_passes_to_string_parameter() {
        analyze_source(
            "DEFINE STRING=\"CHAR ARRAY\" PROC Take(STRING s) RETURN PROC Main() Take(\"HI\") RETURN",
        );
    }

    #[test]
    fn rejects_unknown_named_type() {
        let err = analyze_source_err("MissingType value");
        assert!(err[0].message.contains("unknown type"));
    }

    #[test]
    fn rejects_exit_outside_loop() {
        let err = analyze_source_err("PROC Main() EXIT");
        assert!(err[0].message.contains("EXIT outside loop"));
    }

    #[test]
    fn allows_exit_inside_loop() {
        analyze_source("PROC Main() WHILE 1 DO EXIT OD RETURN");
    }

    #[test]
    fn rejects_callable_if_condition() {
        let err = analyze_source_err("PROC P() RETURN PROC Main() IF P THEN RETURN FI RETURN");
        assert!(
            err.iter()
                .any(|diagnostic| diagnostic.message.contains("expected value expression"))
        );
    }

    #[test]
    fn rejects_type_if_condition() {
        let err =
            analyze_source_err("TYPE Pair=[BYTE x] PROC Main() IF Pair THEN RETURN FI RETURN");
        assert!(
            err.iter()
                .any(|diagnostic| diagnostic.message.contains("expected value expression"))
        );
    }

    #[test]
    fn accepts_define_in_condition_value_context() {
        analyze_source("DEFINE NULL=\"0\" CARD p PROC Main() WHILE p<>NULL DO p=0 OD RETURN");
    }

    #[test]
    fn control_flow_statements_do_not_create_source_scopes() {
        let model = analyze_source(
            "BYTE g PROC Main() BYTE i,x FOR i=0 TO 3 DO x=i OD IF x THEN x=1 ELSE x=2 FI WHILE x DO x=0 OD DO x=1 UNTIL x=0 OD RETURN",
        );

        assert_eq!(
            model
                .symbols
                .scopes
                .iter()
                .filter(|scope| scope.kind == ScopeKind::Builtin)
                .count(),
            1
        );
        assert_eq!(
            model
                .symbols
                .scopes
                .iter()
                .filter(|scope| scope.kind == ScopeKind::Global)
                .count(),
            1
        );
        assert_eq!(
            model
                .symbols
                .scopes
                .iter()
                .filter(|scope| scope.kind == ScopeKind::Routine)
                .count(),
            1
        );
        assert_eq!(model.symbols.scopes.len(), 3);
    }

    #[test]
    fn for_loop_generated_storage_is_not_a_source_symbol() {
        let model = analyze_source("PROC Main() BYTE i FOR i=0 TO 3 DO OD RETURN");
        let routine_scope = model.routine_scopes[0].scope;
        let locals: Vec<_> = model
            .symbols
            .symbols_in_scope(routine_scope)
            .map(|symbol| (&symbol.name, &symbol.class))
            .collect();

        assert_eq!(locals, vec![(&"i".to_string(), &SymbolClass::Var)]);
    }

    #[test]
    fn accepts_negative_for_step_on_numeric_scalar() {
        analyze_source("BYTE i PROC Main() FOR i=3 TO 1 STEP -1 DO OD RETURN");
    }

    #[test]
    fn rejects_pointer_for_target() {
        let err = analyze_source_err("BYTE POINTER p PROC Main() FOR p=0 TO 1 DO OD RETURN");
        assert!(err[0].message.contains("FOR target"));
    }

    #[test]
    fn rejects_pointer_for_bound() {
        let err = analyze_source_err("BYTE POINTER p BYTE i PROC Main() FOR i=0 TO p DO OD RETURN");
        assert!(err[0].message.contains("FOR end value"));
    }

    #[test]
    fn rejects_callable_for_bound() {
        let err =
            analyze_source_err("PROC P() RETURN BYTE i PROC Main() FOR i=0 TO P DO OD RETURN");
        assert!(
            err.iter()
                .any(|diagnostic| diagnostic.message.contains("expected value expression"))
        );
    }

    #[test]
    fn rejects_routine_for_target() {
        let err = analyze_source_err("PROC P() RETURN PROC Main() FOR P=0 TO 1 DO OD RETURN");
        assert!(
            err.iter()
                .any(|diagnostic| diagnostic.message.contains("FOR target must be assignable"))
        );
    }

    #[test]
    fn rejects_literal_assignment_target() {
        let err = analyze_source_err("PROC Main() 1=2");
        assert!(err[0].message.contains("invalid assignment target"));
    }

    #[test]
    fn rejects_function_call_as_assignment_target() {
        let err = analyze_source_err("BYTE FUNC F() RETURN(1) PROC Main() F()=2 RETURN");
        assert!(err[0].message.contains("invalid assignment target"));
    }

    #[test]
    fn rejects_calling_known_variable() {
        let err = analyze_source_err("BYTE X PROC Main() X()");
        assert!(err[0].message.contains("not callable"));
    }

    #[test]
    fn allows_parenthesized_array_references_in_expressions() {
        analyze_source("PROC Main() BYTE ARRAY values(4) BYTE x x=values(0) RETURN");
    }

    #[test]
    fn accepts_user_proc_call_with_omitted_trailing_arguments() {
        analyze_source("PROC P(BYTE x, y) RETURN PROC Main() P(1) RETURN");
    }

    #[test]
    fn accepts_user_func_call_with_omitted_trailing_arguments() {
        analyze_source("BYTE FUNC F(BYTE x) RETURN(x) PROC Main() BYTE y y=F() RETURN");
    }

    #[test]
    fn rejects_user_call_with_too_many_arguments() {
        let err = analyze_source_err("PROC P(BYTE x) RETURN PROC Main() P(1,2) RETURN");
        assert!(err[0].message.contains("expects at most 1 argument"));
    }

    #[test]
    fn unresolved_call_does_not_emit_function_pointer_arity_error() {
        let err = analyze_source_err("PROC Main() Missing(1,2,3) RETURN");
        assert!(
            err.iter()
                .any(|diagnostic| diagnostic.message.contains("undefined symbol `Missing`"))
        );
        assert!(
            !err.iter()
                .any(|diagnostic| diagnostic.message.contains("<function pointer>")),
            "{err:#?}"
        );
    }

    #[test]
    fn rejects_user_call_argument_type_mismatch() {
        let source = "TYPE Pair=[BYTE x] PROC P(Pair x) RETURN PROC Main() P(1) RETURN";
        let program = parse(&tokenize(source).unwrap()).unwrap();
        for options in [SemanticOptions::default(), SemanticOptions::modern()] {
            let errors = analyze_with_options(&program, options).unwrap_err();
            assert!(errors.iter().any(|error| error.message.contains("argument 1 expects")), "{errors:?}");
        }
    }

    #[test]
    fn accepts_user_call_argument_widening() {
        analyze_source("PROC P(CARD x) RETURN PROC Main() P(255) RETURN");
    }

    #[test]
    fn accepts_value_argument_for_matching_pointer_parameter() {
        analyze_source(
            "TYPE Real=[CARD r1] PROC P(Real POINTER r) RETURN Real value PROC Main() P(value) RETURN",
        );
    }

    #[test]
    fn accepts_record_value_argument_as_implicit_address_of() {
        analyze_source(
            "TYPE Pair=[BYTE tag CARD word] PROC Touch(Pair POINTER p) RETURN Pair rec PROC Main() Touch(rec) RETURN",
        );
    }

    #[test]
    fn accepts_explicit_record_address_argument_for_pointer_parameter() {
        analyze_source(
            "TYPE Pair=[BYTE tag CARD word] PROC Touch(Pair POINTER p) RETURN Pair rec PROC Main() Touch(@rec) RETURN",
        );
    }

    #[test]
    fn accepts_card_value_argument_for_pointer_parameter() {
        analyze_source("PROC Draw(BYTE POINTER p) RETURN PROC Main() CARD menu Draw(menu) RETURN");
    }

    #[test]
    fn rejects_scalar_value_argument_for_pointer_parameter() {
        let err =
            analyze_source_err("PROC P(BYTE POINTER p) RETURN BYTE x PROC Main() P(x) RETURN");
        assert!(err[0].message.contains("argument 1 expects"));
    }

    #[test]
    fn accepts_byte_char_pointer_argument_interchange() {
        analyze_source(
            "PROC P(CHAR POINTER p) RETURN BYTE ARRAY data(4) PROC Main() P(data) RETURN",
        );
    }

    #[test]
    fn accepts_array_argument_decay_to_matching_pointer_parameter() {
        analyze_source(
            "PROC P(BYTE POINTER p) RETURN BYTE ARRAY data(4) PROC Main() P(data) RETURN",
        );
    }

    #[test]
    fn accepts_array_parameter_decay_to_matching_pointer_parameter() {
        analyze_source(
            "PROC P(BYTE POINTER p) RETURN PROC Forward(BYTE ARRAY data) P(data) RETURN",
        );
    }

    #[test]
    fn accepts_fundamental_array_argument_decay_to_card_pointer_parameter() {
        analyze_source(
            "PROC P(CARD POINTER p) RETURN BYTE ARRAY data(4) PROC Main() P(data) RETURN",
        );
    }

    #[test]
    fn accepts_card_array_argument_decay_to_byte_pointer_parameter() {
        analyze_source(
            "PROC P(BYTE POINTER p) RETURN CARD ARRAY data(4) PROC Main() P(data) RETURN",
        );
    }

    #[test]
    fn rejects_array_element_argument_as_pointer_parameter() {
        let err = analyze_source_err(
            "PROC P(BYTE POINTER p) RETURN BYTE ARRAY data(4) PROC Main() P(data(0)) RETURN",
        );
        assert!(err[0].message.contains("argument 1 expects"));
    }

    #[test]
    fn rejects_mismatched_value_argument_for_pointer_parameter() {
        let err = analyze_source_err(
            "TYPE Real=[CARD r1] TYPE Other=[CARD r1] PROC P(Real POINTER r) RETURN Other value PROC Main() P(value) RETURN",
        );
        assert!(err[0].message.contains("argument 1 expects"));
    }

    #[test]
    fn accepts_routine_assignment_targets() {
        analyze_source(
            "PROC Rom=$D800() PROC Trampoline() RETURN PROC Main() Trampoline=Rom RETURN",
        );
    }

    #[test]
    fn accepts_assignable_local_and_array_targets() {
        analyze_source("PROC Main() BYTE x BYTE ARRAY a(2) x=1 a(0)=x RETURN");
    }

    #[test]
    fn accepts_card_literal_assignment_to_pointer() {
        analyze_source("BYTE POINTER p PROC Main() p=$4000 RETURN");
    }

    #[test]
    fn accepts_byte_sized_address_literal_assignment_to_pointer() {
        analyze_source("BYTE POINTER p PROC Main() p=$FF RETURN");
    }

    #[test]
    fn accepts_card_value_assignment_to_pointer() {
        analyze_source("BYTE POINTER p CARD addr PROC Main() addr=$4000 p=addr RETURN");
    }

    #[test]
    fn accepts_byte_char_pointer_assignment_interchange() {
        analyze_source("CHAR POINTER p BYTE ARRAY data(4) PROC Main() p=data RETURN");
    }

    #[test]
    fn inline_byte_arrays_require_an_element_for_writes() {
        for source in [
            "BYTE ARRAY a(10),b(10) PROC Main() b=a RETURN",
            "PROC Main() BYTE ARRAY a(256) a==+1 RETURN",
            "BYTE ARRAY text(10)=\"ABC\" PROC Main() text=0 RETURN",
            "CHAR ARRAY a(4)=$6000 PROC Main() a=1 RETURN",
            "BYTE ARRAY a(2)=[1 2] PROC Main() FOR a=0 TO 1 DO OD RETURN",
        ] {
            let errors = analyze_source_err(source);
            assert!(errors.iter().any(|d| d.message.contains("inline array storage")), "{source}: {errors:?}");
        }
        analyze_source(
            "BYTE ARRAY a(10),p PROC Main(BYTE ARRAY arg) BYTE ARRAY local \
             a(0)=7 p=a local=p arg=a local(0)=3 RETURN",
        );
        analyze_modern_source("BYTE ARRAY grid(2,3),a(6) PROC Main() grid=a grid(0,0)=1 RETURN");
    }

    #[test]
    fn accepts_array_assignment_decay_to_matching_pointer() {
        analyze_source("BYTE POINTER p BYTE ARRAY data(4) PROC Main() p=data RETURN");
    }

    #[test]
    fn accepts_array_parameter_assignment_decay_to_matching_pointer() {
        analyze_source("PROC Main(BYTE ARRAY data) BYTE POINTER p p=data RETURN");
    }

    #[test]
    fn accepts_fundamental_array_assignment_decay_to_card_pointer() {
        analyze_source("CARD POINTER p BYTE ARRAY data(4) PROC Main() p=data RETURN");
    }

    #[test]
    fn accepts_card_array_assignment_decay_to_byte_pointer() {
        analyze_source("BYTE POINTER p CARD ARRAY data(4) PROC Main() p=data RETURN");
    }

    #[test]
    fn rejects_fundamental_array_decay_to_record_pointer() {
        let err = analyze_source_err(
            "TYPE Pair=[BYTE x] Pair POINTER p BYTE ARRAY data(4) PROC Main() p=data RETURN",
        );
        assert!(err[0].message.contains("cannot assign"));
    }

    #[test]
    fn rejects_array_element_assignment_to_pointer() {
        let err =
            analyze_source_err("BYTE POINTER p BYTE ARRAY data(4) PROC Main() p=data(0) RETURN");
        assert!(err[0].message.contains("cannot assign"));
    }

    #[test]
    fn accepts_matching_value_assignment_to_pointer() {
        analyze_source("TYPE Real=[CARD r1] Real value Real POINTER p PROC Main() p=value RETURN");
    }

    #[test]
    fn accepts_record_value_assignment_as_implicit_address_of() {
        analyze_source(
            "TYPE Pair=[BYTE tag CARD word] Pair rec Pair POINTER p PROC Main() p=rec RETURN",
        );
    }

    #[test]
    fn accepts_explicit_record_address_assignment_to_pointer() {
        analyze_source(
            "TYPE Pair=[BYTE tag CARD word] Pair rec Pair POINTER p PROC Main() p=@rec RETURN",
        );
    }

    #[test]
    fn accepts_record_field_address_assignment_to_matching_pointer() {
        analyze_source(
            "TYPE Pair=[BYTE tag CARD word] Pair rec BYTE POINTER bp CARD POINTER cp PROC Main() bp=@rec.tag cp=@rec.word RETURN",
        );
    }

    #[test]
    fn rejects_record_field_address_assignment_to_mismatched_pointer() {
        let err = analyze_source_err(
            "TYPE Pair=[BYTE tag CARD word] Pair rec BYTE POINTER bp CARD POINTER cp PROC Main() cp=@rec.tag bp=@rec.word RETURN",
        );
        assert!(
            err.iter()
                .any(|diagnostic| diagnostic.message.contains("cannot assign"))
        );
    }

    #[test]
    fn rejects_scalar_value_assignment_to_pointer() {
        let err = analyze_source_err("BYTE POINTER p BYTE x PROC Main() p=x RETURN");
        assert!(err[0].message.contains("cannot assign"));
    }

    #[test]
    fn rejects_mismatched_value_assignment_to_pointer() {
        let err = analyze_source_err(
            "TYPE Real=[CARD r1] TYPE Other=[CARD r1] Real POINTER p Other value PROC Main() p=value RETURN",
        );
        assert!(err[0].message.contains("cannot assign"));
    }

    #[test]
    fn accepts_record_field_assignment_targets() {
        analyze_source("TYPE Real=[CARD r1] PROC Assign(Real POINTER a,b) b.r1=a.r1 RETURN");
    }

    #[test]
    fn accepts_whole_record_assignment_between_matching_records() {
        analyze_source(
            "TYPE Pair=[BYTE tag CARD word] Pair source,destination PROC Main() destination=source RETURN",
        );
    }

    #[test]
    fn rejects_whole_record_assignment_between_distinct_record_families() {
        let err = analyze_source_err(
            "TYPE Left=[BYTE value] TYPE Right=[BYTE value] Left destination Right source PROC Main() destination=source RETURN",
        );
        assert!(
            err.iter()
                .any(|diagnostic| diagnostic.message.contains("cannot assign record"))
        );
    }

    #[test]
    fn rejects_record_compound_assignment() {
        let err = analyze_source_err(
            "TYPE Pair=[BYTE value] Pair destination,source PROC Main() destination==+source RETURN",
        );
        assert!(err.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("compound assignment is not supported for records")
        }));
    }

    #[test]
    fn accepts_record_fields_as_typed_call_arguments() {
        analyze_source(
            "TYPE Pair=[BYTE tag CARD word] Pair rec PROC Take(BYTE b,CARD w) RETURN PROC Main() Take(rec.tag,rec.word) RETURN",
        );
    }

    #[test]
    fn rejects_value_return_from_proc() {
        let err = analyze_source_err("PROC Main() RETURN(1)");
        assert!(err[0].message.contains("procedure RETURN"));
    }

    #[test]
    fn rejects_bare_return_from_func() {
        let err = analyze_source_err("BYTE FUNC F() RETURN");
        assert!(err[0].message.contains("function RETURN"));
    }

    #[test]
    fn rejects_func_without_return_path() {
        let err = analyze_source_err("BYTE FUNC F() BYTE x x=1");
        assert!(
            err.iter()
                .any(|diagnostic| diagnostic.message.contains("may exit without RETURN value"))
        );
    }

    #[test]
    fn rejects_func_if_return_without_else_path() {
        let err = analyze_source_err("BYTE FUNC F(BYTE x) IF x THEN RETURN(1) FI");
        assert!(
            err.iter()
                .any(|diagnostic| diagnostic.message.contains("may exit without RETURN value"))
        );
    }

    #[test]
    fn accepts_bodyless_function_retargeted_by_routine_assignment() {
        analyze_source("BYTE FUNC A() RETURN(1) BYTE FUNC T() PROC Main() T=A T() RETURN");
    }

    #[test]
    fn rejects_bodyless_function_that_is_not_retargeted() {
        let err = analyze_source_err("BYTE FUNC F() PROC Main() RETURN");
        assert!(
            err.iter()
                .any(|diagnostic| diagnostic.message.contains("may exit without RETURN value"))
        );
    }

    #[test]
    fn accepts_bodyless_external_function_interface() {
        let model = analyze_named_sources(&[(
            "project/main.act",
            "MODULE SYS PUBLIC EXTERNAL BYTE FUNC Peek(CARD address) ENDMODULE",
        )]);
        let sys = named_module(&model, "SYS");
        let peek = sys.public_symbol("Peek").expect("SYS.Peek");
        assert_eq!(model.symbols.symbols[peek.0].class, SymbolClass::Func);
    }

    #[test]
    fn accepts_func_if_else_return_paths() {
        analyze_source("BYTE FUNC F(BYTE x) IF x THEN RETURN(1) ELSE RETURN(0) FI");
    }

    #[test]
    fn accepts_func_with_unconditional_loop_conditional_returns() {
        analyze_source(
            "BYTE FUNC F() BYTE k DO k=GetD(1) IF k='y THEN RETURN(1) ELSEIF k='n THEN RETURN(0) FI OD",
        );
    }

    #[test]
    fn routine_control_flow_facts_track_return_and_fallthrough() {
        let (program, _) = analyze_program_source(
            "PROC P() BYTE x x=1 RETURN BYTE FUNC F(BYTE x) IF x THEN RETURN(1) ELSE RETURN(0) FI",
        );
        let p = routine_by_name(&program, "P");
        let f = routine_by_name(&program, "F");

        let p_flow = routine_control_flow_facts(p);
        assert!(p_flow.always_returns);
        assert!(!p_flow.may_fall_through);
        assert!(p_flow.contains_return);
        assert!(!p_flow.contains_loop);

        let f_flow = routine_control_flow_facts(f);
        assert!(f_flow.always_returns);
        assert!(!f_flow.may_fall_through);
        assert!(f_flow.contains_return);
    }

    #[test]
    fn routine_control_flow_facts_track_loops_and_exits() {
        let (program, _) =
            analyze_program_source("PROC Main() BYTE x WHILE x DO IF x=1 THEN EXIT FI OD RETURN");
        let main = routine_by_name(&program, "Main");

        let flow = routine_control_flow_facts(main);
        assert!(flow.always_returns);
        assert!(!flow.may_fall_through);
        assert!(flow.contains_exit);
        assert!(flow.contains_loop);
        assert_eq!(flow.max_loop_depth, 1);
    }

    #[test]
    fn routine_control_flow_facts_treat_bare_do_as_non_fallthrough() {
        let (program, _) = analyze_program_source("PROC Main() DO OD");
        let main = routine_by_name(&program, "Main");

        let flow = routine_control_flow_facts(main);
        assert!(!flow.may_fall_through);
        assert!(!flow.always_returns);
        assert!(flow.contains_loop);
        assert_eq!(flow.max_loop_depth, 1);
    }

    #[test]
    fn accepts_machine_code_func_without_source_return() {
        analyze_source("BYTE FUNC Raw=*() [$A9 $01 $85 $A0 $60]");
    }

    #[test]
    fn address_of_expression_has_pointer_type() {
        let model = analyze_source("BYTE x PROC Main() CARD c c=@x RETURN");
        let byte_pointer = ValueType::pointer_to(fund_value(FundType::Byte));

        assert!(model
            .expression_observations
            .iter()
            .any(|expr| expr.class == ExprClass::Value && expr.ty == Some(byte_pointer.clone())));
    }

    #[test]
    fn deref_expression_has_pointee_type() {
        let model = analyze_source("BYTE POINTER p BYTE x PROC Main() x=p^ RETURN");

        assert!(model.expression_observations.iter().any(|expr| {
            expr.class == ExprClass::Value && expr.ty == Some(fund_value(FundType::Byte))
        }));
    }

    #[test]
    fn array_deref_expression_has_element_type() {
        let model = analyze_source("CARD ARRAY data CARD x PROC Main() data=$4000 x=data^ RETURN");

        assert!(model.expression_observations.iter().any(|expr| {
            expr.class == ExprClass::Value && expr.ty == Some(fund_value(FundType::Card))
        }));
    }

    #[test]
    fn pointer_index_expression_has_pointee_type() {
        let model = analyze_source("BYTE POINTER p BYTE x PROC Main() x=p(1) RETURN");

        assert!(model.expression_observations.iter().any(|expr| {
            expr.class == ExprClass::LValue && expr.ty == Some(fund_value(FundType::Byte))
        }));
    }

    #[test]
    fn byte_array_index_expression_has_element_type() {
        let model = analyze_source("BYTE ARRAY data(4) BYTE x PROC Main() x=data(1) RETURN");

        assert!(model.expression_observations.iter().any(|expr| {
            expr.class == ExprClass::LValue && expr.ty == Some(fund_value(FundType::Byte))
        }));
    }

    #[test]
    fn card_array_index_expression_has_element_type() {
        let model = analyze_source("CARD ARRAY data(4) CARD x PROC Main() x=data(1) RETURN");

        assert!(model.expression_observations.iter().any(|expr| {
            expr.class == ExprClass::LValue && expr.ty == Some(fund_value(FundType::Card))
        }));
    }

    #[test]
    fn rejects_indexing_non_array_non_pointer_value() {
        let err = analyze_source_err("BYTE x,y PROC Main() y=x(0) RETURN");
        assert!(
            err.iter()
                .any(|diagnostic| diagnostic.message.contains("`x` is not callable")),
            "expected scalar call/index diagnostic, got {err:?}"
        );
    }

    #[test]
    fn rejects_non_numeric_index_expression() {
        let err = analyze_source_err("BYTE POINTER p,q BYTE x PROC Main() x=p(q) RETURN");
        assert!(
            err.iter()
                .any(|diagnostic| diagnostic.message.contains("index must be numeric")),
            "expected non-numeric index diagnostic, got {err:?}"
        );
    }

    #[test]
    fn accepts_typed_compound_assignments() {
        analyze_source("BYTE b BYTE POINTER p BYTE ARRAY a PROC Main() b==&$0F p==+1 a==+2 RETURN");
    }

    #[test]
    fn rejects_pointer_compound_assignment_with_bitwise_operator() {
        let err = analyze_source_err("BYTE POINTER p PROC Main() p==&1 RETURN");
        assert!(
            err.iter().any(|diagnostic| diagnostic
                .message
                .contains("pointer compound assignment only supports + or -")),
            "expected pointer compound operator diagnostic, got {err:?}"
        );
    }

    #[test]
    fn rejects_compound_assignment_with_non_numeric_value() {
        let err = analyze_source_err("BYTE b BYTE POINTER p PROC Main() b==+p RETURN");
        assert!(
            err.iter().any(|diagnostic| diagnostic
                .message
                .contains("compound assignment value must be numeric")),
            "expected compound value diagnostic, got {err:?}"
        );
    }

    #[test]
    fn rejects_compound_assignment_to_routine_target() {
        let err = analyze_source_err("BYTE FUNC F() RETURN(1) PROC Main() F==+1 RETURN");
        assert!(
            err.iter().any(|diagnostic| diagnostic
                .message
                .contains("compound assignment target must be assignable")),
            "expected compound target diagnostic, got {err:?}"
        );
    }

    #[test]
    fn rejects_deref_of_non_pointer_value() {
        let err = analyze_source_err("BYTE x PROC Main() x^=1 RETURN");
        assert!(err.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("cannot dereference non-pointer")
        }));
    }

    #[test]
    fn lowers_literal_and_binary_expression_types() {
        let model = analyze_source("CARD FUNC F() BYTE x RETURN(x + 256)");
        assert!(model.expression_observations.iter().any(|expr| {
            expr.class == ExprClass::LValue && expr.ty == Some(fund_value(FundType::Byte))
        }));
        assert!(model.expression_observations.iter().any(|expr| {
            expr.class == ExprClass::Value && expr.ty == Some(fund_value(FundType::Int))
        }));
    }

    #[test]
    fn lowers_relational_expression_as_condition() {
        let model = analyze_source("PROC Main() BYTE x IF x < 10 THEN x=1 FI RETURN");
        assert!(model.expression_observations.iter().any(|expr| {
            expr.class == ExprClass::Condition && expr.ty == Some(fund_value(FundType::Byte))
        }));
    }

    #[test]
    fn lowers_builtin_function_call_type() {
        let model = analyze_source("BYTE FUNC F() RETURN(Peek(764))");
        assert!(model.expression_observations.iter().any(|expr| {
            expr.class == ExprClass::Value && expr.ty == Some(fund_value(FundType::Byte))
        }));
    }

    #[test]
    fn lowers_action_runtime_function_types() {
        let model = analyze_source(
            "PROC Main() BYTE b CARD c INT i CHAR ch b=Rand(10) c=PeekC(88) i=ValI(\"1\") ch=GetD(7) RETURN",
        );
        assert!(model.expression_observations.iter().any(|expr| {
            expr.class == ExprClass::Value && expr.ty == Some(fund_value(FundType::Byte))
        }));
        assert!(model.expression_observations.iter().any(|expr| {
            expr.class == ExprClass::Value && expr.ty == Some(fund_value(FundType::Card))
        }));
        assert!(model.expression_observations.iter().any(|expr| {
            expr.class == ExprClass::Value && expr.ty == Some(fund_value(FundType::Int))
        }));
        assert!(model.expression_observations.iter().any(|expr| {
            expr.class == ExprClass::Value && expr.ty == Some(fund_value(FundType::Char))
        }));
    }

    #[test]
    fn lowers_semantic_ir_expression_shapes() {
        let (program, model) = analyze_program_source(
            "BYTE a,b BYTE FUNC Same(BYTE x,y) IF x = y THEN RETURN(1) FI RETURN(0)",
        );
        let ir = ir::lower_program(&program, &model);
        let routine = ir.modules[0]
            .items
            .iter()
            .find_map(|item| match item {
                ir::SemItem::Routine(routine) => Some(routine),
                _ => None,
            })
            .expect("routine");

        assert_eq!(routine.params.len(), 2);
        let ir::SemStmt::If { branches, .. } = &routine.body[0] else {
            panic!("expected IF");
        };
        let condition = &branches[0].condition;

        assert_eq!(condition.kind, ir::SemConditionKind::Compare);
        assert_eq!(condition.expr.class, ir::SemExprClass::Condition);
        assert_eq!(condition.expr.ty, fund_value(FundType::Byte));
        assert!(matches!(
            condition.expr.kind,
            ir::SemExprKind::Binary {
                op: BinaryOp::Eq,
                ..
            }
        ));

        let dump = ir::format_program(&ir);
        assert!(dump.contains("routine Byte FUNC Same"));
        assert!(dump.contains("when Compare (x:Byte:LValue"));
        assert!(dump.contains("return 1:Byte:Value"));
        assert!(dump.contains("facts=w1,Unsigned"));
    }

    #[test]
    fn lowers_semantic_ir_call_arguments_left_to_right() {
        let (program, model) =
            analyze_program_source("PROC P(BYTE x,y) RETURN PROC Main() BYTE a P(a, a+1) RETURN");
        let ir = ir::lower_program(&program, &model);
        let main = ir.modules[0]
            .items
            .iter()
            .filter_map(|item| match item {
                ir::SemItem::Routine(routine) => Some(routine),
                _ => None,
            })
            .find(|routine| routine.symbol.name == "Main")
            .expect("Main");
        let ir::SemStmt::Call { call, .. } = &main.body[0] else {
            panic!("expected call");
        };

        assert_eq!(call.args.len(), 2);
        assert!(
            call.args[0].eval_order < call.args[1].eval_order,
            "call arguments should retain left-to-right evaluation order"
        );
        assert!(matches!(call.callee, ir::SemCallable::User(_)));
    }

    #[test]
    fn semantic_ir_widens_expected_word_unary_negation_before_negating() {
        let (program, model) = analyze_program_source(
            "PROC P(INT v) RETURN PROC Main() BYTE x INT s s=-1 s=-x P(-x) RETURN",
        );
        let ir = ir::lower_program(&program, &model);
        let main = ir.modules[0]
            .items
            .iter()
            .filter_map(|item| match item {
                ir::SemItem::Routine(routine) if routine.symbol.name == "Main" => Some(routine),
                _ => None,
            })
            .next()
            .expect("Main");

        let neg_values: Vec<_> = main
            .body
            .iter()
            .filter_map(|stmt| match stmt {
                ir::SemStmt::Assign { value, .. } => Some(value),
                ir::SemStmt::Call { call, .. } => call.args.first(),
                _ => None,
            })
            .collect();
        assert_eq!(neg_values.len(), 3);

        for value in neg_values {
            assert_eq!(value.ty, fund_value(FundType::Int));
            let ir::SemExprKind::Unary {
                op: UnaryOp::Neg,
                expr,
            } = &value.kind
            else {
                panic!("expected unary negation, got {value:?}");
            };
            let ir::SemExprKind::Cast { ty, .. } = &expr.kind else {
                panic!("expected widened operand cast before negation, got {expr:?}");
            };
            assert_eq!(ty, &fund_value(FundType::Int));
        }
    }

    #[test]
    fn semantic_ir_keeps_multiplication_int_before_card_context_conversion() {
        let (program, model) = analyze_program_source(
            "CARD n PROC Take(CARD v) RETURN PROC Main() n=40*90 Take(40*90) RETURN",
        );
        let ir = ir::lower_program(&program, &model);
        let main = ir.modules[0]
            .items
            .iter()
            .find_map(|item| match item {
                ir::SemItem::Routine(routine) if routine.symbol.name == "Main" => Some(routine),
                _ => None,
            })
            .expect("Main");

        let values: Vec<_> = main
            .body
            .iter()
            .filter_map(|stmt| match stmt {
                ir::SemStmt::Assign { value, .. } => Some(value),
                ir::SemStmt::Call { call, .. } => call.args.first(),
                _ => None,
            })
            .collect();
        assert_eq!(values.len(), 2);

        for value in values {
            assert_eq!(value.ty, fund_value(FundType::Card));
            let ir::SemExprKind::Cast { ty, expr: value } = &value.kind else {
                panic!("expected outer CARD conversion, got {value:?}");
            };
            assert_eq!(ty, &fund_value(FundType::Card));
            assert_eq!(value.ty, fund_value(FundType::Int));
            let ir::SemExprKind::Binary {
                op: BinaryOp::Mul,
                left,
                right,
            } = &value.kind
            else {
                panic!("expected word multiplication, got {value:?}");
            };
            for operand in [left, right] {
                assert_eq!(operand.ty, fund_value(FundType::Byte));
            }
        }
    }

    #[test]
    fn semantic_ir_array_decay_marks_global_local_and_parameter_origins() {
        let (program, model) = analyze_program_source(
            "BYTE ARRAY global(4) PROC Take(BYTE POINTER p) RETURN \
             PROC Main(BYTE ARRAY param) BYTE ARRAY local(4) BYTE POINTER p \
             p=global p=local p=param Take(global) RETURN",
        );
        let ir = ir::lower_program(&program, &model);
        let main = ir.modules[0]
            .items
            .iter()
            .filter_map(|item| match item {
                ir::SemItem::Routine(routine) if routine.symbol.name == "Main" => Some(routine),
                _ => None,
            })
            .next()
            .expect("Main");

        let origins: Vec<_> = main
            .body
            .iter()
            .filter_map(|stmt| match stmt {
                ir::SemStmt::Assign { value, .. } => match &value.kind {
                    ir::SemExprKind::ArrayDecay(decay) => Some(decay.origin),
                    _ => None,
                },
                ir::SemStmt::Call { call, .. } => match &call.args[0].kind {
                    ir::SemExprKind::ArrayDecay(decay) => Some(decay.origin),
                    _ => None,
                },
                _ => None,
            })
            .collect();

        assert_eq!(
            origins,
            vec![
                ir::SemArrayOrigin::Global,
                ir::SemArrayOrigin::Local,
                ir::SemArrayOrigin::Parameter,
                ir::SemArrayOrigin::Global,
            ]
        );
    }

    #[test]
    fn semantic_ir_array_decay_has_pointer_type() {
        let (program, model) =
            analyze_program_source("BYTE ARRAY data(4) BYTE POINTER p PROC Main() p=data RETURN");
        let ir = ir::lower_program(&program, &model);
        let main = ir.modules[0]
            .items
            .iter()
            .find_map(|item| match item {
                ir::SemItem::Routine(routine) if routine.symbol.name == "Main" => Some(routine),
                _ => None,
            })
            .expect("Main");
        let ir::SemStmt::Assign { value, .. } = &main.body[0] else {
            panic!("expected assignment");
        };
        let ir::SemExprKind::ArrayDecay(decay) = &value.kind else {
            panic!("expected array decay");
        };

        assert_eq!(value.ty, ValueType::pointer_to(fund_value(FundType::Byte)));
        assert_eq!(decay.element_type, fund_value(FundType::Byte));
        assert_eq!(
            decay.pointer_type,
            ValueType::pointer_to(fund_value(FundType::Byte))
        );
    }

    #[test]
    fn semantic_ir_array_decay_uses_expected_fundamental_pointer_type() {
        let (program, model) =
            analyze_program_source("BYTE ARRAY data(4) CARD POINTER p PROC Main() p=data RETURN");
        let ir = ir::lower_program(&program, &model);
        let main = ir.modules[0]
            .items
            .iter()
            .find_map(|item| match item {
                ir::SemItem::Routine(routine) if routine.symbol.name == "Main" => Some(routine),
                _ => None,
            })
            .expect("Main");
        let ir::SemStmt::Assign { value, .. } = &main.body[0] else {
            panic!("expected assignment");
        };
        let ir::SemExprKind::ArrayDecay(decay) = &value.kind else {
            panic!("expected array decay");
        };

        assert_eq!(value.ty, ValueType::pointer_to(fund_value(FundType::Card)));
        assert_eq!(decay.element_type, fund_value(FundType::Byte));
        assert_eq!(
            decay.pointer_type,
            ValueType::pointer_to(fund_value(FundType::Card))
        );
    }

    #[test]
    fn semantic_ir_record_arrays_decay_before_single_record_address_conversion() {
        let (program, model) = analyze_program_source(
            "TYPE Pair=[INT x,y] Pair ARRAY rows(3),fixed(257)=$5001 Pair rec \
             Pair POINTER p PROC Relay(Pair ARRAY arg) p=arg RETURN \
             PROC Main() Pair ARRAY local(3),initialized=[1 2 3 4] \
             p=rows p=fixed p=local p=initialized p=rec Relay(rows) RETURN",
        );
        let semir = ir::lower_program(&program, &model);
        for item in &semir.modules[0].items {
            let ir::SemItem::Routine(routine) = item else {
                continue;
            };
            let origins: &[ir::SemArrayOrigin] = match routine.symbol.name.as_str() {
                "Relay" => &[ir::SemArrayOrigin::Parameter],
                "Main" => &[
                    ir::SemArrayOrigin::Global,
                    ir::SemArrayOrigin::Global,
                    ir::SemArrayOrigin::Local,
                    ir::SemArrayOrigin::Local,
                ],
                _ => continue,
            };
            for (statement, origin) in routine.body.iter().zip(origins) {
                let ir::SemStmt::Assign { value, .. } = statement else {
                    panic!("assignment");
                };
                let ir::SemExprKind::ArrayDecay(decay) = &value.kind else {
                    panic!("record array must decay, not take its descriptor address: {value:?}");
                };
                assert_eq!(decay.origin, *origin);
                assert!(decay.pointer_type.is_record_pointer());
            }
            if routine.symbol.name == "Main" {
                let ir::SemStmt::Assign { value, .. } = &routine.body[4] else {
                    panic!("record assignment");
                };
                assert!(matches!(&value.kind, ir::SemExprKind::ImplicitAddressOf(address)
                    if address.reason == ir::SemImplicitAddressReason::RecordToPointer));
            }
        }
        let nir = crate::nir::lower_program(&semir);
        crate::nir::verify_program(&nir).unwrap();
        crate::nir::optimize_program(&nir).unwrap();
    }

    #[test]
    fn semantic_ir_record_assignment_uses_implicit_address() {
        let (program, model) = analyze_program_source(
            "TYPE Pair=[BYTE tag] Pair rec Pair POINTER p PROC Main() p=rec RETURN",
        );
        let ir = ir::lower_program(&program, &model);
        let main = ir.modules[0]
            .items
            .iter()
            .find_map(|item| match item {
                ir::SemItem::Routine(routine) if routine.symbol.name == "Main" => Some(routine),
                _ => None,
            })
            .expect("Main");
        let ir::SemStmt::Assign { value, .. } = &main.body[0] else {
            panic!("expected assignment");
        };
        let ir::SemExprKind::ImplicitAddressOf(address) = &value.kind else {
            panic!("expected implicit address-of");
        };

        assert_eq!(
            address.reason,
            ir::SemImplicitAddressReason::RecordToPointer
        );
        assert_eq!(
            address.pointer_type,
            ValueType::pointer_to(ValueType {
                base: ValueTypeBase::Named(model.layout.record_for_name("Pair").unwrap().record_type.identity.clone()),
                pointer: false,
            })
        );
    }

    #[test]
    fn semantic_ir_uses_explicit_record_copy_for_array_elements() {
        let (program, model) = analyze_program_source(
            "TYPE Pair=[BYTE tag CARD word] Pair ARRAY table(2) Pair current PROC Main() current=table(1) RETURN",
        );
        let ir = ir::lower_program(&program, &model);
        let main = ir.modules[0]
            .items
            .iter()
            .find_map(|item| match item {
                ir::SemItem::Routine(routine) if routine.symbol.name == "Main" => Some(routine),
                _ => None,
            })
            .expect("Main");
        let ir::SemStmt::RecordCopy {
            destination,
            source,
            size,
            ..
        } = &main.body[0]
        else {
            panic!("expected explicit record copy, got {:#?}", main.body[0]);
        };

        assert!(destination.ty.same_record_family(&source.ty));
        assert_eq!(*size, 3);
        assert!(matches!(
            source.kind,
            ir::SemLValueKind::Index {
                syntax: ir::SemIndexSyntax::Call,
                ..
            }
        ));
    }

    #[test]
    fn semantic_ir_exposes_type_facts_for_exprs_and_places() {
        let (program, model) = analyze_program_source(
            "TYPE Pair=[BYTE tag CARD word] Pair rec Pair POINTER p PROC Main() p=rec p.word=1 RETURN",
        );
        let ir = ir::lower_program(&program, &model);
        let main = ir.modules[0]
            .items
            .iter()
            .find_map(|item| match item {
                ir::SemItem::Routine(routine) if routine.symbol.name == "Main" => Some(routine),
                _ => None,
            })
            .expect("Main");

        let ir::SemStmt::Assign { value, .. } = &main.body[0] else {
            panic!("expected pointer assignment");
        };
        let value_facts = value.type_facts();
        assert_eq!(value_facts.width, Some(2));
        assert!(value_facts.is_pointer);
        assert_eq!(value_facts.record_base.as_deref(), Some("Pair"));
        assert_eq!(
            value_facts.pointee,
            Some(ValueType {
                base: ValueTypeBase::Named(model.layout.record_for_name("Pair").unwrap().record_type.identity.clone()),
                pointer: false,
            })
        );
        assert_eq!(value_facts.pointee_width, None);

        let ir::SemStmt::Assign { target, .. } = &main.body[1] else {
            panic!("expected field assignment");
        };
        let target_facts = target.type_facts();
        assert_eq!(target_facts.width, Some(2));
        assert_eq!(
            target_facts.signedness,
            Some(crate::semantic::ScalarSignedness::Unsigned)
        );
        assert!(!target_facts.is_pointer);

        let dump = ir::format_program(&ir);
        assert!(dump.contains("facts=w2,ptr,to=Pair,record=Pair"));
        assert!(dump.contains("facts=w2,Unsigned"));
    }

    #[test]
    fn semantic_ir_preserves_lexical_scope_ownership_and_resolved_shadowing() {
        let (program, model) = analyze_modern_program_source(
            "PROC Main()\n\
             BYTE value\n\
             BEGIN\n\
               CARD value\n\
               CONST Limit=3\n\
               value=Limit\n\
               BEGIN\n\
                 BYTE value\n\
                 value=2\n\
               END\n\
             END\n\
             value=1\n\
             RETURN\n",
        );
        let semir = ir::lower_program(&program, &model);
        let main = semir.modules[0]
            .items
            .iter()
            .find_map(|item| match item {
                ir::SemItem::Routine(routine) if routine.symbol.name == "Main" => Some(routine),
                _ => None,
            })
            .expect("Main");
        let routine_value = main.locals[0].symbol.id;
        let ir::SemStmt::LexicalBlock {
            scope,
            declarations,
            constants,
            body,
            ..
        } = &main.body[0]
        else {
            panic!("expected outer lexical block");
        };
        assert_eq!(scope.depth, 1);
        assert_eq!(constants.len(), 1);
        let outer_value = declarations[0].symbol.id;
        assert_ne!(outer_value, routine_value);
        let ir::SemStmt::Assign { target, .. } = &body[0] else {
            panic!("expected outer assignment");
        };
        assert!(matches!(
            &target.kind,
            ir::SemLValueKind::Symbol(symbol) if symbol.id == outer_value
        ));

        let ir::SemStmt::LexicalBlock {
            declarations,
            body: nested_body,
            ..
        } = &body[1]
        else {
            panic!("expected nested lexical block");
        };
        let inner_value = declarations[0].symbol.id;
        assert_ne!(inner_value, outer_value);
        let ir::SemStmt::Assign { target, .. } = &nested_body[0] else {
            panic!("expected inner assignment");
        };
        assert!(matches!(
            &target.kind,
            ir::SemLValueKind::Symbol(symbol) if symbol.id == inner_value
        ));

        let ir::SemStmt::Assign { target, .. } = &main.body[1] else {
            panic!("expected routine-scope assignment");
        };
        assert!(matches!(
            &target.kind,
            ir::SemLValueKind::Symbol(symbol) if symbol.id == routine_value
        ));

        let dump = ir::format_program(&semir);
        assert!(dump.contains("lexical-block syntax=0"));
        assert!(dump.contains("lexical-block syntax=1"));
        assert!(dump.contains("Main::block0::value"));
        assert!(dump.contains("Main::block0::block1::value"));
    }

    #[test]
    fn semantic_ir_lexical_block_flow_matches_its_body() {
        let (program, model) =
            analyze_modern_program_source("BYTE FUNC F()\nBEGIN\nRETURN(1)\nEND\n");
        let semir = ir::lower_program(&program, &model);
        let routine = semir.modules[0]
            .items
            .iter()
            .find_map(|item| match item {
                ir::SemItem::Routine(routine) => Some(routine),
                _ => None,
            })
            .unwrap();
        let facts = ir::statement_flow_facts(&routine.body[0]);
        assert!(!facts.may_continue);
        assert!(facts.may_return);
        assert!(facts.always_returns);
        assert!(!facts.contains_loop);
    }

    #[test]
    fn semantic_ir_record_call_argument_uses_implicit_address() {
        let (program, model) = analyze_program_source(
            "TYPE Pair=[BYTE tag] PROC Touch(Pair POINTER p) RETURN Pair rec PROC Main() Touch(rec) RETURN",
        );
        let ir = ir::lower_program(&program, &model);
        let main = ir.modules[0]
            .items
            .iter()
            .find_map(|item| match item {
                ir::SemItem::Routine(routine) if routine.symbol.name == "Main" => Some(routine),
                _ => None,
            })
            .expect("Main");
        let ir::SemStmt::Call { call, .. } = &main.body[0] else {
            panic!("expected call");
        };
        let ir::SemExprKind::ImplicitAddressOf(address) = &call.args[0].kind else {
            panic!("expected implicit address-of");
        };

        assert_eq!(
            address.reason,
            ir::SemImplicitAddressReason::RecordToPointer
        );
    }

    #[test]
    fn semantic_ir_field_refs_carry_field_identity() {
        let (program, model) = analyze_program_source(
            "TYPE Pair=[BYTE tag CARD word] Pair rec BYTE b CARD c PROC Main() b=rec.tag c=rec.word RETURN",
        );
        let pair = model
            .symbols
            .lookup(model.symbols.global_scope(), "Pair")
            .expect("Pair type");
        let tag = model.field_lookup["PAIR"]["TAG"];
        let word = model.field_lookup["PAIR"]["WORD"];
        let ir = ir::lower_program(&program, &model);
        let main = ir.modules[0]
            .items
            .iter()
            .find_map(|item| match item {
                ir::SemItem::Routine(routine) if routine.symbol.name == "Main" => Some(routine),
                _ => None,
            })
            .expect("Main");

        let ir::SemStmt::Assign {
            value: tag_value, ..
        } = &main.body[0]
        else {
            panic!("expected tag assignment");
        };
        let ir::SemExprKind::LValue(tag_place) = &tag_value.kind else {
            panic!("expected tag lvalue");
        };
        let ir::SemLValueKind::Field { field: tag_ref, .. } = &tag_place.kind else {
            panic!("expected tag field");
        };

        assert_eq!(tag_ref.id, Some(tag));
        assert_eq!(tag_ref.owner, Some(pair));
        assert_eq!(tag_ref.offset, Some(0));
        assert_eq!(tag_ref.ty, fund_value(FundType::Byte));

        let ir::SemStmt::Assign {
            value: word_value, ..
        } = &main.body[1]
        else {
            panic!("expected word assignment");
        };
        let ir::SemExprKind::LValue(word_place) = &word_value.kind else {
            panic!("expected word lvalue");
        };
        let ir::SemLValueKind::Field {
            field: word_ref, ..
        } = &word_place.kind
        else {
            panic!("expected word field");
        };

        assert_eq!(word_ref.id, Some(word));
        assert_eq!(word_ref.owner, Some(pair));
        assert_eq!(word_ref.offset, Some(1));
        assert_eq!(word_ref.ty, fund_value(FundType::Card));
    }

    #[test]
    fn semantic_ir_non_error_values_and_places_have_types() {
        let (program, model) = analyze_program_source(
            "TYPE Pair=[BYTE tag CARD word] Pair rec BYTE ARRAY bytes(4) CARD ARRAY words(2) \
             DEFINE STRING=\"CHAR ARRAY\" \
             BYTE b CARD c BYTE POINTER bp CARD POINTER cp \
             PROC Touch(BYTE x CARD y BYTE POINTER p) RETURN PROC Text(STRING s) RETURN \
             BYTE FUNC Pick(BYTE i) RETURN(bytes(i)) \
             PROC Main(BYTE ARRAY param) \
             b=1 c=2 rec.tag=b rec.word=c bp=bytes cp=words bp=param \
             Touch(rec.tag, rec.word, bytes) Text(\"OK\") b=Pick(0) \
             IF rec.tag = b THEN b=bytes(0) FI \
             WHILE b DO b==-1 OD \
             RETURN",
        );
        let ir = ir::lower_program(&program, &model);

        assert_semir_types_complete(&ir);
    }

    #[test]
    fn semantic_analyzer_non_unknown_values_have_types() {
        let model = analyze_source(
            "TYPE Pair=[BYTE tag CARD word] Pair rec BYTE ARRAY bytes(4) CARD ARRAY words(2) \
             DEFINE STRING=\"CHAR ARRAY\" \
             BYTE b CARD c BYTE POINTER bp CARD POINTER cp STRING text(0)=\"OK\" \
             PROC Touch(BYTE x CARD y BYTE POINTER p STRING s) RETURN \
             BYTE FUNC Pick(BYTE i) RETURN(bytes(i)) \
             PROC Main(BYTE ARRAY param) \
             b=1 c=2 rec.tag=b rec.word=c bp=bytes cp=words bp=param \
             Touch(rec.tag, rec.word, bytes, \"HI\") b=Pick(0) b=text(1) \
             IF rec.tag = b THEN b=bytes(0) FI \
             WHILE b DO b==-1 OD \
             RETURN",
        );

        assert_analyzer_value_types_complete(&model);
    }

    #[test]
    fn typed_casts_allow_explicit_pointer_reinterpretation() {
        analyze_source(
            "BYTE FUNC First(CHAR POINTER text) RETURN(text^) \
             PROC Main(BYTE POINTER menu) BYTE c c=First(CHAR POINTER(menu)) RETURN",
        );
    }

    #[test]
    fn typed_casts_allow_routine_data_label_addresses() {
        analyze_source(
            "BYTE FUNC PopUp(BYTE POINTER menu BYTE x BYTE y) RETURN(menu^) \
             PROC delcancel=*() [\"Delete\" 'D \"Cancel\" 'C 0] \
             PROC Main() BYTE c c=PopUp(BYTE POINTER(@delcancel), 1, 4) RETURN",
        );
    }

    #[test]
    fn function_pointers_are_callable_values() {
        analyze_source(
            "PROC Target() RETURN \
             BYTE FUNC Key() RETURN(1) \
             PROC Main() PROC POINTER p BYTE FUNC POINTER key BYTE b \
             p=@Target key=@Key p() b=key() RETURN",
        );
    }

    #[test]
    fn semantic_ir_routine_headers_carry_signatures() {
        let (program, model) = analyze_program_source(
            "DEFINE STRING=\"CHAR ARRAY\" PROC P(BYTE x STRING s) RETURN \
             CARD FUNC F(BYTE x CARD y) RETURN(y)",
        );
        let ir = ir::lower_program(&program, &model);
        let routines: Vec<_> = ir.modules[0]
            .items
            .iter()
            .filter_map(|item| match item {
                ir::SemItem::Routine(routine) => Some(routine),
                _ => None,
            })
            .collect();

        assert_eq!(routines[0].signature.kind, RoutineKind::Proc);
        assert_eq!(
            routines[0].signature.params,
            vec![
                fund_value(FundType::Byte),
                ValueType::pointer_to(fund_value(FundType::Char))
            ]
        );
        assert_eq!(routines[0].signature.return_type, None);

        assert_eq!(
            routines[1].signature.kind,
            RoutineKind::Func {
                return_type: Box::new(fund_type_ref(FundType::Card))
            }
        );
        assert_eq!(
            routines[1].signature.params,
            vec![fund_value(FundType::Byte), fund_value(FundType::Card)]
        );
        assert_eq!(
            routines[1].signature.return_type,
            Some(fund_value(FundType::Card))
        );
        assert_semir_types_complete(&ir);
    }

    #[test]
    fn lowers_semantic_ir_statement_conditions_by_kind() {
        let (program, model) =
            analyze_program_source("PROC Main() BYTE x WHILE x DO IF x=1 THEN EXIT FI OD RETURN");
        let ir = ir::lower_program(&program, &model);
        let main = ir.modules[0]
            .items
            .iter()
            .find_map(|item| match item {
                ir::SemItem::Routine(routine) => Some(routine),
                _ => None,
            })
            .expect("Main");
        let ir::SemStmt::While {
            condition, body, ..
        } = &main.body[0]
        else {
            panic!("expected WHILE");
        };

        assert_eq!(condition.kind, ir::SemConditionKind::NonZeroValue);
        let ir::SemStmt::If { branches, .. } = &body[0] else {
            panic!("expected IF");
        };
        assert_eq!(branches[0].condition.kind, ir::SemConditionKind::Compare);
    }

    #[test]
    fn lowers_two_term_comparison_logic_as_logical_condition() {
        let (program, model) = analyze_program_source(
            "BYTE a,b PROC Main() IF a=1 AND b=2 THEN RETURN FI IF a=1 OR b=2 THEN RETURN FI RETURN",
        );
        let ir = ir::lower_program(&program, &model);
        let main = ir.modules[0]
            .items
            .iter()
            .find_map(|item| match item {
                ir::SemItem::Routine(routine) => Some(routine),
                _ => None,
            })
            .expect("Main");

        for statement in &main.body[..2] {
            let ir::SemStmt::If { branches, .. } = statement else {
                panic!("expected IF");
            };
            assert_eq!(branches[0].condition.kind, ir::SemConditionKind::Logical);
        }
    }

    #[test]
    fn lowers_nested_mixed_comparison_logic_as_logical_condition() {
        let (program, model) = analyze_program_source(
            "BYTE a,b,c,d PROC Main() IF (a=1 OR b=2) AND (c=3 OR d=4) THEN RETURN FI RETURN",
        );
        let ir = ir::lower_program(&program, &model);
        let main = ir.modules[0]
            .items
            .iter()
            .find_map(|item| match item {
                ir::SemItem::Routine(routine) => Some(routine),
                _ => None,
            })
            .expect("Main");
        let ir::SemStmt::If { branches, .. } = &main.body[0] else {
            panic!("expected IF");
        };

        assert_eq!(branches[0].condition.kind, ir::SemConditionKind::Logical);
    }

    #[test]
    fn lowers_semantic_ir_constant_condition_shapes() {
        let (program, model) =
            analyze_program_source("PROC Main() IF 0 THEN RETURN FI IF 1 THEN RETURN FI RETURN");
        let ir = ir::lower_program(&program, &model);
        let main = ir.modules[0]
            .items
            .iter()
            .find_map(|item| match item {
                ir::SemItem::Routine(routine) => Some(routine),
                _ => None,
            })
            .expect("Main");

        let ir::SemStmt::If { branches, .. } = &main.body[0] else {
            panic!("expected first IF");
        };
        assert_eq!(
            branches[0].condition.kind,
            ir::SemConditionKind::ConstantFalse
        );

        let ir::SemStmt::If { branches, .. } = &main.body[1] else {
            panic!("expected second IF");
        };
        assert_eq!(
            branches[0].condition.kind,
            ir::SemConditionKind::ConstantTrue
        );
    }

    #[test]
    fn lowers_semantic_ir_statement_define_entries_individually() {
        let (program, model) = analyze_program_source("PROC Main() DEFINE A=\"1\", B=\"2\" RETURN");
        let ir = ir::lower_program(&program, &model);
        let main = ir.modules[0]
            .items
            .iter()
            .find_map(|item| match item {
                ir::SemItem::Routine(routine) => Some(routine),
                _ => None,
            })
            .expect("Main");

        assert!(matches!(&main.body[0], ir::SemStmt::Define(define) if define.symbol.name == "A"));
        assert!(matches!(&main.body[1], ir::SemStmt::Define(define) if define.symbol.name == "B"));
        assert!(matches!(&main.body[2], ir::SemStmt::Return { .. }));
    }

    #[test]
    fn accepts_assignment_to_routine_names() {
        analyze_source("PROC A() RETURN PROC B() RETURN PROC Main() A=B RETURN");
    }

    #[test]
    fn semantic_ir_lvalues_carry_place_access() {
        let (program, model) =
            analyze_program_source("PROC POINTER p PROC B() RETURN PROC Main() p=@B RETURN");
        let ir = ir::lower_program(&program, &model);
        let main = ir.modules[0]
            .items
            .iter()
            .find_map(|item| match item {
                ir::SemItem::Routine(routine) if routine.symbol.name == "Main" => Some(routine),
                _ => None,
            })
            .expect("Main");
        let ir::SemStmt::Assign { target, .. } = &main.body[0] else {
            panic!("expected assignment");
        };

        assert_eq!(target.access, subject::PlaceAccess::Assignable);
    }

    #[test]
    fn semantic_ir_records_the_last_source_proc_as_a_stable_entry_identity() {
        let (program, model) = analyze_program_source(
            "PROC Main() RETURN PROC Start() RETURN BYTE FUNC Helper() RETURN(0)",
        );
        let mut semir = ir::lower_program(&program, &model);
        let entry = semir.entry_routine.expect("program entry identity");
        assert_eq!(
            semir
                .program_entry_routine()
                .expect("entry routine")
                .symbol
                .name,
            "Start"
        );

        semir.modules[0].items.reverse();
        assert_eq!(semir.entry_routine, Some(entry));
        assert_eq!(
            semir
                .program_entry_routine()
                .expect("entry survives transformed order")
                .symbol
                .name,
            "Start"
        );

        for module in &mut semir.modules {
            module.items.retain(|item| match item {
                ir::SemItem::Routine(routine) => routine.symbol.id == entry,
                _ => true,
            });
        }
        assert_eq!(semir.entry_routine, Some(entry));
        assert_eq!(
            semir
                .program_entry_routine()
                .expect("entry survives pruning unrelated routines")
                .symbol
                .name,
            "Start"
        );
    }

    #[test]
    fn semantic_ir_routines_carry_control_flow_facts() {
        let (program, model) = analyze_program_source(
            "PROC P() BYTE x x=1 BYTE FUNC F(BYTE x) IF x THEN RETURN(1) ELSE RETURN(0) FI PROC L() WHILE 1 DO EXIT OD RETURN",
        );
        let ir = ir::lower_program(&program, &model);
        let routines: Vec<_> = ir.modules[0]
            .items
            .iter()
            .filter_map(|item| match item {
                ir::SemItem::Routine(routine) => Some(routine),
                _ => None,
            })
            .collect();

        assert!(!routines[0].control_flow.always_returns);
        assert!(routines[0].control_flow.may_fall_through);
        assert!(routines[1].control_flow.always_returns);
        assert!(!routines[1].control_flow.may_fall_through);
        assert!(routines[1].control_flow.contains_return);
        assert!(!routines[1].control_flow.contains_loop);
        assert!(routines[2].control_flow.contains_return);
        assert!(routines[2].control_flow.contains_exit);
        assert!(routines[2].control_flow.contains_loop);
        assert_eq!(routines[2].control_flow.max_loop_depth, 1);

        let dump = ir::format_program(&ir);
        assert!(dump.contains(
            "flow always_returns=true may_fall_through=false contains_return=true contains_exit=true contains_loop=true max_loop_depth=1"
        ));
    }

    #[test]
    fn semantic_ir_statement_flow_facts_are_available_without_ast() {
        let (program, model) =
            analyze_program_source("PROC Main() WHILE 1 DO IF 1 THEN EXIT FI OD RETURN");
        let ir = ir::lower_program(&program, &model);
        let main = ir.modules[0]
            .items
            .iter()
            .find_map(|item| match item {
                ir::SemItem::Routine(routine) => Some(routine),
                _ => None,
            })
            .expect("Main");

        let facts = ir::statement_list_flow_facts(&main.body);
        assert!(facts.always_returns);
        assert!(!facts.may_continue);
        assert!(facts.may_return);
        assert!(facts.may_exit_loop);
        assert!(facts.contains_loop);
        assert_eq!(facts.max_loop_depth, 1);

        let while_facts = ir::statement_flow_facts(&main.body[0]);
        assert!(while_facts.may_continue);
        assert!(while_facts.may_exit_loop);
        assert!(while_facts.contains_loop);
    }

    #[test]
    fn semantic_ir_statement_flow_facts_prune_constant_if_branches() {
        let (program, model) = analyze_program_source(
            "PROC Main() BYTE x IF 0 THEN RETURN ELSE x=1 FI IF 1 THEN RETURN ELSE x=2 FI",
        );
        let ir = ir::lower_program(&program, &model);
        let main = ir.modules[0]
            .items
            .iter()
            .find_map(|item| match item {
                ir::SemItem::Routine(routine) => Some(routine),
                _ => None,
            })
            .expect("Main");

        let first_if = ir::statement_flow_facts(&main.body[0]);
        assert!(first_if.may_continue);
        assert!(!first_if.may_return);
        assert!(!first_if.always_returns);

        let second_if = ir::statement_flow_facts(&main.body[1]);
        assert!(!second_if.may_continue);
        assert!(second_if.may_return);
        assert!(second_if.always_returns);
    }

    #[test]
    fn semantic_ir_statement_flow_annotations_mark_unreachable_statements() {
        let (program, model) = analyze_program_source("PROC Main() IF 1 THEN RETURN FI RETURN");
        let ir = ir::lower_program(&program, &model);
        let main = ir.modules[0]
            .items
            .iter()
            .find_map(|item| match item {
                ir::SemItem::Routine(routine) => Some(routine),
                _ => None,
            })
            .expect("Main");

        let annotations = ir::statement_list_flow_annotations(&main.body);
        assert_eq!(annotations.len(), 2);
        assert_eq!(annotations[0].index, 0);
        assert!(annotations[0].reachable);
        assert!(annotations[0].facts.always_returns);
        assert_eq!(annotations[1].index, 1);
        assert!(!annotations[1].reachable);

        let dump = ir::format_program(&ir);
        assert!(dump.contains("unreachable:\n          return"));
    }

    #[test]
    fn subject_expect_expr_loads_places() {
        let (program, mut analyzer) = analyzed_state("BYTE x PROC Main() BYTE y y=x RETURN");
        let routine_scope = analyzer.routine_scopes[0].scope;
        let Item::Routine(routine) = &program.modules[0].items[1] else {
            panic!("expected routine");
        };
        let Stmt::Assign { value, .. } = &routine.body[0] else {
            panic!("expected assignment");
        };

        let expr = analyzer.expect_expr(routine_scope, value, value.span);

        let subject::SemExprKind::Load(place) = expr.kind else {
            panic!("expected place load");
        };
        assert!(matches!(place.kind, subject::SemPlaceKind::Symbol(_)));
    }

    #[test]
    fn subject_call_index_syntax_can_be_a_place() {
        let (program, mut analyzer) = analyzed_state("BYTE ARRAY a(4) PROC Main() a(0)=1 RETURN");
        let routine_scope = analyzer.routine_scopes[0].scope;
        let Item::Routine(routine) = &program.modules[0].items[1] else {
            panic!("expected routine");
        };
        let Stmt::Assign { target, .. } = &routine.body[0] else {
            panic!("expected assignment");
        };

        let place = analyzer.expect_place(routine_scope, target, target.span);

        assert!(matches!(place.kind, subject::SemPlaceKind::Index { .. }));
    }

    #[test]
    fn subject_field_places_carry_field_identity() {
        let (program, mut analyzer) =
            analyzed_state("TYPE Pair=[BYTE tag CARD word] Pair rec PROC Main() rec.word=1 RETURN");
        let pair = analyzer
            .symbols
            .lookup(analyzer.symbols.global_scope(), "Pair")
            .expect("Pair type");
        let word = analyzer.field_lookup["PAIR"]["WORD"];
        let routine_scope = analyzer.routine_scopes[0].scope;
        let Item::Routine(routine) = &program.modules[0].items[2] else {
            panic!("expected routine");
        };
        let Stmt::Assign { target, .. } = &routine.body[0] else {
            panic!("expected assignment");
        };

        let place = analyzer.expect_place(routine_scope, target, target.span);
        let subject::SemPlaceKind::Field { field, .. } = &place.kind else {
            panic!("expected field place");
        };

        assert_eq!(field.id, Some(word));
        assert_eq!(field.owner, Some(pair));
        assert_eq!(field.offset, Some(1));
        assert_eq!(field.ty, fund_value(FundType::Card));
    }

    #[test]
    fn subject_function_call_stays_callable_in_expr_context() {
        let (program, mut analyzer) =
            analyzed_state("BYTE FUNC F() RETURN(1) PROC Main() BYTE y y=F() RETURN");
        let routine_scope = analyzer.routine_scopes[1].scope;
        let Item::Routine(routine) = &program.modules[0].items[1] else {
            panic!("expected routine");
        };
        let Stmt::Assign { value, .. } = &routine.body[0] else {
            panic!("expected assignment");
        };

        let expr = analyzer.expect_expr(routine_scope, value, value.span);

        assert!(matches!(expr.kind, subject::SemExprKind::Call { .. }));
        assert_eq!(expr.ty, fund_value(FundType::Byte));
    }

    #[test]
    fn rejects_user_proc_call_as_value() {
        let err = analyze_source_err("PROC P() RETURN PROC Main() BYTE b b=P() RETURN");
        assert!(
            err.iter().any(|diagnostic| diagnostic
                .message
                .contains("procedure call cannot be used as a value")),
            "expected proc-call-as-value diagnostic, got {err:?}"
        );
    }

    #[test]
    fn rejects_user_proc_call_as_nested_value() {
        let err = analyze_source_err("PROC P() RETURN PROC Main() BYTE b b=P()+1 RETURN");
        assert!(
            err.iter().any(|diagnostic| diagnostic
                .message
                .contains("procedure call cannot be used as a value")),
            "expected proc-call-as-value diagnostic, got {err:?}"
        );
    }

    #[test]
    fn nested_call_value_context_still_validates_arguments() {
        let err = analyze_source_err(
            "BYTE FUNC F(BYTE x) RETURN(x) PROC Main() BYTE b b=F(\"BAD\")+1 RETURN",
        );
        assert!(
            err.iter()
                .any(|diagnostic| diagnostic.message.contains("`F` argument 1 expects")),
            "expected nested call argument diagnostic, got {err:?}"
        );
    }

    #[test]
    fn proc_call_as_value_keeps_explicit_error_type() {
        let tokens = tokenize("PROC P() RETURN PROC Main() BYTE b b=P() RETURN").unwrap();
        let program = parse(&tokens).unwrap();
        let mut analyzer = Analyzer::new();
        analyzer.seed_builtins();
        analyzer.analyze_program(&program);

        let Item::Routine(routine) = &program.modules[0].items[1] else {
            panic!("expected routine");
        };
        let Stmt::Assign { value, .. } = &routine.body[0] else {
            panic!("expected assignment");
        };
        let typed = analyzer
            .expression_observations
            .iter()
            .rev()
            .find(|typed| typed.span == value.span)
            .expect("typed call expression");

        assert_eq!(typed.class, ExprClass::Value);
        assert_eq!(typed.ty, Some(ValueType::error()));
        assert!(analyzer.diagnostics.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("procedure call cannot be used as a value")
        }));
    }

    #[test]
    fn rejects_builtin_proc_call_as_value() {
        let err = analyze_source_err("BYTE b PROC Main() b=PrintE(\"X\") RETURN");
        assert!(
            err.iter().any(|diagnostic| diagnostic
                .message
                .contains("procedure call cannot be used as a value")),
            "expected proc-call-as-value diagnostic, got {err:?}"
        );
    }

    #[test]
    fn rejects_known_incompatible_return_type() {
        let err = analyze_source_err("BYTE FUNC F() RETURN(256)");
        assert!(err[0].message.contains("cannot return"));
    }

    #[test]
    fn allows_known_widening_return_type() {
        analyze_source("CARD FUNC F() RETURN(255)");
    }

    #[test]
    fn layout_queries_require_complete_static_operands() {
        let errors = analyze_source_err(
            "BYTE ARRAY values CARD result PROC Main() result=ELEMENTS(values) RETURN",
        );
        assert!(errors.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("unsized or pointer-backed array")
        }));

        let errors = analyze_source_err("CARD result PROC Main() result=SIZEOF(1) RETURN");
        assert!(errors.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("expects a type or addressable object")
        }));

        let errors = analyze_source_err(
            "TYPE Pair=[BYTE tag] CARD result PROC Main() result=OFFSETOF(Pair,missing) RETURN",
        );
        assert!(
            errors
                .iter()
                .any(|diagnostic| diagnostic.message.contains("has no field `missing`"))
        );
    }

    #[test]
    fn comparison_values_require_modern_in_every_value_context() {
        for body in [
            "result=(x<j)",
            "word=(x<j)",
            "result=(x<j)+1",
            "result=BYTE(x<j)",
            "result=(x<j AND j<255)",
            "result=(x<j) XOR (j=0)",
            "result=Id(x<j)",
            "data(x<j)=7",
            "result==+(x<j)",
            "IF Id(x<j) THEN result=1 FI",
            "IF (x<j)+1 THEN result=1 FI",
            "IF (x<j)=1 THEN result=1 FI",
        ] {
            let source = format!(
                "INT x BYTE j,result CARD word BYTE ARRAY data(2) \
                 BYTE FUNC Id(BYTE a) RETURN(a) PROC Main() {body} RETURN"
            );
            let errors = analyze_source_err(&source);
            assert!(
                errors
                    .iter()
                    .any(|error| error.message == "comparison values require the modern profile"),
                "{body}: {errors:?}"
            );
            analyze_modern_source(&source);
        }
        let source = "INT x BYTE j BYTE FUNC Less() RETURN(x<j) PROC Main() RETURN";
        assert!(
            analyze_source_err(source)
                .iter()
                .any(|error| error.message == "comparison values require the modern profile")
        );
        analyze_modern_source(source);
        // This gate precedes constant folding, including CONST definitions.
        let source = "CONST Less=(1<2) PROC Main() RETURN";
        assert!(
            analyze_source_err(source)
                .iter()
                .any(|error| error.message == "comparison values require the modern profile")
        );
        analyze_modern_source(source);
    }

    #[test]
    fn compatibility_keeps_comparisons_in_conditional_contexts() {
        analyze_source(
            "INT x BYTE j,result PROC Main() \
             IF x<j AND j<255 OR x=0 THEN result=1 FI \
             WHILE x<j DO x==+1 OD DO x==-1 UNTIL x<=j OD RETURN",
        );
    }

    #[test]
    fn modern_constant_comparisons_use_operand_promotion_and_byte_results() {
        for (expr, expected) in [
            ("1<2", 1),
            ("1<=1", 1),
            ("2>1", 1),
            ("1>=2", 0),
            ("1=1", 1),
            ("1#1", 0),
            ("INT($8000)<INT($7FFF)", 1),
            ("INT($FFFF)<BYTE(255)", 1),
            ("INT($FFFF)<CARD(1)", 0),
            ("CARD($FFFF)=INT(-1)", 1),
            ("(1<2) OR 2", 3),
        ] {
            let model = analyze_modern_source(&format!("CONST Answer=({expr}) PROC Main() RETURN"));
            let id = model
                .symbols
                .lookup(model.symbols.global_scope(), "Answer")
                .unwrap();
            assert_eq!(
                model.constants[&id],
                ConstValue {
                    ty: ScalarType::Byte,
                    bits: expected,
                },
                "{expr}"
            );
        }
    }

    fn analyze_source(source: &str) -> SemanticModel {
        analyze_program_source(source).1
    }

    fn analyze_modern_source(source: &str) -> SemanticModel {
        analyze_modern_program_source(source).1
    }

    fn analyze_source_target(source: &str, target: TargetId) -> SemanticModel {
        let tokens = tokenize(source).unwrap();
        let program = parse(&tokens).unwrap();
        analyze_with_options(&program, SemanticOptions::modern().with_target(target)).unwrap()
    }

    fn analyze_program_source(source: &str) -> (Program, SemanticModel) {
        let tokens = tokenize(source).unwrap();
        let program = parse(&tokens).unwrap();
        let model = analyze(&program).unwrap();
        (program, model)
    }

    fn analyze_modern_program_source(source: &str) -> (Program, SemanticModel) {
        let tokens = tokenize(source).unwrap();
        let program = parse(&tokens).unwrap();
        let model = analyze_with_options(&program, SemanticOptions::modern()).unwrap();
        (program, model)
    }

    fn routine_by_name<'a>(program: &'a Program, name: &str) -> &'a Routine {
        program.modules[0]
            .items
            .iter()
            .find_map(|item| match item {
                Item::Routine(routine) if routine.name.eq_ignore_ascii_case(name) => Some(routine),
                _ => None,
            })
            .expect("routine")
    }

    fn analyzed_state(source: &str) -> (Program, Analyzer) {
        let tokens = tokenize(source).unwrap();
        let program = parse(&tokens).unwrap();
        let mut analyzer = Analyzer::new();
        analyzer.seed_builtins();
        analyzer.analyze_program(&program);
        assert!(
            analyzer.diagnostics.is_empty(),
            "{:?}",
            analyzer.diagnostics
        );
        (program, analyzer)
    }

    fn analyze_source_err(source: &str) -> Vec<Diagnostic> {
        let tokens = tokenize(source).unwrap();
        let program = parse(&tokens).unwrap();
        analyze(&program).unwrap_err()
    }

    fn analyze_modern_source_err(source: &str) -> Vec<Diagnostic> {
        let tokens = tokenize(source).unwrap();
        let program = parse(&tokens).unwrap();
        analyze_with_options(&program, SemanticOptions::modern()).unwrap_err()
    }

    fn analyze_named_sources(sources: &[(&str, &str)]) -> SemanticModel {
        let compilation = load_named_sources(sources);
        analyze_compilation(&compilation)
            .unwrap_or_else(|diagnostics| panic!("named-module analysis failed: {diagnostics:#?}"))
    }

    fn analyze_named_sources_err(sources: &[(&str, &str)]) -> Vec<Diagnostic> {
        let compilation = load_named_sources(sources);
        analyze_compilation(&compilation).unwrap_err()
    }

    fn load_named_sources(sources: &[(&str, &str)]) -> LoadedCompilation {
        let root = SourceOrigin::host("project/main.act");
        let mut provider = InMemorySourceProvider::default();
        for (path, source) in sources {
            provider.insert(SourceOrigin::host(*path), source.as_bytes().to_vec());
        }
        load_compilation_from_provider(root, &provider, &ModuleLoadOptions::default())
            .unwrap_or_else(|diagnostics| panic!("named-module loading failed: {diagnostics:#?}"))
    }

    fn named_module<'a>(model: &'a SemanticModel, path: &str) -> &'a SemanticModuleScope {
        model
            .modules
            .iter()
            .find(|module| module.path.display_name().eq_ignore_ascii_case(path))
            .unwrap_or_else(|| panic!("missing semantic module {path}"))
    }

    fn assert_analyzer_value_types_complete(model: &SemanticModel) {
        for expr in &model.expression_observations {
            match expr.class {
                ExprClass::Value | ExprClass::LValue | ExprClass::Condition => {
                    assert!(
                        expr.ty.is_some(),
                        "semantic analyzer {:?} expression lacks type at {:?}",
                        expr.class,
                        expr.span
                    );
                }
                ExprClass::Unknown | ExprClass::Callable => {}
            }
        }
    }

    fn assert_semir_types_complete(program: &ir::SemProgram) {
        for module in &program.modules {
            for item in &module.items {
                match item {
                    ir::SemItem::Declaration(decl) => assert_semir_declaration_types(decl),
                    ir::SemItem::Routine(routine) => {
                        assert_semir_routine_header_types(routine);
                        for local in &routine.locals {
                            assert_semir_declaration_types(local);
                        }
                        assert_semir_stmt_list_types(&routine.body);
                    }
                    ir::SemItem::Statement(stmt) => assert_semir_stmt_types(stmt),
                    ir::SemItem::Data(_)
                    | ir::SemItem::Define(_)
                    | ir::SemItem::Const(_)
                    | ir::SemItem::Include(_)
                    | ir::SemItem::Set(_)
                    | ir::SemItem::Unsupported { .. } => {}
                }
            }
        }
    }

    fn assert_semir_routine_header_types(routine: &ir::SemRoutine) {
        let param_types: Vec<_> = routine
            .params
            .iter()
            .map(|param| match param.storage {
                ir::SemParamStorage::Value => param.ty.value.clone(),
                ir::SemParamStorage::Array => ValueType::pointer_to(param.ty.value.clone()),
            })
            .collect();
        for param in &routine.params {
            match param.storage {
                ir::SemParamStorage::Value => {
                    assert_eq!(
                        param.array_type, None,
                        "scalar SemIR param should not carry an array type for {}",
                        param.symbol.name
                    );
                }
                ir::SemParamStorage::Array => {
                    let array_type = param.array_type.as_ref().unwrap_or_else(|| {
                        panic!(
                            "array SemIR param lacks array type for {}",
                            param.symbol.name
                        )
                    });
                    assert_eq!(*array_type.element, param.ty.value);
                    assert_eq!(
                        array_type.pointer_type(),
                        ValueType::pointer_to(param.ty.value.clone())
                    );
                }
            }
        }
        assert_eq!(
            routine.signature.params, param_types,
            "SemIR routine signature params disagree with lowered params for {}",
            routine.symbol.name
        );
        assert_eq!(
            routine.callable_type.params, param_types,
            "SemIR routine callable params disagree with lowered params for {}",
            routine.symbol.name
        );

        match (&routine.signature.kind, &routine.signature.return_type) {
            (RoutineKind::Proc, None) => {
                assert_eq!(routine.symbol.class, SymbolClass::Proc);
                assert_eq!(routine.symbol.ty, None);
                assert_eq!(routine.callable_type.kind, RoutineKind::Proc);
                assert_eq!(routine.callable_type.return_type, None);
            }
            (RoutineKind::Func { return_type }, Some(signature_return)) => {
                assert_eq!(Some(return_type.clone()), signature_return.routine_result_type());
                assert_eq!(routine.symbol.class, SymbolClass::Func);
                assert_eq!(routine.symbol.ty.as_ref(), Some(signature_return));
                assert_eq!(routine.callable_type.kind, routine.signature.kind);
                assert_eq!(
                    routine.callable_type.return_type.as_ref(),
                    Some(signature_return)
                );
            }
            _ => panic!(
                "SemIR routine signature return type is inconsistent for {}",
                routine.symbol.name
            ),
        }
    }

    fn assert_semir_declaration_types(decl: &ir::SemDeclaration) {
        if let ir::SemDeclarationStorage::Array { array_type, .. } = &decl.storage {
            assert_eq!(
                *array_type.element, decl.ty.value,
                "SemIR array declaration element type disagrees with declaration type for {}",
                decl.symbol.name
            );
            assert_eq!(
                array_type.pointer_type(),
                ValueType::pointer_to(decl.ty.value.clone()),
                "SemIR array declaration pointer type disagrees with declaration type for {}",
                decl.symbol.name
            );
        }
        assert_semir_storage_types(&decl.storage);
        if let Some(initializer) = &decl.initializer {
            assert_semir_value_expr_typed(initializer);
        }
    }

    fn assert_semir_storage_types(storage: &ir::SemDeclarationStorage) {
        match storage {
            ir::SemDeclarationStorage::Enum { enum_type } => {
                assert!(!enum_type.members.is_empty());
                assert!(enum_type.members.len() <= 256);
            }
            ir::SemDeclarationStorage::Scalar => {}
            ir::SemDeclarationStorage::Array { length, .. } => {
                if let Some(length) = length {
                    assert_semir_value_expr_typed(length);
                }
            }
            ir::SemDeclarationStorage::Type {
                record_type,
                fields,
            }
            | ir::SemDeclarationStorage::Record {
                record_type,
                fields,
            } => {
                assert_eq!(
                    record_type.fields.len(),
                    fields.len(),
                    "SemIR record type field count disagrees with lowered fields for {}",
                    record_type.name
                );
                for field in fields {
                    let typed_field = record_type
                        .field(&field.name)
                        .unwrap_or_else(|| panic!("missing field {} in RecordType", field.name));
                    assert_eq!(typed_field.id, field.id);
                    assert_eq!(typed_field.ty, field.ty.value);
                    assert_eq!(Some(typed_field.offset), field.offset);
                    assert_semir_storage_types(&field.storage);
                }
            }
        }
    }

    fn assert_semir_stmt_list_types(stmts: &[ir::SemStmt]) {
        for stmt in stmts {
            assert_semir_stmt_types(stmt);
        }
    }

    fn assert_semir_stmt_types(stmt: &ir::SemStmt) {
        match stmt {
            ir::SemStmt::Case { selector, arms, .. } => {
                assert_semir_value_expr_typed(selector);
                for arm in arms {
                    for condition in arm.conditions() { assert_semir_condition_types(condition); }
                    assert_semir_stmt_list_types(arm.preparation());
                    assert_semir_stmt_list_types(&arm.body);
                }
            }
            ir::SemStmt::LexicalBlock {
                declarations, body, ..
            } => {
                for declaration in declarations {
                    assert_semir_storage_types(&declaration.storage);
                    if let Some(initializer) = &declaration.initializer {
                        assert_semir_value_expr_typed(initializer);
                    }
                }
                assert_semir_stmt_list_types(body);
            }
            ir::SemStmt::Define(_)
            | ir::SemStmt::Exit { .. }
            | ir::SemStmt::MachineBlock { .. }
            | ir::SemStmt::InlineAsm { .. } => {}
            ir::SemStmt::Return { value, .. } => {
                if let Some(value) = value {
                    assert_semir_value_expr_typed(value);
                }
            }
            ir::SemStmt::Assign { target, value, .. } => {
                assert_semir_lvalue_typed(target);
                assert_semir_value_expr_typed(value);
            }
            ir::SemStmt::RecordCopy {
                destination,
                source,
                size,
                ..
            } => {
                assert_semir_lvalue_typed(destination);
                assert_semir_lvalue_typed(source);
                assert!(*size > 0);
            }
            ir::SemStmt::CompoundAssign { target, value, .. } => {
                assert_semir_lvalue_typed(target);
                assert_semir_value_expr_typed(value);
            }
            ir::SemStmt::Call { call, .. } => assert_semir_call_types(call),
            ir::SemStmt::If {
                branches,
                else_body,
                ..
            } => {
                for branch in branches {
                    assert_semir_condition_types(&branch.condition);
                    assert_semir_stmt_list_types(&branch.body);
                }
                assert_semir_stmt_list_types(else_body);
            }
            ir::SemStmt::While {
                condition, body, ..
            } => {
                assert_semir_condition_types(condition);
                assert_semir_stmt_list_types(body);
            }
            ir::SemStmt::DoUntil {
                body, condition, ..
            } => {
                assert_semir_stmt_list_types(body);
                if let Some(condition) = condition {
                    assert_semir_condition_types(condition);
                }
            }
            ir::SemStmt::For {
                target,
                start,
                end,
                step,
                body,
                ..
            } => {
                assert_semir_lvalue_typed(target);
                assert_semir_value_expr_typed(start);
                assert_semir_value_expr_typed(end);
                if let Some(step) = step {
                    assert_semir_value_expr_typed(step);
                }
                assert_semir_stmt_list_types(body);
            }
            ir::SemStmt::Unsupported { .. } | ir::SemStmt::Fault { .. } => {}
        }
    }

    fn assert_semir_condition_types(condition: &ir::SemCondition) {
        assert_ne!(condition.kind, ir::SemConditionKind::Unknown);
        assert_semir_value_expr_typed(&condition.expr);
    }

    fn assert_semir_call_types(call: &ir::SemCall) {
        assert_eq!(
            call.return_type, call.callable_type.return_type,
            "SemIR call return type disagrees with callable type for {:?}",
            call.callee
        );
        if !call.callable_type.params.is_empty() {
            assert_eq!(
                call.args.len(),
                call.callable_type.params.len(),
                "SemIR call argument count disagrees with callable type for {:?}",
                call.callee
            );
        }
        for arg in &call.args {
            assert_semir_value_expr_typed(arg);
        }
    }

    fn assert_semir_value_expr_typed(expr: &ir::SemExpr) {
        match &expr.kind {
            ir::SemExprKind::Missing
            | ir::SemExprKind::Raw(_)
            | ir::SemExprKind::InitializerList(_)
            | ir::SemExprKind::UnresolvedName(_) => return,
            ir::SemExprKind::Call(call) if call.return_type.is_none() => {
                assert_semir_call_types(call);
                return;
            }
            _ => {}
        }

        assert!(
            !expr.ty.is_error(),
            "SemIR expression has error type: {:?}",
            expr.kind
        );

        match &expr.kind {
            ir::SemExprKind::Missing
            | ir::SemExprKind::Raw(_)
            | ir::SemExprKind::InitializerList(_)
            | ir::SemExprKind::UnresolvedName(_)
            | ir::SemExprKind::CurrentLocation
            | ir::SemExprKind::Literal(_) => {}
            ir::SemExprKind::Symbol(symbol) => {
                if let Some(symbol_ty) = &symbol.ty {
                    assert_eq!(&expr.ty, symbol_ty);
                }
            }
            ir::SemExprKind::LValue(lvalue) => {
                assert_eq!(expr.ty, lvalue.ty);
                assert_semir_lvalue_typed(lvalue);
            }
            ir::SemExprKind::AddressOf(lvalue) => {
                assert_eq!(expr.ty, ValueType::pointer_to(lvalue.ty.clone()));
                assert_semir_lvalue_typed(lvalue);
            }
            ir::SemExprKind::AddressOfSymbol(_) => {
                assert!(expr.ty.as_callable_pointer().is_some());
            }
            ir::SemExprKind::ImplicitAddressOf(address) => {
                assert!(!address.pointer_type.is_error());
                assert_eq!(expr.ty, address.pointer_type);
                assert_eq!(address.pointer_type.pointee_type(), address.place.ty);
                match address.reason {
                    ir::SemImplicitAddressReason::RecordToPointer => {
                        assert!(address.place.ty.is_record());
                        assert!(address.pointer_type.is_record_pointer());
                        assert!(address.place.ty.same_record_family(&address.pointer_type));
                    }
                }
                assert_semir_lvalue_typed(&address.place);
            }
            ir::SemExprKind::ArrayDecay(decay) => {
                assert!(!decay.element_type.is_error());
                assert!(!decay.pointer_type.is_error());
                assert_eq!(expr.ty, decay.pointer_type);
                assert!(
                    decay.pointer_type == ValueType::pointer_to(decay.element_type.clone())
                        || decay.pointer_type.pointer
                            && matches!(decay.pointer_type.base, ValueTypeBase::Fund(_))
                            && matches!(decay.element_type.base, ValueTypeBase::Fund(_))
                );
                assert_eq!(decay.array.ty, decay.element_type);
                assert_semir_lvalue_typed(&decay.array);
            }
            ir::SemExprKind::Cast { ty, expr: inner } => {
                assert_eq!(&expr.ty, ty);
                assert_semir_value_expr_typed(inner);
            }
            ir::SemExprKind::Unary { expr, .. } => assert_semir_value_expr_typed(expr),
            ir::SemExprKind::Prepared { statements, value } => {
                assert_semir_stmt_list_types(statements);
                assert_semir_value_expr_typed(value);
            }
            ir::SemExprKind::IfValue(selection) => {
                for child in selection.expressions() {
                    assert_semir_value_expr_typed(child);
                }
            }
            ir::SemExprKind::CaseValue(selection) => {
                for statements in selection.statement_lists() {
                    assert_semir_stmt_list_types(statements);
                }
                for child in selection.expressions() {
                    assert_semir_value_expr_typed(child);
                }
            }
            ir::SemExprKind::Binary { left, right, .. } => {
                assert_semir_value_expr_typed(left);
                assert_semir_value_expr_typed(right);
            }
            ir::SemExprKind::Call(call) => {
                if let Some(return_type) = &call.return_type {
                    assert_eq!(&expr.ty, return_type);
                }
                assert_semir_call_types(call);
            }
        }
    }

    fn assert_semir_lvalue_typed(lvalue: &ir::SemLValue) {
        if matches!(lvalue.kind, ir::SemLValueKind::UnresolvedName(_)) {
            return;
        }
        assert!(
            !lvalue.ty.is_error(),
            "SemIR lvalue has error type: {:?}",
            lvalue.kind
        );

        match &lvalue.kind {
            ir::SemLValueKind::Symbol(symbol) => {
                if let Some(symbol_ty) = &symbol.ty {
                    assert_eq!(&lvalue.ty, symbol_ty);
                }
            }
            ir::SemLValueKind::UnresolvedName(_) => {}
            ir::SemLValueKind::Deref { pointer } => {
                assert!(pointer.ty.is_pointer());
                assert_eq!(lvalue.ty, pointer.ty.pointee_type());
                assert_semir_value_expr_typed(pointer);
            }
            ir::SemLValueKind::Index {
                base,
                index,
                element_type,
                ..
            } => {
                assert!(!element_type.is_error());
                assert_eq!(&lvalue.ty, element_type);
                assert_semir_value_expr_typed(base);
                assert_semir_value_expr_typed(index);
            }
            ir::SemLValueKind::MultiIndex(index) => {
                assert_eq!(lvalue.ty, index.element_type);
                assert_eq!(index.coordinates.len(), index.shape.rank());
                assert_semir_value_expr_typed(&index.base);
                for coordinate in &index.coordinates { assert_semir_value_expr_typed(coordinate); }
            }
            ir::SemLValueKind::Field { base, field } => {
                assert_eq!(lvalue.ty, field.ty);
                assert!(base.ty.has_record_base());
                assert_semir_lvalue_typed(base);
            }
        }
    }
}
