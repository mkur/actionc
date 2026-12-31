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
    capture: Option<RoutineId>,
    inline: Option<(RoutineId, RoutineId)>,
    assignment: Option<(RoutineId, Vec<MirParamBinding>)>,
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
            capture: None,
            inline: None,
            assignment: None,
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
        let (program, resume, _) = mir::prepare_emission_input(
            nir,
            input,
            origin,
            &self.settings,
            Runtime::Standalone,
            &trace,
        )
        .map_err(|_| "preparation")?;
        let program = program.into_program();
        mir::PreEmission::new(&program, origin)
            .verify_prepared()
            .map_err(|_| "verification")?;
        let rt = Runtime::Standalone;
        let image = if let Some((id, homes)) = &self.assignment {
            // Derive the continuation independently. Only the typed assignment
            // crosses the boundary between the two runs.
            let resume = resume.as_ref().ok_or("continuation")?;
            let mut candidate = resume.core.checkpoint.input.program.clone();
            let r = candidate
                .routines
                .iter_mut()
                .find(|r| r.id == *id)
                .ok_or("owner")?;
            if r.frame.parameter_homes.is_some()
                || r.frame.params.len() != homes.len()
                || !r
                    .frame
                    .params
                    .iter()
                    .zip(homes)
                    .all(|(param, b)| param.base == MirStorageBase::Param(b.param))
            {
                return Err("assignment");
            }
            r.frame.parameter_homes = Some(homes.clone());
            verify::verify_program(&candidate, MirPhase::PreMaterialization)
                .map_err(|_| "assignment")?;
            if policy.procedures() {
                preparation::place_procedures(
                    nir,
                    resume,
                    &candidate,
                    &self.settings,
                    origin,
                    rt,
                    &trace,
                )
            } else {
                preparation::resume_output(
                    nir,
                    resume,
                    candidate,
                    &self.settings,
                    origin,
                    rt,
                    &trace,
                    None,
                )
            }
            .map_err(|_| "rebind")?
            .encode(&trace, "fixed")
            .map_err(|_| "encode")?
        } else {
            mir::finalize_output(nir, program, origin, rt, &trace).map_err(|_| "emission")?
        };
        if let Some((id, homes)) = &self.assignment
            && image
                .program
                .routines
                .iter()
                .find(|r| r.id == *id)
                .and_then(|r| r.frame.parameter_homes.as_ref())
                != Some(homes)
        {
            return Err("installed assignment");
        }
        let decisions: Vec<_> = session
            .events()
            .into_iter()
            .filter(|e| matches!(e.kind, "selection" | "inline-selection"))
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
        if let Some(id) = self.capture
            && !decisions.iter().any(|d| {
                d["stage"] == "captured_comparisons"
                    && d["accepted_routines"] == serde_json::json!([id.0])
            })
        {
            return Err("capture");
        }
        if let Some((caller, callee)) = self.inline
            && !decisions.iter().any(|d| {
                d["caller"] == caller.0 && d["callee"] == callee.0 && d["outcome"] == "applied"
            })
        {
            return Err("inline");
        }
        Ok(Replay { image, decisions })
    }
}

#[atari_test::case]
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
            for policy in [Local, Strict, Estimated] {
                let linked = spec.run(&n, origin, policy).unwrap();
                assert_eq!(fresh.difference(&linked), None);
            }
        }
    }
}

#[atari_test::case]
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

fn compare_procedures(n: &NirProgram, spec: &Fixed) {
    use planning::Policy::*;
    let fresh = spec.run(n, spec.origin, Established).unwrap();
    for policy in [Strict, Estimated] {
        let linked = spec.run(n, spec.origin, policy).unwrap();
        assert_eq!(fresh.difference(&linked), None, "{policy:?}");
    }
}

#[atari_test::case]
fn standalone_fixed_capture_and_requested_inline() {
    use super::transaction_tests::source;
    let capture = source(
        "BYTE index=$E0,result=$0680
       PROC Observe() result=9 RETURN
       PROC Keep(BYTE POINTER p) IF index<=p^ THEN Observe() ELSE result=29 FI RETURN
       PROC Main() Keep($4567) RETURN",
    );
    let inline = source(
        "BYTE input=$600,output=$601
       INLINE BYTE FUNC Map(BYTE value) RETURN(value+1)
       PROC A() output=8 RETURN PROC B() output=9 RETURN
       PROC C() output=10 RETURN PROC Main() output=Map(input) RETURN",
    );
    for origin in [0x3000, 0x41c7] {
        let mut spec = Fixed::new(&capture, origin, false);
        spec.capture = Some(spec.entering.routines[1].id);
        compare_procedures(&capture, &spec);
        let mut spec = Fixed::new(&inline, origin, false);
        spec.settings.enable_small_leaf_inlining = true;
        spec.inline = Some((spec.entering.routines[4].id, spec.entering.routines[0].id));
        compare_procedures(&inline, &spec);
    }
}

#[atari_test::case]
fn standalone_fixed_rebind_register_without_reusing_the_control_image() {
    let n = super::transaction_tests::source(
        "BYTE input=$0680,observed=$0690
        PROC Other() BYTE temp temp=1 temp=2 observed=temp RETURN
        BYTE FUNC Keep(BYTE first,v,last) RETURN(v)
        PROC Forward(BYTE tag) observed=Keep(0,tag,0) RETURN
        INLINE BYTE FUNC Map(BYTE value) RETURN(value+1)
        PROC Main() Other() Forward(input) observed=Map(input) RETURN",
    );
    for origin in [0x3000, 0x41c7] {
        let mut spec = Fixed::new(&n, origin, false);
        spec.settings.enable_parameter_home_selection = true;
        spec.settings.enable_cross_call_home_selection = false;
        let leaf = &spec.entering.routines[1];
        let homes = leaf
            .frame
            .params
            .iter()
            .enumerate()
            .map(|(i, slot)| {
                let MirStorageBase::Param(param) = slot.base else {
                    panic!()
                };
                let home = if i == 1 {
                    MirParamHome::Registers(vec![MirReg::X])
                } else {
                    MirParamHome::Absent
                };
                MirParamBinding { param, home }
            })
            .collect();
        spec.assignment = Some((leaf.id, homes));
        compare_procedures(&n, &spec);
        spec.settings.enable_small_leaf_inlining = true;
        spec.inline = Some((spec.entering.routines[4].id, spec.entering.routines[3].id));
        compare_procedures(&n, &spec);
        spec.assignment.as_mut().unwrap().1.swap(0, 1);
        assert_eq!(
            spec.run(&n, origin, planning::Policy::Strict).err(),
            Some("assignment")
        );
    }
}

pub(in crate::mir6502) mod workload;
