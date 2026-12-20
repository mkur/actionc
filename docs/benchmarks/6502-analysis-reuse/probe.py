"""Generate an untimed, single-compilation analysis census outside the checkout."""
from pathlib import Path
import re
import runpy
import sys


def generate(dest):
    original = Path(__file__).resolve().parents[1] / "6502-tn-reprofile"
    runpy.run_path(str(original / "instrument.py"))["instrument"](dest)
    src = dest / "instrumented/src"
    root = src / "mir6502"

    def edit(path, marker, replacement):
        body = path.read_text()
        if body.count(marker) != 1:
            raise ValueError((path, marker))
        path.write_text(body.replace(marker, replacement))

    def scope(module, name, label):
        path = root / (module + ".rs")
        body = path.read_text()
        start = re.search(r"\bfn " + name + r"\(", body).end()
        index = body.index("{", start) + 1
        path.write_text(body[:index] + "\nlet _where = crate::tn_time::enter(" + label + ");\n" + body[index:])

    edit(root / "pre_emission.rs", "if !self.verified.get() {", """
        crate::tn_time::count("local_verification_requests", 1);
        if self.verified.get() && std::env::var_os("FRESH_VERIFY").is_none() {
            crate::tn_time::count("verification_reuses", 1);
            crate::tn_time::observe("verification_reuse".into(), self.program);
            if std::env::var_os("CHECK_REUSE").is_some() {
                verify::verify_program_at_origin(self.program, MirPhase::PreEmission, self.origin).unwrap();
            }
        } else {
            crate::tn_time::count("local_full_checks", 1);
        """)
    edit(root / "late_rewrite.rs", "        self.summaries\n", """
        crate::tn_time::count("local_rewrite_requests", 1);
        let fresh = std::env::var_os("FRESH_REWRITE").is_some();
        if let Some(old) = self.summaries.get() {
            if !fresh { crate::tn_time::observe("rewrite_reuse".into(), self.program); }
            if fresh || std::env::var_os("CHECK_REUSE").is_some() {
                let full = MirKnownCalleeSummaries::analyze_for_rewriting(self.program);
                assert_eq!(&full, old);
            }
            crate::tn_time::count(if fresh { "local_rewrite_builds" } else { "rewrite_reuses" }, 1);
        } else {
            crate::tn_time::count("local_rewrite_builds", 1);
        }
        self.summaries
""")
    for module in ["late_cleanup/mod.rs", "materialize/word_load_sharing.rs"]:
        edit(root / module, "source.summaries().clone()", """
        { let plain = source.summaries();
          let _clone_time = crate::tn_time::enter("clone_for_entry_flags");
          plain.clone() }""")
    scope("late_cleanup/mod", "read_observations",
          'if scratch_lifetimes {"scratch-reads"} else {"all-reads"}')
    scope("late_cleanup/mod", "apply_traced", "purpose")
    scope("late_cleanup/pruning", "select", '"pruning"')
    scope("late_cleanup/register_reuse", "apply", '"register-reuse"')
    scope("late_cleanup/mod", "callee_contracts_preserved", '"contracts"')
    scope("late_cleanup/preservation", "validate", '"preservation-replay"')
    # An address is a diagnostic hint only. Check full equality and inspect
    # the selector's mutation and rollback boundaries before grouping calls.
    edit(src / "tn_time.rs", 's.calls.push((key, index, path.join(">")));',
         's.calls.push((format!("{key}@{program:p}"), index, path.join(">")));')
    edit(root / "verify.rs", "Err(verifier.diagnostics)",
         'crate::tn_time::count("failed_checks",1); Err(verifier.diagnostics)')


if __name__ == "__main__":
    generate(Path(sys.argv[1]).resolve())
