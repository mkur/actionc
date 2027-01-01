use actionc::compiler::{CompileMode, CompileOptions, OptimizationGoal, Runtime, compile_file};
use actionc_vm::{CompilerVm, ExecutionProfile, RunRequest, StopReason, VmRunner};
use std::path::Path;

fn image(source: &Path, goal: OptimizationGoal) -> Vec<u8> {
    let options = CompileOptions::for_mode(CompileMode::Mir6502)
        .with_runtime(Runtime::Standalone)
        .with_optimization_goal(goal);
    compile_file(source, &options)
        .unwrap()
        .object_bytes()
        .to_vec()
}

fn run(image: &[u8], input: u8, len: u16) -> Vec<u8> {
    run_with_stack(image, input, len).0
}

fn run_with_stack(image: &[u8], input: u8, len: u16) -> (Vec<u8>, u8) {
    let mut vm = CompilerVm::default();
    vm.load_bundled_altirra_os().unwrap();
    vm.load_atari_object_for_execution(ExecutionProfile::StandaloneObject, image)
        .unwrap();
    vm.bus_mut().ram_mut().write(0x600, input);
    let result = VmRunner::new(vm).run(RunRequest {
        stop_after_pc: Some(0x07f0),
        max_steps: 100_000,
        ..Default::default()
    });
    assert_eq!(result.stop_reason(), StopReason::PcReached { pc: 0x07f0 });
    (
        (0x601..0x601 + len)
            .map(|p| result.vm.bus().ram().read(p))
            .collect(),
        result.vm.cpu().registers().sp,
    )
}

#[atari_test::case]
fn mir6502_standalone_two_reads() {
    for goal in [OptimizationGoal::Balanced, OptimizationGoal::Size] {
        let reference = image(Path::new("fixtures/typed-error-reference.act"), goal);
        let checked = image(
            Path::new("../../fixtures/nir/typed_error_propagation.act"),
            goal,
        );
        for (fail, expected) in [
            (0, [2, 2, 0x55, 0x88, 0xa5]),
            (1, [1, 1, 0x88, 0, 0xa5]),
            (2, [2, 1, 0x88, 0, 0xa5]),
        ] {
            assert_eq!(run(&reference, fail, 5), expected);
            assert_eq!(run(&checked, fail, 5), expected);
        }
    }
}

#[atari_test::case]
fn mir6502_standalone_handlers() {
    for goal in [OptimizationGoal::Balanced, OptimizationGoal::Size] {
        let checked = image(Path::new("fixtures/typed-handlers.act"), goal);
        for (fail, count, seen) in [(0, 3, 1), (1, 1, 42), (2, 2, 42), (3, 3, 41)] {
            assert_eq!(run(&checked, fail, 3), [count, seen, 0xa5]);
        }
    }
}

#[atari_test::case]
fn mir6502_standalone_order() {
    for goal in [OptimizationGoal::Balanced, OptimizationGoal::Size] {
        let checked = image(Path::new("fixtures/typed-order.act"), goal);
        let mut initial_sp = None;
        for (fail, expected) in [
            (0, [3, 24, 10, 42, 99, 13]),
            (1, [1, 3, 0, 0, 41, 77]),
            (2, [2, 14, 10, 0, 42, 77]),
            (3, [3, 16, 10, 0, 43, 77]),
        ] {
            let (bytes, sp) = run_with_stack(&checked, fail, 7);
            assert_eq!(sp, *initial_sp.get_or_insert(sp));
            assert_eq!(
                [bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[6]],
                expected,
                "{goal:?} {fail}"
            );
        }
    }
}

#[atari_test::case]
fn mir6502_standalone_branches() {
    for goal in [OptimizationGoal::Balanced, OptimizationGoal::Size] {
        let checked = image(Path::new("fixtures/typed-branches.act"), goal);
        for (fail, expected) in [
            (0, [5, 3, 6]),
            (1, [1, 0, 41]),
            (2, [2, 1, 42]),
            (3, [3, 2, 43]),
            (4, [4, 3, 44]),
            (5, [5, 3, 45]),
        ] {
            assert_eq!(run(&checked, fail, 3), expected, "{goal:?} {fail}");
        }
    }
}

