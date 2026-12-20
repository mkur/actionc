"""Generate a qualification driver next to the scratch compiler."""
from pathlib import Path
import sys


def driver():
    source = Path("tools/compare6502/placement_trials.rs").read_text()
    source = source.replace('"../../', '"' + Path.cwd().as_posix() + '/')
    source = source.replace('"A" =>', '"E" => (false, false),\n        "A" =>')
    source = source.replace('..Mir6502Config::optimized()',
                            '..if policy == "E" { Mir6502Config::default() } else { Mir6502Config::optimized() }')
    source = source.replace('let config = Mir6502Config {', '''
    let origin = if policy == "E" { 0x3700 } else { origin };
    let config = Mir6502Config {''')
    source = source.replace('fs::write(base.with_extension("xex")', '''
    fs::write(base.with_extension("output"), format!("{output:?}")).unwrap();
    fs::write(base.with_extension("events"), serde_json::to_vec(&trace.events()).unwrap()).unwrap();
    fs::write(base.with_extension("xex")''')
    return source


if __name__ == "__main__":
    Path(sys.argv[1]).write_text(driver())
