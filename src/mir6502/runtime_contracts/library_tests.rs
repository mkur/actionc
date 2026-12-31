mod error_vector;

use super::*;
use super::library::{graphics_cio_boundary, reviewed_cio_transfer};
use crate::mir6502::analysis::known_callees::{MirAcyclicEntryAnalysis, MirCalleeEntryStage, MirKnownCalleeSummaries, MirKnownMemoryReads, MirKnownMemoryWrites};
use std::sync::atomic::{AtomicUsize, Ordering};
static NEXT: AtomicUsize = AtomicUsize::new(0);

fn checked_nir(source: &str) -> crate::nir::NirProgram {
    let path = std::env::temp_dir().join(format!("actionc-contract-{}-{}.act", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    std::fs::write(&path, source).unwrap();
    let loaded = crate::includes::load_compilation(&path, &crate::includes::ModuleLoadOptions::default()).unwrap();
    std::fs::remove_file(path).unwrap();
    let model = crate::semantic::analyze_compilation_with_options(&loaded, crate::semantic::SemanticOptions::modern()).unwrap();
    crate::nir::optimize_program(&crate::nir::lower_program(&crate::semantic::ir::lower_compilation(&loaded, &model))).unwrap()
}

fn program(source: &str, runtime: crate::runtime::Runtime) -> MirProgram {
    crate::mir6502::materialize_program_with_origin_and_runtime(crate::mir6502::lower_program(&checked_nir(source)).unwrap(),
        &crate::mir6502::Mir6502Config { enable_small_leaf_inlining: false, ..crate::mir6502::Mir6502Config::optimized() }, 0x3000, runtime).unwrap()
}

#[test]
fn memory_reviews_separate_result_widths_and_guard_store_footprints() {
    use super::library::{library_invocation_at, reviewed_memory_routine};
    use crate::callee6502::sys_memory::MemoryRoutine::{Peek, PeekC, Poke, PokeC};
    use crate::mir6502::analysis::sites::MirSite;
    use crate::runtime::Runtime;
    let source = "CARD value=$622 BYTE lowResult=$620
        PROC Main()
          lowResult=Peek($D202) value=PeekC($FFFF) lowResult=Peek($D4FF)
          Poke($0610,$34) PokeC($0611,$BEEF)
          PokeC($00A0,$6FDF) PokeC($00A1,$7342) PokeC($3005,$1234)
        RETURN";
    let slot = |byte| MirMem::FixedZeroPage(MirFixedZpSlot(byte));
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let p = program(source, runtime);
        let mut reviews = Vec::new();
        for routine in &p.routines {
            for block in &routine.blocks {
                for (op_index, call) in block.ops.iter().enumerate() {
                    let Some(kind) = reviewed_memory_routine(&p, call) else { continue; };
                    let site = MirSite::Op { block: block.id, op_index };
                    reviews.push((kind, library_invocation_at(&p, routine, site, call, Some(0x3000))));
                }
            }
        }
        assert_eq!(reviews.iter().map(|(kind, _)| *kind).collect::<Vec<_>>(),
            [Peek, PeekC, Peek, Poke, PokeC, PokeC, PokeC, PokeC], "{runtime:?}");
        assert_eq!(reviews[0].1.as_ref().unwrap().definitions, [slot(0xa0)]);
        assert_eq!(reviews[1].1.as_ref().unwrap().definitions, [slot(0xa0), slot(0xa1)]);
        assert_eq!(reviews[0].1.as_ref().unwrap().writes, (0xa0..=0xa3).map(slot).collect::<Vec<_>>());
        assert!(reviews[2].1.is_none());
        assert_eq!(reviews[3].1.as_ref().unwrap().writes, [slot(0xa0), slot(0xa1), MirMem::Absolute(0x0610)]);
        assert_eq!(reviews[4].1.as_ref().unwrap().writes, [
            slot(0xa0), slot(0xa1), MirMem::Absolute(0x0611), MirMem::Absolute(0x0612),
        ]);
        assert!(reviews[5..].iter().all(|(_, review)| review.is_none()), "{runtime:?}");
    }
    let reads = Peek.facts::<()>(Some(0xffff), None).reads.unwrap();
    assert_eq!(reads.iter().map(|range| (range.start, range.end)).collect::<Vec<_>>(),
        [(0xa2, 0xa3), (0xffff, 0xffff), (0, 0)]);
    assert_eq!(PokeC.numeric_observations(0xa0, Some(0xdf)), [(0xa0, 1), (0xe0, 1)]);
    assert_eq!(PokeC.numeric_observations(0xa1, Some(0x42)), [(0xa1, 1), (0x42a2, 1)]);
}

#[test]
fn fixed_memory_argument_admits_a_live_home_while_a_numeric_cursor_stays_conservative() {
    let config = crate::mir6502::Mir6502Config::optimized();
    for runtime in [crate::runtime::Runtime::ActionCart, crate::runtime::Runtime::Standalone] {
        for (destination, resident) in [("$0610", true), ("destination", false)] {
            let source = format!(
                "BYTE FUNC Across(BYTE keep CARD destination)
                 Poke({destination},7) keep==+1 RETURN(keep)
                 PROC Main() BYTE out=$600 out=Across(13,$0610) RETURN"
            );
            let output = crate::mir6502::generate_output_with_config_and_runtime(
                &checked_nir(&source), 0x3000, &config, runtime,
            ).unwrap();
            let home = output.map.storage_symbols.iter().find(|symbol| symbol.name == "keep"
                && symbol.scope == crate::codegen::CodegenSymbolScope::Routine("Across".into())).unwrap();
            assert_eq!(home.address < 256, resident, "{runtime:?} {destination} {home:?}");
        }
    }
}

#[test]
fn string_slice_reviews_cover_both_entries_and_guard_their_buffer_writes() {
    use super::library::{library_invocation_at, reviewed_string_routine};
    use crate::callee6502::sys_strings::StringRoutine::{SAssign, SCopyS};
    use crate::mir6502::analysis::sites::MirSite;
    use crate::runtime::Runtime;

    let source = "BYTE bound=$620
        PROC Main()
          SCopyS($0610,$0630,2,4) SAssign($0610,$0630,2,4)
          SCopyS($0610,$0630,0,255) SAssign($0610,$0630,4,2)
          SCopyS($0610,$0630,2,bound) SAssign($00A0,$0630,2,4)
          SCopyS($0610,$D4FF,1,1) SAssign($3005,$0630,2,4)
        RETURN";
    let slot = |byte| MirMem::FixedZeroPage(MirFixedZpSlot(byte));
    let fixed_copy_writes: Vec<_> = (0xa0..=0xa5).map(slot).collect();
    let fixed_assign_writes: Vec<_> = [0xa0, 0xa1, 0xa2, 0xa4, 0xa5, 0xa6].into_iter().map(slot).collect();
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let p = program(source, runtime);
        let mut reviews = Vec::new();
        for routine in &p.routines {
            for block in &routine.blocks {
                for (op_index, call) in block.ops.iter().enumerate() {
                    let Some(kind) = reviewed_string_routine(&p, call) else { continue; };
                    let site = MirSite::Op { block: block.id, op_index };
                    reviews.push((kind, library_invocation_at(&p, routine, site, call, Some(0x3000))));
                }
            }
        }
        assert_eq!(reviews.iter().map(|(kind, _)| *kind).collect::<Vec<_>>(),
            [SCopyS, SAssign, SCopyS, SAssign, SCopyS, SAssign, SCopyS, SAssign], "{runtime:?}");
        let writes = |index: usize| &reviews[index].1.as_ref().unwrap().writes;
        assert_eq!(*writes(0), [fixed_copy_writes.clone(), (0x0610..=0x0613).map(MirMem::Absolute).collect()].concat());
        assert_eq!(*writes(1), [fixed_assign_writes.clone(), [0x0610, 0x0612, 0x0613, 0x0614].into_iter().map(MirMem::Absolute).collect()].concat());
        assert_eq!(*writes(2), [fixed_copy_writes.clone(), vec![MirMem::Absolute(0x0610)]].concat());
        assert_eq!(*writes(3), fixed_assign_writes);
        assert!(reviews[4..].iter().all(|(_, review)| review.is_none()), "{runtime:?}");
    }
}

#[test]
fn bounded_string_writes_admit_a_live_home_and_unknown_bounds_stay_conservative() {
    let config = crate::mir6502::Mir6502Config::optimized();
    for runtime in [crate::runtime::Runtime::ActionCart, crate::runtime::Runtime::Standalone] {
        for routine in ["SCopyS", "SAssign"] {
            for (last, resident) in [("4", true), ("bound", false)] {
                let source = format!(
                    "BYTE bound=$620
                     BYTE FUNC Across(BYTE keep)
                     {routine}($0610,$0630,2,{last}) keep==+1 RETURN(keep)
                     PROC Main() BYTE out=$600 out=Across(13) RETURN"
                );
                let output = crate::mir6502::generate_output_with_config_and_runtime(
                    &checked_nir(&source), 0x3000, &config, runtime,
                ).unwrap();
                let home = output.map.storage_symbols.iter().find(|symbol| symbol.name == "keep"
                    && symbol.scope == crate::codegen::CodegenSymbolScope::Routine("Across".into())).unwrap();
                assert_eq!(home.address < 256, resident, "{runtime:?} {routine} {last} {home:?}");
            }
        }
    }
}

#[test]
fn decimal_reviews_keep_the_public_width_and_guard_formatter_destinations() {
    use super::library::{library_invocation_at, reviewed_decimal_routine};
    use crate::callee6502::sys_decimal::DecimalRoutine::*;
    use crate::mir6502::analysis::sites::MirSite;
    use crate::runtime::Runtime;

    let source = "BYTE parsedByte=$600 CARD parsedCard=$601 INT parsedInt=$603
        PROC Main()
          parsedByte=ValB($0610) parsedCard=ValC($0610) parsedInt=ValI($FFFF)
          parsedInt=ValI($D4FF)
          StrB(parsedByte,$610) StrC(parsedCard,$620) StrI(parsedInt,$630)
          StrB(parsedByte,$A2) StrC(parsedCard,$552) StrI(parsedInt,$580)
          StrI(parsedInt,$3000)
        RETURN";
    let slot = |byte| MirMem::FixedZeroPage(MirFixedZpSlot(byte));
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let p = program(source, runtime);
        let mut reviews = Vec::new();
        for routine in &p.routines {
            for block in &routine.blocks {
                for (op_index, call) in block.ops.iter().enumerate() {
                    if let Some(kind) = reviewed_decimal_routine(&p, call) {
                        let site = MirSite::Op { block: block.id, op_index };
                        reviews.push((kind, library_invocation_at(&p, routine, site, call, Some(0x3000))));
                    }
                }
            }
        }
        assert_eq!(reviews.iter().map(|(kind, _)| *kind).collect::<Vec<_>>(),
            [ValB, ValC, ValI, ValI, StrB, StrC, StrI, StrB, StrC, StrI, StrI], "{runtime:?}");
        for (index, (_, contract)) in reviews[..3].iter().enumerate() {
            let contract = contract.as_ref().unwrap();
            assert_eq!(contract.definitions, (0xa0..=if index == 0 { 0xa0 } else { 0xa1 }).map(slot).collect::<Vec<_>>());
            assert_eq!(contract.writes, (0xa0..=0xa5).map(slot)
                .chain((0x0100..=0x01ff).map(MirMem::Absolute)).collect::<Vec<_>>());
        }
        assert!(reviews[3].1.is_none());
        assert!(reviews[7..].iter().all(|(_, contract)| contract.is_none()));
        for (kind, _) in &reviews[4..] {
            assert_eq!(kind.fpp_services(), Some([0xd9aa, 0xd8e6]));
        }
        for ((kind, contract), destination) in reviews[4..7].iter().zip([0x0610, 0x0620, 0x0630]) {
            let write_set = &contract.as_ref().unwrap().writes;
            let destination_writes: Vec<_> = write_set.iter().filter_map(|memory| match memory {
                MirMem::Absolute(address) if (0x0610..=0x063f).contains(address) => Some(*address),
                _ => None,
            }).collect();
            assert_eq!(destination_writes, (destination..destination + kind.buffer_bytes()).collect::<Vec<_>>());
            assert!(write_set.contains(&slot(0xd4)));
            assert!(write_set.contains(&MirMem::Absolute(0x05ff)));
        }
        if runtime == Runtime::Standalone {
            let only_signed = program("PROC Main() StrI(42,$0610) RETURN", runtime);
            let (routine, site, call) = only_signed.routines.iter().flat_map(|routine| {
                routine.blocks.iter().flat_map(move |block| block.ops.iter().enumerate()
                    .map(move |(op_index, op)| (routine, MirSite::Op { block: block.id, op_index }, op)))
            }).find(|(_, _, op)| reviewed_decimal_routine(&only_signed, op) == Some(StrI)).unwrap();
            assert!(library_invocation_at(&only_signed, routine, site, call, Some(0x3000)).is_some());
            let mut stale = only_signed.clone();
            stale.routines.iter_mut().find(|r| r.name.ends_with("::StrC")).unwrap().blocks.clear();
            assert!(reviewed_decimal_routine(&stale, call).is_none());
        }
    }
    let reads = ValI.facts::<()>(Some(0xffff), None).reads.unwrap();
    assert_eq!(reads.iter().map(|range| (range.start, range.end)).collect::<Vec<_>>(),
        [(0xa0, 0xa5), (0x0100, 0x01ff), (0xffff, 0xffff), (0, 254)]);
}

#[test]
fn numeric_parse_keeps_a_live_home_and_the_linked_aliases_share_one_entry() {
    use crate::runtime::Runtime;
    let config = crate::mir6502::Mir6502Config::optimized();
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        for parser in ["ValB", "ValC", "ValI"] {
            for (argument, resident) in [("$0610", true), ("$D4FF", false), ("cursor", false)] {
                let source = format!(
                    "CARD cursor=$620 BYTE parsed=$622
                     BYTE FUNC Across(BYTE keep)
                     parsed={parser}({argument}) keep==+1 RETURN(keep)
                     PROC Main() BYTE out=$600 out=Across(13) RETURN"
                );
                let output = crate::mir6502::generate_output_with_config_and_runtime(
                    &checked_nir(&source), 0x3000, &config, runtime,
                ).unwrap();
                let home = output.map.storage_symbols.iter().find(|symbol| symbol.name == "keep"
                    && symbol.scope == crate::codegen::CodegenSymbolScope::Routine("Across".into())).unwrap();
                assert_eq!(home.address < 256, resident, "{runtime:?} {parser} {argument} {home:?}");
                if runtime == Runtime::Standalone {
                    let entry = |name| output.routine_addresses.iter()
                        .find(|routine| routine.name.rsplit("::").next() == Some(name)).unwrap().address;
                    assert_eq!(entry(parser), entry("ValI"));
                    if parser == "ValB" {
                        // ValC is reached as a fallthrough even when it isn't a public root.
                        assert_eq!(entry("ValC"), entry("ValI"));
                    }
                }
            }
        }
    }
}

