use crate::ast::{BinaryOp, TypeRef, UnaryOp};
use crate::atari_real::AtariReal;
use crate::lexer::NumberLiteral;
use crate::source::Span;

use super::{CallableType, ConstValue, FieldId, SymbolId, ValueType};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SemSubject {
    Expr(SemExpr),
    Place(SemPlace),
    Callable(SemCallable),
    TypeRef(SemTypeRef),
    Define(SemDefineRef),
    Error(SemErrorSubject),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemExpr {
    pub ty: ValueType,
    pub kind: SemExprKind,
    pub span: Span,
}

impl SemExpr {
    /// A selection or checked result may introduce control flow. Static
    /// storage metadata must never evaluate either form.
    pub(super) fn contains_runtime_selection(&self) -> bool {
        match &self.kind {
            SemExprKind::Check(_) | SemExprKind::Selection { .. } => true,
            SemExprKind::Load(place) | SemExprKind::AddressOf(place) => place.any_place(&|place| match &place.kind {
                SemPlaceKind::Index { index, .. } => index.contains_runtime_selection(),
                SemPlaceKind::MultiIndex { coordinates, .. } => coordinates.iter().any(SemExpr::contains_runtime_selection),
                SemPlaceKind::Deref(value) => value.contains_runtime_selection(),
                _ => false,
            }),
            SemExprKind::Cast { expr, .. } | SemExprKind::Unary { expr, .. } => expr.contains_runtime_selection(),
            SemExprKind::Trig256 { phase: left, amplitude: right, .. }
            | SemExprKind::Binary { left, right, .. } => left.contains_runtime_selection() || right.contains_runtime_selection(),
            SemExprKind::Call { callee, args } => {
                matches!(&callee.kind, SemCallableKind::FunctionValue(value) if value.contains_runtime_selection())
                    || args.iter().any(Self::contains_runtime_selection)
            }
            SemExprKind::VariantConstructor { args, .. } => args.iter().any(Self::contains_runtime_selection),
            SemExprKind::Literal(_) | SemExprKind::CurrentLocation | SemExprKind::AddressOfSymbol(_)
            | SemExprKind::Raw(_) | SemExprKind::Error => false,
        }
    }

    /// Visit evaluated places, including bases/indexes and indirect callees.
    /// Unevaluated layout queries have already become literals at this point.
    pub(super) fn any_place(&self, predicate: &impl Fn(&SemPlace) -> bool) -> bool {
        match &self.kind {
            SemExprKind::Load(place) | SemExprKind::AddressOf(place) => place.any_place(predicate),
            SemExprKind::Check(expr) | SemExprKind::Cast { expr, .. }
            | SemExprKind::Unary { expr, .. } => expr.any_place(predicate),
            SemExprKind::Trig256 { phase: left, amplitude: right, .. }
            | SemExprKind::Binary { left, right, .. } => left.any_place(predicate) || right.any_place(predicate),
            SemExprKind::Call { callee, args } => {
                matches!(&callee.kind, SemCallableKind::FunctionValue(value) if value.any_place(predicate))
                    || args.iter().any(|value| value.any_place(predicate))
            }
            SemExprKind::VariantConstructor { args, .. } => args.iter().any(|value| value.any_place(predicate)),
            SemExprKind::Selection { expressions } => expressions.iter().any(|value| value.any_place(predicate)),
            SemExprKind::Literal(_) | SemExprKind::CurrentLocation | SemExprKind::AddressOfSymbol(_)
            | SemExprKind::Raw(_) | SemExprKind::Error => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SemExprKind {
    Check(Box<SemExpr>),
    Selection { expressions: Vec<SemExpr> },
    VariantConstructor { constructor: super::VariantConstructorId, args: Vec<SemExpr> },
    Literal(SemLiteral),
    CurrentLocation,
    Load(Box<SemPlace>),
    AddressOf(Box<SemPlace>),
    AddressOfSymbol(SymbolId),
    Cast {
        ty: ValueType,
        expr: Box<SemExpr>,
    },
    Unary {
        op: UnaryOp,
        expr: Box<SemExpr>,
    },
    Trig256 {
        op: super::Trig256,
        phase: Box<SemExpr>,
        amplitude: Box<SemExpr>,
    },
    Binary {
        op: BinaryOp,
        left: Box<SemExpr>,
        right: Box<SemExpr>,
    },
    Call {
        callee: Box<SemCallable>,
        args: Vec<SemExpr>,
    },
    Raw(String),
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SemLiteral {
    Enum(super::EnumValue),
    Number(NumberLiteral),
    Real {
        source: NumberLiteral,
        value: AtariReal,
    },
    String(String),
    CString(Vec<u8>),
    Char(char),
    Constant(ConstValue),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemPlace {
    pub ty: ValueType,
    pub access: PlaceAccess,
    pub kind: SemPlaceKind,
    pub span: Span,
}

impl SemPlace {
    fn any_place(&self, predicate: &impl Fn(&SemPlace) -> bool) -> bool {
        predicate(self) || match &self.kind {
            SemPlaceKind::Field { base, .. } => base.any_place(predicate),
            SemPlaceKind::Index { base, index } => base.any_place(predicate) || index.any_place(predicate),
            SemPlaceKind::MultiIndex { base, coordinates, .. } => base.any_place(predicate) || coordinates.iter().any(|value| value.any_place(predicate)),
            SemPlaceKind::Deref(value) => value.any_place(predicate),
            SemPlaceKind::Symbol(_) | SemPlaceKind::Error => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SemPlaceKind {
    Symbol(SymbolId),
    Field {
        base: Box<SemPlace>,
        field: SemFieldRef,
    },
    Index {
        base: Box<SemPlace>,
        index: Box<SemExpr>,
    },
    MultiIndex {
        base: Box<SemPlace>,
        coordinates: Vec<SemExpr>,
        shape: super::ArrayShape,
    },
    Deref(Box<SemExpr>),
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceAccess {
    Assignable,
    RoutineTargetOnly,
    ReadOnly,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemFieldRef {
    pub id: Option<FieldId>,
    pub owner: Option<SymbolId>,
    pub name: String,
    pub ty: ValueType,
    pub offset: Option<u32>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemCallable {
    pub ty: CallableType,
    pub kind: SemCallableKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SemCallableKind {
    Function(SymbolId),
    Builtin(SymbolId),
    FunctionValue(Box<SemExpr>),
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemTypeRef {
    pub ty: ValueType,
    pub kind: SemTypeRefKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SemTypeRefKind {
    Symbol(SymbolId),
    Inline(TypeRef),
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemDefineRef {
    pub symbol: SymbolId,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemErrorSubject {
    pub span: Span,
}
