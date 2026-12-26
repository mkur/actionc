"""Install a TN-only counterfactual and fact logging in an isolated 0338ccab archive."""
from pathlib import Path


def insert(file, marker, value):
    path = Path("src/mir6502") / file
    def edit(source):
        body = source.replace("\r\n", "\n")
        assert body.count(marker) == 1
        return body.replace(marker, value + marker)

    body = path.read_bytes().decode().replace("\r\n", "\n")
    modified = edit(body)
    assert modified == edit(body.replace("\n", "\r\n"))
    path.write_text(modified)


insert("analysis/record_bases/retention.rs", "    fn at(\n", r"""
    pub(in crate::mir6502) fn audit_state(
        &self, r: &MirRoutine, site: MirSite, memory: &MirPhysicalMemory, calls: &CallWrites
    ) -> String {
        let Some(s) = self.at(r,site,memory,calls) else {return "unavailable".into()};
        format!("pair={:?},{:?} cells={:?} retired={:?}",s.pairs.get(&0xac),s.pairs.get(&0xad),s.cells,s.private_cells)
    }
""")

insert("materialize/pointer_retention.rs", "        if cfg {\n            let carried = cfg::rotated::select_with_reads(", r"""
        if cfg && !promote && std::env::var("AUDIT_PROC").is_ok_and(|name|name==r.name) {
            let mode = std::env::var("AUDIT_MOVE").unwrap_or_default();
            if std::env::var_os("AUDIT_TRACE").is_some() {
                eprintln!("audit {} bounded={bounded_calls} native={native_copy}",r.name);
                let facts = retention::ResidentFacts::analyze(r, map, &calls).unwrap();
                for b in &r.blocks {
                    for (i,op) in b.ops.iter().enumerate() {
                        let MirOp::Call {target,..} = op else {continue};
                        let summary = known.for_target(target);
                        let pair = summary.map(|s|s.preserves_fixed_pair(MirFixedZpSlot(0xac),known.fixed_storage()));
                        eprintln!("site {:?}/{i} {target:?} reviewed={} pair={pair:?} writes={:?} physical={:?}",
                            b.id, summary.is_some_and(|s|s.reviewed_facts().is_some()),
                            summary.map(|s|s.writes()),calls.for_call(op,r.id,map));
                        for j in i.saturating_sub(15)..(i+8).min(b.ops.len()) {
                            let site = MirSite::Op {block:b.id,op_index:j};
                            let mem = match &b.ops[j] {
                                MirOp::Load { src:MirAddr::Direct(m),.. }
                                | MirOp::Store { dst:MirAddr::Direct(m),.. } =>
                                    Some((map.address(r.id,m),map.ordinary(r.id,m))),
                                _ => None,
                            };
                            let redundant = facts.redundant_setup(r,
                                crate::mir6502::analysis::sites::MirRoutineGeneration::initial(),
                                site,map,&calls).is_some();
                            eprintln!("  {j} {mem:?} redundant={redundant} {} :: {:.150}",
                                facts.audit_state(r,site,map,&calls),format!("{:?}",b.ops[j]));
                        }
                    }
                }
            }
            // This measures two inspected source assignments only. No compiler
            // legality claim. Leave the existing post-home selector in control.
            if r.name == "FormatDirectoryRow" && matches!(mode.as_str(),"reload"|"both") {
                let b = r.blocks.iter_mut().find(|b| b.id.0==10).unwrap();
                let mut count=0;
                for i in (0..b.ops.len()).rev() {
                    if !matches!(b.ops[i],MirOp::Call{..}) {continue}
                    if !matches!(b.ops.get(i+1), Some(MirOp::Load{src:MirAddr::Direct(MirMem::Spill{id,..}),..}) if id.0==52) {continue}
                    let k = b.ops[..i].iter().rposition(|op| matches!(op,MirOp::Store {
                        dst:MirAddr::Direct(MirMem::Spill{id,..}),..} if id.0==52)).unwrap()-1;
                    for lane in 0..2 {
                        assert!(matches!(b.ops[k+2*lane],MirOp::Load{src:MirAddr::Direct(MirMem::Global{offset,..}),..} if offset as usize==lane));
                        assert!(matches!(b.ops[k+2*lane+1],MirOp::Store{dst:MirAddr::Direct(MirMem::Spill{id,..}),..} if id.0 as usize==52+lane));
                        assert!(matches!(b.ops[i+1+2*lane],MirOp::Load{src:MirAddr::Direct(MirMem::Spill{id,..}),..} if id.0 as usize==52+lane));
                        assert!(matches!(b.ops[i+2+2*lane],MirOp::Store{dst:MirAddr::Direct(MirMem::FixedZeroPage(slot)),..} if slot.0 as usize==0xac+lane));
                    }
                    b.ops.drain(i+1..i+5);
                    if mode=="both" {b.ops.drain(k..k+4);}
                    count+=1;
                }
                if count>0 {
                    assert_eq!(count,2);
                    eprintln!("counterfactual {mode} at {count} sites");
                    affected.insert(r.id);
                    stats.record(r.id,"pointer-retention-audit");
                }
            }
        }
""")

# A second experiment changes a single fact invalidation. Do not assign any
# value to this operand. Keep the original read, effects and register kills.
insert("analysis/record_bases.rs", "                && !memory.ordinary(routine, &range.base)\n                && !(range.bytes == 1 && memory.retired_home(routine, &range.base).is_some())", r"""
                && !(range.bytes == 1
                    && matches!(op, MirOp::Binary {
                        width: MirWidth::Byte, dst: MirDef::Reg(MirReg::A),
                        left: MirValue::Def(MirDef::Reg(MirReg::A)),
                        right: MirValue::PointerCell(m @ MirMem::Global {..}), ..
                    } if m == &range.base)
                    && memory.address(routine, &range.base).is_some_and(|a| a < 256)
                    && std::env::var_os("AUDIT_READ").is_some())
""")
