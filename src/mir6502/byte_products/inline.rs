//! One proposal for the whole image. Associate calls with typed sites only
//! where block cardinality, order and materialized argument setup all agree.
use super::{factors, scales::Scale};
use crate::mir6502::{
    analysis::{
        cfg::MirCfg, effects::MirFlagSet, machine_liveness::MirMachineLiveness,
        record_bases::MirPhysicalMemory, sites::MirSite,
    },
    ir::*,
    late_cleanup,
    materialize::inline_products::{self, Site},
    row_address, runtime_contracts,
    trace::Trace,
};
use MirRuntimeHelper::{Mul, MulByte, MulByteShiftAdd};
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
pub(in crate::mir6502) enum Check {
    Shared(MirRuntimeHelper),
    Inline { word: bool },
}

impl Check {
    pub(in crate::mir6502) fn prove(
        self,
        p: &MirProgram,
        m: &MirPhysicalMemory,
        trace: &Trace,
    ) -> Result<(), &'static str> {
        match self {
            Self::Shared(h) => factors::scratch_private(p, h, m)
                .then_some(())
                .ok_or("unproven scratch or binding"),
            Self::Inline { word } => {
                let aliases = late_cleanup::scratch_read_aliases(p, m, trace);
                let reads = late_cleanup::row_reads::RowReads::new(p, m, &aliases);
                row_address::scratch::prove_product(&reads, word)
            }
        }
    }
}

