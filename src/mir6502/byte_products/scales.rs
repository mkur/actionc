//! Unsigned byte scales expressible with shifts and at most one add or subtract.
//! The input is captured once. Consumers choose the required result lanes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::mir6502) enum Scale {
    Shift(u8),
    Add { p: u8, q: u8 },
    Sub { p: u8, q: u8 },
}

pub(in crate::mir6502) fn forms(k: u8) -> impl Iterator<Item = Scale> {
    let q = k.trailing_zeros() as u8;
    let odd = u16::from(k) >> q;
    // The upper neighbor of 255 must remain representable. For odd part
    // three both forms exist, with the shorter addition first.
    let pair = match odd {
        0 => [None, None],
        1 => [Some(Scale::Shift(q)), None],
        _ => [
            (odd - 1).is_power_of_two().then(|| Scale::Add {
                p: (odd - 1).trailing_zeros() as u8,
                q,
            }),
            (odd + 1).is_power_of_two().then(|| Scale::Sub {
                p: (odd + 1).trailing_zeros() as u8,
                q,
            }),
        ],
    };
    pair.into_iter().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scale_enumeration_is_complete_and_preserves_both_widths() {
        let (mut factors, mut count, mut added) = (0, 0, 0);
        for k in 0..=u8::MAX {
            let mut expected = Vec::new();
            for q in 0..8 {
                if 1u16 << q == u16::from(k) {
                    expected.push(Scale::Shift(q));
                }
                for p in 1..=8 - q {
                    let pow = 1u16 << p;
                    if (pow + 1) << q == u16::from(k) {
                        expected.push(Scale::Add { p, q });
                    }
                    if p > 1 && (pow - 1) << q == u16::from(k) {
                        expected.push(Scale::Sub { p, q });
                    }
                }
            }
            assert_eq!(forms(k).collect::<Vec<_>>(), expected, "factor {k}");
            factors += usize::from(!expected.is_empty());
            for form in expected {
                count += 1;
                added += usize::from(matches!(form, Scale::Add { .. }));
                for u in 0..=255u16 {
                    let x = u as u8;
                    let (wide, low) = match form {
                        Scale::Shift(n) => (u << n, x << n),
                        Scale::Add { p, q } => {
                            (((u << p) + u) << q, ((u << p) as u8).wrapping_add(x) << q)
                        }
                        Scale::Sub { p, q } => {
                            (((u << p) - u) << q, ((u << p) as u8).wrapping_sub(x) << q)
                        }
                    };
                    assert_eq!(wide, u * u16::from(k));
                    assert_eq!(low, x.wrapping_mul(k));
                }
            }
        }
        assert_eq!((factors, count, added), (57, 64, 28));
    }
}
