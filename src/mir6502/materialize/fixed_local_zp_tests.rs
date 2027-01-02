use super::*;
use crate::mir6502::ir::MirFixedLocal;
use crate::mir6502::{lower_program, materialize_program, verify_program};

fn lower(source: &str) -> MirProgram {
    let tokens = crate::lexer::tokenize(source).unwrap();
    let program = crate::parser::parse(&tokens).unwrap();
    let model = crate::semantic::analyze(&program).unwrap();
    let semir = crate::semantic::ir::lower_program(&program, &model);
    lower_program(&crate::nir::lower_program(&semir)).unwrap()
}

#[test]
fn fixed_local_zp_reserves_the_declared_extent() {
    let mir = lower(
        "BYTE pinnedGlobal=$EB
         PROC Main()
           BYTE flag=$E0,aliasByte=$E3
           CARD wordCell=$E1,pointerCell=$E3,pageBoundary=$00FF,outsidePage=$0200
         ASM
           ldy #0
           lda (pointerCell),y
         ENDASM
         RETURN",
    );
    assert_eq!(
        mir.routines[0].frame.fixed_locals.iter().flat_map(MirFixedLocal::zero_page_bytes).collect::<BTreeSet<_>>(),
        BTreeSet::from([0xE0, 0xE1, 0xE2, 0xE3, 0xE4, 0xFF]),
    );
    let fixed = &mir.routines[0].frame.fixed_locals;
    assert!(fixed.iter().all(|local| local.owner == mir.routines[0].id));
    let overlapping: Vec<_> = fixed.iter().filter(|l| l.zero_page_bytes().any(|b| b == 0xe3)).collect();
    assert_eq!(overlapping.len(), 2);
    assert_ne!(overlapping[0].local, overlapping[1].local);
    assert_eq!(
        mir.declared_zero_page(),
        BTreeSet::from([0xE0, 0xE1, 0xE2, 0xE3, 0xE4, 0xEB, 0xFF]),
    );
}

#[test]
fn fixed_local_zp_excludes_callee_scratch_and_verifies_every_lane() {
    let mut mir = lower(
        "CARD result
         PROC Scratch()
         RETURN
         PROC Main()
           CARD held=$E0
           held=1234
           Scratch()
           result=held
         RETURN",
    );
    let slot = MirZpSlot(0);
    mir.routines[0].frame.virtual_zero_page.push(slot);
    let mut selected = materialize_program(mir, &Mir6502Config::default()).unwrap();

    let allocation = &selected.routines[0].frame.zero_page_allocations[0];
    assert_eq!(allocation.slot, slot);
    assert_eq!(allocation.start, MirFixedZpSlot(0xE2));
    verify_program(&selected, MirPhase::PreEmission).unwrap();

    // The high lane alone overlaps the caller's fixed word.
    let allocation = &mut selected.routines[0].frame.zero_page_allocations[0];
    allocation.start = MirFixedZpSlot(0xDF);
    allocation.size = 2;
    let errors = verify_program(&selected, MirPhase::PreEmission).unwrap_err();
    assert!(errors.iter().any(|error| {
        error
            .message
            .contains("zero-page allocation `zp0` overlaps source-declared byte $E0")
    }));
}

#[test]
fn fixed_local_zp_exhaustion_keeps_optional_spills_inline() {
    let mut mir = lower("PROC Main() BYTE ARRAY pool(16)=$E0 RETURN");
    let routine = &mut mir.routines[0];
    let spill = MirSpillId(0);
    routine.frame.spills.push(spill);
    let mem = MirAddr::Direct(MirMem::Spill {
        id: spill,
        offset: 0,
    });
    routine.blocks[0].ops.extend([
        MirOp::Store {
            dst: mem.clone(),
            src: MirValue::ConstU8(42),
            width: MirWidth::Byte,
        },
        MirOp::Load {
            dst: MirDef::Reg(MirReg::A),
            src: mem,
            width: MirWidth::Byte,
        },
    ]);

    // Establish that these operations form an eligible spill interval.
    let mut unreserved = mir.clone();
    unreserved.routines[0].frame.fixed_locals.clear();
    let trace = crate::mir6502::trace::Trace::disabled();
    let pool = crate::mir6502::parameter_homes::Pool::shared(&mir, &trace);
    assert!(!spills::lower_block_local_byte_spills_to_zero_page(&mut unreserved).is_empty());
    let remaps = spills::lower_block_local_byte_spills_to_zero_page_traced(
        &mut mir, pool.scratch.as_deref().unwrap(), &Default::default(), &trace,
    );
    assert!(remaps.is_empty());
    assert_eq!(mir.routines[0].frame.spills, [spill]);
    assert!(mir.routines[0].frame.virtual_zero_page.is_empty());
}

#[test]
fn scheduled_local_spills_keep_their_reserved_bytes_after_cleanup() {
    let mut mir = lower("PROC Main() RETURN");
    let r = &mut mir.routines[0];
    for id in [MirSpillId(0), MirSpillId(1)] {
        let addr = MirAddr::Direct(MirMem::Spill { id, offset: 0 });
        r.frame.spills.push(id);
        r.blocks[0].ops.extend([
            MirOp::Store {
                dst: addr.clone(),
                src: MirValue::ConstU8(42),
                width: MirWidth::Byte,
            },
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: addr,
                width: MirWidth::Byte,
            },
        ]);
    }

    // Both spills are now local. At scheduling time at most one was local,
    // $E0 was busy, and a descendant already needed $EF.
    let trace = crate::mir6502::trace::Trace::disabled();
    for (count, occupied, expected) in [(0, None, 0), (1, None, 1), (1, Some(0xe1), 0)] {
        let mut p = mir.clone();
        let r = &mut p.routines[0];
        let mut reservations = SpillReservations::default();
        let mut subtree = BTreeSet::from([0xef]);
        r.frame.fixed_zero_page.push(MirFixedZpSlot(0xe0));
        reservations.reserve(r, &[], count, &mut subtree);
        assert!(subtree.contains(&0xef));
        assert_eq!(subtree.contains(&0xe1), count == 1);
        r.frame.fixed_zero_page = occupied.into_iter().map(MirFixedZpSlot).collect();

        spills::lower_block_local_byte_spills_to_zero_page_traced(
            &mut p, &[], &reservations, &trace,
        );
        allocate_zero_page_slots(&mut p, &[]);
        let frame = &p.routines[0].frame;
        assert_eq!(frame.spills.len(), 2 - expected);
        assert_eq!(frame.zero_page_allocations.len(), expected);
        if expected == 1 {
            assert_eq!(frame.zero_page_allocations[0].start, MirFixedZpSlot(0xe1));
        }
    }
}
