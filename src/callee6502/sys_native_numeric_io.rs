//! Source reviews for the native REAL and wide integer CIO wrappers.
use super::sys_cio::CioRoutine;
use super::sys_real_decimal::reviewed_real_source;
use super::sys_wide_decimal::reviewed_wide_source;
use super::{ArgumentBuffer, BufferLength, CallFacts};
use crate::ast::{FundType, RoutineKind};
use crate::runtime::Runtime;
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
        let runtime = if prefix == "CART" { Runtime::ActionCart } else { Runtime::Standalone };
        let (entry, eol) = self.cio_entries(runtime);
        let cio_reviewed = std::iter::once(entry).chain(eol).all(|kind| match runtime {
            Runtime::ActionCart => kind.matches_cart(kind.address()),
            Runtime::Standalone => kind.matches_linked(image, "SYSIO", kind.name()),
        });
        let converters_reviewed = if self.value == NumericValue::Real {
            reviewed_real_source("SYSREAL")
        } else {
            reviewed_wide_source("SYSLONG")
        };
        let expected = format!("{prefix}{}", self.name);
        cio_reviewed && converters_reviewed && name.eq_ignore_ascii_case(&expected)
            && image.routine_units.get(&expected).is_some_and(|provider| provider.name == unit)
            && image.semir.modules.iter().flat_map(|module| &module.items).any(|item| {
                matches!(item, SemItem::Routine(routine)
                    if super::sys_graphics::short_name(&routine.symbol.qualified_name).eq_ignore_ascii_case(&expected)
                        && self.matches_signature(&routine.signature))
            })
    }

    /// The selected provider uses these raw CIO entries with private text
    /// buffers. Their assembly and transitive wrappers are reviewed separately.
    pub(crate) fn cio_entries(self, runtime: Runtime) -> (CioRoutine, Option<CioRoutine>) {
        use CioRoutine::*;
        if self.input {
            let entry = if self.value == NumericValue::Real && !self.channel
                && runtime == Runtime::ActionCart
            {
                InputS
            } else {
                InputMD
            };
            return (entry, None);
        }
        let eol = self.name.ends_with('E');
        if self.value == NumericValue::Real {
            return match (runtime, self.channel, eol) {
                (Runtime::ActionCart, false, true) => (PrintE, None),
                (Runtime::ActionCart, false, false) => (Print, None),
                (_, _, true) => (PrintD, Some(PutDE)),
                (_, _, false) => (PrintD, None),
            };
        }
        let entry = if self.channel { PrintD } else { Print };
        let end = eol.then_some(if self.channel { PutDE } else { PutE });
        (entry, end)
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
