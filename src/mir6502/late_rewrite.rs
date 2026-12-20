//! A late selector can run discovery, exit checks and replay against the
//! same source. Only plain rewrite summaries follow that immutable borrow.
//! The replay's physical layout and local snapshots are always independent.
use super::{MirProgram, analysis::known_callees::MirKnownCalleeSummaries};
use std::cell::OnceCell;

pub(super) struct RewriteInput<'a> {
    program: &'a MirProgram,
    summaries: OnceCell<MirKnownCalleeSummaries>,
}

impl<'a> RewriteInput<'a> {
    pub fn new(program: &'a MirProgram) -> Self {
        Self {
            program,
            summaries: OnceCell::new(),
        }
    }

    pub fn program(&self) -> &'a MirProgram {
        self.program
    }

    pub fn summaries(&self) -> &MirKnownCalleeSummaries {
        self.summaries
            .get_or_init(|| MirKnownCalleeSummaries::analyze_for_rewriting(self.program))
    }
}
