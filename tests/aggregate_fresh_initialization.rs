use actionc::{
    nir::{self, *},
    semantic::{self, SemanticOptions, ir::*},
    target::{RoutineActivationModel, TargetId},
};

const TARGETS: [TargetId; 4] = [
    TargetId::Atari6502,
    TargetId::Motorola68000,
    TargetId::Wdc65816Small,
    TargetId::Wdc65816Native,
];

fn lower(source: &str, target: TargetId) -> (SemProgram, NirProgram) {
    let ast = actionc::parser::parse(&actionc::lexer::tokenize(source).unwrap())
        .unwrap_or_else(|errors| panic!("{source}: {errors:?}"));
    let model = semantic::analyze_with_options(&ast, SemanticOptions::modern().with_target(target))
        .unwrap_or_else(|errors| panic!("{source}: {errors:?}"));
    let semir = semantic::ir::lower_program(&ast, &model);
    let raw = nir::lower_program(&semir);
    nir::verify_program(&raw).unwrap();
    let optimized = nir::optimize_program(&raw).unwrap();
    assert_eq!(optimized, nir::optimize_program(&optimized).unwrap());
    (semir, raw)
}

fn main_semir(program: &SemProgram) -> &SemRoutine {
    program
        .modules
        .iter()
        .flat_map(|m| &m.items)
        .find_map(|i| match i {
            SemItem::Routine(r) if r.symbol.name == "Main" => Some(r),
            _ => None,
        })
        .unwrap()
}

fn main_nir(program: &NirProgram) -> &NirRoutine {
    program.routines.iter().find(|r| r.name == "Main").unwrap()
}

fn copies(routine: &NirRoutine) -> usize {
    routine
        .blocks
        .iter()
        .flat_map(|b| &b.ops)
        .filter(|op| matches!(op, NirOp::CopyBytes { .. }))
        .count()
}

const MAYBE: &str = "TYPE MaybeByte=VARIANT [NONE SOME [BYTE value]]";

#[test]
fn fresh_literal_uses_its_binding_home_but_case_still_takes_a_snapshot() {
    for target in TARGETS {
        let source = format!("{MAYBE} PROC Main() LET item=MaybeByte.SOME(42) RETURN");
        let (semir, raw) = lower(&source, target);
        let main = main_semir(&semir);
        assert!(
            main.locals.is_empty(),
            "no constructor/destination-pointer home"
        );
        let SemStmt::LexicalBlock {
            declarations, body, ..
        } = &main.body[0]
        else {
            panic!()
        };
        let id = declarations[0].symbol.id;
        // All canonical field stores go to the fresh binding itself.
        let fields: Vec<_> = body
            .iter()
            .filter_map(|stmt| match stmt {
                SemStmt::Assign {
                    target:
                        SemLValue {
                            kind: SemLValueKind::Field { base, field },
                            ..
                        },
                    ..
                } => {
                    assert!(matches!(&base.kind, SemLValueKind::Symbol(s) if s.id == id));
                    Some(field.name.as_str())
                }
                _ => None,
            })
            .collect();
        assert_eq!(fields.len(), 2);
        assert_eq!(fields[1], "__variant_tag");
        assert_eq!(copies(main_nir(&raw)), 0);
        assert_eq!(
            main_nir(&raw)
                .locals
                .iter()
                .filter(|l| l.purpose == NirLocalPurpose::AggregateCapture)
                .count(),
            1
        );

        let (_, live) = lower(
            &format!(
                "{MAYBE} BYTE output PROC Main()\n\
            LET item=MaybeByte.SOME(42)\nCASE item OF\n\
            WHEN MaybeByte.NONE THEN\noutput=0\n\
            WHEN MaybeByte.SOME(value) THEN\noutput=value\nESAC\nRETURN"
            ),
            target,
        );
        assert_eq!(
            copies(main_nir(&live)),
            1,
            "CASE remains a separate snapshot"
        );
    }
}

#[test]
fn fresh_constructors_skip_native_alignment_and_inactive_storage() {
    for target in TARGETS {
        for (value, stores) in [("None", 1), ("Word(1234)", 2), ("Small(52)", 2)] {
            let (semir, raw) = lower(
                &format!(
                    "TYPE Item=VARIANT [None Word [CARD n] Small [BYTE n]] \
                     PROC Main() LET item=Item.{value} RETURN"
                ),
                target,
            );
            assert!(main_semir(&semir).locals.is_empty(), "{target:?}: {value}");
            let routine = main_nir(&raw);
            assert_eq!(copies(routine), 0);
            let writes = routine
                .blocks
                .iter()
                .flat_map(|b| &b.ops)
                .filter(|op| matches!(op, NirOp::Store { .. }))
                .count();
            assert_eq!(writes, stores, "{target:?}: {value}");
        }
    }
}