#[test]
fn numeric_formatting_keeps_a_live_home_only_for_an_ordinary_destination() {
    use crate::runtime::Runtime;
    let config = crate::mir6502::Mir6502Config::optimized();
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        for formatter in ["StrB", "StrC"] {
            for (destination, resident) in [("$0610", true), ("$0580", false), ("cursor", false)] {
                let source = format!(
                    "CARD cursor=$620
                     BYTE FUNC Across(BYTE keep)
                     {formatter}(42,{destination}) keep==+1 RETURN(keep)
                     PROC Main() BYTE out=$600 out=Across(13) RETURN"
                );
                let output = crate::mir6502::generate_output_with_config_and_runtime(
                    &checked_nir(&source), 0x3000, &config, runtime,
                ).unwrap();
                let home = output.map.storage_symbols.iter().find(|symbol| symbol.name == "keep"
                    && symbol.scope == crate::codegen::CodegenSymbolScope::Routine("Across".into())).unwrap();
                assert_eq!(home.address < 256, resident, "{runtime:?} {formatter} {destination} {home:?}");
                if resident {
                    assert!(home.address < 0xd4, "{runtime:?} {formatter} {destination} {home:?}");
                }
            }
        }
    }
}

#[test]
fn wide_formatting_composes_the_selected_helpers_and_bounds_the_destination() {
    use super::library::{library_invocation_at, reviewed_native_decimal};
    use crate::mir6502::analysis::sites::MirSite;
    use crate::runtime::Runtime;

    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        for (name, bytes) in [("StrLC", 11), ("StrLI", 12)] {
            let source = format!("MODULE APP USE SYS
                PROC Main() SYS.{name}(42,$0610) SYS.{name}(42,$00A4) RETURN ENDMODULE");
            let p = program(&source, runtime);
            let main = p.routines.iter().find(|r| r.abi == MirRoutineAbi::ProgramEntry).unwrap();
            let calls: Vec<_> = main.blocks.iter().flat_map(|block| block.ops.iter().enumerate()
                .map(move |(op_index, op)| (MirSite::Op { block: block.id, op_index }, op)))
                .filter(|(_, op)| reviewed_native_decimal(op)).collect();
            assert_eq!(calls.len(), 2, "{runtime:?} {name}");
            let (site, call) = calls[0];
            let review = library_invocation_at(&p, main, site, call, Some(0x3000))
                .unwrap_or_else(|| panic!("missing wide formatter review for {name} on {runtime:?}"));
            let destination: Vec<_> = review.writes.iter().filter_map(|mem| match mem {
                MirMem::Absolute(address) if (0x0610..=0x0630).contains(address) => Some(*address),
                _ => None,
            }).collect();
            assert_eq!(destination, (0x0610..0x0610 + bytes).collect::<Vec<_>>());
            assert!(review.writes.contains(&MirMem::FixedZeroPage(MirFixedZpSlot(0xc4))));
            assert!(review.definitions.is_empty());
            assert!(library_invocation_at(&p, main, calls[1].0, calls[1].1, Some(0x3000)).is_none());

            let mut changed = p.clone();
            changed.runtime_helpers.iter_mut().find(|helper| helper.helper == MirRuntimeHelper::UDiv32)
                .unwrap().binding = None;
            assert!(library_invocation_at(&changed, main, site, call, Some(0x3000)).is_none());
        }
    }
}

#[test]
fn wide_formatting_keeps_a_live_caller_home_for_a_proven_destination() {
    use crate::runtime::Runtime;
    let config = crate::mir6502::Mir6502Config::optimized();
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        for name in ["StrLC", "StrLI"] {
            for (destination, resident) in [("$0610", true), ("text", true), ("cursor", false)] {
                let source = format!("MODULE APP USE SYS
                    BYTE ARRAY text(12)=$610 CARD cursor=$620 BYTE out=$630
                    BYTE FUNC Across(BYTE keep)
                    SYS.{name}(42,{destination}) keep==+1 RETURN(keep)
                    PROC Main() out=Across(13) RETURN ENDMODULE");
                let output = crate::mir6502::generate_output_with_config_and_runtime(
                    &checked_nir(&source), 0x3000, &config, runtime,
                ).unwrap();
                let home = output.map.storage_symbols.iter().find(|symbol| {
                    let name = symbol.name.to_ascii_uppercase();
                    name == "KEEP" || name.contains("_KEEP_")
                }).unwrap_or_else(|| panic!("missing keep home for {runtime:?} {name}: {:?}", output.map.storage_symbols));
                assert_eq!(home.address < 256, resident, "{runtime:?} {name} {destination} {home:?}");
            }
        }
    }
}

#[test]
fn wide_parsing_defines_four_result_bytes_with_bounded_reads_and_current_faults() {
    use super::library::{library_invocation_at, native_decimal_buffers, reviewed_native_decimal};
    use crate::mir6502::analysis::sites::MirSite;
    use crate::runtime::Runtime;

    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        for name in ["ValLC", "ValLI"] {
            let source = format!("MODULE APP USE SYS LONGCARD result=$0600
                PROC Main() result=SYS.{name}($0610) result=SYS.{name}($D4FF) RETURN ENDMODULE");
            let p = program(&source, runtime);
            let main = p.routines.iter().find(|r| r.abi == MirRoutineAbi::ProgramEntry).unwrap();
            let calls: Vec<_> = main.blocks.iter().flat_map(|block| block.ops.iter().enumerate()
                .map(move |(op_index, op)| (MirSite::Op { block: block.id, op_index }, op)))
                .filter(|(_, op)| reviewed_native_decimal(op)).collect();
            assert_eq!(calls.len(), 2, "{runtime:?} {name}");
            let (site, call) = calls[0];
            let review = library_invocation_at(&p, main, site, call, Some(0x3000))
                .unwrap_or_else(|| panic!("missing wide parser review for {name} on {runtime:?}"));
            let values = super::buffers::argument_values(&p, main).unwrap();
            assert_eq!(native_decimal_buffers(&p, main, call, Some((&values, site))), [(0x0610, 256, false)]);
            let result: Vec<_> = (0xa0..=0xa3).map(|slot| MirMem::FixedZeroPage(MirFixedZpSlot(slot))).collect();
            assert_eq!(review.definitions, result);
            assert!(result.iter().all(|byte| review.writes.contains(byte)));
            assert!(review.writes.iter().all(|byte| !matches!(byte, MirMem::Absolute(address) if (0x0610..=0x070f).contains(address))));
            assert!(library_invocation_at(&p, main, calls[1].0, calls[1].1, Some(0x3000)).is_none());

            let mut changed = p.clone();
            let error = changed.routines.iter().find(|r| r.name.ends_with("LongError")).unwrap();
            let MirOp::MachineBlock { id, .. } = &error.blocks[0].ops[0] else { unreachable!(); };
            changed.machine_blocks.iter_mut().find(|block| block.id == *id).unwrap().items.clear();
            assert!(library_invocation_at(&changed, main, site, call, Some(0x3000)).is_none());
        }
    }
}

#[test]
fn real_io_contracts_observe_the_caller_buffer_with_open_return_effects() {
    use super::library::{library_invocation_at, native_decimal_buffers, native_decimal_observations};
    use crate::callee6502::sys_review::SysReview;
    use crate::mir6502::analysis::sites::MirSite;
    use crate::runtime::Runtime;

    let source = "MODULE APP USE SYS REAL number=$0610, input=$0630
        PROC Main()
          SYS.PrintR(@number) SYS.PrintRDE(3,@number)
          SYS.InputR(@input) SYS.InputRD(3,@input)
        RETURN ENDMODULE";
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let p = program(source, runtime);
        let main = p.routines.iter().find(|r| r.abi == MirRoutineAbi::ProgramEntry).unwrap();
        let mut buffers = Vec::new();
        let values = super::buffers::argument_values(&p, main).unwrap();
        for block in &main.blocks {
            for (op_index, call) in block.ops.iter().enumerate() {
                let MirOp::Call { abi, .. } = call else { continue; };
                if !matches!(
                    abi.library.as_ref().and_then(|binding| binding.sys_review),
                    Some(SysReview::NativeNumericIo(_))
                ) {
                    continue;
                }
                let site = MirSite::Op { block: block.id, op_index };
                let staged = Some((&values, site));
                let observed = native_decimal_buffers(&p, main, call, staged);
                assert_eq!(observed.len(), 1, "{runtime:?} {site:?}");
                assert_eq!(native_decimal_observations(&p, main, call, staged, None), [(observed[0].0, 6)]);
                assert!(library_invocation_at(&p, main, site, call, Some(0x3000)).is_none());
                buffers.extend(observed);
            }
        }
        assert_eq!(buffers, [
            (0x0610, 6, false), (0x0610, 6, false), (0x0630, 6, true), (0x0630, 6, true),
        ], "{runtime:?}");
    }
}

#[test]
fn valr_reviews_both_buffers_with_the_selected_afp_entry() {
    use super::library::{library_invocation_at, native_decimal_buffers, reviewed_native_decimal};
    use crate::mir6502::analysis::sites::MirSite;
    use crate::runtime::Runtime;

    let source = "MODULE APP USE SYS
        BYTE ARRAY text(256)=$0700 REAL number=$0601 CARD cursor=$0620
        PROC Main()
          SYS.ValR(text,@number) SYS.ValR($D4FF,@number)
          SYS.ValR(text,$00D4) SYS.ValR(cursor,@number) SYS.ValR(text,cursor)
        RETURN ENDMODULE";
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let p = program(source, runtime);
        let main = p.routines.iter().find(|routine| routine.abi == MirRoutineAbi::ProgramEntry).unwrap();
        let calls: Vec<_> = main.blocks.iter().flat_map(|block| block.ops.iter().enumerate()
            .map(move |(op_index, op)| (MirSite::Op { block: block.id, op_index }, op)))
            .filter(|(_, op)| reviewed_native_decimal(op)).collect();
        assert_eq!(calls.len(), 5, "{runtime:?}");
        let (site, call) = calls[0];
        let values = super::buffers::argument_values(&p, main).unwrap();
        assert_eq!(native_decimal_buffers(&p, main, call, Some((&values, site))),
            [(0x0700, 256, false), (0x0601, 6, true)]);
        let review = library_invocation_at(&p, main, site, call, Some(0x3000))
            .unwrap_or_else(|| panic!("missing ValR review on {runtime:?}"));
        assert!(review.definitions.is_empty());
        let result_writes: Vec<_> = review.writes.iter().filter_map(|mem| match mem {
            MirMem::Absolute(address) if (0x0600..=0x07ff).contains(address) => Some(*address),
            _ => None,
        }).collect();
        assert_eq!(result_writes, (0x0601..=0x0606).collect::<Vec<_>>());
        assert!(review.writes.contains(&MirMem::FixedZeroPage(MirFixedZpSlot(0xd4))));
        assert!(review.writes.contains(&MirMem::Absolute(0x05ff)));
        assert!(calls[1..].iter().all(|(site, call)|
            library_invocation_at(&p, main, *site, call, Some(0x3000)).is_none()));

        let mut stale = p.clone();
        let afp_address = stale.routines.iter_mut().find(|routine| routine.name.ends_with("::SysValR")).unwrap()
            .blocks.iter_mut().flat_map(|block| &mut block.ops).find_map(|op| match op {
                MirOp::Call { target: MirCallTarget::Runtime { address: Some(address), .. }
                    | MirCallTarget::Builtin { address: Some(address), .. }, .. } => Some(address),
                _ => None,
            }).unwrap();
        assert_eq!(*afp_address, 0xd800);
        *afp_address = 0xd8e6;
        assert!(library_invocation_at(&stale, main, site, call, Some(0x3000)).is_none());
    }
}

#[test]
fn strr_requires_current_fasc_and_a_normalized_source_with_proven_buffers() {
    use super::library::{library_invocation_at, native_decimal_buffers, native_decimal_observations, reviewed_native_decimal};
    use crate::mir6502::analysis::sites::MirSite;
    use crate::runtime::Runtime;

    let source = "MODULE APP USE SYS
        REAL number=$0601 BYTE ARRAY text(17)=$0700 CARD cursor=$0620
        PROC Main()
          number=-1.234567891E+33 SYS.StrR(@number,text)
          SYS.StrR(@number,text)
          number=1.25 SYS.StrR(@number,cursor)
          number=1.25 SYS.StrR(cursor,text)
          number=1.25 SYS.StrR(@number,$2FF0)
          number=1.25 SYS.StrR(@number,$00D4)
        RETURN ENDMODULE";
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let p = program(source, runtime);
        let main = p.routines.iter().find(|r| r.abi == MirRoutineAbi::ProgramEntry).unwrap();
        let calls: Vec<_> = main.blocks.iter().flat_map(|block| block.ops.iter().enumerate()
            .map(move |(op_index, op)| (MirSite::Op { block: block.id, op_index }, op)))
            .filter(|(_, op)| reviewed_native_decimal(op)).collect();
        assert_eq!(calls.len(), 6, "{runtime:?}");
        let (site, op) = calls[0];
        let values = super::buffers::argument_values(&p, main).unwrap();
        assert_eq!(native_decimal_buffers(&p, main, op, Some((&values, site))),
            [(0x0601, 6, false), (0x0700, 17, true)]);
        let summary = library_invocation_at(&p, main, site, op, Some(0x3000)).expect("StrR literal");
        let dest: Vec<_> = summary.writes.iter().filter_map(|mem| match mem {
            MirMem::Absolute(a) if (0x600..0x800).contains(a) => Some(*a),
            _ => None,
        }).collect();
        assert_eq!(dest, (0x700..=0x710).collect::<Vec<_>>());
        assert!(summary.writes.contains(&MirMem::FixedZeroPage(MirFixedZpSlot(0xd4))));
        assert!(summary.writes.contains(&MirMem::Absolute(0x05ff)));
        assert!(summary.definitions.is_empty());
        for &(site, op) in &calls[1..] {
            assert!(library_invocation_at(&p, main, site, op, Some(0x3000)).is_none(), "{runtime:?} {site:?}");
        }

        let mut changed = p.clone();
        let entry = changed.routines.iter_mut().find(|r| r.name.ends_with("::SysStrR")).unwrap()
            .blocks.iter_mut().flat_map(|b| &mut b.ops).find_map(|op| match op {
                MirOp::Call { target: MirCallTarget::Runtime { address: Some(a), .. }
                    | MirCallTarget::Builtin { address: Some(a), .. }, .. } => Some(a),
                _ => None,
            }).unwrap();
        assert_eq!(*entry, 0xd8e6);
        *entry = 0xd800;
        assert!(library_invocation_at(&changed, main, site, op, Some(0x3000)).is_none());

        let mut overwritten = main.clone();
        let MirSite::Op { block, op_index } = site else { unreachable!() };
        overwritten.blocks.iter_mut().find(|b| b.id == block).unwrap().ops.insert(op_index,
            MirOp::Store { dst: MirAddr::Direct(MirMem::Absolute(0x0602)), src: MirValue::ConstU8(0), width: MirWidth::Byte });
        let later_site = MirSite::Op { block, op_index: op_index + 1 };
        assert!(library_invocation_at(&p, &overwritten, later_site, op, Some(0x3000)).is_none());

        // OS-B FASC can return without a terminator for this non-normalized mantissa.
        let mut malformed = p.clone();
        let literal = malformed.statics.iter_mut().find(|s| s.image.bytes == [0x50, 0x12, 0x34, 0x56, 0x78, 0x91]).unwrap();
        literal.image.bytes.copy_from_slice(&[0x3f, 0, 0, 0, 0, 0]);
        assert!(library_invocation_at(&malformed, main, site, op, Some(0x3000)).is_none());
        assert_eq!(native_decimal_observations(&malformed, main, op, Some((&values, site)), None),
            [(0, u16::MAX), (u16::MAX, 1)]);
    }
}

