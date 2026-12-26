// Measurement only. Each run starts with the same post-placement executable.
use super::{
    sequence::{Index, Instruction},
    sharing::End,
    *,
};
use crate::codegen::{AddressingMode as Mode, decode_6502_opcode, format_load_file};
use serde_json::json;
use std::{
    cell::{Cell, RefCell},
    fs,
    path::PathBuf,
};

const MATH: u32 = 1;
const LOGIC: u32 = 2;
const SHIFT: u32 = 4;
const HOMES: u32 = 8;
const RAM: u32 = 16;
const SOURCE: u32 = 32;
const FIXED: u32 = 64;
const INDIRECT: u32 = 128;
const CORE: u32 = MATH | LOGIC | SHIFT | HOMES;
const SCALAR: u32 = CORE | RAM | SOURCE | FIXED | INDIRECT;

const CA: u32 = 256;
const CFG: u32 = 512;
const OTHER: u32 = 1024;
const POINTER: u32 = 2048;
const NEST: u32 = 4096;
const ENTRY: u32 = 8192;
const CALLS: u32 = CA | CFG | OTHER | POINTER | NEST | ENTRY;
const PATH: u32 = 16384;
const BYTE_CALL: u32 = 32768;
const LIMIT_ZP: u32 = 65536;
const PLAIN: u32 = 131072;
const LOW: u32 = 262144;
const PAIRS: u32 = 524288;
const SCRATCH: u32 = FIXED | LIMIT_ZP;
const WORKSPACE: u32 = CORE | SCRATCH;
const SHORTLIST: u32 = WORKSPACE | BYTE_CALL;
const DIRECT: u32 = SCALAR ^ INDIRECT;

thread_local! {
    static MASK:Cell<u32>=Cell::new(0);
    static POOL:RefCell<Vec<(Option<RoutineId>,MirOp)>>=RefCell::new(Vec::new());
    static CALL:RefCell<BTreeMap<Key,(RoutineId,u32)>>=RefCell::new(BTreeMap::new());
    static PLAN:RefCell<sharing::Sharing>=RefCell::new(sharing::Sharing::default());
    static FAILURE:RefCell<String>=RefCell::new(String::new());
    static REASON:Cell<&'static str>=Cell::new("");
}
pub(super) fn failure(s: String) {
    FAILURE.replace(s);
}
pub(super) fn rejected(reason: &'static str) {
    REASON.set(reason);
}
pub(super) fn capture(v: &sharing::Sharing) {
    PLAN.replace(v.clone());
}

fn family(op: &MirOp) -> Option<u32> {
    use MirBinaryOp::*;
    use MirOp::*;
    match op {
        Binary {
            op: Add | Sub,
            width: MirWidth::Byte,
            ..
        }
        | Unary {
            op: MirUnaryOp::Neg,
            width: MirWidth::Byte,
            ..
        }
        | UpdateReg { .. } => Some(MATH),
        Binary {
            op: And | Or | Xor,
            width: MirWidth::Byte,
            ..
        }
        | Unary {
            op: MirUnaryOp::BitNot,
            width: MirWidth::Byte,
            ..
        } => Some(LOGIC),
        Binary {
            op: Lsh | Rsh,
            width: MirWidth::Byte,
            ..
        } => Some(SHIFT),
        LoadIndirect { consumer, .. } if !consumer.uses_scaled_y() => Some(INDIRECT),
        Load {
            src: MirAddr::IndirectIndexedY { .. } | MirAddr::FixedIndirectIndexedY { .. },
            width: MirWidth::Byte,
            ..
        } => Some(INDIRECT),
        _ if scalar(op) => Some(0),
        _ => None,
    }
}
pub(in crate::mir6502) fn potential(op: &MirOp) -> bool {
    family(op).is_some()
}
pub(super) fn later(op: &MirOp) -> bool {
    family(op).is_some_and(|f| f & MASK.get() != 0)
}
pub(super) fn look_through() -> bool {
    MASK.get() & PATH != 0
}

