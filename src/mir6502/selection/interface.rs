//! Caller-visible facts. Body identity stays with the owner, never in the
//! equality used by a reader of the ABI or a single preservation guarantee.
pub(in crate::mir6502) mod compiled;
use super::{MirProgram, Trace};
use crate::mir6502::{
    analysis::{
        effects::MirFlagSet,
        known_callees::{
            MirAcyclicEntryAnalysis, MirKnownCalleeExitSummary,
            MirKnownCalleeSummaries as Summaries, MirKnownMemoryReads, MirKnownMemoryWrites,
        },
    },
    ir::*,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Entry {
    registers: MirRegisterSet,
    flags: MirFlagSet,
    fixed: BTreeSet<u8>,
    observed: BTreeSet<u8>,
    defined: BTreeSet<u8>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Interface {
    abi: MirRoutineAbi,
    params: Option<Vec<MirDirectParamAbi>>,
    result: Option<MirDirectResultAbi>,
    homes: Option<Vec<MirParamBinding>>,
    handoff: Option<MirParamHandoff>,
    reserved: Vec<MirFixedZpSlot>,
    allocations: Vec<MirZpAllocation>,
    pub(super) entry: Option<Entry>,
    pub(super) exit: Option<MirKnownCalleeExitSummary>,
    // Only explicit stack guarantees are usable. The absence of a
    // disassembly or stack annotation cannot certify a zero delta.
    stack: Option<i8>,
}

impl Interface {
    fn declared(r: &MirRoutine) -> Self {
        Self {
            abi: r.abi.clone(),
            params: r.frame.direct_parameter_abi.clone(),
            result: r.direct_result_abi,
            homes: r.frame.parameter_homes.clone(),
            handoff: r.frame.parameter_handoff.clone(),
            reserved: r.frame.fixed_zero_page.clone(),
            allocations: r.frame.zero_page_allocations.clone(),
            stack: None,
            entry: None,
            exit: None,
        }
    }

    pub(super) fn preserves(&self, reg: MirReg) -> bool {
        self.exit
            .as_ref()
            .is_some_and(|s| s.preserves_register(reg))
    }

    fn exact_memory(&self) -> (bool, bool) {
        self.exit.as_ref().map_or((false, false), |s| {
            (
                matches!(s.reads(), MirKnownMemoryReads::Exact(_)),
                matches!(s.writes(), MirKnownMemoryWrites::Exact(_)),
            )
        })
    }
}

pub(super) type Interfaces = BTreeMap<RoutineId, Interface>;

pub(super) fn publish(p: &MirProgram, origin: u16, exits: &Summaries, trace: &Trace) -> Interfaces {
    let mut entries = MirAcyclicEntryAnalysis::at_origin(p, origin);
    p.routines.iter().map(|r|{
        let mut item=Interface::declared(r);
        item.entry=entries.analyze(r.id).map(|e| Entry{
            registers:e.inputs.registers,flags:e.inputs.flags,fixed:e.inputs.fixed.clone(),
            observed:e.observed_zp().collect(),defined:e.defined_results.clone(),
        });
        item.exit=exits.get(r.id).cloned();
        if !r.effects.opaque && !r.frame.contains_source_asm &&
            !r.blocks.iter().flat_map(|b|&b.ops).any(|o|matches!(o,MirOp::Call{..}|MirOp::MachineBlock{..}|MirOp::RuntimeHelper{..})) {
            item.stack=r.effects.stack_depth_delta;
        }
        trace.count("procedure_interface_visits",1);
        trace.event("procedure-interface",||{
            let (reads,writes)=item.exact_memory();
            serde_json::json!({"routine":r.id.0,"origin":origin,"entry":item.entry.is_some(),
              "reads_complete":reads,"writes_complete":writes,"preserves_x":item.preserves(MirReg::X),
              "preserves_y":item.preserves(MirReg::Y),"stack_delta":item.stack})
        });
        (r.id,item)
    }).collect()
}

#[cfg(test)]
#[atari_test::case]
fn standalone_interfaces_separate_entry_registers_and_memory() {
    use crate::mir6502 as mir;
    let n = super::transaction_tests::source(
        "BYTE x=$A0
        PROC Write(BYTE POINTER p) p^=x RETURN
        PROC Main() Write($0690) RETURN",
    );
    let mut config = mir::Mir6502Config::optimized();
    config.enable_small_leaf_inlining = false;
    config.enable_parameter_home_selection = false;
    let (p, _) = mir::prepare_program_for_emission(
        &n,
        0x3000,
        &config,
        crate::runtime::Runtime::Standalone,
        &Trace::disabled(),
    )
    .unwrap();
    let r = &p.routines[0];
    let unknown = Interface::declared(r);
    assert!(!unknown.preserves(MirReg::X));
    assert_eq!(unknown.exact_memory(), (false, false));
    let table = publish(
        &p,
        0x3000,
        &Summaries::analyze_for_rewriting(&p),
        &Trace::disabled(),
    );
    let fact = &table[&r.id];
    assert_eq!(fact.params.as_ref().unwrap().len(), 1);
    assert!(!fact.exact_memory().1);
    assert!(fact.preserves(MirReg::X));
    assert!(fact.entry.as_ref().is_none_or(|e| e.defined.is_empty()));
}