#[test]
fn valr_keeps_a_live_byte_in_zero_page_for_proven_buffers() {
    use crate::runtime::Runtime;
    let config = crate::mir6502::Mir6502Config::optimized();
    let source = "MODULE APP USE SYS
        BYTE ARRAY text(256)=$0700 REAL number=$0601 BYTE out=$0608
        BYTE FUNC Across(BYTE keep)
          SYS.ValR(text,@number) keep==+1 RETURN(keep)
        PROC Main() out=Across(13) RETURN ENDMODULE";
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let output = crate::mir6502::generate_output_with_config_and_runtime(
            &checked_nir(source), 0x3000, &config, runtime,
        ).unwrap();
        let home = output.map.storage_symbols.iter().find(|symbol| {
            let name = symbol.name.to_ascii_uppercase();
            name == "KEEP" || name.contains("_KEEP_")
        }).unwrap();
        assert!(home.address < 0xd4, "{runtime:?} {home:?}");
    }
}

#[test]
fn the_second_peek_read_protects_an_observed_zero_page_byte() {
    let config = crate::mir6502::Mir6502Config::optimized();
    for runtime in [crate::runtime::Runtime::ActionCart, crate::runtime::Runtime::Standalone] {
        let home = |address| {
            let source = format!(
                "BYTE observed=$620
                 BYTE FUNC Across(BYTE keep)
                 observed=Peek(${address:04X}) keep==+1 RETURN(keep)
                 PROC Main() BYTE out=$600 out=Across(13) RETURN"
            );
            let output = crate::mir6502::generate_output_with_config_and_runtime(
                &checked_nir(&source), 0x3000, &config, runtime,
            ).unwrap();
            output.map.storage_symbols.iter().find(|symbol| symbol.name == "keep"
                && symbol.scope == crate::codegen::CodegenSymbolScope::Routine("Across".into())).unwrap().address
        };
        let preferred = home(0x0610u16);
        assert!(preferred < 256, "{runtime:?} ${preferred:04X}");
        assert_ne!(home(preferred - 1), preferred, "{runtime:?}");
    }
}

#[test]
fn sound_voice_proof_is_rechecked_after_argument_setup() {
    let config = crate::mir6502::Mir6502Config::optimized();
    for runtime in [crate::runtime::Runtime::ActionCart, crate::runtime::Runtime::Standalone] {
        for (voice, resident) in [("1", true), ("voice", false), ("4", false)] {
            let source = format!(
                "BYTE FUNC Across(BYTE keep,voice)
                 Sound({voice},10,4,7) keep==+1 RETURN(keep)
                 PROC Main() BYTE out=$600 out=Across(13,2) RETURN"
            );
            let output = crate::mir6502::generate_output_with_config_and_runtime(
                &checked_nir(&source), 0x3000, &config, runtime,
            ).unwrap();
            let home = output.map.storage_symbols.iter().find(|symbol| symbol.name == "keep"
                && symbol.scope == crate::codegen::CodegenSymbolScope::Routine("Across".into())).unwrap();
            assert_eq!(home.address < 256, resident, "{runtime:?} {voice} {home:?}");
        }
    }
}

#[test]
fn reviewed_hardware_calls_define_results_and_check_guarded_operands() {
    use crate::callee6502::{sys_hardware::HardwareRoutine::*, sys_review::SysReview::Hardware};
    use crate::mir6502::analysis::sites::MirSite;
    use super::library::library_invocation_at;
    let source = "BYTE ARRAY observed(6)=$600
    PROC Main()
        observed(0)=Paddle(2) observed(1)=PTrig(1) observed(2)=Stick(3) observed(3)=STrig(2)
        observed(4)=Rand(0) observed(5)=Rand(10) Sound(2,3,4,5) SndRst()
        Sound(4,3,4,5) observed(1)=PTrig(200)
    RETURN";
    let slot = |value| MirMem::FixedZeroPage(MirFixedZpSlot(value));
    for runtime in [crate::runtime::Runtime::ActionCart, crate::runtime::Runtime::Standalone] {
        let p = program(source, runtime);
        let mut witnessed = Vec::new();
        for routine in &p.routines {
            let Some(values) = buffers::argument_values(&p, routine) else { continue; };
            for block in &routine.blocks {
                for (op_index, call) in block.ops.iter().enumerate() {
                    let MirOp::Call { abi, .. } = call else { continue; };
                    let Some(Hardware(hardware)) = abi.library.as_ref().and_then(|b| b.sys_review) else { continue; };
                    let site = MirSite::Op { block: block.id, op_index };
                    let reviewed = library_invocation_at(&p, routine, site, call, None).map(|invocation| {
                        let writes = invocation.normal_writes(&p, call, Some((&values, site)));
                        (invocation.definitions, writes)
                    });
                    witnessed.push((hardware, reviewed));
                }
            }
        }
        let result = Some((vec![slot(0xa0)], MirKnownMemoryWrites::Exact(vec![slot(0xa0)])));
        for hardware in [Paddle, PTrig, Stick, STrig] {
            assert!(witnessed.contains(&(hardware, result.clone())), "{runtime:?} {witnessed:?}");
        }
        assert!(witnessed.contains(&(Rand, result)));
        assert!(witnessed.iter().any(|(hw, footprint)| *hw == Rand && matches!(footprint,
            Some((_, MirKnownMemoryWrites::Exact(writes))) if writes.contains(&slot(0x84)))));
        assert!(witnessed.contains(&(Sound, Some((vec![], MirKnownMemoryWrites::Exact(vec![
            slot(0xa2), MirMem::Absolute(0xd204), MirMem::Absolute(0xd205),
        ]))))), "{runtime:?} {witnessed:?}");
        assert!(witnessed.contains(&(Sound, None)) && witnessed.contains(&(PTrig, None)));
        assert!(witnessed.iter().any(|(hw, footprint)| *hw == SndRst && matches!(footprint,
            Some((_, MirKnownMemoryWrites::Exact(writes))) if writes.contains(&MirMem::Absolute(0xd20f)))));
    }
}

#[test]
fn cio_character_reviews_match_both_providers_and_keep_dispatch_open() {
    use crate::callee6502::sys_cio::{CioCommand::Fixed, CioRoutine};
    let source = "BYTE character=$600 PROC Main()
                  PutD(0,'X) character=GetD(0) RETURN";
    for runtime in [crate::runtime::Runtime::ActionCart, crate::runtime::Runtime::Standalone] {
        let p = program(source, runtime);
        let calls = p.routines.iter().flat_map(|r| &r.blocks).flat_map(|b| &b.ops)
            .filter_map(|call| Some((call, reviewed_cio_transfer(&p, call)?))).collect::<Vec<_>>();
        assert_eq!(calls.len(), 2, "{runtime:?}");
        assert_eq!(calls[0].1, CioRoutine::PutD.transfer(runtime));
        assert_eq!(calls[1].1, CioRoutine::GetD.transfer(runtime));
        assert_eq!(calls[0].1.command, Fixed(0x0b));
        assert_eq!(calls[1].1.successful_result, [0xa0]);
        assert!(calls.iter().all(|(call, _)| library_invocation(&p, call).is_none()));
        if runtime == crate::runtime::Runtime::Standalone {
            let mut changed = p.clone();
            let ccio = changed.routines.iter_mut().find(|r| r.name.ends_with("::CCIO")).unwrap();
            ccio.blocks.clear();
            assert!(calls.iter().all(|(call, _)| reviewed_cio_transfer(&changed, call).is_none()));
        }
    }
}

#[test]
fn cio_character_output_reviews_capture_the_channel_and_source_byte() {
    use crate::callee6502::sys_cio::{CioBuffer, CioCharacter, CioCommand, CioDevice};
    use crate::runtime::Runtime;

    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        for (source, device, character) in [
            ("Put('Q)", CioDevice::Current, CioCharacter::Argument(0)),
            ("PutE()", CioDevice::Current, CioCharacter::Fixed(0x9b)),
            ("PutDE(2)", CioDevice::Argument(0), CioCharacter::Fixed(0x9b)),
            ("PutD(2,'Q)", CioDevice::Argument(0), CioCharacter::Argument(1)),
        ] {
            let p = program(&format!("PROC Main() {source} RETURN"), runtime);
            let (call, transfer) = p.routines.iter().flat_map(|r| &r.blocks).flat_map(|b| &b.ops)
                .find_map(|call| Some((call, reviewed_cio_transfer(&p, call)?)))
                .unwrap_or_else(|| panic!("missing review for {source} on {runtime:?}"));
            assert_eq!(transfer.device, device);
            assert_eq!(transfer.command, CioCommand::Fixed(0x0b));
            assert_eq!(transfer.buffer, CioBuffer::Character(character));
            assert!(library_invocation(&p, call).is_none());
            if runtime == Runtime::Standalone {
                let mut changed = p.clone();
                changed.routines.iter_mut().find(|r| r.name.ends_with("::PutD1")).unwrap().blocks.clear();
                assert!(reviewed_cio_transfer(&changed, call).is_none());
            }
        }
    }
}

#[test]
fn cio_string_output_reviews_distinguish_byte_and_record_dispatch() {
    use crate::callee6502::sys_cio::{CioBuffer, CioCommand, CioDevice};
    use crate::runtime::Runtime;

    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        for (source, device, argument, command, end_on_zero, helper) in [
            ("Print($0610)", CioDevice::Current, 0, 0x0b, None, "::Output"),
            ("PrintD(2,$0610)", CioDevice::Argument(0), 1, 0x0b, None, "::Output"),
            ("PrintE($0610)", CioDevice::Current, 0, 0x09, Some(0x9b), "::Prt"),
            ("PrintDE(2,$0610)", CioDevice::Argument(0), 1, 0x09, Some(0x9b), "::Prt"),
        ] {
            let p = program(&format!("PROC Main() {source} RETURN"), runtime);
            let (call, transfer) = p.routines.iter().flat_map(|r| &r.blocks).flat_map(|b| &b.ops)
                .find_map(|call| Some((call, reviewed_cio_transfer(&p, call)?)))
                .unwrap_or_else(|| panic!("missing review for {source} on {runtime:?}"));
            assert_eq!(transfer.device, device);
            assert_eq!(transfer.command, CioCommand::Fixed(command));
            assert_eq!(transfer.buffer, CioBuffer::StringOutput { argument, end_on_zero });
            assert!(library_invocation(&p, call).is_none());
            if runtime == Runtime::Standalone {
                let mut changed = p.clone();
                changed.routines.iter_mut().find(|r| r.name.ends_with(helper)).unwrap().blocks.clear();
                assert!(reviewed_cio_transfer(&changed, call).is_none());
            }
        }
    }
}

#[test]
fn cio_open_and_close_bind_the_selected_filename_and_command_paths() {
    use crate::callee6502::sys_cio::{CioBuffer, CioCommand::Fixed, FilenameBuffer};
    use crate::runtime::Runtime;
    let source = "PROC Main() Open(1,\"D:TEST\",4,0) Close(1) RETURN";
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let p = program(source, runtime);
        let calls = p.routines.iter().flat_map(|r| &r.blocks).flat_map(|b| &b.ops)
            .filter_map(|call| Some((call, reviewed_cio_transfer(&p, call)?))).collect::<Vec<_>>();
        assert_eq!(calls.len(), 2, "{runtime:?}");
        assert_eq!(calls[0].1.command, Fixed(3));
        assert_eq!(calls[1].1.command, Fixed(12));
        let destination = match runtime {
            Runtime::ActionCart => FilenameBuffer::PointerCell(0x009b),
            Runtime::Standalone => FilenameBuffer::Fixed(0x0500),
        };
        assert_eq!(calls[0].1.buffer, CioBuffer::FilenameCopy { argument: 1, destination });
        assert!(calls.iter().all(|(call, _)| library_invocation(&p, call).is_none()));
        let mut open_workspace = BTreeSet::from([0xa1, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6]);
        if runtime == Runtime::ActionCart { open_workspace.extend([0x9b, 0x9c]); }
        assert_eq!(super::library::cio_entry_workspace(&p, calls[0].0), Some(open_workspace));
        let close = calls[1].0;
        assert_eq!(super::library::cio_entry_workspace(&p, close), Some(BTreeSet::from([0xa3, 0xa5, 0xa6])));
        let mut invalid = close.clone();
        let MirOp::Call { abi, args, .. } = &mut invalid else { unreachable!() };
        args[0].home = MirArgHome::Reg(MirReg::X);
        abi.params[0] = args[0].home.clone();
        assert!(super::library::cio_entry_workspace(&p, &invalid).is_none());
        if runtime == Runtime::Standalone {
            let mut changed = p.clone();
            let xiostr = changed.routines.iter_mut().find(|r| r.name.ends_with("::XIOstr")).unwrap();
            xiostr.blocks.clear();
            assert!(calls.iter().all(|(call, _)| reviewed_cio_transfer(&changed, call).is_none()));
            assert!(super::library::cio_entry_workspace(&changed, close).is_none());
        }
    }
    let shadow = program("PROC Close(BYTE channel) RETURN PROC Main() Close(7) RETURN", Runtime::ActionCart);
    assert!(shadow.routines.iter().flat_map(|r| &r.blocks).flat_map(|b| &b.ops)
        .all(|op| super::library::cio_entry_workspace(&shadow, op).is_none()));
}

