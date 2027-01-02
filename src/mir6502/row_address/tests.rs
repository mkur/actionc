use super::*;
use crate::mir6502::{self, Mir6502Config};
use crate::runtime::Runtime;

const PROBES: &str = "
BYTE ARRAY grid(20,40),tiles(8,24)
BYTE col,answer
BYTE FUNC Guard(INT row)
 IF row<0 OR row>=20 THEN RETURN(0) FI
 RETURN(grid(row,col))
BYTE FUNC Open(BYTE row)
 RETURN(grid(row,col))
PROC Neighbors(BYTE row)
 IF row>0 AND row<7 THEN
   answer=tiles(row-1,col)+tiles(row+1,col)
 FI
RETURN
PROC Scan(BYTE row)
 BYTE x
 IF row<20 THEN
   FOR x=0 TO 3 DO answer=grid(row,x) OD
 FI
RETURN
PROC Main()
 answer=Guard(7)+Open(3)
 Neighbors(2)
 Scan(6)
RETURN
";

fn source(text: &str) -> crate::nir::NirProgram {
    let ast = crate::parser::parse(&crate::lexer::tokenize(text).unwrap()).unwrap();
    let model =
        crate::semantic::analyze_with_options(&ast, crate::semantic::SemanticOptions::modern())
            .unwrap();
    crate::nir::optimize_program(&crate::nir::lower_program(
        &crate::semantic::ir::lower_program(&ast, &model),
    ))
    .unwrap()
}
fn program(text: &str, rt: Runtime) -> MirProgram {
    let config = Mir6502Config {
        enable_small_leaf_inlining: false,
        enable_row_address: false,
        ..Mir6502Config::optimized()
    };
    mir6502::materialize_program_with_origin_and_runtime(
        mir6502::lower_program(&source(text)).unwrap(),
        &config,
        0x3000,
        rt,
    )
    .unwrap()
}

#[atari_test::case]
fn discovery_only_counts_word_index_byte_reads() {
    for rt in atari_test::runtimes!(Runtime).into_iter().rev() {
        let p = program(PROBES, rt);
        let sites = p
            .routines
            .iter()
            .flat_map(|r| &r.blocks)
            .flat_map(|b| b.ops.windows(2))
            .filter(|w| candidate(w))
            .count();
        assert_eq!(sites, 5, "{}", mir6502::printer::format_program(&p));
    }
}

#[test]
fn captures_the_descriptor_and_conversion_before_helper_expansion() {
    let p = mir6502::lower_program(&source(PROBES)).unwrap();
    let products: Vec<_> = p
        .routines
        .iter()
        .flat_map(|r| &r.frame.row_reads)
        .filter_map(|s| s.product.as_ref())
        .collect();
    assert_eq!(products.len(), 5, "{products:?}");
    assert_eq!(products.iter().filter(|x| x.stride == 24).count(), 2);
    assert!(products.iter().any(|x| x.width == MirWidth::Word));
    assert!(products.iter().any(|x| x.adjustment == -1));
    let restricted = PROBES.replace("grid(20,40)", "grid(20,40)=$D0FF");
    let p = mir6502::lower_program(&source(&restricted)).unwrap();
    assert_eq!(
        p.routines
            .iter()
            .map(|r| r.frame.row_reads.len())
            .sum::<usize>(),
        2
    );
}

#[test]
fn descriptor_inherits_a_restriction_from_any_writer() {
    for (binding, count) in [("", 1), ("=$D0FF", 0)] {
        let n = source(&format!(
            "BYTE ARRAY view(8,40),other(8,40){binding}
BYTE row,col,out
PROC SetView() view=other RETURN
PROC Main() out=view(row,col) SetView() RETURN"
        ));
        let p = mir6502::lower_program(&n).unwrap();
        assert_eq!(
            p.routines
                .iter()
                .map(|r| r.frame.row_reads.len())
                .sum::<usize>(),
            count
        );
    }
}

