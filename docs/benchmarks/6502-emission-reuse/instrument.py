"""Generate a disposable, untraced MIR6502 measurement build."""
from pathlib import Path
import shutil
import sys


def edit(path, old, new):
    text = path.read_text()
    if text.count(old) != 1:
        raise ValueError((path, old))
    path.write_text(text.replace(old, new))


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
    shutil.copyfile(Path(__file__).with_name("probe.rs"), mir / "audit.rs")
    edit(mir / "mod.rs", "    Ok(selected.output)", """    audit::finish(&selected.output);
    Ok(selected.output)""")
    with (mir / "mod.rs").open("a") as out:
        out.write("\nmod audit;\n")

    # Record successful verification separately, before the emission timer starts.
    verify = mir / "verify.rs"
    for name in ("verify_program(", "verify_program_at_origin(", "verify_before_helper_resolution("):
        sig = "pub(super) fn " + name
        edit(verify, sig, "#[track_caller]\n" + sig)
    edit(verify, "fn verify_with_binding_phase(", "#[track_caller]\nfn verify_with_binding_phase(")
    edit(verify, "    let mut verifier = MirVerifier {", """
    let site = std::panic::Location::caller();
    super::audit::verify(program, origin, phase, bindings_ready, &site.to_string(), || {
    let mut verifier = MirVerifier {""")
    edit(verify, "        Err(verifier.diagnostics)\n    }", """        Err(verifier.diagnostics)
    }
    })""")
    edit(mir / "pre_emission.rs", "            self.verified.set(true);\n        }",
         "            self.verified.set(true);\n        } else { super::audit::borrowed(); }")

    edit(dest / "src/codegen/tracked_emitter.rs", "pub(crate) struct TrackedEmitter {",
         "#[derive(Clone, PartialEq, Eq)]\npub(crate) struct TrackedEmitter {")
    emit = mir / "emit.rs"
    for name in ("MirObjectLayout", "MirRoutineStorageLayout", "MirLayoutPlan"):
        edit(emit, f"#[derive(Debug, Default, Clone)]\nstruct {name} {{",
             f"#[derive(Debug, Default, Clone, PartialEq, Eq)]\nstruct {name} {{")
    for name in ("MirMachineSymbol", "MirStorageItem"):
        edit(emit, f"#[derive(Debug, Clone)]\nenum {name} {{",
             f"#[derive(Debug, Clone, PartialEq, Eq)]\nenum {name} {{")
    for name in ("MirObjectLayout", "MirBranchRelaxationPlan"):
        edit(emit, f"struct {name} {{", f"pub(super) struct {name} {{")
    edit(emit, "#[derive(Debug, Default, Clone)]\npub(super) struct MirEmissionSummary",
         "#[derive(Debug, Default, Clone, PartialEq, Eq)]\npub(super) struct MirEmissionSummary")
    edit(emit, "pub(super) fn emit_input(", "#[track_caller]\npub(super) fn emit_input(")
    edit(emit, "    let result = (|| {\n        input.verify()?;", """
    let site = std::panic::Location::caller();
    assert!(!trace.enabled(), "use the ordinary compiler for traced builds");
    let result = (|| {
        input.verify()?;
        super::audit::emit(mir,origin,physical_memory,references,&site.to_string(),emitter, |emitter,layout_ns| {
        let start = std::time::Instant::now();
        let mut layout_diagnostics = Vec::new();
        let (layout, branch_plan) = super::audit::layout(mir, origin, || {""")
    edit(emit, "        let mut layout_diagnostics = Vec::new();\n        let inline_probe",
         "        let inline_probe")
    edit(emit, "        let mut ctx = MirEmitContext::with_layout(mir, origin, layout, branch_plan);\n        if trace.final_artifact()", """
        (layout, branch_plan)
        });
        assert!(layout_diagnostics.is_empty());
        *layout_ns = start.elapsed().as_nanos();
        let mut ctx = MirEmitContext::with_layout(mir, origin, layout, branch_plan);
        if trace.final_artifact()""")
    edit(emit, "    })();\n    trace.event(\"attempt-end\"", "        })\n    })();\n    trace.event(\"attempt-end\"")
    late = mir / "late_cleanup/preservation.rs"
    edit(late, "    pub fn new(enabled: bool) -> Self {", """    pub fn new(enabled: bool) -> Self {
        crate::mir6502::audit::reset_window();""")
    edit(late, "        if !self.enabled {\n            return select(before);", """
        use crate::mir6502::audit;
        audit::boundary(true,&format!("{family:?}"),&before);
        if !self.enabled {
            let returned = select(before)?;
            audit::boundary(false,&format!("{family:?}"),&returned);
            return Ok(returned);""")
    edit(late, "        Ok(selected)\n", """        audit::boundary(false,&format!("{family:?}"),&selected);
        Ok(selected)
""")


if __name__ == "__main__":
    generate(Path(sys.argv[1]).resolve())
