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

    pub(in crate::mir6502) fn linked_offers(&self, reference: &Executable, config: &Mir6502Config) {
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
        requests.retain(|p| {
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
    }
}