fn word_setup(before: &[MirOp]) -> Option<u8> {
    let [.., lo, save_lo, hi, save_hi, load, x] = before else {
        return None;
    };
    let store = |op: &MirOp, slot| {
        matches!(op,MirOp::Store{
        dst:MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(s))),
        src:MirValue::Def(MirDef::Reg(MirReg::A)),width:MirWidth::Byte} if *s==slot)
    };
    // A materialized zero extension can still have a private high home.
    let saved_zero = matches!((before, x), (
        [.., zero, MirOp::Store { dst: MirAddr::Direct(saved),
            src: MirValue::Def(MirDef::Reg(MirReg::A)), width: MirWidth::Byte },
            _, _, _, _, _, _],
        MirOp::Load { src: MirAddr::Direct(source), dst: MirDef::Reg(MirReg::X),
            width: MirWidth::Byte }) if source==saved
                && matches!(saved, MirMem::ZeroPage(_) | MirMem::Spill { .. })
                && factors::immediate(zero, MirReg::A)==Some(0));
    if !store(save_lo, 0x84)
        || !store(save_hi, 0x85)
        || factors::immediate(hi, MirReg::A) != Some(0)
        || (!saved_zero && factors::immediate(x, MirReg::X) != Some(0))
    {
        return None;
    }
    let load_byte = |op: &MirOp| {
        matches!(
            op,
            MirOp::Load {
                src: MirAddr::Direct(_),
                dst: MirDef::Reg(MirReg::A),
                width: MirWidth::Byte
            }
        )
    };
    if load_byte(load) {
        factors::immediate(lo, MirReg::A)
    } else if load_byte(lo) {
        factors::immediate(load, MirReg::A)
    } else {
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Call {
    owner: RoutineId,
    block: MirBlockId,
    helper: MirRuntimeHelper,
    literal: Option<u8>,
}

fn calls(p: &MirProgram) -> Vec<(Call, usize)> {
    let mut list = vec![];
    for r in &p.routines {
        for b in &r.blocks {
            for (at, op) in b.ops.iter().enumerate() {
                let MirOp::RuntimeHelper { helper, factor, .. } = op else {
                    continue;
                };
                let literal = match helper {
                    MulByte => factors::setup(&b.ops[..at]),
                    MulByteShiftAdd { .. } => factor.map(|f| f.literal),
                    Mul => word_setup(&b.ops[..at]),
                    _ => None,
                };
                list.push((
                    Call {
                        owner: r.id,
                        block: b.id,
                        helper: *helper,
                        literal,
                    },
                    at,
                ));
            }
        }
    }
    list
}

// Local byte delta for the ordinary ZP spill path. Input load and final
// delivery are common. The byte call costs LDX #k + JSR. The general
// call also sets both workspace bytes and the zero high argument.
fn delta(s: &Site, h: MirRuntimeHelper) -> i32 {
    let (p, q) = match s.form {
        Scale::Add { p, q } | Scale::Sub { p, q } => (i32::from(p), i32::from(q)),
        Scale::Shift(_) => unreachable!(),
    };
    let inline = if s.low {
        // Save u, shift, CLC/SEC, ADC/SBC u, trailing shifts.
        if p == 8 { 3 } else { 5 + p + q }
    } else {
        // Upper extraction, low arithmetic, carry into high and lane
        // delivery. Each trailing word step includes both private stores.
        if p == 8 { 15 } else { 25 + 11 * q }
    };
    inline - if h == Mul { 13 } else { 5 }
}

pub(super) struct Proposal {
    pub sites: Vec<Site>,
    pub check: Check,
    remaining: Vec<Call>,
}

impl Proposal {
    pub fn replayed(&self, old: &MirProgram, new: &MirProgram) -> bool {
        old.statics == new.statics
            && calls(new)
                .into_iter()
                .map(|(call, _)| call)
                .eq(self.remaining.iter().cloned())
            && [Mul, MulByte]
                .into_iter()
                .chain(
                    old.runtime_helpers.iter().filter_map(|h| {
                        matches!(h.helper, MulByteShiftAdd { .. }).then_some(h.helper)
                    }),
                )
                .all(|h| {
                    let present = self.remaining.iter().any(|c| c.helper == h);
                    new.runtime_helpers.iter().any(|d| d.helper == h) == present
                        && (!present || runtime_contracts::selected_helper(new, h).is_some())
                })
    }
}

pub(super) fn propose(
    input: &MirProgram,
    p: &MirProgram,
    trace: &Trace,
) -> Result<Proposal, &'static str> {
    let typed = inline_products::discover(input);
    trace.count("inline_byte_product_sites", typed.len());
    if typed.is_empty() {
        return Err("no captured literal");
    }
    let calls = calls(p);
    let mut groups = BTreeMap::<MirRuntimeHelper, Vec<(usize, Site, i32)>>::new();
    let mut liveness = BTreeMap::new();
    for site in typed {
        let mut block = calls.iter().enumerate().filter(|(_, (c, _))| {
            c.owner == site.owner
                && c.block == site.block
                && matches!(c.helper, Mul | MulByte | MulByteShiftAdd { .. })
        });
        if block.clone().count() != site.products {
            continue;
        }
        let Some((i, (c, at))) = block.nth(site.ordinal) else {
            continue;
        };
        if c.literal != Some(site.literal) {
            continue;
        }
        let Some(r) = p.routines.iter().find(|r| r.id == c.owner) else {
            continue;
        };
        let Some(b) = r.blocks.iter().find(|b| b.id == c.block) else {
            continue;
        };
        // A default binding is evidence for both the balanced stack and
        // the A:X result. Never infer the provider from the JSR address.
        let decl = runtime_contracts::selected_helper(p, c.helper).ok_or("binding")?;
        if !matches!(
            (c.helper, &decl.target),
            (
                Mul,
                MirRuntimeHelperTarget::Routine(_) | MirRuntimeHelperTarget::KnownAbsolute(_)
            ) | (
                MulByte | MulByteShiftAdd { .. },
                MirRuntimeHelperTarget::Routine(_)
            )
        ) || decl.effects.stack_depth_delta != Some(0)
            || runtime_contracts::helper_invocation(p, &b.ops[*at]).is_none()
        {
            return Err("invocation");
        }
        let point = MirSite::Op {
            block: c.block,
            op_index: *at,
        };
        let live = match liveness.entry(r.id) {
            std::collections::btree_map::Entry::Vacant(slot) => {
                let cfg = MirCfg::from_routine(r).map_err(|_| "cfg")?;
                slot.insert(MirMachineLiveness::analyze(r, &cfg))
            }
            std::collections::btree_map::Entry::Occupied(slot) => slot.into_mut(),
        };
        if live.flags_dead_after(MirFlagSet::all(), point) != Ok(true)
            || live.register_dead_after(MirReg::Y, point) != Ok(true)
        {
            continue;
        }
        let bytes = delta(&site, c.helper);
        groups.entry(c.helper).or_default().push((i, site, bytes));
    }
    if groups.is_empty() {
        return Err("no matching live call");
    }
    let mut retained = vec![true; calls.len()];
    let mut sites = vec![];
    let mut word = false;
    for (helper, group) in groups {
        let body = match helper {
            MulByte => crate::mir6502::runtime::GENERATED_BYTE_MULTIPLY_BYTES.len() as i32 + 1,
            MulByteShiftAdd { shift } => {
                crate::mir6502::runtime::shift_add_body(shift).len() as i32 + 1
            }
            // No credit for resident code or an uncosted linked dependency.
            _ => 0,
        };
        let all = group.len() == calls.iter().filter(|(c, _)| c.helper == helper).count()
            && group.iter().map(|(_, _, d)| *d).sum::<i32>() < body;
        for (i, s, d) in group {
            trace.event("inline-byte-product-site", || {
                serde_json::json!({
                    "routine":s.owner.0,"block":s.block.0,"occurrence":s.ordinal,
                    "factor":s.literal,"low":s.low,"delta":d,"proposed":d<0||all
                })
            });
            if d < 0 || all {
                word |= helper == Mul;
                retained[i] = false;
                sites.push(s);
            }
        }
    }
    if sites.is_empty() {
        return Err("no estimated saving");
    }
    let remaining = calls
        .into_iter()
        .zip(retained)
        .filter_map(|((c, _), keep)| keep.then_some(c))
        .collect();
    Ok(Proposal {
        sites,
        check: Check::Inline { word },
        remaining,
    })
}
