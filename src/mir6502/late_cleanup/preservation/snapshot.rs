//! Share only frozen MIR. No verification, layout or rewrite results
//! transfer with a snapshot.
use super::{MirProgram, Preservation};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering::Relaxed},
};

#[derive(Default)]
pub(super) struct Counts {
    pub copies: AtomicUsize,
    pub peak: AtomicUsize,
    live: AtomicUsize,
}

pub(super) struct Body {
    program: MirProgram,
    counts: Option<Arc<Counts>>,
}
impl Clone for Body {
    fn clone(&self) -> Self {
        Self::copy(&self.program, self.counts.clone())
    }
}
impl Body {
    fn copy(p: &MirProgram, counts: Option<Arc<Counts>>) -> Self {
        if let Some(c) = &counts {
            c.copies.fetch_add(1, Relaxed);
            c.peak.fetch_max(c.live.fetch_add(1, Relaxed) + 1, Relaxed);
        }
        Self {
            program: p.clone(),
            counts,
        }
    }
}
impl Drop for Body {
    fn drop(&mut self) {
        if let Some(c) = &self.counts {
            c.live.fetch_sub(1, Relaxed);
        }
    }
}

#[derive(Clone)]
pub(super) enum Snapshot {
    Owned(Body),
    Shared(Arc<Body>),
}

impl std::ops::Deref for Snapshot {
    type Target = MirProgram;
    fn deref(&self) -> &MirProgram {
        match self {
            Self::Owned(b) => &b.program,
            Self::Shared(b) => &b.program,
        }
    }
}

impl Preservation {
    pub(super) fn freeze(&self, p: &MirProgram) -> Snapshot {
        let counts = self.history.as_ref().and_then(|h| h.counts());
        let body = Body::copy(p, counts);
        if self.history.as_ref().is_some_and(|h| h.request.shared) {
            Snapshot::Shared(Arc::new(body))
        } else {
            Snapshot::Owned(body)
        }
    }

    pub(super) fn latest(&self) -> Option<&Snapshot> {
        if self.untracked {
            return None;
        }
        self.decisions
            .last()
            .map(|d| &d.selected)
            .or(self.core.as_ref())
    }
}
