#[cfg(test)]
mod study_boundaries {
    use super::*;
    fn compare(origin: u16, make: impl Fn(&mut TrackedEmitter), valid: bool) {
        let mut bytes = TrackedEmitter::with_origin(origin);
        let mut counter = TrackedEmitter::with_origin(origin);
        counter.seek_count(0);
        make(&mut bytes);
        make(&mut counter);
        assert_eq!(bytes.position(), counter.position());
        let mut expected = bytes.finish_with_relocations();
        assert_eq!(expected.is_ok(), valid);
        if let Ok(e) = &mut expected {
            e.bytes.clear();
        }
        assert_eq!(counter.finish_with_relocations(), expected);
    }
    #[test]
    fn relative_limits() {
        for d in [-129i16, -128, -127, 126, 127, 128] {
            compare(
                0x3021,
                |e| {
                    if d < 0 {
                        e.bind_label("x", SYNTHETIC_SPAN).unwrap();
                        e.emit_zeroes((-d - 2) as u16);
                    }
                    e.emit_branch_label(0xd0, "x", SYNTHETIC_SPAN);
                    if d >= 0 {
                        e.emit_zeroes(d as u16);
                        e.bind_label("x", SYNTHETIC_SPAN).unwrap();
                    }
                },
                (-128..=127).contains(&d),
            );
        }
    }
    #[test]
    fn relocations() {
        for origin in [0x00ff, 0x0100, 0x2c00, 0x30ef, 0xfffe] {
            compare(
                origin,
                |e| {
                    e.bind_label("x", SYNTHETIC_SPAN).unwrap();
                    e.emit_u16_label("x", SYNTHETIC_SPAN);
                },
                true,
            );
            compare(
                origin,
                |e| e.emit_u16_label("missing", SYNTHETIC_SPAN),
                false,
            );
        }
    }
    #[test]
    fn fixed_width() {
        compare(
            0x3021,
            |e| {
                e.emit_lda_zero_page(ZeroPage::new(0xff));
                e.emit_lda_abs(0x0100u16);
                assert_eq!(e.position(), 5);
            },
            true,
        );
    }
}
