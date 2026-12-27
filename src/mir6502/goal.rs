//! Profitability only. Selectors establish legality and check their resource limits first.
use crate::compiler::OptimizationGoal;

/// Both positions are payload offsets. The 6502 tests the page after fetching
/// the displacement, even if the opcode itself is on the previous page.
pub(super) fn branch_crosses_page(origin: u16, pc: usize, target: usize) -> bool {
    let base = usize::from(origin);
    (base + pc + 2) >> 8 != (base + target) >> 8
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Timing {
    Faster(u32),
    // A lower bound of zero proves non-regression, not necessarily equality.
    NoWorse,
    Slower,
    Uncertain,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Change {
    pub bytes: i64,
    pub before_end: Option<u32>,
    pub after_end: Option<u32>,
}

impl Change {
    pub fn between(before: (usize, Option<u32>), after: (usize, Option<u32>)) -> Self {
        // Both Atari images use identical one-segment packaging.
        Self {
            bytes: after.0 as i64 - before.0 as i64,
            before_end: before.1,
            after_end: after.1,
        }
    }

    pub fn decide(
        self,
        goal: OptimizationGoal,
        timing: Timing,
        balanced: bool,
        allow_penalty: bool,
    ) -> Result<(), &'static str> {
        use OptimizationGoal::*;
        let faster = matches!(timing, Timing::Faster(n) if n > 0);
        match goal {
            Balanced if balanced => Ok(()),
            Balanced => Err("declined-non-improvement"),
            Size if !self
                .before_end
                .zip(self.after_end)
                .is_some_and(|(a, b)| b <= a) =>
            {
                Err("declined-occupied-extent")
            }
            Size if self.bytes > 0 => Err("declined-image-growth"),
            Size if self.bytes < 0 && allow_penalty => Ok(()),
            _ if faster || (self.bytes < 0 && timing == Timing::NoWorse) => Ok(()),
            _ => Err("declined-non-improvement"),
        }
    }

    pub fn report(
        self,
        trace: &super::trace::Trace,
        goal: OptimizationGoal,
        selector: &str,
        timing: Option<Timing>,
        charge: usize,
        result: Result<(), &'static str>,
    ) {
        trace.event("goal-comparison", || {
            serde_json::json!({
                "selector": selector, "goal": format!("{goal:?}"), "image_delta": self.bytes,
                "before_end":self.before_end, "after_end":self.after_end,
                "timing":timing.map(|t|format!("{t:?}")), "proposed_charge":charge,
                "committed_charge":if result.is_ok() {charge} else {0},
                "reason":result.err().unwrap_or("applied"),
            })
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use OptimizationGoal::*;
    use Timing::*;

    #[test]
    fn goal_table_is_relative_to_the_selected_image() {
        for (delta, timing, size, speed) in [
            (-1, Faster(1), true, true),
            (-1, NoWorse, true, true),
            (-1, Slower, true, false),
            (-1, Uncertain, true, false),
            (0, Faster(1), true, true),
            (0, NoWorse, false, false),
            (0, Uncertain, false, false),
            (0, Slower, false, false),
            (1, Faster(1), false, true),
            (1, NoWorse, false, false),
            (1, Slower, false, false),
            (1, Uncertain, false, false),
        ] {
            let change = Change::between((100, Some(1000)), ((100 + delta) as usize, Some(1000)));
            assert_eq!(change.bytes, delta);
            assert_eq!(change.decide(Size, timing, false, true).is_ok(), size);
            assert_eq!(change.decide(Speed, timing, false, true).is_ok(), speed);
            for old in [false, true] {
                assert_eq!(change.decide(Balanced, timing, old, true).is_ok(), old);
            }
        }
        let mut change = Change::between((101, Some(500)), (100, Some(500)));
        assert!(change.decide(Size, Slower, false, false).is_err());
        for end in [None, Some(501)] {
            change.after_end = end;
            assert!(change.decide(Size, Faster(3), false, true).is_err());
        }
    }
}
