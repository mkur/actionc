//! Entry facts for named ZP homes. A reviewed wrapper can still dispatch to a
//! device or error handler with unknown returning writes.
use super::*;
use crate::callee6502::sys_cio::{
    CioBuffer, CioCharacter, CioDevice, CioPosition, CioRoutine, FilenameBuffer, InputDestination,
    InputMaximum,
};
use crate::callee6502::sys_formatted::FormattedOutput;
use crate::callee6502::sys_graphics::GraphicsRoutine;
use crate::mir6502::analysis::known_callees::MirKnownMemoryWrites;
use crate::runtime::Runtime;

const BYTE: MirDirectParamAbi = MirDirectParamAbi::Scalar(MirAbiIntegerWidth::Byte);
const WORD: MirDirectParamAbi = MirDirectParamAbi::Scalar(MirAbiIntegerWidth::Word);
const PTR: MirDirectParamAbi = MirDirectParamAbi::Pointer;

fn public_abi(review: SysReview) -> Option<(&'static [MirDirectParamAbi], MirDirectResultAbi)> {
    use CioRoutine::*;
    let mut result = MirDirectResultAbi::Void;
    let params: &[_] = match review {
        SysReview::Cio(kind) => match kind {
            PutD => &[BYTE, BYTE],
            Put | PutDE | Close => &[BYTE],
            PutE => &[],
            GetD => {
                result = MirDirectResultAbi::Scalar(MirAbiIntegerWidth::Byte);
                &[BYTE]
            }
            Open => &[BYTE, PTR, BYTE, BYTE],
            Xio => &[BYTE, BYTE, BYTE, BYTE, BYTE, PTR],
            Note => &[BYTE, PTR, PTR],
            Point => &[BYTE, WORD, BYTE],
            Print | PrintE | InputS => &[PTR],
            PrintD | PrintDE | InputD | InputSD => &[BYTE, PTR],
            InputMD => &[BYTE, PTR, BYTE],
            NumericInput(input) => {
                result = MirDirectResultAbi::Scalar(if input.successful_result().len() == 1 {
                    MirAbiIntegerWidth::Byte
                } else {
                    MirAbiIntegerWidth::Word
                });
                if input.device() == CioDevice::Current {
                    &[]
                } else {
                    &[BYTE]
                }
            }
            NumericPrint(print) => match (print.device(), print.integer()) {
                (CioDevice::Current, crate::ast::FundType::Byte) => &[BYTE],
                (CioDevice::Current, _) => &[WORD],
                (_, crate::ast::FundType::Byte) => &[BYTE, BYTE],
                _ => &[BYTE, WORD],
            },
        },
        SysReview::IntegerCardOutput { .. } | SysReview::Formatted(FormattedOutput::PrintH) => &[WORD],
        SysReview::Formatted(FormattedOutput::PrintF) => &[PTR, WORD, WORD, WORD, WORD, WORD],
        SysReview::Graphics(graphics) => match graphics {
            GraphicsRoutine::Graphics => &[BYTE],
            GraphicsRoutine::Locate => {
                result = MirDirectResultAbi::Scalar(MirAbiIntegerWidth::Byte);
                &[WORD, BYTE]
            }
            GraphicsRoutine::DrawTo | GraphicsRoutine::Plot | GraphicsRoutine::Fill => {
                &[WORD, BYTE]
            }
            GraphicsRoutine::Position | GraphicsRoutine::SetColor => return None,
        },
        _ => return None,
    };
    Some((params, result))
}

pub(super) fn checked_entry(
    program: &MirProgram,
    op: &MirOp,
) -> Option<(SysReview, Runtime, &'static [MirDirectParamAbi])> {
    let MirOp::Call { abi, args, .. } = op else {
        return None;
    };
    let binding = abi.library.as_ref()?;
    let review = binding.sys_review?;
    let (params, result) = public_abi(review)?;
    let interface = &binding.interface;
    if !crate::mir6502::abi::direct_parameter_frame_matches(interface)
        || interface.frame.direct_parameter_abi.as_deref() != Some(params)
        || interface.direct_result_abi != Some(result)
        || !abi.params.iter().eq(args.iter().map(|arg| &arg.home))
    {
        return None;
    }
    // PrintF accepts a format followed by up to five words. Its wrapper
    // reads the entire argument window even when trailing words are omitted.
    let supplied = if review == SysReview::Formatted(FormattedOutput::PrintF) {
        let bytes: usize = args
            .iter()
            .map(|a| usize::from(crate::mir6502::abi::action_arg_width_bytes(a.width)))
            .sum();
        if bytes < 2 || bytes % 2 != 0 {
            return None;
        }
        params.get(..bytes / 2)?
    } else {
        params
    };
    crate::mir6502::abi::canonical_argument_lanes(supplied, args).ok()?;
    crate::mir6502::abi::validate_direct_call_result(interface, op).ok()?;
    let runtime = current_binding(program, op)?.runtime;
    Some((review, runtime, params))
}