#[atari_test::case]
fn selects_a_complete_pair_without_replacing_the_helper() {
    for rt in atari_test::runtimes!(Runtime).into_iter().rev() {
        let old = program(PROBES, rt);
        let config = Mir6502Config {
            enable_row_address: true,
            enable_bounded_rows: false,
            ..Mir6502Config::optimized()
        };
        let t = super::super::trace::Mir6502Trace::default();
        let p = select(LateProgram::new(old.clone(), 0x3000), &config, &t.context()).unwrap();
        let n = p
            .program()
            .routines
            .iter()
            .flat_map(|r| &r.blocks)
            .flat_map(|b| &b.ops)
            .filter(|op| {
                matches!(
                    op,
                    MirOp::LoadIndirect {
                        consumer: MirAddressConsumer::LiveIndirectIndexedY(_),
                        ..
                    }
                )
            })
            .count();
        assert!(
            n > 0,
            "{:#?}\n{}",
            t.events(),
            mir6502::printer::format_program(&old)
        );
        assert_eq!(p.program().runtime_helpers, old.runtime_helpers);
    }
}

#[atari_test::case]
fn rejects_stale_metadata_and_live_output_state() {
    let old = program(PROBES, Runtime::Standalone);
    let config = Mir6502Config {
        enable_row_address: true,
        enable_bounded_rows: false,
        ..Mir6502Config::optimized()
    };
    let t = Trace::disabled();
    let input = LateProgram::new(old.clone(), 0x3000);
    let view = input.view();
    let map = view.measure(&t).unwrap().protected_memory(&[&old], &t);
    let changed = proposal(&old, &map, &config, &t).unwrap();
    assert!(replay(&old, &changed, &map, &config));
    let i = old
        .routines
        .iter()
        .zip(&changed.routines)
        .position(|(r, s)| r != s)
        .unwrap();
    let mut stale = old.clone();
    stale.routines[i].frame.row_reads.clear();
    assert!(!replay(&stale, &changed, &map, &config));
    for consumer in [
        MirOp::Move {
            dst: A,
            src: MirValue::Def(Y),
            width: BYTE,
        },
        MirOp::Binary {
            op: MirBinaryOp::Add,
            dst: A,
            left: MirValue::Def(A),
            right: MirValue::ConstU8(0),
            width: BYTE,
            carry_in: Some(MirCarryIn::FromPrevious),
            carry_out: MirCarryOut::Ignore,
        },
        window::load(A, &MirMem::FixedZeroPage(MirFixedZpSlot(0xac))),
    ] {
        let mut p = old.clone();
        let r = &mut p.routines[i];
        for b in &mut r.blocks {
            if let Some(at) = b.ops.windows(2).position(candidate) {
                b.ops.insert(at + 2, consumer.clone());
            }
        }
        let selected = proposal(&p, &map, &config, &t).unwrap_or(p.clone());
        assert_eq!(selected.routines[i], p.routines[i]);
    }
}

fn scratch_result(p: &MirProgram, helper: MirRuntimeHelper) -> Result<(), &'static str> {
    let input = LateProgram::new(p.clone(), 0x3000);
    let view = input.view();
    let t = Trace::disabled();
    let map = view.measure(&t).unwrap().protected_memory(&[p], &t);
    let obs = scratch_read_aliases(p, &map, &t);
    let reads = RowReads::new(p, &map, &obs);
    let scratch = scratch::Scratch::new(&reads);
    p.routines
        .iter()
        .flat_map(|r| &r.blocks)
        .find_map(|b| {
            let at = b
                .ops
                .iter()
                .position(|op| matches!(op,MirOp::RuntimeHelper{helper:h,..} if *h==helper))?;
            Some(scratch.check(&b.ops[..=at]))
        })
        .unwrap()
}

