"""Build separate observers and validate their output against normal release binaries."""
from bisect import bisect_left
from collections import Counter
import functools
import json
from pathlib import Path
import shutil
import struct
import subprocess as sp
import sys
import tempfile

from instrument import instrument, FIELDS, VIEWS
from workload import check_bytes, dump, environment, HERE, jobs, run


def link(build, deps, name, *flags):
    run(['rustc', '--edition=2024', '-O', HERE/'alloc.rs', '-o', build/name,
         '-L', f'dependency={deps}', '--extern', f'actionc={build}/libactionc.rlib', *flags])


def stacks(path, binary):
    """Use Apple nm's Rust demangler. Saved return addresses point after the call."""
    symbols = run(['nm', '-nU', '--demangle', binary], stdout=sp.PIPE, text=True)
    symbols = [(int(addr, 16), name) for addr, kind, name in
               (line.split(None, 2) for line in symbols.stdout.splitlines()) if kind in ('t','T')]
    addresses, names = zip(*symbols)

    @functools.cache
    def resolve(pc):
        if not addresses[0] < pc <= addresses[-1]:
            return None
        name = names[bisect_left(addresses, pc)-1]
        if name.startswith(('actionc::', '<actionc::')):
            return name.split('::<')[0]
        return ''

    data = path.read_bytes()
    slide, = struct.unpack_from('=q', data)
    counts, sizes = Counter(), Counter()
    unknown = 0
    for size, n, *pcs in struct.iter_unpack('=50Q', memoryview(data)[8:]):
        frames = [resolve(pc-slide) for pc in pcs[:n]]
        unknown += frames.count(None)
        site = next((name for name in frames if name), 'unattributed')
        counts[site] += 1
        if site.endswith(('::push_unique_mem', '::push_unique_range')):
            sizes[site, size] += 1
    assert counts.total() and counts['unattributed'] < counts.total()
    return dict(samples=counts.total(), outside_text=unknown, sites=counts,
                sizes=[[k, size, n] for (k, size), n in sizes.items()])


def build_work(work, label):
    with tempfile.TemporaryDirectory(dir=work) as tmp:
        tree = Path(tmp)/'observer'
        instrument(tree)
        target = work/'target-I'
        run(['cargo', 'build', '--locked', '--release', '--bin', 'actionc',
             '--manifest-path', tree/'Cargo.toml', '--target-dir', target])
        shutil.copy2(target/'release/actionc', work/label/'work')


def measure(work, label, name):
    build = work/label
    binary = build/name
    for case, goal, args in jobs(work):
        with tempfile.TemporaryDirectory(dir=work) as tmp:
            out = Path(tmp)/'out.xex'
            stack = Path(tmp)/'frames'
            env = environment()
            if name == 'sample':
                env['STACKS'] = str(stack)
            result = sp.run([binary, *args, '-o', out], check=True, env=env,
                            stdout=sp.PIPE, stderr=sp.PIPE)
            check_bytes(out.read_bytes(), work/'A'/goal/(case+'.xex'))
            check_bytes(result.stderr, work/'A'/goal/(case+'.log'))
            row = json.loads(result.stdout)
            if name == 'work':
                row['lengths'] = {view: dict(zip(FIELDS, bins, strict=True))
                                  for view, bins in zip(VIEWS, row['lengths'], strict=True)}
                for view, key in zip(VIEWS, ('classify_op','classify_posthome_op','classify_terminator')):
                    assert all(sum(b[:4]) == row['counts'][key] for b in row['lengths'][view].values())
            elif name == 'sample':
                row = stacks(stack, binary)
            dump(build/(case+'.'+name+'.json'), row)


if __name__ == '__main__':
    work, label, name = Path(sys.argv[1]), *sys.argv[2:4]
    if name == 'work':
        build_work(work, label)
    else:
        deps = Path(sys.argv[4]) if len(sys.argv) > 4 else Path('target/release/deps')
        if name == 'sample':
            assert sys.platform == 'darwin'
            link(work/label, deps, name, '--cfg', 'sample_requests')
        elif name == 'alloc':
            link(work/label, deps, 'test', '--test')
            run([work/label/'test'])
            link(work/label, deps, name)
        else:
            raise ValueError(name)
    measure(work, label, name)
