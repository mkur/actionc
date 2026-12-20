"""Generate a scratch TN profiler for the lazy pre-home compiler."""
from pathlib import Path
import re
import runpy
import sys


def lazy_fields(pre, edit):
    fields = ("use_def", "reaching_definitions", "home_liveness", "temp_liveness",
              "param_availability", "dominance", "machine_liveness")
    for field in fields:
        text = pre.read_text()
        start = text.index(f" fn {field}(&self)")
        body = text[start:text.index("\n    }", start)]
        expr, = re.findall(r"\.get_or_init\(\|\| (.+)\)", body)
        hook = f'let _field = crate::tn_time::enter("pre_field/{field}");'
        edit(pre, body, body.replace(expr, "{ " + hook + " " + expr + " }"))


def generate(dest):
    previous = Path(__file__).resolve().parents[1] / "6502-tn-post-scheduling/instrument.py"
    runpy.run_path(str(previous))["generate"](dest, lazy_fields)
    src = dest / "instrumented/src"
    timer = src / "tn_time.rs"

    def edit(path, old, new):
        text = path.read_text()
        if text.count(old) != 1:
            raise ValueError((path, old))
        path.write_text(text.replace(old, new))

    # Capture program identities in the equality run only. The indices
    # delimit requests even for a selector making no calls or no changes.
    edit(timer, "    fields: BTreeMap<&'static str, [u128; 4]>,", """
    boundaries: Vec<(usize, String, Option<usize>)>,
    sites: Vec<(usize, String)>,""")
    edit(timer, '"fields": s.fields', '"boundaries": s.boundaries, "sites": s.sites')
    old = timer.read_text()
    edit(timer, old[old.index("#[derive(Default, Debug)]"):old.index("pub fn finish")], """
pub fn boundary(family: String, program: &MirProgram) {
    DATA.with_borrow_mut(|s| {
        let id = COMPARE.with(|x| x.then(|| program_id(s, program)));
        s.boundaries.push((s.calls.len(), family, id));
    });
}

#[track_caller]
pub fn callee_site() {
    let loc = std::panic::Location::caller();
    DATA.with_borrow_mut(|s| {
        s.sites.push((s.calls.len(), format!("{}:{}", loc.file(), loc.line())));
    });
}

""")
    late = src / "mir6502/late_cleanup/preservation.rs"
    edit(late, "        if !self.enabled {\n            return select(before);", """
        crate::tn_time::boundary(format!("{family:?}"), &before);
        if !self.enabled {
            let result = select(before)?;
            crate::tn_time::boundary(format!("{family:?}"), &result);
            return Ok(result);""")
    edit(late, "        Ok(selected)\n", """
        crate::tn_time::boundary(format!("{family:?}"), &selected);
        Ok(selected)
""")
    callees = src / "mir6502/analysis/known_callees.rs"
    for name in ("analyze", "analyze_for_rewriting", "analyze_for_source_homes",
                 "analyze_for_residence"):
        sig = f"    pub(in crate::mir6502) fn {name}(program:"
        edit(callees, sig, "    #[track_caller]\n" + sig)
    edit(callees, "    fn analyze_exit_facts(", "    #[track_caller]\n    fn analyze_exit_facts(")
    hook = 'let _observation = crate::tn_time::observe(format!("analysis/'
    edit(callees, hook, "crate::tn_time::callee_site();\n    " + hook)


if __name__ == "__main__":
    generate(Path(sys.argv[1]).resolve())
