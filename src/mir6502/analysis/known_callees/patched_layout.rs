//! Layout-only reviews cover mutable absolute operands. General memory effects
//! remain opaque, including reads and writes of the instruction bytes.
use super::observations::{
    MachineStorageObservations, ObservationExtent, StorageAddress, StorageObservation,
};
use super::*;
use crate::asm6502::InlineAsmRelocationKind as Kind;
use crate::callee6502::{BodyItem, OpaqueTarget, opaque_fingerprint};
use crate::foreign::ForeignSymbolUse;
use crate::mir6502::ir::MirInlineAsmTarget as Target;

pub(in crate::mir6502) fn fingerprint(
    program: &MirProgram,
    routine: &MirRoutine,
    machine: &MirMachineBlock,
) -> Option<u64> {
    let review = routine.frame.block_reviews.get(&machine.id)?;
    let patched = review.patched.as_ref()?;
    let mut claims = vec![
        review.clobbers.a as u8,
        review.clobbers.x as u8,
        review.clobbers.y as u8,
    ];
    for ranges in [&patched.reads, &patched.writes] {
        claims.extend(u16::try_from(ranges.len()).ok()?.to_le_bytes());
        for range in ranges {
            range.bytes()?;
            claims.extend(range.start.to_le_bytes());
            claims.extend(range.end.to_le_bytes());
        }
    }
    if patched.call {
        claims.extend_from_slice(b"call");
    }
    let mut items = Vec::new();
    for item in &machine.items {
        match item {
            MirMachineItem::Byte(b) => items.push(BodyItem::Byte(*b)),
            MirMachineItem::Relocation {
                kind,
                target,
                addend,
                requires_zero_page,
                symbol_use: Some(usage),
                ..
            } => {
                let target = match target {
                    Target::Absolute(address) => OpaqueTarget::Absolute(*address),
                    Target::InlineOffset(offset) => OpaqueTarget::Local(*offset),
                    Target::Memory(mem @ MirMem::Global { id, offset: 0 }) => {
                        if let Some(address) = fixed_storage_address(program, mem) {
                            OpaqueTarget::Absolute(address)
                        } else {
                            let global = program.globals.iter().find(|g| g.id == *id)?;
                            if !matches!(global.backing, MirGlobalBacking::Ordinary { .. })
                                || program.globals.iter().any(|g| {
                                    g.id != *id && g.name.eq_ignore_ascii_case(&global.name)
                                })
                            {
                                return None;
                            }
                            OpaqueTarget::Storage {
                                name: &global.name,
                                extent: global.storage_size,
                                array: global.width.is_none(),
                            }
                        }
                    }
                    _ => return None,
                };
                items.push(BodyItem::OpaqueOperand {
                    target,
                    kind: *kind,
                    addend: *addend,
                    requires_zp: *requires_zero_page,
                    usage: *usage,
                });
            }
            _ => return None,
        }
    }
    opaque_fingerprint(&claims, 0, &items, b"patched-absolute-layout-v1")
}

pub(super) fn claims<'a>(
    program: &MirProgram,
    routine: &'a MirRoutine,
    machine: &MirMachineBlock,
) -> Option<&'a crate::callee6502::block::PatchedOperands> {
    let review = routine.frame.block_reviews.get(&machine.id)?;
    (fingerprint(program, routine, machine)? == review.fingerprint)
        .then_some(review.patched.as_ref()?)
}

/// Resolve a direct reference to a byte of this assembly block. The decoded
/// instruction still determines whether it is a branch or a data access.
pub(super) fn inline_reference(item: &MirMachineItem) -> Option<u16> {
    let MirMachineItem::Relocation {
        kind: Kind::Absolute16,
        target: Target::InlineOffset(offset),
        addend,
        requires_zero_page: false,
        symbol_use:
            Some(
                ForeignSymbolUse::Read
                | ForeignSymbolUse::Write
                | ForeignSymbolUse::ReadWrite
                | ForeignSymbolUse::Control,
            ),
        ..
    } = item
    else {
        return None;
    };
    u16::try_from(i32::from(*offset).checked_add(*addend)?).ok()
}