#[test]
fn runtime_integer_inputs_and_nested_constructors_initialize_in_place() {
    for target in TARGETS {
        for expression in ["MaybeByte.SOME(seed+1)", "MaybeByte.NONE"] {
            let (semir, raw) = lower(
                &format!(
                    "{MAYBE} BYTE seed PROC Main() \
                LET item={expression} RETURN"
                ),
                target,
            );
            assert_eq!(copies(main_nir(&raw)), 0);
            assert!(
                !main_semir(&semir)
                    .locals
                    .iter()
                    .any(|l| l.ty.value.is_record())
            );
        }
        let (semir, raw) = lower(
            &format!(
                "{MAYBE} \
            TYPE Outer=VARIANT [NONE WRAP [MaybeByte inner]] \
            PROC Main() LET item=Outer.WRAP(MaybeByte.SOME(42)) RETURN"
            ),
            target,
        );
        assert_eq!(copies(main_nir(&raw)), 0);
        assert!(
            !main_semir(&semir)
                .locals
                .iter()
                .any(|l| l.ty.value.is_record())
        );
    }
}

#[test]
fn record_union_and_checked_variant_snapshots_keep_one_complete_copy() {
    for target in TARGETS {
        for definition in [
            "TYPE Value=[BYTE head CARD word BYTE ARRAY tail(17)]",
            "TYPE Value=UNION [CARD word BYTE ARRAY bytes(17)]",
            "TYPE Value=VARIANT [NONE SOME [CARD number]]",
        ] {
            let (semir, raw) = lower(
                &format!(
                    "{definition} Value source \
                PROC Main() LET saved=source RETURN"
                ),
                target,
            );
            assert!(main_semir(&semir).locals.is_empty());
            let main = main_nir(&raw);
            assert_eq!(copies(main), 1);
            let home = main
                .locals
                .iter()
                .find(|l| l.purpose == NirLocalPurpose::AggregateCapture)
                .unwrap();
            let copy = main
                .blocks
                .iter()
                .flat_map(|b| &b.ops)
                .find_map(|op| match op {
                    NirOp::CopyBytes {
                        destination, size, ..
                    } => Some((destination, size)),
                    _ => None,
                })
                .unwrap();
            assert!(matches!(copy.0.kind, NirPlaceKind::Local { id, .. } if id == home.id));
            assert_eq!(
                *copy.1, home.layout.size,
                "complete image, including padding/tail"
            );
            if definition.contains("VARIANT") {
                assert!(
                    main.blocks.iter().flat_map(|b| &b.ops).any(|op| matches!(
                        op,
                        NirOp::Call {
                            callee: NirCallee::Fault(_),
                            ..
                        }
                    )),
                    "required validation survives"
                );
            }
        }
        let (semir, raw) = lower(
            "TYPE Row=[BYTE head CARD word] \
            TYPE Bits=UNION [CARD word BYTE ARRAY bytes(3)] \
            TYPE Value=VARIANT [NONE DATA [Row row Bits bits]] \
            Row sourceRow Bits sourceBits PROC Main() \
            LET item=Value.DATA(sourceRow,sourceBits) RETURN",
            target,
        );
        assert_eq!(
            copies(main_nir(&raw)),
            2,
            "one snapshot per payload, no relays"
        );
        assert!(
            !main_semir(&semir)
                .locals
                .iter()
                .any(|l| l.ty.value.is_record())
        );
    }
}

#[test]
fn ordinary_variant_replacements_store_only_the_active_fields_and_tag() {
    for target in TARGETS {
        for (source, stores, locals) in [
            (
                "MaybeByte item PROC Main() item=MaybeByte.NONE RETURN",
                1,
                0,
            ),
            (
                "PROC Main() MaybeByte item item=MaybeByte.SOME(42) RETURN",
                2,
                1,
            ),
            (
                "MaybeByte item PROC Main() USE ALL FROM MaybeByte item=SOME(3) RETURN",
                2,
                0,
            ),
            (
                "TYPE Box=[BYTE left MaybeByte item BYTE right] Box box1 PROC Main(BYTE phase) box1.item=MaybeByte.SOME(phase-1) RETURN",
                2,
                0,
            ),
            (
                "TYPE Option<T>=VARIANT [NONE SOME [T value]] Option<CARD> item PROC Main(CARD n) item=Option<CARD>.SOME(n) RETURN",
                2,
                0,
            ),
        ] {
            let (semir, raw) = lower(&format!("{MAYBE} {source}"), target);
            let main = main_semir(&semir);
            assert_eq!(main.locals.len(), locals, "{source}");
            let body = match main.body.as_slice() {
                [SemStmt::LexicalBlock { body, .. }] => body.as_slice(),
                body => body,
            };
            let Some((SemStmt::Return { .. }, writes)) = body.split_last() else {
                panic!("{source}")
            };
            assert_eq!(writes.len(), stores, "{source}");
            assert!(writes.iter().all(|s| matches!(s, SemStmt::Assign { .. })));
            assert!(matches!(writes.last(), Some(SemStmt::Assign {
                target: SemLValue { kind: SemLValueKind::Field { field, .. }, .. }, ..
            }) if field.name == "__variant_tag"));
            assert_eq!(main_nir(&raw).locals.len(), locals, "{source}");
            // Native entry still copies the invalid-zero declaration image.
            let entry = if semir.target_layout.routine_activation
                == RoutineActivationModel::NativeReentrant
            {
                locals
            } else {
                0
            };
            assert_eq!(copies(main_nir(&raw)), entry, "{target:?} {source}");
            assert_eq!(
                copies(main_nir(&nir::optimize_program(&raw).unwrap())),
                entry
            );
        }
    }
}

