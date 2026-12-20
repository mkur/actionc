//! Inline reviews bind the relocated operand identities and their extents.
//! The byte stream is hashed as data, never disassembled to infer a contract.
use super::observations::{MachineStorageObservations, ObservationExtent, StorageObservation, opaque_operand_observations};
use super::*;
use crate::asm6502::InlineAsmRelocationKind;
use crate::callee6502::{BodyItem, OpaqueTarget, opaque_fingerprint};
use crate::foreign::ForeignSymbolUse;
use crate::mir6502::analysis::effects::MirMemoryRange;

struct Identity {
    hash: u64,
    buffers: [Option<(MirMem, u16)>; 2],
    carrier: Option<u8>,
}

fn identity(routine: &MirRoutine, machine: &MirMachineBlock) -> Option<Identity> {
    let review = routine.frame.block_reviews.get(&machine.id)?;
    if review.patched.is_some() { return None; }
    let mut items = Vec::new();
    let mut offset = 0u16;
    let buffers = [review.reads_through, review.writes_through];
    let mut pointers = [None, None];
    let mut carrier = None;
    for item in &machine.items {
        match item {
            MirMachineItem::Byte(b) => {
                items.push(BodyItem::Byte(*b));
                offset = offset.checked_add(1)?;
            }
            MirMachineItem::Relocation {
                kind,
                target,
                addend,
                requires_zero_page,
                symbol_use: Some(usage),
                ..
            } => {
                use crate::mir6502::ir::{MirInlineAsmTarget as T, MirStorageClass};
                if *usage == ForeignSymbolUse::IndexedPointerRead {
                    return None;
                }
                if *usage == ForeignSymbolUse::PointerRead {
                    let T::Absolute(base) = target else {
                        return None;
                    };
                    let zp = u8::try_from(i32::from(*base).checked_add(*addend)?).ok()?;
                    if !*requires_zero_page || carrier.replace(zp).is_some_and(|old| old != zp) {
                        return None;
                    }
                }
                let target = match target {
                    T::Absolute(a)
                        if !matches!(usage, ForeignSymbolUse::Call | ForeignSymbolUse::Control) =>
                    {
                        OpaqueTarget::Absolute(*a)
                    }
                    T::InlineOffset(a) if *usage == ForeignSymbolUse::Control => {
                        OpaqueTarget::Local(*a)
                    }
                    T::Memory(MirMem::Local { id, offset: 0 }) => {
                        let slot = routine
                            .frame
                            .locals
                            .iter()
                            .find(|s| s.base == MirStorageBase::Local(*id))?;
                        let bytes = match usage {
                            ForeignSymbolUse::Read
                            | ForeignSymbolUse::Write
                            | ForeignSymbolUse::ReadWrite => 1,
                            ForeignSymbolUse::IndexedRead
                            | ForeignSymbolUse::IndexedWrite
                            | ForeignSymbolUse::IndexedReadWrite => 256,
                            _ => return None,
                        };
                        if *requires_zero_page
                            || *kind != InlineAsmRelocationKind::Absolute16
                            || *addend < 0
                            || addend.checked_add(bytes)? > i32::from(slot.storage_size)
                        {
                            return None;
                        }
                        for (i, buffer) in buffers.iter().enumerate() {
                            if let Some(buffer) = buffer.filter(|b| b.operand == offset) {
                                if *usage != ForeignSymbolUse::Read
                                    || *addend != 0
                                    || slot.storage_size != 2
                                    || slot.init.is_some()
                                {
                                    return None;
                                }
                                pointers[i] = Some((
                                    MirMem::Local { id: *id, offset: 0 },
                                    u16::from(buffer.last) + 1,
                                ));
                            }
                        }
                        OpaqueTarget::Storage {
                            name: slot.name.as_deref()?,
                            extent: slot.storage_size,
                            array: slot.storage == MirStorageClass::Array,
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
                offset = offset.checked_add(if *kind == InlineAsmRelocationKind::Absolute16 {
                    2
                } else {
                    1
                })?;
            }
            _ => return None,
        }
    }
    let mut claims = vec![
        review.clobbers.a as u8,
        review.clobbers.x as u8,
        review.clobbers.y as u8,
    ];
    for (i, buffer) in buffers.into_iter().enumerate() {
        if let Some(buffer) = buffer {
            if pointers[i].is_none() {
                return None;
            }
            claims.push(1);
            claims.extend(buffer.operand.to_le_bytes());
            claims.push(buffer.last);
        } else {
            claims.push(0);
        }
    }
    if carrier.is_some() != pointers.iter().any(Option::is_some) {
        return None;
    }
    Some(Identity {
        hash: opaque_fingerprint(&claims, 0, &items, b"fallthrough-block-v1")?,
        buffers: pointers,
        carrier,
    })
}

pub(in crate::mir6502) fn block_fingerprint(
    routine: &MirRoutine,
    machine: &MirMachineBlock,
) -> Option<u64> {
    Some(identity(routine, machine)?.hash)
}

pub(in crate::mir6502) struct ReviewedBlock {
    pub direct: MachineStorageObservations,
    pub buffers: [Option<(MirMem, u16)>; 2],
    pub carrier: Option<u8>,
    pub clobbers: MirRegisterSet,
}

pub(in crate::mir6502) fn reviewed_block(
    routine: &MirRoutine,
    machine: &MirMachineBlock,
) -> Option<ReviewedBlock> {
    let review = routine.frame.block_reviews.get(&machine.id)?;
    let identity = identity(routine, machine)?;
    if identity.hash != review.fingerprint {
        return None;
    }
    Some(ReviewedBlock {
        direct: opaque_operand_observations(machine)?,
        buffers: identity.buffers,
        carrier: identity.carrier,
        clobbers: MirRegisterSet {
            a: review.clobbers.a,
            x: review.clobbers.x,
            y: review.clobbers.y,
            flags: true,
            sp: false,
        },
    })
}

pub(super) fn reviewed_block_at(
    program: &MirProgram,
    routine: &MirRoutine,
    op: &MirOp,
) -> Option<ReviewedBlock> {
    let MirOp::MachineBlock { id, effects } = op else { return None; };
    if !effects.opaque || !routine.frame.block_reviews.contains_key(id) {
        return None;
    }
    reviewed_block(routine, program.machine_blocks.iter().find(|m| m.id == *id)?)
}

/// Patched code still has opaque instruction-level effects. Expose a matched
/// call review only to source-home entry and normal-return queries.
pub(super) fn reviewed_call_block_at(
    program: &MirProgram,
    routine: &MirRoutine,
    op: &MirOp,
) -> Option<ReviewedBlock> {
    let MirOp::MachineBlock { id, effects } = op else { return None; };
    let review = routine.frame.block_reviews.get(id)?;
    if !effects.opaque { return None; }
    if !review.patched.as_ref().is_some_and(|p| p.call) {
        return reviewed_block_at(program, routine, op);
    }
    let machine = program.machine_blocks.iter().find(|m| m.id == *id)?;
    let direct = super::machine_storage_observations(machine, routine, program)?;
    if direct_ranges(program, routine, &direct.reads)?.iter().any(|range|
        fixed_storage_address(program, &range.base).is_some_and(|start|
            crate::callee6502::sys_cio::accesses_bank_controls(start, range.bytes)))
    {
        return None;
    }
    Some(ReviewedBlock {
        direct,
        buffers: [None, None],
        carrier: None,
        clobbers: MirRegisterSet { a: review.clobbers.a, x: review.clobbers.x, y: review.clobbers.y,
            flags: true, sp: false },
    })
}

pub(super) fn has_reviewed_body(program: &MirProgram, routine: &MirRoutine) -> bool {
    if routine.frame.block_reviews.is_empty() {
        return false;
    }
    let mut blocks = routine.blocks.iter().flat_map(|b| &b.ops)
        .filter(|op| matches!(op, MirOp::MachineBlock { .. })).peekable();
    blocks.peek().is_some() && blocks.all(|op| reviewed_call_block_at(program, routine, op).is_some())
}

/// Retain symbolic inline operands until emission. Fixed operands include the
/// NMOS wrap of the high byte of a pointer fetch at $FF.
pub(super) fn direct_ranges(
    program: &MirProgram,
    routine: &MirRoutine,
    observations: &[StorageObservation],
) -> Option<Vec<MirMemoryRange>> {
    let mut ranges = Vec::new();
    for operand in observations {
        if let Some(fixed) = operand.resolve(program, routine.id, None) {
            ranges.extend(fixed);
            continue;
        }
        if let Some(global) = operand.ordinary_global_range(program) {
            ranges.push(global);
            continue;
        }
        let MirMem::Local { id, offset: 0 } = operand.address.base else { return None; };
        let ObservationExtent::Bytes(bytes) = operand.extent else { return None; };
        if !routine.frame.inline_local(id) {
            return None;
        }
        let offset = u16::try_from(operand.address.addend).ok()?;
        ranges.push(MirMemoryRange { base: MirMem::Local { id, offset }, bytes });
    }
    Some(ranges)
}

pub(super) fn range_byte(program: &MirProgram, range: &MirMemoryRange, byte: u16) -> MirMem {
    fixed_storage_address(program, &range.base).map_or_else(
        || offset_mem(&range.base, byte),
        |address| absolute_mem(address.wrapping_add(byte)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir6502::{self, analysis::storage_ownership::ObjectAddressControl};

    fn lower(source: &str) -> crate::nir::NirProgram {
        let ast = crate::parser::parse(&crate::lexer::tokenize(source).unwrap()).unwrap();
        let model =
            crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
                .unwrap();
        crate::nir::optimize_program(&crate::nir::lower_program(
            &crate::semantic::ir::lower_program(&ast, &model),
        ))
        .unwrap()
    }

    const CONTROL: &str = "BYTE result=$0900
PROC Work(BYTE keep)
  BYTE POINTER p
  p=$00E0
  ASM OPAQUE
  ;@actionc reviewed-block-6502 0000000000000000 clobbers A Y
  ;@actionc writes-through p[0..3]
    lda.a p
    sta.z $A0
    lda.a p+1
    sta.z $A1
    ldy #3
    lda #42
    sta ($A0),y
  ENDASM
  result=keep
RETURN
PROC Main() Work(12) RETURN";

    fn authenticate(template: &str) -> String {
        let program = mir6502::lower_program(&lower(template)).unwrap();
        let hash = block_fingerprint(&program.routines[0], &program.machine_blocks[0]).unwrap();
        template.replace("0000000000000000", &format!("{hash:016x}"))
    }

    fn selected(template: &str) -> MirProgram {
        let nir = lower(&authenticate(template));
        let config = mir6502::Mir6502Config {
            enable_parameter_home_selection: false,
            enable_small_leaf_inlining: false,
            ..mir6502::Mir6502Config::optimized()
        };
        mir6502::materialize_program_with_origin(
            mir6502::lower_program(&nir).unwrap(), &config, 0x3000,
        ).unwrap()
    }

    #[test]
    fn reviewed_buffer_projections_keep_reads_and_return_writes_independent() {
        let starting = CONTROL.replace("BYTE result=$0900",
            "BYTE result=$0900 CARD start=$0710 BYTE ARRAY ordinary(4)");
        for (base, overwritten) in [
            ("$7000", Some(vec![])),
            ("$00E0", Some(vec![0xe0, 0xe1, 0xe2, 0xe3])),
            ("$FFFE", Some(vec![0, 1])),
            ("ordinary", Some(vec![])),
            ("start", None),
            ("$009E", None),
        ] {
            let p = selected(&starting.replace("p=$00E0", &format!("p={base}")));
            let target = p.routines[0].id;
            let scoped = MirKnownCalleeSummaries::analyze_for_source_homes(&p, 0x3000);
            let writes = scoped.get(target).unwrap().writes();
            if let Some(overwritten) = overwritten {
                for slot in [0, 1, 0xe0, 0xe1, 0xe2, 0xe3, 0xef] {
                    assert_eq!(writes.preserves_private_fixed_byte(MirFixedZpSlot(slot),
                        scoped.fixed_storage()), !overwritten.contains(&slot), "{base} {writes:?}");
                }
            } else {
                assert_eq!(writes, &MirKnownMemoryWrites::Unknown, "{base}");
            }
            assert_eq!(MirKnownCalleeSummaries::analyze_for_rewriting(&p).get(target).unwrap().writes(),
                &MirKnownMemoryWrites::Unknown);
            assert!(MirAcyclicEntryAnalysis::at_origin(&p, 0x3000).analyze(target).is_some(), "{base}");
        }

        let read_only = starting.replace("writes-through", "reads-through")
            .replace("lda #42\n    sta ($A0),y", "lda ($A0),y");
        for (base, observes_e3) in [
            ("$00E0", true), ("$7000", false), ("ordinary", false), ("start", true), ("$FFFE", false),
        ] {
            let p = selected(&read_only.replace("p=$00E0", &format!("p={base}")));
            let target = p.routines[0].id;
            let fact = MirAcyclicEntryAnalysis::at_origin(&p, 0x3000).analyze(target).unwrap();
            assert!(!fact.inputs.fixed.contains(&0xe3), "{base}");
            assert_eq!(fact.buffer_reads.bytes().any(|b| b == 0xe3), observes_e3, "{base}");
            assert_eq!(fact.buffer_reads.bytes().any(|b| b == 0), matches!(base, "start" | "$FFFE"));
            let scoped = MirKnownCalleeSummaries::analyze_for_source_homes(&p, 0x3000);
            let summary = scoped.get(target).unwrap();
            assert!(summary.writes().preserves_private_fixed_byte(MirFixedZpSlot(0xe3),
                scoped.fixed_storage()), "{base} {:?}", summary.writes());
            assert_eq!(summary.reads().may_read_caller_private_byte(0xe3, scoped.fixed_storage()),
                observes_e3, "{base} {:?}", summary.reads());
            assert_eq!(summary.reads().may_read_caller_private_byte(0, scoped.fixed_storage()),
                matches!(base, "start" | "$FFFE"), "{base} {:?}", summary.reads());
            assert_eq!(matches!(summary.reads(), MirKnownMemoryReads::Unknown), base == "start");
            if base == "ordinary" {
                let array = p.globals.iter().find(|g| g.name == "ordinary").unwrap();
                assert!(matches!(summary.reads(), MirKnownMemoryReads::Exact(reads) if
                    (0..4).all(|offset| reads.contains(&MirMem::Global { id: array.id, offset }))));
            }
        }
    }

    #[test]
    fn unresolved_read_is_a_physical_conflict_through_wrappers_until_overwritten() {
        let template = CONTROL.replace("BYTE result=$0900", "BYTE result=$0900 CARD start=$0710")
            .replace("p=$00E0", "p=start")
            .replace("writes-through", "reads-through")
            .replace("lda #42", "lda.z $E2")
            .replace("sta ($A0),y", "lda ($A0),y")
            .replace("PROC Main() Work(12) RETURN",
                "PROC Relay() Work(12) RETURN PROC Outer() Relay() RETURN PROC Main() Outer() RETURN");
        let p = selected(&template);
        let relay = p.routines.iter().position(|r| r.name == "Relay").unwrap();
        let caller = p.routines.iter().find(|r| r.name == "Outer").unwrap().id;
        let check = |p: &MirProgram, e3: bool| {
            let mut proof = MirAcyclicEntryAnalysis::at_origin(p, 0x3000);
            let outer = proof.analyze(caller).unwrap_or_else(|| panic!("{:?}", proof.failure(caller)));
            // The raw fixed read coexists with the separate buffer observation.
            assert!(outer.inputs.fixed.contains(&0xe2));
            assert!(!outer.inputs.fixed.contains(&0xe3));
            assert!(outer.buffer_reads.bytes().any(|b| b == 0xe2));
            assert_eq!(outer.observed_zp().any(|b| b == 0xe3), e3);
        };
        check(&p, true);
        let mut changed = p;
        let first = &mut changed.routines[relay].blocks[0];
        first.ops.insert(0, MirOp::Store {
            dst: crate::mir6502::ir::MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0xe3))),
            src: crate::mir6502::ir::MirValue::ConstU8(7),
            width: crate::mir6502::ir::MirWidth::Byte,
        });
        check(&changed, false);
    }

    #[test]
    fn reviewed_block_protects_its_operands_and_numeric_buffer_on_both_runtimes() {
        let source = authenticate(CONTROL);
        for text in [source.clone(), source.replace('\n', "\r\n")] {
            let nir = lower(&text);
            let p = mir6502::lower_program(&nir).unwrap();
            let routine = &p.routines[0];
            let block = reviewed_block(routine, &p.machine_blocks[0]).unwrap();
            let pointer = block.buffers[1].as_ref().unwrap();
            assert_eq!(pointer.1, 4);
            assert!(block.buffers[0].is_none());
            let addresses = ObjectAddressControl::for_home_placement(&p);
            assert!(!addresses.compiler_controls_address(routine.id, &pointer.0));
            assert!(super::super::native_numeric_observations(&p).contains(&(0xe0, 4)));
            for runtime in [
                crate::runtime::Runtime::ActionCart,
                crate::runtime::Runtime::Standalone,
            ] {
                let config = mir6502::Mir6502Config {
                    enable_small_leaf_inlining: false,
                    ..mir6502::Mir6502Config::optimized()
                };
                let out = mir6502::generate_output_with_config_and_runtime(
                    &nir, 0x3000, &config, runtime,
                )
                .unwrap();
                let keep = out
                    .map
                    .storage_symbols
                    .iter()
                    .find(|s| s.name == "keep")
                    .unwrap();
                assert!(
                    keep.address < 256
                        && ![0xa0, 0xa1].contains(&keep.address)
                        && !(0xe0..=0xe3).contains(&keep.address),
                    "{runtime:?} keep={:04x}",
                    keep.address
                );
            }
        }
        let alias = mir6502::lower_program(&lower(&source.replace("p=$00E0", "p=$009E"))).unwrap();
        let ranges = super::super::native_numeric_observations(&alias);
        assert!(ranges.contains(&(0, u16::MAX)) && ranges.contains(&(u16::MAX, 1)));
        for changed in [
            source.replace("lda #42", "lda #43"),
            source.replace("p[0..3]", "p[0..2]"),
            source.replace("clobbers A Y", "clobbers A"),
            source.replace("p+1", "p"),
        ] {
            let p = mir6502::lower_program(&lower(&changed)).unwrap();
            let r = &p.routines[0];
            assert!(reviewed_block(r, &p.machine_blocks[0]).is_none());
            let keep = MirMem::Param {
                id: crate::nir::ParamId(0),
                offset: 0,
            };
            assert!(
                !ObjectAddressControl::for_home_placement(&p)
                    .compiler_controls_address(r.id, &keep)
            );
        }
    }

    fn toolkit_demo(name: &str) -> MirProgram {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("samples/toolkit/modern")
            .join(name);
        let input = crate::includes::load_compilation(&file, &Default::default()).unwrap();
        let model = crate::semantic::analyze_compilation_with_options(
            &input,
            crate::semantic::SemanticOptions::modern(),
        )
        .unwrap();
        let nir =
            crate::nir::lower_program(&crate::semantic::ir::lower_compilation(&input, &model));
        let optimized = crate::nir::optimize_program(&nir).unwrap();
        mir6502::lower_program(&optimized).unwrap()
    }

    #[test]
    fn toolkit_move_separates_register_inputs_from_physical_buffer_observations() {
        use crate::runtime::Runtime;
        let p = toolkit_demo("PMG.DM2");
        let id = p.routines.iter().find(|r| r.name == "PMMove").unwrap().id;
        // Examine the selector's initial view before any private homes move.
        let config = mir6502::Mir6502Config {
            enable_parameter_home_selection: false,
            ..mir6502::Mir6502Config::optimized()
        };
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            let selected = mir6502::materialize_program_with_origin_and_runtime(
                p.clone(), &config, 0x3000, runtime,
            ).unwrap();
            let entry = MirAcyclicEntryAnalysis::at_origin(&selected, 0x3000).analyze(id).unwrap();
            let inputs = &entry.inputs;
            assert!(inputs.registers.a && inputs.registers.x && inputs.registers.y);
            assert!(inputs.fixed.is_empty(), "{runtime:?} {inputs:?}");
            let guard: BTreeSet<_> = entry.buffer_reads.bytes().collect();
            assert!(guard.contains(&0xe0));
            // PMAdr's result and the size lookup define both pairs first.
            for slot in [0xa0, 0xa1, 0xac, 0xad] {
                assert!(!guard.contains(&slot), "{runtime:?} ${slot:02X}");
            }
        }
    }

    #[test]
    fn both_toolkit_move_loops_match_and_keep_their_named_cells_exposed() {
        let p = toolkit_demo("PMG.DM1");
        let r = p.routines.iter().find(|r| r.name == "PMMove").unwrap();
        let addresses = ObjectAddressControl::for_home_placement(&p);
        let reviews: Vec<_> = r
            .frame
            .block_reviews
            .keys()
            .map(|id| {
                let m = p.machine_blocks.iter().find(|m| m.id == *id).unwrap();
                let block = reviewed_block(r, m).unwrap();
                assert!(addresses.reviewed_block(r.id, *id));
                for access in block.direct.reads.iter().chain(&block.direct.writes) {
                    if matches!(access.address.base, MirMem::Local { .. }) {
                        assert!(!addresses.compiler_controls_address(r.id, &access.address.base));
                    }
                }
                block
            })
            .collect();
        let [copy, merge] = &reviews[..] else {
            panic!("expected two inline blocks")
        };
        let pointer = copy.buffers[0].as_ref().unwrap();
        assert_eq!(pointer.1, 256);
        assert!(copy.buffers[1].is_none());
        assert_eq!(
            merge.buffers,
            [Some(pointer.clone()), Some(pointer.clone())]
        );
        let delta = r
            .frame
            .locals
            .iter()
            .find(|s| s.name.as_deref() == Some("deltaY"))
            .unwrap();
        let MirStorageBase::Local(id) = delta.base else {
            panic!("expected ordinary deltaY")
        };
        assert!(addresses.compiler_controls_address(r.id, &MirMem::Local { id, offset: 0 }));
    }
}