#[atari_test::case]
fn arithmetic_arguments_need_an_independent_definition() {
    for rt in atari_test::runtimes!(Runtime).into_iter().rev() {
        let p = program(PROBES, rt);
        for h in [MirRuntimeHelper::MulByte, MirRuntimeHelper::Mul] {
            assert_eq!(scratch_result(&p, h), Ok(()));
        }
        let mut unbound = p.clone();
        unbound
            .runtime_helpers
            .iter_mut()
            .find(|h| h.helper == MirRuntimeHelper::Mul)
            .unwrap()
            .binding = None;
        assert!(scratch_result(&unbound, MirRuntimeHelper::Mul).is_err());
        let mut bad = p.clone();
        let b = bad
            .routines
            .iter_mut()
            .flat_map(|r| &mut r.blocks)
            .find(|b| {
                b.ops.iter().any(|op| {
                    matches!(
                        op,
                        MirOp::RuntimeHelper {
                            helper: MirRuntimeHelper::Mul,
                            ..
                        }
                    )
                })
            })
            .unwrap();
        let at = b
            .ops
            .iter()
            .position(|op| {
                matches!(
                    op,
                    MirOp::Store {
                        dst: MirAddr::Direct(MirMem::FixedZeroPage(MirFixedZpSlot(0x84))),
                        ..
                    }
                )
            })
            .unwrap();
        b.ops.remove(at);
        assert!(scratch_result(&bad, MirRuntimeHelper::MulByte).is_err());
        let mut raw = p.clone();
        raw.routines[0].blocks[0]
            .ops
            .insert(0, window::load(A, &MirMem::Absolute(0x84)));
        assert!(scratch_result(&raw, MirRuntimeHelper::MulByte).is_err());
    }
}

fn bounded_config() -> Mir6502Config {
    Mir6502Config {
        enable_row_address: true,
        enable_bounded_rows: true,
        enable_row_tables: false,
        ..Mir6502Config::optimized()
    }
}
fn products(p: &MirProgram, helper: MirRuntimeHelper) -> usize {
    p.routines
        .iter()
        .flat_map(|r| &r.blocks)
        .flat_map(|b| &b.ops)
        .filter(|op| matches!(op,MirOp::RuntimeHelper{helper:h,..} if *h==helper))
        .count()
}

#[atari_test::case]
fn guarded_products_use_the_whole_word_and_leave_open_rows_alone() {
    for rt in atari_test::runtimes!(Runtime).into_iter().rev() {
        let p = program(PROBES, rt);
        let t = super::super::trace::Mir6502Trace::default();
        let out = select(
            LateProgram::new(p.clone(), 0x3000),
            &bounded_config(),
            &t.context(),
        )
        .unwrap();
        let q = out.program();
        assert_eq!(
            products(q, MirRuntimeHelper::Mul),
            0,
            "{}\n{:?}",
            mir6502::printer::format_program(&p),
            t.events()
                .iter()
                .filter(|e| format!("{e:?}").contains("row-address-"))
                .collect::<Vec<_>>()
        );
        assert!(products(q, MirRuntimeHelper::MulByte) > 0);
    }
}

#[atari_test::case]
fn signed_input_needs_both_guards_and_a_supported_factor() {
    for (guard, stride, remaining) in [
        ("row<0 OR row>=20", 24, 0),
        ("row<0 OR row>=20", 32, 0),
        ("row>=20", 40, 1),
        ("row<0 OR row>=70", 40, 1),
    ] {
        let p = program(
            &format!(
                "BYTE ARRAY cells(20,{stride}) BYTE c,x
BYTE FUNC Read(INT row)
 IF {guard} THEN RETURN(0) FI
 RETURN(cells(row,c))
PROC Main() x=Read(7) RETURN"
            ),
            Runtime::Standalone,
        );
        assert_eq!(
            products(&p, MirRuntimeHelper::Mul),
            usize::from(stride != 32)
        );
        let q = select(
            LateProgram::new(p, 0x3000),
            &bounded_config(),
            &Trace::disabled(),
        )
        .unwrap();
        assert_eq!(
            products(q.program(), MirRuntimeHelper::Mul),
            remaining,
            "{guard}, {stride}"
        );
    }
}

