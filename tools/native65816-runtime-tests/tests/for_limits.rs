mod support;
use support::*;

#[test]
fn for_limits_are_captured_once_per_entry() {
    let source = include_str!("../../../fixtures/runtime/for_limits.act");
    for optimize in [false, true] {
        let image = prepare(source, optimize).compile(&layout()).unwrap().image;
        let mut h = Harness::new(&image, &caller(image.entry), 0);
        let port = image
            .data
            .iter()
            .find(|d| d.name == "port")
            .unwrap()
            .address;
        h.run();
        assert_eq!(h.bus.reads.iter().filter(|&&a| a == port).count(), 1);
        h.guards(0);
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
                h.global(&image, name, 1),
                value,
                "{name} optimize={optimize}"
            );
        }
    }
}
