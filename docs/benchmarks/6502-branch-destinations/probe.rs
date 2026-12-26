// Record the selected artifact after outlining and loop layout, without changing selection.
fn audit_branches(image: &preparation::Executable) {
    use serde_json::json;
    use ir::{MirCond, MirTerminator};
    let Some(path) = std::env::var_os("BRANCH_INVENTORY") else { return };
    let layout = image.layout.as_ref().unwrap();
    let mut blocks = Vec::new();
    for ((id, bid, span), term) in layout.blocks.iter().zip(&layout.terminators) {
        let r = image.program.routines.iter().find(|r| r.id == *id).unwrap();
        let b = r.blocks.iter().find(|b| b.id == *bid).unwrap();
        let (kind, targets) = match &b.terminator {
            MirTerminator::Branch { cond, then_edge: a, else_edge: b } => {
                let kind = if matches!(cond, MirCond::AnyFlagTest(_)) { "any" } else { "branch" };
                assert!(a.args.is_empty() && b.args.is_empty());
                (kind, vec![a.target.0, b.target.0])
            }
            MirTerminator::Jump(edge) => {
                assert!(edge.args.is_empty());
                ("jump", vec![edge.target.0])
            }
            _ => ("other", vec![]),
        };
        blocks.push(json!({
            "r":id.0,"name":r.name,"block":bid.0,"start":span.start,"end":span.end,
            "term":term,"kind":kind,"targets":targets,"asm":r.frame.contains_source_asm
        }));
    }
    let fixups: Vec<_> = image.output.relocations.iter().map(|f|
        json!([f.value_offset, f.kind.width(), f.target_offset, f.addend, format!("{:?}", f.kind)])
    ).collect();
    std::fs::write(path, json!({"origin":image.output.origin, "blocks":blocks,
        "fixups":fixups, "bytes":image.output.bytes}).to_string()).unwrap();
}