// Retain both the exact typed operation (interned by equality) and the
// physical spelling. A changed operand, different owner or changed relocation
// always fails replay. This intentionally misses deferred operands that slide.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Physical {
    feature: u32,
    id: usize,
    pub bytes: Vec<u8>,
    words: Vec<usize>,
}
impl Physical {
    pub fn accepts(&self, r: RoutineId, op: &MirOp) -> bool {
        POOL.with_borrow(|p| {
            p.get(self.id)
                .is_some_and(|(owner, stored)| owner.is_none_or(|o| o == r) && stored == op)
        })
    }
    pub fn matches(&self, index: &Index<'_>, owner: RoutineId, pc: usize) -> bool {
        if !POOL.with_borrow(|p| p[self.id].0.is_none_or(|id| id == owner)) {
            return false;
        }
        let mut start = 0;
        for &i in &self.words {
            let at = u16::from_le_bytes([self.bytes[i + 1], self.bytes[i + 2]]);
            if !index.plain(pc + start, &self.bytes[start..i])
                || !at
                    .checked_sub(index.image.output.origin)
                    .is_some_and(|o| index.word(pc + i, self.bytes[i], usize::from(o)))
            {
                return false;
            }
            start = i + 3;
        }
        index.plain(pc + start, &self.bytes[start..])
    }
}
pub(super) fn instruction(index: &Index<'_>, key: Key, op: &MirOp) -> Option<Physical> {
    let mask = MASK.get();
    if mask & SCALAR == 0 {
        return None;
    }
    let mut feature = family(op)?;
    if feature == INDIRECT
        && mask & PLAIN != 0
        && !matches!(
            op,
            MirOp::LoadIndirect {
                consumer: MirAddressConsumer::IndirectIndexedY(_),
                ..
            }
        )
    {
        return None;
    }
    let memory = &index.image.memory;
    let effects = crate::mir6502::analysis::effects::classify_op(op);
    let mut owner = if feature == INDIRECT {
        Some(key.0)
    } else {
        None
    };
    for m in effects
        .memory
        .direct_references
        .iter()
        .chain(effects.memory.direct_reads.iter().map(|r| &r.base))
        .chain(effects.memory.direct_writes.iter().map(|r| &r.base))
    {
        let a = memory.address(key.0, m)?;
        if !matches!(m, MirMem::Global { .. } | MirMem::Static { .. }) {
            owner = Some(key.0)
        }
        if memory.ordinary(key.0, m)
            || matches!(m, MirMem::FixedZeroPage(MirFixedZpSlot(0xa0..=0xa3)))
        {
            continue;
        }
        feature |= match (a, m) {
            (
                0..=255,
                MirMem::Param { .. }
                | MirMem::Local { .. }
                | MirMem::ZeroPage(_)
                | MirMem::Spill { .. },
            ) => HOMES,
            (0..=255, MirMem::FixedZeroPage(_)) => {
                if mask & LIMIT_ZP != 0 && !(0xa4..=0xaf).contains(&a)
                    || mask & LOW != 0 && a >= 0xac
                    || mask & PAIRS != 0 && a < 0xac
                {
                    return None;
                }
                FIXED
            }
            (0..=255, MirMem::Global { .. } | MirMem::Absolute(_)) => SOURCE,
            (0x400..=0x7fff, MirMem::Global { .. } | MirMem::Absolute(_)) => RAM,
            _ => return None,
        };
    }
    if feature == 0 || feature & !mask != 0 {
        return None;
    }
    let span = index.image.layout.as_ref()?.sharing.as_ref()?.get(&key)?;
    let bytes = index.image.output.bytes.get(span.clone())?.to_vec();
    let mut words = vec![];
    let mut i = 0;
    while i < bytes.len() {
        let (mn, mode, len) = decode_6502_opcode(bytes[i])?;
        if len == 0 || i + len > bytes.len() {
            return None;
        }
        match (mn, mode) {
            ("LDA", Mode::IndirectIndexedY) if feature & INDIRECT != 0 => {}
            (
                "ADC" | "SBC" | "AND" | "EOR" | "ORA" | "LDA" | "LDX" | "LDY" | "STA" | "STX"
                | "STY",
                Mode::ZeroPage | Mode::Immediate,
            ) => {}
            (
                "ADC" | "SBC" | "AND" | "EOR" | "ORA" | "LDA" | "LDX" | "LDY" | "STA" | "STX"
                | "STY",
                Mode::Absolute,
            ) => {
                if !index.plain(span.start + i, &bytes[i..i + len]) {
                    words.push(i)
                }
            }
            ("ASL" | "LSR" | "ROL" | "ROR", Mode::Accumulator) => {}
            (
                "TAX" | "TAY" | "TXA" | "TYA" | "SEC" | "CLC" | "INX" | "DEX" | "INY" | "DEY",
                Mode::Implied,
            ) => {}
            _ => return None,
        }
        i += len;
    }
    let id = POOL.with_borrow_mut(|p| {
        if let Some(id) = p.iter().position(|(r, v)| *r == owner && v == op) {
            id
        } else {
            p.push((owner, op.clone()));
            p.len() - 1
        }
    });
    let x = Physical {
        feature,
        id,
        bytes,
        words,
    };
    x.matches(index, key.0, span.start).then_some(x)
}

