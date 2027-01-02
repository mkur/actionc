//! Request-local planning. These records are observations, never proof of a rewrite.
use super::{
    MirProgram, Trace,
    transaction::{Edit, Proposal},
};
use crate::mir6502::{RoutineId, analysis::sites::MirSite};

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::mir6502) enum Policy {
    #[default]
    Established,
    Budget,
    Observe,
    Reserve,
    Joint,
    Local,
    Priority,
    Goal,
    Strict,
    Estimated,
}

impl Policy {
    pub fn joint(self) -> bool {
        self == Self::Joint || self.regional()
    }

    pub fn regional(self) -> bool {
        self == Self::Local || self.ranked() || self.procedures()
    }

    pub fn procedures(self) -> bool {
        matches!(self, Self::Strict | Self::Estimated)
    }

    pub fn ranked(self) -> bool {
        matches!(self, Self::Priority | Self::Goal)
    }

    pub fn standalone() -> Self {
        match option_env!("ACTIONC_MIR6502_SELECTION") {
            Some("estimated") => Self::Estimated,
            Some("strict") => Self::Strict,
            Some("budget") => Self::Budget,
            Some("priority") => Self::Priority,
            Some("goal") => Self::Goal,
            Some("local") => Self::Local,
            Some("joint") => Self::Joint,
            Some("reserve") => Self::Reserve,
            Some("observe") => Self::Observe,
            _ => Self::Established,
        }
    }
}

impl Trace {
    pub(in crate::mir6502) fn observe_change(
        &self,
        edit: Edit,
        before: &MirProgram,
        after: &MirProgram,
    ) {
        if self.policy != Policy::Observe {
            return;
        }
        let proposal = Proposal::new(edit, before, after);
        let mut sites: Vec<(RoutineId, MirSite)> = vec![];
        let mut removed = 0;
        let mut added = 0;
        let mut frames = vec![];
        for old in &before.routines {
            self.count("planning_summary_visits", 1);
            let new = after.routines.iter().find(|r| r.id == old.id);
            if Some(old) == new {
                continue;
            }
            if new.is_none_or(|r| old.frame != r.frame) {
                frames.push(old.id.0);
            }
            for block in &old.blocks {
                let other = new.and_then(|r| r.blocks.iter().find(|b| b.id == block.id));
                if other == Some(block) {
                    continue;
                }
                let index =
                    other.and_then(|b| block.ops.iter().zip(&b.ops).position(|(a, b)| a != b));
                let site = if let Some(op_index) = index {
                    MirSite::Op {
                        block: block.id,
                        op_index,
                    }
                } else if other.is_none_or(|b| b.ops != block.ops) {
                    MirSite::BlockEntry { block: block.id }
                } else {
                    MirSite::Terminator { block: block.id }
                };
                sites.push((old.id, site));
            }
            removed += old.blocks.iter().map(|b| b.ops.len()).sum::<usize>();
        }
        for r in &after.routines {
            if !before.routines.contains(r) {
                added += r.blocks.iter().map(|b| b.ops.len()).sum::<usize>();
            }
        }
        self.count("planning_changed_regions", sites.len());
        self.count("planning_proposals", 1);
        let graph = super::graph::Calls::collect(before);
        let impacted = graph.dependents(proposal.affected.iter().copied());
        self.count("planning_impacted_routines", impacted.len());
        proposal.report(self, 0, "observed");
        self.event("planning-input", || {
            serde_json::json!({
                "entering": self.planning_attempt(), "edit":format!("{edit:?}"),
                "sites":sites.iter().map(|(r,s)|(r.0,format!("{s:?}"))).collect::<Vec<_>>(),
                "impacted":impacted.iter().map(|r|r.0).collect::<Vec<_>>(), "binding_conflicts":frames,"operation_delta":added as i64 - removed as i64
            })
        });
    }
}

impl Trace {
    /// Count owned MIR at explicit regional copy sites. Vector backing for
    /// blocks, temps and operations is included. Strings and nested vectors
    /// make the true copy volume larger. Allocation traffic is measured separately.
    pub(in crate::mir6502) fn regional_copy(&self, program: &MirProgram) {
        use std::mem::size_of_val;
        if !self.counting() {
            return;
        }
        let bytes = size_of_val(program)
            + size_of_val(program.statics.as_slice())
            + size_of_val(program.globals.as_slice())
            + size_of_val(program.machine_blocks.as_slice())
            + size_of_val(program.runtime_helpers.as_slice())
            + size_of_val(program.routines.as_slice())
            + program
                .routines
                .iter()
                .map(|r| {
                    size_of_val(r.blocks.as_slice())
                        + size_of_val(r.temps.as_slice())
                        + r.blocks
                            .iter()
                            .map(|b| size_of_val(b.ops.as_slice()))
                            .sum::<usize>()
                })
                .sum::<usize>();
        self.count("regional_program_copies", 1);
        self.count("regional_program_bytes_min", bytes);
    }
}

// Available only to the separately built factorial experiment. Changing a
// single axis must leave every other switch, including the goal, untouched.
pub(in crate::mir6502) fn study(
    settings: &super::Mir6502Config,
    disabled: &str,
) -> super::Mir6502Config {
    let mut cfg = settings.clone();
    for family in disabled.split(',') {
        match family {
            "" => {}
            "captured" => cfg.enable_captured_byte_comparisons = false,
            "inline" => cfg.enable_small_leaf_inlining = false,
            "homes" => cfg.enable_parameter_home_selection = false,
            _ => panic!("unknown procedure study axis"),
        }
    }
    cfg
}

#[cfg(test)]
#[atari_test::case]
fn standalone_study_axes_change_only_the_requested_setting() {
    let mut cfg = super::Mir6502Config::optimized();
    assert_eq!(cfg, study(&cfg, ""));
    let changed = study(&cfg, "captured,homes");
    cfg.enable_captured_byte_comparisons = false;
    cfg.enable_parameter_home_selection = false;
    assert_eq!(changed, cfg);
}
