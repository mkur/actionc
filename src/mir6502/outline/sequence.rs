//! Physical evidence for complete MIR operations. Each entry consumes one
//! operation, even when its encoding includes operand and carry preparation.
use super::*;
use crate::codegen::{CodegenRelocation, opcode::*};

pub(in crate::mir6502) type Operations = BTreeMap<Key, Range<usize>>;

pub(in crate::mir6502) fn candidate(r: &MirRoutine) -> bool {
    !r.frame.contains_source_asm && r.blocks.iter().any(|b| b.ops.iter().any(scalar))
}

pub(in crate::mir6502) fn scalar(op: &MirOp) -> bool {
    simple(op) || binary(op).is_some()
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
    Binary(std::sync::Arc<Binary<Instruction>>),
    Repeat(u8, u8),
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

// A byte Binary always defines A. Keep its three parts in execution order.
// The final opcode identifies the operation. Carry-in without preparation
// consumes the caller's C for ADC and SBC. Carry-out remains a typed effect.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Binary<T> {
    load: Option<T>,
    setup: Option<u8>,
    apply: T,
    produces: bool,
}

fn operand(value: &MirValue, imm: u8, zp: u8, abs: u8) -> Option<Shape<'_>> {
    let v = match value {
        MirValue::ConstU8(v) => *v,
        MirValue::ConstU16(v) => u8::try_from(*v).ok()?,
        MirValue::PointerCell(m) => return Some(Shape::Direct(zp, abs, m)),
        _ => return None,
    };
    Some(Shape::Simple(Instruction::Immediate(imm, v)))
}

fn binary(op: &MirOp) -> Option<Binary<Shape<'_>>> {
    use MirBinaryOp::*;
    use MirCarryIn::*;
    use MirDef::Reg;
    use MirReg::*;
    let MirOp::Binary {
        op,
        dst: Reg(A),
        left,
        right,
        width: MirWidth::Byte,
        carry_in,
        carry_out,
    } = op
    else {
        return None;
    };
    let (setup, apply) = match (op, carry_in) {
        (Add, Some(Clear | FromPrevious)) => (
            (*carry_in == Some(Clear)).then_some(CLC),
            operand(right, ADC_IMM, ADC_ZP, ADC_ABS)?,
        ),
        (Sub, Some(Set | FromPrevious)) => (
            (*carry_in == Some(Set)).then_some(SEC),
            operand(right, SBC_IMM, SBC_ZP, SBC_ABS)?,
        ),
        (And, None) => (None, operand(right, AND_IMM, AND_ZP, AND_ABS)?),
        (Lsh | Rsh, None | Some(FromPrevious)) => {
            let code = match (op, carry_in) {
                (Lsh, None) => ASL_A,
                (Lsh, _) => ROL_A,
                (_, None) => LSR_A,
                _ => ROR_A,
            };
            let count = match right {
                MirValue::ConstU8(n) => *n,
                MirValue::ConstU16(n) => u8::try_from(*n).ok()?,
                _ => return None,
            };
            if count == 0 {
                return None;
            }
            (None, Shape::Simple(Instruction::Repeat(code, count)))
        }
        _ => return None,
    };
    let load = match left {
        MirValue::Def(Reg(A)) => None,
        MirValue::Def(Reg(X)) => Some(Shape::Simple(Instruction::Implied(TXA))),
        MirValue::Def(Reg(Y)) => Some(Shape::Simple(Instruction::Implied(TYA))),
        _ => Some(operand(left, LDA_IMM, LDA_ZP, LDA_ABS)?),
    };
    Some(Binary {
        load,
        setup,
        apply,
        produces: *carry_out == MirCarryOut::Produce,
    })
}