// Independent restrictions on the callee. Do not equate allowing
// arithmetic in the callee with moving that arithmetic to a new helper.
fn need(r: &MirRoutine, normal: bool) -> u32 {
    if r.frame.contains_source_asm
        || r.frame.direct_parameter_abi.is_none()
        || r.direct_result_abi.is_none()
        || r.blocks.is_empty()
    {
        return u32::MAX;
    }
    let mut bits = if normal {
        0
    } else if r.abi == MirRoutineAbi::ActionObservable {
        ENTRY
    } else {
        return u32::MAX;
    };
    if r.blocks.len() > 1 {
        bits |= CFG
    }
    if !r
        .blocks
        .iter()
        .any(|b| matches!(b.terminator, MirTerminator::Return))
    {
        return u32::MAX;
    }
    for b in &r.blocks {
        if !matches!(
            b.terminator,
            MirTerminator::Return | MirTerminator::Jump(_) | MirTerminator::Branch { .. }
        ) {
            return u32::MAX;
        }
        for op in &b.ops {
            use MirOp::*;
            if scalar(op) {
                continue;
            }
            bits |= match op {
                Binary { .. }
                | Unary { .. }
                | UpdateReg { .. }
                | Compare { .. }
                | Extend { .. }
                | Truncate { .. } => CA,
                LoadIndirect { .. }
                | StoreIndirect { .. }
                | CompareIndirectBytes { .. }
                | CompareIndirectWords { .. }
                | MaterializeAddress { .. }
                | MaterializeIndexedAddress { .. }
                | AdvanceAddress { .. }
                | CopyIndirectWord { .. }
                | IndirectByteCompound { .. }
                | BinaryDirectIndexedByte { .. } => POINTER,
                Call {
                    target: MirCallTarget::Routine(_),
                    abi,
                    effects,
                    ..
                } if abi.library.is_none()
                    && !effects.clobbers.sp
                    && !effects.opaque
                    && !effects.may_call_os
                    && effects.stack_depth_delta.is_none_or(|d| d == 0) =>
                {
                    NEST
                }
                MachineBlock { .. }
                | Barrier { .. }
                | RuntimeHelper { .. }
                | SArgsCapture { .. }
                | Call { .. }
                | ReadVolatileByte { .. }
                | WriteVolatileByte { .. } => return u32::MAX,
                _ => OTHER,
            }
        }
    }
    bits
}
pub(super) fn direct(r: &MirRoutine, key: Key, normal: bool) -> bool {
    let n = need(r, normal);
    CALL.with_borrow_mut(|calls| {
        calls.insert(key, (r.id, n));
    });
    n & !MASK.get() == 0
        || (n == CA
            && MASK.get() & BYTE_CALL != 0
            && r.blocks[0].ops.iter().all(|op| {
                scalar(op)
                    || matches!(
                        op,
                        MirOp::Binary {
                            op: MirBinaryOp::Add | MirBinaryOp::Sub,
                            width: MirWidth::Byte,
                            ..
                        }
                    )
            }))
}

