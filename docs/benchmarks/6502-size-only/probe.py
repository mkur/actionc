"""Install measurement hooks and narrowly scoped gate overrides in the disposable tree."""

import sys
from pathlib import Path

root = Path("src/mir6502")
if not __debug__ or Path.cwd() != Path(sys.argv[1]).resolve() / "tree" or Path(".git").exists():
    raise RuntimeError("Run from the disposable archive with assertions enabled")


def edit(file, old, new):
    p = root / (file + ".rs")
    before = p.read_text().replace("\r\n", "\n")
    assert before.count(old) == 1, (p, old)
    p.write_text(before.replace(old, new))


mode = 'std::env::var("SIZE_AUDIT").unwrap().as_str()'
edit(
    "late_cleanup/byte",
    "let comparisons = config.optimization_goal == crate::compiler::OptimizationGoal::Size;",
    f"""let comparisons = match {mode} {{
        "no-compare" | "plain" => false, "compare" | "same-page" | "second" => true,
        _ => config.optimization_goal == crate::compiler::OptimizationGoal::Size,
    }};""",
)
edit(
    "outline",
    "&& config.enable_address_outlining",
    f'&& config.enable_address_outlining && !matches!({mode}, "no-outline" | "plain")',
)
edit(
    "outline",
    "return (image, Some(selection));",
    r"""
    for b in &selection.plan.bodies {
        eprintln!("audit outline {:?} {} {}",b.recipe.kind,b.sites,b.saving);
    }
    for g in &selection.plan.extra.groups {
        let kind = match g.sequence.end {
            sharing::End::Return(_) => "Return", sharing::End::Jump(..) => "Jump",
            sharing::End::Leaf => "Leaf", sharing::End::Call(_) => "Call",
        };
        eprintln!("audit outline {} {} {}",kind,g.count,g.saving);
    }
    return (image, Some(selection));""",
)

edit(
    "branch_sharing",
    "config.enable_peepholes && config.optimization_goal == OptimizationGoal::Size",
    f'config.enable_peepholes && (matches!({mode},"same-page"|"second") || (config.optimization_goal == OptimizationGoal::Size && {mode}!="plain"))',
)
edit(
    "branch_sharing",
    "inventory.select_traced(trace)",
    "inventory.select_traced(trace, control.output.origin as usize)",
)
edit(
    "branch_sharing",
    "fn select_traced(mut self, trace: &Trace) -> Option<Plan> {",
    """fn select_traced(mut self, trace: &Trace, origin: usize) -> Option<Plan> {
        let mode = std::env::var("SIZE_AUDIT").unwrap();
        match mode.as_str() {
            "same-page"|"no-share" => self.sources.clear(),
            "no-carry" => self.carries.clear(),
            "second" => {self.carries.clear(); self.sources.retain(|s|s.form==Form::Second);}
            _ => {}
        }
     """,
)
edit(
    "branch_sharing",
    "self.select_traced(&Trace::disabled())",
    "self.select_traced(&Trace::disabled(), 0)",
)
edit(
    "branch_sharing",
    "cuts.shortened.push(j.pc.checked_add(2)?);",
    r"""
    if mode=="same-page" && (origin+cuts.project(j.pc)?+2)/256 != (origin+cuts.project(j.dest)?)/256 {
        continue;
    }
    cuts.shortened.push(j.pc.checked_add(2)?);""",
)
edit(
    "branch_sharing",
    "impl Plan {",
    r"""
impl Plan {
    pub(super) fn audit(&self, image: &Executable) {
        let l=image.layout.as_ref().unwrap();
        let base=image.output.origin as usize;
        let mut count=0;
        for ((r,b,_),term) in l.blocks.iter().zip(&l.terminators) {
            let (kind,old,old_to)=if let Some(s)=self.bindings.get(&(*r,*b)) {
                (format!("{:?}",s.source.form),s.source.pc,s.source.pc+5)
            } else if let Some(c)=self.carries.get(&(*r,*b)) {
                ("Carry".to_string(),c.jump.pc,c.jump.dest)
            } else {continue};
            let pc=term.unwrap();
            let op=image.output.bytes[pc];
            assert_eq!(op&31,16);
            let dest=(base+pc+2).checked_add_signed(image.output.bytes[pc+1] as i8 as isize).unwrap();
            let name=&image.program.routines.iter().find(|x|x.id==*r).unwrap().name;
            eprintln!("audit branch {} {} {} {} {} {} {}",kind, name,b.0,base+old,base+old_to,base+pc,dest);
            count+=1;
        }
        assert_eq!(count,self.bindings.len()+self.carries.len());
    }
""",
)
edit(
    "mod",
    "row_address::inventory(&selected.program, trace);",
    r"""
    if let Some(s)=branches.as_ref() {s.plan.audit(&selected);}
    row_address::inventory(&selected.program, trace);""",
)
edit(
    "mod",
    "let (selected, outline) = outline::select(selected, nir, config, runtime, trace);",
    r"""
    eprintln!("audit early {}",selected.output.bytes.len());
    let (selected, outline) = outline::select(selected, nir, config, runtime, trace);
    eprintln!("audit middle {}",selected.output.bytes.len());""",
)
edit(
    "mod",
    "if config.enable_register_value_reuse {\n        trace.selected_register_reuse(&selected.program);",
    r"""
    eprintln!("audit late {}",selected.output.bytes.len());
    if config.enable_register_value_reuse {
        trace.selected_register_reuse(&selected.program);""",
)
edit(
    "loop_layout",
    "result.unwrap_or(control)",
    r"""
    if result.is_ok() {
        for c in &changes { eprintln!("audit rotation {} {}",c.plan.routine.0,c.plan.header.0); }
    }
    result.unwrap_or(control)""",
)
edit(
    "materialize/inlining",
    "change.decide(goal, cost, matches!(cost, Timing::Faster(_)), true)",
    f'change.decide(goal, cost, matches!(cost, Timing::Faster(_)), {mode}!="strict-inline")',
)
edit(
    "materialize/inlining",
    'stats.record_many(caller_id, "leaf-inline-applied", expansion.sites);',
    r"""
    eprintln!("audit inline {} {} {} {:?} {}",caller_id.0,callee_id.0,expansion.sites,decision.1.unwrap(),price(&image).0.bytes);
    stats.record_many(caller_id, "leaf-inline-applied", expansion.sites);""",
)
