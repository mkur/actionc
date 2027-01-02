use crate::asm6502::InlineAsmProgram;
use crate::lexer::NumberLiteral;
use crate::source::Span;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    /// Retained as declaration regions for compatibility with the existing
    /// semantic and code-generation pipeline. Named files always have one.
    pub modules: Vec<Module>,
    pub source_kind: SourceUnitKind,
    /// Optional source-selected placement for the emitted program segment.
    /// This is program metadata, not an executable top-level item.
    pub origin: Option<OrgDirective>,
    /// Pipelines are ordinary calls after parsing. Keep the first use for
    /// the semantic profile diagnostic, including in unused declarations.
    pub first_pipeline: Option<Span>,
}

impl Program {
    pub fn legacy(modules: Vec<Module>) -> Self {
        Self::legacy_with_origin(modules, None)
    }

    pub fn legacy_with_origin(modules: Vec<Module>, origin: Option<OrgDirective>) -> Self {
        Self {
            modules,
            source_kind: SourceUnitKind::Legacy,
            first_pipeline: None,
            origin,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceUnitKind {
    Legacy,
    Named(NamedModuleDecl),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedModuleDecl {
    pub path: ModulePath,
    pub uses: Vec<UseDecl>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UseDecl {
    pub path: ModulePath,
    /// The explicit or default alias. `USE ALL FROM` clauses have no alias.
    pub alias: Option<String>,
    pub all: bool,
    pub selected_type: Option<String>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModulePath {
    pub components: Vec<String>,
    pub canonical_components: Vec<String>,
    pub span: Span,
}

/// A source-level symbol reference which may be qualified through a `USE`d
/// module alias. Keeping components separate prevents later compiler stages
/// from rediscovering namespace meaning by splitting display strings.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct QualifiedName {
    pub components: Vec<String>,
    text: String,
}

impl QualifiedName {
    pub fn simple(name: impl Into<String>) -> Self {
        let name = name.into();
        Self {
            components: vec![name.clone()],
            text: name,
        }
    }

    pub fn new(components: Vec<String>) -> Self {
        debug_assert!(!components.is_empty());
        let text = components.join(".");
        Self { components, text }
    }

    pub fn display_name(&self) -> &str {
        &self.text
    }

    pub fn simple_name(&self) -> Option<&str> {
        (self.components.len() == 1).then(|| self.components[0].as_str())
    }

    pub fn module_member(&self) -> Option<(&str, &str)> {
        (self.components.len() == 2)
            .then(|| (self.components[0].as_str(), self.components[1].as_str()))
    }
}

impl std::ops::Deref for QualifiedName {
    type Target = str;

    fn deref(&self) -> &Self::Target {
        &self.text
    }
}

impl std::fmt::Display for QualifiedName {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.text.fmt(formatter)
    }
}

impl PartialEq<str> for QualifiedName {
    fn eq(&self, other: &str) -> bool {
        self.text == other
    }
}

impl PartialEq<&str> for QualifiedName {
    fn eq(&self, other: &&str) -> bool {
        self.text == *other
    }
}

impl From<String> for QualifiedName {
    fn from(name: String) -> Self {
        Self::simple(name)
    }
}

impl From<&str> for QualifiedName {
    fn from(name: &str) -> Self {
        Self::simple(name)
    }
}

impl ModulePath {
    pub fn new(components: Vec<String>, span: Span) -> Self {
        let canonical_components = components
            .iter()
            .map(|component| component.to_ascii_lowercase())
            .collect();
        Self {
            components,
            canonical_components,
            span,
        }
    }

    pub fn display_name(&self) -> String {
        self.components.join(".")
    }

    pub fn canonical_name(&self) -> String {
        self.canonical_components.join(".")
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    #[default]
    Private,
    Public,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Module {
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    Data(DataDecl),
    Define(DefineDecl),
    Include(IncludeDirective),
    Set(SetDirective),
    Declaration(Decl),
    Routine(Routine),
    Generator(Generator),
    Statement(Stmt),
    Unsupported { span: Span, note: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataDecl {
    pub name: String,
    pub visibility: Visibility,
    pub initializer: DataInitializer,
    pub span: Span,
}

/// Future compile-time generators can produce the same data as this literal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DataInitializer {
    Literal(Vec<MachineItem>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefineDecl {
    pub entries: Vec<DefineEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefineEntry {
    pub name: String,
    pub value: String,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncludeDirective {
    pub path: String,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrgDirective {
    pub address: Expr,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetDirective {
    pub address: Expr,
    pub value: Expr,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decl {
    Var(VarDecl),
    Const(ConstDecl),
    Type(TypeDecl),
    Record(RecordDecl),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConstDecl {
    pub visibility: Visibility,
    pub declared_type: Option<ConstDeclaredType>,
    pub entries: Vec<ConstEntry>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConstDeclaredType {
    Fund(FundType),
    Named(QualifiedName),
    Real,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConstEntry {
    pub name: String,
    pub value: Expr,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VarDecl {
    pub visibility: Visibility,
    pub qualifiers: VarQualifiers,
    pub ty: TypeRef,
    pub storage: VarStorage,
    pub entries: Vec<DeclEntry>,
    pub span: Span,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct VarQualifiers {
    pub is_const_array: bool,
    pub is_volatile: bool,
    pub is_own: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclEntry {
    pub name: String,
    pub size: Option<Expr>,
    /// Rank >= 2 bounds; mutually exclusive with the legacy single size.
    pub dimensions: Vec<Expr>,
    /// Address of element zero for an initialized AT array.
    pub placement: Option<Expr>,
    pub initializer: Option<Expr>,
    pub span: Span,
}

impl DeclEntry {
    pub(crate) fn has_unbounded_list(&self) -> bool {
        self.size.is_none()
            && self.dimensions.is_empty()
            && matches!(
                self.initializer.as_ref().map(|expr| &expr.kind),
                Some(ExprKind::InitializerList(_))
            )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeDecl {
    pub visibility: Visibility,
    pub name: String,
    pub parameters: Vec<GenericParameter>,
    pub definition: TypeDefinition,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenericParameter {
    pub constant: Option<FundType>,
    pub name: String,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GenericArgumentKind {
    /// A simple name can also denote a constant. The formal decides.
    Type(TypeRef),
    Constant(Box<Expr>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenericArgument {
    pub kind: GenericArgumentKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypeDefinition {
    Alias(TypeRef),
    Record(Vec<VarDecl>),
    Union(Vec<VarDecl>),
    Enum(Vec<EnumMember>),
    Variant(Vec<VariantAlternative>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariantAlternative {
    pub name: String,
    pub fields: Vec<VarDecl>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumMember {
    pub name: String,
    pub value: Option<Expr>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordDecl {
    pub visibility: Visibility,
    pub name: String,
    pub fields: Vec<VarDecl>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeRef {
    pub base: TypeBase,
    pub pointer: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallableTypeRef {
    pub kind: RoutineKind,
    pub params: Vec<CallableParamTypeRef>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallableParamTypeRef {
    pub ty: TypeRef,
    pub storage: VarStorage,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypeBase {
    Fund(FundType),
    /// Compiler-internal carrier for the modern semantic native REAL type.
    /// The parser never constructs this variant; the SemIR-to-classic bridge
    /// uses it so classic code generation does not rediscover the type from an
    /// identifier spelling.
    NativeReal,
    Named(QualifiedName),
    Applied { definition: QualifiedName, arguments: Vec<GenericArgument> },
    Callable(Box<CallableTypeRef>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VarStorage {
    Plain,
    Array,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Generator {
    pub visibility: Visibility,
    pub result: FundType,
    pub name: String,
    pub params: Vec<VarDecl>,
    pub locals: Vec<Decl>,
    pub body: Vec<Stmt>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Routine {
    pub parameters: Vec<GenericParameter>,
    pub inline: crate::routine_options::InlineHint,
    pub visibility: Visibility,
    /// A signature-only callable whose implementation is selected by the
    /// compiler's runtime binding stage.
    pub is_external: bool,
    pub kind: RoutineKind,
    pub name: String,
    pub system_address: Option<Expr>,
    pub params: Vec<VarDecl>,
    pub locals: Vec<Decl>,
    pub body: Vec<Stmt>,
    pub annotations: Vec<ActioncAnnotation>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActioncAnnotation {
    ReturnsAEqualsA0,
    AbiInputsOnly { fingerprint: u64 },
    Reviewed6502 { fingerprint: u64 },
    OrdinaryAbiInputs,
    PhysicalAbiInputs,
    PreservesVia { vector: String, ranges: Vec<AnnotationZeroPageRange> },
    InstalledCallback { vector: String, fingerprint: u64, ranges: Vec<AnnotationZeroPageRange> },
    DefinesOnReturn(std::collections::BTreeSet<u8>),
    IndirectWriteRange(AnnotationAddressRange),
    Buffer(crate::callee6502::ArgumentBuffer),
    ReadsOnly(Vec<crate::callee6502::DataRange<String>>),
    WritesOnly(Vec<crate::callee6502::DataRange<String>>),
    DebugProfileCompat,
    Preserves {
        registers: AnnotationRegisterSet,
        zero_page: AnnotationZeroPageRanges,
    },
    Clobbers {
        registers: AnnotationRegisterSet,
        zero_page: AnnotationZeroPageRanges,
    },
    Writes {
        addresses: AnnotationAddressRanges,
    },
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct AnnotationRegisterSet {
    pub a: bool,
    pub x: bool,
    pub y: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnnotationRegister {
    A,
    X,
    Y,
}

impl AnnotationRegisterSet {
    pub fn iter(self) -> impl Iterator<Item = AnnotationRegister> {
        [
            self.a.then_some(AnnotationRegister::A),
            self.x.then_some(AnnotationRegister::X),
            self.y.then_some(AnnotationRegister::Y),
        ]
        .into_iter()
        .flatten()
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AnnotationZeroPageRanges {
    pub ranges: [Option<AnnotationZeroPageRange>; 8],
    pub symbols: Vec<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AnnotationAddressRanges {
    pub ranges: [Option<AnnotationAddressRange>; 8],
    pub symbols: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnnotationZeroPageRange {
    pub start: u8,
    pub end: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnnotationAddressRange {
    pub start: u16,
    pub end: u16,
}

impl AnnotationZeroPageRanges {
    pub fn push(&mut self, range: AnnotationZeroPageRange) -> bool {
        if let Some(slot) = self.ranges.iter_mut().find(|slot| slot.is_none()) {
            *slot = Some(range);
            true
        } else {
            false
        }
    }
}

impl AnnotationAddressRanges {
    pub fn push(&mut self, range: AnnotationAddressRange) -> bool {
        if let Some(slot) = self.ranges.iter_mut().find(|slot| slot.is_none()) {
            *slot = Some(range);
            true
        } else {
            false
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoutineKind {
    Proc,
    Func { return_type: Box<TypeRef> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FundType {
    Byte,
    Card,
    Char,
    Int,
    LongInt,
    LongCard,
    Address,
    Size,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LexicalBlockSyntaxId(pub u32);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stmt {
    Handler {
        syntax_id: LexicalBlockSyntaxId,
        error_type: TypeRef,
        name: String,
        body: Box<Stmt>,
        span: Span,
    },
    Check { expr: Expr, span: Span },
    /// Opens variant constructors for the remaining lexical statement list.
    UseVariant {
        syntax_id: LexicalBlockSyntaxId,
        target: QualifiedName,
        span: Span,
    },
    /// Compiler projection only; no source spelling introduces this statement.
    RuntimeFault { kind: crate::runtime_fault::RuntimeFault, span: Span },
    Let {
        syntax_id: LexicalBlockSyntaxId,
        name: String,
        declared_type: Option<TypeRef>,
        value: Expr,
        span: Span,
    },
    Case {
        selector: Expr,
        arms: Vec<CaseArm>,
        span: Span,
    },
    LexicalBlock {
        syntax_id: LexicalBlockSyntaxId,
        declarations: Vec<Decl>,
        body: Vec<Stmt>,
        span: Span,
    },
    Define(DefineDecl),
    Return {
        value: Option<Expr>,
        span: Span,
    },
    Exit {
        span: Span,
    },
    Assign {
        target: Expr,
        value: Expr,
        span: Span,
    },
    CompoundAssign {
        target: Expr,
        op: BinaryOp,
        value: Expr,
        span: Span,
    },
    Call {
        expr: Expr,
        span: Span,
    },
    MachineBlock {
        items: Vec<MachineItem>,
        text: String,
        span: Span,
    },
    InlineAsm {
        program: InlineAsmProgram,
        span: Span,
    },
    If {
        branches: Vec<IfBranch>,
        else_body: Vec<Stmt>,
        span: Span,
    },
    While {
        condition: Expr,
        body: Vec<Stmt>,
        span: Span,
    },
    DoUntil {
        body: Vec<Stmt>,
        condition: Option<Expr>,
        span: Span,
    },
    For {
        target: Expr,
        start: Expr,
        end: Expr,
        step: Option<Expr>,
        body: Vec<Stmt>,
        span: Span,
    },
    Unsupported {
        span: Span,
        note: String,
    },
}

pub(crate) fn stmt_span(stmt: &Stmt) -> Span {
    match stmt {
        Stmt::Check { span, .. } | Stmt::Handler { span, .. } | Stmt::UseVariant { span, .. } | Stmt::Let { span, .. } => *span,
        Stmt::Case { span, .. } => *span,
        Stmt::LexicalBlock { span, .. } => *span,
        Stmt::Define(define) => define
            .entries
            .first()
            .map(|entry| entry.span)
            .unwrap_or_else(|| Span::new(0, 0)),
        Stmt::Return { span, .. }
        | Stmt::Exit { span }
        | Stmt::Assign { span, .. }
        | Stmt::CompoundAssign { span, .. }
        | Stmt::Call { span, .. }
        | Stmt::MachineBlock { span, .. }
        | Stmt::InlineAsm { span, .. }
        | Stmt::If { span, .. }
        | Stmt::While { span, .. }
        | Stmt::DoUntil { span, .. }
        | Stmt::For { span, .. }
        | Stmt::Unsupported { span, .. } | Stmt::RuntimeFault { span, .. } => *span,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IfBranch {
    pub condition: Expr,
    pub body: Vec<Stmt>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseArm {
    pub syntax_id: LexicalBlockSyntaxId,
    /// None is an explicit ELSE, not a missing default path.
    pub labels: Option<Vec<CaseLabel>>,
    pub guard: Option<Expr>,
    pub body: Vec<Stmt>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseLabel {
    pub low: Expr,
    pub high: Option<Expr>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MachineItem {
    Number(NumberLiteral),
    StringLiteral(String),
    CharLiteral(char),
    Name(QualifiedName),
    AddressExpr(MachineAddressExpr),
    AddressByte {
        selector: AddressByteSelector,
        name: QualifiedName,
    },
    Raw(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineAddressExpr {
    pub selector: Option<AddressByteSelector>,
    pub explicit_address: bool,
    pub atom: MachineAddressAtom,
    pub offset: i32,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MachineAddressAtom {
    Number(NumberLiteral),
    Name(QualifiedName),
    Current,
}

pub fn machine_address_symbolic_offset(text: &str) -> Option<(bool, &str)> {
    let (index, negative) = text.char_indices().rev().find_map(|(index, ch)| match ch {
        '+' if index > 0 => Some((index, false)),
        '-' if index > 0 => Some((index, true)),
        _ => None,
    })?;
    let name = &text[index + 1..];
    if machine_address_offset_name(name) {
        Some((negative, name))
    } else {
        None
    }
}

fn machine_address_offset_name(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some('A'..='Z' | 'a'..='z' | '_'))
        && chars.all(|ch| matches!(ch, 'A'..='Z' | 'a'..='z' | '0'..='9' | '_'))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressByteSelector {
    Low,
    High,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expr {
    pub kind: ExprKind,
    pub text: String,
    pub span: Span,
}

impl Expr {
    /// Only a leading dot depends on the surrounding expected type.
    pub(crate) fn contextual_member(&self) -> Option<(&str, Option<&[Expr]>, Span)> {
        let (head, args) = match &self.kind {
            ExprKind::Call { callee, args } => (callee.as_ref(), Some(args.as_slice())),
            _ => (self, None),
        };
        match &head.kind {
            ExprKind::ContextualMember(name) => Some((name, args, head.span)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExprKind {
    ContextualMember(String),
    Check { expr: Box<Expr>, operator: Span },
    Selection(Box<SelectionExpr>),
    /// Compiler-only classic projection: ordered runtime preparation belonging
    /// to this expression evaluation, never a source expression form.
    Prepared { statements: Vec<Stmt>, value: Box<Expr> },
    Missing,
    Raw,
    InitializerList(Vec<InitializerElement>),
    CurrentLocation,
    /// A type used as a compile-time expression operand. Ordinary value
    /// semantics reject it; compiler intrinsics such as `SYS.SIZEOF` consume
    /// it only after their callee identity has been resolved.
    TypeRef(TypeRef),
    RoutineInstance { definition: QualifiedName, arguments: Vec<GenericArgument> },
    Number(NumberLiteral),
    String(String),
    CString(Vec<u8>),
    Char(char),
    Name(String),
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
    },
    Cast {
        ty: TypeRef,
        expr: Box<Expr>,
    },
    Binary {
        op: BinaryOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<Expr>,
    },
    Index {
        base: Box<Expr>,
        index: Box<Expr>,
    },
    Field {
        base: Box<Expr>,
        field: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectionExpr {
    If { branches: Vec<(Expr, Expr)>, otherwise: Expr },
    Case { selector: Expr, arms: Vec<CaseValueArm> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseValueArm {
    /// Shared pattern/guard syntax. Statement bodies are empty for value arms.
    pub header: CaseArm,
    pub value: Expr,
}

impl SelectionExpr {
    pub fn expressions(&self) -> Vec<&Expr> {
        match self {
            Self::If { branches, otherwise } => branches.iter()
                .flat_map(|(test, value)| [test, value]).chain([otherwise]).collect(),
            Self::Case { selector, arms } => {
                let mut values = vec![selector];
                for arm in arms {
                    for label in arm.header.labels.iter().flatten() {
                        values.push(&label.low);
                        values.extend(label.high.iter());
                    }
                    values.extend(arm.header.guard.iter());
                    values.push(&arm.value);
                }
                values
            }
        }
    }

    pub fn expressions_mut(&mut self) -> Vec<&mut Expr> {
        match self {
            Self::If { branches, otherwise } => branches.iter_mut()
                .flat_map(|(test, value)| [test, value]).chain([otherwise]).collect(),
            Self::Case { selector, arms } => {
                let mut values = vec![selector];
                for arm in arms {
                    for label in arm.header.labels.iter_mut().flatten() {
                        values.push(&mut label.low);
                        values.extend(label.high.iter_mut());
                    }
                    values.extend(arm.header.guard.iter_mut());
                    values.push(&mut arm.value);
                }
                values
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitializerElement {
    pub kind: InitializerElementKind,
    pub text: String,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InitializerElementKind {
    Invocation {
        target: QualifiedName,
        args: Vec<Expr>,
    },
    Literal {
        value: InitializerLiteral,
        negative: bool,
    },
    Constant {
        target: QualifiedName,
        negative: bool,
    },
    Address {
        selector: Option<AddressByteSelector>,
        target: QualifiedName,
        addend: i32,
    },
    SubobjectAddress {
        selector: Option<AddressByteSelector>,
        target: Box<Expr>,
        addend: i32,
    },
    Invalid,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InitializerLiteral {
    Number(NumberLiteral),
    Char(char),
    True,
    False,
    Nil,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Plus,
    Neg,
    AddressOf,
    Deref,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Lsh,
    Rsh,
    And,
    Or,
    Xor,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}