#[derive(Default)]
pub(super) struct Accesses {
    instruction_offsets: BTreeSet<u16>,
    branches: BTreeSet<u16>,
    operands: BTreeMap<u16, (bool, bool)>,
    code_reads: BTreeSet<u16>,
    code_writes: BTreeSet<u16>,
}

impl Accesses {
    /// Return true for code-byte data accesses handled by this inventory.
    pub(super) fn record(
        &mut self,
        mnemonic: &str,
        mode: AddressingMode,
        index: usize,
        len: usize,
        operands: &[MachineByte],
        inline: Option<u16>,
        read: bool,
        write: bool,
    ) -> Option<bool> {
        use AddressingMode::*;
        let offset = u16::try_from(index).ok()?;
        self.instruction_offsets.insert(offset);
        if matches!(
            mnemonic,
            "JSR" | "BRK" | "RTS" | "RTI" | "TXS" | "PHA" | "PHP" | "PLA" | "PLP"
        ) || matches!(mode, Indirect | IndexedIndirectX | IndirectIndexedY)
        {
            return None;
        }
        if mnemonic == "JMP" {
            self.branches.insert(inline?);
            return Some(false);
        }
        if mode == Relative {
            let displacement = operands.first()?.value? as i8;
            let target = i32::try_from(index + len).ok()? + i32::from(displacement);
            self.branches.insert(u16::try_from(target).ok()?);
            return Some(false);
        }
        if let Some(target) = inline {
            if mode != Absolute {
                return None;
            }
            if read {
                self.code_reads.insert(target);
            }
            if write {
                self.code_writes.insert(target);
            }
            return Some(true);
        }
        if matches!(mode, Absolute | AbsoluteX | AbsoluteY) {
            self.operands.insert(offset.checked_add(1)?, (read, write));
            self.operands.insert(offset.checked_add(2)?, (read, write));
        }
        Some(false)
    }

