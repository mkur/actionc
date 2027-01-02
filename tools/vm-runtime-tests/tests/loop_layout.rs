//! Exercise the real linked image, including shared exits and empty entries.
use actionc::compiler::{OptimizationGoal, Runtime};
use actionc::mir6502::{self, Mir6502Config};

#[allow(dead_code)]
#[path = "support/fixed_point.rs"]
mod support;

const SOURCE: &str = r#"
BYTE ARRAY src(64)=$7000, dst(64)=$7100, marks(512)=$8000
BYTE n=$0600, skip=$0601, i=$F0, last=$0602
CARD first=$0604, stride=$0606, k=$E2, finish=$0608

PROC Main()
  i=0
  WHILE i<n DO
    IF src(i)<128 THEN
      dst(i)=i
    FI
    i==+1
  OD
  last=i
  k=first
  IF skip=0 THEN
    WHILE k<=511 DO
      marks(k)=0
      k==+stride
    OD
  FI
  finish=k
RETURN
"#;

fn compile(
    text: &str,
    runtime: Runtime,
    enabled: bool,
    origin: u16,
    optimization_goal: OptimizationGoal,
) -> actionc::codegen::CodegenOutput {
    let source = support::Source::new(text);
    let loaded = actionc::includes::load_program_with_expanded_source(&source.0).unwrap();
    let model = actionc::semantic::analyze_with_options(
        &loaded.program,
        actionc::semantic::SemanticOptions::modern(),
    )
    .unwrap();
    let sem = actionc::semantic::ir::lower_program(&loaded.program, &model);
    let nir = actionc::nir::optimize_program(&actionc::nir::lower_program(&sem)).unwrap();
    let config = Mir6502Config {
        enable_loop_layout: enabled,
        optimization_goal,
        ..Mir6502Config::optimized()
    };
    mir6502::generate_output_with_config_and_runtime(&nir, origin, &config, runtime).unwrap()
}

#[atari_test::case]
fn speed_rotation_keeps_the_guard_and_empty_entry_distinct() {
    let source =
        include_str!("../../../fixtures/runtime/guarded_indexed_loop.act").replace("\r\n", "\n");
    for runtime in atari_test::runtimes!(Runtime) {
        let at = |text, enabled, goal| compile(text, runtime, enabled, 0x30b0, goal);
        let before = at(&source, false, OptimizationGoal::Speed);
        assert_eq!(
            before.bytes,
            at(&source, true, OptimizationGoal::Balanced).bytes
        );
        let after = at(&source, true, OptimizationGoal::Speed);
        assert_eq!(
            after.bytes,
            at(&source.replace('\n', "\r\n"), true, OptimizationGoal::Speed).bytes
        );
        assert_ne!(before.bytes, after.bytes);
        assert_eq!(before.bytes.len(), after.bytes.len());
        for out in [before, after] {
            let (mut vm, profile) = support::vm_for(runtime);
            vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&out))
                .unwrap();
            let main = out
                .routine_addresses
                .iter()
                .find(|r| r.name.eq_ignore_ascii_case("Main"))
                .unwrap()
                .address;
            for (skip, first) in [(1, 0), (0, 512), (0, 511), (0, 255), (0, 3)] {
                let ram = vm.bus_mut().ram_mut();
                ram.map(0x680, &[0x20, main as u8, (main >> 8) as u8])
                    .unwrap();
                ram.write(0x601, skip);
                ram.write_word(0x604, first);
                ram.write_word(0x606, 17);
                ram.write_word(0xe2, 0xbeef);
                ram.write(0xe9, 0);
                ram.map(0x7fff, &[0xcc; 514]).unwrap();
                let sp = vm.cpu().registers().sp;
                vm.set_pc(0x680);
                for _ in 0..10_000 {
                    if vm.cpu().registers().pc == 0x683 {
                        break;
                    }
                    vm.step_cpu().unwrap();
                }
                assert_eq!(
                    (vm.cpu().registers().pc, vm.cpu().registers().sp),
                    (0x683, sp)
                );
                let ram = vm.bus().ram();
                assert_eq!(ram.read(0xe9), if skip == 0 { 6 } else { 0 });
                let mut end = if skip == 0 { first } else { 0xbeef };
                for address in 0x7fff..=0x8200 {
                    let marked = end < 512 && address == 0x8000 + end;
                    if marked {
                        end += 17;
                    }
                    assert_eq!(ram.read(address), if marked { 0 } else { 0xcc });
                }
                assert_eq!(ram.read_word(0x608), end);
            }
        }
    }
}

#[test]
fn loops_preserve_entry_order_results_and_stack() {
    check_loops_preserve_entry_order_results_and_stack(&[Runtime::ActionCart], true);
}