pub(in crate::mir6502) fn cio_runtime(program: &MirProgram, op: &MirOp) -> Option<Runtime> {
    checked_entry(program, op).map(|(_, runtime, _)| runtime)
}

pub(in crate::mir6502) fn has_cio_entry(program: &MirProgram, op: &MirOp) -> bool {
    cio_runtime(program, op).is_some()
}

pub(in crate::mir6502) fn reviewed_cio_transfer(
    program: &MirProgram,
    op: &MirOp,
) -> Option<CioTransfer> {
    let (review, runtime, _) = checked_entry(program, op)?;
    cio_transfer(review, runtime)
}

/// The indexed-address corridor additionally requires Plot's exact transfer.
pub(in crate::mir6502) fn plot_source_home_transfer(
    program: &MirProgram,
    op: &MirOp,
) -> Option<CioTransfer> {
    let (review @ SysReview::Graphics(GraphicsRoutine::Plot), runtime, _) =
        checked_entry(program, op)?
    else {
        return None;
    };
    super::super::error::fixed_default_call(op).then(|| cio_transfer(review, runtime))?
}

/// CIO may change OS state and the IOCB. The wrapper, validated workspace and
/// returning handler can further restrict the application ZP guarantee.
pub(in crate::mir6502) fn cio_home_writes(
    transfer: &CioTransfer,
    workspace: &[(u16, u16)],
    handler_writes: Vec<MirMem>,
) -> MirKnownMemoryWrites {
    cio_footprint(transfer.scratch.iter().chain(transfer.successful_result).copied(), workspace, handler_writes)
}

pub(in crate::mir6502::runtime_contracts) fn cio_footprint(
    scratch: impl IntoIterator<Item = u8>,
    workspace: &[(u16, u16)],
    handler_writes: Vec<MirMem>,
) -> MirKnownMemoryWrites {
    let mut writes = MirKnownMemoryWrites::Pointee {
        fixed: handler_writes,
        numeric: workspace.iter().map(|&(start, end)| (start, end - start + 1)).collect(),
        formals: BTreeSet::new(),
        ordinary: false,
        caller_dependent: false,
        opaque_preserves: Some(crate::callee6502::sys_cio::APPLICATION_ZP.collect()),
    };
    for byte in scratch {
        writes.record(MirMem::FixedZeroPage(MirFixedZpSlot(byte)));
    }
    writes
}

fn cio_transfer(review: SysReview, runtime: Runtime) -> Option<CioTransfer> {
    match review {
        SysReview::Cio(kind) => Some(kind.transfer(runtime)),
        SysReview::IntegerCardOutput { end_line } => Some(CioTransfer::integer_card_output(end_line)),
        SysReview::Graphics(GraphicsRoutine::Plot) => Some(CioTransfer {
            device: CioDevice::Fixed(6),
            buffer: CioBuffer::Character(CioCharacter::Memory(0x02fd)),
            scratch: &[0x54, 0x55, 0x56, 0xa0, 0xa1, 0xa4],
            ..CioRoutine::PutD.transfer(runtime)
        }),
        _ => None,
    }
}

pub(in crate::mir6502) fn cio_entry_workspace(
    program: &MirProgram,
    op: &MirOp,
) -> Option<BTreeSet<u8>> {
    let (review, runtime, parameters) = checked_entry(program, op)?;
    let mut bytes = BTreeSet::new();
    match review {
        SysReview::Cio(_) | SysReview::IntegerCardOutput { .. } => {
            let transfer = cio_transfer(review, runtime)?;
            bytes.extend(transfer.scratch);
            bytes.extend(transfer.successful_result);
            if transfer.device == CioDevice::Current {
                bytes.insert(crate::codegen::runtime_zp::DEVICE.address() as u8);
            }
            if let CioBuffer::FilenameCopy {
                destination: FilenameBuffer::PointerCell(cell),
                ..
            } = transfer.buffer
            {
                bytes.extend([cell as u8, (cell + 1) as u8]);
            }
            if matches!(transfer.buffer, CioBuffer::IntegerOutput { uses_fpp: true, .. }) {
                // CToStr initializes FR0 from the integer before IFP and passes
                // that result to FASC. Their temporary bytes are clobbers
                // inside the call; neither service takes them from the caller.
                bytes.extend([0xd4, 0xd5]);
            }
        }
        SysReview::Formatted(format) => {
            bytes.extend(0xa0..=0xa6);
            bytes.insert(crate::codegen::runtime_zp::DEVICE.address() as u8);
            if format == FormattedOutput::PrintF {
                bytes.extend(0xa3..=0xaf); // The wrapper copies all 13 fixed ZP argument bytes.
                bytes.extend([0x8a, 0x8b, 0xc0, 0xc1, 0xc2, 0xd4, 0xd5]);
            }
        }
        SysReview::Graphics(graphics) => match graphics {
            GraphicsRoutine::Graphics => {
                // The editor open can read AUX2 before the screen open writes it.
                bytes.extend(0xa0..=0xa6);
                let display = super::graphics::DISPLAY_ALLOCATION;
                bytes.extend([display.floor_word, display.floor_word + 1, display.ceiling_page]);
            }
            GraphicsRoutine::Plot => {
                bytes.extend(cio_transfer(review, runtime)?.scratch);
            }
            GraphicsRoutine::Locate => {
                bytes.extend(0x54..=0x56);
                bytes.extend(0x5a..=0x5c);
                bytes.extend(CioRoutine::GetD.transfer(runtime).scratch);
            }
            GraphicsRoutine::DrawTo | GraphicsRoutine::Fill => {
                bytes.extend(0x54..=0x56);
                bytes.extend(0xa3..=0xa6); // GrIO sets up the XIO descriptor.
            }
            GraphicsRoutine::Position | GraphicsRoutine::SetColor => return None,
        },
        _ => return None,
    }
    // AUX bytes, string/sector pointers and other fixed outgoing lanes are
    // staged by the caller and need not occur among the wrapper's own stores.
    let width = crate::mir6502::abi::parameter_bytes(parameters)?;
    bytes.extend(
        crate::mir6502::abi::argument_lanes(width)?
            .into_iter()
            .filter_map(|lane| match lane {
                MirParamLane::ZeroPage(slot) => Some(slot.0),
                _ => None,
            }),
    );
    Some(bytes)
}

