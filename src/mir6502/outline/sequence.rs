//! Evidence for whole, single-instruction MIR operations. A selected opcode
//! determines all register and flag effects; the operand retains object identity.
use super::*;
use crate::codegen::{CodegenRelocation, opcode::*};

pub(in crate::mir6502) type Operations = BTreeMap<Key, Range<usize>>;

pub(in crate::mir6502) fn candidate(r: &MirRoutine) -> bool {
    !r.frame.contains_source_asm && r.blocks.iter().any(|b| b.ops.iter().any(scalar))
}

pub(in crate::mir6502) fn scalar(op: &MirOp) -> bool {
    simple(op)
}

pub(super) fn simple(op: &MirOp) -> bool {
    shape(op).is_some()
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Instruction {
    Implied(u8),
    Immediate(u8, u8),
    // Only unbiased relocatable absolute bytes or exact zero-page slots.
    Direct(u8, Option<RoutineId>, MirMem),
}

enum Shape<'a> {
    Simple(Instruction),
    Direct(u8, u8, &'a MirMem),
}

fn shape(op: &MirOp) -> Option<Shape<'_>> {
    use MirDef::Reg;
    use MirReg::*;
    use MirValue::Def;
    use MirWidth::Byte;
    use Shape::*;
    let imm = |r: MirReg, v| {
        Simple(Instruction::Immediate(
            match r {
                A => LDA_IMM,
                X => LDX_IMM,
                Y => LDY_IMM,
            },
            v,
        ))
    };
    Some(match op {
        MirOp::LoadImm {
            dst: Reg(r),
            value,
            width: Byte,
        } => imm(*r, *value as u8),
        MirOp::Move {
            dst: Reg(r),
            src: MirValue::ConstU8(v),
            width: Byte,
        } => imm(*r, *v),
        MirOp::Move {
            dst: Reg(r),
            src: MirValue::ConstU16(v),
            width: Byte,
        } => imm(*r, u8::try_from(*v).ok()?),
        MirOp::Move {
            dst: Reg(to),
            src: Def(Reg(from)),
            width: Byte,
        } => Simple(Instruction::Implied(match (from, to) {
            (A, X) => TAX,
            (A, Y) => TAY,
            (X, A) => TXA,
            (Y, A) => TYA,
            _ => return None,
        })),
        MirOp::Load {
            dst: Reg(r),
            src: MirAddr::Direct(m),
            width: Byte,
        } => match r {
            A => Direct(LDA_ZP, LDA_ABS, m),
            X => Direct(LDX_ZP, LDX_ABS, m),
            Y => Direct(LDY_ZP, LDY_ABS, m),
        },
        MirOp::Store {
            dst: MirAddr::Direct(m),
            src: Def(Reg(r)),
            width: Byte,
        } => match r {
            A => Direct(STA_ZP, STA_ABS, m),
            X => Direct(STX_ZP, STX_ABS, m),
            Y => Direct(STY_ZP, STY_ABS, m),
        },
        _ => return None,
    })
}

// Index the actual operands once. An overlapping fixup invalidates the
// evidence, even when it happens to encode the expected value.
pub(super) struct Index<'a> {
    pub image: &'a Executable,
    fixups: BTreeMap<usize, CodegenRelocation>,
    targets: BTreeMap<usize, usize>,
    pub(super) returning: std::cell::OnceCell<BTreeSet<RoutineId>>,
}
impl<'a> Index<'a> {
    pub fn new(image: &'a Executable) -> Option<Self> {
        let mut fixups = BTreeMap::new();
        let mut targets = BTreeMap::new();
        for f in &image.output.relocations {
            let at = usize::from(f.value_offset);
            for i in at..at + usize::from(f.kind.width()) {
                if fixups.insert(i, *f).is_some() {
                    return None;
                }
            }
            let target = usize::from(f.target_offset);
            *targets.entry(target).or_default() += 1;
            if f.addend != 0
                && let Some(t) = target.checked_add_signed(f.addend as isize)
            {
                *targets.entry(t).or_default() += 1;
            }
        }
        Some(Self {
            image,
            fixups,
            targets,
            returning: Default::default(),
        })
    }
    pub fn incoming(&self, pc: usize) -> usize {
        self.targets.get(&pc).copied().unwrap_or_default()
    }