    pub(super) fn finish(
        mut self,
        len: usize,
        claims: &crate::callee6502::block::PatchedOperands,
        result: &mut MachineStorageObservations,
    ) -> Option<()> {
        self.instruction_offsets.insert(u16::try_from(len).ok()?);
        if !self.branches.is_subset(&self.instruction_offsets)
            || self.code_writes.is_empty()
            || !self.code_reads.is_subset(&self.code_writes)
        {
            return None;
        }
        let (mut reads, mut writes) = (false, false);
        for offset in &self.code_writes {
            let &(read, write) = self.operands.get(offset)?;
            reads |= read;
            writes |= write;
        }
        if reads == claims.reads.is_empty() || writes == claims.writes.is_empty() {
            return None;
        }
        for (ranges, observations) in [
            (&claims.reads, &mut result.reads),
            (&claims.writes, &mut result.writes),
        ] {
            for range in ranges {
                observations.push(StorageObservation {
                    address: StorageAddress {
                        base: absolute_mem(range.start),
                        addend: 0,
                        requires_zero_page: false,
                    },
                    extent: ObservationExtent::Bytes(range.bytes()?),
                });
            }
        }
        result.inline_bytes = self.code_writes;
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "PROC Patch()
ASM OPAQUE
;@actionc reviewed-block-6502 0000000000000000 clobbers A
;@actionc patched-writes $7100
    lda #$71
    sta destination+1
    lda #$2A
    sta destination:$7000
ENDASM
RETURN
PROC Main() Patch() RETURN";

    fn lower(source: &str) -> MirProgram {
        let ast = crate::parser::parse(&crate::lexer::tokenize(source).unwrap()).unwrap();
        let model =
            crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
                .unwrap();
        let semir = crate::semantic::ir::lower_program(&ast, &model);
        crate::mir6502::lower_program(&crate::nir::lower_program(&semir)).unwrap()
    }

    fn authenticate(program: &mut MirProgram) -> u64 {
        let machine = &program.machine_blocks[0];
        let routine = &program.routines[0];
        let hash = fingerprint(program, routine, machine).unwrap();
        program.routines[0]
            .frame
            .block_reviews
            .get_mut(&machine.id)
            .unwrap()
            .fingerprint = hash;
        hash
    }

    #[test]
    fn patched_layout_binds_ranges_and_requires_an_absolute_operand_byte() {
        for source in [SOURCE.to_owned(), SOURCE.replace('\n', "\r\n")] {
            let mut program = lower(&source);
            let hash = authenticate(&mut program);
            let (routine, machine) = (&program.routines[0], &program.machine_blocks[0]);
            let inventory = machine_storage_observations(machine, routine, &program).unwrap();
            assert_eq!(inventory.inline_bytes, BTreeSet::from([9]));
            assert!(
                inventory
                    .writes
                    .iter()
                    .any(|obs| obs.address.fixed(&program) == Some(0x7100))
            );
            assert!(reviewed_block(routine, machine).is_none());

            let changed = lower(
                &source
                    .replace("$7100", "$7101")
                    .replace("0000000000000000", &format!("{hash:016x}")),
            );
            assert!(
                machine_storage_observations(
                    &changed.machine_blocks[0],
                    &changed.routines[0],
                    &changed
                )
                .is_none()
            );

            let mut code_write = lower(&source.replace("sta destination+1", "sta destination-1"));
            authenticate(&mut code_write);
            assert!(
                machine_storage_observations(
                    &code_write.machine_blocks[0],
                    &code_write.routines[0],
                    &code_write
                )
                .is_none()
            );
        }
    }

    #[test]
    fn patched_call_review_composes_through_a_native_wrapper_for_private_homes() {
        let source = SOURCE
            .replace(
                ";@actionc patched-writes",
                ";@actionc patched-call\n;@actionc patched-writes",
            )
            .replace(
                "PROC Main() Patch() RETURN",
                "PROC Relay() Patch() RETURN\nPROC Main() Relay() RETURN",
            );
        let mut program = lower(&source);
        authenticate(&mut program);
        let wrapper = program
            .routines
            .iter()
            .find(|r| r.name == "Relay")
            .unwrap()
            .id;
        let mut entries = MirAcyclicEntryAnalysis::at_origin(&program, 0x8000);
        assert!(entries.analyze(wrapper).is_some());
        let calls = MirKnownCalleeSummaries::analyze_for_source_homes(&program, 0x8000);
        let slot = MirFixedZpSlot(0xe0);
        let writes = calls.get(wrapper).unwrap().writes();
        assert!(writes.preserves_private_fixed_byte(slot, calls.fixed_storage()));
        assert!(!writes.preserves_fixed_byte(slot, calls.fixed_storage()));
        assert!(writes.may_write_mem(&MirMem::Absolute(0x9010), calls.fixed_storage()));
        let overlapping = MirKnownCalleeSummaries::analyze_for_source_homes(&program, 0x7000);
        assert_eq!(
            overlapping.get(wrapper).unwrap().writes(),
            &MirKnownMemoryWrites::Unknown
        );
        let general = MirKnownCalleeSummaries::analyze_for_rewriting(&program);
        assert_eq!(
            general.get(wrapper).unwrap().writes(),
            &MirKnownMemoryWrites::Unknown
        );

        program.routines[0]
            .frame
            .block_reviews
            .get_mut(&program.machine_blocks[0].id)
            .unwrap()
            .fingerprint ^= 1;
        let stale = MirKnownCalleeSummaries::analyze_for_source_homes(&program, 0x8000);
        assert_eq!(
            stale.get(wrapper).unwrap().writes(),
            &MirKnownMemoryWrites::Unknown
        );
    }
}