const CASES: &[(&str, u32)] = &[
    ("release", 0),
    ("math", MATH),
    ("logic", LOGIC),
    ("shifts", SHIFT),
    ("homes", HOMES),
    ("ram", RAM),
    ("source_zp", SOURCE),
    ("fixed_zp", FIXED),
    ("indirect", INDIRECT),
    ("core", CORE),
    ("zp", SOURCE | HOMES | FIXED),
    ("direct", SCALAR ^ INDIRECT),
    ("scalar", SCALAR),
    ("callee_math", CA),
    ("callee_cfg", CFG),
    ("callee_other", OTHER),
    ("callee_pointer", POINTER),
    ("callee_nested", NEST),
    ("callee_entry", ENTRY),
    ("callee_leaf", CA | CFG | OTHER),
    ("callee_indirect", CA | CFG | OTHER | POINTER),
    ("callee_generated", CALLS ^ ENTRY),
    ("callee", CALLS),
    ("core_callee", CORE | CA | CFG | OTHER),
    ("direct_callee", SCALAR ^ INDIRECT | CALLS),
    ("combined", SCALAR | CALLS),
    ("byte_call", BYTE_CALL),
    ("scratch", SCRATCH),
    ("low_scratch", SCRATCH | LOW),
    ("pairs", SCRATCH | PAIRS),
    ("workspace", WORKSPACE),
    ("simple", MATH | SCRATCH | BYTE_CALL),
    ("shortlist", SHORTLIST),
    ("shortlist_source", SHORTLIST | SOURCE),
    ("budget", DIRECT | BYTE_CALL),
    ("direct_leaf", DIRECT | CA | CFG | OTHER),
    ("plain_indirect", SCALAR | PLAIN),
    ("combined_path", SCALAR | CALLS | PATH),
];
fn key(k: Key) -> [usize; 3] {
    [k.0.0 as usize, k.1.0 as usize, k.2]
}
pub(in crate::mir6502) fn force() {
    MASK.set(0);
    POOL.take();
    if let Ok(name) = std::env::var("OUTLINE_FORCE") {
        MASK.set(CASES.iter().find(|(k, _)| *k == name).unwrap().1);
    }
}
pub(in crate::mir6502) fn measure(
    control: &Executable,
    nir: &crate::nir::NirProgram,
    config: &Mir6502Config,
    runtime: crate::runtime::Runtime,
    dir: PathBuf,
) {
    use crate::mir6502::{FinalImage, finalize_image, finalize_output, loop_layout};
    let trace = Trace::default();
    let origin = control.output.origin;
    let mut log = vec![];
    let name = |id| {
        &control
            .program
            .routines
            .iter()
            .find(|r| r.id == id)
            .unwrap()
            .name
    };
    for &(variant, mask) in CASES {
        MASK.set(mask);
        REASON.set("");
        FAILURE.take();
        CALL.take();
        POOL.take();
        PLAN.take();
        let (image, selected) = select(control.clone(), nir, config, runtime, &trace);
        let reason = if selected.is_some() {
            "accepted"
        } else if REASON.get().is_empty() {
            "none"
        } else {
            REASON.get()
        };
        let result = if config.enable_peepholes && config.enable_loop_layout {
            loop_layout::select(
                image,
                &trace,
                selected.as_ref().map(|s| s.plan.as_ref()),
                |p, t| match &selected {
                    Some(plan) => {
                        finalize_image(nir, p, origin, runtime, t, FinalImage::Outlined(plan))
                    }
                    None => finalize_output(nir, p, origin, runtime, t),
                },
            )
        } else {
            image
        };
        let plan = PLAN.take();
        let mut groups = vec![];
        for (i, g) in plan.groups.iter().enumerate() {
            let form = match g.sequence.end {
                End::Leaf => "leaf",
                End::Call(_) => "call",
                End::Return(_) => "return",
                End::Jump(..) => "jump",
            };
            let features = g.sequence.instructions.iter().fold(0, |bits, op| {
                bits | match op {
                    Instruction::Extra(p) => p.feature,
                    _ => 0,
                }
            });
            let sites: Vec<_> = plan
                .sites
                .iter()
                .filter(|(_, s)| s.group == i)
                .map(|(&k, _)| key(k))
                .collect();
            let first = g.first;
            let block = control
                .program
                .routines
                .iter()
                .find(|r| r.id == first.0)
                .unwrap()
                .blocks
                .iter()
                .find(|b| b.id == first.1)
                .unwrap();
            let ops = &block.ops[first.2..first.2 + g.sequence.ops()];
            groups.push(
                json!({"form":form,"first":name(first.0),"features":features,"sites":sites,
                "ops":g.sequence.ops(),"bytes":g.sequence.width(),"estimate":g.saving,
                "target":if let End::Call(id)=g.sequence.end {name(id).as_str()} else {""},
                "mir":format!("{ops:?}")}),
            );
        }
        let calls: Vec<_> = CALL
            .take()
            .into_iter()
            .map(|(k, (r, n))| json!([key(k), name(k.0), name(r), n]))
            .collect();
        let bytes = format_load_file(&result.output);
        fs::write(dir.join(format!("{variant}.xex")), &bytes).unwrap();
        log.push(
            json!({"variant":variant,"mask":mask,"decision":reason,"failure":FAILURE.take(),
            "closed":closed(control),"windows":plan.windows,"unprofitable":plan.unprofitable,
            "conflicts":plan.conflicts,"groups":groups,"calls":calls,
            "end":result.layout.as_ref().and_then(|l|l.occupied_end),
            "bytes":bytes.len(),"relocations":result.output.relocations.len()}),
        );
    }
    fs::write(dir.join("study.json"), serde_json::to_vec(&log).unwrap()).unwrap();
    MASK.set(0);
}
