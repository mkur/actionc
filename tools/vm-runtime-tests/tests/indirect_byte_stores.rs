use actionc::compiler::{OptimizationGoal, Runtime};
use actionc::mir6502::{self, Mir6502Config};
#[path = "support/fixed_point.rs"]
#[allow(dead_code)]
mod support;
fn lower(source: &str) -> actionc::nir::NirProgram {
    let ast = actionc::parser::parse(&actionc::lexer::tokenize(source).unwrap()).unwrap();
    let model =
        actionc::semantic::analyze_with_options(&ast, actionc::semantic::SemanticOptions::modern())
            .unwrap();
    let sem = actionc::semantic::ir::lower_program(&ast, &model);
    actionc::nir::optimize_program(&actionc::nir::lower_program(&sem)).unwrap()
}

#[atari_test::case]
fn indexed_copy_preserves_two_reads_and_wraps_before_the_base_addition() {
    for rt in atari_test::runtimes!(Runtime) {
        let cases = (-3i8..=3)
            .map(|steps| (OptimizationGoal::Size, steps))
            .chain([
                (OptimizationGoal::Balanced, 0),
                (OptimizationGoal::Balanced, 2),
                (OptimizationGoal::Speed, 0),
                (OptimizationGoal::Speed, -3),
            ]);
        for (optimization_goal, steps) in cases {
            let same = steps <= 0;
            let source = if steps == 0 {
                "i".to_owned()
            } else if same {
                format!("i{steps}")
            } else {
                format!("j+{steps}")
            };
            let table = if steps % 2 == 0 { 0x5000 } else { 0x50ff };
            let dest = if steps == 0 { table } else { 0x60ff };
            let nir = lower(
                &format!(
                    "BYTE i=$600, j=$601, n=$602
                BYTE ARRAY data(256)=$TABLE
                CARD stamp=$604
                PROC Mark(CARD k) stamp=k RETURN
                PROC Main()
                 BYTE POINTER p
                 Mark($1234)
                 p=$DEST
                 WHILE n DO
                  p(i)=data({source})
                  n==-1
                 OD
                RETURN"
                )
                .replace("TABLE", &format!("{table:04X}"))
                .replace("DEST", &format!("{dest:04X}")),
            );
            let config = Mir6502Config {
                optimization_goal,
                ..Mir6502Config::optimized()
            };
            let out = mir6502::generate_output_with_config_and_runtime(&nir, 0x31ff, &config, rt)
                .unwrap();
            let index = [0xac, 0, 6, 0xae, u8::from(!same), 6];
            let at = out
                .bytes
                .windows(6)
                .position(|s| s == index)
                .unwrap_or_else(|| panic!("{rt:?} {optimization_goal:?} {steps} {:x?}", out.bytes));
            let (mut vm, profile) = support::vm_for(rt);
            vm.load_atari_object_for_execution(profile, &actionc::codegen::format_load_file(&out))
                .unwrap();
            let [lo, hi] = out.run_address.to_le_bytes();
            vm.bus_mut()
                .ram_mut()
                .map(0x680, &[0x20, lo, hi, 0xea])
                .unwrap();
            for i in 0..=255u8 {
                let j = i.wrapping_add(17);
                let read = table + u16::from(j.wrapping_add_signed(steps));
                let dst = dest + u16::from(i);
                let value = j ^ 0x55;
                let ram = vm.bus_mut().ram_mut();
                ram.write(0x600, i);
                ram.write(0x601, j);
                ram.write(0x602, 1);
                ram.write(dst - 1, 0x5a);
                ram.write(dst, !value);
                ram.write(dst + 1, 0xa5);
                ram.write(read, value);
                let sp = vm.cpu().registers().sp;
                vm.set_pc(0x680);
                let mut reads = 0;
                for _ in 0..128 {
                    let pc = vm.cpu().registers().pc;
                    if pc == 0x683 {
                        break;
                    }
                    if pc == out.origin + at as u16 + 3 {
                        reads += 1;
                        assert_eq!(vm.cpu().registers().y, i);
                        if same {
                            vm.bus_mut().ram_mut().write(0x600, j);
                        }
                    }
                    vm.step_cpu().unwrap();
                }
                assert_eq!(reads, 1);
                assert_eq!(vm.cpu().registers().pc, 0x683);
                assert_eq!(vm.cpu().registers().sp, sp);
                let ram = vm.bus().ram();
                assert_eq!(ram.read(dst), value);
                assert_eq!((ram.read(dst - 1), ram.read(dst + 1)), (0x5a, 0xa5));
                assert_eq!(ram.read(read), value);
                assert_eq!(ram.read_word(0x604), 0x1234);
            }
        }
    }
}
