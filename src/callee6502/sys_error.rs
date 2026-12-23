//! Return behavior of the selected public error entries. The writable vector
//! belongs to the running program, independently of the wrapper's identity.
use super::sys_cio::linked_body_matches;
use super::sys_graphics::cart_matches;
use crate::ast::{FundType, RoutineKind};
use crate::runtime_source::RuntimeImage;
use crate::semantic::ir::SemRoutineSignature;
use crate::semantic::{ValueType, ValueTypeBase};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ErrorEntry {
    Error,
    Break,
    CheckBreak,
    Panic,
}

impl ErrorEntry {
    pub(crate) fn arity(self) -> usize {
        match self {
            Self::Error => 3,
            Self::Break | Self::CheckBreak => 0,
            Self::Panic => 1,
        }
    }

    pub(crate) fn exits(self, handler_exits: bool) -> bool {
        self == Self::Panic || (self != Self::CheckBreak && handler_exits)
    }

    pub(crate) fn matches_signature(self, sig: &SemRoutineSignature) -> bool {
        let byte = ValueType {
            base: ValueTypeBase::Fund(FundType::Byte),
            pointer: false,
        };
        sig.kind == RoutineKind::Proc
            && sig.return_type.is_none()
            && sig.params.len() == self.arity()
            && sig.params.iter().all(|p| *p == byte)
    }

    pub(crate) fn matches_cart(self, address: u16) -> bool {
        match self {
            Self::Error => address == crate::integer6502::CARTRIDGE_ERROR,
            Self::Break => {
                address == 0xa7da
                    && cart_matches(
                        address,
                        &[0xba, 0x8e, 0xc1, 0x04, 0xa0, 0x80, 0x98, 0x4c, 0xcb, 0x04],
                    )
            }
            Self::Panic | Self::CheckBreak => false, // linked on both runtimes
        }
    }

    pub(crate) fn matches_linked(self, image: &RuntimeImage, unit: &str, name: &str) -> bool {
        match self {
            Self::Error => {
                unit == "SYSLIB"
                    && name.eq_ignore_ascii_case("Error")
                    && linked_body_matches(image, unit, "ERROR", "6c a 0")
            }
            Self::Break => {
                unit == "SYSLIB"
                    && name.eq_ignore_ascii_case("Break")
                    && linked_body_matches(image, unit, "BREAK", "ba 8e 4c1 80a0 98 4c @ERROR")
                    && Self::Error.matches_linked(image, unit, "ERROR")
            }
            Self::CheckBreak => {
                unit == "SYSBREAK" && match name.to_ascii_uppercase().as_str() {
                    "CARTCHECKBREAK" => Self::Break.matches_cart(0xa7da)
                        && linked_body_matches(image, unit, "CARTCHECKBREAK", "11a5 5d0 11e6 4c a7da 60"),
                    "SYSCHECKBREAK" => Self::Break.matches_linked(image, "SYSLIB", "Break")
                        && linked_body_matches(image, unit, "SYSCHECKBREAK", "11a5 5d0 11e6 4c @BREAK 60"),
                    _ => false,
                }
            }
            Self::Panic => {
                // Both reviewed shims issue JSR, then CLD/PLA/LDX/TAY/SEC/BCS self.
                let root = match unit {
                    "SYSLONG" => "SYSLONGERROR",
                    "SYSLONGC" => "CARTLONGERROR",
                    _ => return false,
                };
                if !name.eq_ignore_ascii_case(root)
                    || !image
                        .routine_units
                        .get(root)
                        .is_some_and(|u| u.name == unit)
                {
                    return false;
                }
                let body = image
                    .semir
                    .modules
                    .iter()
                    .flat_map(|m| &m.items)
                    .find_map(|item| match item {
                        crate::semantic::ir::SemItem::Routine(r)
                            if super::sys_graphics::short_name(&r.symbol.qualified_name)
                                .eq_ignore_ascii_case(root) =>
                        {
                            Some(r)
                        }
                        _ => None,
                    });
                body.is_some_and(|r| {
                    if !self.matches_signature(&r.signature) || !r.locals.is_empty() {
                        return false;
                    }
                    let Some(crate::semantic::ir::SemStmt::InlineAsm { program, .. }) =
                        r.body.first()
                    else {
                        return false;
                    };
                    let bytes = &program.bytes;
                    if bytes.len() != 15
                        || bytes[..5] != [0x48, 0xa8, 0xa2, 0, 0x20]
                        || bytes[7..] != [0xd8, 0x68, 0xa2, 0, 0xa8, 0x38, 0xb0, 0xfe]
                    {
                        return false;
                    }
                    use crate::semantic::ir::SemInlineAsmTarget;
                    match program.relocations.as_slice() {
                        [] => {
                            unit == "SYSLONGC"
                                && bytes[5..7] == crate::integer6502::CARTRIDGE_ERROR.to_le_bytes()
                        }
                        [rel]
                            if rel.offset == 5
                                && rel.encoding.width().get() == 2
                                && rel.addend == 0
                                && rel.symbol_use == crate::foreign::ForeignSymbolUse::Call =>
                        {
                            match (&rel.target, unit) {
                                (SemInlineAsmTarget::Absolute(a), "SYSLONGC") => {
                                    *a == crate::integer6502::CARTRIDGE_ERROR
                                }
                                (SemInlineAsmTarget::Symbol(s), "SYSLONG") => {
                                    image.semir.routine_by_id(s.id).is_some_and(|r| {
                                        super::sys_graphics::short_name(&r.symbol.qualified_name)
                                            .eq_ignore_ascii_case("ERROR")
                                    }) && Self::Error.matches_linked(image, "SYSLIB", "ERROR")
                                }
                                _ => false,
                            }
                        }
                        _ => false,
                    }
                })
            }
        }
    }
}
