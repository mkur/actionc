use super::super::{sites::MirRoutineGeneration, word_load_sharing::tests::memory};
use super::*;
use crate::mir6502::Mir6502Config;
use std::sync::OnceLock;

pub(in crate::mir6502) fn input() -> crate::nir::NirProgram {
    let source =
        include_str!("../../../fixtures/runtime/conditional_constants.act").replace("\r\n", "\n");
    let ast = crate::parser::parse(&crate::lexer::tokenize(&source).unwrap()).unwrap();
    let model =
        crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
            .unwrap();
    let nir = crate::nir::optimize_program(&crate::nir::lower_program(
        &crate::semantic::ir::lower_program(&ast, &model),
    ))
    .unwrap();
    nir
}

pub(in crate::mir6502) fn baseline() -> MirProgram {
    static PROGRAM: OnceLock<MirProgram> = OnceLock::new();
    PROGRAM
        .get_or_init(|| {
            let config = Mir6502Config {
                enable_branchless_constant_selection: false,
                ..Mir6502Config::optimized()
            };
            use crate::mir6502::{
                finalize_output, parameter_homes, prepare_program_for_emission, trace::Trace,
            };
            let nir = input();
            let trace = &Trace::disabled();
            let runtime = crate::runtime::Runtime::ActionCart;
            // The retained pair is only available after the home trial resumes.
            let (program, resume) =
                prepare_program_for_emission(&nir, 0x3000, &config, runtime, trace).unwrap();
            let image = finalize_output(&nir, program, 0x3000, runtime, trace).unwrap();
            parameter_homes::select_output(
                &nir,
                image,
                resume.as_ref(),
                &config,
                0x3000,
                runtime,
                trace,
            )
            .0
            .program
        })
        .clone()
}

#[test]
fn all_masked_bytes_and_both_polarities() {
    for shift in 0..8 {
        let mask = 1u8 << shift;
        for first in 0..=255u8 {
            let other = first ^ mask;
            for zset in [true, false] {
                let (zero, nonzero) = if zset { (first, other) } else { (other, first) };
                let op = Selection::choose(mask, zero, nonzero).unwrap();
                for byte in 0..=255u8 {
                    let a = byte & mask;
                    let actual = match op {
                        Selection::Identity => a,
                        Selection::Or(v) => a | v,
                        Selection::Xor(v) => a ^ v,
                    };
                    assert_eq!(actual, if (a == 0) == zset { first } else { other });
                }
            }
        }
    }
    for (m, z, n) in [(0, 0, 0), (3, 0, 3), (1, 4, 4), (1, 4, 6), (1, 0, 3)] {
        assert!(Selection::choose(m, z, n).is_none());
    }
}

fn first(r: &MirRoutine, m: &MirPhysicalMemory) -> Result<Proof, Decline> {
    let s = PostHomeAnalysisSnapshot::new(r, MirRoutineGeneration::initial()).unwrap();
    prove(
        &s,
        r.blocks
            .iter()
            .find(|b| {
                matches!(
                    b.terminator,
                    MirTerminator::Branch {
                        cond: MirCond::FusedCompare { .. },
                        ..
                    }
                )
            })
            .unwrap()
            .id,
        m,
    )
}

#[test]
fn actual_arms_and_inverted_branch_use_the_z_edge() {
    let p = baseline();
    let m = memory(&p);
    let mut count = 0;
    for r in p.routines.iter().filter(|r| possible(r)) {
        let s = PostHomeAnalysisSnapshot::new(r, MirRoutineGeneration::initial()).unwrap();
        for b in r.blocks.iter().filter(|b| candidate(b)) {
            let proof = prove(&s, b.id, &m).unwrap();
            let mut swapped = r.clone();
            let t = &mut swapped.blocks[s.cfg().block_index(b.id).unwrap()].terminator;
            let MirTerminator::Branch {
                cond: MirCond::FusedCompare { flag_test, .. },
                then_edge,
                else_edge,
            } = t
            else {
                unreachable!()
            };
            *flag_test = if *flag_test == MirFlagTest::ZSet {
                MirFlagTest::ZClear
            } else {
                MirFlagTest::ZSet
            };
            std::mem::swap(then_edge, else_edge);
            let fresh =
                PostHomeAnalysisSnapshot::new(&swapped, MirRoutineGeneration::initial()).unwrap();
            assert_eq!(prove(&fresh, b.id, &m), Ok(proof));
            count += 1;
        }
    }
    assert_eq!(count, 5);
}

