//! Reviewed SYS entry-to-CIOV paths and the Atari CIO preservation convention.
use super::sys_graphics::{cart_matches, matches_items, short_name};
use super::sys_numeric_input::NumericInput;
use super::sys_numeric_print::NumericPrint;
use crate::ast::{FundType, RoutineKind};
use crate::runtime::Runtime;
use crate::runtime_source::RuntimeImage;
use crate::semantic::ir::{SemExprKind, SemItem, SemRoutineSignature, SemStmt};
use crate::semantic::{ValueType, ValueTypeBase};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CioRoutine {
    PutD,
    Put,
    PutE,
    PutDE,
    Print,
    PrintE,
    PrintD,
    PrintDE,
    GetD,
    Close,
    Open,
    Xio,
    InputD,
    InputMD,
    InputSD,
    InputS,
    NumericInput(NumericInput),
    NumericPrint(NumericPrint),
    Note,
    Point,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CioCommand {
    Fixed(u8),
    Argument(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CioDevice {
    Argument(u8),
    Fixed(u8),
    Current,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CioCharacter {
    Read,
    Argument(u8),
    Fixed(u8),
    Memory(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CioBuffer {
    /// IOCB length is zero. GET forwards incoming Y in A to the device.
    /// PUT supplies the selected byte in A.
    Character(CioCharacter),
    CloseDescriptor,
    FilenameCopy {
        argument: u8,
        destination: FilenameBuffer,
    },
    /// The length byte is read before dispatch. Zero skips CIOV.
    CountedString {
        argument: u8,
    },
    /// The header supplies the length, and the payload begins at string + 1.
    /// An empty payload skips the first dispatch and leaves Z set. Some paths
    /// then send a byte in A with command $0B if XIOstr returns with Z set.
    StringOutput {
        argument: u8,
        end_on_zero: Option<u8>,
    },
    /// A counted decimal magnitude. The optional sign and line ending are
    /// separate single-character CIO transfers before and after the magnitude.
    IntegerOutput {
        staging: u16,
        integer: FundType,
        uses_fpp: bool,
        negative_prefix: Option<u8>,
        end: Option<u8>,
    },
    /// With an ordinary destination, the device receives the requested byte count and payload address
    /// `destination + 1`. Zero skips dispatch. The wrapper replaces the
    /// header with the low byte of the returned count minus one, saturating at zero.
    RecordInput {
        destination: InputDestination,
        maximum: InputMaximum,
    },
    /// The wrapper uses IOCB auxiliary bytes for the transfer.
    NoTransfer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InputDestination {
    Argument(u8),
    Fixed(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InputMaximum {
    DestinationHeader,
    Argument(u8),
    Fixed(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CioPosition {
    /// Following successful status handling, copy AUX5 to the byte pointer,
    /// then AUX3 and AUX4 to the word pointer in little-endian order.
    ReadBack { sector_pointer: u8, offset_pointer: u8 },
    /// Before dispatch, stage the sector in AUX3/AUX4 and the offset in AUX5.
    Set { sector_argument: u8, offset_argument: u8 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FilenameBuffer {
    PointerCell(u16),
    Fixed(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CioTransfer {
    pub device: CioDevice,
    pub command: CioCommand,
    pub buffer: CioBuffer,
    /// Possible wrapper writes before CIO dispatch or result/status staging.
    pub scratch: &'static [u8],
    /// Public AUX1/AUX2 argument indices. Zero AUX1 keeps both IOCB bytes.
    pub conditional_aux: Option<(u8, u8)>,
    /// Public result slots after a successful transfer and wrapper return.
    pub successful_result: &'static [u8],
    pub position: Option<CioPosition>,
}

/// Atari CIO preserves application zero page on return. Explicit transfer
/// buffers, Action! wrapper scratch, and the program's error handler are separate.
pub(crate) const APPLICATION_ZP: std::ops::RangeInclusive<u8> = 0x80..=0xff;

pub(crate) fn accesses_bank_controls(base: u16, bytes: u16) -> bool {
    bytes != 0 && ((0xd500..=0xd5ff).contains(&base) || 0xd500u16.wrapping_sub(base) < bytes)
}

impl CioTransfer {
    pub(crate) fn integer_card_output(end_line: bool) -> Self {
        Self {
            device: CioDevice::Current,
            command: CioCommand::Fixed(0x0b),
            buffer: CioBuffer::IntegerOutput {
                staging: super::sys_decimal::FORMAT_STAGING,
                integer: FundType::Card,
                uses_fpp: false,
                negative_prefix: None,
                end: end_line.then_some(0x9b),
            },
            scratch: &[0xa0, 0xa1, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6],
            conditional_aux: None,
            successful_result: &[],
            position: None,
        }
    }

    /// Additional fixed workspace for wrappers whose returning writes can
    /// be bounded. CIO, wrapper scratch, result slots and the selected error
    /// handler contribute their own effects.
    pub(crate) fn reviewed_return_workspace(&self) -> Option<&'static [(u16, u16)]> {
        match self.buffer {
            // Prt's conditional EOL changes the IOCB command and re-enters CIO.
            // The string stays read-only, and ChkErr runs after the final transfer.
            CioBuffer::Character(_)
            | CioBuffer::CloseDescriptor
            | CioBuffer::StringOutput { .. } => Some(&[]),
            CioBuffer::RecordInput {
                destination: InputDestination::Fixed(NumericInput::BUFFER),
                maximum: InputMaximum::Fixed(NumericInput::MAXIMUM),
            } => Some(&NumericInput::RETURN_WORKSPACE),
            // PrintC and PrintCE format into the fixed CToStr buffer.
            CioBuffer::IntegerOutput {
                integer: FundType::Card,
                uses_fpp: false,
                ..
            } => Some(&[(
                super::sys_decimal::FORMAT_STAGING,
                super::sys_decimal::FORMAT_STAGING + 5,
            )]),
            CioBuffer::IntegerOutput {
                integer: FundType::Card,
                uses_fpp: true,
                ..
            } if self.device == CioDevice::Current => Some(&super::sys_decimal::FORMAT_WORKSPACE),
            _ => None,
        }
    }
}

impl CioRoutine {
    const EOL: u8 = 0x9b;

    pub(crate) fn for_interface(name: &str) -> Option<Self> {
        match crate::runtime_bindings::binding_key(name).as_str() {
            "SYS.PUTD" => Some(Self::PutD),
            "SYS.PUT" => Some(Self::Put),
            "SYS.PUTE" => Some(Self::PutE),
            "SYS.PUTDE" => Some(Self::PutDE),
            "SYS.PRINT" => Some(Self::Print),
            "SYS.PRINTE" => Some(Self::PrintE),
            "SYS.PRINTD" => Some(Self::PrintD),
            "SYS.PRINTDE" => Some(Self::PrintDE),
            "SYS.GETD" => Some(Self::GetD),
            "SYS.CLOSE" => Some(Self::Close),
            "SYS.OPEN" => Some(Self::Open),
            "SYS.XIO" => Some(Self::Xio),
            "SYS.INPUTD" => Some(Self::InputD),
            "SYS.INPUTMD" => Some(Self::InputMD),
            "SYS.INPUTSD" => Some(Self::InputSD),
            "SYS.INPUTS" => Some(Self::InputS),
            "SYS.NOTE" => Some(Self::Note),
            "SYS.POINT" => Some(Self::Point),
            other => NumericInput::for_interface(other).map(Self::NumericInput)
                .or_else(|| NumericPrint::for_interface(other).map(Self::NumericPrint)),
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::PutD => "PUTD",
            Self::Put => "PUT",
            Self::PutE => "PUTE",
            Self::PutDE => "PUTDE",
            Self::Print => "PRINT",
            Self::PrintE => "PRINTE",
            Self::PrintD => "PRINTD",
            Self::PrintDE => "PRINTDE",
            Self::GetD => "GETD",
            Self::Close => "CLOSE",
            Self::Open => "OPEN",
            Self::Xio => "XIO",
            Self::InputD => "INPUTD",
            Self::InputMD => "INPUTMD",
            Self::InputSD => "INPUTSD",
            Self::InputS => "INPUTS",
            Self::NumericInput(input) => input.name(),
            Self::NumericPrint(print) => print.name(),
            Self::Note => "NOTE",
            Self::Point => "POINT",
        }
    }

    pub(crate) fn transfer(self, runtime: Runtime) -> CioTransfer {
        use CioCommand::{Argument, Fixed};
        let device = match self {
            Self::Put | Self::PutE | Self::Print | Self::PrintE | Self::InputS => CioDevice::Current,
            Self::NumericInput(input) => input.device(),
            Self::NumericPrint(print) => print.device(),
            _ => CioDevice::Argument(0),
        };
        let (command, buffer, scratch, conditional_aux): (_, _, &[u8], _) = match self {
            Self::PutD | Self::Put | Self::PutE | Self::PutDE => {
                let character = match self {
                    Self::PutD => CioCharacter::Argument(1),
                    Self::Put => CioCharacter::Argument(0),
                    _ => CioCharacter::Fixed(Self::EOL),
                };
                let scratch: &[u8] = if self == Self::PutDE { &[0xa0, 0xa4] } else { &[0xa0, 0xa1, 0xa4] };
                (Fixed(0x0b), CioBuffer::Character(character), scratch, None)
            }
            Self::Print | Self::PrintE | Self::PrintD | Self::PrintDE => {
                let record = matches!(self, Self::PrintE | Self::PrintDE);
                let argument = u8::from(device != CioDevice::Current);
                let scratch: &[u8] = if device == CioDevice::Current { &[0xa1, 0xa3, 0xa5, 0xa6] } else { &[0xa3, 0xa5, 0xa6] };
                (Fixed(if record { 0x09 } else { 0x0b }),
                    CioBuffer::StringOutput { argument, end_on_zero: record.then_some(Self::EOL) }, scratch, None)
            }
            Self::GetD => (
                Fixed(0x07),
                CioBuffer::Character(CioCharacter::Read),
                &[0xa0, 0xa4],
                None,
            ),
            Self::Close => (
                Fixed(0x0c),
                CioBuffer::CloseDescriptor,
                &[0xa3, 0xa5, 0xa6],
                None,
            ),
            Self::Open => {
                let destination = match runtime {
                    Runtime::ActionCart => FilenameBuffer::PointerCell(0x009b),
                    Runtime::Standalone => FilenameBuffer::Fixed(0x0500),
                };
                (
                    Fixed(0x03),
                    CioBuffer::FilenameCopy {
                        argument: 1,
                        destination,
                    },
                    &[0xa1, 0xa2, 0xa5, 0xa6],
                    Some((2, 3)),
                )
            }
            Self::Xio => (
                Argument(2),
                CioBuffer::CountedString { argument: 5 },
                &[],
                Some((3, 4)),
            ),
            Self::InputD | Self::InputMD | Self::InputSD | Self::InputS => {
                let (argument, maximum, scratch): (_, _, &[u8]) = match self {
                    Self::InputD => (1, InputMaximum::DestinationHeader, &[0xa0, 0xa3, 0xa5, 0xa6]),
                    Self::InputMD => (1, InputMaximum::Argument(2), &[0xa0, 0xa1, 0xa2, 0xa3, 0xa5, 0xa6]),
                    Self::InputSD => (1, InputMaximum::Fixed(255), &[0xa0, 0xa1, 0xa2, 0xa3, 0xa5, 0xa6]),
                    Self::InputS => (0, InputMaximum::Fixed(255), &[0xa0, 0xa1, 0xa2, 0xa3, 0xa5, 0xa6]),
                    _ => unreachable!(),
                };
                (Fixed(0x05), CioBuffer::RecordInput { destination: InputDestination::Argument(argument), maximum }, scratch, None)
            }
            Self::NumericInput(_) => (Fixed(0x05), CioBuffer::RecordInput {
                destination: InputDestination::Fixed(NumericInput::BUFFER), maximum: InputMaximum::Fixed(NumericInput::MAXIMUM),
            }, &[0xa0, 0xa1, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6], None),
            Self::NumericPrint(print) => (Fixed(0x0b), CioBuffer::IntegerOutput {
                staging: super::sys_decimal::FORMAT_STAGING,
                integer: print.integer(),
                uses_fpp: true,
                negative_prefix: (print.integer() == FundType::Int).then_some(b'-'),
                end: print.ends_line().then_some(Self::EOL),
            }, &[0xa0, 0xa1, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6], None),
            Self::Note => (Fixed(0x26), CioBuffer::NoTransfer, &[0xa1, 0xa2], None),
            Self::Point => (Fixed(0x25), CioBuffer::NoTransfer, &[0xa1], None),
        };
        CioTransfer {
            device,
            command,
            buffer,
            scratch,
            conditional_aux,
            successful_result: match self {
                Self::GetD => &[0xa0],
                Self::NumericInput(input) => input.successful_result(),
                _ => &[],
            },
            position: match self {
                Self::Note => Some(CioPosition::ReadBack { sector_pointer: 1, offset_pointer: 2 }),
                Self::Point => Some(CioPosition::Set { sector_argument: 1, offset_argument: 2 }),
                _ => None,
            },
        }
    }

    pub(crate) fn matches_signature(self, signature: &SemRoutineSignature) -> bool {
        let byte = ValueType {
            base: ValueTypeBase::Fund(FundType::Byte),
            pointer: false,
        };
        let character = ValueType {
            base: ValueTypeBase::Fund(FundType::Char),
            pointer: false,
        };
        let string = ValueType {
            pointer: true,
            ..character.clone()
        };
        match self {
            Self::PutD => {
                signature.kind == RoutineKind::Proc
                    && signature.return_type.is_none()
                    && signature.params == [byte, character]
            }
            Self::Put => signature.kind == RoutineKind::Proc
                && signature.return_type.is_none() && signature.params == [character],
            Self::PutE => signature.kind == RoutineKind::Proc
                && signature.return_type.is_none() && signature.params.is_empty(),
            Self::Print | Self::PrintE | Self::InputS => signature.kind == RoutineKind::Proc
                && signature.return_type.is_none() && signature.params == [string],
            Self::GetD => {
                matches!(signature.kind, RoutineKind::Func { .. })
                    && signature.return_type.as_ref() == Some(&character)
                    && signature.params == [byte]
            }
            Self::Close | Self::PutDE => {
                signature.kind == RoutineKind::Proc
                    && signature.return_type.is_none()
                    && signature.params == [byte]
            }
            Self::Open => {
                signature.kind == RoutineKind::Proc
                    && signature.return_type.is_none()
                    && signature.params == [byte.clone(), string, byte.clone(), byte]
            }
            Self::Xio => {
                signature.kind == RoutineKind::Proc
                    && signature.return_type.is_none()
                    && signature.params
                        == [
                            byte.clone(),
                            byte.clone(),
                            byte.clone(),
                            byte.clone(),
                            byte,
                            string,
                        ]
            }
            Self::InputD | Self::InputSD | Self::PrintD | Self::PrintDE => signature.kind == RoutineKind::Proc
                && signature.return_type.is_none() && signature.params == [byte, string],
            Self::InputMD => signature.kind == RoutineKind::Proc
                && signature.return_type.is_none() && signature.params == [byte.clone(), string, byte],
            Self::NumericInput(input) => input.matches_signature(signature),
            Self::NumericPrint(print) => print.matches_signature(signature),
            Self::Note | Self::Point => {
                let note = self == Self::Note;
                let sector = ValueType { base: ValueTypeBase::Fund(FundType::Card), pointer: note };
                let offset = ValueType { pointer: note, ..byte.clone() };
                signature.kind == RoutineKind::Proc
                    && signature.return_type.is_none() && signature.params == [byte, sector, offset]
            }
        }
    }

    pub(crate) fn address(self) -> u16 {
        match self {
            Self::PutD => 0xa4d1,
            Self::Put => 0xa4ce,
            Self::PutE => 0xa4cc,
            Self::PutDE => 0xa4da,
            Self::Print => 0xa47f,
            Self::PrintE => 0xa46c,
            Self::PrintD => 0xa486,
            Self::PrintDE => 0xa473,
            Self::GetD => 0xa4ad,
            Self::Close => 0xa479,
            Self::Open => 0xa444,
            Self::Xio => 0xa4de,
            Self::InputD => 0xa4a7,
            Self::InputMD => 0xa499,
            Self::InputSD => 0xa493,
            Self::InputS => 0xa48c,
            Self::NumericInput(input) => input.address(),
            Self::NumericPrint(print) => print.address(),
            Self::Note => 0xa60d,
            Self::Point => 0xa634,
        }
    }

    pub(crate) fn linked_backward_branch(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::PutDE => Some(("PUTDE", "PUTD1")),
            Self::NumericPrint(print) if print.device() == CioDevice::Argument(0) && print.ends_line() =>
                Self::PutDE.linked_backward_branch(),
            _ => None,
        }
    }

    pub(crate) fn matches_cart(self, address: u16) -> bool {
        let entry: &[u8] = match self {
            Self::PutD => &[0x86, 0xa1, 0xa4, 0xa1, 0xa2, 0x0b, 0x4c, 0xaf, 0xa4],
            Self::Put => &[0xaa, 0xa5, 0xb7],
            Self::PutE => &[0xa9, Self::EOL],
            Self::PutDE => &[0xa0, Self::EOL, 0xd0, 0xf7],
            Self::Print | Self::PrintE => &[0x86, 0xa1, 0xaa, 0xa4, 0xa1, 0xa5, 0xb7],
            Self::PrintD => &[0x20, 0x6e, 0xb0, 0x4c, 0xa5, 0xa3],
            Self::PrintDE => &[0x20, 0x0c, 0xb0, 0x4c, 0xa5, 0xa3],
            Self::GetD => &[0xa2, 0x07],
            Self::Close => &[0x20, 0x26, 0xb0, 0x4c, 0xa5, 0xa3],
            Self::Open => &[
                0x48, 0x86, 0xa1, 0x84, 0xa2, 0xa8, 0xa9, 0x00, 0x99, 0xc0, 0x05, 0xa8, 0xb1, 0xa1,
                0x91, 0x9b, 0xa8, 0xc8, 0xa9, 0x9b, 0xd0, 0x02, 0xb1, 0xa1, 0x91, 0x9b, 0x88, 0xd0,
                0xf9, 0x68, 0xa6, 0x9b, 0xa4, 0x9c, 0x20, 0x04, 0xb0, 0x4c, 0xa5, 0xa3,
            ],
            Self::Xio => &[0x20, 0x3a, 0xb0, 0x4c, 0xa5, 0xa3],
            Self::InputD => &[0x20, 0xb6, 0xb0, 0x4c, 0xa5, 0xa3],
            Self::InputMD => &[0x48, 0x86, 0xa1, 0x84, 0xa2, 0xa0, 0, 0xa5, 0xa3, 0x91, 0xa1, 0x68, 0xa4, 0xa2],
            Self::InputSD => &[0x48, 0xa9, 0xff, 0x85, 0xa3, 0x68],
            Self::InputS => &[0x86, 0xa2, 0xaa, 0xa4, 0xa2, 0xa5, 0xb7],
            Self::NumericInput(input) => return input.matches_cart(address),
            Self::NumericPrint(print) => return print.matches_cart(address) && cart_status_matches(),
            Self::Note => &[
                0x86, 0xa1, 0x84, 0xa2, 0x0a, 0x0a, 0x0a, 0x0a, 0xaa, 0xa9, 0x26, 0x9d, 0x42,
                3, 0x20, 0x56, 0xe4, 0x20, 0xa5, 0xa3, 0xa0, 0, 0xbd, 0x4e, 3, 0x91, 0xa3,
                0xbd, 0x4c, 3, 0x91, 0xa1, 0xbd, 0x4d, 3, 0xc8, 0x91, 0xa1, 0x60,
            ],
            Self::Point => &[
                0x86, 0xa1, 0x0a, 0x0a, 0x0a, 0x0a, 0xaa, 0x98, 0x9d, 0x4d, 3, 0xa5, 0xa1,
                0x9d, 0x4c, 3, 0xa5, 0xa3, 0x9d, 0x4e, 3, 0xa9, 0x25, 0x9d, 0x42, 3, 0x20,
                0x56, 0xe4, 0x4c, 0xa5, 0xa3,
            ],
        };
        address == self.address()
            && cart_matches(address, entry)
            && match self {
                Self::PutD | Self::GetD => cart_character_io_matches(),
                Self::Put => Self::PutD.matches_cart(Self::PutD.address()),
                Self::PutE => Self::Put.matches_cart(Self::Put.address()),
                Self::PutDE => cart_put_character_matches(),
                Self::Print => Self::PrintD.matches_cart(Self::PrintD.address()),
                Self::PrintE => Self::PrintDE.matches_cart(Self::PrintDE.address()),
                Self::PrintD => cart_output_dispatch_matches(),
                Self::PrintDE => cart_matches(0xb00c, &[
                    0x86, 0xa5, 0x84, 0xa6, 0xa2, 0, 0x86, 0xa3, 0xa0, 9, 0x20, 0x3a, 0xb0,
                    0xd0, 0x0a, 0xa9, 0x0b, 0x9d, 0x42, 3, 0xa9, Self::EOL, 0x4c, 0x56, 0xe4, 0x60,
                ]) && cart_xiostr_matches(),
                Self::Close => {
                    cart_matches(
                        0xb026,
                        &[
                            0xa2, 0xb0, 0x86, 0xa6, 0x91, 0xa5, 0xa0, 0x0c, 0xd0, 0x04, 0x84, 0xa6,
                            0xa0, 0x05, 0x86, 0xa5, 0xa2, 0x00, 0x86, 0xa3,
                        ],
                    ) && cart_xiostr_matches()
                }
                Self::Open => cart_open_device_matches(),
                Self::Xio => cart_xiostr_matches(),
                Self::InputD => cart_record_input_matches(),
                Self::InputMD => Self::InputD.matches_cart(Self::InputD.address()),
                Self::InputSD => Self::InputMD.matches_cart(Self::InputMD.address()),
                Self::InputS => Self::InputSD.matches_cart(Self::InputSD.address()),
                Self::NumericInput(_) | Self::NumericPrint(_) => unreachable!(),
                Self::Note | Self::Point => true,
            }
            && cart_status_matches()
    }

    pub(crate) fn matches_linked(self, image: &RuntimeImage, unit: &str, name: &str) -> bool {
        if unit != "SYSIO" || !name.eq_ignore_ascii_case(self.name()) {
            return false;
        }
        let Some(body) = linked_routine(image, unit, self.name()) else {
            return false;
        };
        if !self.matches_signature(&body.signature) {
            return false;
        }
        let matched = match self {
            Self::PutD => {
                body_matches(body, "a186 a1a4")
                    && adjacent(image, "PUTD", "PUTD1")
                    && linked_put_character_matches(image)
            }
            Self::Put => body_matches(body, "aa a5 @DEVICE")
                && adjacent(image, "PUT", "PUTD") && Self::PutD.matches_linked(image, unit, "PUTD"),
            Self::PutE => body_matches(body, "a9 @EOL") && linked_eol_matches(image)
                && adjacent(image, "PUTE", "PUT") && Self::Put.matches_linked(image, unit, "PUT"),
            Self::PutDE => body_matches(body, "a0 @EOL f7d0") && linked_eol_matches(image)
                && adjacent(image, "PUTD1", "PUTDE") && linked_put_character_matches(image),
            Self::Print | Self::PrintE => {
                let next = if self == Self::Print { Self::PrintD } else { Self::PrintDE };
                body_matches(body, "a186 aa a1a4 a5 @DEVICE")
                    && adjacent(image, self.name(), next.name()) && next.matches_linked(image, unit, next.name())
            }
            Self::PrintD => body_matches(body, "20 @OUTPUT 4c @CHKERR") && linked_output_dispatch_matches(image),
            Self::PrintDE => body_matches(body, "20 @PRT 4c @CHKERR")
                && linked_body_matches(image, "SYSLIB", "PRT", "a586 a684 a2 0 a386 9a0 20 @XIOSTR ad0 ba9 9d 342 9ba9 4c e456 60")
                && linked_xiostr_matches(image),
            Self::GetD => body_matches(body, "7a2") && adjacent(image, "GETD", "CCIO") && linked_character_io_matches(image),
            Self::Close => {
                body_matches(body, "20 @CLOS 4c @CHKERR")
                    && linked_body_matches(image, "SYSLIB", "CLOS", "ffa2 a686 ca0 ad0")
                    && adjacent(image, "CLOS", "OUTPUT")
                    && linked_output_dispatch_matches(image)
            }
            Self::Open => {
                linked_open_matches(image, body)
                    && linked_body_matches(image, "SYSLIB", "OPN", "a586 a684 3a0 4c @XIOSTR")
                    && linked_xiostr_matches(image)
            }
            Self::Xio => {
                body_matches(body, "20 @XIOSTR 4c @CHKERR") && linked_xiostr_matches(image)
            }
            Self::InputD => body_matches(body, "20 @INS 4c @CHKERR")
                && linked_body_matches(image, "SYSIO", "INS", "20 @IN a084 bd 348 3f0 38 1e9 a0 0 a591 a0a4 60")
                && linked_input_dispatch_matches(image),
            Self::InputMD => body_matches(body, "48 a186 a284 a0 0 a3a5 a191 68 a2a4")
                && adjacent(image, "INPUTMD", "INPUTD") && Self::InputD.matches_linked(image, unit, "INPUTD"),
            Self::InputSD => body_matches(body, "48 ffa9 a385 68")
                && adjacent(image, "INPUTSD", "INPUTMD") && Self::InputMD.matches_linked(image, unit, "INPUTMD"),
            Self::InputS => body_matches(body, "a286 aa a2a4 a5 @DEVICE")
                && adjacent(image, "INPUTS", "INPUTSD") && Self::InputSD.matches_linked(image, unit, "INPUTSD"),
            Self::NumericInput(input) => return input.matches_linked(image),
            Self::NumericPrint(print) => print.matches_linked(image),
            Self::Note => body_matches(body, concat!(
                "a186 a284 a0a a0a aa 26a9 9d 342 20 e456 20 @CHKERR a0 0 ",
                "bd 34e a391 bd 34c a191 bd 34d c8 a191 60",
            )),
            Self::Point => body_matches(body,
                "a186 a0a a0a 98aa 9d 34d a1a5 9d 34c a3a5 9d 34e 25a9 9d 342 20 e456 4c @CHKERR",
            ),
        };
        matched && linked_status_matches(image)
    }
}

fn cart_character_io_matches() -> bool {
    cart_matches(0xa4af, &[
        0x86, 0xa4, 0x0a, 0x0a, 0x0a, 0x0a, 0xaa, 0xa5, 0xa4, 0x9d, 0x42, 0x03,
        0xa9, 0x00, 0x9d, 0x48, 0x03, 0x9d, 0x49, 0x03, 0x98, 0x20, 0x56, 0xe4,
        0x85, 0xa0, 0x4c, 0xa5, 0xa3,
    ])
}

fn linked_character_io_matches(image: &RuntimeImage) -> bool {
    linked_body_matches(image, "SYSIO", "CCIO",
        "a486 a0a a0a aa a4a5 9d 342 a9 0 9d 348 9d 349 98 20 e456 a085 4c @CHKERR")
}

pub(super) fn cart_put_character_matches() -> bool {
    cart_matches(0xa4d5, &[0xa2, 0x0b, 0x4c, 0xaf, 0xa4]) && cart_character_io_matches()
}

pub(super) fn linked_put_character_matches(image: &RuntimeImage) -> bool {
    linked_body_matches(image, "SYSIO", "PUTD1", "ba2 4c @CCIO") && linked_character_io_matches(image)
}

fn linked_eol_matches(image: &RuntimeImage) -> bool {
    image.semir.modules.iter().flat_map(|m| &m.items).any(|item| {
        matches!(item, SemItem::Define(define)
            if short_name(&define.symbol.qualified_name).eq_ignore_ascii_case("EOL") && define.value == "$9B")
    })
}

pub(super) fn cart_output_dispatch_matches() -> bool {
    cart_matches(0xb06e, &[0x84, 0xa6, 0xa0, 0x0b, 0xd0, 0xc0])
        && cart_matches(0xb034, &[0x86, 0xa5, 0xa2, 0, 0x86, 0xa3]) && cart_xiostr_matches()
}

pub(super) fn linked_output_dispatch_matches(image: &RuntimeImage) -> bool {
    linked_body_matches(image, "SYSLIB", "OUTPUT", "a684 ba0 4d0")
        && adjacent(image, "OUTPUT", "IN") && linked_input_dispatch_matches(image)
}

fn cart_record_input_matches() -> bool {
    cart_matches(0xb0b6, &[0x20, 0x30, 0xb0, 0x84, 0xa0, 0xbd, 0x48, 3, 0xf0, 3,
        0x38, 0xe9, 1, 0xa0, 0, 0x91, 0xa5, 0xa4, 0xa0, 0x60])
        && cart_matches(0xb030, &[0x84, 0xa6, 0xa0, 5, 0x86, 0xa5, 0xa2, 0, 0x86, 0xa3])
        && cart_xiostr_matches()
}

fn linked_input_dispatch_matches(image: &RuntimeImage) -> bool {
    linked_body_matches(image, "SYSLIB", "IN", "a684 5a0 a586 a2 0 a386")
        && adjacent(image, "IN", "XIOSTR")
        && linked_xiostr_matches(image)
}

pub(super) fn cart_open_device_matches() -> bool {
    cart_matches(0xb004, &[0x86, 0xa5, 0x84, 0xa6, 0xa0, 0x03, 0xd0, 0x2e]) && cart_xiostr_matches()
}

fn cart_xiostr_matches() -> bool {
    cart_matches(0xb025, &[0x60])
        && cart_matches(
            0xb03a,
            &[
                0x0a, 0x0a, 0x0a, 0x0a, 0xaa, 0x98, 0x9d, 0x42, 0x03, 0xa5, 0xa3, 0xf0, 0x0a, 0x9d,
                0x4a, 0x03, 0xa5, 0xa4, 0x9d, 0x4b, 0x03, 0xa9, 0x00, 0xa8, 0x9d, 0x49, 0x03, 0xb1,
                0xa5, 0x9d, 0x48, 0x03, 0xf0, 0xc9, 0x18, 0xa5, 0xa5, 0x69, 0x01, 0x9d, 0x44, 0x03,
                0xa5, 0xa6, 0x69, 0x00, 0x9d, 0x45, 0x03, 0x4c, 0x56, 0xe4,
            ],
        )
}

fn linked_xiostr_matches(image: &RuntimeImage) -> bool {
    linked_body_matches(
        image,
        "SYSLIB",
        "XIOSTR",
        concat!(
            "a0a a0a 98aa 9d 342 a3a5 af0 9d 34a a4a5 9d 34b a9 0 9da8 349 ",
            "a5b1 9d 348 12f0 18 a5a5 169 9d 344 a6a5 69 0 9d 345 4c e456 60",
        ),
    )
}

fn linked_open_matches(image: &RuntimeImage, body: &crate::semantic::ir::SemRoutine) -> bool {
    body_matches(body, concat!(
        "48 a186 a284 a8 a9 0 99 @EOF a8 a1b1 8d @OPENBUF a8 c8 9ba9 2d0 ",
        "a1b1 99 @OPENBUF 88 f8d0 68 a2 @OPENBUFL a0 @OPENBUFH 20 @OPN 4c @CHKERR",
    )) && [("OPENBUF", "$0500"), ("OPENBUFL", "$00"), ("OPENBUFH", "$05")]
        .iter().all(|(name, value)| image.semir.modules.iter().flat_map(|m| &m.items).any(|item|
            matches!(item, SemItem::Define(define)
                if short_name(&define.symbol.qualified_name).eq_ignore_ascii_case(name) && define.value == *value)))
}
pub(super) fn cart_status_matches() -> bool {
    super::sys_error::ErrorEntry::Break.matches_cart(0xa7da) && cart_matches(
        0xa3a5,
        &[
            0x10, 0x16, 0xc0, 0x88, 0xf0, 0x08, 0x98, 0xc0, 0x80, 0xf0, 0x11, 0x4c, 0xcb, 0x04,
            0x8a, 0x4a, 0x4a, 0x4a, 0x4a, 0xaa, 0x98, 0x9d, 0xc0, 0x05, 0xde, 0x95, 0xa3, 0x60,
            0xa2, 0x01, 0x86, 0x11, 0x48, 0x20, 0xda, 0xa7, 0x68, 0xa8, 0x60,
        ],
    )
}

fn linked_status_matches(image: &RuntimeImage) -> bool {
    linked_body_matches(
        image,
        "SYSIO",
        "CHKERR",
        "1910 88c0 bf0 98 80c0 3d0 4c @BREAK1 4c @ERROR 8a 4a4a 4a4a 98aa 9d @EOF 60",
    ) && super::sys_error::ErrorEntry::Error.matches_linked(image, "SYSLIB", "ERROR")
        && linked_body_matches(image, "SYSIO", "BREAK1", "1a2 1186 48 20 @BREAK 68 a8 60")
        && super::sys_error::ErrorEntry::Break.matches_linked(image, "SYSLIB", "BREAK")
}

pub(super) fn linked_routine<'a>(
    image: &'a RuntimeImage,
    unit: &str,
    name: &str,
) -> Option<&'a crate::semantic::ir::SemRoutine> {
    if image.routine_units.get(name)?.name != unit {
        return None;
    }
    image
        .semir
        .modules
        .iter()
        .flat_map(|m| &m.items)
        .find_map(|item| match item {
            SemItem::Routine(routine)
                if short_name(&routine.symbol.qualified_name).eq_ignore_ascii_case(name)
                    && routine.locals.is_empty()
                    && matches!(
                        routine.system_address.as_ref().map(|v| &v.kind),
                        Some(SemExprKind::CurrentLocation)
                    ) =>
            {
                Some(routine)
            }
            _ => None,
        })
}

fn body_matches(routine: &crate::semantic::ir::SemRoutine, expected: &str) -> bool {
    matches!(routine.body.as_slice(), [SemStmt::MachineBlock { items, resolved_symbols, .. }]
        if matches_items(items, resolved_symbols, expected))
}

pub(super) fn linked_body_matches(image: &RuntimeImage, unit: &str, name: &str, expected: &str) -> bool {
    linked_routine(image, unit, name).is_some_and(|routine| body_matches(routine, expected))
}

pub(super) fn adjacent(image: &RuntimeImage, first: &str, second: &str) -> bool {
    let mut items = image.semir.modules.iter().flat_map(|m| &m.items).peekable();
    items.any(|item| {
        matches!(item, SemItem::Routine(routine)
        if short_name(&routine.symbol.qualified_name).eq_ignore_ascii_case(first))
    }) && matches!(items.next(), Some(SemItem::Routine(routine))
            if short_name(&routine.symbol.qualified_name).eq_ignore_ascii_case(second))
}