#[test]
fn effects_faults_and_unknown_backing_keep_constructor_staging() {
    for target in TARGETS {
        for (declarations, expression) in [
            ("BYTE FUNC Next() RETURN(42)", "Next()"),
            ("BYTE divisor", "42/divisor"),
            ("BYTE divisor", "42 MOD divisor"),
            ("BYTE alias=$680", "alias"),
            ("VOLATILE BYTE device=$680", "device"),
            ("BYTE original BYTE alias=@original", "alias"),
            ("BYTE POINTER link", "link^"),
            ("BYTE ARRAY bytes(4) BYTE index", "bytes(index)"),
        ] {
            for binding in ["LET item", "existing"] {
                let (_, raw) = lower(
                    &format!(
                        "{MAYBE} MaybeByte existing {declarations} \
                         PROC Main() {binding}=MaybeByte.SOME({expression}) RETURN"
                    ),
                    target,
                );
                assert_eq!(
                    copies(main_nir(&raw)),
                    1,
                    "{target:?}: {binding} {expression}"
                );
            }
        }
        for (declarations, destination) in [
            ("MaybeByte POINTER link", "link^"),
            ("TYPE Box=[MaybeByte item] Box POINTER link", "link.item"),
            ("MaybeByte ARRAY items(3) BYTE i", "items(i)"),
        ] {
            let (_, raw) = lower(
                &format!("{MAYBE} {declarations} PROC Main() {destination}=MaybeByte.NONE RETURN"),
                target,
            );
            assert_eq!(copies(main_nir(&raw)), 1, "{target:?}: {declarations}");
        }
    }
}

#[test]
fn whole_native_results_use_the_binding_but_static_and_nested_results_stay_captured() {
    for target in TARGETS {
        for definition in [
            "TYPE Value=[BYTE number]",
            "TYPE Value=UNION [CARD number BYTE ARRAY bytes(3)]",
            "TYPE Value=VARIANT [NONE SOME [BYTE number]]",
        ] {
            let (semir, raw) = lower(
                &format!(
                    "{definition} Value source \
                Value FUNC Make() RETURN(source) \
                PROC Main() LET saved=Make() RETURN"
                ),
                target,
            );
            let native =
                semir.target_layout.routine_activation == RoutineActivationModel::NativeReentrant;
            let main = main_nir(&raw);
            assert_eq!(copies(main), usize::from(!native));
            let result = main
                .blocks
                .iter()
                .flat_map(|b| &b.ops)
                .find_map(|op| match op {
                    NirOp::Call {
                        aggregate_result: Some(place),
                        ..
                    } => Some(place),
                    _ => None,
                })
                .unwrap();
            let NirPlaceKind::Local { id, .. } = result.kind else {
                panic!("whole ABI home")
            };
            let home = main.locals.iter().find(|l| l.id == id).unwrap();
            assert_eq!(home.purpose, NirLocalPurpose::AggregateCapture);
            assert_eq!(home.name.ends_with("::saved"), native);
        }
        let (_, raw) = lower(
            &format!(
                "{MAYBE} \
            TYPE Outer=VARIANT [NONE WRAP [MaybeByte inner]] \
            MaybeByte FUNC Make() RETURN(MaybeByte.SOME(42)) \
            PROC Main() LET item=Outer.WRAP(Make()) RETURN"
            ),
            target,
        );
        assert_eq!(copies(main_nir(&raw)), 2);
        assert!(
            main_nir(&raw)
                .blocks
                .iter()
                .flat_map(|b| &b.ops)
                .all(|op| match op {
                    NirOp::Call {
                        aggregate_result: Some(place),
                        ..
                    } => matches!(place.kind, NirPlaceKind::Local { .. }),
                    _ => true,
                })
        );
    }
}