#[test]
fn rejects_stale_flags_extra_entries_different_stores_and_live_carry() {
    let p = baseline();
    let m = memory(&p);
    let r = p.routines.iter().find(|r| r.name == "Pick").unwrap();
    let valid = first(r, &m).unwrap();
    let s = PostHomeAnalysisSnapshot::new(r, MirRoutineGeneration::initial().next()).unwrap();
    assert!(s.routine().validate_point(valid.compare).is_err());
    let test = s.cfg().block_index(valid.compare.site.block()).unwrap();
    let a = s.cfg().block_index(valid.zero).unwrap();
    let j = s.cfg().block_index(valid.join).unwrap();
    let reject = |change: fn(&mut MirBlock), index| {
        let mut bad = r.clone();
        change(&mut bad.blocks[index]);
        assert!(first(&bad, &m).is_err());
    };
    reject(
        |b| {
            if let MirTerminator::Branch {
                cond: MirCond::FusedCompare { producer, .. },
                ..
            } = &mut b.terminator
            {
                producer.op_index -= 1
            }
        },
        test,
    );
    reject(
        |b| {
            b.ops.pop();
        },
        a,
    );
    reject(|b| b.ops.push(b.ops[1].clone()), a);
    reject(
        |b| {
            if let MirOp::Store { dst, .. } = &mut b.ops[1] {
                *dst = MirAddr::Direct(MirMem::Absolute(0x3001))
            }
        },
        a,
    );
    reject(
        |b| {
            if let MirOp::LoadImm { value, .. } = &mut b.ops[0] {
                *value ^= 2
            }
        },
        a,
    );
    reject(
        |b| {
            b.ops.insert(
                0,
                MirOp::Binary {
                    op: MirBinaryOp::Add,
                    left: MirValue::Def(A),
                    dst: A,
                    right: MirValue::ConstU8(0),
                    width: MirWidth::Byte,
                    carry_in: Some(MirCarryIn::FromPrevious),
                    carry_out: MirCarryOut::Ignore,
                },
            )
        },
        j,
    );
    let mut extra = r.clone();
    let mut block = extra.blocks[a].clone();
    block.id = MirBlockId(500);
    block.terminator = MirTerminator::Jump(MirEdge::plain(valid.zero));
    extra.blocks.push(block);
    assert_eq!(first(&extra, &m), Err(Decline::Edges));
    assert_eq!(
        first(r, &MirPhysicalMemory::default()),
        Err(Decline::Storage)
    );
}

#[test]
fn indirect_store_requires_same_offset_and_both_resident_lanes() {
    let p = baseline();
    let m = memory(&p);
    let r = p.routines.iter().find(|r| r.name == "WriteRows").unwrap();
    let proof = first(r, &m).unwrap();
    let mut changed = r.clone();
    let b = changed
        .blocks
        .iter_mut()
        .find(|b| b.id == proof.zero)
        .unwrap();
    let MirOp::StoreIndirect { offset, .. } = &mut b.ops[1] else {
        unreachable!()
    };
    *offset += 1;
    assert_eq!(first(&changed, &m), Err(Decline::Arms));
    let mut changed = r.clone();
    changed
        .frame
        .fixed_zero_page
        .retain(|lo| u16::from(lo.0) != proof.address + 1);
    assert_eq!(first(&changed, &m), Err(Decline::Storage));
}
