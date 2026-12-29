"""Insert work counters into a fresh private compiler copy, never into timed builds."""
from pathlib import Path
import re
import shutil

FIELDS = ('direct_references', 'address_references', 'reads', 'definite_writes',
          'direct_reads', 'direct_writes')
VIEWS = ('base', 'posthome', 'terminator')


def instrument(tree):
    root = Path.cwd()
    tree.mkdir(parents=True)
    shutil.copytree('src', tree/'src')
    for item in ('Cargo.toml Cargo.lock build.rs build_support crates embedded corpora '
                 'roms fixtures runtime samples tools docs').split():
        (tree/item).symlink_to(root/item, target_is_directory=Path(item).is_dir())
    files, metrics = {}, []

    def edit(file, change):
        path = tree/'src'/f'{file}.rs'
        def patch(raw):
            return change(raw.replace('\r\n', '\n'))

        src = files.get(path, path.read_bytes().decode())
        lf = patch(src)
        crlf = patch(src.replace('\r\n', '\n').replace('\n', '\r\n'))
        assert crlf == lf and lf != src.replace('\r\n', '\n'), path
        files[path] = lf

    def add(key, value='1'):
        if key not in metrics:
            metrics.append(key)
        return f'crate::perf::add({metrics.index(key)}, {value});'

    def inside(module, name, statement, end=False):
        def patch(src):
            start, = re.finditer(r'\bfn ' + name + r'\b', src)
            at = src.index('{', start.start()) + 1
            if end:
                at = src.index('\n    summary\n}', at)
            return src[:at] + '\n    ' + statement + src[at:]
        edit(module, patch)

    def before(module, token, line):
        def patch(src):
            assert src.count(token) == 1, (module, token)
            return src.replace(token, line+'\n'+token)
        edit(module, patch)

    a = 'mir6502/analysis/'
    for idx, fn in enumerate(('classify_op', 'classify_posthome_op', 'classify_terminator')):
        values = ','.join(f'summary.memory.{field}.len()' for field in FIELDS)
        inside(a+'effects', fn, add(fn) + f'crate::perf::observe({idx},[{values}],'
               'std::mem::size_of_val(&summary), std::mem::size_of_val(&summary.memory));', True)
    for module, fn in [('machine_liveness', 'entry_flag_transfer'), ('cfg', 'from_routine'),
                       ('known_callees', 'solve_exit_facts'), ('known_callees', 'summarize_mir_routine'),
                       ('known_callees', 'analyze_register_preservation'),
                       ('home_liveness', 'collect_home_universe'), ('home_liveness', 'collect_home_transfers')]:
        key = fn
        if module == 'home_liveness' and 'fn build_transfers(' in (tree/'src/mir6502/analysis/home_liveness.rs').read_text():
            fn = {'collect_home_universe':'collect_home_inputs',
                  'collect_home_transfers':'build_transfers'}[key]
        inside(a+module, fn, add(key))
    for stage in ('prehome', 'posthome'):
        inside(a+stage, 'new', add(stage+'_snapshots'))
        for fn in ('machine_liveness', 'home_liveness', 'param_availability', *(
                ('machine_values','home_definitions') if stage == 'posthome'
                else ('use_def','reaching_definitions','temp_liveness','dominance'))):
            counter = add(stage+'_'+fn)
            if stage == 'posthome' and fn in ('home_liveness','home_definitions'):
                other = 'home_definitions' if fn == 'home_liveness' else 'home_liveness'
                counter += f'if self.{fn}.get().is_none() && self.{other}.get().is_some() {{' + add('both_home_clients') + '}'
            inside(a+stage, fn, counter)
    inside('mir6502/preparation', 'resume_output', add('placement_resumes'))
    inside('mir6502/parameter_homes/calls', 'with_entries', add('residence_calls'))
    before(a+'machine_values', '        for op in &ops[..limit] {', add('ops_replayed','limit'))
    before('analysis/dataflow', '    DataflowResult {\n', add('solves') + add('evaluations','evaluations'))
    edit('lib', lambda src: src+'\npub mod perf;\n')
    before('main', '\n}', 'actionc::perf::report();')
    for path, data in files.items():
        path.write_bytes(data.encode())
    prelude = f'const KEYS: [&str; {len(metrics)}] = {metrics!r};\n'.replace("'", '"')
    probe = Path(__file__).with_name('work.rs').read_text()
    (tree/'src/perf.rs').write_text(prelude+probe)
