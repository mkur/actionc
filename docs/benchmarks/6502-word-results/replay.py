"""Run listing controls and edits with the existing ReAction, KALSCOPE and practice oracles."""
import csv
import importlib.util
import os
from pathlib import Path
import re
from struct import unpack_from
import subprocess
import sys

work = Path(sys.argv[1]).resolve()
tests = Path('tools/vm-runtime-tests/tests').resolve()
deps = work/'vm/release/deps'
variants = ['control', 'arithmetic', 'all']
rows = {}
# Use elapsed cycles to distinguish taken branches in the pinned VM.
instrument = """
thread_local! { static HITS: std::cell::RefCell<Vec<(u64,u64)>> = std::cell::RefCell::new(vec![(0,0);65536]); }
fn hit(pc: u16, cost: u64) {
    HITS.with(|v| {
        let hits = &mut v.borrow_mut()[pc as usize];
        hits.0 += 1;
        hits.1 += cost;
    });
}
fn save(stem: &str, part: &str) {
    HITS.with(|v| {
        let data:String = v.borrow().iter().enumerate().filter(|(_,count)| count.0 != 0)
            .map(|(pc,(n,c))| format!("{pc},{n},{c}\\n")).collect();
        std::fs::write(format!("{stem}-{part}.hits"), data).unwrap();
        v.borrow_mut().fill((0,0));
    });
}
"""


def driver(name, text):
    text = text.replace('\r\n', '\n').replace('#[path = "support/', f'#[path = "{tests}/support/')
    start = text.index('let options =' if name == 'reaction' else 'let compiled =')
    end = text.index('let boundary =' if name == 'reaction' else 'let gen_p =')
    sample = 'sample.trim_end_matches(".act")' if name == 'reaction' else '"kalscope"'
    text = text[:start] + '''
        let rt = if runtime == Runtime::Standalone {"standalone"} else {"cart"};
        let dir = std::env::var("AUDIT").unwrap();
        let stem = format!("{dir}/{}-{rt}", ''' + sample + ''');
        let image = std::fs::read(format!("{stem}.xex")).unwrap();
        let listing = std::fs::read_to_string(format!("{stem}.asm")).unwrap();
        ''' + text[end:]
    if name == 'reaction':
        text = text.replace('CompileMode::Optimized, ', '').replace('image.object_bytes()', '&image')
        text = text.replace('&image.len()', 'image.len()')
        text = text.replace('vm.step_cpu().unwrap();', '''
            let t = vm.cpu().cycles();
            vm.step_cpu().unwrap();
            hit(pc, vm.cpu().cycles()-t);''')
        text = text.replace('first = vm.cpu().cycles();', 'first = vm.cpu().cycles(); save(&stem, "first");')
        text = text.replace('assert_eq!(hash, expected', 'save(&stem, "flight"); assert_eq!(hash, expected')
    else:
        text = text.replace('compiled.object_bytes()', '&image')
        text = text.replace('let step = vm.step_cpu();', '''
        let t = vm.cpu().cycles();
        let step = vm.step_cpu();
        hit(registers.pc, vm.cpu().cycles()-t);''')
        text = text.replace('        run_to(&mut vm, gen_e, runtime);', '''
        run_to(&mut vm, gen_p, runtime);
        save(&stem, "setup");
        let start = vm.cpu().cycles();
        run_to(&mut vm, gen_e, runtime);
        eprintln!("KALSCOPE {rt} {}", vm.cpu().cycles()-start);
        save(&stem, "draw");''', 1)
        text = text.replace('let ram = vm.bus_mut().ram_mut();', 'save(&stem, "reset"); let ram = vm.bus_mut().ram_mut();', 1)
    return text + instrument


