// Read-only observation of the size selector input in an archived checkout.
fn audit_words(image: &Executable, nir: &crate::nir::NirProgram) {
    let clear = super::parameter_homes::unobserved_stack_page(&image.program, &image.memory);
    for r in &image.program.routines {
        let owner = stack::Owner::new(r, nir, image);
        for b in &r.blocks {
            for (i, op) in b.ops.iter().enumerate() {
                let MirOp::MaterializeIndexedAddress {
                    consumer: c @ MirAddressConsumer::ScaledIndirectIndexedY(_),
                    base, scale: 2, ..
                } = op else { continue };
                let key = (r.id, b.id, i);
                let ops = &b.ops[i + 1..];
                let high = matches!(ops, [
                    MirOp::LoadIndirect { consumer: first, dst: MirDef::Reg(MirReg::A), offset: 1 },
                    MirOp::Move { dst: MirDef::Reg(MirReg::X),
                        src: MirValue::Def(MirDef::Reg(MirReg::A)), width: MirWidth::Byte },
                    MirOp::LoadIndirect { consumer: last, dst: MirDef::Reg(MirReg::A), offset: 0 },
                    ..
                ] if first == c && last == c);
                let low = matches!(ops.first(), Some(MirOp::LoadIndirect {
                    consumer, dst: MirDef::Reg(MirReg::A), offset: 0
                }) if consumer == c);
                let recipe = Recipe::at(&b.ops, i);
                let span = image.layout.as_ref().and_then(|l| l.outline_sites.get(&key));
                let state = (|| {
                    let Some(recipe) = &recipe else { return "other-base" };
                    if !closed(image) { return "open" }
                    if !clear { return "stack-page" }
                    let Some(owner) = &owner else { return "owner" };
                    let Some(call) = owner.witness(MirSite::Op {block: b.id, op_index: i})
                        else { return "no-call" };
                    let Some(extent) = span else { return "no-span" };
                    if !call.linked(image, key, &mut stack::Fallthrough::default(), &BTreeSet::new()) {
                        return "path";
                    }
                    if !extent.replaced.as_ref().is_some_and(|s| recipe.matches(image, r.id, s.start)) {
                        return "encoding";
                    }
                    match call.kind { stack::Kind::Prior => "prior", stack::Kind::Later => "later" }
                })();
                eprintln!("WORD {}", serde_json::json!({
                    "routine":r.name, "block":b.id.0, "op":i, "state":state,
                    "global":recipe.as_ref().map(|p| p.id.0), "pair":recipe.as_ref().map(|p| p.pair),
                    "base":format!("{base:?}"), "high":high, "low":low,
                    "next":format!("{:?}", &ops[..ops.len().min(4)]),
                    "bytes":span.map(|s| &image.output.bytes[s.full.end..(s.full.end+12).min(image.output.bytes.len())])
                }));
            }
        }
    }
}
