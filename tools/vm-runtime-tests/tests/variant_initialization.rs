use actionc::{
    codegen::{self, CodegenOutput},
    compiler::Runtime,
    nir,
    semantic::{self, ir::*},
};
use actionc_vm::{BusAccess, CompilerVm, ExecutionProfile};

fn constructor_capture(body: &[SemStmt]) -> Option<String> {
    let mut capture = None;
    for stmt in body {
        match stmt {
            SemStmt::LexicalBlock { body, .. } => {
                capture = constructor_capture(body).or(capture);
            }
            SemStmt::Assign { target, .. } => {
                if let SemLValueKind::Field { base, field } = &target.kind
                    && field.name == "__variant_tag"
                    && let SemLValueKind::Symbol(symbol) = &base.kind
                {
                    // Nested constructors finish first; the last tag write
                    // identifies the outer constructor capture.
                    capture = Some(symbol.name.clone());
                }
            }
            _ => {}
        }
    }
    capture
}

// Packed Atari test values have a contiguous active prefix. A named object
// is constructed tag-last. None denotes a forwarded, full-image copy.
fn execute(
    output: &CodegenOutput,
    capture: Option<&str>,
    expected: &[u8],
    size: usize,
    lane: &str,
) {
    let destination = output
        .map
        .storage_symbols
        .iter()
        .find(|s| s.name.eq_ignore_ascii_case("current"))
        .unwrap();
    let slot = if let Some(name) = capture {
        output
            .map
            .storage_symbols
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(name))
            .unwrap_or_else(|| panic!("{lane}: missing private capture {name}"))
    } else {
        destination
    };
    assert_eq!(usize::from(slot.size), size);
    assert_eq!(slot.size, destination.size);
    let mut vm = CompilerVm::default();
    vm.load_atari_object_for_execution(
        if output.map.runtime == Runtime::ActionCart {
            ExecutionProfile::CartridgeObject
        } else {
            ExecutionProfile::StandaloneObject
        },
        &codegen::format_load_file(output),
    )
    .unwrap();
    // Poison the private temporary as well as the destination, without
    // changing declarations or relying on their load-time zero images.
    for address in slot.address..slot.address + slot.size {
        vm.bus_mut().ram_mut().write(address, 0xCC);
        vm.bus_mut().add_watchpoint(address);
    }
    for address in destination.address..destination.address + destination.size {
        vm.bus_mut().ram_mut().write(address, 0xDD);
    }
    vm.bus_mut().ram_mut().write(0x600, 0);
    vm.bus_mut().clear_events();
    for step in 0..300_000 {
        vm.step_cpu().unwrap();
        if vm.bus().ram().read(0x600) == 0xA5 {
            break;
        }
        assert!(step < 299_999, "{lane}: constructor did not finish");
    }
    let writes: Vec<_> = vm
        .bus()
        .events()
        .iter()
        .filter(|e| e.access == BusAccess::Write)
        .collect();
    let direct = capture.is_some() && slot.address == destination.address;
    let written = if direct { expected.len() } else { size };
    let mut counts = vec![0u8; written];
    for write in &writes {
        let offset = usize::from(write.address - slot.address);
        assert!(
            offset < written,
            "{lane}: unexpected store at byte {offset}"
        );
        counts[offset] += 1;
        if let Some(value) = expected.get(offset) {
            assert_eq!(write.value, *value, "{lane}: byte {offset}");
        }
    }
    assert!(counts.iter().all(|count| *count == 1), "{lane}: {counts:?}");
    if capture.is_some() {
        let last = writes.last().unwrap();
        assert_eq!(
            (last.address, last.value),
            (slot.address, expected[0]),
            "{lane}: constructor tag must be last"
        );
    } else {
        // Publication of an already complete value follows copy order.
        for (i, write) in writes.iter().enumerate() {
            assert_eq!(
                write.address,
                destination.address + i as u16,
                "{lane}: write {i}"
            );
        }
    }
    let actual: Vec<_> = (destination.address..destination.address + destination.size)
        .map(|address| vm.bus().ram().read(address))
        .collect();
    assert_eq!(&actual[..expected.len()], expected, "{lane}: active value");
    if slot.address != destination.address {
        let stored: Vec<_> = (slot.address..slot.address + slot.size)
            .map(|address| vm.bus().ram().read(address))
            .collect();
        assert_eq!(actual, stored, "{lane}: full capture transfer");
    }
}

fn check(source: &str, expected: &[u8], size: usize) {
    let ast = actionc::parser::parse(&actionc::lexer::tokenize(source).unwrap()).unwrap();
    let model = semantic::analyze_with_options(&ast, semantic::SemanticOptions::modern()).unwrap();
    let semir = semantic::ir::lower_program(&ast, &model);
    let capture = semir
        .modules
        .iter()
        .flat_map(|m| &m.items)
        .find_map(|item| match item {
            SemItem::Routine(r) if r.symbol.name == "Main" => constructor_capture(&r.body),
            _ => None,
        })
        .unwrap();
    let raw = nir::lower_program(&semir);
    nir::verify_program(&raw).unwrap();
    let optimized = nir::optimize_program(&raw).unwrap();
    for runtime in atari_test::runtimes!(Runtime) {
        let output = codegen::generate_semir_profile_at_origin_with_runtime(
            &semir,
            0x3000,
            codegen::CodegenProfile::Modern,
            runtime,
        )
        .unwrap();
        execute(
            &output,
            Some(&capture),
            expected,
            size,
            &format!("classic/{runtime:?}"),
        );
        for (name, program, config) in [
            ("raw", &raw, actionc::mir6502::Mir6502Config::default()),
            (
                "optimized-nir",
                &optimized,
                actionc::mir6502::Mir6502Config::default(),
            ),
            (
                "optimized-mir",
                &optimized,
                actionc::mir6502::Mir6502Config::optimized(),
            ),
        ] {
            let build = |settings| {
                actionc::mir6502::generate_output_with_config_and_runtime(
                    program, 0x3000, settings, runtime,
                )
                .unwrap()
            };
            let lane = format!("MIR/{name}/{runtime:?}");
            let mut output = build(&config);
            if !output
                .map
                .storage_symbols
                .iter()
                .any(|s| s.name.eq_ignore_ascii_case(&capture))
            {
                assert!(
                    config.enable_constructor_store_elision
                        && config.enable_constructor_home_elision
                        && size <= 8,
                    "{lane}: unexpected capture removal"
                );
                execute(&output, None, expected, size, &format!("{lane}/direct"));
                // Keep exercising private construction, including the single
                // write to every lane and the final tag commit.
                output = build(&actionc::mir6502::Mir6502Config {
                    enable_constructor_store_elision: false,
                    ..config
                });
            }
            execute(&output, Some(&capture), expected, size, &lane);
        }
    }
}

