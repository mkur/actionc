//! Independent, test-only replay. The request owns pre-materialization facts.
//! A journal is output only and cannot supply an edit, verdict or binding.
use super::*;
use crate::mir6502::{self as mir, ir::*, preparation::Executable, trace::Mir6502Trace};
use crate::nir::NirProgram;
use std::collections::BTreeMap;

const PROGRAM: &str = "BYTE left=$0685,right=$0686,source=$0694
    PROC Observe(BYTE first,second) left=first right=second RETURN
    PROC Forward(BYTE tag) Observe(0,tag) RETURN
    PROC Other() left=1 RETURN
    PROC Main() Forward(source) Other() RETURN";

#[derive(Clone)]
struct Fixed {
    origin: u16,
    settings: Mir6502Config,
    entering: MirProgram,
    frames: BTreeMap<RoutineId, MirFrame>,
    forwarding: Option<(RoutineId, MirBlockId, usize)>,
}

struct Replay {
    image: Executable,
    decisions: Vec<serde_json::Value>,
}

impl Replay {
    fn difference(&self, other: &Self) -> Option<&'static str> {
        let (a, b) = (&self.image, &other.image);
        [
            ("decisions", self.decisions == other.decisions),
            ("verified MIR", a.program == b.program),
            ("observations", a.memory == b.memory),
            ("costs", a.costs == b.costs),
            (
                "proofs",
                a.output.proofs == b.output.proofs
                    && a.output.proof_attempts == b.output.proof_attempts,
            ),
            ("bytes", a.output.bytes == b.output.bytes),
            ("relocations", a.output.relocations == b.output.relocations),
            ("map", a.output.map == b.output.map),
            ("output", a.output == b.output),
        ]
        .into_iter()
        .find_map(|(name, same)| (!same).then_some(name))
    }
}

impl Fixed {
    fn new(nir: &NirProgram, origin: u16, forward: bool) -> Self {
        let entering = mir::lower_program(nir).unwrap();
        let frames = entering
            .routines
            .iter()
            .map(|r| (r.id, r.frame.clone()))
            .collect();
        let forwarding = forward.then(|| {
            let r = &entering.routines[1];
            r.blocks
                .iter()
                .find_map(|b| {
                    b.ops
                        .iter()
                        .position(|op| matches!(op, MirOp::Call { .. }))
                        .map(|i| (r.id, b.id, i))
                })
                .unwrap()
        });
        Self {
            origin,
            settings: Mir6502Config {
                enable_argument_x_forwarding: forward,
                enable_small_leaf_inlining: false,
                enable_parameter_home_selection: false,
                enable_late_private_store_cleanup: false,
                ..Mir6502Config::optimized()
            },
            entering,
            frames,
            forwarding,
        }
    }

    fn run(
        &self,
        nir: &NirProgram,
        origin: u16,
        policy: planning::Policy,
    ) -> std::result::Result<Replay, &'static str> {
        if self.origin != origin {
            return Err("origin");
        }
        let input = mir::lower_program(nir).map_err(|_| "lowering")?;
        if self.entering != input {
            return Err("revision");
        }
        if self.frames.len() != input.routines.len()
            || input
                .routines
                .iter()
                .any(|r| self.frames.get(&r.id) != Some(&r.frame))
        {
            return Err("binding");
        }
        if let Some((id, b, i)) = self.forwarding {
            let site = input
                .routines
                .iter()
                .find(|r| r.id == id)
                .and_then(|r| r.blocks.iter().find(|x| x.id == b))
                .and_then(|b| b.ops.get(i));
            if !matches!(site, Some(MirOp::Call { .. })) {
                return Err("site");
            }
        }
        let session = Mir6502Trace::default();
        let mut trace = session.context();
        trace.planned = true;
        trace.policy = policy;
        if policy != planning::Policy::Established {
            trace.transaction = Some(Default::default());
        }
        let (program, _, _) = mir::prepare_emission_input(
            nir,
            input,
            origin,
            &self.settings,
            Runtime::Standalone,
            &trace,
        )
        .map_err(|_| "preparation")?;
        mir::PreEmission::new(&program, origin)
            .verify_prepared()
            .map_err(|_| "verification")?;
        let image = mir::finalize_output(nir, program, origin, Runtime::Standalone, &trace)
            .map_err(|_| "emission")?;
        let decisions: Vec<_> = session
            .events()
            .into_iter()
            .filter(|e| e.kind == "selection")
            .map(|e| e.data)
            .collect();
        if let Some((id, _, _)) = self.forwarding
            && !decisions.iter().any(|d| {
                d["stage"] == "argument_staging/x_forwarding"
                    && d["accepted_routines"] == serde_json::json!([id.0])
            })
        {
            return Err("choice");
        }
        Ok(Replay { image, decisions })
    }
}

#[test]
fn standalone_fixed_choices_are_independent() {
    use planning::Policy::*;
    let n = super::transaction_tests::source(PROGRAM);
    for origin in [0x3000, 0x41c7] {
        for forward in [false, true] {
            let spec = Fixed::new(&n, origin, forward);
            let fresh = spec.run(&n, origin, Established).unwrap();
            let mut other = spec.run(&n, origin, Established).unwrap();
            assert_eq!(fresh.difference(&other), None);
            other.image.output.bytes[0] ^= 1;
            assert_eq!(fresh.difference(&other), Some("bytes"));
            let linked = spec.run(&n, origin, Local).unwrap();
            assert_eq!(fresh.difference(&linked), None);
        }
    }
}

#[test]
fn standalone_fixed_rejects_stale_request() {
    use planning::Policy::Established;
    let n = super::transaction_tests::source(PROGRAM);
    let mut spec = Fixed::new(&n, 0x3000, true);
    assert_eq!(spec.run(&n, 0x3100, Established).err(), Some("origin"));
    spec.forwarding.as_mut().unwrap().2 = usize::MAX;
    assert_eq!(spec.run(&n, 0x3000, Established).err(), Some("site"));
    spec.frames.clear();
    assert_eq!(spec.run(&n, 0x3000, Established).err(), Some("binding"));
    spec.entering.routines.reverse();
    assert_eq!(spec.run(&n, 0x3000, Established).err(), Some("revision"));
}
