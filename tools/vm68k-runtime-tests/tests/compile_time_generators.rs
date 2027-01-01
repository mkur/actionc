mod common;
use actionc::compiler::native::{NativeCompileOptions, compile_file};
use actionc_vm68k_tests::Machine;

#[test]
fn generated_words_are_big_endian_and_writable() {
    let explicit = include_str!("../../../fixtures/runtime/generated_words.act");
    let inferred = explicit
        .replace("values(2)=", "values=")
        .replace("order(2)=", "order=");
    assert_ne!(explicit, inferred);
    for input in [explicit, inferred.as_str()] {
        let source = common::Source::new(input);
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
            let values = image.symbol("values").unwrap();
            vm.write_scalar(image.symbol("index").unwrap(), 0).unwrap();
            assert_eq!(vm.read_array(values).unwrap(), [0x12ff, 0x1300]);
            vm.run(10_000).assert_completed();
            assert_eq!(
                vm.read_scalar(image.symbol("result").unwrap()).unwrap(),
                0x1300
            );
            assert_eq!(vm.read_array(values).unwrap(), [0xabcd, 0x1300]);
        }
    }
}

#[test]
fn generated_sine_tables_are_readable_at_runtime() {
    let source = common::Source::new(include_str!("../../../fixtures/runtime/generated_sine.act"));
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
        vm.write_scalar(image.symbol("index").unwrap(), 8).unwrap();
        vm.run(10_000).assert_completed();
        assert_eq!(
            vm.read_scalar(image.symbol("result").unwrap()).unwrap(),
            8 + 0x52
        );
    }
}
