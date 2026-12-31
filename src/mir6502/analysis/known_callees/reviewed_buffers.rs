//! Instantiate a reviewed argument-relative footprint in one caller's state.
use super::*;
use crate::callee6502::{BufferLength, CallFacts, DataRange};
use crate::mir6502::analysis::address_ranges::{AbiByte, CoherentWordRange};
use crate::mir6502::analysis::record_bases::MirPhysicalMemory;
use crate::mir6502::ir::{MirParamLane, MirWidth};
use crate::mir6502::runtime_contracts::buffers::{BufferAccess, BufferExtent, argument_values};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Buffer {
    low: AbiByte,
    high: AbiByte,
    length: BufferLength<AbiByte, [AbiByte; 2]>,
    write: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::mir6502) struct ReviewedBuffers {
    owner: RoutineId,
    buffers: Vec<Buffer>,
    fixed_reads: Vec<DataRange<crate::nir::SymbolId>>,
    fixed_writes: Vec<DataRange<crate::nir::SymbolId>>,
}

impl ReviewedBuffers {
    pub fn from_facts(
        routine: &MirRoutine,
        facts: &CallFacts<crate::nir::SymbolId>,
    ) -> Option<Self> {
        if facts.buffers.is_empty() {
            return None;
        }
        let params = routine.frame.direct_parameter_abi.as_ref()?;
        let lanes =
            crate::mir6502::abi::argument_lanes(crate::mir6502::abi::parameter_bytes(params)?)?;
        let lane = |param: u16, byte: usize, width: u16| {
            let index = usize::from(param.checked_sub(1)?);
            if params.get(index)?.width().bytes() != width {
                return None;
            }
            let start = usize::from(crate::mir6502::abi::parameter_bytes(params.get(..index)?)?);
            Some(match lanes.get(start + byte)? {
                MirParamLane::Reg(reg) => AbiByte::Register(*reg),
                MirParamLane::ZeroPage(slot) => AbiByte::Cell(slot.0),
            })
        };
        let buffers = facts
            .buffers
            .iter()
            .map(|b| {
                Some(Buffer {
                    low: lane(b.pointer, 0, 2)?,
                    high: lane(b.pointer, 1, 2)?,
                    length: b.length.map_parameters(
                        |param| lane(param, 0, 1),
                        |param| Some([lane(param, 0, 2)?, lane(param, 1, 2)?]),
                    )?,
                    write: b.write,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            owner: routine.id,
            buffers,
            fixed_reads: facts.reads.clone()?,
            fixed_writes: facts.writes.clone()?,
        })
    }

    pub fn writes(
        &self,
        registers: [Option<u8>; 3],
        cells: &BTreeMap<u16, u8>,
        memory: &MirPhysicalMemory,
        ranges: &[CoherentWordRange],
    ) -> Option<BTreeSet<u16>> {
        let read = |lane| match lane {
            AbiByte::Register(MirReg::A) => registers[0],
            AbiByte::Register(MirReg::X) => registers[1],
            AbiByte::Register(MirReg::Y) => registers[2],
            AbiByte::Cell(a) => cells.get(&u16::from(a)).copied(),
        };
        let address = |r: &DataRange<crate::nir::SymbolId>, n| match r.global {
            Some(id) => memory.assembly_address(self.owner, &MirMem::Global { id, offset: n }),
            None => Some(n),
        };
        let mut writes = BTreeSet::new();
        let mut scratch = BTreeSet::new();
        for (ranges, write) in [(&self.fixed_reads, false), (&self.fixed_writes, true)] {
            for r in ranges {
                for n in r.start..=r.end {
                    let a = address(r, n)?;
                    if a >= 0x8000 || (write && a >= 0x100 && !memory.contains_write(a, 1)) {
                        return None;
                    }
                    scratch.insert(a);
                    if write {
                        writes.insert(a);
                    }
                }
            }
        }
        // A known span and the separately proven coherent word must agree with
        // all known register/ABI bytes. Never combine unrelated endpoint lanes.
        super::bounded_memory::validate_word_lanes(ranges, &registers, cells)?;
        for b in &self.buffers {
            let count = b.length.upper_bound(read, |[lo, hi]| Some(u16::from_le_bytes([read(lo)?, read(hi)?])));
            if count == 0 {
                continue;
            }
            let (min, max) = match (read(b.low), read(b.high)) {
                (Some(lo), Some(hi)) => {
                    let p = u16::from_le_bytes([lo, hi]);
                    (p, p)
                }
                _ => {
                    let range = ranges.iter().find(|r| r.lo == b.low && r.hi == b.high)?;
                    (range.min, range.max)
                }
            };
            let last = max.checked_add(count - 1)?;
            let size = last.checked_sub(min)?.checked_add(1)?;
            if !ranges.is_empty() {
                if !memory.retention_ram_range(min, u32::from(last) + 1) {
                    return None;
                }
            } else if last >= 0x8000 || (b.write && !memory.contains_write(min, size)) {
                return None;
            }
            if b.write {
                // Overwriting a pointer/count carrier could change later loop addresses.
                if scratch.range(min..=last).next().is_some() || min < 0x400 {
                    return None;
                }
                writes.extend(min..=last);
            }
        }
        Some(writes)
    }
}

pub(super) fn buffer_accesses(
    routine: &MirRoutine,
    facts: &CallFacts<crate::nir::SymbolId>,
) -> Option<Vec<BufferAccess>> {
    let params = routine.frame.direct_parameter_abi.as_ref()?;
    let offset = |n: u16| {
        crate::mir6502::abi::parameter_bytes(params.get(..usize::from(n.checked_sub(1)?))?)
    };
    facts
        .buffers
        .iter()
        .map(|b| {
            Some(BufferAccess {
                pointer_byte: offset(b.pointer)?,
                extent: match b.length {
                    BufferLength::Fixed(bytes) => BufferExtent::Fixed(bytes),
                    BufferLength::WordCount(parameter) => BufferExtent::Count { argument_byte: offset(parameter)? },
                    BufferLength::Count { parameter, zero_means_256 } => BufferExtent::ByteCount {
                        argument_byte: offset(parameter)?, zero_means_256,
                    },
                },
                write: b.write,
            })
        })
        .collect()
}

/// Expanded Action calls split pointer arguments into physical byte lanes.
/// A retained call still supplies the whole pointer operand and its own count.
fn project(
    buffer: &BufferAccess,
    program: &MirProgram,
    call: &MirOp,
    values: Option<(&MirMachineValueAvailability, MirSite)>,
) -> (Option<u16>, u16) {
    let staged = matches!(call, MirOp::Call { args, .. } if args.iter().all(|arg| arg.width == MirWidth::Byte));
    buffer.project(program, call, values.filter(|_| staged))
}

/// A reviewed buffer has no unconditional exit footprint. Instantiate only
/// its write direction here; a dynamic source remains a possible read.
pub(super) fn residence_writes(
    callee: &MirRoutine,
    facts: &CallFacts<crate::nir::SymbolId>,
    call: &MirOp,
) -> Option<MirKnownMemoryWrites> {
    let MirOp::Call { args, .. } = call else {
        return None;
    };
    crate::mir6502::abi::canonical_call_lanes(callee, args).ok()?;
    crate::mir6502::abi::validate_direct_call_result(callee, call).ok()?;
    // A partial review protects only the explicitly forwarded bytes after
    // excluding the actual destinations. Missing callback evidence stays open.
    let opaque_preserves = facts.preserves_outside_buffers.as_ref()
        .filter(|ranges| !ranges.is_empty())
        .map(|ranges| ranges.iter().flat_map(|r| r.start..=r.end).collect());
    let fixed = match facts.writes.as_deref() {
        Some(ranges) => reviewed_bytes(Some(ranges))?,
        None if opaque_preserves.is_some() => Vec::new(),
        None => return None,
    };
    let formals = buffer_accesses(callee, facts)?.iter().filter(|b| b.write)
        .map(|buffer| FormalWrite::from_reviewed(buffer, callee.id)).collect::<Option<BTreeSet<_>>>()?;
    if formals.is_empty() { return Some(MirKnownMemoryWrites::Exact(fixed)); }
    Some(MirKnownMemoryWrites::Pointee {
        fixed,
        numeric: Vec::new(),
        formals,
        ordinary: false,
        caller_dependent: false,
        opaque_preserves,
    })
}

// Numeric pointers passed to a reviewed leaf expose their entire possible
// span. An unknown pointee stays an invocation effect; it does not create a
// literal-address reference to every unrelated routine's private storage.
pub(in crate::mir6502) fn numeric_buffer_observations(
    program: &MirProgram,
) -> Vec<(RoutineId, u16, u16, bool)> {
    let mut observations = Vec::new();
    visit_reviewed_buffers(program, |caller, base, size, write| {
        if let Some(address) = base {
            observations.push((caller, address, size, write));
        }
    });
    observations
}

/// Keep unresolved bases available to callers that need a physical bound.
pub(in crate::mir6502) fn visit_reviewed_buffers(
    program: &MirProgram,
    mut visit: impl FnMut(RoutineId, Option<u16>, u16, bool),
) {
    use crate::mir6502::analysis::sites::MirSite;
    let mut accesses = BTreeMap::new();
    for r in &program.routines {
        if !r
            .frame
            .callee_review
            .as_ref()
            .is_some_and(|review| !review.facts.buffers.is_empty())
        {
            continue;
        }
        let Some(facts) = super::reviewed_contract(program, r) else {
            continue;
        };
        if let Some(buffers) = buffer_accesses(r, facts) {
            accesses.insert(r.id, buffers);
        }
    }
    if accesses.is_empty() {
        return;
    }
    for r in &program.routines {
        let mut values = None;
        for block in &r.blocks {
            for (op_index, call) in block.ops.iter().enumerate() {
                let MirOp::Call {
                    target: MirCallTarget::Routine(id),
                    ..
                } = call
                else {
                    continue;
                };
                let Some(buffers) = accesses.get(id) else {
                    continue;
                };
                let site = MirSite::Op {
                    block: block.id,
                    op_index,
                };
                let values = values
                    .get_or_insert_with(|| argument_values(program, r))
                    .as_ref();
                for b in buffers {
                    let (base, size) = project(b, program, call, values.map(|v| (v, site)));
                    if size != 0 {
                        visit(r.id, base, size, b.write);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_uses_each_calls_destination_and_count_on_normal_return() {
        let source = concat!(
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/fixtures/runtime/bounded_call_pointer_retention.act"
            )),
            "\nBYTE pos=$5A CARD src\n",
            "PROC Restore() CopyBytes(@pos,src,4) RETURN\n",
            "PROC FullPage() CopyBytes($7000,src,0) RETURN\n",
            "PROC Wrap() CopyBytes($FFFF,src,2) RETURN\n",
            "PROC HitsCarrier() CopyBytes($A3,src,1) RETURN\n",
            "PROC Ordinary() CopyBytes(@dstBuf,src,4) RETURN\n",
            "PROC Relay(CARD dst BYTE n) CopyBytes(dst,src,n) RETURN\n",
            "PROC Near() Relay($E2,2) RETURN\n",
            "PROC Carrier() Relay($A3,3) RETURN\n"
        );
        let ast = crate::parser::parse(&crate::lexer::tokenize(source).unwrap()).unwrap();
        let model =
            crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
                .unwrap();
        let nir = crate::nir::lower_program(&crate::semantic::ir::lower_program(&ast, &model));
        let input = crate::mir6502::lower_program(&nir).unwrap();
        let mut p = crate::mir6502::materialize_program(input, &Default::default()).unwrap();
        let id = |name: &str| p.routines.iter().find(|r| r.name == name).unwrap().id;
        let restore = id("Restore");
        let copy = id("CopyBytes");
        let known = MirKnownCalleeSummaries::analyze_for_source_homes(&p, 0);
        for (name, start, size) in [
            ("Restore", 0x5a, 4),
            ("Near", 0xe2, 2),
            ("FullPage", 0x7000, 256),
            ("Wrap", 0xffff, 2),
        ] {
            let writes = known.get(id(name)).unwrap().writes();
            assert!(
                matches!(writes, MirKnownMemoryWrites::Pointee { numeric, .. } if numeric == &[(start, size)]),
                "{name}: {writes:?}"
            );
            // Fixed writes in the leaf and outgoing ZP lanes in the wrapper.
            for slot in 0xa0..=0xa4 {
                assert!(!writes.preserves_fixed_byte(MirFixedZpSlot(slot), known.fixed_storage()));
            }
        }
        let ordinary = known.get(id("Ordinary")).unwrap().writes();
        assert!(ordinary.preserves_private_fixed_byte(MirFixedZpSlot(0xef), known.fixed_storage()));
        assert!(!ordinary.preserves_fixed_byte(MirFixedZpSlot(0xef), known.fixed_storage()));
        for name in ["CopyBytes", "HitsCarrier", "Carrier"] {
            assert_eq!(
                known.get(id(name)).unwrap().writes(),
                &MirKnownMemoryWrites::Unknown,
                "{name}"
            );
        }
        assert_eq!(
            MirKnownCalleeSummaries::analyze_for_rewriting(&p)
                .get(restore)
                .unwrap()
                .writes(),
            &MirKnownMemoryWrites::Unknown
        );
        p.routines
            .iter_mut()
            .find(|r| r.id == copy)
            .unwrap()
            .frame
            .callee_review
            .as_mut()
            .unwrap()
            .fingerprint ^= 1;
        assert_eq!(
            MirKnownCalleeSummaries::analyze_for_source_homes(&p, 0)
                .get(restore)
                .unwrap()
                .writes(),
            &MirKnownMemoryWrites::Unknown
        );
    }
}
