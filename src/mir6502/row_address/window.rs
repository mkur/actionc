use super::*;

pub(super) struct Window<'a> {
    pub start: usize,
    pub read: &'a Read,
    pub base: &'a MirValue,
}

pub(super) fn load(dst: MirDef, mem: &MirMem) -> MirOp {
    MirOp::Load {
        dst,
        src: MirAddr::Direct(mem.clone()),
        width: BYTE,
    }
}

impl Window<'_> {
    pub fn indexed(&self) -> Vec<MirOp> {
        vec![
            load(Y, &self.read.col),
            MirOp::MaterializeIndexedAddress {
                consumer: PAIR,
                base: self.base.clone(),
                index: MirValue::Word {
                    lo: Box::new(MirValue::Def(A)),
                    hi: Box::new(MirValue::Def(X)),
                },
                scale: 1,
            },
            MirOp::LoadIndirect {
                consumer: MirAddressConsumer::LiveIndirectIndexedY(PAIR.pointer_pair()),
                dst: A,
                offset: 0,
            },
        ]
    }
}

fn pair(value: &MirValue) -> Option<(&MirMem, &MirMem)> {
    let MirValue::Word { lo, hi } = value else {
        return None;
    };
    let (MirValue::PointerCell(lo), MirValue::PointerCell(hi)) = (&**lo, &**hi) else {
        return None;
    };
    Some((lo, hi))
}
pub(super) fn store(dst: &MirMem, reg: MirDef) -> MirOp {
    MirOp::Store {
        dst: MirAddr::Direct(dst.clone()),
        src: MirValue::Def(reg),
        width: BYTE,
    }
}
fn add(right: MirValue, low: bool) -> MirOp {
    MirOp::Binary {
        op: MirBinaryOp::Add,
        dst: A,
        left: MirValue::Def(A),
        right,
        width: BYTE,
        carry_in: Some(if low {
            MirCarryIn::Clear
        } else {
            MirCarryIn::FromPrevious
        }),
        carry_out: if low {
            MirCarryOut::Produce
        } else {
            MirCarryOut::Ignore
        },
    }
}

// The short variant carries A through the high-byte save. In the longer
// variants the column capture and zero extension are dead before the ADC.
fn start(ops: &[MirOp], lo: &MirMem, hi: &MirMem, col: &MirMem) -> Option<usize> {
    let tail = [
        add(MirValue::PointerCell(col.clone()), true),
        store(lo, A),
        load(A, hi),
        add(MirValue::ConstU8(0), false),
        store(hi, A),
    ];
    let head = ops.strip_suffix(tail.as_slice())?;
    if head.last() == Some(&store(hi, X)) {
        return Some(head.len() - 1);
    }
    let head = head.strip_suffix(&[load(A, lo)])?;
    let head = if head.last()
        == Some(&MirOp::LoadImm {
            dst: A,
            value: 0,
            width: BYTE,
        }) {
        &head[..head.len() - 1]
    } else {
        head
    };
    let head = head.strip_suffix(&[store(lo, A), store(hi, X), load(A, col)])?;
    Some(head.len())
}

pub(super) fn ordinary(r: &MirRoutine, mem: &MirMem, map: &MirPhysicalMemory) -> Option<u16> {
    let addr = map.address(r.id, mem)?;
    (map.execution_disjoint(addr) && (map.ordinary(r.id,mem) || matches!(r.frame.object_lane(mem,0),
        Some(MirParamLane::ZeroPage(slot)) if u16::from(slot.0)==addr && r.frame.fixed_zero_page.contains(&slot)))).then_some(addr)
}

pub(super) fn prove<'a>(
    r: &'a MirRoutine,
    b: &'a MirBlock,
    at: usize,
    s: &PostHomeAnalysisSnapshot<'_>,
    map: &MirPhysicalMemory,
    reads: &RowReads<'_>,
) -> Result<Window<'a>, &'static str> {
    let MirOp::MaterializeIndexedAddress { base, index, .. } = &b.ops[at] else {
        return Err("producer");
    };
    let (base_lo, base_hi) = pair(base).ok_or("base")?;
    let (lo, hi) = pair(index).ok_or("offset")?;
    let mut candidates = r
        .frame
        .row_reads
        .iter()
        .filter(|x| x.owner == r.id && x.block == b.id && x.base == *base_lo)
        .filter_map(|x| start(&b.ops[..at], lo, hi, &x.col).map(|i| (x, i)));
    let (read, start) = candidates.next().ok_or("identity-or-tail")?;
    if candidates.next().is_some() {
        return Err("ambiguous");
    }
    let first = ordinary(r, base_lo, map).ok_or("descriptor-low")?;
    let second = ordinary(r, base_hi, map).ok_or("descriptor-high")?;
    if first.checked_add(1) != Some(second) {
        return Err("split-descriptor");
    }
    let col = ordinary(r, &read.col, map).ok_or("column")?;
    let mut used = vec![first, second, col, 0xac, 0xad];
    let last = MirSite::Op {
        block: b.id,
        op_index: at + 1,
    };
    for mem in [lo, hi] {
        let home = match *mem {
            MirMem::ZeroPage(slot) => MirHomeByte::VirtualZeroPage { slot, offset: 0 },
            MirMem::Spill { id, offset } => MirHomeByte::Spill { id, offset },
            _ => return Err("non-temporary"),
        };
        let addr = map.address(r.id, mem).ok_or("placement")?;
        if !map.execution_disjoint(addr) || !reads.unobserved_temporary(r.id, addr) {
            return Err("exposed-spill");
        }
        if s.home_liveness().live_after(home, last) != Ok(false) {
            return Err("live-spill");
        }
        used.push(addr);
    }
    used.sort_unstable();
    if used.windows(2).any(|p| p[0] == p[1]) {
        return Err("overlap");
    }
    let c = PostHomeRewriteContext::new(s);
    let end = c.point(last);
    if !matches!(c.pointer_pair_dead_after(PAIR, end), MirProof::Proven(())) {
        return Err("live-pair");
    }
    if !reads.private_pair(r.id) {
        return Err("exposed-pair");
    }
    // The final load still defines A and N/Z. C/V now reflect base+offset.
    let mut exit = MirExitStateChange::default();
    exit.registers.y = true;
    exit.flags = MirFlagSet {
        c: true,
        v: true,
        ..Default::default()
    };
    if !matches!(
        c.exit_state_change_is_unobservable(&exit, end),
        MirProof::Proven(())
    ) {
        return Err("live-y-or-flags");
    }
    Ok(Window { start, read, base })
}
