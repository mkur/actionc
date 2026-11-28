//! Compiler-owned unsigned CARD formatting. CIO and error dispatch stay in SYS.
use crate::asm6502::{InlineAsmMode, InlineAsmRelocationKind, InlineAsmRelocationTarget, assemble};
use crate::callee6502::sys_decimal::FORMAT_STAGING;
use crate::source::Span;

use super::ir::*;

// Consume the binary word one bit at a time. The carry from ROL feeds
// a decimal doubling across three packed BCD bytes. CLD restores binary
// mode before unpacking the digits, calling CIO, or dispatching Error.
const FORMATTER: &str = "
    source_lo = $A0
    source_hi = $A1
    bcd_lo = $A2
    bcd_mid = $A3
    bcd_hi = $A4
    sta source_lo
    stx source_hi
    lda #0
    sta bcd_lo
    sta bcd_mid
    sta bcd_hi
    ldx #16
    sed
convert_bit:
    asl source_lo
    rol source_hi
    lda bcd_lo
    adc bcd_lo
    sta bcd_lo
    lda bcd_mid
    adc bcd_mid
    sta bcd_mid
    lda bcd_hi
    adc bcd_hi
    sta bcd_hi
    dex
    bne convert_bit
    cld
    ldy #0
    lda bcd_hi
    jsr emit_digit
    lda bcd_mid
    jsr emit_pair
    lda bcd_lo
    jsr emit_pair
    cpy #0
    bne ready
    iny
    lda #$30
    sta text,y
ready:
    sty text
    lda #<text
    ldx #>text
    jmp PRINT_TEXT
emit_pair:
    pha
    lsr a
    lsr a
    lsr a
    lsr a
    jsr emit_digit
    pla
    and #$0F
emit_digit:
    cmp #0
    bne write_digit
    cpy #0
    beq skip_digit
write_digit:
    ora #$30
    iny
    sta text,y
skip_digit:
    rts
";

pub(super) fn append(
    program: &mut MirProgram,
    interface: &MirRoutine,
    print: MirInlineAsmTarget,
    end_line: Option<MirInlineAsmTarget>,
) -> (RoutineId, Option<RoutineId>) {
    let asm = assemble(
        &format!("text = ${FORMAT_STAGING:04X}\n{FORMATTER}"),
        0,
        InlineAsmMode::Opaque,
    )
    .expect("compiler-owned CARD formatter assembles");
    let mut relocations = asm.relocations.into_iter().peekable();
    let mut bytes = asm.bytes.into_iter().enumerate();
    let mut items = Vec::new();
    while let Some((offset, byte)) = bytes.next() {
        if relocations
            .peek()
            .is_some_and(|r| usize::from(r.offset) == offset)
        {
            let relocation = relocations.next().unwrap();
            let target = match relocation.target {
                InlineAsmRelocationTarget::InlineOffset(offset) => {
                    MirInlineAsmTarget::InlineOffset(offset)
                }
                InlineAsmRelocationTarget::Absolute(address) => {
                    MirInlineAsmTarget::Absolute(address)
                }
                InlineAsmRelocationTarget::Symbol(name)
                    if name.eq_ignore_ascii_case("PRINT_TEXT") =>
                {
                    print.clone()
                }
                other => unreachable!("unexpected CARD formatter relocation {other:?}"),
            };
            items.push(MirMachineItem::Relocation {
                kind: relocation.kind,
                target,
                addend: relocation.addend,
                requires_zero_page: relocation.requires_zero_page,
                symbol_use: None,
                span: Span::new(0, 0),
            });
            if relocation.kind == InlineAsmRelocationKind::Absolute16 {
                bytes.next();
            }
        } else {
            items.push(MirMachineItem::Byte(byte));
        }
    }
    let print_card = append_entry(program, interface, "PrintC", items);
    let print_card_eol = end_line.map(|put_e| {
        // Return from printing the digits, then let PutE read DEVICE again.
        append_entry(
            program,
            interface,
            "PrintCE",
            vec![
                MirMachineItem::Byte(0x20), // JSR PrintC
                address(MirInlineAsmTarget::Routine(print_card), 0),
                MirMachineItem::Byte(0x4c), // JMP PutE
                address(put_e, 0),
            ],
        )
    });
    (print_card, print_card_eol)
}

fn address(target: MirInlineAsmTarget, addend: i32) -> MirMachineItem {
    MirMachineItem::Relocation {
        kind: InlineAsmRelocationKind::Absolute16,
        target,
        addend,
        requires_zero_page: false,
        symbol_use: None,
        span: Span::new(0, 0),
    }
}

fn append_entry(
    program: &mut MirProgram,
    interface: &MirRoutine,
    name: &str,
    items: Vec<MirMachineItem>,
) -> RoutineId {
    let mut entry = interface.clone();
    entry.id = RoutineId(program.routines.iter().map(|r| r.id.0).max().unwrap_or(0) + 1);
    entry.name = format!("ACTION.RUNTIME.ACTIONC::{name}");
    entry.abi = MirRoutineAbi::ActionObservable;
    for slot in &mut entry.frame.params {
        if let MirStorageBase::Param(id) = slot.base {
            slot.base = MirStorageBase::ParamAbiOnly(id);
        }
    }
    let machine = MirMachineBlockId(
        program
            .machine_blocks
            .iter()
            .map(|m| m.id.0)
            .max()
            .unwrap_or(0)
            + 1,
    );
    program.machine_blocks.push(MirMachineBlock {
        id: machine,
        source_span: None,
        items,
    });
    entry.blocks = vec![MirBlock {
        id: MirBlockId(0),
        label: "entry".into(),
        params: Vec::new(),
        ops: vec![MirOp::MachineBlock {
            id: machine,
            effects: entry.effects.clone(),
        }],
        terminator: MirTerminator::Unreachable,
    }];
    let id = entry.id;
    program.routines.push(entry);
    id
}
