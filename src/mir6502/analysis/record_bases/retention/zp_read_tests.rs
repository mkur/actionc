use super::*;

const INDEX: crate::nir::SymbolId = crate::nir::SymbolId(3);

fn subtract(mem: MirMem) -> MirOp {
    MirOp::Binary {
        op: MirBinaryOp::Sub,
        dst: MirDef::Reg(MirReg::A),
        left: MirValue::Def(MirDef::Reg(MirReg::A)),
        right: MirValue::PointerCell(mem),
        width: MirWidth::Byte,
        carry_in: Some(MirCarryIn::Set),
        carry_out: MirCarryOut::Ignore,
    }
}

fn observe_index(map: &MirPhysicalMemory, op: &MirOp, policy: Observation) -> State {
    let mut state = State::default();
    let value = ByteValue::Memory(0x5000);
    state.cells.insert(0x4100, value);
    state.pairs.insert(0xac, (value, 1));
    state.registers = [Some(value); 3];
    observe_retained(
        &mut state,
        op,
        2,
        RoutineId(0),
        map,
        &CallWrites::default(),
        policy,
    );
    state
}

#[test]
fn only_setup_prefix_keeps_origins_and_never_retains_a_or_learns_the_operand() {
    let mut map = MirPhysicalMemory::default();
    map.global(INDEX, 0xfd, 3, false);
    let cell = MirMem::Global {
        id: INDEX,
        offset: 2,
    };
    let op = subtract(cell.clone());
    assert!(!map.ordinary(RoutineId(0), &cell));
    for policy in [Observation::Local, Observation::Resident] {
        assert!(observe_index(&map, &op, policy) == State::default());
    }
    let state = observe_index(&map, &op, Observation::SetupPrefix);
    let value = ByteValue::Memory(0x5000);
    assert_eq!(state.registers, [None, Some(value), Some(value)]);
    assert_eq!(state.cells, BTreeMap::from([(0x4100, value)]));
    assert_eq!(state.pairs, BTreeMap::from([(0xac, (value, 1))]));
}

#[test]
fn setup_prefix_requires_a_real_global_byte_in_zero_page() {
    let mut map = MirPhysicalMemory::default();
    let op = subtract(MirMem::Global {
        id: INDEX,
        offset: 1,
    });
    let reset = |map: &MirPhysicalMemory| {
        observe_index(map, &op, Observation::SetupPrefix) == State::default()
    };
    assert!(reset(&map));
    for (base, size) in [(0xe0, 0), (0xe0, 1), (0xff, 2), (0xffff, 2), (0xd000, 2)] {
        map.global(INDEX, base, size, false);
        assert!(reset(&map));
    }
}

#[test]
fn other_operands_and_effects_still_block_retention() {
    let mut map = MirPhysicalMemory::default();
    map.global(INDEX, 0xe0, 1, false);
    let cell = MirMem::Global {
        id: INDEX,
        offset: 0,
    };
    let rejected = |op| {
        assert!(
            observe_index(&map, &op, Observation::SetupPrefix) == State::default(),
            "{op:?}"
        )
    };
    rejected(subtract(MirMem::Absolute(0xe0)));
    rejected(MirOp::ReadVolatileByte {
        source: cell.clone(),
    });
    // A standalone ZP load already has its own resident transfer.
    let load = MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(cell.clone()),
        width: MirWidth::Byte,
    };
    assert!(
        observe_index(&map, &load, Observation::SetupPrefix)
            == observe_index(&map, &load, Observation::Resident)
    );
    for (kind, carry) in [
        (MirBinaryOp::Add, Some(MirCarryIn::Set)),
        (MirBinaryOp::Sub, Some(MirCarryIn::Clear)),
        (MirBinaryOp::Sub, None),
        (MirBinaryOp::And, None),
        (MirBinaryOp::Lsh, None),
        (MirBinaryOp::Mul, None),
    ] {
        let mut op = subtract(cell.clone());
        let MirOp::Binary {
            op: k, carry_in, ..
        } = &mut op
        else {
            unreachable!()
        };
        *k = kind;
        *carry_in = carry;
        rejected(op);
    }
    let mut op = subtract(cell);
    let MirOp::Binary { width, .. } = &mut op else {
        unreachable!()
    };
    *width = MirWidth::Word;
    rejected(op);
}
