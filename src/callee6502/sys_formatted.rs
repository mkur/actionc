//! Formatted CIO output has multiple dispatches per invocation.
use super::sys_cio::{
    CioRoutine, adjacent, cart_status_matches, linked_body_matches, linked_routine,
};
use super::sys_graphics::cart_matches;
use super::sys_numeric_print::NumericPrint;
use crate::ast::{FundType, RoutineKind};
use crate::runtime_source::RuntimeImage;
use crate::semantic::ir::SemRoutineSignature;
use crate::semantic::{ValueType, ValueTypeBase};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FormattedOutput {
    PrintF,
    PrintH,
}

impl FormattedOutput {
    pub(crate) fn matches_signature(self, signature: &SemRoutineSignature) -> bool {
        let word = ValueType {
            base: ValueTypeBase::Fund(FundType::Card),
            pointer: false,
        };
        let string = ValueType {
            base: ValueTypeBase::Fund(FundType::Char),
            pointer: true,
        };
        signature.kind == RoutineKind::Proc
            && signature.return_type.is_none()
            && match self {
                Self::PrintH => signature.params == [word],
                Self::PrintF => {
                    signature.params.len() == 6
                        && signature.params[0] == string
                        && signature.params[1..].iter().all(|p| *p == word)
                }
            }
    }

    pub(crate) fn matches_linked(self, image: &RuntimeImage, unit: &str, name: &str) -> bool {
        let expected = match self {
            Self::PrintF => "PRINTF",
            Self::PrintH => "PRINTH",
        };
        if unit != "SYSIO"
            || !name.eq_ignore_ascii_case(expected)
            || !linked_routine(image, unit, expected)
                .is_some_and(|r| self.matches_signature(&r.signature))
        {
            return false;
        }
        match self {
            Self::PrintH => {
                linked_body_matches(
                    image,
                    unit,
                    expected,
                    concat!(
                        "a285 a386 4a9 a685 24a9 20 @PUT a9 0 4a2 a206 a326 2a ca f8d0 ",
                        "3069 3ac9 230 669 20 @PUT a6c6 e5d0 60",
                    ),
                ) && CioRoutine::Put.matches_linked(image, unit, "PUT")
            }
            Self::PrintF => {
                linked_body_matches(
                    image,
                    unit,
                    expected,
                    "c085 c186 8c 5f0 a0 0 c0b1 c285 c2e6 da2 a2b5 9d 5f0 ca f8d0 8b86 8a86",
                ) && linked_body_matches(
                    image,
                    unit,
                    "PF2",
                    concat!(
                        "8ae6 8aa4 c2c4 dab0 c0b1 25c9 fd0 8ae6 c8 c0b1 25c9 6f0 45c9 8d0 9ba9 20 @PUT 4c @PF2 ",
                        "8ba4 8be6 8be6 a085 b9 5f0 be 5f1 a0a4 43c0 e6f0 53c0 6d0 20 @PRINT 4c @PF2 ",
                        "49c0 6d0 20 @PRINTI 4c @PF2 48c0 6d0 20 @PRINTH 4c @PF2 20 @PRINTC 4c @PF2",
                    ),
                ) && adjacent(image, "PRINTH", "PRINTF")
                    && adjacent(image, "PRINTF", "PF2")
                    && Self::PrintH.matches_linked(image, unit, "PRINTH")
                    && Self::format_dependencies()
                        .iter()
                        .all(|r| r.matches_linked(image, unit, r.name()))
            }
        }
    }

    fn format_dependencies() -> [CioRoutine; 4] {
        [
            CioRoutine::Put,
            CioRoutine::Print,
            CioRoutine::NumericPrint(NumericPrint::PrintC),
            CioRoutine::NumericPrint(NumericPrint::PrintI),
        ]
    }

