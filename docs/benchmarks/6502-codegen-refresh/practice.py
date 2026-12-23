"""Use the existing 64-tick VM test with an external object and its symbol listing."""
from pathlib import Path
import os
import subprocess
import sys

if not __debug__:
    raise RuntimeError('Run without -O')
out = Path(sys.argv[1]).resolve()
tests = Path('tools/vm-runtime-tests/tests').resolve()
deps = tests.parent / 'target/release/deps'
driver = (tests / 'mr_robot.rs').read_text()
driver = driver.replace('#[path = "support/', f'#[path = "{tests}/support/')
driver = driver.replace('let image = Game::compile("samples/mr-robot/main.act");\n    let bytes = image.object_bytes().len();', '''
    let dir = Path::new(&std::env::var("AUDIT").unwrap()).to_owned();
    let image = std::fs::read(dir.join("robot-standalone.xex")).unwrap();
    let bytes = image.len();''')
driver = driver.replace('let mut game = Game::from_image(&image);', '''
        let (mut vm, profile) = support::vm_for(Runtime::Standalone);
        vm.load_atari_object_for_execution(profile, &image).unwrap();
        let listing = std::fs::read_to_string(dir.join("robot-standalone.asm")).unwrap();
        let mut game = Game {vm,listing};''')
driver = driver.replace('let mut charge = |pc: u16, cost| cycles[usize::from(pc)] += cost;', '''
        let mut visits = vec![0_u64; 65536];
        let mut charge = |pc: u16, cost| {
            cycles[usize::from(pc)] += cost;
            visits[usize::from(pc)] += 1;
        };''')
driver = driver.replace('let costs = routine_costs(&lf, &cycles);', '''
        let trace: String = cycles.iter().enumerate().filter(|(_, c)| **c > 0)
           .map(|(pc,c)| format!("{pc},{},{c}\\n",visits[pc])).collect();
        std::fs::write(dir.join(format!("visits-{actors}.csv")), trace).unwrap();
        let costs = routine_costs(&lf, &cycles);''')
if '--state' in sys.argv:
    sys.argv.remove('--state')
    driver = driver.replace('let mut visits =', r'''
        let mut state = Vec::new();
        let base = game.listing.lines()
            .find_map(|s| s.strip_prefix("ACTIONC_ORIGIN = $")).unwrap();
        let bots = game.listing.lines()
            .find_map(|s| s.strip_prefix("global_PLAY_bots = ACTIONC_ORIGIN + $")).unwrap();
        let bots = u16::from_str_radix(base,16).unwrap() + u16::from_str_radix(bots,16).unwrap();
        let player = game.addr("PLAY_robot")..=game.addr("PLAY_burning");
        let cells = game.word("ROOM_cells");
        let mut visits =''')
    driver = driver.replace('peak = peak.max(end - start);', r'''
            peak = peak.max(end - start);
            state.extend(player.clone().map(|addr| game.read(addr)));
            for range in [bots..bots+28, cells..cells+800, 0xa000..0xb000] {
                state.extend(range.map(|addr| game.read(addr)));
            }''')
    driver = driver.replace('let trace: String =', r'''
        assert!(!state.is_empty());
        std::fs::write(dir.join(format!("state-{actors}.bin")), state).unwrap();
        let trace: String =''')
assert 'let mut game = Game {vm,listing};' in driver and 'let bytes = image.len()' in driver
(out / 'driver.rs').write_text(driver)
args = []
for name in ['actionc', 'actionc_vm']:
    lib, = deps.glob('lib' + name + '-*.rlib')
    args += ['--extern', name + '=' + str(lib)]
subprocess.run(['rustc', '--edition', '2024', '--test', '-O', '-L', 'dependency=' + str(deps),
                *args, out / 'driver.rs', '-o', out / 'driver'],
               env=dict(os.environ, CARGO_MANIFEST_DIR=str(tests.parent)), check=True)
for path in sys.argv[2:]:
    d = out / path
    run = subprocess.run([out/'driver','practice_frame_cost','--nocapture'],
                         env=dict(os.environ, AUDIT=str(d)), text=True, capture_output=True)
    (d/'practice.log').write_text(run.stdout)
    print(path, [l for l in run.stdout.splitlines() if l.startswith('actors=')])
    if run.returncode:
        print(run.stderr)
        run.check_returncode()
    assert run.stdout.count("actors=") == 2 and "1 passed" in run.stdout
