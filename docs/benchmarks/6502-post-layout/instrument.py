"""Install nested timers and the optional typed equality census in a fresh directory."""
from pathlib import Path
import re
import shutil
import sys


def edit(path, old, new):
    text = path.read_text()
    if text.count(old) != 1:
        raise ValueError((path, old))
    path.write_text(text.replace(old, new))


def scratch(dest):
    dest.mkdir()
    for name in ("Cargo.toml Cargo.lock build.rs build_support crates embedded corpora "
                 "roms fixtures runtime samples tools docs").split():
        (dest / name).symlink_to(Path(name).resolve(), target_is_directory=Path(name).is_dir())
    src = dest / 'src'
    shutil.copytree('src', src)
    return src


def install(dest):
    src = scratch(dest)
    shutil.copyfile(Path(__file__).with_name('profile.rs'), src / 'profile.rs')
    with (src / 'lib.rs').open('a') as f:
        f.write('\npub mod profile;\n')
    edit(src / 'cli.rs', 'move || run_compiler(flavor, args)', """move || {
        let total = crate::profile::enter("cli");
        run_compiler(flavor, args);
        drop(total);
        crate::profile::finish();
    }""")

    def file(module):
        return src / 'mir6502' / (module + '.rs')

    def hook(module, function, code):
        path = file(module)
        text = path.read_text()
        match = re.search(r'\bfn ' + function + r'(?:<[^\n{]*>)?\(', text)
        if not match:
            raise ValueError((module, function))
        pos = text.index('{', match.end()) + 1
        path.write_text(text[:pos] + '\n' + code + '\n' + text[pos:])

    def scope(module, function, name):
        hook(module, function, f'let _timer = crate::profile::enter("{name}");')

    scopes = {
        'mod': 'generate_output_impl lower_program prepare_emission_input finish_materialization finish_emission_preparation finalize_image',
        'preparation': 'resume_resolved resume_products',
        'materialize': 'materialize_core run_prehome_canonicalization_group run_prehome_selection_group run_pre_home_cleanup_fixed_point finish_core_callee_tail run_posthome_structural_group run_posthome_cleanup_group',
        'parameter_homes': 'select_output propose_with_layout',
        'parameter_homes/physical': 'verify_relocation check_entering_homes',
        'parameter_homes/cross_call': 'propose_configured',
        'parameter_homes/spills': 'place_at verify_at',
        'late_cleanup/mod': 'select_definitions apply_traced collect_reads callee_contracts_preserved measure_input',
        'late_cleanup/preservation': 'validate',
        'emit': 'measure_selector emit_with_layout emission_probe_for_layout_traced populate_physical_memory source_storage_ranges',
        'analysis/known_callees': 'solve_exit_facts summarize_mir_routine analyze_register_preservation summarize_routine_reads summarize_routine_writes',
    }
    for module, names in scopes.items():
        for fn in names.split():
            scope(module, fn, fn)
    for module, fn, label in [
        ('parameter_homes/physical', 'verify', 'physical_check'),
        ('parameter_homes/consolidation', 'propose', 'consolidation'),
        ('late_cleanup/mod', 'select', 'cleanup'),
        ('late_cleanup/pruning', 'select', 'pruning'),
        ('late_cleanup/register_reuse', 'apply', 'register_reuse'),
        ('analysis/reaching_defs', 'state_before', 'reaching_query'),
        ('analysis/cfg', 'from_routine', 'cfg'),
        ('analysis/machine_values', 'analyze_with_known_callees_and_memory_map', 'value_flow'),
        ('analysis/machine_liveness', 'analyze_with_policy', 'machine_live'),
        ('analysis/home_definitions', 'analyze', 'home_defs'),
        ('analysis/home_liveness', 'analyze', 'home_live'),
        ('analysis/prehome', 'new', 'pre_snapshot'),
        ('analysis/posthome', 'new', 'post_snapshot'),
    ]:
        scope(module, fn, label)
    for fn, name in [('run_fixed_point_by_key', 'pre_driver'), ('run_fixed_point_with_maps', 'post_driver')]:
        hook('rewrite/driver', fn, f'''
        let _driver = crate::profile::enter("{name}");
        let _family = crate::profile::enter(self.trace_family);''')
    for stage in ('pre', 'post'):
        path = file('analysis/' + stage + 'home')
        text = path.read_text()
        for m in reversed(list(re.finditer(r'\.get_or_init\(\|\| ', text))):
            start = m.end()
            end = text.index(')\n    }', start)
            key = text[text.rindex('self.', 0, start)+5:m.start()].strip()
            expr = text[start:end]
            text = (text[:start] + '{let _field = crate::profile::enter("' + stage +
                    '_field/' + key + '"); ' + expr + '}' + text[end:])
        path.write_text(text)
    hook('parameter_homes', 'try_proposal', 'let _trial = crate::profile::label(format!("placement/{stage}"));')
    hook('analysis/reaching_defs', 'analyze', 'let _request = crate::profile::reaching(routine);')
    hook('analysis/known_callees', 'analyze_exit_facts', '''
        let policy = if mutable_return_flags { "flags" } else if source_home_origin.is_some() {
            "homes"
        } else if normal.is_some() { "residence" } else { "rewrite" };
        let _request = crate::profile::request(policy, format!("{policy}/{source_home_origin:?}"), program);''')
    hook('verify', 'verify_with_binding_phase', '''
        let _request = crate::profile::request("verify", format!("{phase:?}/{bindings_ready}/{origin}"), program);''')
    for marker, program in [('if !self.enabled {', 'before.borrow()'), ('Ok(selected)', 'program')]:
        extra = ('let _selector = crate::profile::label(format!("selector/{family:?}"));' if 'before' in program else '')
        key = 'before' if extra else 'after'
        edit(file('late_cleanup/preservation'), '        ' + marker, f'''
        {extra}
        crate::profile::program("{key}", {program});
        {marker}''')
    line = '        for d in &self.decisions {'
    edit(file('late_cleanup/preservation'), line, line + '''
            let _replay = crate::profile::label(format!("replay/{:?}", d.family));
            crate::profile::program("witness", &d.before);''')

    machine = file('analysis/machine_values')
    scope('analysis/machine_values', 'state_at', 'value_query')
    edit(machine, 'known_callees: known_callees.clone(),', """
            known_callees: {
                let _clone = crate::profile::enter("clone_summaries");
                known_callees.clone()
            },""")
    old = "let ops = routine\n            .blocks"
    edit(machine, old, 'let _copy = crate::profile::enter("copy_query_inputs");\n        ' + old)
    hook('analysis/effects', 'classify_op', 'crate::profile::effect();')

    # Match the derived field-by-field implementation and time the three major
    # aggregate types. Cloning a Vec<MirBlock> is nested under its routine.
    path = file('ir')
    for name in ('MirProgram', 'MirRoutine', 'MirBlock'):
        old = '#[derive(Debug, Clone, PartialEq, Eq)]\npub struct ' + name + ' {'
        body = path.read_text().split(old)[1].split('\n}')[0]
        fields = re.findall(r'(?m)^    pub (\w+):', body)
        assignments = ', '.join(f'{f}: self.{f}.clone()' for f in fields)
        edit(path, old, f'''
impl Clone for {name} {{
    fn clone(&self) -> Self {{
        let _clone = crate::profile::enter("clone/{name}");
        Self {{ {assignments} }}
    }}
}}
''' + old.replace('Clone, ', ''))


if __name__ == '__main__':
    install(Path(sys.argv[1]).resolve())