    pub(crate) fn matches_cart(self, address: u16) -> bool {
        match self {
            Self::PrintH => {
                // The fixed bank dispatches through $AF13 in the bank selected
                // by $D503. The digit loop sends Y through the fixed-bank CIO path.
                const ROM: &[u8] = include_bytes!("../../roms/action.rom");
                address == 0xb8c2
                    && cart_matches(
                        address,
                        &[
                            0x8c, 3, 0xd5, 0x20, 0x13, 0xaf, 0x8c, 0, 0xd5, 0x4c, 0xa5, 0xa3,
                        ],
                    )
                    && ROM.get(0x3f23..0x3f4d)
                        == Some(
                            &[
                                0x85, 0xa0, 0x86, 0xa1, 0xa9, 4, 0x85, 0xa2, 0xa0, 0x24, 0x20, 0,
                                0xb2, 0xa9, 0, 0xa2, 4, 6, 0xa0, 0x26, 0xa1, 0x2a, 0xca, 0xd0,
                                0xf8, 0x69, 0x30, 0xc9, 0x3a, 0x30, 2, 0x69, 6, 0xa8, 0x20, 0,
                                0xb2, 0xc6, 0xa2, 0xd0, 0xe4, 0x60,
                            ][..],
                        )
                    && cart_matches(0xb200, &[0xa5, 0xb7, 0x4c, 0x2e, 0xb3])
                    && cart_matches(
                        0xb32e,
                        &[
                            0xa2, 1, 0xd0, 4, 0xa8, 0xa9, 0, 0xaa, 0x8e, 0xfe, 2, 0x0a, 0x0a, 0x0a,
                            0x0a, 0xaa, 0xa9, 0x0b, 0x9d, 0x42, 3, 0xa9, 0, 0x9d, 0x48, 3, 0x9d,
                            0x49, 3, 0x98, 0x4c, 0x56, 0xe4,
                        ],
                    )
                    && cart_status_matches()
            }
            Self::PrintF => {
                address == 0xa3cc
                    && cart_matches(
                        0xa3cb,
                        &[
                            0x60, 0x85, 0xc0, 0x86, 0xc1, 0x8c, 0xf0, 5, 0xa0, 0, 0xb1, 0xc0, 0x85,
                            0xc2, 0xe6, 0xc2, 0xa2, 0x0d, 0xb5, 0xa2, 0x9d, 0xf0, 5, 0xca, 0xd0,
                            0xf8, 0x86, 0x8b, 0x86, 0x8a, 0xe6, 0x8a, 0xa4, 0x8a, 0xc4, 0xc2, 0xb0,
                            0xda, 0xb1, 0xc0, 0xc9, 0x25, 0xd0, 0x0f, 0xe6, 0x8a, 0xc8, 0xb1, 0xc0,
                            0xc9, 0x25, 0xf0, 6, 0xc9, 0x45, 0xd0, 8, 0xa9, 0x9b, 0x20, 0xce, 0xa4,
                            0x4c, 0xe9, 0xa3, 0xa4, 0x8b, 0xe6, 0x8b, 0xe6, 0x8b, 0x85, 0xa0, 0xb9,
                            0xf0, 5, 0xbe, 0xf1, 5, 0xa4, 0xa0, 0xc0, 0x43, 0xf0, 0xe6, 0xc0, 0x53,
                            0xd0, 6, 0x20, 0x7f, 0xa4, 0x4c, 0xe9, 0xa3, 0xc0, 0x49, 0xd0, 6, 0x20,
                            0x12, 0xa5, 0x4c, 0xe9, 0xa3, 0xc0, 0x48, 0xd0, 6, 0x20, 0xc2, 0xb8,
                            0x4c, 0xe9, 0xa3, 0x20, 0xe6, 0xa4, 0x4c, 0xe9, 0xa3,
                        ],
                    )
                    && Self::PrintH.matches_cart(0xb8c2)
                    && Self::format_dependencies()
                        .iter()
                        .all(|r| r.matches_cart(r.address()))
            }
        }
    }
}
