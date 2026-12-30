//! Proposed records are local to one ordered walk. A failure drops the
//! entire set. A read-only caller never publishes a replacement.
use super::{
    Preservation,
    validation::{Identity, Validation},
};
use std::sync::Arc;

#[derive(Clone)]
pub(super) struct Record {
    pub owner: Arc<Validation>,
    pub identity: Identity,
}

#[derive(Default)]
pub(super) struct Updates(pub Vec<(usize, Record)>);

impl Updates {
    pub fn publish(self, target: &mut Preservation) {
        let Some(h) = &target.history else { return };
        if target.untracked {
            return;
        }
        for (position, record) in self.0 {
            if let Some(d) = target.decisions.get_mut(position)
                && Arc::ptr_eq(&record.owner, &h.request)
                && d.identity == Some(record.identity)
            {
                d.record = Some(record);
            }
        }
    }
}
