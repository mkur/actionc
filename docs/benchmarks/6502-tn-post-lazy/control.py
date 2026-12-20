"""Simulate carrying one verification result to the next selector in a scratch build.

Full clones and thread-local state are profiling tools only. The production
PreEmission contract ends with the immutable borrow.
"""
from pathlib import Path
import shutil
import sys


def generate(dest):
    root = Path.cwd()
    if dest == root or root in dest.parents:
        raise ValueError("use a new temporary directory outside the checkout")
    dest.mkdir()
    shutil.copytree(root / "src", dest / "src")
    for item in ("Cargo.toml Cargo.lock build.rs build_support crates embedded corpora "
                 "roms fixtures runtime samples tools docs").split():
        (dest / item).symlink_to(root / item, target_is_directory=Path(item).is_dir())
    mir = dest / "src/mir6502"

    def edit(path, old, new):
        text = path.read_text()
        if text.count(old) != 1:
            raise ValueError((path, old))
        path.write_text(text.replace(old, new))

    pre = mir / "pre_emission.rs"
    edit(pre, "impl<'a> PreEmission<'a> {", """
pub(super) type Witness = (MirProgram, u16);
struct Trial {
    incoming: Option<Witness>,
    successes: Vec<Witness>,
    family: String,
}
thread_local! {
    static TRIAL: std::cell::RefCell<Option<Trial>> = const { std::cell::RefCell::new(None) };
    static RECHECK: bool = std::env::var_os("TN_RECHECK").is_some();
}

pub(super) fn begin(incoming: Option<Witness>, before: &MirProgram, family: String) {
    let incoming = incoming.filter(|(p, _)| p == before);
    let next = Trial { incoming, successes: Vec::new(), family };
    assert!(TRIAL.with(|v| v.replace(Some(next))).is_none());
}

pub(super) fn finish(selected: Option<&MirProgram>) -> Option<Witness> {
    let trial = TRIAL.with(|v| v.take().unwrap());
    let selected = selected?;
    trial.successes.into_iter().find(|(p, _)| p == selected)
}

impl<'a> PreEmission<'a> {""")
    check = "verify::verify_program_at_origin(self.program, MirPhase::PreEmission, self.origin)?;"
    edit(pre, "            " + check, """
            let hit = TRIAL.with_borrow_mut(|window| {
                let Some(t) = window else { return false; };
                if !t.incoming.as_ref().is_some_and(|(p, o)| *o == self.origin && p == self.program) {
                    return false;
                }
                t.incoming = None;
                if RECHECK.with(|v| *v) { eprintln!("recheck {}", t.family); }
                true
            });
            if !hit || RECHECK.with(|v| *v) {
                verify::verify_program_at_origin(self.program, MirPhase::PreEmission, self.origin)?;
            }
            TRIAL.with_borrow_mut(|window| {
                if let Some(t) = window { t.successes.push((self.program.clone(), self.origin)); }
            });""")

    late = mir / "late_cleanup/preservation.rs"
    edit(late, "    decisions: Vec<SelectedDecision>,", """    decisions: Vec<SelectedDecision>,
    verified: Option<crate::mir6502::pre_emission::Witness>,""")
    edit(late, "            decisions: Vec::new(),", """            decisions: Vec::new(),
            verified: None,""")
    edit(late, "        let selected = select(before)?;", """
        use crate::mir6502::pre_emission;
        pre_emission::begin(self.verified.take(), &before, format!("{family:?}"));
        let result = select(before);
        self.verified = pre_emission::finish(result.as_ref().ok());
        let selected = result?;""")


if __name__ == "__main__":
    generate(Path(sys.argv[1]).resolve())
