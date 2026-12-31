//! Discovery records contain no executable alternatives. Enumeration of a
//! linked family is provisional until that family checks the patched bytes.
use super::{Mir6502Config, Trace, transaction::Edit};
use crate::mir6502::{RoutineId, branch_sharing, loop_layout, preparation::Executable};
use std::cell::{Cell, RefCell};

#[derive(Debug)]
struct Offer {
    edit: Edit,
    sites: Vec<RoutineId>,
    bytes: Option<i64>,
    cycles: Option<i64>,
}

#[derive(Default)]
pub(super) struct Inventory {
    requests: RefCell<Vec<Offer>>,
    closed: Cell<bool>,
    chosen: Cell<Option<Edit>>,
    sites: RefCell<Vec<RoutineId>>,
}

impl Trace {
    pub(in crate::mir6502) fn collecting(&self) -> bool {
        self.policy.regional()
            && self
                .transaction
                .as_ref()
                .is_some_and(|tx| !tx.inventory.closed.get())
    }

    pub(in crate::mir6502) fn unresolved(&self, edit: Edit, reason: &'static str) {
        if self.collecting() {
            self.count("deferred_proposals", 1);
            self.event("deferred-proposal", || {
                serde_json::json!({
                    "edit": format!("{edit:?}"), "reason":reason,
                    "eligible":false, "requires":"original-entering-state"
                })
            });
        }
    }

    pub(in crate::mir6502) fn offer(
        &self,
        edit: Edit,
        ids: impl IntoIterator<Item = RoutineId>,
        bytes: Option<i64>,
        cycles: Option<i64>,
    ) {
        if !self.collecting() {
            return;
        }
        let mut sites: Vec<_> = ids.into_iter().collect();
        sites.sort_unstable();
        sites.dedup();
        self.transaction
            .as_ref()
            .unwrap()
            .inventory
            .requests
            .borrow_mut()
            .push(Offer {
                edit,
                sites,
                bytes,
                cycles,
            });
    }

    pub(in crate::mir6502) fn linked_offers(
        &self,
        reference: &Executable,
        input: Option<&super::MirProgram>,
        config: &Mir6502Config,
    ) {
        if !self.collecting() {
            return;
        }
        let program = &reference.program;
        if let Some(layout) = &reference.layout
            && let Some(proof) = &reference.outline_proof
        {
            if proof.collect_operations {
                self.offer(
                    Edit::Outline,
                    layout.outline_sites.keys().map(|k| k.0),
                    Some(layout.outline_sites.len().saturating_sub(1) as i64 * 3),
                    None,
                );
            }
            if branch_sharing::potential(config, program) {
                self.offer(
                    Edit::Sharing,
                    program
                        .routines
                        .iter()
                        .filter(|r| r.blocks.len() > 1)
                        .map(|r| r.id),
                    None,
                    None,
                );
            }
        }
        if config.enable_peepholes && config.enable_loop_layout {
            let sites = loop_layout::candidates(program);
            if !sites.is_empty() {
                self.offer(Edit::Rotation, sites, Some(0), None);
            }
        }
        let inventory = &self.transaction.as_ref().unwrap().inventory;
        inventory.closed.set(true);
        let mut requests = inventory.requests.borrow_mut();
        requests.retain_mut(|p| {
            if p.edit == Edit::Product {
                let Some((mut sites, bytes)) =
                    crate::mir6502::byte_products::estimate(input, program, &p.sites, config, self)
                else {
                    self.skipped("byte-products", "no-matching-linked-site");
                    return false;
                };
                sites.sort_unstable();
                sites.dedup();
                p.sites = sites;
                p.bytes = Some(bytes);
            }
            p.sites
                .iter()
                .all(|id| program.routines.iter().any(|r| r.id == *id))
        });
        self.count("comparison_requests", requests.len());
        for p in &*requests {
            self.event("comparison-request", || serde_json::json!({
                "edit":format!("{:?}",p.edit), "sites":p.sites.iter().map(|id|id.0).collect::<Vec<_>>(),
                "estimated_bytes_saved":p.bytes, "estimated_cycles_saved":p.cycles,
                "patched_bytes":matches!(p.edit,Edit::Outline|Edit::Sharing|Edit::Rotation)
            }));
        }
        if self.policy.ranked() {
            let priority = self.policy == super::planning::Policy::Priority;
            let picked = pick(&requests, config.optimization_goal, priority);
            let selected = picked.map(|o| o.edit);
            if let Some(o) = picked {
                inventory.sites.replace(o.sites.clone());
            }
            inventory.chosen.set(selected);
            self.event("comparison-choice", || {
                serde_json::json!({
                    "edit":selected.map(|e|format!("{e:?}")), "placement_priority":priority,
                    "goal":format!("{:?}",config.optimization_goal)
                })
            });
        }
    }
}

impl Inventory {
    pub(super) fn selected_group(&self, edit: Edit, sites: &[RoutineId]) -> bool {
        let mut ids = sites.to_vec();
        ids.sort_unstable();
        ids.dedup();
        self.selected(edit) && self.sites.borrow().as_slice() == ids
    }

    pub(super) fn selected(&self, edit: Edit) -> bool {
        if self.closed.get() {
            self.chosen.get() == Some(edit)
        } else {
            edit == Edit::Placement
        }
    }
}

use crate::compiler::OptimizationGoal;

/// Input order is the fixed producer order. An unknown saving cannot be
/// compared to zero. Retain the earlier producer on ties and incomparability.
fn pick(requests: &[Offer], goal: OptimizationGoal, priority: bool) -> Option<&Offer> {
    if priority && requests.iter().any(|r| r.edit == Edit::Placement) {
        return requests.iter().find(|r| r.edit == Edit::Placement);
    }
    let better = |a: &Offer, b: &Offer| {
        let bytes = a.bytes.zip(b.bytes);
        let cycles = a.cycles.zip(b.cycles);
        match goal {
            OptimizationGoal::Size => bytes.is_some_and(|(x, y)| x > y),
            OptimizationGoal::Speed => cycles.is_some_and(|(x, y)| x > y),
            OptimizationGoal::Balanced => bytes
                .zip(cycles)
                .is_some_and(|((x, y), (i, j))| x >= y && i >= j && (x > y || i > j)),
        }
    };
    requests
        .iter()
        .reduce(|winner, next| if better(next, winner) { next } else { winner })
}

#[cfg(test)]
fn choose(requests: &[Offer], goal: OptimizationGoal, priority: bool) -> Option<Edit> {
    pick(requests, goal, priority).map(|p| p.edit)
}

#[cfg(test)]
#[atari_test::case]
fn standalone_ranking_preserves_incomparable_paths_and_stable_ties() {
    use OptimizationGoal::*;
    let offer = |edit, bytes, cycles| Offer {
        edit,
        sites: vec![],
        bytes: Some(bytes),
        cycles,
    };
    let mut group = [
        offer(Edit::Core(super::Family::Inline), 2, Some(4)),
        offer(Edit::Placement, 2, None),
        offer(Edit::Rotation, 0, Some(8)),
    ];
    assert_eq!(choose(&[], Speed, false), None);
    assert_eq!(choose(&group, Size, true), Some(Edit::Placement));
    assert_eq!(choose(&group, Size, false), Some(group[0].edit));
    assert_eq!(choose(&group[..2], Speed, false), Some(group[0].edit));
    assert_eq!(choose(&group, Speed, false), Some(Edit::Rotation));
    group[1].cycles = Some(6);
    assert_eq!(choose(&group, Balanced, false), Some(Edit::Placement));
}
