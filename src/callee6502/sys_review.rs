//! Dispatch reviewed SYS facts after resolving the typed public binding.
use super::CallFacts;
use super::sys_error::ErrorEntry;
use super::sys_cio::CioRoutine;
use super::sys_decimal::DecimalRoutine;
use super::sys_formatted::FormattedOutput;
use super::sys_graphics::GraphicsRoutine;
use super::sys_hardware::HardwareRoutine;
use super::sys_memory::MemoryRoutine;
use super::sys_native_numeric_io::NativeNumericIo;
use super::sys_real_decimal::RealDecimal;
use super::sys_strings::{StringArguments, StringRoutine};
use super::sys_wide_decimal::WideDecimal;
use crate::runtime_source::RuntimeImage;
use crate::semantic::ir::SemRoutineSignature;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SysReview {
    Graphics(GraphicsRoutine),
    Cio(CioRoutine),
    IntegerCardOutput { end_line: bool },
    Error(ErrorEntry),
    Formatted(FormattedOutput),
    Hardware(HardwareRoutine),
    Memory(MemoryRoutine),
    Strings(StringRoutine),
    Decimal(DecimalRoutine),
    WideDecimal(WideDecimal),
    RealDecimal(RealDecimal),
    NativeNumericIo(NativeNumericIo),
}

impl SysReview {
    pub(crate) fn for_interface(name: &str) -> Option<Self> {
        match crate::runtime_bindings::binding_key(name).as_str() {
            "SYS.ERROR" => return Some(Self::Error(ErrorEntry::Error)),
            "SYS.CHECKBREAK" => return Some(Self::Error(ErrorEntry::CheckBreak)),
            "SYS.BREAK" => return Some(Self::Error(ErrorEntry::Break)),
            "SYS.PANIC" => return Some(Self::Error(ErrorEntry::Panic)),
            "SYS.PRINTF" => return Some(Self::Formatted(FormattedOutput::PrintF)),
            "SYS.PRINTH" => return Some(Self::Formatted(FormattedOutput::PrintH)),
            _ => {}
        }
        GraphicsRoutine::for_interface(name)
            .map(Self::Graphics)
            .or_else(|| CioRoutine::for_interface(name).map(Self::Cio))
            .or_else(|| HardwareRoutine::for_interface(name).map(Self::Hardware))
            .or_else(|| MemoryRoutine::for_interface(name).map(Self::Memory))
            .or_else(|| StringRoutine::for_interface(name).map(Self::Strings))
            .or_else(|| DecimalRoutine::for_interface(name).map(Self::Decimal))
            .or_else(|| WideDecimal::for_interface(name).map(Self::WideDecimal))
            .or_else(|| RealDecimal::for_interface(name).map(Self::RealDecimal))
            .or_else(|| NativeNumericIo::for_interface(name).map(Self::NativeNumericIo))
    }

    pub(crate) fn matches_signature(self, signature: &SemRoutineSignature) -> bool {
        match self {
            Self::Graphics(routine) => routine.matches_signature(signature),
            Self::Error(entry) => entry.matches_signature(signature),
            Self::Cio(routine) => routine.matches_signature(signature),
            Self::IntegerCardOutput { .. } => super::sys_numeric_print::NumericPrint::PrintC.matches_signature(signature),
            Self::Formatted(routine) => routine.matches_signature(signature),
            Self::Hardware(routine) => routine.matches_signature(signature),
            Self::Memory(routine) => routine.matches_signature(signature),
            Self::Strings(routine) => routine.matches_signature(signature),
            Self::Decimal(routine) => routine.matches_signature(signature),
            Self::WideDecimal(routine) => routine.matches_signature(signature),
            Self::RealDecimal(routine) => routine.matches_signature(signature),
            Self::NativeNumericIo(routine) => routine.matches_signature(signature),
        }
    }

    pub(crate) fn matches_cart(self, address: u16) -> bool {
        match self {
            Self::Graphics(routine) => {
                routine.matches_cart(address)
                    && match routine {
                        // The cartridge's graphics routine calls the internal
                        // open entry directly and then dispatches status itself.
                        GraphicsRoutine::Graphics => {
                            CioRoutine::Close.matches_cart(CioRoutine::Close.address())
                                && super::sys_cio::cart_open_device_matches()
                        }
                        _ => dependencies(routine)
                            .iter()
                            .all(|dep| dep.matches_cart(dep.address())),
                    }
            }
            Self::Error(entry) => entry.matches_cart(address),
            Self::Cio(routine) => routine.matches_cart(address),
            Self::Formatted(routine) => routine.matches_cart(address),
            Self::Hardware(routine) => routine.matches_cart(address),
            Self::Memory(routine) => routine.matches_cart(address),
            Self::Strings(routine) => routine.matches_cart(address),
            Self::Decimal(routine) => routine.matches_cart(address),
            Self::WideDecimal(_) | Self::RealDecimal(_) | Self::NativeNumericIo(_)
                | Self::IntegerCardOutput { .. } => false,
        }
    }

