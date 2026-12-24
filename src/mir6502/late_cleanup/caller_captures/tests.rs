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
        .find(|op| {
            matches!(op,
        MirOp::Call {target:MirCallTarget::Routine(id),..} if *id==target)
        })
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
            let result = prune(&mut x.program, &x.memory, &direct, &forwarded, &trace);
            let mut expected = Decisions::new();
            for name in ["BAscend", "BDescend", "CAscend", "CDescend"] {
                expected.insert((named(&mut x.program, name).id, 0xa2), Proof::Equal);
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
