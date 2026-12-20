"""Measure post-home demand by driver and audit summary reads in a scratch compiler."""
from pathlib import Path
import runpy
import sys
from comparisons import edit


def generate(dest):
    root = Path(__file__).resolve().parents[1]
    runpy.run_path(str(root / "6502-tn-reprofile/instrument.py"))["instrument"](dest)
    # Include the shifted-origin control from the release comparison matrix.
    driver = dest / "driver.rs"
    edit(driver, '"A" =>', '"E" => (false, false),\n        "A" =>')
    edit(driver, '..Mir6502Config::optimized()',
         '..if policy == "E" { Mir6502Config::default() } else { Mir6502Config::optimized() }')
    edit(driver, 'let config = Mir6502Config {', '''
    let origin = if policy == "E" { 0x3700 } else { origin };
    let config = Mir6502Config {''')
    src = dest / "instrumented/src"
    timer = src / "tn_time.rs"
    post = src / "mir6502/analysis/posthome.rs"
    driver = src / "mir6502/rewrite/driver.rs"
    callee = src / "mir6502/analysis/known_callees.rs"
    edit(timer, "struct Profile {", """struct Profile {
    demand: BTreeMap<&'static str, [usize; 9]>,""")
    edit(timer, '{"paths": paths,', '{"demand":s.demand, "paths": paths,')
    with timer.open("a") as out:
        out.write("""
pub fn demand(family: &'static str, mask: u8, candidates: usize, blocked: usize, applied: usize) {
    DATA.with_borrow_mut(|s| {
        let v=s.demand.entry(family).or_default();
        v[0]+=usize::from(applied==0);
        v[1]+=candidates;
        v[2]+=blocked;
        v[3]+=applied;
        for i in 0..5 { v[4+i]+=usize::from(mask & (1<<i) != 0); }
    });
}
""")
    edit(post, "    source: &'a MirRoutine,", """    pub(crate) queried: std::cell::Cell<u8>,
    source: &'a MirRoutine,""")
    edit(post, "            source: routine,", """            queried: Default::default(),
            source: routine,""")
    for idx, field in enumerate(["home_definitions", "home_liveness", "machine_liveness",
                                 "machine_values", "param_availability"]):
        marker = f"    pub(in crate::mir6502) fn {field}(&self)"
        line = next(s for s in post.read_text().splitlines() if s.startswith(marker))
        edit(post, line, line + f"\n        self.queried.set(self.queried.get() | {1 << idx});")
    edit(driver, "                for site in context.take_blocked_sites() {", """
                let blocked = context.take_blocked_sites();
                let blocked_count = blocked.len();
                for site in blocked {""")
    marker = "                drop(snapshot);\n                if plans.is_empty() {\n                    result.converged = true;\n                    return Ok(result);\n                }\n\n                let candidates = plans.len();"
    edit(driver, marker, """
                crate::tn_time::demand(self.trace_family, snapshot.queried.get(), plans.len(), blocked_count, 0);
""" + marker)
    marker = "                if applied_this_round == 0 {"
    edit(driver, marker, """
                crate::tn_time::demand(self.trace_family, 0, 0, 0, applied_this_round);
""" + marker)
    # Check every lookup while computing each routine's exit facts. This
    # includes calls from downstream value, preservation and alias analyses.
    edit(callee, "impl MirKnownCalleeSummaries {", """
thread_local! {
    static READS: std::cell::RefCell<BTreeSet<RoutineId>> = Default::default();
}
impl MirKnownCalleeSummaries {""")
    marker = "        self.routines.get(&routine)\n"
    edit(callee, marker, """        READS.with_borrow_mut(|r| r.insert(routine));
""" + marker)
    marker = 'crate::tn_time::count("summarized_routines",1);'
    edit(callee, marker, "READS.with_borrow_mut(|r|r.clear()); " + marker)
    marker = "                if !self.mutable_return_flags {"
    edit(callee, marker, """
                READS.with_borrow(|reads| {
                    for &target in reads {
                        let direct = view.blocks.iter().flat_map(|b| &b.ops).any(|op|
                            matches!(op, MirOp::Call { target: MirCallTarget::Routine(id), .. } if *id == target));
                        crate::tn_time::count(if direct {"direct_reads"} else {"other_reads"}, 1);
                    }
                });
""" + marker)
    marker = "                    changes.push((routine.id, summary));"
    edit(callee, marker, """                    crate::tn_time::count("changes",1);
""" + marker)

    # Recomputing skipped bodies before publishing the round compares every
    # stored exit with the original synchronous algorithm by induction.
    marker = "                if !pending[index] || machine_summaries.contains_key(&routine.id) {"
    edit(callee, marker, """
                if !pending[index] && !machine_summaries.contains_key(&routine.id)
                    && std::env::var_os("CHECK_SOLVER").is_some() {
                    let view = capture_views.get(&routine.id).unwrap_or(routine);
                    let mut full = summarize_mir_routine(view, self, normal, program);
                    if !self.mutable_return_flags { full.zn = None; }
                    assert_eq!(self.routines.get(&routine.id), Some(&full), "{}", routine.name);
                    crate::tn_time::count("checked_skips",1);
                }
""" + marker)


if __name__ == "__main__":
    generate(Path(sys.argv[1]).resolve())
