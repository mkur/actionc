// Append only to the disposable branching_tail_calls VM test. Specialized
// images need the public entry checks without calls to removed word arms.
#[test]
#[ignore = "requires measured images"]
fn audit_sort_entries() {
    let dir = std::path::PathBuf::from(std::env::var_os("ACTIONC_PLACEMENT_IMAGES").unwrap());
    for (runtime, name) in [
        (Runtime::ActionCart, "cart"),
        (Runtime::Standalone, "standalone"),
    ] {
        for demo in ["Sort", "Sort2"] {
            let base = dir.join(format!("{demo}-{name}"));
            let (mut vm, profile) = support::vm_for(runtime);
            if runtime == Runtime::Standalone {
                vm.load_bundled_altirra_os().unwrap();
            }
            vm.load_atari_object_for_execution(
                profile,
                &std::fs::read(base.with_extension("xex")).unwrap(),
            )
            .unwrap();
            let entry = std::fs::read_to_string(base.with_extension("entry"))
                .unwrap()
                .parse()
                .unwrap();
            sort_boundaries(vm, entry, demo == "Sort2");
        }
    }
}