// Index the actual operands once. An overlapping fixup invalidates the
// evidence, even when it happens to encode the expected value.
pub(in crate::mir6502) struct Index<'a> {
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
    #[cfg(test)]
    pub fn relative(&self, pc: usize, opcode: u8, target: usize) -> bool {
        let Ok(d) = i8::try_from(target as isize - (pc as isize + 2)) else {
            return false;
        };
        self.image.output.bytes.get(pc..pc + 2) == Some(&[opcode, d as u8])
            && !self.fixups.contains_key(&pc)
            && self.fixups.get(&(pc + 1)).is_some_and(|f| {
                f.kind == CodegenRelocationKind::Relative8
                    && usize::from(f.value_offset) == pc + 1
                    && usize::from(f.target_offset) == target
                    && f.addend == 0
            })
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
    pub(super) fn instruction(&self, key: Key, op: &MirOp) -> Option<Instruction> {
        let r = self.image.layout.as_ref()?.sharing.as_ref()?.get(&key)?;
        let ins = if let Some(simple) = shape(op) {
            self.bind(key.0, simple)?
        } else {
            let b = binary(op)?;
            Instruction::Binary(std::sync::Arc::new(Binary {
                load: match b.load {
                    Some(v) => Some(self.bind(key.0, v)?),
                    None => None,
                },
                setup: b.setup,
                apply: self.bind(key.0, b.apply)?,
                produces: b.produces,
            }))
        };
        (ins.width() == r.len() && self.matches(key.0, &ins, r.start)).then_some(ins)
    }

    fn bind(&self, routine: RoutineId, part: Shape<'_>) -> Option<Instruction> {
        Some(match part {
            Shape::Simple(i) => i,
            Shape::Direct(zp, abs, m) => {
                let mem = &self.image.memory;
                let address = mem.address(routine, m)?;
                let owner = match m {
                    MirMem::FixedZeroPage(MirFixedZpSlot(0xa0..=0xa3)) => None,
                    // Additional argument and pointer lanes retain the owning
                    // routine. Never infer a fixed lane from its address.
                    MirMem::FixedZeroPage(MirFixedZpSlot(0xa4..=0xaf)) => Some(routine),
                    MirMem::Param { .. } | MirMem::Local { .. } if address < 256 => {
                        let slot = self.image.layout.as_ref()?.storage.zp_home(routine, m)?;
                        if u16::from(slot) != address {
                            return None;
                        }
                        Some(routine)
                    }
                    _ if !mem.ordinary(routine, m) => return None,
                    MirMem::Global { .. } | MirMem::Static { .. } => None,
                    _ => Some(routine),
                };
                let code = if address < 256 { zp } else { abs };
                Instruction::Direct(code, owner, m.clone())
            }
        })
    }

    pub(super) fn matches(&self, owner: RoutineId, i: &Instruction, pc: usize) -> bool {
        match i {
            Instruction::Binary(b) => {
                let mut at = pc;
                if let Some(load) = &b.load {
                    if !self.matches(owner, load, at) {
                        return false;
                    }
                    at += load.width();
                }
                if let Some(code) = b.setup {
                    if !self.plain(at, &[code]) {
                        return false;
                    }
                    at += 1;
                }
                self.matches(owner, &b.apply, at)
            }
            Instruction::Repeat(code, n) => {
                (0..usize::from(*n)).all(|at| self.plain(pc + at, &[*code]))
            }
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
        if let Self::Binary(b) = self {
            let Some(current) = binary(op) else {
                return false;
            };
            return b.setup == current.setup
                && b.produces == current.produces
                && b.apply.accepts_part(r, current.apply)
                && match (&b.load, current.load) {
                    (None, None) => true,
                    (Some(ins), Some(load)) => ins.accepts_part(r, load),
                    _ => false,
                };
        }
        shape(op).is_some_and(|s| self.accepts_part(r, s))
    }
    fn accepts_part(&self, r: RoutineId, part: Shape<'_>) -> bool {
        match (self, part) {
            (_, Shape::Simple(i)) => self == &i,
            (Self::Direct(code, owner, m), Shape::Direct(zp, abs, operand)) => {
                (*code == zp || *code == abs) && m == operand && owner.is_none_or(|id| id == r)
            }
            _ => false,
        }
    }

    pub fn width(&self) -> usize {
        match self {
            Self::Binary(b) => {
                b.load.as_ref().map_or(0, Self::width)
                    + usize::from(b.setup.is_some())
                    + b.apply.width()
            }
            Self::Repeat(_, n) => usize::from(*n),
            Self::Implied(_) => 1,
            Self::Immediate(..) => 2,
            Self::Direct(
                LDA_ZP | LDX_ZP | LDY_ZP | STA_ZP | STX_ZP | STY_ZP | ADC_ZP | SBC_ZP | AND_ZP,
                ..,
            ) => 2,
            Self::Direct(..) => 3,
        }
    }
}
