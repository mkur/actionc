//! Test-only inputs from independent requests. No recorded answer enters
//! either selector. Compare even the checks preceding a losing proposal.
use super::*;
use crate::mir6502::analysis::{address_ranges::Projection, counted_loops::rotated::CounterHomes};

#[derive(PartialEq)]
struct Check {
    history: usize,
    position: usize,
    family: Family,
    before: MirProgram,
    selected: MirProgram,
    routines: BTreeSet<RoutineId>,
    map: MirPhysicalMemory,
    config: Mir6502Config,
    origin: u16,
    counters: CounterHomes,
    ranges: Option<Projection>,
    valid: bool,
}

#[derive(Default)]
pub(in crate::mir6502) struct Observations {
    checks: Vec<Check>,
    result: Option<MirProgram>,
}

impl Observations {
    pub(in crate::mir6502) fn selected(&mut self, p: &MirProgram) {
        self.result = Some(p.clone());
    }
    pub(in crate::mir6502) fn compare(&self, other: &Self) {
        for (i, (a, b)) in self.checks.iter().zip(&other.checks).enumerate() {
            assert!(
                a == b,
                "different validation at check {i}, history {}, position {}, {:?}, expected {}, got {}",
                a.history,
                a.position,
                a.family,
                a.valid,
                b.valid
            );
        }
        assert_eq!(
            self.checks.len(),
            other.checks.len(),
            "changed first failure or lost checks"
        );
        assert!(self.result == other.result, "changed selected program");
    }
}

impl Preservation {
    pub(super) fn observe(
        &self,
        position: usize,
        d: &SelectedDecision,
        memory: &MirPhysicalMemory,
        ranges: Option<&MirAddressRanges<'_>>,
        config: &Mir6502Config,
        origin: u16,
        valid: bool,
    ) {
        if let Some(h) = &self.history
            && let Some(run) = &mut *h.request.fixed.lock().unwrap()
        {
            run.checks.push(Check {
                history: h.number,
                position,
                family: d.family,
                before: (*d.before).clone(),
                selected: (*d.selected).clone(),
                routines: d.routines.clone(),
                counters: self.counters.clone(),
                map: memory.clone(),
                ranges: ranges.map(|r| r.projection()),
                config: config.clone(),
                origin,
                valid,
            });
        }
    }
}

#[atari_test::case]
#[should_panic(expected = "different validation at check 0")]
fn standalone_validation_detects_wrong_success_even_when_the_winner_is_unchanged() {
    let t = super::standalone::request(Trace::disabled());
    let mut h = Preservation::new(true);
    h.start_history(&t);
    let p = super::standalone::baseline();
    h.select(Family::CheckedRanges, p.clone(), |mut p| {
        p.routines.pop();
        Ok(p)
    })
    .unwrap();
    let run = || {
        let v = &t.transaction.as_ref().unwrap().validation;
        v.fixed.lock().unwrap().replace(Default::default());
        assert_eq!(
            h.validate(
                &Default::default(),
                None,
                &Mir6502Config::optimized(),
                0x3000,
                &t
            ),
            Err(Family::CheckedRanges)
        );
        let mut r = v.fixed.lock().unwrap().take().unwrap();
        r.selected(&p);
        r
    };
    let expected = run();
    let mut corrupt = run();
    corrupt.checks[0].valid = true;
    expected.compare(&corrupt);
}
