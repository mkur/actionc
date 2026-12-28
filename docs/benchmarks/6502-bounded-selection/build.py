"""Compile isolated release controls without changing the product CLI or checkout."""
import argparse
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('work', type=Path)
    parser.add_argument('builds', nargs='+', choices=list('ABCD'))
    parser.add_argument('--profile-work', action='store_true')
    args = parser.parse_args()
    work = args.work.resolve()
    work.mkdir(exist_ok=True, parents=True)
    temporary = tempfile.TemporaryDirectory(dir=work)
    root = Path(temporary.name)
    for name in ['Cargo.lock', 'Cargo.toml', 'build.rs', 'build_support', 'embedded', 'corpora', 'crates', 'roms', 'fixtures', 'docs', 'surveys', 'tests', 'tools', 'samples']:
        link = root / name
        if not link.exists():
            link.symlink_to(Path(name).resolve())
    src = root / 'src'
    shutil.copytree('src', src)
    digest = hashlib.sha256()
    for path in sorted(src.rglob('*.rs')):
        digest.update(str(path.relative_to(root)).encode() + b'\0' + path.read_bytes() + b'\0')
    print('Rust input', digest.hexdigest(), flush=True)
    policy = src / 'mir6502/selection.rs'
    code = policy.read_text()
    target = work / 'release-target'
    if args.profile_work:
        import profile_work
        profile_work.instrument(src)
        code += """
pub(super) fn profile_bounded() -> bool {
    matches!(std::env::var("WORK_POLICY").unwrap().as_str(), "C" | "D")
}
pub(super) fn profile_reuse() -> bool {
    matches!(std::env::var("WORK_POLICY").unwrap().as_str(), "B" | "D")
}
"""
        profile = src / 'mir6502/materialize/prefix.rs'
        profile.write_text(profile.read_text().replace('const PROFILE: bool = false;', 'const PROFILE: bool = true;'))
    for build in args.builds:
        variant = code
        for switch, enabled in [('BOUNDED', build in 'CD'), ('REUSE', build in 'BD')]:
            variant, n = re.subn(rf'const {switch}: bool = (?:true|false);',
                                 f'const {switch}: bool = {str(enabled).lower()};', variant)
            assert n == 1
        policy.write_text(variant)
        out = work / build
        out.mkdir(exist_ok=True)
        print('Building', build, flush=True)
        subprocess.run(['cargo', 'build', '--locked', '--release', '--bin', 'actionc', '--bin', 'actionc-emit'],
                       cwd=root, env=dict(os.environ, CARGO_TARGET_DIR=str(target)), check=True)
        for binary in ['actionc', 'actionc-emit']:
            shutil.copy2(target / 'release' / binary, out / binary)
    temporary.cleanup()


if __name__ == '__main__':
    main()
