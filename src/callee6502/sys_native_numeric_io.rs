//! Source reviews for the native REAL and wide integer CIO wrappers.
use super::sys_real_decimal::reviewed_real_source;
use super::sys_wide_decimal::reviewed_wide_source;
use super::{ArgumentBuffer, BufferLength, CallFacts};
use crate::ast::{FundType, RoutineKind};
use crate::runtime_source::RuntimeImage;
use crate::semantic::ir::{SemItem, SemRoutineSignature};
use crate::semantic::{ValueType, ValueTypeBase};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NativeNumericIo {
    name: &'static str,
    value: NumericValue,
    input: bool,
    channel: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NumericValue {
    LongCard,
    LongInt,
    Real,
}

impl NativeNumericIo {
    pub(super) fn for_interface(name: &str) -> Option<Self> {
        use NumericValue::{LongCard, LongInt, Real};
        const ENTRIES: &[(&str, NumericValue, bool, bool)] = &[
            ("INPUTLC", LongCard, true, false),
            ("INPUTLCD", LongCard, true, true),
            ("INPUTLI", LongInt, true, false),
            ("INPUTLID", LongInt, true, true),
            ("INPUTR", Real, true, false),
            ("INPUTRD", Real, true, true),
            ("PRINTLC", LongCard, false, false),
            ("PRINTLCE", LongCard, false, false),
            ("PRINTLCD", LongCard, false, true),
            ("PRINTLCDE", LongCard, false, true),
            ("PRINTLI", LongInt, false, false),
            ("PRINTLIE", LongInt, false, false),
            ("PRINTLID", LongInt, false, true),
            ("PRINTLIDE", LongInt, false, true),
            ("PRINTR", Real, false, false),
            ("PRINTRE", Real, false, false),
            ("PRINTRD", Real, false, true),
            ("PRINTRDE", Real, false, true),
        ];
        let key = crate::runtime_bindings::binding_key(name);
        let public_name = key.strip_prefix("SYS.")?;
        let &(name, value, input, channel) = ENTRIES.iter().find(|e| e.0 == public_name)?;
        Some(Self {
            name,
            value,
            input,
            channel,
        })
    }

    pub(super) fn matches_signature(self, signature: &SemRoutineSignature) -> bool {
        let real = self.value == NumericValue::Real;
        let base = match self.value {
            NumericValue::LongCard => ValueTypeBase::Fund(FundType::LongCard),
            NumericValue::LongInt => ValueTypeBase::Fund(FundType::LongInt),
            NumericValue::Real => ValueTypeBase::Real,
        };
        let value = ValueType {
            base,
            pointer: real,
        };
        let mut params = Vec::new();
        if self.channel {
            params.push(ValueType {
                base: ValueTypeBase::Fund(FundType::Byte),
                pointer: false,
            });
        }
        let scalar_result = self.input && !real;
        if !scalar_result {
            params.push(value.clone());
        }
        signature.params == params
            && signature.return_type == scalar_result.then_some(value)
            && if scalar_result {
                matches!(signature.kind, RoutineKind::Func { .. })
            } else {
                signature.kind == RoutineKind::Proc
            }
    }

    pub(super) fn matches_linked(self, image: &RuntimeImage, unit: &str, name: &str) -> bool {
        let prefix = match (self.value == NumericValue::Real, unit) {
            (true, "SYSREAL") if reviewed_real_source(unit) => "SYS",
            (true, "SYSREALC") if reviewed_real_source(unit) => "CART",
            (false, "SYSLONG") if reviewed_wide_source(unit) => "SYS",
            (false, "SYSLONGC") if reviewed_wide_source(unit) => "CART",
            _ => return false,
        };
        let expected = format!("{prefix}{}", self.name);
        name.eq_ignore_ascii_case(&expected)
            && image.routine_units.get(&expected).is_some_and(|provider| provider.name == unit)
            && image.semir.modules.iter().flat_map(|module| &module.items).any(|item| {
                matches!(item, SemItem::Routine(routine)
                    if super::sys_graphics::short_name(&routine.symbol.qualified_name).eq_ignore_ascii_case(&expected)
                        && self.matches_signature(&routine.signature))
            })
    }

    pub(crate) fn real_buffer(self) -> Option<ArgumentBuffer> {
        (self.value == NumericValue::Real).then_some(ArgumentBuffer {
            pointer: if self.channel { 2 } else { 1 },
            length: BufferLength::Fixed(6),
            write: self.input,
        })
    }

    pub(super) fn facts<Id>(self) -> CallFacts<Id> {
        // CIO and a returning error handler can use additional storage.
        CallFacts {
            buffers: self.real_buffer().into_iter().collect(),
            ..CallFacts::default()
        }
    }
}
