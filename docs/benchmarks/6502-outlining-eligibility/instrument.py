"""Instrument a disposable 10ed5125 archive. Run once before building actionc."""
from pathlib import Path
import shutil

src = Path('src/mir6502')
assert not Path('.git').exists(), 'Use a disposable git archive'
assert (src / 'outline/sharing.rs').exists()


def edit(file, old, new):
    p = src / (file + '.rs')
    s = p.read_text().replace("\r\n", "\n")
    assert s.count(old) == 1, (file, old)
    p.write_text(s.replace(old, new))


shutil.copyfile(Path(__file__).with_name('probe.rs'), src / 'outline/probe.rs')
edit('outline', 'mod sequence;', 'mod sequence;\npub(super) mod probe;')
edit('mod', '    // Price loop rotations at the final helper and branch addresses.', '''
    if let Some(dir) = std::env::var_os("OUTLINE_STUDY") {
        outline::probe::measure(&selected, nir, config, runtime, dir.into());
    }
    outline::probe::force();
    // Price loop rotations at the final helper and branch addresses.''')
edit('outline', '    attempt.event(\n        "attempt-end",', '''    probe::rejected(reason);
    attempt.event(
        "attempt-end",''')
seq = 'outline/sequence'
edit(seq, '    Implied(u8),', '    Extra(probe::Physical),\n    Implied(u8),')
edit(seq, '    pub fn instruction(&self, key: Key, op: &MirOp) -> Option<Instruction> {',
     '''    pub fn instruction(&self, key: Key, op: &MirOp) -> Option<Instruction> {
        self.original(key,op).or_else(|| probe::instruction(self,key,op).map(Instruction::Extra))
    }
    fn original(&self, key: Key, op: &MirOp) -> Option<Instruction> {''')
edit(seq, '            Instruction::Implied(op) =>', '''            Instruction::Extra(v) => v.matches(self,owner,pc),
            Instruction::Implied(op) =>''')
edit(seq, '            (_, Some(Shape::Simple(i))) =>', '''            (Self::Extra(v),_) => v.accepts(r,op),
            (_, Some(Shape::Simple(i))) =>''')
edit(seq, '            Self::Implied(_) => 1,', '            Self::Extra(v) => v.bytes.len(),\n            Self::Implied(_) => 1,')
# Retain a superset of ranges, without changing production scalar(op) or
# accidentally broadening callee eligibility for the scalar-only experiments.
edit(seq, 'b.ops.iter().any(scalar)', 'b.ops.iter().any(probe::potential)')
edit('emit', '&& super::outline::scalar(op)', '&& super::outline::probe::potential(op)')
edit('outline/stack', '&& (scalar(op) || Recipe::', '&& (scalar(op) || probe::later(op) || Recipe::')
sh = 'outline/sharing'
edit(sh, '''    let [b] = r.blocks.as_slice() else {
        return None;
    };
    let calls''', '''    let calls''')
edit(sh, '''    if result_abi(r).is_none()
        || r.frame.direct_parameter_abi.is_none()
        || !matches!(b.terminator, MirTerminator::Return)
        || !b.ops.iter().all(scalar)
        || to != id''','''    if to != id''')
edit(sh, '''    Some(*id)
}

// Build at most LIMIT''','''    probe::direct(r, key, result_abi(r).is_some()).then_some(*id)
}

// Build at most LIMIT''')
edit(sh, '''                if !proved {
                    break;
                }''','''                if !proved {
                    if probe::look_through() {continue}
                    break;
                }''')
edit(sh, '        let mut result = choose(groups, reserved)?;', '''        let mut result = choose(groups, reserved)?;
        probe::capture(&result);''')
edit('outline', 'Err(_) => "finalization",',
     'Err(ds) => {probe::failure(format!("{:?}",ds)); "finalization"},')
# Save the actual inputs to the existing TN runtime tests for byte comparison.
p = Path('tools/vm-runtime-tests/tests/tn_dispatch.rs')
s = p.read_text().replace("\r\n", "\n")
needle = '                directory::check(&compiled, load_tn);\n                panels::check(&compiled, debug);'
assert s.count(needle) == 1
p.write_text(s.replace(needle, '''                if let Some(dir) = std::env::var_os("OUTLINE_DUMP") {
                    let path = std::path::PathBuf::from(dir).join(format!("{source}-{runtime:?}-{goal:?}.xex"));
                    std::fs::write(path, compiled.object_bytes()).unwrap();
                }
''' + needle))
