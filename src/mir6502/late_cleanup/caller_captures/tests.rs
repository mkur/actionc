use super::*;
use crate::{mir6502::preparation::Executable, runtime::Runtime};

fn image(source: &str, runtime: Runtime) -> Executable {
    super::super::tests::linked_image(
        source,
        runtime,
        &Mir6502Config {
            enable_direct_parameter_byte_consumption: false,
            enable_branching_tail_call_forwarding: false,
            ..Mir6502Config::optimized()
        },
    )
}

fn named<'a>(p: &'a mut MirProgram, name: &str) -> &'a mut MirRoutine {
    p.routines.iter_mut().find(|r| r.name == name).unwrap()
}

fn calls(op: &MirOp, target: RoutineId) -> bool {
    matches!(op, MirOp::Call { target: MirCallTarget::Routine(id), .. } if *id == target)
}

#[test]
fn equality_needs_the_surviving_save_and_every_edge() {
    let mut x = image(
        "fixtures/runtime/branching_tail_calls.act",
        Runtime::ActionCart,
    );
    let forwarded = branching::forward(
        &mut x.program,
        &x.memory,
        &Mir6502Config {
            enable_scoped_storage_observation: false,
            ..Mir6502Config::optimized()
        },
        &Trace::disabled(),
    )
    .unwrap();
    let target = named(&mut x.program, "Plus").id;
    let r = named(&mut x.program, "Evaluate").clone();
    let addresses = ObjectAddressControl::new(&x.program);
    let (_, captures) = entry::prologue(&r, &addresses).unwrap();
    let c = captures.iter().find(|c| c.reg == MirReg::Y).unwrap();
    let valid = |p: &MirProgram, map: &MirPhysicalMemory| {
        let r = p.routines.iter().find(|r| r.id == target).unwrap();
        Calls::new(p).edges(r).is_some_and(|edges| {
            equal(
                edges,
                target,
                c,
                &forwarded,
                &ObjectAddressControl::new(p),
                map,
            )
        })
    };
    assert!(valid(&x.program, &x.memory));
    let mut changed = x.program.clone();
    named(&mut changed, "Evaluate").blocks[0]
        .ops
        .remove(c.index);
    assert!(!valid(&changed, &x.memory));
    let mut changed = x.program.clone();
    named(&mut changed, "Evaluate").blocks[0]
        .ops
        .push(MirOp::LoadImm {
            dst: MirDef::Reg(c.reg),
            value: 7,
            width: MirWidth::Byte,
        });
    assert!(!valid(&changed, &x.memory));
    let mut changed = x.program.clone();
    let call = r
        .blocks
        .iter()
        .flat_map(|b| &b.ops)
        .find(|op| calls(op, target))
        .unwrap()
        .clone();
    named(&mut changed, "Main").blocks[0].ops.push(call);
    assert!(!valid(&changed, &x.memory));
    let mut changed = x.program.clone();
    named(&mut changed, "Plus").abi = MirRoutineAbi::ActionObservable;
    assert!(!valid(&changed, &x.memory));
    x.memory
        .protect_execution_ranges(vec![(c.slot.0.into(), u16::from(c.slot.0) + 1)]);
    assert!(!valid(&x.program, &x.memory));
}

#[test]
#[ignore = "four linked SORT images"]
fn sort_caller_inventory() {
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        for source in [
            "samples/toolkit/modern/SORT.DM1",
            "samples/toolkit/modern/SORT.DM2",
        ] {
            let mut x = image(source, runtime);
            let session = crate::mir6502::trace::Mir6502Trace::default();
            let trace = session.context();
            let direct = direct_parameters::consume(&mut x.program, &x.memory, true, &trace);
            let forwarded = branching::forward(
                &mut x.program,
                &x.memory,
                &Mir6502Config::optimized(),
                &trace,
            )
            .unwrap();
            let mut observed = x.program.clone();
            let compare = named(&mut observed, "Compare").id;
            let block = named(&mut observed, "Partition")
                .blocks
                .iter_mut()
                .rfind(|b| b.ops.iter().any(|op| calls(op, compare)))
                .unwrap();
            let site = block.ops.iter().rposition(|op| calls(op, compare)).unwrap();
            block
                .ops
                .insert(site + 1, super::super::tests::load(MirMem::Absolute(0xa1)));
            let retained = prune(&mut observed, &x.memory, &direct, &forwarded, &trace);
            let result = prune(&mut x.program, &x.memory, &direct, &forwarded, &trace);
            let mut expected = Decisions::new();
            for name in ["BAscend", "BDescend", "CAscend", "CDescend"] {
                expected.insert((named(&mut x.program, name).id, 0xa2), Proof::Equal);
            }
            assert_eq!(
                retained, expected,
                "one observing continuation must retain all X saves"
            );
            for name in [
                "BAscend", "BDescend", "CAscend", "CDescend", "IAscend", "IDescend",
            ] {
                expected.insert((named(&mut x.program, name).id, 0xa1), Proof::Dead);
            }
            assert_eq!(
                result,
                expected,
                "{source} {runtime:?} {:?}",
                session
                    .events()
                    .iter()
                    .filter(|e| e.kind == "direct-parameter-caller")
                    .map(|e| &e.data)
                    .collect::<Vec<_>>()
            );
            PreEmission::new(&x.program, 0x3000).verify().unwrap();
        }
    }
}

