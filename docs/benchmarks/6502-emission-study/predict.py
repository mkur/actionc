"""Install the separate prediction experiment, in addition to the probe."""
from instrument import append, edit, here, m, late, em, shutil

shutil.copyfile(here/'predict.rs',m/'predict.rs')
append(m/'mod.rs','mod predict;')
edit(m/'mod.rs','    preservation.begin(&baseline);','''    predict::pre(&baseline,origin);
    preservation.begin(&baseline);''')
edit(m/'mod.rs','    let costs = emit::routine_costs(&mir, &summary);','''    predict::post(&mir);
    let costs = emit::routine_costs(&mir, &summary);''')
edit(late,'        study::enter(&format!("{family:?}"));','''        super::super::predict::start(&before);
        study::enter(&format!("{family:?}"));''')
edit(late,'study::leave(start,r.is_ok());r','''study::leave(start,r.is_ok());
            super::super::predict::end(r.as_ref().ok()); r''')
edit(m/'measure.rs','    let mode = study::mode();','''    super::predict::proposal(input.program(),input.origin());
    let mode = study::mode();''')
p=m/'parameter_homes.rs'
edit(p,'    let input = Arc::new(proposal);','''    super::predict::parent(&selected.executable.program,stage);
    let input = Arc::new(proposal);''')
edit(p,'    child.event(match stage {','''    if super::predict::enabled() {
        super::study::event(||serde_json::json!(["placement",stage,accepted,
            crate::codegen::format_load_file(&baseline.output).len(),
            trial.as_ref().ok().map(|p| crate::codegen::format_load_file(&p.output).len())]));
    }
    child.event(match stage {''')
append(em,'include!("local.rs");')
shutil.copyfile(here/'local.rs',m/'local.rs')
