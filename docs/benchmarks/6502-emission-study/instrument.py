"""Install study hooks only in a new disposable checkout. Run at repository root."""
from pathlib import Path
import shutil
import sys
import re

here = Path(__file__).resolve().parent
root = Path.cwd()
dest = Path(sys.argv[1]).resolve()
if dest == root or root in dest.parents:
    raise ValueError("use a new temporary directory outside the checkout")
dest.mkdir()
shutil.copytree(root / "src", dest / "src")
for item in ("Cargo.toml Cargo.lock build.rs build_support crates embedded corpora "
             "roms fixtures runtime samples tools docs").split():
    (dest / item).symlink_to(root / item, target_is_directory=Path(item).is_dir())
m = dest / "src/mir6502"
c = dest / "src/codegen"


def edit(file, old, new):
    s = file.read_text()
    if s.count(old) != 1:
        raise ValueError((file, old, s.count(old)))
    file.write_text(s.replace(old, new))


def append(file, text):
    with file.open('a') as f:
        f.write('\n' + text + '\n')


for name in ('study.rs', 'measure.rs'):
    shutil.copyfile(here / name, m / name)
append(m/'mod.rs', 'pub(crate) mod study;')
edit(m/'mod.rs', '    Ok(selected.output)', '    study::done(&selected.output);\n    Ok(selected.output)')

# Keep actual labels, patches, spans, processor state and relocation checks.
e = c/'emitter.rs'
edit(e, 'pub struct Emitter {', 'pub struct Emitter {\n    pub(super) count: Option<usize>,')
edit(e, '        self.bytes.len()\n', '        self.count.unwrap_or(self.bytes.len())\n')
for stmt,inc in [('self.bytes.push(byte);','1'),('self.bytes.extend(value.to_le_bytes());','2'),
                 ('self.bytes\n            .extend(std::iter::repeat_n(0, usize::from(count)));','usize::from(count)')]:
    edit(e, stmt, 'if let Some(n)=&mut self.count { *n+='+inc+'; return; }\n        '+stmt)
s=e.read_text().replace('end > self.bytes.len()', 'end > self.position()')
s=re.sub(r'(?m)^(\s*)(self\.bytes\[patch\.offset.*?;)$', r'\1if self.count.is_none(){\2}', s)
e.write_text(s)
t=c/'tracked_emitter.rs'
edit(t,'pub(crate) struct TrackedEmitter {','#[derive(Clone)]\npub(crate) struct TrackedEmitter {')
edit(t,'        self.emitter.finish_with_relocations()', '''        use crate::mir6502::study::*;
        let start=now();
        let result=self.emitter.finish_with_relocations();
        stop(FINISH,start);
        add(FINISHES,1);
        result''')
append(t,'impl TrackedEmitter {pub(crate) fn seek_count(&mut self, pos:usize){self.emitter.count=Some(pos);}}')
out=c/'output.rs'
edit(out,'pub fn format_load_file(output: &CodegenOutput) -> Vec<u8> {','''pub(crate) fn measured_length(len:usize)->usize {len+12}
pub fn format_load_file(output: &CodegenOutput) -> Vec<u8> {
    use crate::mir6502::study::*;
    let started=now();''')
edit(out, '    load.extend(output.run_address.to_le_bytes());','''    load.extend(output.run_address.to_le_bytes());
    stop(PACK,started);
    add(PACKS,1);
    assert_eq!(measured_length(output.bytes.len()), load.len());''')
append(dest/'src/codegen.rs','pub(crate) use output::measured_length;')

p=m/'pre_emission.rs'
edit(p,'    verified: Cell<bool>,','''    verified: Cell<bool>,
    pub(super) owner:usize,
    pub(super) snapshot:std::cell::RefCell<Option<super::emit::Snapshot>>,''')
edit(p,'            verified: Cell::new(false),','''            verified: Cell::new(false),
            owner:super::study::owner(),
            snapshot:Default::default(),''')
edit(p,'        let output = super::codegen_output(','''        if super::study::mode()>=super::study::Mode::Plain {
            let len=emitter.position();
            emitter.finish_with_relocations().ok()?;
            return Some(crate::codegen::measured_length(len));
        }
        let output = super::codegen_output(''')
v=m/'verify.rs'
edit(v,'    let mut verifier = MirVerifier {','''    use super::study;
    let start=study::now();
    let result=(|| {
    let mut verifier = MirVerifier {''')
edit(v,'        Err(verifier.diagnostics)\n    }','''        Err(verifier.diagnostics)
    }
    })();
    study::stop(study::VERIFY,start);
    study::event(||serde_json::json!(["verify",format!("{phase:?}"),bindings_ready,origin,result.is_ok(),study::totals()]));
    result''')
cost=m/'materialize/address_values.rs'
edit(cost,'        let image = emitter.finish_with_relocations().ok()?;', '''
        let len=emitter.position();
        emitter.finish_with_relocations().ok()?;''')
edit(cost,'            bytes: image.bytes.len(),','            bytes: len,')
clean=m/'late_cleanup/mod.rs'
edit(clean,'    let emission = emitter.finish_with_relocations().map_err(|errors| {','''    let len=emitter.position();
    let emission = emitter.finish_with_relocations().map_err(|errors| {''')
edit(clean,'        image_bytes: crate::codegen::format_load_file(&output).len(),','''        image_bytes: if super::study::mode()>=super::study::Mode::Count {
            crate::codegen::measured_length(len)
        } else {crate::codegen::format_load_file(&output).len()},''')
late=m/'late_cleanup/preservation.rs'
edit(late,'    pub fn new(enabled: bool) -> Self {','''    pub fn new(enabled: bool) -> Self {
        crate::mir6502::study::event(||serde_json::json!(["reset",crate::mir6502::study::totals()]));''')
