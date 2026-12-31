//! Definite initialization for compiler-private bytes after home assignment.
//! The verifier needs to know whether a read can see an entry value, without
//! identifying the stores that could otherwise supply that byte.

use super::cfg::MirCfg;
use super::effects::MirHomeByte;
use super::home_definitions::allocated_private_aliases;
use super::home_liveness::collect_home_inputs;
use super::sites::MirSite;
use crate::analysis::dataflow::{DataflowDirection, DataflowProblem, solve_dataflow};
use crate::mir6502::ir::{MirBlockId, MirRoutine};
use std::collections::{BTreeMap, BTreeSet};

type Bytes = BTreeSet<MirHomeByte>;

fn private(byte: MirHomeByte) -> bool {
    matches!(
        byte,
        MirHomeByte::Spill { .. } | MirHomeByte::VirtualZeroPage { .. }
    )
}

pub(in crate::mir6502) fn undefined_private_reads(
    routine: &MirRoutine,
    cfg: &MirCfg,
) -> Vec<(MirSite, MirHomeByte)> {
    let (homes, transfers) = collect_home_inputs(routine, []);
    if !homes.iter().any(private) {
        return Vec::new();
    }
    let aliases = allocated_private_aliases(routine, homes.iter());
    let mut reads = Vec::new();
    let mut writes = BTreeMap::new();

    // Preserve diagnostic order even if the CFG worklist visits blocks in
    // another order. Only reads before a local definition depend on entry.
    for &block in cfg.reachable() {
        let body = &transfers[&block];
        let mut defined = Bytes::new();
        for (op_index, effects) in body.ops.iter().chain([&body.terminator]).enumerate() {
            let site = if op_index == body.ops.len() {
                MirSite::Terminator { block }
            } else {
                MirSite::Op { block, op_index }
            };
            for &byte in &effects.reads {
                if private(byte) && !defined.contains(&byte) {
                    reads.push((site, byte));
                }
            }
            // Transfers contain only guaranteed writes. A fixed address can
            // also initialize one or more allocated virtual bytes.
            for &byte in &effects.writes {
                if private(byte) {
                    defined.insert(byte);
                }
                if let Some(others) = aliases.get(&byte) {
                    defined.extend(others);
                }
            }
        }
        writes.insert(block, defined);
    }

    // An entry-block read before its first write always has an undefined
    // path, even if a backedge brings a definition into the block.
    if reads
        .iter()
        .all(|(site, _)| Some(site.block()) == cfg.entry())
    {
        return reads;
    }
    let problem = PossiblyUndefined {
        entry: cfg.entry(),
        observed: reads.iter().map(|&(_, byte)| byte).collect(),
        writes,
    };
    let result = solve_dataflow(cfg, &problem);
    reads.retain(|(site, byte)| {
        result
            .in_state(site.block())
            .expect("reachable block")
            .contains(byte)
    });
    reads
}

struct PossiblyUndefined {
    entry: Option<MirBlockId>,
    observed: Bytes,
    writes: BTreeMap<MirBlockId, Bytes>,
}

impl DataflowProblem<MirCfg> for PossiblyUndefined {
    type State = Bytes;

    fn direction(&self) -> DataflowDirection {
        DataflowDirection::Forward
    }

    fn bottom(&self) -> Bytes {
        Bytes::new()
    }

    fn boundary(&self, block: MirBlockId) -> Option<Bytes> {
        (Some(block) == self.entry).then(|| self.observed.clone())
    }

    fn join(&self, into: &mut Bytes, other: &Bytes) {
        into.extend(other);
    }

    fn transfer(&self, block: MirBlockId, input: &Bytes) -> Bytes {
        input.difference(&self.writes[&block]).copied().collect()
    }
}