def run_test(name):
    source = (tests/(name+'.rs')).read_text()
    if name == 'circle':
        path = Path(__file__).parent.parent / '6502-codegen-after-dispatch/circles.py'
        spec = importlib.util.spec_from_file_location('circles', path)
        circles = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(circles)
        edited = circles.driver(source, tests)
        assert edited == circles.driver(source.replace('\n', '\r\n'), tests)
    else:
        edited = driver(name, source)
        assert edited == driver(name, source.replace('\n', '\r\n'))
    rust = work/(name+'.rs')
    rust.write_text(edited)
    args = []
    for lib in ['actionc', 'actionc_vm']:
        path, = deps.glob('lib'+lib+'-*.rlib')
        args.extend(['--extern', f'{lib}={path}'])
    subprocess.run(['rustc', '--edition', '2024', '--test', '-O', '-Awarnings',
                    '-L', f'dependency={deps}', *args, rust, '-o', work/name],
                   env=dict(os.environ, CARGO_MANIFEST_DIR=str(tests.parent)), check=True)
    for variant in variants:
        folder = work/variant
        result = subprocess.run([work/name, '--nocapture', '--test-threads', '1'], capture_output=True,
                                text=True, env=dict(os.environ, AUDIT=str(folder)))
        (folder/(name+'.log')).write_text(result.stdout + result.stderr)
        if result.returncode:
            raise RuntimeError(result.stdout + result.stderr)
        if name == 'circle':
            assert '2 passed' in result.stdout
        elif name == 'reaction':
            records = re.findall(r'(boing|lander).act Mir6502 (\w+) +XEX \d+ bytes +first frame (\d+) cycles +next 119 updates (\d+)', result.stderr)
            assert len(records) == 4
            for sample, rt, first, flight in records:
                case = sample + ('-cart' if rt == 'ActionCart' else '-standalone')
                rows.setdefault((case, 'first'), []).append(int(first))
                rows.setdefault((case, 'flight'), []).append(int(flight))
        else:
            records = re.findall(r'KALSCOPE (\w+) (\d+)', result.stderr)
            assert len(records) == 2
            for rt, cycles in records:
                rows.setdefault(('kalscope-'+rt, 'draw'), []).append(int(cycles))


def branch_penalty(folder, case, part):
    image = (folder/(case+'.xex')).read_bytes()
    start, end = unpack_from('<HH', image, 2)
    code = image[6:-6]
    assert len(code) == end-start+1
    extra = 0
    for pc, hits, cycles in csv.reader(open(folder/f'{case}-{part}.hits')):
        pc = int(pc)
        if start <= pc < end and code[pc-start] & 31 == 16:
            taken = int(cycles) - 2*int(hits)
            assert 0 <= taken <= int(hits)
            dest = pc+2+unpack_from('b', code, pc-start+1)[0]
            if (pc+2) // 256 != dest // 256:
                extra += taken
    return extra


if sys.argv[2:] == ['--circle-only']:
    # Check the CIRCLE harness against fresh controls without applying the
    # historical listing edits or requiring their revision-specific sites.
    variants = ['control']
    run_test('circle')
    sys.exit(0)


if sys.argv[2:] == ['--alternate-origin']:
    # The control PCs in sites.csv only apply at the original origins.
    # Keep raw counts and page penalties separate at the second origin.
    work = work / 'alt'
    run_test('reaction')
    assert len(rows) == 8
    with (work/'vm.csv').open('w', newline='') as stream:
        writer = csv.writer(stream, lineterminator='\n')
        writer.writerow(['case', 'phase', *variants, *('page_'+v for v in variants)])
        for (case, part), costs in sorted(rows.items()):
            assert len(costs) == 3
            pages = [branch_penalty(work/v, case, part) for v in variants]
            writer.writerow([case, part, *costs, *pages])
    sys.exit(0)


run_test('circle')
run_test('reaction')
run_test('kalscope')
practice = Path(__file__).parent.parent / '6502-codegen-refresh/practice.py'
driver_text = practice.read_text().replace("deps = tests.parent / 'target/release/deps'", f"deps = Path({str(deps)!r})")
assert str(deps) in driver_text
(work/'practice.py').write_text(driver_text)
subprocess.run([sys.executable, work/'practice.py', work, *variants, '--state'], check=True)
for variant in variants:
    f = work / variant
    for actors, play, draw, peak in re.findall(r'actors=(\w+) xex=\d+ play=(\d+) draw=(\d+) peak=(\d+)', (f/'practice.log').read_text()):
        key = 'state-'+actors+'.bin'
        state = (f/key).read_bytes()
        assert len(state) == 320576 and state == (work/'control'/key).read_bytes()
        part = 'actors' if actors == 'true' else 'empty'
        rows.setdefault(('robot-standalone', part), []).append(int(play)+int(draw))
        (f/f'robot-standalone-{part}.hits').write_bytes((f/f'visits-{actors}.csv').read_bytes())

with (work/'vm.csv').open('w', newline='') as stream:
    writer = csv.writer(stream, lineterminator='\n')
    writer.writerow(['case', 'phase', *variants, *('page_'+v for v in variants), 'visits', 'removed_cycles'])
    assert len(rows) == 12
    for (case, part), costs in sorted(rows.items()):
        assert len(costs) == 3
        hits = {int(pc):int(count) for pc,count,*_ in csv.reader(open(work/'control'/f'{case}-{part}.hits'))}
        sites = [s for s in csv.DictReader(open(work/'sites.csv')) if s['case'] == case and s['status'] == 'trial']
        counts = [(hits.get(int(s['first_store'],16),0),int(s['cycles'])) for s in sites]
        pages = [branch_penalty(work/v, case, part) for v in variants]
        writer.writerow([case, part, *costs, *pages, sum(n for n,_ in counts), sum(n*c for n,c in counts)])