edit(late,'        if !self.enabled {\n            return select(before);','''        use crate::mir6502::study;
        study::enter(&format!("{family:?}"));
        let start=study::now();
        let select=|p| {let r=select(p);study::leave(start,r.is_ok());r};
        if !self.enabled {
            return select(before);''')

em=m/'emit.rs'
for name in ('MirObjectLayout','MirRoutineStorageLayout','MirLayoutPlan','MirEmissionSummary'):
    prefix='pub(super) ' if name=='MirEmissionSummary' else ''
    edit(em,'#[derive(Debug, Default, Clone)]\n'+prefix+'struct '+name+' {',
         '#[derive(Debug, Default, Clone, PartialEq, Eq)]\n'+prefix+'struct '+name+' {')
for name in ('MirMachineSymbol','MirStorageItem'):
    edit(em,'#[derive(Debug, Clone)]\nenum '+name+' {',
         '#[derive(Debug, Clone, PartialEq, Eq)]\nenum '+name+' {')
edit(em,'pub(super) fn emit_input(','''include!("measure.rs");
fn run_input(''')
edit(em,'''    trace: &crate::mir6502::trace::Trace,
) -> Result<MirEmissionSummary, Vec<MirDiagnostic>> {
    let mir = input.program();''','''    trace: &crate::mir6502::trace::Trace,
    hit:bool, keep:bool, observed:&mut Option<Snapshot>
) -> Result<MirEmissionSummary, Vec<MirDiagnostic>> {
    let mir = input.program();''')
edit(em,'        input.verify()?;', '''        input.verify()?;
        if hit {return Ok(restore(input.snapshot.borrow().as_ref().unwrap(),mir,origin,physical_memory,references,emitter,trace));}
        let layout_start=study::now();''')
edit(em,'        for _ in 0..16 {','''        for _ in 0..16 {
            study::add(study::ITER,1);''')
edit(em,'        let mut ctx = MirEmitContext::with_layout(mir, origin, layout, branch_plan);\n        if trace.final_artifact()', '''        study::stop(study::LAYOUT,layout_start);
        let mut ctx = MirEmitContext::with_layout(mir, origin, layout, branch_plan);
        if trace.final_artifact()''')
s=em.read_text()
start=s.index('        if physical_memory {')
end=s.index('        ctx.diagnostics.append(&mut layout_diagnostics);',start)
fill=s[s.index('\n',start):end].rstrip()[:-1]
s=s[:start]+'''        if physical_memory {
            let start=study::now();
            fill_map(&mut ctx,mir,origin,references,trace);
            study::stop(study::MAP,start);
        }
        let start=study::now();
'''+s[end:]
em.write_text(s)
append(em,'''fn fill_map(ctx:&mut MirEmitContext<'_>,mir:&MirProgram,origin:u16,references:&[&MirProgram],trace:&crate::mir6502::trace::Trace){
    let _=origin;
'''+fill+'}')
edit(em,'        if ctx.diagnostics.is_empty() {\n            Ok(ctx.summary)', '''        study::stop(study::WRITE,start);
        study::add(study::VISITS,mir.routines.len() as u64);
        if ctx.diagnostics.is_empty() {
            if keep{
                let mut summary=ctx.summary.clone();
                summary.physical_memory=Default::default();
                summary.storage_layout=None;
                *observed=Some(Snapshot{layout:ctx.layout,branches:ctx.branch_plan,ranges:ctx.machine_ranges,emitter:emitter.clone(),summary});
            }
            Ok(ctx.summary)''')
edit(em,"struct MirEmitContext<'a> {","struct MirEmitContext<'a> {\n    machine_ranges: MachineRanges,")
edit(em,'            measurements: MirEmissionMeasurements::default(),','''            measurements: MirEmissionMeasurements::default(),
            machine_ranges:vec![],''')
edit(em,'            if ctx.summary.storage_layout.is_some() {','''            ctx.machine_ranges.push((routine,*id,address..end));
            if ctx.summary.storage_layout.is_some() {''')
edit(em,'    let mut branch_plan = MirBranchRelaxationPlan::default();\n    let branch_count', '''    TAPE.with_borrow_mut(|v|*v=None);
    let mut branch_plan = MirBranchRelaxationPlan::default();
    let branch_count''')
edit(em,'''    let mut emitter = TrackedEmitter::with_origin(origin);
    emit_storage(&mut ctx, &mut emitter);''','''    let mut emitter = TrackedEmitter::with_origin(origin);
    study::add(study::PROBES,1);
    if study::mode()>=Mode::Count {emitter.seek_count(0);}
    if study::mode()==Mode::Record && let Some(n)=TAPE.with_borrow(|v|v.as_ref().map(|tape|replay(tape,&mut ctx,&mut emitter))) {
        study::add(study::REPLAYS,1);
        return (n as u16,ctx.measurements,ctx.diagnostics);
    }
    study::add(study::VISITS,mir.routines.len() as u64);
    emit_storage(&mut ctx, &mut emitter);''')
edit(em,'    (emitter.position() as u16, ctx.measurements, ctx.diagnostics)','''    if study::mode()==Mode::Record && ctx.diagnostics.is_empty() && ctx.branch_plan.direct_targets.is_empty(){
        let ends=ctx.summary.block_ranges.iter().map(|(r,b,range)|((*r,*b),range.end)).collect();
        TAPE.with_borrow_mut(|v|*v=Some(Tape{positions:ctx.measurements.clone(),ends,size:emitter.position()}));
    }
    (emitter.position() as u16, ctx.measurements, ctx.diagnostics)''')
edit(em,'#[derive(Debug, Default)]\nstruct MirEmissionMeasurements', '#[derive(Debug, Default, Clone)]\nstruct MirEmissionMeasurements')