#[test]
fn shadowed_bindings_use_distinct_storage_identities() {
    for target in TARGETS {
        let (_, raw) = lower(
            &format!(
                "{MAYBE} PROC Main() \
            LET item=MaybeByte.SOME(42) LET item=item RETURN"
            ),
            target,
        );
        let main = main_nir(&raw);
        assert_eq!(copies(main), 1);
        let (source, destination) = main
            .blocks
            .iter()
            .flat_map(|b| &b.ops)
            .find_map(|op| match op {
                NirOp::CopyBytes {
                    source,
                    destination,
                    ..
                } => Some((source, destination)),
                _ => None,
            })
            .unwrap();
        assert_ne!(source.kind, destination.kind);
    }
}

#[test]
fn replacement_prepares_typed_inputs_before_nested_fields_and_publishes_inside_out() {
    let source = "
        TYPE Inner=VARIANT [NONE SOME [CARD number]]
        TYPE Outer=VARIANT [NONE DATA [BYTE first Inner middle BYTE last]]
        Outer current
        PROC Main(BYTE a CARD b)
        current=Outer.DATA(a,Inner.SOME(b),a-1)
        RETURN";
    for target in TARGETS {
        let (semir, raw) = lower(source, target);
        let main = main_semir(&semir);
        assert_eq!(copies(main_nir(&raw)), 0);
        let (inputs, rest) = main.body.split_at(3);
        assert_eq!(main.locals.len(), 3);
        for ((assignment, home), width) in inputs.iter().zip(&main.locals).zip([1, 2, 1]) {
            let SemStmt::Assign { target, .. } = assignment else {
                panic!()
            };
            assert!(matches!(&target.kind, SemLValueKind::Symbol(s) if s.id == home.symbol.id));
            assert_eq!(target.ty, home.ty.value);
            assert_eq!(home.ty.width, Some(width));
        }
        let mut inputs = main.locals.iter();
        for (i, stmt) in rest[..5].iter().enumerate() {
            let SemStmt::Assign { target, value, .. } = stmt else {
                panic!()
            };
            let SemLValueKind::Field { base, field } = &target.kind else {
                panic!()
            };
            assert_eq!(
                matches!(base.kind, SemLValueKind::Field { .. }),
                matches!(i, 1 | 2)
            );
            if matches!(i, 2 | 4) {
                assert_eq!(field.name, "__variant_tag");
            } else {
                let SemExprKind::LValue(saved) = &value.kind else {
                    panic!()
                };
                let input = inputs.next().unwrap();
                assert!(matches!(&saved.kind,SemLValueKind::Symbol(s) if s.id == input.symbol.id));
                assert_eq!(target.ty, saved.ty);
            }
        }
        assert!(matches!(&rest[5..], [SemStmt::Return { .. }]));
    }
}

#[test]
fn replacement_copies_distinct_record_payloads_once_and_snapshots_shared_backing() {
    for target in TARGETS {
        for (input, expected) in [("other", 1), ("box1.row", 2)] {
            let (_, raw) = lower(
                &format!(
                    "TYPE Row=[BYTE a CARD b] TYPE Value=VARIANT [EMPTY DATA [BYTE n Row row]] \
                 TYPE Box=[Row row Value state] Box box1 Row other PROC Main() \
                 box1.state=Value.DATA(3,{input}) RETURN"
                ),
                target,
            );
            assert_eq!(copies(main_nir(&raw)), expected, "{target:?}: {input}");
        }
    }
}

#[test]
fn checked_static_call_publishes_to_an_exact_distinct_binding() {
    let (_, raw) = lower(
        "TYPE R=VARIANT [OK [BYTE n] FAILED [BYTE e]] R source \
         R FUNC Next() RETURN(source) PROC Main() LET a=Next() RETURN",
        TargetId::Atari6502,
    );
    let main = main_nir(&raw);
    let analyses = analyze_aggregate_regions(&raw).unwrap();
    let regions = analyses.routine(main.id).unwrap();
    let mut copies = 0;
    for block in &main.blocks {
        for (op_index, op) in block.ops.iter().enumerate() {
            if let NirOp::CopyBytes {
                source,
                destination,
                size,
                ..
            } = op
            {
                let at = NirAggregatePoint {
                    block: block.id,
                    op_index,
                };
                let from = regions.region(source, *size, at).unwrap().memory;
                let to = regions.region(destination, *size, at).unwrap().memory;
                assert!(!from.overlaps(&to));
                assert!(matches!(destination.kind, NirPlaceKind::Local { .. }));
                assert!(main.blocks.iter().flat_map(|b| &b.ops).any(|op| matches!(
                    op, NirOp::Call { aggregate_result: Some(result), .. } if result == source
                )));
                copies += 1;
            }
        }
    }
    assert_eq!(copies, 1);
}
