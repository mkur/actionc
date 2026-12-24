use super::*;
use crate::mir6502::sargs::tests::program;
use crate::runtime::Runtime;

const CALLS: &str = "BYTE out=$900
PROC First(BYTE a,b,c,d,e) out=a+e RETURN
PROC Second(BYTE a,b,c,d,e) out=b+e RETURN
PROC Sibling() out=42 RETURN
PROC Tail() First(1,2,3,4,5) RETURN
PROC Parent() Tail() Second(5,4,3,2,1) RETURN
PROC Main() Parent() Sibling() RETURN";

fn candidate(source: &str, runtime: Runtime) -> MirProgram {
    let mut p = program(source, runtime);
    for i in 0..p.routines.len() {
        if let Some(g) = bind(&p, &p.routines[i], Form::Direct) {
            let MirOp::SArgsCapture { generated, .. } = &mut p.routines[i].blocks[0].ops[0] else {
                unreachable!()
            };
            *generated = Some(g);
        }
    }
    let body = p
        .runtime_helpers
        .iter()
        .find_map(|h| match h.target {
            MirRuntimeHelperTarget::Routine(id) if h.helper == MirRuntimeHelper::SArgs => Some(id),
            _ => None,
        })
        .unwrap();
    p.runtime_helpers
        .retain(|h| h.helper != MirRuntimeHelper::SArgs);
    p.routines.retain(|r| r.id != body);
    assert!(direct_owners(&p).next().is_some());
    p
}

fn id(p: &MirProgram, name: &str) -> RoutineId {
    p.routines.iter().find(|r| r.name == name).unwrap().id
}

#[test]
fn callers_include_both_roots_tail_calls_and_cycles_but_exclude_siblings() {
    let mut p = candidate(CALLS, Runtime::Standalone);
    let expected = ["First", "Second", "Tail", "Parent", "Main"].map(|name| id(&p, name));
    let providers = observations::arithmetic_bodies(&p).unwrap();
    assert_eq!(affected(&p, &providers).unwrap(), BTreeSet::from(expected));
    let call = p
        .routines
        .iter()
        .find(|r| r.name == "Main")
        .unwrap()
        .blocks
        .iter()
        .flat_map(|b| &b.ops)
        .find(|op| matches!(op,MirOp::Call{target:MirCallTarget::Routine(t),..} if *t==expected[3]))
        .unwrap()
        .clone();
    let append = |p: &mut MirProgram, name: &str| {
        p.routines
            .iter_mut()
            .find(|r| r.name == name)
            .unwrap()
            .blocks[0]
            .ops
            .push(call.clone())
    };
    append(&mut p, "Tail");
    assert_eq!(affected(&p, &providers).unwrap(), BTreeSet::from(expected));
    append(&mut p, "Sibling");
    assert!(
        affected(&p, &providers)
            .unwrap()
            .contains(&id(&p, "Sibling"))
    );
}

#[test]
fn escaped_entries_and_unknown_callbacks_refuse_the_proof() {
    let mut p = candidate(CALLS, Runtime::Standalone);
    let root = id(&p, "First");
    let providers = observations::arithmetic_bodies(&p).unwrap();
    let main = p.routines.iter_mut().find(|r| r.name == "Main").unwrap();
    let call = main
        .blocks
        .iter_mut()
        .flat_map(|b| &mut b.ops)
        .find(|op| matches!(op, MirOp::Call { .. }))
        .unwrap();
    let MirOp::Call { target, .. } = call else {
        unreachable!()
    };
    *target = MirCallTarget::Indirect {
        target: MirValue::ConstU16(0x600),
        width: MirWidth::Word,
    };
    assert_eq!(affected(&p, &providers), Err("unknown-edge"));
    p.routines[0].blocks[0].ops.push(MirOp::Store {
        dst: MirAddr::Direct(MirMem::Absolute(0x900)),
        src: MirValue::RoutineAddr(root),
        width: MirWidth::Word,
    });
    assert_eq!(affected(&p, &providers), Err("alternate-entry"));
}