#[test]
fn cio_home_entries_account_for_numeric_buffers_and_both_result_lanes() {
    use super::library::{cio_entry_workspace, cio_buffer_observations};
    use crate::mir6502::analysis::sites::MirSite;
    use crate::runtime::Runtime;
    let source = "MODULE APP USE SYS CARD answer=$0620 PROC Main()
        SYS.InputMD(3,$00E8,2) SYS.Note(3,$0630,$0640)
        SYS.XIO(3,0,37,1,2,$0700) answer=SYS.InputC()
        SYS.PrintH(27) SYS.PrintF(\"%S\",$0840) RETURN ENDMODULE";
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let p = program(source, runtime);
        let main = p.routines.iter().find(|r| r.abi == MirRoutineAbi::ProgramEntry).unwrap();
        let values = buffers::argument_values(&p, main).unwrap();
        let mut seen = Vec::new();
        for block in &main.blocks {
            for (op_index, op) in block.ops.iter().enumerate() {
                let MirOp::Call { abi, .. } = op else { continue };
                let name = &abi.library.as_ref().unwrap().interface.name;
                let workspace = cio_entry_workspace(&p, op).unwrap_or_else(|| panic!("{runtime:?} {name}"));
                let site = MirSite::Op { block: block.id, op_index };
                let mut observations = Vec::new();
                let state = Some((&values, site));
                let fixed = cio_buffer_observations(&p, op, state, |offset, bytes, _| {
                    observations.extend(buffers::argument_word(&p, op, offset, state).map(|a| (a, bytes)));
                });
                observations.extend(fixed);
                match name.as_str() {
                    "SYS.InputMD" => assert_eq!(observations, [(0xe8, 3)]),
                    "SYS.Note" => assert_eq!(observations, [(0x630, 2), (0x640, 1)]),
                    "SYS.XIO" => {
                        assert!((0xa3..=0xa6).all(|b| workspace.contains(&b)));
                        assert_eq!(observations, [(0x700, 256)]);
                    }
                    "SYS.InputC" => {
                        assert!(workspace.contains(&0xa0) && workspace.contains(&0xa1));
                        assert_eq!(observations, [(0x0550, 256)]);
                        let mut bad = op.clone();
                        let MirOp::Call { abi, .. } = &mut bad else { unreachable!() };
                        abi.result = Some(MirResultHome::ReturnSlot { offset: 1 });
                        assert!(cio_entry_workspace(&p, &bad).is_none());
                    }
                    "SYS.PrintH" => assert!(observations.is_empty()),
                    "SYS.PrintF" => {
                        assert!((0xa3..=0xaf).all(|b| workspace.contains(&b)));
                        assert!(observations.contains(&(0x840, 256)));
                        if runtime == Runtime::Standalone {
                            let mut stale = p.clone();
                            stale.routines.iter_mut().find(|r| r.name.ends_with("::PF2")).unwrap().blocks.clear();
                            assert!(cio_entry_workspace(&stale, op).is_none());
                        }
                    }
                    _ => panic!("unexpected {name}"),
                }
                assert!(library_invocation(&p, op).is_none());
                seen.push(name.as_str());
            }
        }
        assert_eq!(seen, ["SYS.InputMD","SYS.Note","SYS.XIO","SYS.InputC","SYS.PrintH","SYS.PrintF"]);
    }
}

#[test]
fn forwarded_cio_buffer_addresses_protect_the_caller_home() {
    use crate::mir6502::analysis::known_callees::native_numeric_observations;
    for runtime in [crate::runtime::Runtime::ActionCart, crate::runtime::Runtime::Standalone] {
        for (address, expected) in [("$00E7", (0xe7, 2)), ("$00A3", (0, u16::MAX)), ("$D4FF", (0, u16::MAX))] {
            let source = format!("MODULE APP USE SYS
                PROC ReadInto(STRING buffer) SYS.InputMD(7,buffer,1) RETURN
                PROC Main() ReadInto({address}) RETURN ENDMODULE");
            let expanded = program(&source, runtime);
            let ranges = native_numeric_observations(&expanded);
            assert!(ranges.contains(&expected), "{runtime:?} {address} {ranges:?}");
        }
        for print in ["PrintD", "PrintDE"] {
            let source = format!("MODULE APP USE SYS
                PROC Send(STRING buffer) SYS.{print}(3,buffer) RETURN
                PROC Main() Send($00E7) RETURN ENDMODULE");
            let ranges = native_numeric_observations(&program(&source, runtime));
            assert!(ranges.contains(&(0xe7, 256)), "{runtime:?} {print} {ranges:?}");
        }
    }
}

#[test]
fn cio_record_input_reviews_bind_all_entry_wrappers_and_keep_dispatch_open() {
    use crate::callee6502::sys_cio::{CioBuffer, CioCommand, CioDevice, InputDestination, InputMaximum};
    use crate::runtime::Runtime;

    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        for (source, device, argument, maximum) in [
            ("InputD(1,$0610)", CioDevice::Argument(0), 1, InputMaximum::DestinationHeader),
            ("InputMD(1,$0610,7)", CioDevice::Argument(0), 1, InputMaximum::Argument(2)),
            ("InputSD(1,$0610)", CioDevice::Argument(0), 1, InputMaximum::Fixed(255)),
            ("InputS($0610)", CioDevice::Current, 0, InputMaximum::Fixed(255)),
        ] {
            let p = program(&format!("PROC Main() {source} RETURN"), runtime);
            let (call, transfer) = p.routines.iter().flat_map(|r| &r.blocks).flat_map(|b| &b.ops)
                .find_map(|call| Some((call, reviewed_cio_transfer(&p, call)?)))
                .unwrap_or_else(|| panic!("missing review for {source} on {runtime:?}"));
            assert_eq!(transfer.device, device);
            assert_eq!(transfer.command, CioCommand::Fixed(5));
            assert_eq!(transfer.buffer, CioBuffer::RecordInput { destination: InputDestination::Argument(argument), maximum });
            assert!(transfer.successful_result.is_empty());
            assert!(library_invocation(&p, call).is_none());
            if runtime == Runtime::Standalone {
                let mut changed = p.clone();
                changed.routines.iter_mut().find(|r| r.name.ends_with("::InS")).unwrap().blocks.clear();
                assert!(reviewed_cio_transfer(&changed, call).is_none());
            }
        }
    }
}

#[test]
fn cio_seek_reviews_distinguish_note_writeback_from_point_setup() {
    use crate::callee6502::sys_cio::{CioBuffer, CioCommand, CioDevice, CioPosition};
    use crate::runtime::Runtime;

    let source = "CARD sector=$610 BYTE offset=$612
                  PROC Main() Note(1,@sector,@offset) Point(1,sector,offset) RETURN";
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let p = program(source, runtime);
        let calls = p.routines.iter().flat_map(|r| &r.blocks).flat_map(|b| &b.ops)
            .filter_map(|call| Some((call, reviewed_cio_transfer(&p, call)?))).collect::<Vec<_>>();
        let [(note, read), (point, write)] = calls.as_slice() else { panic!("missing seek reviews on {runtime:?}"); };
        assert_eq!(read.command, CioCommand::Fixed(0x26));
        assert_eq!(write.command, CioCommand::Fixed(0x25));
        assert_eq!(read.position, Some(CioPosition::ReadBack { sector_pointer: 1, offset_pointer: 2 }));
        assert_eq!(write.position, Some(CioPosition::Set { sector_argument: 1, offset_argument: 2 }));
        for &(call, transfer) in &calls {
            assert_eq!(transfer.device, CioDevice::Argument(0));
            assert_eq!(transfer.buffer, CioBuffer::NoTransfer);
            assert!(transfer.successful_result.is_empty());
            assert!(library_invocation(&p, call).is_none());
        }
        if runtime == Runtime::Standalone {
            let mut changed = p.clone();
            changed.routines.iter_mut().find(|r| r.name.ends_with("::ChkErr")).unwrap().blocks.clear();
            assert!(reviewed_cio_transfer(&changed, note).is_none());
            assert!(reviewed_cio_transfer(&changed, point).is_none());
        }
    }
}

#[test]
fn cio_numeric_input_reviews_keep_the_public_result_and_parser_dependency() {
    use crate::callee6502::sys_cio::{CioBuffer, CioCommand, CioDevice, InputDestination, InputMaximum};
    use crate::runtime::Runtime;

    let cases: &[(&str, CioDevice, &[u8])] = &[
        ("InputBD(1)", CioDevice::Argument(0), &[0xa0]),
        ("InputCD(1)", CioDevice::Argument(0), &[0xa0, 0xa1]),
        ("InputID(1)", CioDevice::Argument(0), &[0xa0, 0xa1]),
        ("InputB()", CioDevice::Current, &[0xa0]),
        ("InputC()", CioDevice::Current, &[0xa0, 0xa1]),
        ("InputI()", CioDevice::Current, &[0xa0, 0xa1]),
    ];
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        for &(source, device, result) in cases {
            let text = format!("CARD number=$600 PROC Main() number={source} RETURN");
            let p = program(&text, runtime);
            let (call, transfer) = p.routines.iter().flat_map(|r| &r.blocks).flat_map(|b| &b.ops)
                .find_map(|call| Some((call, reviewed_cio_transfer(&p, call)?)))
                .unwrap_or_else(|| panic!("missing review for {source} on {runtime:?}"));
            assert_eq!(transfer.device, device);
            assert_eq!(transfer.command, CioCommand::Fixed(5));
            assert_eq!(transfer.buffer, CioBuffer::RecordInput {
                destination: InputDestination::Fixed(0x0550), maximum: InputMaximum::Fixed(19),
            });
            assert_eq!(transfer.successful_result, result);
            assert!(library_invocation(&p, call).is_none());

            if runtime == Runtime::Standalone {
                for name in ["::InputD", "::ValI"] {
                    let mut changed = p.clone();
                    changed.routines.iter_mut().find(|r| r.name.ends_with(name)).unwrap().blocks.clear();
                    assert!(reviewed_cio_transfer(&changed, call).is_none());
                }
                for alias in p.routines.iter().filter(|r| ["::InputBD", "::InputCD", "::ValB", "::ValC"].iter().any(|name| r.name.ends_with(name))) {
                    assert!(alias.frame.params.iter().all(|param| matches!(param.base, MirStorageBase::ParamAbiOnly(_))), "{}", alias.name);
                }
            }
        }
    }
}

#[test]
fn cio_integer_print_reviews_bind_all_entries_and_keep_the_device_open() {
    use crate::ast::FundType;
    use crate::callee6502::sys_cio::{CioBuffer, CioCommand, CioDevice};
    use crate::runtime::Runtime;

    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        for (family, integer) in [("B", FundType::Byte), ("C", FundType::Card), ("I", FundType::Int)] {
            for (suffix, explicit, end) in [("", false, false), ("E", false, true), ("D", true, false), ("DE", true, true)] {
                let device = if explicit { CioDevice::Argument(0) } else { CioDevice::Current };
                let args = if explicit { "5,42" } else { "42" };
                let source = format!("PROC Main() Print{family}{suffix}({args}) RETURN");
                let p = program(&source, runtime);
                let (call, transfer) = p.routines.iter().flat_map(|r| &r.blocks).flat_map(|b| &b.ops)
                    .find_map(|call| Some((call, reviewed_cio_transfer(&p, call)?)))
                    .unwrap_or_else(|| panic!("missing review for {source} on {runtime:?}"));
                assert_eq!(transfer.device, device);
                assert_eq!(transfer.command, CioCommand::Fixed(0x0b));
                assert_eq!(transfer.buffer, CioBuffer::IntegerOutput {
                    staging: 0x0550, integer, uses_fpp: true,
                    negative_prefix: (integer == FundType::Int).then_some(b'-'),
                    end: end.then_some(0x9b),
                });
                assert!(transfer.successful_result.is_empty());
                assert!(library_invocation(&p, call).is_none());

                if runtime == Runtime::Standalone {
                    let mut dependencies = vec!["::CToStr", "::ChkErr"];
                    if explicit && end {
                        dependencies.push("::PutD1");
                    }
                    for name in dependencies {
                        let mut changed = p.clone();
                        changed.routines.iter_mut().find(|r| r.name.ends_with(name)).unwrap().blocks.clear();
                        assert!(reviewed_cio_transfer(&changed, call).is_none(), "{source} with {name} changed");
                    }
                }
            }
        }
    }
}

#[test]
fn xio_reviews_the_public_command_lane_and_counted_string_without_a_device_proof() {
    use crate::callee6502::sys_cio::{CioBuffer, CioCommand};
    use crate::runtime::Runtime;
    let source = "MODULE CLIENT USE SYS
                  PROC Main() SYS.XIO(4,9,123,0,42,\"D:\") RETURN ENDMODULE";
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let p = program(source, runtime);
        let (call, transfer) = p.routines.iter().flat_map(|r| &r.blocks).flat_map(|b| &b.ops)
            .find_map(|call| Some((call, reviewed_cio_transfer(&p, call)?))).unwrap();
        assert_eq!(transfer.command, CioCommand::Argument(2));
        assert_eq!(transfer.buffer, CioBuffer::CountedString { argument: 5 });
        assert_eq!(transfer.conditional_aux, Some((3, 4)));
        assert!(library_invocation(&p, call).is_none());
        let mut invalid = call.clone();
        let MirOp::Call { args, .. } = &mut invalid else { unreachable!(); };
        args.pop();
        assert!(reviewed_cio_transfer(&p, &invalid).is_none());
    }
    let shadow = program("PROC XIO() RETURN PROC Main() XIO() RETURN", Runtime::ActionCart);
    assert!(shadow.routines.iter().flat_map(|r| &r.blocks).flat_map(|b| &b.ops)
        .all(|call| reviewed_cio_transfer(&shadow, call).is_none()));
}

#[test]
fn plot_has_a_character_return_contract_and_locate_keeps_its_open_boundary() {
    use crate::callee6502::sys_cio::{CioBuffer, CioCharacter, CioCommand, CioDevice};
    let source = "BYTE colorResult=$0600 PROC Main()
                  Plot(10,20) colorResult=Locate(10,20) RETURN";
    for runtime in [crate::runtime::Runtime::ActionCart, crate::runtime::Runtime::Standalone] {
        let p = program(source, runtime);
        let calls = p.routines.iter().flat_map(|r| &r.blocks).flat_map(|b| &b.ops)
            .filter(|call| graphics_cio_boundary(&p, call).is_some()).collect::<Vec<_>>();
        assert_eq!(calls.len(), 2, "{runtime:?}");
        assert_eq!(graphics_cio_boundary(&p, calls[0]), Some("PutD on S: (reads COLOR at $02FD)"));
        assert_eq!(graphics_cio_boundary(&p, calls[1]), Some("GetD on S: (successful pixel result at $A0)"));
        assert!(calls.iter().all(|call| library_invocation(&p, call).is_none()));
        assert!(calls.iter().all(|call| super::library::has_cio_entry(&p, call)));
        let plot = reviewed_cio_transfer(&p, calls[0]).unwrap();
        assert_eq!(plot.device, CioDevice::Fixed(6));
        assert_eq!(plot.command, CioCommand::Fixed(0x0b));
        assert_eq!(plot.buffer, CioBuffer::Character(CioCharacter::Memory(0x02fd)));
        assert_eq!(plot.scratch, [0x54, 0x55, 0x56, 0xa0, 0xa1, 0xa4]);
        assert_eq!(plot.reviewed_return_workspace(), Some(&[][..]));
        assert_eq!(
            super::library::cio_entry_workspace(&p, calls[0]).unwrap(),
            plot.scratch.iter().copied().collect()
        );
        let observations = super::library::cio_buffer_observations(&p, calls[0], None, |_, _, _| {
            panic!("Plot has no buffer address argument")
        });
        assert_eq!(observations, [(0x02fd, 1)]);
        assert!(reviewed_cio_transfer(&p, calls[1]).is_none());
        if runtime == crate::runtime::Runtime::Standalone {
            for dependency in ["::Pos1", "::PutD1"] {
                let mut changed = p.clone();
                changed.routines.iter_mut().find(|r| r.name.ends_with(dependency)).unwrap().blocks.clear();
                assert!(graphics_cio_boundary(&changed, calls[0]).is_none());
                assert!(reviewed_cio_transfer(&changed, calls[0]).is_none());
                if dependency == "::Pos1" {
                    assert!(graphics_cio_boundary(&changed, calls[1]).is_none());
                }
            }
        }
    }
}

