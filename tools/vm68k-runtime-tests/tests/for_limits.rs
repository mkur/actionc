mod common;
use actionc::compiler::native::{NativeCompileOptions, compile_file};
use actionc_vm68k_tests::Machine;

#[test]
fn for_limits_are_captured_once_per_entry() {
    let source = common::Source::new(include_str!("../../../fixtures/runtime/for_limits.act"));
    for optimize in [false, true] {
        let image = compile_file(
            &source.0,
            &NativeCompileOptions {
                optimize,
                ..Default::default()
            },
        )
        .unwrap()
        .image;
        let mut vm = Machine::from_image(&image).unwrap();
        let port = image.symbol("port").unwrap().address().unwrap();
        vm.cpu.mem.trace_range(port..port + 1);
        vm.run(20_000).assert_completed();
        assert_eq!(
            vm.cpu
                .mem
                .take_trace()
                .iter()
                .filter(|(_, write)| !write)
                .count(),
            1
        );
        for (name, value) in [
            ("plain", 4),
            ("product", 7),
            ("sum", 5),
            ("nested", 6),
            ("descending", 4),
            ("reads", 3),
            ("calls", 2),
            ("seen", 7),
            ("visits", 3),
            ("up", 3),
            ("down", 3),
        ] {
            assert_eq!(
                vm.read_scalar(image.symbol(name).unwrap()).unwrap(),
                value,
                "{name} optimize={optimize}"
            );
        }
    }
}
