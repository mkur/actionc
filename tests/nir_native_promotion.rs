use actionc::{
    nir::{self, NirPromotionPolicy, NirTypeKind},
    semantic::{self, SemanticOptions},
    target::TargetId,
};

const SOURCE: &str = "\
LONGINT ARRAY data(16)\n\
LONGINT result\n\
LONGINT POINTER escaped\n\
BYTE flag\n\
LONGINT FUNC Delta(LONGINT value) RETURN(value*3)\n\
LONGINT FUNC Sum(CARD count)\n\
  LONGINT POINTER p\n\
  CARD i\n\
  LONGINT total\n\
  IF flag THEN p=data ELSE p=data p==+4 FI\n\
  total=0 i=0\n\
  WHILE i<count DO\n\
    IF flag THEN total==+Delta(p^) ELSE total==-Delta(p^) FI\n\
    p==+4 i==+1\n\
  OD\n\
RETURN(total)\n\
PROC Main() result=Sum(8) RETURN\n";

fn lower(source: &str, target: TargetId) -> nir::NirProgram {
    let tokens = actionc::lexer::tokenize(source).unwrap();
    let ast = actionc::parser::parse(&tokens).unwrap();
    let model = semantic::analyze_with_options(&ast, SemanticOptions::modern().with_target(target))
        .unwrap();
    nir::lower_program(&semantic::ir::lower_program(&ast, &model))
}

#[test]
fn native_policy_reuses_verified_promotion_for_pointer_counter_and_accumulator() {
    let input = lower(SOURCE, TargetId::Motorola68000);
    let facts = nir::analyze_program_storage(&input);
    assert!(
        facts
            .routine("Sum")
            .unwrap()
            .storage_by_name("p")
            .unwrap()
            .is_promotable()
    );
    let conservative = nir::optimize_program(&input).unwrap();
    assert_eq!(
        conservative,
        nir::optimize_program_with_promotion(&input, NirPromotionPolicy::Conservative).unwrap()
    );
    let promoted =
        nir::optimize_program_with_promotion(&input, NirPromotionPolicy::NativeLoops).unwrap();
    nir::verify_program(&promoted).unwrap();
    let sum = promoted.routines.iter().find(|r| r.name == "Sum").unwrap();
    for name in ["p", "i", "total"] {
        assert!(
            !sum.locals.iter().any(|l| l.name == name),
            "promoted home remains: {name}\n{}",
            nir::format_program(&promoted)
        );
    }
    assert!(
        sum.blocks
            .iter()
            .flat_map(|b| &b.params)
            .any(|p| matches!(p.ty.kind, NirTypeKind::Pointer { .. }))
    );
    let atari = lower(SOURCE, TargetId::Atari6502);
    assert_eq!(
        nir::optimize_program(&atari).unwrap(),
        nir::optimize_program_with_promotion(&atari, NirPromotionPolicy::NativeLoops).unwrap()
    );
}

#[test]
fn native_policy_keeps_volatile_escaped_and_potentially_uninitialized_homes() {
    for source in [
        SOURCE.replace("LONGINT total", "VOLATILE LONGINT total"),
        SOURCE.replace("total=0 i=0", "total=0 escaped=@total i=0"),
        SOURCE.replace("total=0 i=0", "IF flag THEN total=0 FI i=0"),
    ] {
        let input = lower(&source, TargetId::Motorola68000);
        let promoted =
            nir::optimize_program_with_promotion(&input, NirPromotionPolicy::NativeLoops).unwrap();
        let sum = promoted.routines.iter().find(|r| r.name == "Sum").unwrap();
        assert!(sum.locals.iter().any(|l| l.name == "total"));
    }
}

const UNLINK: &str = "TYPE Node=[Node POINTER next Node POINTER prev] \
    PROC Unlink(Node POINTER item) Node POINTER left,right \
    left=item.prev right=item.next left.next=right right.prev=left RETURN";

#[test]
fn native_pointer_leaf_captures_parameter_and_elides_private_homes() {
    let input = lower(UNLINK, TargetId::Wdc65816Native);
    let result =
        nir::optimize_program_with_promotion(&input, NirPromotionPolicy::Native65816).unwrap();
    nir::verify_program(&result).unwrap();
    let routine = &result.routines[0];
    assert!(
        routine.locals.is_empty(),
        "{}",
        nir::format_program(&result)
    );
    assert_eq!(routine.blocks.len(), 1);
    let ops = &routine.blocks[0].ops;
    assert_eq!(ops.len(), 5, "{}", nir::format_program(&result));
    assert_eq!(
        ops.iter()
            .filter(|op| matches!(op, nir::NirOp::Load { .. }))
            .count(),
        3
    );
    assert_eq!(
        ops.iter()
            .filter(|op| matches!(op, nir::NirOp::Store { .. }))
            .count(),
        2
    );
    for target in [
        TargetId::Atari6502,
        TargetId::Wdc65816Small,
        TargetId::Motorola68000,
    ] {
        let input = lower(UNLINK, target);
        assert_eq!(
            nir::optimize_program_with_promotion(&input, NirPromotionPolicy::NativeLoops).unwrap(),
            nir::optimize_program_with_promotion(&input, NirPromotionPolicy::Native65816).unwrap(),
        );
    }
}

