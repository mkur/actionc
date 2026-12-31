//! Closed subset of unchanged blocks. Every selected operation has one
//! fixed byte instruction. The retained typed MIR supplies the reference,
//! and its recorded operation range identifies the exact relocation.
use super::*;
pub(super) use crate::mir6502::selection::persistent::Strategy;

pub(super) fn same(a: &Body, b: &Body) -> bool {
    a.entry == b.entry
        && a.offsets == b.offsets
        && a.counter == b.counter
        && a.scaled == b.scaled
        && a.redirect == b.redirect
        && a.stream == b.stream
}

pub(super) fn bind(
    prior: &Arc<Body>,
    b: &MirBlock,
    old: &MirObjectLayout,
    new: &MirObjectLayout,
) -> Option<Arc<Body>> {
    if prior.machine || prior.redirect.is_some() || b.ops.len() != prior.offsets.len() {
        return None;
    }
    let id = prior.entry.owner.0;
    let mut state = FormState::default();
    let mut edits = vec![];
    for (op, &(start, end, tail)) in b.ops.iter().zip(&prior.offsets) {
        if tail || start >= end {
            return None;
        }
        let mut direct = |mem: &MirMem| {
            let a = old.direct_mem(id, mem)?;
            let z = new.direct_mem(id, mem)?;
            if a != z {
                let (ResolvedMem::OutputRelative(from), ResolvedMem::OutputRelative(to)) = (a, z)
                else {
                    return None;
                };
                edits.push((start + 1, from, to));
            }
            Some(Access::from(resolved_mem_absolute(z)))
        };
        let byte = match op {
            MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::A),
                value,
                width: MirWidth::Byte,
            } => Byte::LdaImm(*value as u8),
            MirOp::LoadImm {
                dst: MirDef::Reg(MirReg::X),
                value,
                width: MirWidth::Byte,
            } => Byte::LdxImm(*value as u8),
            MirOp::Load {
                dst: MirDef::Reg(MirReg::A),
                src: MirAddr::Direct(m),
                width: MirWidth::Byte,
            } => Byte::Lda(direct(m)?),
            MirOp::Load {
                dst: MirDef::Reg(MirReg::X),
                src: MirAddr::Direct(m),
                width: MirWidth::Byte,
            } => Byte::Ldx(direct(m)?),
            MirOp::Store {
                dst: MirAddr::Direct(m),
                src: MirValue::Def(MirDef::Reg(MirReg::A)),
                width: MirWidth::Byte,
            } => Byte::Sta(direct(m)?),
            MirOp::Store {
                dst: MirAddr::Direct(m),
                src: MirValue::Def(MirDef::Reg(MirReg::X)),
                width: MirWidth::Byte,
            } => Byte::Stx(direct(m)?),
            _ => return None,
        };
        // A new alias could let the accumulator tracker omit a load.
        if state.select(byte) != byte
            || Form::Byte(byte).size_and_cycles().0 as usize != end - start
        {
            return None;
        }
    }
    if edits.is_empty() {
        return Some(prior.clone());
    }
    let mut revised = (**prior).clone();
    revised.stream.rebind_words(&edits, state)?;
    Some(Arc::new(revised))
}

#[cfg(test)]
#[atari_test::case]
fn standalone_persistent_operands_follow_only_typed_word_references() {
    let origin = 0x3000;
    let mir =
        super::super::super::tests::program("BYTE dst PROC Main() dst=1 RETURN", false, origin);
    let r = &mir.routines[0];
    let mut b = r.blocks[0].clone();
    let id = mir.globals[0].id;
    let dst = MirMem::Global { id, offset: 0 };
    b.ops = vec![
        MirOp::LoadImm {
            dst: MirDef::Reg(MirReg::A),
            value: 7,
            width: MirWidth::Byte,
        },
        MirOp::Store {
            dst: MirAddr::Direct(dst.clone()),
            src: MirValue::Def(MirDef::Reg(MirReg::A)),
            width: MirWidth::Byte,
        },
    ];
    let layout = |storage| {
        let mut l = MirObjectLayout::new(&mir, origin, Some(origin), &mut vec![]);
        l.globals.insert(id, storage);
        l
    };
    let absolute = |address| MirStoragePlacement::Absolute {
        address,
        size: 1,
        output_relative: true,
    };
    let old = layout(absolute(0x4100));
    let select = |l: &MirObjectLayout, b: &MirBlock| {
        let mut ctx = context(&mir, origin, l.clone(), Default::default());
        Body::select(&mut ctx, r, b, false, false, true)
    };
    let original = Arc::new(select(&old, &b));
    assert!(Arc::ptr_eq(
        &original,
        &bind(&original, &b, &old, &old).unwrap()
    ));
    let moved = layout(absolute(0x4120));
    let rebound = bind(&original, &b, &old, &moved).unwrap();
    assert!(same(&rebound, &select(&moved, &b)));
    assert!(same(&original, &select(&old, &b)));
    assert!(
        bind(
            &original,
            &b,
            &old,
            &layout(MirStoragePlacement::ZeroPage {
                address: 0xff,
                size: 1
            })
        )
        .is_none()
    );
    assert!(
        bind(
            &original,
            &b,
            &old,
            &layout(MirStoragePlacement::Unresolved)
        )
        .is_none()
    );
    b.ops.push(MirOp::Load {
        dst: MirDef::Reg(MirReg::A),
        src: MirAddr::Direct(dst),
        width: MirWidth::Byte,
    });
    let omitted = Arc::new(select(&old, &b));
    assert!(bind(&omitted, &b, &old, &moved).is_none());
}
