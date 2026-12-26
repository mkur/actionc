//! A carry guard proves the opposite condition on its unique fallthrough.
//! INC, DEC and the four index steps preserve C even when the value wraps.
use super::*;
use std::ops::Range;

#[derive(Clone, Copy, Debug)]
pub(super) struct Carry {
    pub guard: MirBlockId,
    pub exit: MirBlockId,
    pub opcode: u8,
    pub jump: Jump,
}

fn native(op: &MirOp, bytes: &[u8]) -> bool {
    use MirReg::{X, Y};
    use MirUpdateOp::{Dec, Inc};
    match op {
        MirOp::UpdateMem {
            op: Inc,
            width: MirWidth::Byte,
            ..
        } => matches!(bytes, [0xe6, _] | [0xee, _, _]),
        MirOp::UpdateMem {
            op: Dec,
            width: MirWidth::Byte,
            ..
        } => matches!(bytes, [0xc6, _] | [0xce, _, _]),
        MirOp::UpdateReg { op, reg } => matches!(
            (op, reg, bytes),
            (Inc, X, [0xe8]) | (Inc, Y, [0xc8]) | (Dec, X, [0xca]) | (Dec, Y, [0x88])
        ),
        _ => false,
    }
}

pub(super) fn possible(pair: &[MirBlock]) -> bool {
    let [g, u] = pair else { return false };
    matches!(&g.terminator, MirTerminator::Branch {cond,..}
        if matches!(emit::branch_cond_opcode(cond),Some(0x90 | 0xb0)))
        && matches!(
            u.ops.as_slice(),
            [MirOp::UpdateMem {
                width: MirWidth::Byte,
                ..
            } | MirOp::UpdateReg { .. }]
        )
        && matches!(u.terminator, MirTerminator::Jump(_))
}

type Spans<'a> = BTreeMap<Block, (&'a Range<usize>, Option<usize>)>;

pub(super) fn collect(
    result: &mut Inventory,
    r: &MirRoutine,
    outline: Option<&outline::Plan>,
    index: &TransferIndex<'_>,
    spans: &Spans<'_>,
    entries: &BTreeMap<usize, usize>,
    shortened: bool,
) -> Option<()> {
    let mut pairs = r.blocks.windows(2).filter(|pair| possible(pair)).peekable();
    if pairs.peek().is_none() {
        return Some(());
    }
    // Count edges, including fallthroughs and duplicate arms. Linked
    // references alone cannot reveal an omitted JMP.
    let mut incoming = BTreeMap::new();
    let mut count = |e: &MirEdge| *incoming.entry(e.target).or_insert(0usize) += 1;
    for b in &r.blocks {
        match &b.terminator {
            MirTerminator::Jump(e) => count(e),
            MirTerminator::Branch {
                then_edge,
                else_edge,
                ..
            } => {
                count(then_edge);
                count(else_edge);
            }
            _ => {}
        }
    }
    let bytes = &index.image.output.bytes;
    let entry_count = |at| entries.get(&at).copied().unwrap_or_default();
    for pair in pairs {
        let (g, u) = (&pair[0], &pair[1]);
        let MirTerminator::Branch {
            cond,
            then_edge,
            else_edge,
        } = &g.terminator
        else {
            continue;
        };
        let MirTerminator::Jump(e) = &u.terminator else {
            continue;
        };
        let owner = (r.id, u.id);
        let &(guard, Some(q)) = spans.get(&(r.id, g.id))? else {
            continue;
        };
        let &(update, Some(pc)) = spans.get(&owner)? else {
            continue;
        };
        if !u.params.is_empty()
            || !e.args.is_empty()
            || !then_edge.args.is_empty()
            || !else_edge.args.is_empty()
            || guard.end != q + 2
            || guard.end != update.start
            || !native(&u.ops[0], &bytes[update.start..pc])
            || update.end != pc + if shortened { 2 } else { 3 }
        {
            continue;
        }
        let normal = emit::branch_cond_opcode(cond)?;
        let opcode = bytes[q];
        let (taken, fall) = if opcode == normal {
            (then_edge, else_edge)
        } else if emit::invert_branch_opcode(normal) == Some(opcode) {
            (else_edge, then_edge)
        } else {
            continue;
        };
        let dest = spans.get(&(r.id, e.target))?.0.start;
        let exit = spans.get(&(r.id, taken.target))?.0.start;
        if fall.target != u.id
            || taken.target == u.id
            || dest >= pc
            || !index.relative(q, opcode, exit)
            || !index.plain(update.start, &bytes[update.start..update.start + 1])
        {
            continue;
        }
        let inverse = emit::invert_branch_opcode(opcode)?;
        let valid = if shortened {
            index.relative(pc, inverse, dest)
        } else {
            index.word(pc, 0x4c, dest)
        };
        if !valid {
            continue;
        }
        if incoming.get(&u.id) != Some(&1)
            || outline
                .is_some_and(|o| o.owns_terminator(r.id, g.id) || o.owns_terminator(r.id, u.id))
            || (q + 1..update.end)
                .any(|p| index.incoming(p) != 0 || entry_count(p) != usize::from(p == update.start))
        {
            result.protected += 1;
            continue;
        }
        result.carries.push(Carry {
            guard: g.id,
            exit: taken.target,
            opcode: inverse,
            jump: Jump {
                edge: Edge {
                    owner,
                    to: e.target,
                },
                pc,
                dest,
                unconditional: true,
            },
        });
    }
    Some(())
}

#[test]
fn only_native_carry_preserving_encodings() {
    use MirReg::{X, Y};
    use MirUpdateOp::{Dec, Inc};
    for (op, reg, code) in [
        (Inc, X, 0xe8),
        (Inc, Y, 0xc8),
        (Dec, X, 0xca),
        (Dec, Y, 0x88),
    ] {
        let op = MirOp::UpdateReg { op, reg };
        assert!(native(&op, &[code]));
        assert!(!native(&op, &[code, 0x18]));
    }
    let image = super::tests::counted_image();
    let mut op = image
        .program
        .routines
        .iter()
        .flat_map(|r| &r.blocks)
        .flat_map(|b| &b.ops)
        .find(|o| matches!(o, MirOp::UpdateMem { .. }))
        .unwrap()
        .clone();
    assert!(native(&op, &[0xe6, 0x80]));
    let MirOp::UpdateMem { op: update, .. } = &mut op else {
        panic!()
    };
    *update = Dec;
    assert!(native(&op, &[0xce, 0x00, 0x06]));
    let MirOp::UpdateMem { width, .. } = &mut op else {
        panic!()
    };
    *width = MirWidth::Word;
    assert!(!native(&op, &[0xce, 0x00, 0x06]));
}
