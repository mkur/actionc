use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
use actionc_vm::{RunRequest, StopReason, VmRunner};

#[allow(dead_code)]
#[path = "support/fixed_point.rs"]
mod support;
#[allow(dead_code)]
#[path = "support/tn_symbols.rs"]
mod symbols;

#[atari_test::case]
fn for_limits_are_captured_once_per_entry() {
    let source = support::Source::new(include_str!("../../../fixtures/runtime/for_limits.act"));
    let expected = &[
        ("plain", 4),
        ("product", 7),
        ("sum", 5),
        ("nested", 6),
        ("descending", 4),
        ("reads", 3),
        ("calls", 2),
        ("seen", 7),
        ("visits", 3),
        ("up", 3),
        ("down", 3),
    ];
    check_limits(&source, expected, &[], &[]);
}

#[atari_test::case]
fn byte_limit_storage_and_overflow_are_independent() {
    let source = support::Source::new(include_str!(
        "../../../fixtures/runtime/for_byte_limits.act"
    ));
    check_limits(
        &source,
        &[
            ("lastBounded", 255),
            ("lastFull", 255),
            ("lastChanged", 4),
            ("lastObserved", 255),
            ("saved", 0),
        ],
        &[
            ("bounded", 255),
            ("full", 256),
            ("changed", 4),
            ("observed", 256),
        ],
        &["BoundedLoop", "FullLoop"],
    );
}

#[atari_test::case]
fn positive_and_wrapping_byte_counts() {
    let source = support::Source::new(include_str!(
        "../../../fixtures/runtime/for_byte_counts.act"
    ));
    check_limits(
        &source,
        &[("last", 255), ("finalCount", 0)],
        &[("total", 11), ("visits", 255), ("zeroVisits", 256)],
        &["Sum"],
    );
}

fn check_limits(
    source: &support::Source,
    expected: &[(&str, u8)],
    counts: &[(&str, u16)],
    stable_limits: &[&str],
) {
    for (mode, runtime) in support::lanes() {
        let case = format!("{mode:?}/{runtime:?}");
        let output = compile_file(
            &source.0,
            &CompileOptions::for_mode(mode).with_runtime(runtime),
        )
        .unwrap_or_else(|e| panic!("{case}: {e}"));
        let (mut vm, profile) = support::vm_for(runtime);
        vm.load_atari_object_for_execution(profile, output.object_bytes())
            .unwrap();
        let [lo, hi] = output.run_address().to_le_bytes();
        vm.bus_mut()
            .ram_mut()
            .map(0x600, &[0x20, lo, hi, 0xEA])
            .unwrap();
        let listing = output.source_listing();
        if mode == CompileMode::Mir6502 && runtime == Runtime::Standalone {
            // These small loops have no other values requiring a spill. Check
            // final storage without pinning a specific address or temp number.
            for name in stable_limits {
                let param = format!("param_{name}_n");
                let spill = format!("spill_{name}_");
                assert!(
                    listing.lines().any(|line| line.starts_with(&param)),
                    "{name}"
                );
                assert!(
                    !listing.lines().any(|line| line.starts_with(&spill)),
                    "{name}"
                );
            }
        }
        vm.bus_mut()
            .add_watchpoint(symbols::global_address(&listing, "port"));
        vm.bus_mut().clear_events();
        vm.set_pc(0x600);
        let run = VmRunner::new(vm).run(RunRequest {
            max_steps: 100_000,
            stop_after_pc: Some(0x603),
            ..Default::default()
        });
        assert_eq!(
            run.stop_reason(),
            StopReason::PcReached { pc: 0x603 },
            "{case}"
        );
        let reads = run
            .vm
            .bus()
            .events()
            .iter()
            .filter(|e| e.access == actionc_vm::BusAccess::Read)
            .count();
        assert_eq!(reads, 1, "{case} volatile limit reads");
        for &(name, value) in counts {
            let address = symbols::global_address(&listing, name);
            assert_eq!(run.memory().read_word(address), value, "{case} {name}");
        }
        for &(name, value) in expected {
            let address = symbols::global_address(&listing, name);
            assert_eq!(run.memory().read(address), value, "{case} {name}");
        }
    }
}
