"""Profile the macOS compiler worker separately from the wall-time comparisons."""
from collections import Counter
from pathlib import Path
import re
import subprocess as sp
import sys
import tempfile

from workload import check_bytes, dump, environment, jobs, run


def symbols(binary):
    def names(*flags):
        listing = run(['nm', '-nU', *flags, binary], stdout=sp.PIPE, text=True)
        for line in listing.stdout.splitlines():
            address, kind, name = line.split(None, 2)
            if kind in ('t', 'T'):
                yield address, name

    result = {}
    for (a, raw), (b, pretty) in zip(names(), names('--demangle'), strict=True):
        assert a == b
        result[raw.removeprefix('_')] = pretty.split('::<')[0]
    return result


def summarize(path, names):
    graph = path.read_text().split(': actionc\n',1)[1].split('Total number in stack')[0]
    frames = re.findall(r'^([ +!|:]*)(\d+) (\S+)  \(in ([^)]+)\)',graph,re.M)
    stack, exclusive = [], Counter()
    for prefix, samples, symbol, lib in frames:
        depth = (len(prefix)-6)//2
        assert 0 <= depth <= len(stack)
        del stack[depth:]
        exclusive[tuple(stack)] -= int(samples)
        stack.append(names.get(symbol, symbol) if lib == 'actionc' else lib)
        exclusive[tuple(stack)] += int(samples)
    inclusive, leaf = Counter(), Counter()
    proposals, resumes = Counter(), Counter()
    for frames, count in exclusive.items():
        if 'actionc::cli::run_compiler' in frames:
            assert count >= 0
            leaf[frames[-1]] += count
            hits = {name: count for name in set(frames)}
            inclusive.update(hits)
            # Other replays can also resume an image. Report both scopes.
            if 'actionc::mir6502::parameter_homes::try_proposal' in hits:
                proposals.update(hits)
            if 'actionc::mir6502::preparation::resume_image' in hits:
                resumes.update(hits)
    assert leaf.total()
    return dict(samples=leaf.total(), inclusive=inclusive, leaf=leaf,
                proposals=proposals, resumes=resumes)


def profile(work, label):
    binary = work/label/'actionc'
    names = symbols(binary)
    for case, goal, args in jobs(work):
        with tempfile.TemporaryDirectory(dir=work) as tmp:
            out = Path(tmp)/'out.xex'
            path = work/label/(case+'.sample.txt')
            with sp.Popen([binary,*args,'-o',out], env=environment()) as child:
                run(['sample',str(child.pid),'30','1','-file',path])
                assert child.wait() == 0
            check_bytes(out.read_bytes(), work/'A'/goal/(case+'.xex'))
            dump(work/label/(case+'.cpu.json'), summarize(path,names))


if __name__ == '__main__':
    profile(Path(sys.argv[1]), sys.argv[2])