#[test]
fn source_home_analysis_composes_plot_through_native_wrappers() {
    use crate::codegen::CodegenSymbolScope;
    use crate::mir6502::{Mir6502Config, generate_output_with_config_and_runtime};
    use crate::runtime::Runtime;

    let nir = checked_nir(
        "CARD result=$0680 BYTE marker=$E8
         PROC Pixel(CARD column BYTE row) Plot(column,row) marker=1 RETURN
         CARD FUNC Hold(CARD keep) Pixel(keep,42) keep==+1 RETURN(keep)
         PROC Main() result=Hold(309) RETURN",
    );
    let origin = 0x3000;
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        for default_error_vector in [false, true] {
            let config = Mir6502Config {
                default_error_vector,
                enable_small_leaf_inlining: false,
                ..Mir6502Config::optimized()
            };
            let program = crate::mir6502::materialize_program_with_origin_and_runtime(
                crate::mir6502::lower_program(&nir).unwrap(), &config, origin, runtime,
            ).unwrap();
            let pixel = program.routines.iter().find(|r| r.name == "Pixel").unwrap();
            let entry = MirAcyclicEntryAnalysis::at_origin(&program, origin).analyze(pixel.id);
            assert_eq!(entry.is_some(), default_error_vector, "{runtime:?}");
            if let Some(entry) = entry {
                assert!(entry.inputs.registers.a && entry.inputs.registers.x && entry.inputs.registers.y);
                assert!(entry.inputs.fixed.contains(&0xa1));
                assert!(entry.defined_results.is_empty());
                assert!(MirAcyclicEntryAnalysis::new(&program).analyze(pixel.id).is_none());
            }

            let summaries = MirKnownCalleeSummaries::analyze_for_source_homes(&program, origin);
            let writes = summaries.get(pixel.id).unwrap().writes();
            let preserves = |addr| writes.preserves_private_fixed_byte(
                MirFixedZpSlot(addr), summaries.fixed_storage(),
            );
            assert_eq!(preserves(0xef), default_error_vector, "{runtime:?}: {writes:?}");
            for addr in [0x60, 0xa0, 0xa1, 0xa4, 0xe8] {
                assert!(!preserves(addr), "{runtime:?}: ${addr:02x} {writes:?}");
            }

            let output = generate_output_with_config_and_runtime(&nir, origin, &config, runtime)
                .unwrap();
            let keep = output.map.storage_symbols.iter().find(|symbol| {
                symbol.name == "keep"
                    && symbol.scope == CodegenSymbolScope::Routine("Hold".to_owned())
            }).unwrap();
            assert_eq!(keep.address < 0x100, default_error_vector, "{runtime:?}: {keep:?}");
        }
    }
}

#[test]
fn standalone_callee_first_checks_the_vector_through_nested_cio_calls() {
    use crate::codegen::CodegenSymbolScope;
    use crate::mir6502::{Mir6502Config, generate_output_with_config_and_runtime};
    use crate::runtime::Runtime;

    for (patch, resident) in [("", true), ("vector=replacement", false)] {
        let nir = checked_nir(&format!(
            "BYTE hits=$E0 CARD vector=$000A, result=$0680, replacement=$0682
             PROC Handler() hits==+1 RETURN
             PROC Send() PutD(1,65) RETURN
             PROC Forward() Send() RETURN
             CARD FUNC Across(CARD keep) Forward() RETURN(keep+1)
             PROC Main() vector=@Handler {patch} result=Across($1234) RETURN"
        ));
        let output = generate_output_with_config_and_runtime(
            &nir, 0x3000, &Mir6502Config::optimized(), Runtime::Standalone,
        ).unwrap();
        let keep = output.map.storage_symbols.iter().find(|symbol| {
            symbol.name == "keep" && symbol.scope == CodegenSymbolScope::Routine("Across".into())
        }).unwrap();
        assert_eq!(keep.address < 0xff, resident, "{patch}: {keep:?}");
        assert!(!(keep.address..=keep.address + 1).contains(&0xe0));
    }
}

#[test]
fn nested_sys_contracts_preserve_only_disjoint_homes() {
    use crate::codegen::CodegenSymbolScope;
    use crate::mir6502::{Mir6502Config, generate_output_with_config_and_runtime};
    use crate::runtime::Runtime;

    for (sys, args, setup, expected) in [
        ("DrawTo", "12,22", "", true),
        ("Close", "1", "", true),
        ("PrintF", "\"%H\",$4567", "", true),
        ("InputMD", "1,$0700,4", "", true),
        ("InputMD", "1,$00E0,4", "", false),
        ("PokeC", "$0610,42", "", true),
        ("PokeC", "$3100,42", "", false),
        ("PrintC", "42", "", false),
        ("DrawTo", "12,22", "marker=1", true),
    ] {
        let nir = checked_nir(&format!(
            "CARD result=$0680 BYTE marker=$E0
             PROC Device() {sys}({args}) {setup} RETURN
             PROC Forward() Device() RETURN
             CARD FUNC Hold(CARD keep) Forward() RETURN(keep+1)
             PROC Main() result=Hold(23) RETURN"
        ));
        let config = Mir6502Config {
            default_error_vector: true,
            enable_small_leaf_inlining: false,
            ..Mir6502Config::optimized()
        };
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            let output = generate_output_with_config_and_runtime(&nir, 0x3000, &config, runtime)
                .unwrap();
            let keep = output.map.storage_symbols.iter().find(|symbol| {
                symbol.name == "keep"
                    && symbol.scope == CodegenSymbolScope::Routine("Hold".into())
            }).unwrap();
            assert_eq!(keep.address < 0xff, expected, "{sys}({args}) {runtime:?}: {keep:?}");
            if !setup.is_empty() {
                assert_ne!(keep.address, 0xe0, "{runtime:?} {keep:?}");
            }
        }
    }
}

#[test]
fn nested_record_destination_retains_its_ram_guard() {
    use crate::codegen::CodegenSymbolScope;
    use crate::mir6502::{Mir6502Config, generate_output_with_config_and_runtime};
    use crate::runtime::Runtime;

    let config = Mir6502Config {
        default_error_vector: true,
        enable_small_leaf_inlining: false,
        ..Mir6502Config::optimized()
    };
    for (address, expected) in [("$0700", true), ("$00E0", false), ("$2FFE", false)] {
        let nir = checked_nir(&format!(
            "CARD result=$0680
             PROC ReadRecord(CARD destination) InputMD(1,destination,4) RETURN
             PROC Forward(CARD destination) ReadRecord(destination) RETURN
             CARD FUNC Hold(CARD keep) Forward({address}) RETURN(keep+1)
             PROC Main() result=Hold(23) RETURN"
        ));
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            let output = generate_output_with_config_and_runtime(&nir, 0x3000, &config, runtime)
                .unwrap();
            let keep = output.map.storage_symbols.iter().find(|s| {
                s.name == "keep" && s.scope == CodegenSymbolScope::Routine("Hold".into())
            }).unwrap();
            assert_eq!(keep.address < 0xff, expected, "{runtime:?}: {address} {keep:?}");
        }
    }
}

#[test]
fn draw_and_fill_share_grio_without_sharing_command_identity() {
    let source = "PROC Main() DrawTo(12,22) Fill(14,24) RETURN";
    for runtime in [crate::runtime::Runtime::ActionCart, crate::runtime::Runtime::Standalone] {
        let p = program(source, runtime);
        let calls = p.routines.iter().flat_map(|r| &r.blocks).flat_map(|b| &b.ops)
            .filter(|call| graphics_cio_boundary(&p, call).is_some()).collect::<Vec<_>>();
        assert_eq!(calls.len(), 2, "{runtime:?}");
        assert_eq!(graphics_cio_boundary(&p, calls[0]), Some("XIO $11 on S: (reads COLOR and writes $02FB)"));
        assert_eq!(graphics_cio_boundary(&p, calls[1]), Some("XIO $12 on S: (reads COLOR and writes $02FB)"));
        assert!(calls.iter().all(|call| library_invocation(&p, call).is_none()));
        assert!(calls.iter().all(|call| super::library::has_cio_entry(&p, call)));
        if runtime == crate::runtime::Runtime::Standalone {
            let mut changed = p.clone();
            let grio = changed.routines.iter_mut().find(|r| r.name.ends_with("::GrIO")).unwrap();
            grio.blocks.clear();
            assert!(calls.iter().all(|call| graphics_cio_boundary(&changed, call).is_none()));
        }
    }
}

#[test]
fn graphics_reports_the_mode_change_boundary_without_preservation() {
    use super::library::{cio_entry_workspace, graphics::graphics_normal_return};
    let source = "MODULE CLIENT USE SYS PROC Main() SYS.Graphics($18) RETURN ENDMODULE";
    for runtime in [crate::runtime::Runtime::ActionCart, crate::runtime::Runtime::Standalone] {
        let p = program(source, runtime);
        let calls = p.routines.iter().flat_map(|r| &r.blocks).flat_map(|b| &b.ops)
            .filter(|call| graphics_cio_boundary(&p, call).is_some()).collect::<Vec<_>>();
        assert_eq!(calls.len(), 1, "{runtime:?}");
        let call = calls[0];
        assert_eq!(graphics_cio_boundary(&p, call),
            Some("Close/Open on E: and S: (screen mode in AUX2, derived access in AUX1)"));
        assert!(library_invocation(&p, call).is_none());
        assert_eq!(
            cio_entry_workspace(&p, call),
            Some([0x0e, 0x0f, 0x6a].into_iter().chain(0xa0..=0xa6).collect())
        );
        assert!(graphics_normal_return(&p, call).is_none());
        let mut invalid = call.clone();
        let MirOp::Call { abi, args, .. } = &mut invalid else { unreachable!() };
        args[0].home = MirArgHome::Reg(MirReg::X);
        abi.params[0] = args[0].home.clone();
        assert!(cio_entry_workspace(&p, &invalid).is_none());
        if runtime == crate::runtime::Runtime::Standalone {
            let mut changed = p.clone();
            let open = changed.routines.iter_mut().find(|r| r.name.ends_with("::Open")).unwrap();
            open.blocks.clear();
            assert!(graphics_cio_boundary(&changed, call).is_none());
            assert!(cio_entry_workspace(&changed, call).is_none());
        }
    }

    let shadow = program("PROC Graphics(BYTE mode) RETURN PROC Main() Graphics(8) RETURN",
        crate::runtime::Runtime::ActionCart);
    assert!(shadow.routines.iter().flat_map(|r| &r.blocks).flat_map(|b| &b.ops)
        .all(|op| graphics_cio_boundary(&shadow, op).is_none() && cio_entry_workspace(&shadow, op).is_none()));
}

#[test]
fn graphics_checks_zero_page_residence_at_the_mode_change() {
    let nir = checked_nir(include_str!("../../../fixtures/runtime/resident_graphics_modes.act"));
    for runtime in [crate::runtime::Runtime::ActionCart, crate::runtime::Runtime::Standalone] {
        for default_error_vector in [false, true] {
            let config = crate::mir6502::Mir6502Config {
                default_error_vector,
                ..crate::mir6502::Mir6502Config::optimized()
            };
            let output = crate::mir6502::generate_output_with_config_and_runtime(
                &nir, 0x3000, &config, runtime,
            ).unwrap();
            let home = |name| output.map.storage_symbols.iter().find(|symbol|
                symbol.name == name && symbol.scope == crate::codegen::CodegenSymbolScope::Routine("Main".into())
            ).unwrap().address;
            assert_eq!(home("across") < 0x100, default_error_vector, "{runtime:?}");
            assert!(home("after") < 0xff, "{runtime:?}");
        }
    }
}

#[test]
fn graphics_return_footprints_cover_the_reviewed_coordinates_and_io() {
    use super::library::graphics::{DisplayAllocation, graphics_normal_return, graphics_return_writes};
    use crate::mir6502::analysis::known_callees::MirKnownMemoryWrites;
    let source = "MODULE APP USE SYS BYTE pixel=$0600,mode=$0601
        PROC Main()
          pixel=SYS.Locate(12,20) SYS.DrawTo(12,20) SYS.Fill(14,24)
          SYS.Graphics(0) SYS.Graphics(17) SYS.Graphics(24) SYS.Graphics(mode)
        RETURN ENDMODULE";
    for runtime in [crate::runtime::Runtime::ActionCart, crate::runtime::Runtime::Standalone] {
        let config = crate::mir6502::Mir6502Config {
            default_error_vector: true,
            ..crate::mir6502::Mir6502Config::optimized()
        };
        let p = crate::mir6502::materialize_program_with_origin_and_runtime(
            crate::mir6502::lower_program(&checked_nir(source)).unwrap(),
            &config, 0x3000, runtime,
        ).unwrap();
        let calls: Vec<_> = p.routines.iter().flat_map(|r| &r.blocks).flat_map(|b| &b.ops)
            .filter(|call| graphics_cio_boundary(&p, call).is_some())
            .collect();
        let bounds: Vec<_> = calls.iter().map(|call| {
                let MirKnownMemoryWrites::Pointee { numeric, .. } =
                    graphics_return_writes(&p, call, Some(0x3000)).unwrap()
                else { panic!("missing numeric workspace") };
                numeric
            }).collect();
        assert_eq!(bounds.len(), 7, "{runtime:?}");
        assert!(bounds[0].contains(&(0x005a, 3)));
        assert!(bounds[1].contains(&(0x02fb, 1)));
        assert!(bounds[2].contains(&(0x02fb, 1)));
        for (index, (call, workspace)) in calls.iter().zip(&bounds).enumerate() {
            let allocation = graphics_normal_return(&p, call).unwrap().stock_display;
            assert_eq!(allocation, (index >= 3).then_some(DisplayAllocation {
                floor_word: 0x0e,
                ceiling_page: 0x6a,
                base_word: 0x0058,
                free_limit_word: 0x02e5,
            }));
            assert_eq!(workspace.contains(&(0x0058, 2)), index >= 3);
            assert_eq!(workspace.contains(&(0x02e5, 2)), index >= 3);
            assert_eq!(
                workspace.contains(&(0x0500, 256)),
                index >= 3 && runtime == crate::runtime::Runtime::Standalone,
            );
        }
        let mut invalid = calls[3].clone();
        let MirOp::Call { args, abi, .. } = &mut invalid else { unreachable!() };
        args[0].home = MirArgHome::Reg(MirReg::X);
        abi.params[0] = args[0].home.clone();
        assert!(graphics_normal_return(&p, &invalid).is_none());
        if runtime == crate::runtime::Runtime::Standalone {
            let mut changed = p.clone();
            changed.routines.iter_mut().find(|r| r.name.ends_with("::Open")).unwrap().blocks.clear();
            assert!(graphics_normal_return(&changed, calls[3]).is_none());
        }
    }
}

