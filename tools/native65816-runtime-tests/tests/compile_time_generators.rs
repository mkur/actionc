mod support;
use support::{context::symbol, *};

#[test]
fn generated_words_are_little_endian_and_writable() {
    let explicit = include_str!("../../../fixtures/runtime/generated_words.act");
    let inferred = explicit
        .replace("values(2)=", "values=")
        .replace("order(2)=", "order=");
    assert_ne!(explicit, inferred);
    for input in [explicit, inferred.as_str()] {
        for optimize in [false, true] {
            let image = compile(input, optimize);
            let mut h = Harness::new(&image, &caller(image.entry), 0);
            h.bus.ram[symbol(&image, "index") as usize] = 0;
            h.run();
            h.guards(0);
            assert_eq!(h.global(&image, "changed", 2), 0xabcd);
            let result = symbol(&image, "result") as usize;
            assert_eq!(&h.bus.ram[result..result + 2], &[0, 0x13]);
        }
    }
}

#[test]
fn generated_sine_tables_are_readable_at_runtime() {
    for optimize in [false, true] {
        let image = compile(
            include_str!("../../../fixtures/runtime/generated_sine.act"),
            optimize,
        );
        let mut h = Harness::new(&image, &caller(image.entry), 0);
        h.bus.ram[symbol(&image, "index") as usize] = 8;
        h.run();
        h.guards(0);
        assert_eq!(h.global(&image, "result", 1), 8 + 0x52);
    }
}
