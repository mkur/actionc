use crate::mir6502::MirProgram;
use std::{cell::RefCell, collections::BTreeMap, time::Instant};

#[derive(Default)]
struct Profile {
    stack: Vec<(&'static str, u128)>,
    paths: BTreeMap<Vec<&'static str>, (usize, u128, u128)>,
    counters: BTreeMap<&'static str, usize>,
    programs: Vec<MirProgram>,
    calls: Vec<(String, usize, String)>,
}
thread_local! {
    static DATA: RefCell<Profile> = RefCell::default();
    static COMPARE: bool = std::env::var_os("TN_COMPARE_INPUTS").is_some();
}

pub struct Scope(Instant);

pub fn enter(name: &'static str) -> Scope {
    DATA.with_borrow_mut(|s| s.stack.push((name, 0)));
    Scope(Instant::now())
}

impl Drop for Scope {
    fn drop(&mut self) {
        let ns = self.0.elapsed().as_nanos();
        DATA.with_borrow_mut(|s| {
            let path: Vec<_> = s.stack.iter().map(|x| x.0).collect();
            let (_, children) = s.stack.pop().unwrap();
            if let Some(parent) = s.stack.last_mut() {
                parent.1 += ns;
            }
            let t = s.paths.entry(path).or_default();
            t.0 += 1;
            t.1 += ns;
            t.2 += ns - children;
        });
    }
}

pub fn count(key: &'static str, n: usize) {
    DATA.with_borrow_mut(|s| *s.counters.entry(key).or_default() += n);
}

// Run full equality comparisons only in a separate, untimed process.
pub fn observe(key: String, program: &MirProgram) {
    if !COMPARE.with(|x| *x) {
        return;
    }
    DATA.with_borrow_mut(|s| {
        let index = s
            .programs
            .iter()
            .rposition(|old| old == program)
            .unwrap_or_else(|| {
                s.programs.push(program.clone());
                s.programs.len() - 1
            });
        let path: Vec<_> = s.stack.iter().map(|x| x.0).collect();
        s.calls.push((key, index, path.join(">")));
    });
}

pub fn finish() {
    DATA.with_borrow(|s| {
        assert!(s.stack.is_empty());
        let paths: Vec<_> = s.paths.iter().map(|(p, t)| (p.join(">"), t)).collect();
        println!(
            "{}",
            serde_json::json!({"paths": paths, "counters": s.counters, "calls": s.calls})
        );
    });
}