#[test]
fn cio_admits_a_local_defined_after_the_call_and_protects_a_live_word() {
    for source in [
        include_str!("../../../fixtures/runtime/resident_close_homes.act"),
        include_str!("../../../fixtures/runtime/resident_cio_homes.act"),
    ] {
        let nir = checked_nir(source);
        for runtime in [crate::runtime::Runtime::ActionCart, crate::runtime::Runtime::Standalone] {
            let output = crate::mir6502::generate_output_with_config_and_runtime(
                &nir, 0x3000, &crate::mir6502::Mir6502Config::optimized(), runtime,
            ).unwrap();
            let home = |name| output.map.storage_symbols.iter().find(|s|
                s.name == name && s.scope == crate::codegen::CodegenSymbolScope::Routine("Count".into())
            ).unwrap().address;
            assert!(home("across") >= 256, "{runtime:?}");
            let after = home("after");
            assert!(after < 255 && !(after..=after+1).any(|a| matches!(a, 0xa3 | 0xa5 | 0xa6)), "{runtime:?} ${after:04X}");
        }
    }
}

#[test]
fn setcolor_can_preserve_a_caller_home_when_the_register_is_known() {
    for runtime in [crate::runtime::Runtime::ActionCart, crate::runtime::Runtime::Standalone] {
        for register in ["2", "register"] {
            let source = format!(
                "BYTE FUNC Across(BYTE keep,register)
                 SetColor({register},10,12)
                 keep==+1
                 RETURN(keep)
                 PROC Main() BYTE out=$600 out=Across(13,2) RETURN"
            );
            let output = crate::mir6502::generate_output_with_config_and_runtime(
                &checked_nir(&source), 0x3000, &crate::mir6502::Mir6502Config::optimized(), runtime,
            ).unwrap();
            let home = output.map.storage_symbols.iter().find(|symbol| symbol.name == "keep"
                && symbol.scope == crate::codegen::CodegenSymbolScope::Routine("Across".into())).unwrap();
            assert_eq!(home.address < 256, register == "2", "{runtime:?} {register} {home:?}");
        }
    }
}

#[test]
fn graphics_leaf_reviews_cover_fallthrough_and_guard_color_writes() {
    let source = "MODULE CLIENT USE SYS
PROC Color(BYTE register) SYS.SetColor(register,10,12) RETURN
PROC Main() SYS.Position($1234,$56) SYS.SetColor(2,10,12) SYS.SetColor(133,10,12) RETURN ENDMODULE";
    use crate::callee6502::sys_graphics::GraphicsRoutine;
    use crate::mir6502::analysis::sites::MirSite;
    for runtime in [crate::runtime::Runtime::ActionCart, crate::runtime::Runtime::Standalone] {
        let p = program(source, runtime);
        let mut writes = Vec::new();
        let mut linked = None;
        for routine in &p.routines {
            for block in &routine.blocks {
                for (op_index, call) in block.ops.iter().enumerate() {
                    let MirOp::Call { abi, .. } = call else { continue; };
                    if abi.library.is_none() { continue; }
                    let summary = library_invocation(&p, call).unwrap_or_else(||
                        panic!("missing {runtime:?} graphics review: {call:?}"));
                    let values = buffers::argument_values(&p, routine).unwrap();
                    let site = MirSite::Op { block: block.id, op_index };
                    writes.push((match summary.sys_review.unwrap() { crate::callee6502::sys_review::SysReview::Graphics(graphics) => graphics, _ => unreachable!() }, summary.normal_writes(&p, call, Some((&values, site)))));
                    if summary.sys_review == Some(crate::callee6502::sys_review::SysReview::Graphics(GraphicsRoutine::Position)) {
                        linked = Some(call);
                    }
                }
            }
        }
        assert!(writes.contains(&(GraphicsRoutine::Position, MirKnownMemoryWrites::Exact(
            (0x54..=0x56).chain(0x5a..=0x5c).map(|n| MirMem::FixedZeroPage(MirFixedZpSlot(n))).collect()
        ))), "{writes:?}");
        assert!(writes.contains(&(GraphicsRoutine::SetColor, MirKnownMemoryWrites::Exact(vec![
            MirMem::FixedZeroPage(MirFixedZpSlot(0xa0)), MirMem::FixedZeroPage(MirFixedZpSlot(0xa2)),
            MirMem::Absolute(0x02c6), MirMem::Absolute(0xd018),
        ]))), "{writes:?}");
        assert_eq!(writes.iter().filter(|(_, w)| *w == MirKnownMemoryWrites::Unknown).count(), 2);
        if runtime == crate::runtime::Runtime::Standalone {
            let mut changed = p.clone();
            let pos1 = changed.routines.iter_mut().find(|r| r.name.ends_with("::Pos1")).unwrap();
            pos1.blocks.clear();
            assert!(library_invocation(&changed, linked.unwrap()).is_none());
        }
    }
}

#[test]
fn library_reader_contract_keeps_interface_identity_and_selected_body_evidence() {
    let source = "MODULE CLIENT USE SYS
BYTE ARRAY left=\"A\",right=\"B\" INT comparison BYTE byteValue CARD cardValue
INT FUNC Compare() RETURN(SYS.SCompare(left,right))
PROC Main() comparison=Compare() byteValue=SYS.Peek($600) cardValue=SYS.PeekC($600) RETURN ENDMODULE";
    for runtime in [crate::runtime::Runtime::ActionCart, crate::runtime::Runtime::Standalone] {
        let p = program(source, runtime);
        let r = p.routines.iter().find(|r| r.name.starts_with("M_CLIENT_COMPARE_")).unwrap();
        let call = r.blocks.iter().flat_map(|b| &b.ops).find(|op| matches!(op, MirOp::Call { abi, .. } if abi.library.is_some())).unwrap();
        let contract = library_invocation(&p, call).unwrap_or_else(|| panic!("missing library contract: {call:?}"));
        assert_eq!(contract.inputs.len(), 4);
        assert_eq!(contract.definitions, vec![MirMem::FixedZeroPage(MirFixedZpSlot(0xa0)), MirMem::FixedZeroPage(MirFixedZpSlot(0xa1))]);
        assert_eq!(contract.writes.len(), 6);
        let entry = MirAcyclicEntryAnalysis::new(&p).analyze(r.id).unwrap();
        assert!(entry.inputs.fixed.is_empty());
        assert!(!entry.inputs.flags.any());
        assert_eq!(entry.defined_results, BTreeSet::from([0xa0,0xa1]));
        let full = MirKnownCalleeSummaries::analyze_for_rewriting(&p);
        assert_eq!(full.get(r.id).unwrap().reads(), &MirKnownMemoryReads::Unknown);
        assert!(matches!(full.get(r.id).unwrap().writes(), MirKnownMemoryWrites::Exact(_)));
        let peeks: Vec<_> = p.routines.iter().flat_map(|r| &r.blocks).flat_map(|b| &b.ops).filter_map(|op| match op {
            MirOp::Call { abi, .. } => abi.library.as_ref().filter(|b| b.interface.name.to_ascii_uppercase().ends_with(".PEEK") || b.interface.name.to_ascii_uppercase().ends_with(".PEEKC")), _ => None,
        }).collect();
        assert_eq!(peeks.len(), 2);
        assert_ne!(peeks[0].interface.id, peeks[1].interface.id);
        assert_ne!(peeks[0].interface.direct_result_abi, peeks[1].interface.direct_result_abi);
        if runtime == crate::runtime::Runtime::ActionCart {
            assert_eq!(peeks[0].implementation.as_ref().unwrap().target, peeks[1].implementation.as_ref().unwrap().target);
        }
        let mut invalid = call.clone();
        let MirOp::Call { args, .. } = &mut invalid else { unreachable!() };
        args.pop();
        assert!(library_invocation(&p, &invalid).is_none());
        let mut invalid = call.clone();
        let MirOp::Call { abi, .. } = &mut invalid else { unreachable!() };
        abi.library = None;
        assert!(library_invocation(&p, &invalid).is_none());
        let MirOp::Call { abi, .. } = call else { unreachable!() };
        if let MirRuntimeHelperTarget::Routine(id) = abi.library.as_ref().unwrap().implementation.as_ref().unwrap().target {
            let mut changed = p.clone();
            changed.routines.iter_mut().find(|r| r.id == id).unwrap().blocks[0].ops.clear();
            assert!(library_invocation(&changed, call).is_none());
            assert!(!entry.is_current(&changed, MirCalleeEntryStage::ActualEntry));
        }
    }
    let shadow = program("INT FUNC SCompare(INT a,b) RETURN(a+b) PROC Main() SCompare(1,2) RETURN", crate::runtime::Runtime::ActionCart);
    assert!(shadow.routines.iter().flat_map(|r| &r.blocks).flat_map(|b| &b.ops).all(|op| !matches!(op, MirOp::Call { abi, .. } if abi.library.is_some())));
}

#[test]
fn buffer_writes_keep_numeric_ranges_private_permissions_and_unknown_full_effects() {
    use crate::mir6502::analysis::{sites::MirSite, storage_ownership::ObjectAddressControl};
    let source = "MODULE CLIENT USE SYS
BYTE ARRAY source(256)=$900,destination(256)=$B00 BYTE POINTER ptr=$700
PROC Copies() SYS.SCopy(destination,source) SYS.SCopy($E0,source) RETURN
PROC Dynamic() SYS.SCopy(ptr,source) RETURN
PROC Forward(STRING dst) SYS.SCopy(dst,source) RETURN
BYTE FUNC Exposed(BYTE keep) SYS.SCopy(@keep,source) RETURN(keep)
PROC Main() RETURN ENDMODULE";
    for runtime in [crate::runtime::Runtime::ActionCart, crate::runtime::Runtime::Standalone] {
        let p = program(source, runtime);
        let r = p.routines.iter().find(|r| r.name.starts_with("M_CLIENT_COPIES_")).unwrap();
        let values = buffers::argument_values(&p, r).unwrap();
        let ranges: Vec<_> = r.blocks.iter().flat_map(|b| b.ops.iter().enumerate().filter_map(|(op_index, op)| {
            let contract = library_invocation(&p, op)?;
            assert_eq!(contract.buffers.len(), 2);
            assert!(contract.definitions.is_empty());
            Some(contract.buffers.iter().find(|b| b.write).unwrap().project(&p, op,
                Some((&values, MirSite::Op { block: b.id, op_index }))))
        })).collect();
        assert_eq!(ranges, [(Some(0xb00),256),(Some(0xe0),256)]);
        let full = MirKnownCalleeSummaries::analyze_for_rewriting(&p);
        assert_eq!(full.get(r.id).unwrap().writes(), &MirKnownMemoryWrites::Unknown);
        assert_eq!(full.get(r.id).unwrap().reads(), &MirKnownMemoryReads::Unknown);
        let normal = MirKnownCalleeSummaries::analyze_for_residence(&p);
        let writes = normal.get(r.id).unwrap().writes();
        assert!(!writes.preserves_private_fixed_byte(MirFixedZpSlot(0xe4), normal.fixed_storage()));
        let forward = p.routines.iter().find(|r| r.name.starts_with("M_CLIENT_FORWARD_")).unwrap();
        assert_eq!(normal.get(forward.id).unwrap().writes(), &MirKnownMemoryWrites::Unknown);
        let dynamic = p.routines.iter().find(|r| r.name.starts_with("M_CLIENT_DYNAMIC_")).unwrap();
        let writes = normal.get(dynamic.id).unwrap().writes();
        assert!(matches!(writes, MirKnownMemoryWrites::Pointee { numeric, .. } if numeric.is_empty()));
        assert!(!writes.preserves_fixed_byte(MirFixedZpSlot(0xe4), normal.fixed_storage()));
        assert!(writes.preserves_private_fixed_byte(MirFixedZpSlot(0xe4), normal.fixed_storage()));
        assert!(!writes.preserves_private_fixed_byte(MirFixedZpSlot(0xa1), normal.fixed_storage()));
        let exposed = p.routines.iter().find(|r| r.name.starts_with("M_CLIENT_EXPOSED_")).unwrap();
        let MirStorageBase::Param(id) = exposed.frame.params[0].base else { panic!() };
        assert!(!ObjectAddressControl::new(&p).compiler_controls_address(exposed.id, &MirMem::Param { id, offset: 0 }));
    }
}

#[test]
fn memory_library_contracts_cover_counts_later_lanes_and_fallthrough() {
    use crate::mir6502::analysis::sites::MirSite;
    let source = "MODULE CLIENT USE SYS
PROC Calls()
SYS.Zero($FFFE,0) SYS.Zero($FFFE,3)
SYS.SetBlock($700,0,7) SYS.SetBlock($700,2,7)
SYS.MoveBlock($800,$900,257)
RETURN PROC Main() RETURN ENDMODULE";
    for runtime in [crate::runtime::Runtime::ActionCart, crate::runtime::Runtime::Standalone] {
        let p = program(source, runtime);
        let r = p.routines.iter().find(|r| r.name.starts_with("M_CLIENT_CALLS_")).unwrap();
        let values = buffers::argument_values(&p, r).unwrap();
        let fixed = crate::mir6502::analysis::known_callees::MirFixedStorage::new(&p);
        let mut writes = Vec::new();
        for b in &r.blocks { for (op_index, call) in b.ops.iter().enumerate() {
            let Some(contract) = library_invocation(&p, call) else { continue; };
            assert!(contract.definitions.is_empty());
            let MirOp::Call { abi, .. } = call else { panic!() };
            let binding = abi.library.as_ref().unwrap();
            if binding.kind == Some(MirLibraryRoutine::MoveBlock) {
                assert_eq!(contract.inputs.len(), 6);
                let mut bad = call.clone();
                let MirOp::Call { args, .. } = &mut bad else { unreachable!() };
                args.pop();
                assert!(library_invocation(&p, &bad).is_none());
            }
            if binding.kind == Some(MirLibraryRoutine::Zero) && runtime == crate::runtime::Runtime::Standalone {
                let implementation = binding.implementation.as_ref().unwrap();
                assert!(!implementation.adjacent_entries.is_empty());
                let (_, dependency) = implementation.adjacent_entries[0];
                let mut changed = p.clone();
                changed.routines.iter_mut().find(|r| r.id == dependency).unwrap().blocks[0].ops.clear();
                assert!(library_invocation(&changed, call).is_none());
            }
            let footprint = contract.normal_writes(&p, call, Some((&values, MirSite::Op { block: b.id, op_index })));
            assert!(!footprint.preserves_private_fixed_byte(MirFixedZpSlot(0xa1), &fixed));
            writes.push(footprint);
        }}
        assert_eq!(writes.len(), 5);
        assert!(matches!(writes[0], MirKnownMemoryWrites::Exact(_)));
        assert!(matches!(&writes[1], MirKnownMemoryWrites::Pointee { numeric, .. } if numeric == &[(0xfffe,3)]));
        assert!(!writes[1].preserves_private_fixed_byte(MirFixedZpSlot(0), &fixed));
        assert!(writes[1].preserves_private_fixed_byte(MirFixedZpSlot(1), &fixed));
        assert!(matches!(writes[2], MirKnownMemoryWrites::Exact(_)));
        assert!(matches!(&writes[3], MirKnownMemoryWrites::Pointee { numeric, .. } if numeric == &[(0x700,2)]));
        assert!(matches!(&writes[4], MirKnownMemoryWrites::Pointee { numeric, .. } if numeric == &[(0x800,257)]), "{:?}", writes[4]);
        for r in &p.routines {
            if r.name.contains("SetBlock") || r.name.contains("MoveBlock") {
                assert!(r.blocks.iter().flat_map(|b| &b.ops).all(|o| !matches!(o, MirOp::SArgsCapture { .. })));
            }
        }
    }
}

