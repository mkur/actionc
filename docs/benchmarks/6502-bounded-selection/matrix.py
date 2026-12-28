"""Run from the root with prebuilt release compilers and fixed application inputs."""
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
from pathlib import Path
import argparse
import csv
import shlex
import subprocess

HERE = Path(__file__).resolve().parent
GOALS = ('O2', 'O3', 'Os')


def digest(path):
    return sha256(path.read_bytes()).hexdigest()


def write(path, rows):
    with path.open('w', newline='') as stream:
        writer = csv.DictWriter(stream, fieldnames=rows[0], lineterminator='\n')
        writer.writeheader()
        writer.writerows(rows)


def jobs(work):
    with (HERE.parent / '6502-release-quality/cases.csv').open(newline='') as stream:
        cases = list(csv.DictReader(stream))
    assert len(cases) == 62
    for goal in GOALS:
        for case in cases:
            args = shlex.split(case[goal])
            if args[-1].startswith('../'):
                args[-1] = str(work / args[-1][3:])
                assert digest(Path(args[-1])) == case['sha256']
            yield case['case'], goal, args
        yield 'robot-full', goal, [
            '--mode', 'mir6502', '--runtime', 'standalone', '--origin', '0x3000',
            '-' + goal, '--module-path', 'build/mr-robot/original',
            '--module-path', 'samples/mr-robot/atari', '--module-path', 'build/mr-robot/graphics',
            '--listing', '', '-o', '', 'samples/mr-robot/main.act',
        ]


def inputs(work):
    files = {Path(args[-1]) for _, _, args in jobs(work)}
    for directory in ['samples/mr-robot', 'samples/tn/modern', 'build/mr-robot/original',
                      'build/mr-robot/graphics']:
        files.update(p for p in Path(directory).rglob('*') if p.suffix.lower() == '.act')
    return [dict(path=p.name if p.parent == work else str(p), sha256=digest(p))
            for p in sorted(files)]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('work', type=Path)
    parser.add_argument('build', choices=list('ABCD'))
    parser.add_argument('--threads', type=int, default=3)
    options = parser.parse_args()
    work, build = options.work, options.build
    dest = work / build
    dest.mkdir(exist_ok=True)
    source = inputs(work)
    if build == 'A':
        write(work / 'inputs.csv', source)
    else:
        with (work / 'inputs.csv').open(newline='') as stream:
            assert source == list(csv.DictReader(stream))

    def compile_case(job):
        case, goal, args = job
        out = dest / goal
        out.mkdir(exist_ok=True)
        for flag, suffix in (('-o', '.xex'), ('--listing', '.asm')):
            args[args.index(flag) + 1] = str(out / (case + suffix))
        process = subprocess.run([dest / 'actionc', *args], capture_output=True)
        (out / (case + '.log')).write_bytes(process.stderr)
        process.check_returncode()
        data = out / (case + '.xex')
        return dict(case=case, goal=goal, size=data.stat().st_size, sha256=digest(data),
                    listing=digest(out / (case + '.asm')), diagnostics=digest(out / (case + '.log')))

    with ThreadPoolExecutor(options.threads) as pool:
        rows = list(pool.map(compile_case, jobs(work)))
    assert source == inputs(work)
    write(dest / 'images.csv', rows)


if __name__ == '__main__':
    main()