fn table_config() -> Mir6502Config {
    Mir6502Config {
        enable_row_tables: true,
        ..bounded_config()
    }
}
fn shared_source(limit: u8) -> String {
    format!(
        "BYTE ARRAY cells(20,40) BYTE c,x
BYTE FUNC First(INT row)
 IF row<0 OR row>=10 THEN RETURN(0) FI
 RETURN(cells(row,c))
BYTE FUNC Second(INT row)
 IF row<0 OR row>={limit} THEN RETURN(0) FI
 RETURN(cells(row,c))
PROC Main() x=First(7)+Second(8) RETURN"
    )
}
#[atari_test::case]
fn shared_prefix_is_relocated_and_rechecked_as_part_of_the_decision() {
    for rt in atari_test::runtimes!(Runtime).into_iter().rev() {
        let p = program(&shared_source(11), rt);
        for origin in [0x3000, 0x41c7] {
            let config = table_config();
            let t = super::super::trace::Mir6502Trace::default();
            let out = select(LateProgram::new(p.clone(), origin), &config, &t.context()).unwrap();
            let q = out.program();
            assert_eq!(
                q.statics.len(),
                p.statics.len() + 1,
                "{:?}",
                t.events()
                    .iter()
                    .filter(|e| format!("{e:?}").contains("row-address-"))
                    .collect::<Vec<_>>()
            );
            let data = &q.statics.last().unwrap().image.bytes;
            assert_eq!(data.len(), 22);
            for n in 0..11 {
                assert_eq!(u16::from_le_bytes([data[n], data[n + 11]]), 40 * n as u16);
            }
            let map = out
                .view()
                .measure(&Trace::disabled())
                .unwrap()
                .protected_memory(&[&p], &Trace::disabled());
            assert!(replay(&p, q, &map, &config));
            let mut aliases = map.source_storage().unwrap().to_vec();
            let id = q.statics.last().unwrap().id;
            let address = aliases
                .iter()
                .find(|o| o.object == mir6502::analysis::record_bases::SourceObject::Static(id))
                .unwrap()
                .address;
            let other = aliases
                .iter_mut()
                .find(|o| o.object != mir6502::analysis::record_bases::SourceObject::Static(id))
                .unwrap();
            other.address = address + 21;
            let mut collision = map.clone();
            collision.protect_source_storage(Some(aliases));
            assert!(!replay(&p, q, &collision, &config));
            let mut corrupted = q.clone();
            corrupted.statics.last_mut().unwrap().image.bytes[15] ^= 1;
            assert!(!replay(&p, &corrupted, &map, &config));
        }
    }
}

#[atari_test::case]
fn an_unprofitable_prefix_cannot_survive_as_unused_data() {
    let p = program(&shared_source(90), Runtime::Standalone);
    let out = select(
        LateProgram::new(p.clone(), 0x3000),
        &table_config(),
        &Trace::disabled(),
    )
    .unwrap();
    assert_eq!(p.statics, out.program().statics);
    assert_eq!(products(out.program(), MirRuntimeHelper::Mul), 1);
}

#[atari_test::case]
fn separate_strides_cannot_subsidize_each_others_tables() {
    let text = shared_source(11)
        .replace("cells(20,40)", "cells(20,40),tiles(20,24)")
        .replacen("RETURN(cells(row,c))", "RETURN(tiles(row,c))", 1);
    let p = program(&text, Runtime::Standalone);
    let out = select(
        LateProgram::new(p.clone(), 0x3000),
        &table_config(),
        &Trace::disabled(),
    )
    .unwrap();
    assert_eq!(p.statics, out.program().statics);
    assert_eq!(products(out.program(), MirRuntimeHelper::Mul), 0);
}