#[atari_test::case]
fn loops_preserve_entry_order_results_and_stack_standalone() {
    check_loops_preserve_entry_order_results_and_stack(&[Runtime::Standalone], true);
}

#[atari_test::case]
fn standalone_semantics_loops_preserve_entry_order_results_and_stack() {
    check_loops_preserve_entry_order_results_and_stack(&[Runtime::Standalone], false);
}

fn check_loops_preserve_entry_order_results_and_stack(runtimes: &[Runtime], check_quality: bool) {
    for &runtime in runtimes {
        for origin in [0x3000, 0x30dc] {
            let control = compile(SOURCE, runtime, false, origin, OptimizationGoal::Balanced);
            let trial = compile(SOURCE, runtime, true, origin, OptimizationGoal::Balanced);
            if check_quality {
                assert_ne!(control.bytes, trial.bytes);
            }
            for output in [control, trial] {
                let image = actionc::codegen::format_load_file(&output);
                let (mut vm, profile) = support::vm_for(runtime);
                vm.load_atari_object_for_execution(profile, &image).unwrap();
                let entry = output
                    .routine_addresses
                    .iter()
                    .find(|r| r.name.eq_ignore_ascii_case("Main"))
                    .unwrap()
                    .address;
                for (n, first, step, skip) in [
                    (0, 512, 1, 0),
                    (1, 511, 1, 0),
                    (2, 255, 256, 0),
                    (63, 3, 7, 0),
                    (64, 240, 33, 1),
                ] {
                    let ram = vm.bus_mut().ram_mut();
                    ram.map(0x680, &[0x20, entry as u8, (entry >> 8) as u8, 0xea])
                        .unwrap();
                    ram.write(0x600, n);
                    ram.write(0x601, skip);
                    ram.write(0x602, 0xff);
                    ram.write_word(0x604, first);
                    ram.write_word(0x606, step);
                    ram.write_word(0x608, 0xffff);
                    ram.map(0x70ff, &[0xcc; 66]).unwrap();
                    ram.map(0x7fff, &[0xcc; 514]).unwrap();
                    let mut expected = Vec::new();
                    for i in 0..64u16 {
                        ram.write(0x7000 + i, if i % 2 == 0 { 1 } else { 200 });
                        if i < u16::from(n) {
                            expected.push((0x7000 + i, false));
                            if i % 2 == 0 {
                                expected.push((0x7100 + i, true));
                            }
                        }
                    }
                    let mut result = first;
                    while skip == 0 && result < 512 {
                        expected.push((0x8000 + result, true));
                        result += step;
                    }
                    let mut observed = Vec::new();
                    let sp = vm.cpu().registers().sp;
                    vm.set_pc(0x680);
                    let start = vm.cpu().cycles();
                    while vm.cpu().registers().pc != 0x683 {
                        assert!(vm.cpu().cycles() - start < 100_000);
                        let r = vm.cpu().registers();
                        let m = vm.bus().ram();
                        let op = m.read(r.pc);
                        let arg = m.read_word(r.pc + 1);
                        let addr = match op {
                            0xbd | 0x9d | 0xdd => Some(arg.wrapping_add(u16::from(r.x))),
                            0xb9 | 0x99 | 0xd9 => Some(arg.wrapping_add(u16::from(r.y))),
                            0xb1 | 0x91 => {
                                Some(m.read_word(arg & 255).wrapping_add(u16::from(r.y)))
                            }
                            _ => None,
                        };
                        if let Some(a @ (0x7000..=0x703f | 0x7100..=0x713f | 0x8000..=0x81ff)) =
                            addr
                        {
                            observed.push((a, matches!(op, 0x9d | 0x99 | 0x91)));
                        }
                        vm.step_cpu().unwrap();
                    }
                    assert_eq!(sp, vm.cpu().registers().sp);
                    assert_eq!(observed, expected);
                    let m = vm.bus().ram();
                    assert_eq!((m.read(0x602), m.read_word(0x608)), (n, result));
                    for a in [0x70ff, 0x7140, 0x7fff, 0x8200] {
                        assert_eq!(m.read(a), 0xcc);
                    }
                    for i in 0..64u8 {
                        assert_eq!(
                            m.read(0x7100 + u16::from(i)),
                            if i < n && i % 2 == 0 { i } else { 0xcc }
                        );
                    }
                    for i in 0..512 {
                        let marked = skip == 0 && i >= first && (i - first) % step == 0;
                        assert_eq!(m.read(0x8000 + i), if marked { 0 } else { 0xcc });
                    }
                }
            }
        }
    }
}
