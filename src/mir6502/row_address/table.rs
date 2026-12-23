//! One shared pair of byte planes per stride. The table contains offsets,
//! never pointers. Every access still reads its current descriptor.
use super::{bounds::Bounded, *};
use crate::{
    mir6502::analysis::{effects::classify_op, record_bases::SourceObject},
    nir::SymbolId,
};
use std::collections::BTreeMap;

pub(super) struct Edit {
    pub routine: usize,
    pub block: usize,
    pub start: usize,
    pub end: usize,
    pub indexed: Vec<MirOp>,
    pub product: Option<Bounded>,
    pub x_dead: bool,
    pub index_start: usize,
}

#[derive(Default)]
struct Group {
    maximum: u8,
    savings: i32,
    sites: usize,
}

// Both paths have the same descriptor addition and load. Charge the worst
// page crossing for each table access. Compare with the cheapest possible
// inline path (even a direct read may be in zero page).
fn faster(p: &Bounded, inline: Option<&[MirOp]>) -> bool {
    let table = 4 + 2 * 5 + 2 + if p.adjustment == 0 { 0 } else { 2 };
    let Some(ops) = inline else { return true };
    let cost: u32 = ops
        .iter()
        .map(|op| match op {
            MirOp::Load { .. } => 3,
            MirOp::Binary {
                op: MirBinaryOp::Lsh | MirBinaryOp::Rsh,
                right: MirValue::ConstU8(n),
                ..
            } => 2 * u32::from(*n),
            MirOp::Binary {
                right: MirValue::PointerCell(_),
                ..
            } => 5,
            MirOp::Binary { .. } => 4,
            _ => 2,
        })
        .sum();
    table < cost
}

fn data(next: &MirProgram, stride: u8, maximum: u8) -> Option<MirStatic> {
    let id = SymbolId(
        next.globals
            .iter()
            .map(|g| g.id.0)
            .chain(next.statics.iter().map(|s| s.id.0))
            .max()
            .unwrap_or(0)
            .checked_add(1)?,
    );
    let name = format!("__row_offsets_{}_{}", stride, id.0);
    if next
        .globals
        .iter()
        .map(|g| &g.name)
        .chain(next.statics.iter().map(|s| &s.name))
        .chain(next.routines.iter().map(|r| &r.name))
        .any(|n| n.eq_ignore_ascii_case(&name))
    {
        return None;
    }
    let bytes = [0, 8]
        .into_iter()
        .flat_map(|shift| {
            (0..=maximum).map(move |n| ((u16::from(n) * u16::from(stride)) >> shift) as u8)
        })
        .collect();
    Some(MirStatic {
        id,
        name,
        ty: "BYTE ARRAY".into(),
        image: MirDataImage {
            bytes,
            relocations: vec![],
        },
        display: format!("row offsets, stride {stride}"),
        alignment: 1,
        mutable: false,
        section: "rodata".into(),
    })
}

fn lookup(p: &Bounded, id: SymbolId, n: u16, tail: &[MirOp]) -> Option<Vec<MirOp>> {
    let mut ops = vec![window::load(X, &p.row)];
    if p.adjustment != 0 {
        ops.push(MirOp::UpdateReg {
            op: if p.adjustment > 0 {
                MirUpdateOp::Inc
            } else {
                MirUpdateOp::Dec
            },
            reg: MirReg::X,
        })
    }
    let plane = |offset| MirOp::Load {
        dst: A,
        src: MirAddr::AbsoluteIndexedX {
            base: MirMem::Static { id, offset },
        },
        width: BYTE,
    };
    let [col, MirOp::MaterializeIndexedAddress { base, .. }, load] = tail else {
        return None;
    };
    ops.extend([
        plane(n),
        bounds::transfer(Y, A),
        plane(0),
        MirOp::MaterializeIndexedAddress {
            consumer: PAIR,
            base: base.clone(),
            index: MirValue::Word {
                lo: Box::new(MirValue::Def(A)),
                hi: Box::new(MirValue::Def(Y)),
            },
            scale: 1,
        },
        col.clone(),
        load.clone(),
    ]);
    Some(ops)
}

