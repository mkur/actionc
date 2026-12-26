//! Exercise different indices of the same pointer on either side of a call.
pub fn source(zp: bool, writes: bool) -> String {
    let input =
        include_str!("../../fixtures/runtime/late_producer_cleanup.act").replace("\r\n", "\n");
    let transform = |text: &str| {
        let mut text = text.replace("\r\n", "\n");
        for (old, new) in [
            (
                "text(index)=Convert(text(index))",
                "text(7-index)=Convert(text(3-index))",
            ),
            (
                "BYTE index",
                if zp { "BYTE index=$E0" } else { "BYTE index" },
            ),
        ] {
            assert_eq!(text.matches(old).count(), 1);
            text = text.replace(old, new);
        }
        if writes {
            for (old, new) in [
                ("BYTE FUNC Convert", "BYTE POINTER other\nBYTE FUNC Convert"),
                ("  IF c<32", "  other(index)=c\n  IF c<32"),
                ("  Transform($7200)", "  other=$7400\n  Transform($7200)"),
            ] {
                assert_eq!(text.matches(old).count(), 1);
                text = text.replace(old, new);
            }
        }
        text
    };
    let lf = transform(&input);
    assert_eq!(lf, transform(&input.replace('\n', "\r\n")));
    lf
}
