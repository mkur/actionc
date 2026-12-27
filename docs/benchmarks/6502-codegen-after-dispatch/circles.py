"""Feed control and trial binaries to the existing CIRCLE point and pixel tests."""
import csv
import os
from pathlib import Path
import re
import subprocess
import sys


def driver(source, tests):
    text = source.replace('\r\n', '\n').replace('#[path = "support/', f'#[path = "{tests}/support/')
    text = text.replace('use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};',
                        'use actionc::compiler::Runtime;')
    start = text.index('    let root =')
    end = text.index('            for label in [', start)
    return (text[:start] + '''
    let root = std::env::var("AUDIT").unwrap();
    for demo in [1, 2] {
        for (rt,runtime) in [("cart",Runtime::ActionCart), ("standalone",Runtime::Standalone)] {
            let path = Path::new(&root).join(format!("circle-dm{demo}-{rt}"));
            let image = std::fs::read(path.with_extension("xex")).unwrap();
            let listing = std::fs::read_to_string(path.with_extension("asm")).unwrap();
''' + text[end:].replace('image.object_bytes()', 'image.as_slice()'))


def circles(work):
    tests = Path('tools/vm-runtime-tests/tests').resolve()
    src = (tests/'circle.rs').read_text()
    lf = driver(src, tests)
    assert lf == driver(src.replace('\n', '\r\n'), tests)
    (work/'circles.rs').write_text(lf)
    deps = tests.parent/'target/release/deps'
    args = []
    for name in ['actionc', 'actionc_vm']:
        lib, = deps.glob('lib' + name + '-*.rlib')
        args.extend(['--extern', name + '=' + str(lib)])
    subprocess.run(['rustc', '--edition', '2024', '--test', '-O', '-L', 'dependency=' + str(deps),
                    *args, work/'circles.rs', '-o', work/'circles'],
                   env=dict(os.environ, CARGO_MANIFEST_DIR=str(tests.parent)), check=True)
    for variant in ('mir6502', 'double'):
        result = subprocess.run([work/'circles', 'toolkit_circle', '--nocapture'],
                                env=dict(os.environ, AUDIT=str(work/'out'/variant)),
                                capture_output=True, text=True)
        if result.returncode:
            raise RuntimeError(result.stdout + result.stderr)
        samples = re.findall(r'DM(\d) (\w+) (\d+) bytes, (\d+) Circle cycles, (\d+) points', result.stdout)
        assert len(samples) == 4 and '1 passed' in result.stdout
        for demo, rt, size, cycles, points in samples:
            name = 'circle-dm' + demo + ('-cart' if rt == 'ActionCart' else '-standalone')
            yield [name, variant, size, cycles, points]


if __name__ == '__main__':
    writer = csv.writer(sys.stdout, lineterminator='\n')
    writer.writerow(['case', 'build', 'bytes', 'cycles', 'points'])
    writer.writerows(circles(Path(sys.argv[1]).resolve()))
