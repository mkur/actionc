"""Install measurement counters in a disposable copy of a compiler source tree."""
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
    eprintln!("audit verify {phase:?} {bindings_ready} {origin}");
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
    shared = "enum InputEvidence" in view.read_text()
    pattern = r"evidence: InputEvidence::" if shared else r"verified: Cow::"
    lines = re.findall(r'(?m)^ +' + pattern + r'.*$', view.read_text())
    assert len(lines) == 2
    for line in lines:
        edit(view, line, line +'''
            audit_baseline: Cell::new(false),
            audit_seen: Cell::new(false),''')
    entry = ('        let cell = &self.evidence().measurement;' if shared
             else '        if !self.measured() {')
    edit(view, entry, '''
        let role = if self.audit_baseline.get() { "baseline" } else { "proposal" };
        let outcome = if !self.measured() { "miss" } else if self.audit_seen.get() {
            "local"
        } else { "inherited" };
        eprintln!("audit request {} {role} {outcome}", self.origin());
        self.audit_seen.set(true);
''' + entry)
    for name in ("record_bases register_copies pointer_retention argument_staging "
                 "pointer_byte_plus_one pointer_load_sharing argument_staging/x_forwarding "
                 "word_load_sharing pointer_retention/checked_ranges").split():
        path = mir / 'materialize' / (name + '.rs')
        line, = re.findall(r'(?m)^ +let original = [^;]+;', path.read_text())
        edit(path, line, line + '\n        original.audit_baseline.set(true);')
    emit = mir / 'emit.rs'
    for name in ('emission_invocations', 'inner_emission_probes', 'source_storage_inventory_builds'):
        counter = f'    trace.count("{name}", 1);'
        edit(emit, counter, counter + f'\n    eprintln!("audit {name}");')
    edit(emit, '    Some(SelectorMeasurement {', '''
    eprintln!("audit finalized");
    Some(SelectorMeasurement {''')
    edit(mir / 'materialize/address_values.rs', '        let measured = input.measure(&invocation)?;',
         '        eprintln!("audit cost");\n        let measured = input.measure(&invocation)?;')
    for method in ('physical_memory', 'protected_memory'):
        line, = re.findall(r'(?m)^ +pub fn '+method + r'\(.*$', emit.read_text())
        edit(emit, line, line + f'\n        eprintln!("audit {method}");')

    if shared:
        add_recheck(mir, view, emit)


def add_recheck(mir, view, emit):
    # Keep one independently measured local input per receiving view. The
    # shadow has no predecessor, so it cannot inherit a measurement itself.
    edit(view, '    audit_seen: Cell<bool>,', """    audit_seen: Cell<bool>,
    pub(super) shadow: OnceCell<Box<PreEmission<'a>>>,""")
    code = view.read_text()
    assert code.count('audit_seen: Cell::new(false),') == 2
    view.write_text(code.replace('audit_seen: Cell::new(false),',
                                 'audit_seen: Cell::new(false), shadow: OnceCell::new(),'))
    edit(view, '        self.audit_seen.set(true);', '''
        self.audit_seen.set(true);
        if outcome == "inherited" && std::env::var_os("RECHECK_LAYOUT").is_some() {
            eprintln!("audit begin layout");
            let fresh = Box::new(Self::new(self.program, self.origin));
            let facts = fresh.measurement(&super::trace::Trace::disabled()).unwrap();
            assert_eq!(facts, self.shadow_facts().unwrap());
            self.shadow.set(fresh).ok().unwrap();
            eprintln!("audit checked layout");
        }''')
    edit(view, '    pub fn measured(&self) -> bool {', '''
    pub(super) fn shadow_facts(&self) -> Option<&super::emit::SelectorMeasurement> {
        self.evidence().measurement.get().map(Box::as_ref)
    }

    pub fn measured(&self) -> bool {''')
    for kind in ('struct MirObjectLayout', 'struct MirRoutineStorageLayout', 'struct MirLayoutPlan',
                 'enum MirStorageItem', 'enum MirMachineSymbol'):
        old, = re.findall(r'(?m)^#\[derive\(.*\)\]\n'+kind + ' ', emit.read_text())
        edit(emit, old, old.replace(')]', ', PartialEq)]'))
    edit(emit, 'pub(super) struct SelectorMeasurement {',
         '#[derive(Debug, PartialEq)]\npub(super) struct SelectorMeasurement {')
    edit(emit, "    facts: &'a SelectorMeasurement,", """    facts: &'a SelectorMeasurement,
    shadow: Option<&'a SelectorMeasurement>,""")
    edit(emit, '            facts: self.measurement(trace)?,', '''            facts: self.measurement(trace)?,
            shadow: self.shadow.get().and_then(|input| input.shadow_facts()),''')
    for method, suffix in [('physical_memory', '    pub fn protected_memory('),
                           ('protected_memory', '}\n\npub(super) fn measure_selector(')]:
        old = '        memory\n    }\n' + ('\n' if method == 'physical_memory' else '') + suffix
        edit(emit, old, '''
        if let Some(facts) = self.shadow {
            eprintln!("audit begin METHOD");
            let other = MeasuredInput { mir: self.mir, origin: self.origin, facts, shadow: None };
            assert_eq!(memory, other.METHOD(references, &Trace::disabled()));
            eprintln!("audit checked METHOD");
        }
'''.replace('METHOD', method) + old)
    cost = mir / 'materialize/address_values.rs'
    edit(cost, 'pub(super) struct Cost {', '#[derive(Debug, PartialEq)]\npub(super) struct Cost {')
    edit(cost, '''        Some(Self {
            bytes: measured.bytes(),
            routine_bytes,
            homes,
        })''', '''        let result = Self { bytes: measured.bytes(), routine_bytes, homes };
        if let Some(fresh) = input.shadow.get() {
            eprintln!("audit begin cost");
            let shadow = Self::measure_input(fresh, &crate::mir6502::trace::Trace::disabled());
            assert_eq!(Some(&result), shadow.as_ref());
            eprintln!("audit checked cost");
        }
        Some(result)''')


if __name__ == '__main__':
    install(*map(Path, sys.argv[1:]))
