// Compiled only in the disposable release build. Node 0 is the process root.
use crate::mir6502::{MirProgram, MirRoutine};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::Instant;

#[derive(Default)]
struct Profile {
    index: HashMap<(usize, &'static str), usize>,
    // Parent, name, calls, elapsed ns, direct children's elapsed ns.
    nodes: Vec<(usize, &'static str, usize, u64, u64)>,
    current: usize,
    effects: HashMap<usize, usize>,
    events: Vec<(usize, String, Option<usize>, u64)>,
}

thread_local! {
    static DATA: RefCell<Profile> = RefCell::default();
    static COMPARE: bool = std::env::var_os("PROFILE_EQUALITY").is_some();
    static PAUSED: Cell<bool> = const { Cell::new(false) };
    static PROGRAMS: RefCell<Vec<MirProgram>> = const { RefCell::new(Vec::new()) };
    static ROUTINES: RefCell<Vec<MirRoutine>> = const { RefCell::new(Vec::new()) };
}

pub struct Scope {
    start: Option<Instant>,
    event: Option<usize>,
}

pub fn enter(name: &'static str) -> Scope {
    if PAUSED.get() {
        return Scope {
            start: None,
            event: None,
        };
    }
    DATA.with_borrow_mut(|s| {
        let parent = s.current;
        s.current = *s.index.entry((parent, name)).or_insert_with(|| {
            s.nodes.push((parent, name, 0, 0, 0));
            s.nodes.len()
        });
    });
    Scope {
        start: Some(Instant::now()),
        event: None,
    }
}

pub fn label(name: String) -> Scope {
    enter(Box::leak(name.into_boxed_str()))
}

fn identity<T: Eq + Clone>(seen: &mut Vec<T>, value: &T) -> Option<usize> {
    if !COMPARE.with(|x| *x) {
        return None;
    }
    PAUSED.set(true);
    let id = seen
        .iter()
        .rposition(|old| old == value)
        .unwrap_or_else(|| {
            seen.push(value.clone());
            seen.len() - 1
        });
    PAUSED.set(false);
    Some(id)
}

fn record(key: String, id: Option<usize>) -> usize {
    DATA.with_borrow_mut(|s| {
        s.events.push((s.current, key, id, 0));
        s.events.len() - 1
    })
}

pub fn program(key: &str, value: &MirProgram) -> usize {
    let id = PROGRAMS.with_borrow_mut(|seen| identity(seen, value));
    record(key.to_owned(), id)
}

pub fn request(name: &'static str, key: String, value: &MirProgram) -> Scope {
    let mut scope = enter(name);
    scope.event = Some(program(&key, value));
    scope
}

pub fn reaching(value: &MirRoutine) -> Scope {
    let mut scope = enter("reaching");
    let id = ROUTINES.with_borrow_mut(|seen| identity(seen, value));
    scope.event = Some(record(format!("r{}/{}", value.id.0, value.name), id));
    scope
}

impl Drop for Scope {
    fn drop(&mut self) {
        let Some(start) = self.start else { return };
        let ns = start.elapsed().as_nanos() as u64;
        DATA.with_borrow_mut(|s| {
            let node = &mut s.nodes[s.current - 1];
            node.2 += 1;
            node.3 += ns;
            s.current = node.0;
            if s.current != 0 {
                s.nodes[s.current - 1].4 += ns;
            }
            if let Some(i) = self.event {
                s.events[i].3 = ns;
            }
        });
    }
}

#[inline]
pub fn effect() {
    if COMPARE.with(|x| *x) {
        DATA.with_borrow_mut(|s| *s.effects.entry(s.current).or_default() += 1);
    }
}

pub fn finish() {
    DATA.with_borrow(|s| {
        assert_eq!(s.current, 0);
        let result =
            serde_json::json!({"nodes": s.nodes, "events": s.events, "effects": s.effects});
        std::fs::write(
            std::env::var_os("PROFILE_PATH").unwrap(),
            result.to_string(),
        )
        .unwrap();
    });
}
