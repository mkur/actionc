//! Closed physical inputs to register-copy replay. The driver receives
//! only these two queries, including its whole-program observer scan.
//! All other layout decisions derive from the frozen MIR and origin.
use super::{MirMem, MirPhysicalMemory, RoutineId};
use std::cell::RefCell;

pub(super) trait Physical {
    fn resolve(&self, owner: RoutineId, mem: &MirMem, width: u16) -> Option<u16>;
    fn ordinary_byte(&self, owner: RoutineId, mem: &MirMem) -> bool;
}

impl Physical for MirPhysicalMemory {
    fn resolve(&self, owner: RoutineId, mem: &MirMem, _: u16) -> Option<u16> {
        self.address(owner, mem)
    }
    fn ordinary_byte(&self, owner: RoutineId, mem: &MirMem) -> bool {
        self.ordinary(owner, mem)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Read {
    Address(RoutineId, MirMem, u16, Option<u16>),
    Ordinary(RoutineId, MirMem, bool),
}

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub(in crate::mir6502) struct Observations(Vec<Read>);

impl Observations {
    pub fn matches(&self, map: &MirPhysicalMemory) -> bool {
        self.0.iter().all(|q| match q {
            Read::Address(id, mem, _, answer) => map.address(*id, mem) == *answer,
            Read::Ordinary(id, mem, answer) => map.ordinary(*id, mem) == *answer,
        })
    }

    pub fn storage(&self) -> usize {
        self.0.capacity() * size_of::<Read>()
    }
}

pub(super) struct Capture<'a> {
    map: &'a MirPhysicalMemory,
    reads: RefCell<Observations>,
}

impl<'a> Capture<'a> {
    pub fn new(map: &'a MirPhysicalMemory) -> Self {
        Self {
            map,
            reads: Default::default(),
        }
    }
    pub fn finish(self) -> Observations {
        self.reads.into_inner()
    }
}

impl Physical for Capture<'_> {
    fn resolve(&self, owner: RoutineId, mem: &MirMem, width: u16) -> Option<u16> {
        let address = self.map.address(owner, mem);
        self.reads
            .borrow_mut()
            .0
            .push(Read::Address(owner, mem.clone(), width, address));
        address
    }
    fn ordinary_byte(&self, owner: RoutineId, mem: &MirMem) -> bool {
        let ordinary = self.map.ordinary(owner, mem);
        self.reads
            .borrow_mut()
            .0
            .push(Read::Ordinary(owner, mem.clone(), ordinary));
        ordinary
    }
}

// Observe the independent replay without consulting any proposed inputs.
// Keep its implementation separate so missing reads in Capture are visible.
pub(super) struct Audit<'a> {
    pub map: &'a MirPhysicalMemory,
    pub reads: RefCell<Observations>,
}
impl Physical for Audit<'_> {
    fn resolve(&self, owner: RoutineId, mem: &MirMem, width: u16) -> Option<u16> {
        let result = self.map.resolve(owner, mem, width);
        self.reads
            .borrow_mut()
            .0
            .push(Read::Address(owner, mem.clone(), width, result));
        result
    }
    fn ordinary_byte(&self, owner: RoutineId, mem: &MirMem) -> bool {
        let result = self.map.ordinary_byte(owner, mem);
        self.reads
            .borrow_mut()
            .0
            .push(Read::Ordinary(owner, mem.clone(), result));
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[atari_test::case]
    fn standalone_validation_detects_missing_negative_address_and_classification() {
        let mut map = MirPhysicalMemory::default();
        let id = RoutineId(0);
        let m = MirMem::Global {
            id: crate::nir::SymbolId(3),
            offset: 0,
        };
        let saving = Capture::new(&map);
        let fresh = Audit {
            map: &map,
            reads: Default::default(),
        };
        assert_eq!(saving.resolve(id, &m, 2), None);
        assert_eq!(fresh.resolve(id, &m, 2), None);
        assert!(!saving.ordinary_byte(id, &m));
        assert!(!fresh.ordinary_byte(id, &m));
        let mut log = saving.finish();
        let all = fresh.reads.into_inner();
        assert_eq!(log, all);
        log.0.remove(0);
        assert_ne!(log, all);
        map.global(crate::nir::SymbolId(3), 0x5100, 2, false);
        assert_eq!(map.resolve(id, &m, 2), Some(0x5100));
        assert!(
            log.matches(&map),
            "omitting absence would allow a stale hit"
        );
        assert!(!all.matches(&map));
        map.global(crate::nir::SymbolId(3), 0x5100, 2, true);
        assert!(
            !log.matches(&map),
            "classification changed at the same address"
        );
        assert!(map.ordinary_byte(id, &m));
    }
}