    pub(crate) fn matches_linked(self, image: &RuntimeImage, unit: &str, name: &str) -> bool {
        match self {
            Self::Graphics(routine) => {
                routine.matches_linked(image, unit, name)
                    && dependencies(routine)
                        .iter()
                        .all(|dep| dep.matches_linked(image, "SYSIO", dep.name()))
            }
            Self::Error(entry) => entry.matches_linked(image, unit, name),
            Self::Cio(routine) => routine.matches_linked(image, unit, name),
            Self::Formatted(routine) => routine.matches_linked(image, unit, name),
            Self::Hardware(routine) => routine.matches_linked(image, unit, name),
            Self::Memory(routine) => routine.matches_linked(image, unit, name),
            Self::Strings(routine) => routine.matches_linked(image, unit, name),
            Self::Decimal(routine) => routine.matches_linked(image, unit, name),
            Self::WideDecimal(routine) => routine.matches_linked(image, unit, name),
            Self::RealDecimal(routine) => routine.matches_linked(image, unit, name),
            Self::NativeNumericIo(routine) => routine.matches_linked(image, unit, name),
            Self::IntegerCardOutput { .. } => false,
        }
    }

    pub(crate) fn facts<Id>(
        self,
        mut argument: impl FnMut(usize) -> Option<u16>,
        origin: Option<u16>,
    ) -> CallFacts<Id> {
        let mut byte = || argument(0).and_then(|value| u8::try_from(value).ok());
        match self {
            Self::Graphics(routine) => routine.facts(byte()),
            Self::Error(_) | Self::Cio(_) | Self::IntegerCardOutput { .. } | Self::Formatted(_) => CallFacts::default(),
            Self::Hardware(routine) => routine.facts(byte()),
            Self::Memory(routine) => routine.facts(argument(0), origin),
            Self::Strings(routine) => routine.facts(StringArguments::from_arguments(argument), origin),
            Self::Decimal(routine) => routine.facts(argument(routine.buffer_argument()), origin),
            Self::WideDecimal(routine) => routine.facts(),
            Self::RealDecimal(routine) => routine.facts(false),
            Self::NativeNumericIo(routine) => routine.facts(),
        }
    }

    pub(crate) fn linked_backward_branch(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Cio(routine) => routine.linked_backward_branch(),
            // PF2 branches back to the RTS immediately preceding PrintF.
            Self::Formatted(FormattedOutput::PrintF) => Some(("PRINTF", "PRINTH")),
            Self::Decimal(DecimalRoutine::StrI) => Some(("STRI", "STRC")),
            _ => None,
        }
    }

    pub(crate) fn linked_abi_only_aliases(self) -> impl Iterator<Item = &'static str> {
        let peek = (self == Self::Memory(MemoryRoutine::Peek)).then_some("PEEK");
        let decimal = match self {
            Self::Decimal(routine) => routine.linked_aliases(),
            _ => &[],
        };
        let numeric = match self {
            Self::Cio(CioRoutine::NumericInput(input)) => Some(input),
            _ => None,
        };
        peek.into_iter().chain(decimal.iter().map(|routine| routine.name()))
            .chain(numeric.into_iter().flat_map(|input| input.linked_abi_only_aliases()))
    }

    pub(crate) fn uses_precomputed_writes(self) -> bool {
        matches!(self, Self::Memory(_) | Self::Strings(_) | Self::Decimal(_) | Self::WideDecimal(_) | Self::RealDecimal(_))
    }
}

fn dependencies(routine: GraphicsRoutine) -> &'static [CioRoutine] {
    match routine {
        GraphicsRoutine::Plot => &[CioRoutine::PutD],
        GraphicsRoutine::Locate => &[CioRoutine::GetD],
        GraphicsRoutine::Graphics => &[CioRoutine::Close, CioRoutine::Open],
        GraphicsRoutine::DrawTo | GraphicsRoutine::Fill => &[CioRoutine::Xio],
        _ => &[],
    }
}