#[test]
fn prelude_identity_and_numeric_scratch_collision_remain_explicit() {
    for runtime in [crate::runtime::Runtime::ActionCart, crate::runtime::Runtime::Standalone] {
        let p = program("BYTE ARRAY text=\"abc\" PROC Main() SCopy($A0,text) RETURN", runtime);
        let r = p.routines.iter().find(|r| r.name == "Main").unwrap();
        let values = buffers::argument_values(&p, r).unwrap();
        let (block, op_index, call) = r.blocks.iter().flat_map(|b| b.ops.iter().enumerate().map(move |(i,o)|(b.id,i,o)))
            .find(|(_,_,o)| library_invocation(&p,o).is_some()).unwrap();
        let contract = library_invocation(&p,call).unwrap();
        assert_eq!(contract.normal_writes(&p,call,Some((&values,crate::mir6502::analysis::sites::MirSite::Op {block,op_index}))), MirKnownMemoryWrites::Unknown);
    }
}

#[test]
fn sys_error_continuations_follow_the_selected_vector_and_panic_guard() {
    use crate::mir6502::{
        Mir6502Config, lower_program, materialize_program_with_origin_and_runtime,
    };
    use crate::runtime::Runtime;
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let vector = if runtime == Runtime::ActionCart {
            0x04cb
        } else {
            0x000a
        };
        let install = format!("CARD vector=${vector:04x} PROC Install() vector=$0770 RETURN");
        let cases = [
            ("", "", "Error(130,0,130)", true, true),
            ("", "", "Error(130)", true, true),
            ("", "", "Error()", true, true),
            ("", "", "Break()", true, true),
            ("", "", "Error(130,0,130)", false, false),
            ("", "", "Break()", false, false),
            ("", "", "Panic(130)", false, true),
            ("", "", "Panic()", false, true),
            (
                install.as_str(),
                "Install()",
                "Error(130,0,130)",
                true,
                false,
            ),
            (install.as_str(), "Install()", "Panic(130)", true, true),
            (
                "BYTE POINTER destination",
                "destination^=1",
                "Break()",
                true,
                false,
            ),
            (
                "CARD vbi=$0224 PROC Hook() RETURN",
                "vbi=@Hook",
                "Break()",
                true,
                false,
            ),
            (
                "PROC Error(BYTE a,x,y) RETURN",
                "",
                "Error(130,0,130)",
                true,
                false,
            ),
        ];
        for (declarations, setup, call, initial, stops) in cases {
            let source = format!(
                "BYTE after=$0680 {declarations} PROC Main() {setup} {call} after=42 RETURN"
            );
            let program = materialize_program_with_origin_and_runtime(
                lower_program(&checked_nir(&source)).unwrap(),
                &Mir6502Config {
                    initial_error_handler_exits: initial,
                    enable_small_leaf_inlining: false,
                    ..Mir6502Config::optimized()
                },
                0x3000,
                runtime,
            )
            .unwrap();
            let main = program
                .routines
                .iter()
                .find(|r| r.abi == MirRoutineAbi::ProgramEntry)
                .unwrap();
            let terminal = main
                .blocks
                .iter()
                .any(|b| b.terminator == MirTerminator::Unreachable);
            assert_eq!(
                terminal, stops,
                "{runtime:?} {source} initial={initial}: {main:#?}"
            );
        }
    }
}

#[test]
fn returning_error_handler_footprint_governs_private_homes() {
    use crate::mir6502::{Mir6502Config, generate_output_with_config_and_runtime};
    use crate::runtime::Runtime;
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let (pointer, opcode) = match runtime {
            Runtime::ActionCart => ("$04CC", "jump=$4C"),
            Runtime::Standalone => ("$000A", ""),
        };
        for (body, after_install, known) in [
            ("scratch==+1", "", true),
            ("scratch==+1 hits==+1", "", true),
            ("scratch==+1 CopyByte()", "", true),
            ("scratch==+1", "errorVec=other", false),
            ("unknown^=42", "", false),
        ] {
            let source = format!("BYTE scratch=$E0, jump=$04CB, out=$0680, hits, fromByte=$E1, toByte=$E2
                CARD errorVec={pointer}, other=$0682 BYTE POINTER unknown
                PROC CopyByte() toByte=fromByte RETURN
                PROC Callback() {body} RETURN
                BYTE FUNC Across(BYTE keep)
                  Error(130,0,130) keep==+1 RETURN(keep)
                PROC Main() out=0 {opcode} errorVec=@Callback {after_install} out=Across(23) RETURN");
            let nir = checked_nir(&source);
            let p = crate::mir6502::materialize_program_with_origin_and_runtime(
                crate::mir6502::lower_program(&nir).unwrap(),
                &Mir6502Config {
                    enable_small_leaf_inlining: false,
                    ..Mir6502Config::optimized()
                },
                0x3000,
                runtime,
            )
            .unwrap();
            let summaries = MirKnownCalleeSummaries::analyze_for_source_homes(&p, 0x3000);
            let selected =
                super::error::ErrorVector::analyze(&p, runtime, 0x3000, Some(&summaries));
            let handler = selected.and_then(|proof| proof.handler);
            assert_eq!(
                handler.is_some(),
                known,
                "{runtime:?} {source}\n{}",
                crate::mir6502::format_program(&p)
            );
            if let Some(id) = handler {
                let (reads, writes) = super::error::exact_accesses(&summaries, id).unwrap();
                let addresses = |cells: &[MirMem]| {
                    cells
                        .iter()
                        .filter_map(|cell| {
                            super::error::handler_zp_byte(&summaries, cell, 0x3000).unwrap()
                        })
                        .collect::<BTreeSet<_>>()
                };
                let copies = body.contains("CopyByte");
                assert_eq!(
                    addresses(reads),
                    if copies {
                        BTreeSet::from([0xe0, 0xe1])
                    } else {
                        BTreeSet::from([0xe0])
                    }
                );
                assert_eq!(
                    addresses(writes),
                    if copies {
                        BTreeSet::from([0xe0, 0xe2])
                    } else {
                        BTreeSet::from([0xe0])
                    }
                );
            }
            let out = generate_output_with_config_and_runtime(
                &nir,
                0x3000,
                &Mir6502Config::optimized(),
                runtime,
            )
            .unwrap();
            let home = out
                .map
                .storage_symbols
                .iter()
                .find(|s| {
                    s.name == "keep"
                        && s.scope == crate::codegen::CodegenSymbolScope::Routine("Across".into())
                })
                .unwrap();
            assert_eq!(home.address < 256, known, "{runtime:?} {source} {home:?}");
            assert_ne!(home.address, 0xe0);
            if body.contains("CopyByte") {
                assert!(!(0xe0..=0xe2).contains(&home.address));
            }
        }
    }
}

#[test]
fn cio_preserves_application_zp_outside_wrapper_and_handler_writes() {
    use crate::callee6502::sys_cio::CioBuffer;
    use crate::mir6502::analysis::{known_callees::MirCalleeEntryStage, sites::MirSite};
    use crate::mir6502::parameter_homes::ResidenceCalls;
    use crate::runtime::Runtime;
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let (addr, opcode) = match runtime {
            Runtime::ActionCart => ("$04CC", "jump=$4C"),
            Runtime::Standalone => ("$000A", ""),
        };
        let source = format!(
            "BYTE scratch=$EC, jump=$04CB CARD vec={addr}
            CARD number=$0680
            PROC Callback() scratch==+1 RETURN
            PROC Main() {opcode} vec=@Callback
                PutE() Print(\"\") PrintD(3,\"abc\") PrintE(\"\") PrintDE(3,\"record\")
                number=InputC() number=InputCD(3)
            RETURN"
        );
        let p = program(&source, runtime);
        let main = p
            .routines
            .iter()
            .find(|r| r.abi == MirRoutineAbi::ProgramEntry)
            .unwrap();
        let block = &main.blocks[0];
        let mut facts = ResidenceCalls::at_origin(&p, MirCalleeEntryStage::ActualEntry, 0x3000);
        let calls: Vec<_> = block
            .ops
            .iter()
            .enumerate()
            .filter_map(|(index, op)| Some((index, op, reviewed_cio_transfer(&p, op)?)))
            .collect();
        assert_eq!(calls.len(), 7);
        for ((op_index, call, transfer), scratch) in calls.into_iter().zip([
            &[0xa0, 0xa1, 0xa4][..],
            &[0xa1, 0xa3, 0xa5, 0xa6],
            &[0xa3, 0xa5, 0xa6],
            &[0xa1, 0xa3, 0xa5, 0xa6],
            &[0xa3, 0xa5, 0xa6],
            &[0xa0, 0xa1, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6],
            &[0xa0, 0xa1, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6],
        ]) {
            let writes = facts
                .home_writes_at(
                    main,
                    MirSite::Op {
                        block: block.id,
                        op_index,
                    },
                    call,
                )
                .unwrap();
            if matches!(transfer.buffer, CioBuffer::RecordInput { .. }) {
                let MirKnownMemoryWrites::Pointee { numeric, .. } = &writes else {
                    panic!("missing numeric input workspace: {writes:?}");
                };
                assert_eq!(numeric, &[(0x0550, 20), (0x0100, 256)]);
            }
            for byte in 0..=u8::MAX {
                assert_eq!(
                    writes
                        .preserves_private_fixed_byte(MirFixedZpSlot(byte), &facts.fixed_storage()),
                    byte >= 0x80 && byte != 0xec && !scratch.contains(&byte),
                    "{runtime:?} byte ${byte:02X} scratch {scratch:?}"
                );
            }
            let description = facts.entry_description(call).unwrap();
            assert!(
                description.contains("handler Callback, ZP reads {EC}, writes {EC}"),
                "{description}"
            );
        }
        // Keep the vector proof conservative even outside home placement:
        // an output span starting here can read the cartridge bank controls.
        let bank_read = program(
            &source.replace("PrintDE(3,\"record\")", "PrintDE(3,$D4FF)"),
            runtime,
        );
        let known = MirKnownCalleeSummaries::analyze_for_source_homes(&bank_read, 0x3000);
        assert!(error::ErrorVector::analyze(&bank_read, runtime, 0x3000, Some(&known)).is_none());
    }
}

#[test]
fn cio_card_output_accounts_for_formatter_workspace_and_returning_handler() {
    use crate::mir6502::analysis::{known_callees::MirCalleeEntryStage, sites::MirSite};
    use crate::mir6502::parameter_homes::ResidenceCalls;
    use crate::runtime::Runtime;
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let (addr, opcode) = match runtime {
            Runtime::ActionCart => ("$04CC", "jump=$4C"),
            Runtime::Standalone => ("$000A", ""),
        };
        let source = format!(
            "BYTE touched=$C8, jump=$04CB CARD vec={addr}
             PROC Callback() touched==+1 RETURN
             PROC Main() {opcode} vec=@Callback PrintC(65535) PrintCE(42) RETURN"
        );
        for integer_formatter in [false, true] {
            let p = crate::mir6502::materialize_program_with_origin_and_runtime(
                crate::mir6502::lower_program(&checked_nir(&source)).unwrap(),
                &crate::mir6502::Mir6502Config {
                    integer_card_output: integer_formatter,
                    ..crate::mir6502::Mir6502Config::optimized()
                },
                0x3000,
                runtime,
            )
            .unwrap();
            let main = p
                .routines
                .iter()
                .find(|r| r.abi == MirRoutineAbi::ProgramEntry)
                .unwrap();
            let block = &main.blocks[0];
            let mut facts = ResidenceCalls::at_origin(&p, MirCalleeEntryStage::ActualEntry, 0x3000);
            let mut checked = 0;
            for (op_index, call) in block.ops.iter().enumerate() {
                let Some(transfer) = reviewed_cio_transfer(&p, call) else {
                    continue;
                };
                let site = MirSite::Op {
                    block: block.id,
                    op_index,
                };
                let writes = facts.home_writes_at(main, site, call).unwrap();
                let MirKnownMemoryWrites::Pointee { numeric, .. } = &writes else {
                    panic!("{runtime:?}: {writes:?}");
                };
                assert!(numeric.contains(&(0x0550, 6)), "{runtime:?}: {writes:?}");
                assert_eq!(
                    numeric.contains(&(0x057e, 0x82)),
                    !integer_formatter,
                    "{runtime:?}: {writes:?}"
                );
                for byte in 0..=u8::MAX {
                    let expected = byte >= 0x80
                        && (integer_formatter || byte < 0xd4)
                        && byte != 0xc8
                        && !transfer.scratch.contains(&byte);
                    assert_eq!(
                        writes.preserves_private_fixed_byte(
                            MirFixedZpSlot(byte),
                            &facts.fixed_storage()
                        ),
                        expected,
                        "{runtime:?} byte ${byte:02X}"
                    );
                }
                assert!(
                    facts
                        .entry_description(call)
                        .unwrap()
                        .contains("handler Callback, ZP reads {C8}, writes {C8}")
                );
                checked += 1;
            }
            assert_eq!(checked, 2, "{runtime:?}");
        }
    }
}