pub(super) fn apply(
    before: &MirProgram,
    edits: Vec<Edit>,
    tables: bool,
    trace: &Trace,
) -> Option<MirProgram> {
    if edits.is_empty() {
        return None;
    }
    let mut next = before.clone();
    let mut groups = BTreeMap::<u8, Group>::new();
    let mut choices = vec![];
    for e in &edits {
        let inline = e.product.as_ref().and_then(inline::expand);
        let mut eligible = false;
        if tables
            && e.x_dead
            && let Some(p) = &e.product
            && faster(p, inline.as_deref())
        {
            eligible = true;
            let g = groups.entry(p.stride).or_default();
            g.maximum = g.maximum.max(p.maximum);
            g.sites += 1;
            // Each removed instruction before the producer is at least two
            // bytes, including direct LD/ST and immediate arithmetic. The
            // former pointer preparation also read two stored lanes. Debit
            // LDY (3) and LDX, INX/DEX, two absolute loads and TAY (11).
            g.savings += 2 * i32::try_from(e.end - e.start - 2).ok()? + 2 - 14;
        }
        choices.push((eligible, inline));
    }
    let mut ids = BTreeMap::new();
    for (stride, g) in groups {
        let n = u16::from(g.maximum) + 1;
        if g.savings <= 2 * i32::from(n) {
            continue;
        }
        let Some(s) = data(&next, stride, g.maximum) else {
            continue;
        };
        ids.insert(stride, (s.id, n));
        trace.event(
            "row-address-table",
            || serde_json::json!({"stride":stride,"sites":g.sites,"bytes":2*n}),
        );
        next.statics.push(s);
    }
    for (e, (eligible, inline)) in edits.into_iter().zip(choices) {
        let dst = &mut next.routines[e.routine].blocks[e.block];
        let (start, ops, kind) = if eligible
            && let Some(ref p) = e.product
            && let Some(&(id, n)) = ids.get(&p.stride)
        {
            (e.start, lookup(p, id, n, &e.indexed)?, "table")
        } else if let Some(mut code) = inline {
            code.extend(e.indexed);
            (e.start, code, "inline")
        } else {
            (e.index_start, e.indexed, "index")
        };
        trace.event("row-address-choice",||serde_json::json!({"routine":before.routines[e.routine].id.0,"block":dst.id.0,"form":kind}));
        if let MirTerminator::Branch {
            cond: MirCond::FusedCompare { producer, .. },
            ..
        } = &mut dst.terminator
        {
            if producer.op_index >= e.end {
                producer.op_index = producer.op_index - (e.end - start) + ops.len()
            } else if producer.op_index >= start {
                return None;
            }
        }
        dst.ops.splice(start..e.end, ops);
    }
    Some(next)
}

// Check the actual object extent after relocation. The preliminary read
// stays in the starting page of each plane, entirely in ordinary RAM.
pub(super) fn placed(a: &MirProgram, b: &MirProgram, map: &MirPhysicalMemory) -> bool {
    if a.statics == b.statics {
        return true;
    }
    let Some(objects) = map.source_storage() else {
        return false;
    };
    for table in &b.statics[a.statics.len()..] {
        let Some(s) = objects
            .iter()
            .find(|o| o.object == SourceObject::Static(table.id))
        else {
            return false;
        };
        let end = u32::from(s.address) + u32::from(s.bytes);
        if usize::from(s.bytes) != table.image.bytes.len()
            || !map.retention_ram_range(s.address, end)
        {
            return false;
        }
        let overlap =
            |base: u16, size: u16| (0..s.bytes).any(|n| (s.address + n).wrapping_sub(base) < size);
        if super::super::analysis::known_callees::native_numeric_observations(a)
            .into_iter()
            .any(|(start, size)| overlap(start, size))
            || objects
                .iter()
                .any(|o| o.object != s.object && overlap(o.address, o.bytes))
            || !super::super::late_cleanup::row_reads::machine_writes_disjoint(a, map, overlap)
        {
            return false;
        }
        for r in &a.routines {
            for op in r.blocks.iter().flat_map(|b| &b.ops) {
                if let MirOp::Store {
                    dst: MirAddr::AbsoluteIndexedX { base } | MirAddr::AbsoluteIndexedY { base },
                    ..
                } = op
                    && !map.ordinary(r.id, base)
                    && map.address(r.id, base).is_none_or(|x| overlap(x, 256))
                {
                    return false;
                }
                if classify_op(op).memory.direct_writes.iter().any(|w| {
                    map.address(r.id, &w.base)
                        .is_none_or(|x| overlap(x, w.bytes))
                }) {
                    return false;
                }
            }
        }
    }
    true
}