#[atari_test::case]
fn mir6502_standalone_indirect_target_and_eager_bitwise() {
    for goal in [OptimizationGoal::Balanced, OptimizationGoal::Size] {
        let checked = image(Path::new("fixtures/typed-indirect.act"), goal);
        for (fail, expected) in [(0, [2, 11, 0]), (1, [1, 0, 41]), (2, [2, 11, 42])] {
            assert_eq!(run(&checked, fail, 3), expected, "{goal:?} {fail}");
        }
    }
}

#[allow(dead_code)]
#[path = "support/fixed_point.rs"]
mod support;
#[allow(dead_code)]
#[path = "support/variant_values.rs"]
mod variants;

#[atari_test::case]
fn mir6502_standalone_forwards_between_error_and_legacy_failed() {
    let source = support::Source::new(
        "TYPE Legacy=VARIANT [FAILED [BYTE code] OK [BYTE value]]
         TYPE Result<T,E>=VARIANT [OK [T value] ERROR [E error]]
         BYTE input=$600,output=$601
         PROC Done=$07F0()
         Legacy FUNC Read()
           IF input=0 THEN RETURN(Legacy.FAILED(37)) FI
         RETURN(Legacy.OK(input))
         Result<CARD,BYTE> FUNC ReadWord()
           LET n=Read()?
           IF n=1 THEN RETURN(Result<CARD,BYTE>.ERROR(42)) FI
         RETURN(Result<CARD,BYTE>.OK(CARD(n)+256))
         Legacy FUNC Finish()
           LET n=ReadWord()?
         RETURN(Legacy.OK(BYTE(n)+1))
         PROC Main()
           CASE Finish() OF
             WHEN Legacy.OK(n) THEN output=n
             WHEN Legacy.FAILED(reason) THEN output=reason
           ESAC
           Done()
         RETURN",
    );
    for goal in [OptimizationGoal::Balanced, OptimizationGoal::Size] {
        let object = image(&source.0, goal);
        for (input, expected) in [(0, 37), (1, 42), (2, 3)] {
            assert_eq!(run(&object, input, 1), [expected], "{goal:?} {input}");
        }
    }
}

#[atari_test::case]
fn mir6502_standalone_aggregate_validation() {
    for goal in [OptimizationGoal::Balanced, OptimizationGoal::Size] {
        for (outer, inner, expected) in [
            (0, 1, None),
            (3, 1, None),
            (1, 0, None),
            (1, 3, None),
            (2, 0, None),
            (2, 3, None),
            (1, 1, Some(12)),
            (1, 2, Some(13)),
            (2, 1, Some(21)),
            (2, 2, Some(22)),
        ] {
            let code = support::Source::new(&format!(
                "TYPE V=VARIANT [A B [BYTE n]] TYPE R=VARIANT [OK [V data] FAILED [V err]]
                 R item BYTE POINTER raw BYTE out=$0600
                 BYTE FUNC Test()
                   ON V(err) CASE err OF WHEN V.A THEN RETURN(21) WHEN V.B(n) THEN RETURN(n+9) ESAC
                   CASE item? OF WHEN V.A THEN RETURN(12) WHEN V.B(n) THEN RETURN(n) ESAC
                 PROC Main()
                   raw=BYTE POINTER(@item) raw(0)={outer} raw(1)={inner} raw(2)=13
                   out=41 out=Test() DO OD RETURN"
            ));
            let options = CompileOptions::for_mode(CompileMode::Mir6502)
                .with_runtime(Runtime::Standalone)
                .with_origin(0x3000)
                .with_initial_error_handler_exits(false)
                .with_optimization_goal(goal);
            let image = compile_file(&code.0, &options).unwrap();
            let output = variants::execute(
                image.object_bytes(),
                Runtime::Standalone,
                expected.is_none().then_some(105),
            );
            assert_eq!(
                output[0],
                expected.unwrap_or(41),
                "{goal:?} {outer} {inner}"
            );
        }
    }
}

#[atari_test::case]
fn mir6502_standalone_aggregate_snapshots_and_partial_construction() {
    for goal in [OptimizationGoal::Balanced, OptimizationGoal::Size] {
        let checked = image(Path::new("fixtures/typed-aggregate.act"), goal);
        for (fail, expected) in [
            (0, [2, 42, 7, 9, 13]),
            (1, [1, 41, 7, 9, 10]),
            (2, [2, 41, 7, 9, 10]),
        ] {
            assert_eq!(run(&checked, fail, 5), expected, "{goal:?} {fail}");
        }
    }
}

