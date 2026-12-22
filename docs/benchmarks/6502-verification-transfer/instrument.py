"""Install verifier diagnostics in a disposable copy of one actionc source tree."""
from pathlib import Path
import re
import shutil
import sys


def edit(path, old, new):
    text = path.read_text()
    if text.count(old) != 1:
        raise ValueError((path, old))
    path.write_text(text.replace(old, new))


def install(source, dest):
    dest.mkdir()
    for name in ("Cargo.toml Cargo.lock build.rs build_support crates embedded corpora "
                 "roms fixtures runtime samples tools docs").split():
        (dest / name).symlink_to(Path(name).resolve(), target_is_directory=Path(name).is_dir())
    shutil.copytree(source, dest / 'src')
    mir = dest / 'src/mir6502'
    edit(mir / 'verify.rs', '    let mut verifier = MirVerifier {', '''
    eprintln!("audit call {phase:?} {bindings_ready} {origin}");
    let mut verifier = MirVerifier {''')
    edit(mir / 'mod.rs', '    preservation.begin(&baseline);',
         '    eprintln!("audit trial");\n    preservation.begin(&baseline);')
    edit(mir / 'late_cleanup/preservation.rs', '        if !self.enabled {', '''
        struct Scope;
        impl Drop for Scope {
            fn drop(&mut self) { eprintln!("audit end"); }
        }
        let _scope = Scope;
        eprintln!("audit start {family:?}");
        if !self.enabled {''')
    view = mir / 'pre_emission.rs'
    edit(view, "pub(super) struct PreEmission<'a> {", """pub(super) struct PreEmission<'a> {
    pub(super) audit_baseline: Cell<bool>,
    audit_seen: Cell<bool>,""")
    code = view.read_text()
    code, n = re.subn(r'(?m)^( +)measurement: OnceCell::new\(\),', r'''\1audit_baseline: Cell::new(false),
\1audit_seen: Cell::new(false),
\1measurement: OnceCell::new(),''', code)
    if n not in (1, 2):
        raise ValueError(n)
    view.write_text(code)
    edit(view, '        if !self.verified.get() {', '''
        if !self.audit_seen.replace(true) && self.verified.get() {
            assert!(self.audit_baseline.get());
            eprintln!("audit inherited");
            if std::env::var_os("RECHECK_INHERITED").is_some() {
                verify::verify_program_at_origin(self.program, MirPhase::PreEmission, self.origin)
                    .expect("inherited verification failed");
            }
        }
        if !self.verified.get() {
            eprintln!("audit role {}", if self.audit_baseline.get() { "baseline" } else { "proposal" });''')
    for name in ("record_bases register_copies pointer_retention argument_staging "
                 "pointer_byte_plus_one pointer_load_sharing argument_staging/x_forwarding "
                 "word_load_sharing pointer_retention/checked_ranges").split():
        path = mir / 'materialize' / (name + '.rs')
        line, = re.findall(r'(?m)^ +let original = [^;]+;', path.read_text())
        edit(path, line, line + '\n        original.audit_baseline.set(true);')


if __name__ == '__main__':
    install(*map(Path, sys.argv[1:]))