#[test]
fn native_pointer_leaf_retains_storage_legality_and_operation_barriers() {
    for source in [
        UNLINK
            .replace("PROC Unlink", "Node POINTER escape PROC Unlink")
            .replace("left=item.prev", "escape=@left left=item.prev"),
        UNLINK.replace("left=item.prev", ""),
        UNLINK
            .replace("PROC Unlink", "PROC Barrier() RETURN PROC Unlink")
            .replace("right=item.next", "Barrier() right=item.next"),
    ] {
        let input = lower(&source, TargetId::Wdc65816Native);
        let result =
            nir::optimize_program_with_promotion(&input, NirPromotionPolicy::Native65816).unwrap();
        nir::verify_program(&result).unwrap();
        let routine = result.routines.iter().find(|r| r.name == "Unlink").unwrap();
        assert!(
            routine.locals.iter().any(|l| l.name == "left"),
            "{}",
            nir::format_program(&result)
        );
    }
}

#[test]
fn volatile_pointer_operations_do_not_enter_leaf_promotion() {
    let mut input = lower(UNLINK, TargetId::Wdc65816Native);
    for op in &mut input.routines[0].blocks[0].ops {
        if let nir::NirOp::Load { dest, ty, place } = op {
            *op = nir::NirOp::VolatileLoad {
                dest: *dest,
                ty: ty.clone(),
                place: place.clone(),
            };
        }
    }
    nir::verify_program(&input).unwrap();
    let result =
        nir::optimize_program_with_promotion(&input, NirPromotionPolicy::Native65816).unwrap();
    assert!(result.routines[0].locals.iter().any(|l| l.name == "left"));
}

const INSERT: &str = "TYPE Node=[Node POINTER next,previous] TYPE Chain=[Node POINTER head,tail,previous] \
    PROC Insert(Chain POINTER chain Node POINTER item) LET first=chain.head \
    item.previous=Node POINTER(@chain.head) item.next=first \
    first.previous=item chain.head=item RETURN";

#[test]
fn native_pointer_identities_allow_private_homes_to_become_resident_values() {
    for source in [INSERT.to_string(), INSERT.replace("Node", "Entry").replace("previous", "back")
        .replace("Entry POINTER next,back", "Entry POINTER next BYTE pad Entry POINTER back")] {
        let input = lower(&source, TargetId::Wdc65816Native);
        let promoted = nir::optimize_program_with_promotion(&input, NirPromotionPolicy::Native65816).unwrap();
        let r = &promoted.routines[0];
        assert!(r.locals.is_empty(), "{}", nir::format_program(&promoted));
        let mut incoming = Vec::new();
        let mut reads = 0;
        let mut writes = 0;
        for op in &r.blocks[0].ops {
            match op {
                nir::NirOp::Load { place, .. } => {
                    if let nir::NirPlaceKind::Param { id, .. } = &place.kind { incoming.push(*id); }
                    else { assert_eq!(writes, 0); reads += 1; }
                }
                nir::NirOp::Store { .. } => writes += 1,
                nir::NirOp::AddrOf { .. } | nir::NirOp::Cast { .. } => {},
                _ => panic!("unexpected operation {op:?}"),
            }
        }
        assert_eq!(incoming.len(), 2); incoming.sort(); incoming.dedup();
        assert_eq!((incoming.len(), reads, writes), (2, 1, 4));
        let mir = actionc::mir65816::lower_program(&promoted).unwrap();
        let machine = actionc::mir65816::emit::materialize(&mir).unwrap();
        assert_eq!(machine.routines[0].frame.extent, 0);
        assert!(machine.routines[0].code.bytes.len() <= 96);
    }
    for target in [TargetId::Atari6502, TargetId::Wdc65816Small, TargetId::Motorola68000] {
        let input = lower(INSERT, target);
        assert_eq!(nir::optimize_program_with_promotion(&input, NirPromotionPolicy::NativeLoops).unwrap(),
            nir::optimize_program_with_promotion(&input, NirPromotionPolicy::Native65816).unwrap());
    }
}