#[test]
fn string_result_needs_a_current_write_before_either_read() {
    use crate::mir6502::runtime_contracts::{library_invocation, result_before_buffer};
    use std::sync::Arc;
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let mut p = image("fixtures/runtime/standalone_sys_strings.act", runtime).program;
        let mut call=p.routines.iter().flat_map(|r|&r.blocks).flat_map(|b|&b.ops).find(|op| {
            matches!(op,MirOp::Call { abi,.. } if abi.library.as_ref().and_then(|b|b.kind) == Some(MirLibraryRoutine::SCompare))
        }).unwrap().clone();
        assert!(result_before_buffer(&p, &call, 0xa1));
        assert!(!result_before_buffer(&p, &call, 0xa2));
        let MirOp::Call { target, abi, .. } = &call else {
            unreachable!()
        };
        if let MirCallTarget::Routine(id) = target {
            let target = MirRuntimeHelperTarget::Routine(*id);
            let r = p.routines.iter().find(|r| r.id == *id).unwrap();
            let MirOp::MachineBlock { id, .. } = r.blocks[0].ops[0] else {
                unreachable!()
            };
            let m = p.machine_blocks.iter_mut().find(|m| m.id == id).unwrap();
            // LDA ($A4),Y before the independent write. First the binding
            // is stale, then the new body matches its binding but reads early.
            m.items.splice(
                0..0,
                [MirMachineItem::Byte(0xb1), MirMachineItem::Byte(0xa4)],
            );
            assert!(!result_before_buffer(&p, &call, 0xa1));
            let MirOp::Call { abi, .. } = &mut call else {
                unreachable!()
            };
            Arc::make_mut(abi.library.as_mut().unwrap()).implementation =
                MirRuntimeImplementation::capture(&p, &target, None, None);
            assert!(library_invocation(&p, &call).is_some());
        } else {
            assert_eq!(abi.library.as_ref().unwrap().runtime, Runtime::ActionCart);
            let MirOp::Call {
                target: MirCallTarget::Runtime { address, .. },
                ..
            } = &mut call
            else {
                unreachable!()
            };
            *address = None;
        }
        assert!(!result_before_buffer(&p, &call, 0xa1));
    }
}

#[test]
fn direct_return_needs_a_later_result_write_on_every_path() {
    use super::super::tests::{imm, load};

    let mut x = image(
        "fixtures/runtime/direct_parameter_bytes.act",
        Runtime::ActionCart,
    );
    let id = named(&mut x.program, "Earlier").id;
    let r = named(&mut x.program, "Main");
    let call = r
        .blocks
        .iter()
        .flat_map(|b| &b.ops)
        .find(|op| calls(op, id))
        .unwrap()
        .clone();
    let write = |byte| MirOp::Store {
        dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(byte))),
        src: MirValue::Def(MirDef::Reg(MirReg::A)),
        width: MirWidth::Byte,
    };
    r.abi = MirRoutineAbi::Action;
    r.direct_result_abi = Some(MirDirectResultAbi::Scalar(MirAbiIntegerWidth::Word));
    r.blocks.truncate(1);
    let mut end = r.blocks[0].clone();
    end.id = MirBlockId(1);
    end.ops = vec![write(0xa1), load(MirMem::Absolute(0xa1))];
    end.terminator = MirTerminator::Return;
    let mut other = end.clone();
    other.id = MirBlockId(2);
    r.blocks[0].ops = vec![imm(0), write(0xa1), call.clone(), imm(1), write(0xa0)];
    r.blocks[0].terminator = MirTerminator::Branch {
        cond: MirCond::FlagTest(MirFlagTest::ZSet),
        then_edge: MirEdge::plain(end.id),
        else_edge: MirEdge::plain(other.id),
    };
    r.blocks.extend([end, other]);
    let valid = |p: &MirProgram| {
        let target = p.routines.iter().find(|r| r.id == id).unwrap();
        let incoming = Calls::new(p);
        let edges = incoming.edges(target).ok_or("call-contract")?;
        let mut analysis = continuation::Analysis::new(p, &x.memory, 0x3000);
        analysis.prove(
            &incoming,
            edges,
            id,
            MirFixedZpSlot(0xa1),
            &branching::Changes::default(),
        )
    };
    assert_eq!(valid(&x.program), Ok(()));
    for case in 0..4 {
        let mut p = x.program.clone();
        let r = named(&mut p, "Main");
        match case {
            0 => r.blocks[2].ops.clear(), // The only write on this path preceded the call.
            1 => r.blocks[2].ops.reverse(),
            2 => {
                let MirOp::Call { result, abi, .. } = &mut r.blocks[0].ops[2] else {
                    unreachable!()
                };
                abi.result = Some(MirResultHome::ReturnSlot { offset: 0 });
                *result = Some(MirCallResult {
                    dst: MirDef::Reg(MirReg::A),
                    width: MirWidth::Byte,
                    home: MirResultHome::ReturnSlot { offset: 0 },
                });
            }
            _ => {
                let mut unknown = call.clone();
                let MirOp::Call { target, .. } = &mut unknown else {
                    unreachable!()
                };
                *target = MirCallTarget::Routine(RoutineId(999));
                r.blocks[2].ops.insert(0, unknown);
            }
        }
        assert!(valid(&p).is_err(), "case {case}");
    }
}