#[test]
fn integer_card_output_allows_a_live_zero_page_home() {
    use crate::codegen::CodegenSymbolScope;
    use crate::mir6502::{Mir6502Config, generate_output_with_config_and_runtime};
    use crate::runtime::Runtime;

    let nir = checked_nir(
        "BYTE result=$0680
         BYTE FUNC Across(BYTE keep) PrintCE(9999) keep==+1 RETURN(keep)
         PROC Main() result=Across(23) RETURN",
    );
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        for integer_card_output in [false, true] {
            let config = Mir6502Config {
                integer_card_output,
                default_error_vector: true,
                ..Mir6502Config::optimized()
            };
            let output = generate_output_with_config_and_runtime(&nir, 0x3000, &config, runtime)
                .unwrap();
            let keep = output.map.storage_symbols.iter().find(|symbol| {
                symbol.name == "keep"
                    && symbol.scope == CodegenSymbolScope::Routine("Across".into())
            }).unwrap();
            assert_eq!(
                (0xe0..=0xef).contains(&keep.address),
                integer_card_output,
                "{runtime:?}: {keep:?}"
            );
        }
    }
}

#[test]
fn a_live_byte_can_use_zero_page_across_reviewed_atari_io() {
    use crate::mir6502::{Mir6502Config, generate_output_with_config_and_runtime};
    use crate::runtime::Runtime;
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let (vec, opcode) = match runtime {
            Runtime::ActionCart => ("$04CC", "jump=$4C"),
            Runtime::Standalone => ("$000A", ""),
        };
        let install = format!("{opcode} vec=@Handler");
        for (setup, call, initial_exits, safe) in [
            ("", "PutE()", true, true),
            ("", "PutE()", false, false),
            ("", "PutD(0,65)", true, true),
            ("", "Plot(309,42)", true, true),
            ("", "Plot(309,42)", false, false),
            (install.as_str(), "Plot(309,42)", false, true),
            ("", "Close(1)", true, true),
            (install.as_str(), "PutE()", false, true),
            ("", "Print(\"abc\")", true, true),
            ("", "PrintD(3,\"\")", true, true),
            ("", "Print(\"abc\")", false, false),
            (install.as_str(), "PrintD(3,$0610)", false, true),
            (install.as_str(), "Print(\"abc\")", false, true),
            (install.as_str(), "PrintD(3,$D4FF)", false, false),
            ("", "PrintE(\"record\")", true, true),
            ("", "PrintE(\"record\")", false, false),
            (install.as_str(), "PrintDE(3,\"\")", false, true),
            (install.as_str(), "PrintDE(3,$D4FF)", false, false),
            ("", "number=InputC()", true, true),
            ("", "number=InputC()", false, false),
            (install.as_str(), "number=InputCD(3)", false, true),
            ("", "Print($0080)", true, false),
            // Only a move has a prior inline address in the printed range.
            ("", "Print($3000)", true, runtime == Runtime::Standalone),
            ("vec=replacement", "PutE()", true, false),
        ] {
            let src = format!(
                "BYTE scratch=$E0, seen=$E1, jump=$04CB, result=$0680
                CARD vec={vec}, replacement=$0682, number=$0684
                PROC Handler() scratch=seen RETURN
                BYTE FUNC Across(BYTE keep) {call} keep==+1 RETURN(keep)
                PROC Main() {setup} result=Across(23) RETURN"
            );
            let config = Mir6502Config {
                initial_error_handler_exits: initial_exits,
                ..Mir6502Config::optimized()
            };
            let nir = checked_nir(&src);
            let output = generate_output_with_config_and_runtime(&nir, 0x3000, &config, runtime)
                .unwrap();
            let keep_address = |out: &crate::codegen::CodegenOutput| {
                out.map.storage_symbols.iter().find(|s| {
                    s.name == "keep"
                        && s.scope == crate::codegen::CodegenSymbolScope::Routine("Across".into())
                }).unwrap().address
            };
            let keep = keep_address(&output);
            assert_eq!(
                keep < 256,
                safe,
                "{runtime:?} {setup} {call} {initial_exits}: ${keep:04X}"
            );
            if !setup.is_empty() && safe {
                assert!(![0xe0, 0xe1].contains(&keep));
            }
            if call == "Print($3000)" && runtime == Runtime::Standalone {
                let trace = crate::mir6502::trace::Trace::disabled().output_request(runtime, false);
                let moved = crate::mir6502::generate_request(&nir, 0x3000, &config, runtime, &trace)
                    .unwrap();
                assert!(keep_address(&moved) >= 256);
            }
        }
    }
}


#[test]
fn formatted_return_footprints_check_the_literal_and_error_continuation() {
    use crate::mir6502::analysis::known_callees::MirCalleeEntryStage;
    use crate::mir6502::analysis::sites::MirSite;
    use crate::mir6502::parameter_homes::ResidenceCalls;
    use crate::runtime::Runtime;

    let source = "MODULE APP USE SYS CARD word=$0700
        PROC Main()
          SYS.PrintH(word) SYS.PrintF(\"%H: %% %E\",word)
          SYS.PrintF(\"%C%S%I%U%E\",65,\"TXT\",word,word)
          SYS.PrintF(\"%S\",$0700) SYS.PrintF(\"%U%S\",word,\"TXT\")
          SYS.PrintF(\"%S\",word) SYS.PrintF(\"%H%H\",word) SYS.PrintF(\"ends %\",word)
        RETURN ENDMODULE";
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        for default_error_vector in [false, true] {
            let config = crate::mir6502::Mir6502Config {
                default_error_vector,
                ..crate::mir6502::Mir6502Config::optimized()
            };
            let p = crate::mir6502::materialize_program_with_origin_and_runtime(
                crate::mir6502::lower_program(&checked_nir(source)).unwrap(), &config, 0x3000, runtime,
            ).unwrap();
            let main = p.routines.iter().find(|r| r.abi == MirRoutineAbi::ProgramEntry).unwrap();
            let mut facts = ResidenceCalls::at_origin(&p, MirCalleeEntryStage::ActualEntry, 0x3000);
            let mut footprints = Vec::new();
            for block in &main.blocks {
                for (op_index, op) in block.ops.iter().enumerate() {
                    if super::library::has_cio_entry(&p, op) {
                        let site = MirSite::Op { block: block.id, op_index };
                        footprints.push(facts.home_writes_at(main, site, op).is_ok());
                    }
                }
            }
            assert_eq!(footprints, [default_error_vector, default_error_vector, default_error_vector, default_error_vector, false, false, false, false], "{runtime:?}");
        }
    }
}

#[test]
fn file_return_footprints_require_safe_buffers_and_error_continuation() {
    use crate::mir6502::analysis::sites::MirSite;
    use crate::mir6502::analysis::known_callees::MirCalleeEntryStage;
    use crate::mir6502::parameter_homes::ResidenceCalls;
    use crate::runtime::Runtime;

    let source = "MODULE APP USE SYS CARD filenameBuffer=$009B
        PROC Main()
          filenameBuffer=$0500 SYS.Open(1,\"H:FILE\",4,0)
          SYS.XIO(1,0,$11,0,0,\"\")
          SYS.InputD(1,$0600) SYS.InputMD(1,$0700,4)
          SYS.InputSD(1,$0800) SYS.InputS($0900)
          SYS.Note(1,$0A00,$0A02) SYS.Point(1,3,0)
          SYS.Note(1,$00E0,$0A02) SYS.XIO(1,0,$FF,0,0,\"payload\")
        RETURN ENDMODULE";
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        for default_error_vector in [false, true] {
            let config = crate::mir6502::Mir6502Config {
                default_error_vector,
                ..crate::mir6502::Mir6502Config::optimized()
            };
            let program = crate::mir6502::materialize_program_with_origin_and_runtime(
                crate::mir6502::lower_program(&checked_nir(source)).unwrap(),
                &config,
                0x3000,
                runtime,
            ).unwrap();
            let main = program.routines.iter().find(|r| r.abi == MirRoutineAbi::ProgramEntry).unwrap();
            let mut facts = ResidenceCalls::at_origin(&program, MirCalleeEntryStage::ActualEntry, 0x3000);
            let mut bounded = Vec::new();
            for block in &main.blocks {
                for (op_index, op) in block.ops.iter().enumerate() {
                    if super::library::has_cio_entry(&program, op) {
                        let site = MirSite::Op { block: block.id, op_index };
                        bounded.push(facts.home_writes_at(main, site, op).is_ok());
                    }
                }
            }
            assert_eq!(bounded, [vec![default_error_vector; 8], vec![false; 2]].concat(), "{runtime:?}");
        }
    }
}

#[test]
fn narrow_integer_output_bounds_the_sign_digits_and_eol() {
    use crate::mir6502::analysis::known_callees::{MirCalleeEntryStage, MirKnownMemoryWrites};
    use crate::mir6502::analysis::sites::MirSite;
    use crate::mir6502::parameter_homes::ResidenceCalls;
    use crate::runtime::Runtime;

    let source = "MODULE APP USE SYS PROC Main()
        SYS.PrintB(8) SYS.PrintBE(8) SYS.PrintBD(1,8) SYS.PrintBDE(1,8)
        SYS.PrintI(-42) SYS.PrintIE(-42) SYS.PrintID(1,-42) SYS.PrintIDE(1,-42)
        SYS.PrintCD(1,42) SYS.PrintCDE(1,42)
        RETURN ENDMODULE";
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        for default_error_vector in [false, true] {
            let config = crate::mir6502::Mir6502Config {
                default_error_vector,
                ..crate::mir6502::Mir6502Config::optimized()
            };
            let program = crate::mir6502::materialize_program_with_origin_and_runtime(
                crate::mir6502::lower_program(&checked_nir(source)).unwrap(),
                &config,
                0x3000,
                runtime,
            ).unwrap();
            let main = program.routines.iter().find(|r| r.abi == MirRoutineAbi::ProgramEntry).unwrap();
            let mut facts = ResidenceCalls::at_origin(&program, MirCalleeEntryStage::ActualEntry, 0x3000);
            let mut count = 0;
            for block in &main.blocks {
                for (op_index, op) in block.ops.iter().enumerate() {
                    if super::library::has_cio_entry(&program, op) {
                        count += 1;
                        let site = MirSite::Op { block: block.id, op_index };
                        let writes = facts.home_writes_at(main, site, op);
                        if default_error_vector {
                            let MirKnownMemoryWrites::Pointee { numeric, .. } = writes.unwrap()
                            else { panic!("missing FPP workspace for {runtime:?}") };
                            assert!(numeric.contains(&(0xd4, 44)));
                            assert!(numeric.contains(&(0x0550, 6)));
                        } else {
                            assert!(writes.is_err(), "{runtime:?}");
                        }
                    }
                }
            }
            assert_eq!(count, 10, "{runtime:?}");
        }
    }
}

#[test]
fn native_numeric_io_composes_the_current_converter_and_cio_calls() {
    use super::library::native_io_return_writes;
    use crate::callee6502::sys_review::SysReview;
    use crate::mir6502::analysis::{
        known_callees::{MirCalleeEntryStage, MirKnownMemoryWrites},
        sites::MirSite,
    };
    use crate::mir6502::parameter_homes::ResidenceCalls;
    use crate::runtime::Runtime;

    let source = "MODULE APP USE SYS REAL number=$0600, input=$0610 LONGCARD result=$0620
        PROC Main()
          number=1.25 SYS.PrintR(@number)
          number=1.25 SYS.PrintRE(@number)
          number=1.25 SYS.PrintRD(1,@number)
          number=1.25 SYS.PrintRDE(1,@number)
          SYS.InputR(@input) SYS.InputRD(1,@input)
          SYS.PrintLC(123456) SYS.PrintLCE(123456)
          SYS.PrintLCD(1,123456) SYS.PrintLCDE(1,123456)
          SYS.PrintLI(-123456) SYS.PrintLIE(-123456)
          SYS.PrintLID(1,-123456) SYS.PrintLIDE(1,-123456)
          result=SYS.InputLC() result=SYS.InputLCD(1)
          result=SYS.InputLI() result=SYS.InputLID(1)
          SYS.PrintR(@number) SYS.InputRD(1,$00E0)
        RETURN ENDMODULE";
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        for default_error_vector in [true, false] {
            let config = crate::mir6502::Mir6502Config {
                default_error_vector,
                ..crate::mir6502::Mir6502Config::optimized()
            };
            let program = crate::mir6502::materialize_program_with_origin_and_runtime(
                crate::mir6502::lower_program(&checked_nir(source)).unwrap(),
                &config, 0x3000, runtime,
            ).unwrap();
            let main = program.routines.iter().find(|r| r.abi == MirRoutineAbi::ProgramEntry).unwrap();
            let mut seen = Vec::new();
            let mut residence = ResidenceCalls::at_origin(&program, MirCalleeEntryStage::ActualEntry, 0x3000);
            for block in &main.blocks {
                for (op_index, op) in block.ops.iter().enumerate() {
                    let MirOp::Call { abi, .. } = op else { continue; };
                    let Some(binding) = &abi.library else { continue; };
                    if !matches!(binding.sys_review, Some(SysReview::NativeNumericIo(_))) {
                        continue;
                    }
                    let site = MirSite::Op { block: block.id, op_index };
                    let writes = native_io_return_writes(&program, main, site, op, Some(0x3000), None);
                    let name = &binding.interface.name;
                    if writes.is_some() {
                        assert!(residence.home_writes_at(main, site, op).is_ok(), "{runtime:?} {name}");
                    }
                    if seen.is_empty() && default_error_vector {
                        let mut changed = program.clone();
                        let converter = changed.routines.iter_mut()
                            .find(|routine| routine.name.ends_with("::SysStrR")).unwrap();
                        converter.blocks.clear();
                        assert!(native_io_return_writes(&changed, main, site, op, Some(0x3000), None).is_none());
                    }
                    if matches!(name.as_str(), "SYS.InputR" | "SYS.InputRD")
                        && let Some(MirKnownMemoryWrites::Pointee { numeric, .. }) = &writes
                    {
                        assert!(numeric.contains(&(0x0610, 6)), "{runtime:?} {name}");
                    }
                    seen.push((name.as_str(), writes.is_some()));
                }
            }
            let actual: Vec<_> = seen.iter().map(|&(_, bounded)| bounded).collect();
            assert_eq!(actual, [vec![default_error_vector; 18], vec![false; 2]].concat(), "{runtime:?}: {seen:?}");
        }
    }
}


#[test]
fn native_wide_output_preserves_a_live_zero_page_home() {
    use crate::mir6502::{self, Mir6502Config};
    use crate::runtime::Runtime;

    let program = checked_nir("MODULE APP USE SYS CARD result=$0600
        CARD FUNC Across(CARD keep)
          SYS.PrintLC(123456) keep==+1
          SYS.PrintLI(-123456) keep==+1
        RETURN(keep)
        PROC Main() result=Across($BEEF) RETURN ENDMODULE");
    let config = Mir6502Config {
        default_error_vector: true,
        ..Mir6502Config::optimized()
    };
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        let output = mir6502::generate_output_with_config_and_runtime(
            &program, 0x3000, &config, runtime,
        ).unwrap();
        let home = output.map.storage_symbols.iter()
            .find(|symbol| symbol.name.starts_with("M_APP_ACROSS_KEEP_")).unwrap();
        assert!(home.address < 0xff, "{runtime:?}: {home:?}");
    }
}
