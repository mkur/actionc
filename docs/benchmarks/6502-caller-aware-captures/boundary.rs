// Audit only. Append to the VM branching_tail_calls test in a disposable tree.
#[test]
#[ignore = "requires the caller capture variants"]
fn audit_caller_boundary() {
    let dir = std::path::PathBuf::from(std::env::var_os("CAPTURE_VARIANTS").unwrap());
    for (rt, runtime) in [
        ("cart", Runtime::ActionCart),
        ("standalone", Runtime::Standalone),
    ] {
        for demo in ["Sort", "Sort2"] {
            for variant in ["base", "y4", "x6", "both", "y6"] {
                let base = dir.join(variant).join(format!("{demo}-{rt}"));
                let labels = std::fs::read_to_string(base.with_extension("lab")).unwrap();
                let addr = |name: &str| {
                    let line = labels
                        .lines()
                        .find(|line| line.split_whitespace().last() == Some(name))
                        .unwrap();
                    u16::from_str_radix(line.split_whitespace().nth(1).unwrap(), 16).unwrap()
                };
                let (mut vm, profile) = support::vm_for(runtime);
                if runtime == Runtime::Standalone {
                    vm.load_bundled_altirra_os().unwrap();
                }
                vm.load_atari_object_for_execution(
                    profile,
                    &std::fs::read(base.with_extension("xex")).unwrap(),
                )
                .unwrap();
                // The selected SCompare in both images clears $A1 before reading either string.
                let start = if rt == "cart" {
                    0xa864
                } else {
                    addr("PROC_RESIDENT_SCOMPARE")
                };
                let bytes: Vec<_> = (0..12).map(|i| vm.bus_mut().read(start + i)).collect();
                assert_eq!(
                    bytes,
                    [
                        0x85, 0xa4, 0x86, 0xa5, 0x84, 0xa2, 0xa0, 0, 0x84, 0xa0, 0x84, 0xa1
                    ]
                );
                for (kind, array, prefix, width) in [
                    (0, "GLOBAL_BARRAY", "B", 1),
                    (1, "GLOBAL_CARRAY", "C", 2),
                    (2, "GLOBAL_IARRAY", "I", 2),
                ] {
                    for descending in [false, true] {
                        let leaf = format!(
                            "PROC_{prefix}{}",
                            if descending { "DESCEND" } else { "ASCEND" }
                        );
                        for via in [false, true] {
                            let ram = vm.bus_mut().ram_mut();
                            ram.map(addr(array), &DATA.to_le_bytes()).unwrap();
                            // i=$100, j=1. A stale j=0 compares equal even in descending order.
                            let (left, right) = if descending { (2u16, 1u16) } else { (1, 2) };
                            for (i, key) in [(0, left), (1, right), (256, left)] {
                                ram.map(DATA + i * width, &key.to_le_bytes()[..width as usize])
                                    .unwrap();
                            }
                            ram.write(addr("GLOBAL_SORTKIND"), kind);
                            ram.write(addr("GLOBAL_SORTDESCENDING"), u8::from(descending));
                            ram.write(0xa1, 0x5a);
                            ram.write(0xa2, 0);
                            let target = addr(if via { "PROC_COMPARE" } else { &leaf });
                            vm = machine::call(vm, &mut NoHooks, target, &[0, 1, 1, 0]);
                            let result = machine::bytes(&vm, 0xa0, 3);
                            let bad = variant == "y6" && kind == 2 && !via;
                            let save_x = !matches!(variant, "x6" | "both");
                            let save_y = via
                                || variant != "y6"
                                    && (kind == 2 || !matches!(variant, "y4" | "both"));
                            assert_eq!(
                                result,
                                [
                                    u8::from(!bad),
                                    if save_x { 1 } else { 0x5a },
                                    u8::from(save_y)
                                ],
                                "{demo} {rt} {variant} {leaf} via={via}"
                            );
                        }
                    }
                }
            }
        }
    }
}