/// A numeric buffer can observe both the old inline address and its proposed
/// replacement, even when the local's value dies before dispatch.
pub(in crate::mir6502) fn cio_buffer_observations(
    program: &MirProgram,
    op: &MirOp,
    site: Option<(&MirMachineValueAvailability, MirSite)>,
    mut argument: impl FnMut(u16, u16, bool),
) -> Vec<(u16, u16)> {
    let Some((review, runtime, params)) = checked_entry(program, op) else {
        return vec![];
    };
    let offset = |index: u8| {
        params[..usize::from(index)]
            .iter()
            .map(|p| p.width().bytes())
            .sum()
    };
    let mut ranges = Vec::new();
    if review == SysReview::Formatted(FormattedOutput::PrintF) {
        // PF2 can interpret each word as a %S pointer. It indexes the staging
        // area with an eight-bit cursor and reads two consecutive bytes.
        ranges.push((0x05f0, 257));
        for i in 0..params.len() {
            argument(offset(i as u8), 256, false);
        }
        return ranges;
    }
    let Some(transfer) = cio_transfer(review, runtime) else {
        return ranges;
    };
    match transfer.buffer {
        CioBuffer::FilenameCopy {
            argument: index,
            destination,
        } => {
            argument(offset(index), 256, false);
            match destination {
                FilenameBuffer::Fixed(a) => ranges.push((a, 256)),
                FilenameBuffer::PointerCell(a) => {
                    ranges.push((a, 2));
                    if let Some((values, site)) = site
                        && let Some(base) = super::super::buffers::fixed_pointer_at(values, site, a)
                    {
                        // Overwriting the runtime pointer can redirect the rest of the copy.
                        if [a, a + 1, 0xa1, 0xa2]
                            .iter()
                            .any(|p| p.wrapping_sub(base) < 256)
                        {
                            return vec![(0, u16::MAX), (u16::MAX, 1)];
                        }
                        ranges.push((base, 256));
                    }
                }
            }
        }
        CioBuffer::StringOutput {
            argument: index, ..
        }
        | CioBuffer::CountedString { argument: index } => argument(offset(index), 256, false),
        CioBuffer::RecordInput {
            destination: InputDestination::Argument(index),
            maximum,
        } => {
            let maximum = match maximum {
                InputMaximum::Argument(n) => super::super::buffers::argument_byte_value(
                    program,
                    op,
                    offset(n),
                    MirWidth::Byte,
                    site,
                )
                .unwrap_or(255),
                InputMaximum::DestinationHeader => 255,
                InputMaximum::Fixed(n) => n,
            };
            argument(offset(index), 1 + u16::from(maximum), true);
        }
        // The parser follows the returned count after status handling.
        CioBuffer::RecordInput {
            destination: InputDestination::Fixed(a),
            ..
        } => ranges.push((a, DecimalRoutine::PARSER_READ_BYTES)),
        CioBuffer::IntegerOutput { staging, .. } => ranges.push((staging, 6)),
        CioBuffer::Character(CioCharacter::Memory(address)) => ranges.push((address, 1)),
        CioBuffer::NoTransfer | CioBuffer::Character(_) | CioBuffer::CloseDescriptor => {}
    }
    if let Some(CioPosition::ReadBack {
        sector_pointer,
        offset_pointer,
    }) = transfer.position
    {
        argument(offset(sector_pointer), 2, true);
        argument(offset(offset_pointer), 1, true);
    }
    ranges
}