#[test]
fn native_pointer_identity_promotion_keeps_storage_and_operation_boundaries() {
    for source in [
        INSERT.replace("PROC Insert", "Node POINTER escape PROC Insert").replace("LET first=chain.head", "Node POINTER first first=chain.head escape=@first"),
        INSERT.replace("@chain.head", "@chain.tail"),
        INSERT.replace("PROC Insert", "PROC Barrier() RETURN PROC Insert").replace("item.next=first", "Barrier() item.next=first"),
    ] {
        let input = lower(&source, TargetId::Wdc65816Native);
        let promoted = nir::optimize_program_with_promotion(&input, NirPromotionPolicy::Native65816).unwrap();
        let r = promoted.routines.iter().find(|r| r.name == "Insert").unwrap();
        assert!(r.locals.iter().any(|l| l.name == "first" || l.name.ends_with("::first")), "{}", nir::format_program(&promoted));
        actionc::mir65816::emit::materialize(&actionc::mir65816::lower_program(&promoted).unwrap()).unwrap();
    }
    // A mutable parameter can have its own home; it cannot be mistaken for
    // an immutable incoming value. Existing promotion of other private homes
    // still applies where storage analysis proves it safe.
    let input = lower(&INSERT.replace("item.next=first", "item=first item.next=first"), TargetId::Wdc65816Native);
    let promoted = nir::optimize_program_with_promotion(&input, NirPromotionPolicy::Native65816).unwrap();
    let r = &promoted.routines[0];
    assert!(r.blocks[0].ops.iter().any(|op| matches!(op, nir::NirOp::Store { place: nir::NirPlace { kind: nir::NirPlaceKind::Param { .. }, .. }, .. })));
    actionc::mir65816::emit::materialize(&actionc::mir65816::lower_program(&promoted).unwrap()).unwrap();
}

#[test]
fn promotion_rewrites_both_copy_addresses_including_indexed_fields() {
    use nir::{NirOp, NirPlaceKind, NirValue};

    let source = include_str!("../fixtures/native/promotion_copies.act");
    for (target, policy) in [
        (TargetId::Motorola68000, NirPromotionPolicy::NativeLoops),
        (TargetId::Wdc65816Native, NirPromotionPolicy::Native65816),
        (TargetId::Wdc65816Small, NirPromotionPolicy::NativeLoops),
    ] {
        let input = lower(source, target);
        nir::verify_program(&input).unwrap();
        let mut promoted = nir::optimize_program_with_promotion(&input, policy).unwrap();
        nir::verify_program(&promoted).unwrap();

        // Both loads of cursor are gone. CASE must snapshot through the
        // loop-carried pointer, including after advancing to the next node.
        let walk = promoted.routines.iter().find(|r| r.name == "Walk").unwrap();
        let cursor = walk
            .blocks
            .iter()
            .flat_map(|b| &b.params)
            .find(|p| matches!(p.ty.kind, NirTypeKind::Pointer { .. }))
            .expect("loop-carried cursor");
        assert!(
            walk.blocks.iter().flat_map(|b| &b.ops).any(|op| {
                matches!(op, NirOp::CopyBytes { source, .. }
                if matches!(&source.kind, NirPlaceKind::Deref { addr: NirValue::Temp { id, .. } }
                    if *id == cursor.dest))
            }),
            "{}",
            nir::format_program(&promoted)
        );

        let fill = promoted.routines.iter().find(|r| r.name == "Fill").unwrap();
        assert!(
            !fill
                .locals
                .iter()
                .any(|l| matches!(l.name.as_str(), "dest" | "i"))
        );
        let index = promoted
            .routines
            .iter_mut()
            .filter(|r| r.name == "Fill")
            .flat_map(|r| &mut r.blocks)
            .flat_map(|b| &mut b.ops)
            .find_map(|op| {
                let NirOp::CopyBytes { destination, .. } = op else {
                    return None;
                };
                let NirPlaceKind::Field { base, .. } = &mut destination.kind else {
                    return None;
                };
                let NirPlaceKind::Index {
                    index: NirValue::Temp { id, .. },
                    ..
                } = &mut base.kind
                else {
                    return None;
                };
                Some(id)
            })
            .expect("copy into an indexed field");
        *index = nir::TempId(u32::MAX);
        let errors = nir::verify_program(&promoted).unwrap_err();
        assert!(
            errors
                .iter()
                .any(|e| e.message.contains("copy destination uses undefined temp"))
        );
    }
}