#[atari_test::case]
fn constructors_define_each_active_byte_and_commit_the_tag_last() {
    for (definition, constructor, expected, size) in [
        (
            "TYPE Value=VARIANT [NONE SOME [BYTE value]]",
            "Value.SOME(42)",
            vec![2, 42],
            2,
        ),
        (
            "TYPE Value=VARIANT [NONE SOME [BYTE value]]",
            "Value.NONE",
            vec![1],
            2,
        ),
        ("TYPE Value=VARIANT [ONLY]", "Value.ONLY", vec![1], 1),
        (
            "TYPE Value=VARIANT [DATA [BYTE a CARD b BYTE c]]",
            "Value.DATA(11,$2345,67)",
            vec![1, 11, 0x45, 0x23, 67],
            5,
        ),
        (
            "TYPE Inner=VARIANT [NONE SOME [BYTE value]] TYPE Value=VARIANT [NONE DATA [Inner inner]]",
            "Value.DATA(Inner.SOME(42))",
            vec![2, 2, 42],
            3,
        ),
        (
            "TYPE Inner=VARIANT [NONE SOME [BYTE value]] TYPE Value=VARIANT [NONE DATA [Inner inner]]",
            "Value.DATA(Inner.NONE)",
            vec![2, 1],
            3,
        ),
    ] {
        check(
            &format!(
                "{definition} Value current BYTE done=$600 PROC Main() current={constructor} done=$A5 DO OD RETURN"
            ),
            &expected,
            size,
        );
    }
}

#[atari_test::case]
fn short_alternatives_with_poisoned_page_crossing_storage() {
    for constructor in ["Value.SMALL(42)", "Value.EMPTY"] {
        let source = format!(
            "TYPE Payload=[BYTE ARRAY bytes(257)] TYPE Value=VARIANT [EMPTY DATA [Payload payload] SMALL [BYTE code]] Value current BYTE done=$600 PROC Main() current={constructor} done=$A5 DO OD RETURN"
        );
        check(
            &source,
            if constructor == "Value.EMPTY" {
                &[1]
            } else {
                &[3, 42]
            },
            258,
        );
    }
}

#[atari_test::case]
fn short_payloads_preserve_the_tag_and_complete_active_extent() {
    for bytes in [2, 8, 9] {
        for short in [false, true] {
            let constructor = if short {
                "Value.SHORT(42)"
            } else {
                "Value.EMPTY"
            };
            let source = format!(
                "TYPE Payload=[BYTE ARRAY bytes({bytes})]\nTYPE Value=VARIANT [EMPTY FULL [Payload payload] SHORT [BYTE value]]\nValue current\nBYTE done=$600\nPROC Main()\ncurrent={constructor}\ndone=$A5\nDO OD\nRETURN\n"
            );
            check(&source, if short { &[3, 42] } else { &[1] }, bytes + 1);
        }
    }
    let mut expected = vec![0; 254];
    expected[0] = 2;
    expected[1] = 42;
    expected[253] = 99;
    check(
        "TYPE Prefix=[BYTE ARRAY bytes(253)] TYPE Payload=[BYTE ARRAY bytes(256)] TYPE Value=VARIANT [FULL [Payload data] SHORT [Prefix data]] Prefix head Value current BYTE done=$600 PROC Main() head.bytes(0)=42 head.bytes(252)=99 current=Value.SHORT(head) done=$A5 DO OD RETURN",
        &expected,
        257,
    );
}

#[atari_test::case]
fn copied_union_payload_keeps_its_complete_byte_image() {
    check(
        "TYPE View=UNION [CARD word BYTE ARRAY bytes(3)] TYPE Value=VARIANT [NONE DATA [View view]] View original Value current BYTE done=$600 PROC Main() original.word=$1234 original.bytes(2)=$A5 current=Value.DATA(original) done=$A5 DO OD RETURN",
        &[2, 0x34, 0x12, 0xA5],
        4,
    );
}

#[atari_test::case]
fn nested_runtime_inputs_and_short_alternatives_preserve_the_old_tail() {
    check(
        "TYPE Inner=VARIANT [NONE SOME [CARD n]] \
         TYPE Value=VARIANT [NONE DATA [BYTE first Inner middle BYTE last] BIG [CARD a,b,c]] \
         Value current BYTE done=$600 BYTE phase CARD amount PROC Main() \
         phase=3 amount=$1234 current=Value.DATA(phase,Inner.SOME(amount),phase-1) \
         done=$A5 DO OD RETURN",
        &[2, 3, 2, 0x34, 0x12, 2],
        7,
    );
}
