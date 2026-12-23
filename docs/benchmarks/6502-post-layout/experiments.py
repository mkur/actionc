"""Generate three independent cost probes in a disposable copy. No compiler edits."""
from pathlib import Path
import sys
from instrument import edit, scratch

# A cursor belongs to one immutable analysis result. Discard on clone.
CURSOR = """
#[derive(Debug, Default)]
struct Cursor(std::cell::RefCell<Option<(MirBlockId, usize, MirMachineValueState)>>);
impl Clone for Cursor {
    fn clone(&self) -> Self { Self::default() }
}
impl PartialEq for Cursor {
    fn eq(&self, _: &Self) -> bool { true }
}
impl Eq for Cursor {}
thread_local! {
    static CURSOR: bool = std::env::var_os("AUDIT_CURSOR").is_some();
    static CHECK: bool = std::env::var_os("AUDIT_CHECK").is_some();
    static COUNTS: std::cell::Cell<[usize; 3]> = const { std::cell::Cell::new([0; 3]) };
}

pub(crate) fn report() {
    if CHECK.with(|x| *x) {
        eprintln!("audit queries/prefix/skipped {:?}", COUNTS.get());
    }
}
"""

# Retain the entire typed input and clone the result on a hit. Only the
# plain rewrite policy participates. Bound the table to one late pipeline.
TABLE = """
thread_local! {
    static TABLE: std::cell::RefCell<Option<Vec<(MirProgram, MirKnownCalleeSummaries)>>> =
        const { std::cell::RefCell::new(None) };
    static CHECK: bool = std::env::var_os("AUDIT_CHECK").is_some();
    static HOMES: std::cell::RefCell<Option<(MirProgram, u16, MirKnownCalleeSummaries)>> =
        const { std::cell::RefCell::new(None) };
    static HOME_HITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static HITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(crate) fn report() {
    if CHECK.with(|x| *x) {
        eprintln!("audit home_hits {}", HOME_HITS.get());
    }
}

pub(crate) fn begin() {
    if std::env::var_os("AUDIT_SUMMARIES").is_some() {
        assert!(TABLE.replace(Some(Vec::new())).is_none());
        HITS.set(0);
    }
}

pub(crate) fn end() {
    if let Some(entries) = TABLE.take() {
        if CHECK.with(|x| *x) {
            eprintln!("audit summaries/distinct/hits {} {}", entries.len(), HITS.get());
        }
    }
}
"""


def install(dest):
    mir = scratch(dest) / 'mir6502'
    m = mir / 'analysis/machine_values.rs'
    with m.open('a') as f:
        f.write(CURSOR)
    field = 'pub(in crate::mir6502) struct MirMachineValueAvailability {'
    edit(m, field, field + '\n    cursor: Cursor,')
    line = '            known_callees: known_callees.clone(),'
    edit(m, line, '            cursor: Cursor::default(),\n' + line)
    edit(m, 'let mut state = MirMachineValueState {', 'let initial = || MirMachineValueState {')
    loop = '''        for op in &ops[..limit] {
            apply_op(&mut state, op, &self.known_callees, &self.memory_map);
        }
        Ok(state)'''
    edit(m, loop, '''
        let enabled = CURSOR.with(|x| *x);
        let saved = if enabled { self.cursor.0.take() } else { None };
        let (start, mut state) = match saved {
            Some((b, n, saved)) if b == block && n <= limit => (n, saved),
            _ => (0, initial()),
        };
        for op in &ops[start..limit] {
            apply_op(&mut state, op, &self.known_callees, &self.memory_map);
        }
        if enabled {
            self.cursor.0.replace(Some((block, limit, state.clone())));
        }
        if CHECK.with(|x| *x) {
            let [queries, full, saved] = COUNTS.get();
            COUNTS.set([queries + 1, full + limit, saved + start]);
            let mut fresh = initial();
            for op in &ops[..limit] {
                apply_op(&mut fresh, op, &self.known_callees, &self.memory_map);
            }
            assert_eq!(state, fresh);
        }
        Ok(state)''')
    c = mir / 'analysis/known_callees.rs'
    with c.open('a') as f:
        f.write(TABLE)
    edit(c, '        Self::analyze_exit_facts(program, false, None, None)', '''
        let hit = TABLE.with_borrow(|cell| {
            cell.as_ref()?.iter().rev().find(|(old, _)| old == program).map(|(_, v)| v.clone())
        });
        if let Some(hit) = hit {
            if CHECK.with(|x| *x) {
                HITS.set(HITS.get() + 1);
                assert_eq!(hit, Self::analyze_exit_facts(program, false, None, None));
            }
            return hit;
        }
        let value = Self::analyze_exit_facts(program, false, None, None);
        TABLE.with_borrow_mut(|cell| {
            if let Some(entries) = cell {
                entries.push((program.clone(), value.clone()));
            }
        });
        value''')
    solve = 'Self::analyze_exit_facts(program, false, Some(program), Some(origin))'
    edit(c, '        ' + solve, """
        let fresh = || Self::analyze_exit_facts(program, false, Some(program), Some(origin));
        if std::env::var_os("AUDIT_HOMES").is_none() {
            return fresh();
        }
        let hit = HOMES.with_borrow(|cell| {
            let (old, base, result) = cell.as_ref()?;
            (*base == origin && old == program).then(|| result.clone())
        });
        if let Some(hit) = hit {
            if CHECK.with(|x| *x) {
                HOME_HITS.set(HOME_HITS.get() + 1);
                assert_eq!(hit, fresh());
            }
            return hit;
        }
        let value = fresh();
        HOMES.replace(Some((program.clone(), origin, value.clone())));
        value""")
    mod = mir / 'mod.rs'
    edit(mod, '    preservation.begin(&baseline);',
         '    analysis::known_callees::begin();\n    preservation.begin(&baseline);')
    edit(mod, '    Ok(mir)\n}\n\nfn generate_output_impl', '''
    analysis::known_callees::end();
    Ok(mir)
}

fn generate_output_impl''')
    edit(mod, '    trace.select_final_artifact(selected.trace_snapshot);',
         '    analysis::known_callees::report();\n    analysis::machine_values::report();\n    trace.select_final_artifact(selected.trace_snapshot);')


if __name__ == '__main__':
    install(Path(sys.argv[1]).resolve())
