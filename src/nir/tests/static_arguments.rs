use super::*;
use crate::target::TargetId;

const TWO_CALLS: &str = "BYTE index,out
PROC ReadAt(CHAR ARRAY s)
  out=s(0)
  s(index)=out
  out=s(index)
RETURN
PROC Main() ReadAt(\"ABC\") ReadAt(\"ABC\") RETURN";

fn uses_static_base(program: &NirProgram) -> bool {
    program
        .routines
        .iter()
        .find(|routine| routine.name == "ReadAt")
        .unwrap()
        .blocks
        .iter()
        .flat_map(|b| &b.ops)
        .any(|op| {
            matches!(
                op,
                NirOp::Load {
                    place: NirPlace {
                        kind: NirPlaceKind::Index {
                            base_addr: NirValue::StaticAddr { .. },
                            ..
                        },
                        ..
                    },
                    ..
                }
            )
        })
}

#[test]
fn agreement_is_by_object_and_indexes_keep_their_memory_effects() {
    for target in [
        TargetId::Atari6502,
        TargetId::Wdc65816Native,
        TargetId::Motorola68000,
    ] {
        let mut p = lower_modern_source_for_target(TWO_CALLS, target);
        assert!(
            !uses_static_base(&optimize_program(&p).unwrap()),
            "distinct literals"
        );
        let calls: Vec<_> = p.routines[1]
            .blocks
            .iter_mut()
            .flat_map(|b| &mut b.ops)
            .filter_map(|op| match op {
                NirOp::Call { args, .. } => Some(args),
                _ => None,
            })
            .collect();
        let [first, second] = calls
            .try_into()
            .unwrap_or_else(|_| panic!("expected two calls"));
        second[0] = first[0].clone();
        let p = optimize_program(&p).unwrap();
        assert!(uses_static_base(&p), "{target:?}: {}", format_program(&p));
        let accesses: Vec<_> = p.routines[0]
            .blocks
            .iter()
            .flat_map(|b| &b.ops)
            .filter_map(|op| {
                let (place, write) = match op {
                    NirOp::Load { place, .. } => (place, false),
                    NirOp::Store { place, .. } => (place, true),
                    _ => return None,
                };
                matches!(
                    place.kind,
                    NirPlaceKind::Index {
                        base_addr: NirValue::StaticAddr { .. },
                        ..
                    }
                )
                .then_some(write)
            })
            .collect();
        assert_eq!(accesses, [false, true, false]);
        match target {
            TargetId::Atari6502 => {
                crate::mir6502::lower_program(&p).unwrap();
            }
            TargetId::Motorola68000 => {
                crate::mir68k::lower_program(&p).unwrap();
            }
            _ => {
                crate::mir65816::lower_program(&p).unwrap();
            }
        }
    }
}

#[test]
fn open_entry_or_writable_cell_keeps_its_pointer_load() {
    let source =
        "BYTE out\nPROC ReadAt(CHAR ARRAY s) out=s(1) RETURN\nPROC Main() ReadAt(\"ABC\") RETURN";
    let p = lower_modern_source(source);
    assert!(uses_static_base(&optimize_program(&p).unwrap()));
    for body in ["CARD address\n address=@s out=s(1)", "s=\"DEF\" out=s(1)"] {
        let p = lower_modern_source(&source.replace("out=s(1)", body));
        // Inspect this pass alone: ordinary local store forwarding may know
        // the different value following an explicit assignment.
        let mut after = p.clone();
        crate::nir::optimizer::static_arguments::propagate(
            &mut after,
            &analyze_program_storage(&p),
        );
        assert_eq!(p, after);
    }
    let p = lower_modern_source(&source.replace(
        "ReadAt(\"ABC\") RETURN",
        "CARD address\n address=@ReadAt ReadAt(\"ABC\") RETURN",
    ));
    assert!(!uses_static_base(&optimize_program(&p).unwrap()));
    let p = lower_modern_source(
        &source
            .replace("BYTE out", "CHAR ARRAY data(4)\nBYTE out")
            .replace(
                "ReadAt(\"ABC\") RETURN",
                "ReadAt(\"ABC\") ReadAt(data) RETURN",
            ),
    );
    assert!(!uses_static_base(&optimize_program(&p).unwrap()));
}

#[test]
fn explicit_physical_write_and_open_entry_defer_substitution() {
    let source =
        "BYTE out\nPROC ReadAt(CHAR ARRAY s) out=s(1) RETURN\nPROC Main() ReadAt(\"ABC\") RETURN";
    let p = lower_modern_source(source);
    let load = p.routines[0].blocks[0]
        .ops
        .iter()
        .find_map(|op| match op {
            NirOp::Load { ty, .. } if ty.kind == NirTypeKind::U8 => Some(ty.clone()),
            _ => None,
        })
        .unwrap();
    let mut numeric = p.clone();
    numeric.routines[0].blocks[0].ops.insert(
        0,
        NirOp::VolatileStore {
            place: NirPlace {
                kind: NirPlaceKind::Absolute(AddressValue::data(0x302e)),
                ty: Some(load.clone()),
            },
            ty: load,
            src: NirValue::ConstU8(0),
        },
    );
    numeric.routines[0].temps = crate::nir::optimizer::collect_temps(&numeric.routines[0].blocks);
    assert!(!uses_static_base(&optimize_program(&numeric).unwrap()));
    let mut fragment = p;
    for r in &mut fragment.routines {
        r.entry.program = false;
    }
    assert!(!uses_static_base(&optimize_program(&fragment).unwrap()));
}

#[test]
fn writing_at_a_numeric_base_plus_a_dynamic_offset_preserves_the_cell() {
    for address in [
        "$3000+CARD(index)",
        "CARD(index)+$3000",
        "$3000-CARD(index)",
    ] {
        let source = format!(
            "BYTE index,out
            PROC WriteAt=$8000(CARD address, BYTE value)
            PROC ReadAt(CHAR ARRAY s)
              WriteAt({address},42)
              out=s(0)
            RETURN
            PROC Main() ReadAt(\"ABC\") RETURN"
        );
        let p = optimize_program(&lower_modern_source(&source)).unwrap();
        assert!(!uses_static_base(&p), "{address}");
        let pure = source
            .replace("=$8000", "")
            .replace("BYTE value)", "BYTE value) RETURN");
        assert!(uses_static_base(
            &optimize_program(&lower_modern_source(&pure)).unwrap()
        ));
    }
}
