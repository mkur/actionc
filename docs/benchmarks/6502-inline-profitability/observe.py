"""Build a private observer in a scratch directory. Keep source trees intact."""
from pathlib import Path
import shutil
import subprocess
import sys

from collect import collect

work, build, source = Path(sys.argv[1]), sys.argv[2], Path(sys.argv[3]).resolve()
assert __debug__ and build in ('A','B','C')
scratch = work / ('observer-' + build)
scratch.mkdir()
shutil.copytree(source / 'src', scratch / 'src')
for name in ['build.rs', 'Cargo.toml', 'Cargo.lock']:
    shutil.copy(source / name, scratch / name)
for name in 'atr build_support corpora crates embedded fixtures roms runtime samples surveys'.split():
    (scratch / name).symlink_to(source / name)
file = scratch / 'src/mir6502/materialize/inlining_cost.rs'
s = file.read_text()
marker = '    let new_starts = starts(after);'
assert s.count(marker) == 1
file.write_text(s.replace(marker, marker + """
    if let Ok(root) = std::env::var("ACTIONC_OBSERVER") {
        let caller = old_caller.id.0;
        for (form, image, starts, mir) in [
            ("call", before, &old_starts, old_caller),
            ("trial", after, &new_starts, new_caller),
        ] {
            let path=format!("{root}/{caller}-{form}");
            std::fs::write(format!("{path}.txt"), format!("{mir:#?}")).unwrap();
            std::fs::write(format!("{path}.json"),serde_json::to_vec(&serde_json::json!({
                "form":form,"caller":caller,"starts": starts.iter().map(|(id,pc)|(id.0,*pc)).collect::<Vec<_>>(),
                "sites":sites.iter().map(|(id,n)|(id.0,*n)).collect::<Vec<_>>(),
                "names":mir.name,"blocks":image.blocks.iter().filter(|(r,_,_)|r==&mir.id).map(|(_,b,range)|(b.0,range.start,range.end)).collect::<Vec<_>>(),
                "bytes":image.bytes,"origin":image.origin})).unwrap()).unwrap();
        }
    }
"""))

subprocess.run(['cargo', 'build', '--locked', '--release', '--bin', 'actionc'],
               cwd=scratch, check=True)
collect(work, build, scratch / 'target/release/actionc')
