//! Untimed upper bound on identical source-home inputs. This test observer
//! intentionally owns copies. A structural match cannot supply a revision.
use crate::mir6502::{MirProgram, analysis::known_callees::MirCalleeEntryStage as Stage};
use std::cell::RefCell;

#[derive(Default)]
pub(in crate::mir6502) struct Inputs {
    programs: Vec<(MirProgram, u16, Stage)>,
    pub requests: Vec<(usize, &'static str, u32)>,
}
thread_local! {
    static AUDIT: RefCell<Option<Inputs>> = const { RefCell::new(None) };
}

pub(in crate::mir6502) fn observe<T>(f: impl FnOnce() -> T) -> (T, Inputs) {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            AUDIT.take();
        }
    }
    assert!(AUDIT.replace(Some(Inputs::default())).is_none());
    let _reset = Reset;
    (f(), AUDIT.take().unwrap())
}

#[track_caller]
pub(in crate::mir6502) fn record(p: &MirProgram, origin: u16, stage: Stage) {
    let loc = std::panic::Location::caller();
    AUDIT.with_borrow_mut(|slot| {
        let Some(a) = slot else { return };
        let id = a
            .programs
            .iter()
            .position(|(prog, addr, entry)| *addr == origin && *entry == stage && prog == p)
            .unwrap_or_else(|| {
                a.programs.push((p.clone(), origin, stage));
                a.programs.len() - 1
            });
        a.requests.push((id, loc.file(), loc.line()));
    });
}

#[atari_test::case]
fn standalone_persistent_census_separates_origins_stages_and_backing() {
    use crate::mir6502::{lower_program, selection::transaction_tests::source};
    let mut p = lower_program(&source("BYTE x=$0600 PROC Main() x=1 RETURN")).unwrap();
    let (_, a) = observe(|| {
        for (addr, stage) in [
            (0x3000, Stage::ActualEntry),
            (0x3001, Stage::ActualEntry),
            (0x3000, Stage::PlannedCapture),
            (0x3000, Stage::ActualEntry),
        ] {
            record(&p, addr, stage);
        }
        p.globals[0].backing = crate::mir6502::ir::MirGlobalBacking::Absolute(0x700);
        record(&p, 0x3000, Stage::ActualEntry);
    });
    assert_ne!(a.requests[0].2, a.requests[4].2);
    assert_eq!(
        a.requests.iter().map(|r| r.0).collect::<Vec<_>>(),
        [0, 1, 2, 0, 3]
    );
}