#[atari_test::case]
fn mir6502_standalone_volatile_operands_are_read_once_on_their_paths() {
    let source = support::Source::new(
        "TYPE R=VARIANT [OK [BYTE n] FAILED [BYTE e]]
        VOLATILE BYTE first=$610,port=$611,last=$612,handler=$613
        BYTE output=$601
        PROC Done=$07F0()
        R FUNC Next()
          LET value=port
          IF value=0 THEN RETURN(R.FAILED(41)) FI
        RETURN(R.OK(value))
        BYTE FUNC Report(BYTE e)
        RETURN(e+handler)
        BYTE FUNC Read()
          ON BYTE(e) RETURN(Report(e))
        RETURN(first+Next()?+last)
        PROC Main()
          output=Read()
          Done()
        RETURN",
    );
    for goal in [OptimizationGoal::Balanced, OptimizationGoal::Size] {
        let object = image(&source.0, goal);
        for (port, expected, end) in [(2, 6, 0x612), (0, 42, 0x613)] {
            let mut vm = CompilerVm::default();
            vm.load_bundled_altirra_os().unwrap();
            vm.load_atari_object_for_execution(ExecutionProfile::StandaloneObject, &object)
                .unwrap();
            vm.bus_mut().ram_mut().map(0x610, &[1, port, 3, 1]).unwrap();
            for addr in 0x610..=0x613 {
                vm.bus_mut().add_watchpoint(addr);
            }
            vm.bus_mut().clear_events();
            let run = VmRunner::new(vm).run(RunRequest {
                stop_after_pc: Some(0x7f0),
                max_steps: 100_000,
                ..Default::default()
            });
            assert_eq!(run.stop_reason(), StopReason::PcReached { pc: 0x7f0 });
            let reads = run
                .vm
                .bus()
                .events()
                .iter()
                .filter(|e| {
                    e.access == actionc_vm::BusAccess::Read && (0x610..=0x613).contains(&e.address)
                })
                .map(|e| e.address)
                .collect::<Vec<_>>();
            assert_eq!(reads, [0x610, 0x611, end], "{goal:?}");
            assert_eq!(run.memory().read(0x601), expected);
        }
    }
}

#[atari_test::case]
fn mir6502_standalone_scalar_join_preserves_pending_index_and_handler() {
    let source = support::Source::new(
        "TYPE Result=VARIANT [FAILED [BYTE e] OK [BYTE v]]
         BYTE mode=$600,out=$601,calls=$602,errors=$603
         BYTE ARRAY items=$604
         PROC Done=$07F0()
         BYTE FUNC Index()
           calls==+1
         RETURN(1)
         Result FUNC Next(BYTE n)
           IF n=0 THEN RETURN(Result.FAILED(37)) FI
         RETURN(Result.OK(n+1))
         BYTE FUNC Report(BYTE e)
           errors==+1
         RETURN(e)
         BYTE FUNC Take(BYTE n)
           ON BYTE(e) RETURN(Report(e))
           items(Index())=Next(n)?+2
         RETURN(99)
         PROC Main()
           calls=0 errors=0 items(0)=11 items(1)=12 items(2)=13
           out=Take(mode)
           Done()
         RETURN",
    );
    for goal in [OptimizationGoal::Balanced, OptimizationGoal::Size] {
        let object = image(&source.0, goal);
        let (hit, sp) = run_with_stack(&object, 4, 6);
        assert_eq!(hit, [99, 1, 0, 11, 7, 13]);
        let (miss, other) = run_with_stack(&object, 0, 6);
        assert_eq!(miss, [37, 1, 1, 11, 12, 13]);
        assert_eq!(sp, other);
    }
}

fn checked_output(source: &str, fault: Option<u8>) -> Vec<u8> {
    let source = support::Source::new(source);
    let options = CompileOptions::for_mode(CompileMode::Mir6502)
        .with_runtime(Runtime::Standalone)
        .with_origin(0x3000)
        .with_initial_error_handler_exits(false);
    let image = compile_file(&source.0, &options).unwrap();
    variants::execute(image.object_bytes(), Runtime::Standalone, fault)
}

