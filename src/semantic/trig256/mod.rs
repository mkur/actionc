//! Integer trigonometry for the compile-time evaluator.
mod table;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trig256 {
    Sin,
    Cos,
}

impl Trig256 {
    pub(super) fn evaluate(self, phase: u8, amplitude: u8) -> i16 {
        let phase = match self {
            Self::Sin => phase,
            Self::Cos => phase.wrapping_add(64),
        };
        let half = phase & 127;
        let index = half.min(128 - half);
        let product = u64::from(table::QUARTER[usize::from(index)]) * u64::from(amplitude);
        // Round the magnitude once, then restore the sign for negative halves.
        let magnitude = ((product + (1 << 23)) >> 24) as i16;
        if phase < 128 { magnitude } else { -magnitude }
    }
}
