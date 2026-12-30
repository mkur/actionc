//! Private standalone experiment. Only typed placement choices can be replayed.
//! The checker retains the ordinary image separately from the replay input.
use super::{planning::Policy, *};
use crate::mir6502::{
    self as mir,
    ir::*,
    preparation::{Checkpoint, Executable, Resume, SelectedPlacement},
};
use std::{collections::BTreeMap, sync::Arc};

impl Trace {
    pub(in crate::mir6502) fn early<T>(&self, f: impl FnOnce(&mut Study) -> T) -> Option<T> {
        self.transaction
            .as_ref()?
            .early
            .borrow_mut()
            .as_mut()
            .map(f)
    }
}

struct Choice {
    checkpoint: Arc<Checkpoint>,
    config: Mir6502Config,
    origin: u16,
    runtime: Runtime,
    proposal: Arc<MirProgram>,
}

impl Choice {
    // Apply just the frame choices, including the canonical removal of stores
    // to absent parameters. Any other difference must fail the equality check.
    fn apply(
        &self,
        checkpoint: &Checkpoint,
        config: &Mir6502Config,
        origin: u16,
        runtime: Runtime,
    ) -> Option<MirProgram> {
        if self.checkpoint.as_ref() != checkpoint
            || &self.config != config
            || self.origin != origin
            || self.runtime != runtime
        {
            return None;
        }
        let mut input = checkpoint.input.program.clone();
        let by_id: BTreeMap<_, _> = self
            .proposal
            .routines
            .iter()
            .map(|r| (r.id, &r.frame))
            .collect();
        for r in &mut input.routines {
            let frame = *by_id.get(&r.id)?;
            if &r.frame == frame {
                continue;
            }
            for &slot in &frame.named_zp_reservations {
                r.frame.reserve_named_lane(slot);
            }
            if let Some(bindings) = &frame.parameter_homes {
                mir::parameter_homes::install_bindings(r, bindings.clone());
            }
            r.frame.parameter_handoff = frame.parameter_handoff.clone();
            r.frame.local_homes = frame.local_homes.clone();
            r.frame.shared_fixed_parameter_lanes = frame.shared_fixed_parameter_lanes.clone();
        }
        (input == *self.proposal).then_some(input)
    }
}

struct Attempt {
    choice: Arc<Choice>,
    ordinary: SelectedPlacement,
    winner: Option<Executable>,
}

#[derive(Default)]
pub(in crate::mir6502) struct Study {
    trials: Vec<Attempt>,
    pub guarded: bool,
    selected: Option<usize>,
    final_program: Option<MirProgram>,
}

impl Study {
    pub fn stage(
        &mut self,
        ordinary: &SelectedPlacement,
        resume: &Resume,
        proposal: &Arc<MirProgram>,
        config: &Mir6502Config,
        origin: u16,
        runtime: Runtime,
        stage: &str,
    ) -> Option<usize> {
        if stage != "cross-call-homes" {
            return None;
        }
        assert_eq!(runtime, Runtime::Standalone);
        let id = self.trials.len();
        self.trials.push(Attempt {
            choice: Arc::new(Choice {
                checkpoint: resume.core.checkpoint.clone(),
                config: config.clone(),
                origin,
                runtime,
                proposal: proposal.clone(),
            }),
            ordinary: SelectedPlacement {
                input: ordinary.input.clone(),
                executable: ordinary.executable.clone(),
            },
            winner: None,
        });
        Some(id)
    }
    pub fn accept(&mut self, id: usize, image: &Executable) {
        assert!(self.trials[id].winner.replace(image.clone()).is_none());
    }
    pub fn finish(&mut self, image: &Executable) {
        self.selected = image.placement_id;
        self.final_program = Some(image.program.clone());
    }
    fn winner(&self) -> std::result::Result<&Attempt, &'static str> {
        match self.trials.as_slice() {
            [] if self.guarded => Err("guarded"),
            [] => Err("no proposal"),
            [trial] if trial.winner.is_none() => Err("rejected"),
            [_] if self.selected != Some(0) => Err("displaced"),
            [trial] => Ok(trial),
            _ => Err("ambiguous"),
        }
    }
}

fn capture(
    nir: &crate::nir::NirProgram,
    cfg: &Mir6502Config,
    origin: u16,
) -> (Study, crate::codegen::CodegenOutput) {
    let mut trace = Trace::disabled();
    trace.planned = true;
    trace.policy = Policy::Estimated;
    trace.transaction = Some(Default::default());
    let state = &trace.transaction.as_ref().unwrap().early;
    state.replace(Some(Study::default()));
    let output = mir::generate_request(nir, origin, cfg, Runtime::Standalone, &trace).unwrap();
    (state.take().unwrap(), output)
}

#[test]
#[ignore = "uses the two standalone captures"]
fn standalone_early_placement_capture() {
    super::fixed::workload::applications(|name, nir, config, origin| {
        let (run, output) = capture(nir, config, origin);
        let trial = run.winner().unwrap();
        let c = &trial.choice;
        assert!(
            c.apply(&c.checkpoint, &c.config, origin, c.runtime)
                .is_some(),
            "unsupported proposal {name}"
        );
        let bytes = crate::codegen::format_load_file(&output);
        let dir = std::path::PathBuf::from(std::env::var_os("ACTIONC_PROCEDURE_CAPTURES").unwrap())
            .join("Forecast/O2")
            .join(name);
        assert!(bytes == std::fs::read(dir.join("xex")).unwrap());
        eprintln!(
            "{name} {} -> {} bytes",
            trial.ordinary.executable.image_len(),
            trial.winner.as_ref().unwrap().image_len()
        );
        assert!(!c.checkpoint.resolved().routines.is_empty());
    });
}

fn example() -> (crate::nir::NirProgram, Mir6502Config) {
    let n = super::transaction_tests::source(
        "CARD FUNC Scan(BYTE POINTER p) WHILE p^ DO p==+1 OD RETURN(p)
                   CARD FUNC Hold(CARD keep) Scan(1536) RETURN(keep+1)
                   PROC Other() RETURN
                   PROC Main() Hold(1) Other() RETURN",
    );
    (
        n,
        Mir6502Config {
            enable_small_leaf_inlining: false,
            ..Mir6502Config::optimized()
        },
    )
}

#[test]
fn standalone_early_placement_exports_only_surviving_choice() {
    let (n, cfg) = example();
    let (mut run, _) = capture(&n, &cfg, 0x41c7);
    let winner = run.winner().unwrap().winner.as_ref().unwrap().clone();
    let mut other = winner.clone();
    other.placement_id = None;
    run.finish(&other);
    assert_eq!(run.winner().err(), Some("displaced"));
    run.finish(&winner);
    assert!(run.winner().is_ok());
    run.trials[0].winner = None;
    assert_eq!(run.winner().err(), Some("rejected"));
    run.trials.extend(capture(&n, &cfg, 0x41c7).0.trials);
    assert_eq!(run.winner().err(), Some("ambiguous"));
    let empty = super::transaction_tests::source("PROC Main() RETURN");
    assert_eq!(
        capture(&empty, &cfg, 0x3000).0.winner().err(),
        Some("no proposal")
    );
}