    pub fn interior(&self, range: Range<usize>) -> bool {
        range.is_empty()
            || self
                .targets
                .range(range.start + 1..range.end)
                .next()
                .is_some()
    }
    pub fn plain(&self, start: usize, bytes: &[u8]) -> bool {
        let range = start..start + bytes.len();
        self.image.output.bytes.get(range.clone()) == Some(bytes)
            && self.fixups.range(range).next().is_none()
    }
    pub fn word(&self, pc: usize, opcode: u8, target: usize) -> bool {
        let out = &self.image.output;
        let Some(address) = u16::try_from(target)
            .ok()
            .and_then(|offset| out.origin.checked_add(offset))
        else {
            return false;
        };
        let [lo, hi] = address.to_le_bytes();
        out.bytes.get(pc..pc + 3) == Some(&[opcode, lo, hi])
            && !self.fixups.contains_key(&pc)
            && self.fixups.get(&(pc + 1)).is_some_and(|f| {
                f.kind == CodegenRelocationKind::Word16
                    && usize::from(f.value_offset) == pc + 1
                    && usize::from(f.target_offset) == target
                    && f.addend == 0
            })
    }
    pub fn instruction(&self, key: Key, op: &MirOp) -> Option<Instruction> {
        let r = self.image.layout.as_ref()?.sharing.as_ref()?.get(&key)?;
        let ins = match shape(op)? {
            Shape::Simple(i) => i,
            Shape::Direct(zp, abs, m) => {
                let mem = &self.image.memory;
                let owner = match m {
                    MirMem::FixedZeroPage(MirFixedZpSlot(0xa0..=0xa3)) => None,
                    // Additional argument and pointer lanes retain the owning
                    // routine. Never infer a fixed lane from its address.
                    MirMem::FixedZeroPage(MirFixedZpSlot(0xa4..=0xaf)) => Some(key.0),
                    _ if !mem.ordinary(key.0, m) => return None,
                    MirMem::Global { .. } | MirMem::Static { .. } => None,
                    _ => Some(key.0),
                };
                let code = if mem.address(key.0, m)? < 256 {
                    zp
                } else {
                    abs
                };
                Instruction::Direct(code, owner, m.clone())
            }
        };
        (ins.width() == r.len() && self.matches(key.0, &ins, r.start)).then_some(ins)
    }
    pub fn matches(&self, owner: RoutineId, i: &Instruction, pc: usize) -> bool {
        match i {
            Instruction::Implied(op) => self.plain(pc, &[*op]),
            Instruction::Immediate(op, v) => self.plain(pc, &[*op, *v]),
            Instruction::Direct(op, r, m) => {
                if r.is_some_and(|r| r != owner) {
                    return false;
                }
                let Some(a) = self.image.memory.address(owner, m) else {
                    return false;
                };
                if i.width() == 2 {
                    a < 256 && self.plain(pc, &[*op, a as u8])
                } else {
                    a.checked_sub(self.image.output.origin)
                        .is_some_and(|off| self.word(pc, *op, usize::from(off)))
                }
            }
        }
    }
}
impl Instruction {
    pub fn accepts(&self, r: RoutineId, op: &MirOp) -> bool {
        match (self, shape(op)) {
            (_, Some(Shape::Simple(i))) => self == &i,
            (Self::Direct(code, owner, m), Some(Shape::Direct(zp, abs, operand))) => {
                (*code == zp || *code == abs) && m == operand && owner.is_none_or(|id| id == r)
            }
            _ => false,
        }
    }

    pub fn width(&self) -> usize {
        match self {
            Self::Implied(_) => 1,
            Self::Immediate(..) => 2,
            Self::Direct(LDA_ZP | LDX_ZP | LDY_ZP | STA_ZP | STX_ZP | STY_ZP, ..) => 2,
            Self::Direct(..) => 3,
        }
    }
}
