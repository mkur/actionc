//! Exercise the real linked instructions, stopping at their original successors.
use actionc::{
    compiler::{OptimizationGoal, Runtime},
    mir6502::{self, Mir6502Config},
};
use actionc_vm::CompilerVm;

#[allow(dead_code)]
#[path = "support/fixed_point.rs"]
mod support;

#[test]
fn shared_jump_enters_at_opcode_and_preserves_flags_registers_and_stack() {
    let source = support::Source::new(&format!(
        "BYTE k=$600, a=$601\nPROC Main() IF k#1 AND k#2 THEN {} FI a==+3 RETURN",
        "a==+1 ".repeat(56)
    ));
    let loaded = actionc::includes::load_program_with_expanded_source(&source.0).unwrap();
    let model = actionc::semantic::analyze_with_options(
        &loaded.program,
        actionc::semantic::SemanticOptions::modern(),
    )
    .unwrap();
    let sem = actionc::semantic::ir::lower_program(&loaded.program, &model);
    let nir = actionc::nir::optimize_program(&actionc::nir::lower_program(&sem)).unwrap();
    for runtime in [Runtime::ActionCart, Runtime::Standalone] {
        for origin in [0x3000, 0x30f4] {
            let config = Mir6502Config {
                optimization_goal: OptimizationGoal::Size,
                enable_address_outlining: false,
                ..Mir6502Config::optimized()
            };
            let out =
                mir6502::generate_output_with_config_and_runtime(&nir, origin, &config, runtime)
                    .unwrap();
            let branch = out
                .relocations
                .iter()
                .find(|f| f.kind == actionc::codegen::CodegenRelocationKind::Relative8)
                .unwrap();
            let pc = origin + branch.value_offset - 1;
            let jump = origin + branch.target_offset;
            assert_eq!(out.bytes[usize::from(branch.value_offset) - 1], 0xf0);
            let at = usize::from(branch.target_offset);
            assert_eq!(out.bytes[at], 0x4c);
            let destination = u16::from_le_bytes([out.bytes[at + 1], out.bytes[at + 2]]);
            let mut vm = CompilerVm::default();
            vm.bus_mut().ram_mut().map(origin, &out.bytes).unwrap();
            for bits in 0u8..64 {
                let flags = (bits & 15) | ((bits & 48) << 2) | 0x30;
                // Seed all six flags through PLP after loading A, X, Y and SP.
                vm.bus_mut()
                    .ram_mut()
                    .map(
                        0x680,
                        &[
                            0xa2, 0xec, 0x9a, 0xa9, flags, 0x48, 0xa9, 0x92, 0xa2, 0x5b, 0xa0,
                            0xce, 0x28,
                        ],
                    )
                    .unwrap();
                vm.set_pc(0x680);
                for _ in 0..8 {
                    vm.step_cpu().unwrap();
                }
                vm.bus_mut().ram_mut().write(0x601, 0x55);
                vm.set_pc(pc);
                let mut expected = vm.cpu().registers();
                let start = vm.cpu().cycles();
                let step = vm.step_cpu().unwrap();
                if flags & 2 != 0 {
                    assert_eq!(step.registers_after.pc, jump);
                    let changes_page = (pc + 2) >> 8 != jump >> 8;
                    assert_eq!(changes_page, origin == 0x30f4);
                    // actionc-vm omits the taken-page penalty. The linked py65
                    // check measures both costs on the production instructions.
                    if !changes_page {
                        assert_eq!(step.cycles - start, 3);
                    }
                    assert_eq!(vm.step_cpu().unwrap().cycles - step.cycles, 3);
                    expected.pc = destination;
                } else {
                    assert_eq!(step.cycles - start, 2);
                    expected.pc = pc + 2;
                }
                assert_eq!(vm.cpu().registers(), expected);
                assert_eq!(vm.bus().ram().read(0x601), 0x55);
            }
        }
    }
}

#[test]
fn guarded_increment_preserves_the_back_edge_even_when_the_counter_wraps() {
    let source =
        "BYTE i=$600, n=$602 BYTE ARRAY tab=$70FF PROC Main() FOR i=1 TO n DO tab(i)=i OD RETURN";
    let ast = actionc::parser::parse(&actionc::lexer::tokenize(source).unwrap()).unwrap();
    let model =
        actionc::semantic::analyze_with_options(&ast, actionc::semantic::SemanticOptions::modern())
            .unwrap();
    let sem = actionc::semantic::ir::lower_program(&ast, &model);
    let nir = actionc::nir::optimize_program(&actionc::nir::lower_program(&sem)).unwrap();
    let cfg = Mir6502Config {
        optimization_goal: OptimizationGoal::Size,
        enable_address_outlining: false,
        ..Mir6502Config::optimized()
    };
    for runtime in [Runtime::Standalone, Runtime::ActionCart] {
        for origin in [0x3000, 0x30e0] {
            let out = mir6502::generate_output_with_config_and_runtime(&nir, origin, &cfg, runtime)
                .unwrap();
            let at = out
                .bytes
                .windows(11)
                .position(|w| {
                    w[..5] == [0xad, 0, 6, 0xc9, 0xff]
                        && w[5] == 0xb0
                        && w[7..11] == [0xee, 0, 6, 0x90]
                })
                .expect("LDA i, CMP #$FF, BCS exit, INC i, BCC header");
            let dest = |pc: usize| {
                let f = out
                    .relocations
                    .iter()
                    .find(|f| f.value_offset as usize == pc + 1)
                    .unwrap();
                assert_eq!(f.kind, actionc::codegen::CodegenRelocationKind::Relative8);
                origin + f.target_offset
            };
            let header = dest(at + 10);
            let exit = dest(at + 5);
            let mut vm = CompilerVm::default();
            vm.bus_mut().ram_mut().map(origin, &out.bytes).unwrap();
            for i in 0..=u8::MAX {
                vm.bus_mut().ram_mut().write(0x600, i);
                vm.set_pc(origin + at as u16);
                for _ in 0..3 {
                    vm.step_cpu().unwrap();
                }
                if i == 255 {
                    assert_eq!(vm.cpu().registers().pc, exit);
                    assert_eq!(vm.bus().ram().read(0x600), 255);
                    continue;
                }
                if i == 0 {
                    vm.bus_mut().ram_mut().write(0x600, 255);
                }
                vm.step_cpu().unwrap();
                let mut expected = vm.cpu().registers();
                assert_eq!(expected.status & 3, if i == 0 { 2 } else { 0 });
                expected.pc = header;
                vm.step_cpu().unwrap();
                assert_eq!(vm.cpu().registers(), expected);
                assert_eq!(vm.bus().ram().read(0x600), if i == 0 { 0 } else { i + 1 });
            }
        }
    }
}