#[atari_test::case]
fn mir6502_standalone_nested_case_checks_even_ignored_active_elements() {
    for (prefix, one, two) in [("", "out=1", "out=2"), ("out=", "1", "2")] {
        for (outer, inner, expected) in [
            (0, 1, None),
            (3, 1, None),
            (2, 0, None),
            (2, 3, None),
            (1, 0, Some(2)),
            (2, 1, Some(1)),
        ] {
            let bytes = checked_output(
                &format!(
                    "TYPE Inner=VARIANT [OFF ON] TYPE Container=[Inner ARRAY entries(2)]
                 TYPE Value=VARIANT [NONE SOME [Container value]]
                 Value item BYTE out=$0600 BYTE POINTER raw
                 PROC Main()
                   raw=BYTE POINTER(@item) raw(0)={outer} raw(1)=2 raw(2)={inner}
                   out=41
                   {prefix}CASE item OF
                   WHEN Value.SOME(_) THEN {one}
                   WHEN Value.NONE THEN {two}
                   ESAC
                   DO OD RETURN"
                ),
                expected.is_none().then_some(105),
            );
            assert_eq!(bytes[0], expected.unwrap_or(41));
        }
    }
}

#[atari_test::case]
fn mir6502_standalone_checked_static_binding_waits_for_reentry_and_validation() {
    for (result, fault) in [("R.OK(n)", None), ("source", Some(105))] {
        let bytes = checked_output(
            &format!(
                "TYPE R=VARIANT [OK [BYTE n] FAILED] R source BYTE out=$0600,phase=$0601
                 R FUNC Make(BYTE n) RETURN({result})
                 BYTE FUNC Visit(BYTE level)
                   IF level=0 THEN phase=1 RETURN(17) FI
                   LET saved=Make(Visit(0))
                   phase=2
                   CASE saved OF WHEN R.OK(n) THEN RETURN(n) WHEN R.FAILED THEN RETURN(99) ESAC
                 PROC Main()
                   out=41 out=Visit(1)
                   DO OD RETURN"
            ),
            fault,
        );
        assert_eq!(
            &bytes[..2],
            if fault.is_some() { &[41, 1] } else { &[17, 2] }
        );
    }
}

#[atari_test::case]
fn mir6502_standalone_active_error_must_be_valid_before_handler_entry() {
    for tag in [0, 3] {
        let bytes = checked_output(
            &format!(
                "TYPE V=VARIANT [A B] TYPE R=VARIANT [FAILED [V err] OK]
                 R item BYTE POINTER raw BYTE out=$0600
                 PROC Test()
                   ON V(err)
                   BEGIN
                     out=99 RETURN
                   END
                   item?
                 RETURN
                 PROC Main()
                   raw=BYTE POINTER(@item) raw(0)=1 raw(1)={tag}
                   out=41 Test() out=42 DO OD RETURN"
            ),
            Some(105),
        );
        assert_eq!(bytes[0], 41);
    }
}

#[atari_test::case]
fn mir6502_standalone_guard_mutation_preserves_snapshot_and_invalidates_source() {
    let bytes = checked_output(
        "TYPE V=VARIANT [A B] TYPE R=VARIANT [NONE SOME [V inner]]
         R item BYTE POINTER raw BYTE out=$0600,calls=$0601
         BYTE FUNC Damage()
           calls==+1 raw(1)=0
         RETURN(1)
         PROC Main()
           calls=0 item=R.SOME(V.B) raw=BYTE POINTER(@item)
           CASE item OF
           WHEN R.SOME(saved) IF Damage() THEN
             CASE saved OF WHEN V.A THEN out=99 WHEN V.B THEN out=41 ESAC
           ELSE out=98 ESAC
           CASE item OF WHEN R.NONE THEN out=97 WHEN R.SOME(_) THEN out=96 ESAC
           DO OD RETURN",
        Some(105),
    );
    assert_eq!(&bytes[..2], &[41, 1]);
}

#[atari_test::case]
fn mir6502_standalone_uncertain_self_copy_and_partial_overlap_fault_in_order() {
    for (dst, code) in [(0x700, 105), (0x701, 106)] {
        let bytes = checked_output(
            &format!(
                "TYPE R=VARIANT [A B [BYTE n]] R POINTER src,dst BYTE out=$0600
                 PROC Main()
                   src=$700 dst={dst} out=41 dst^=src^ out=42 DO OD RETURN"
            ),
            Some(code),
        );
        assert_eq!(bytes[0], 41);
        assert_eq!(&bytes[0x100..0x103], &[0xcc; 3]);
    }
}
