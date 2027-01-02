//! Paired standalone measurements. Only the selected implementation is reachable.
use super::*;
use actionc::includes::{ModuleLoadOptions, load_compilation};
use actionc::semantic::{SemanticOptions, analyze_compilation_with_options};

// Seed, three output bytes and two callback counts.
type PathCheck = (u8, [u8; 3], [u8; 2]);

fn execute_reader(program: &CompiledProgram, seed: u8, len: u16) -> (Vec<u8>, u64) {
    let vm = cio_device::run("reader", program, 1, |vm, _| match seed {
        0 => cio_device::block(vm, 1, &[], 0x88),
        134 => cio_device::block(vm, 1, &[], 134),
        byte => cio_device::block(vm, 1, &[byte], 1),
    });
    let bytes = (0x600..0x600 + len)
        .map(|p| vm.bus().ram().read(p))
        .collect();
    (bytes, vm.cpu().cycles())
}

fn run_pair(
    source: &str,
    goal: OptimizationGoal,
    label: &str,
    paths: &[PathCheck],
    run: fn(&CompiledProgram, u8, u16) -> (Vec<u8>, u64),
) {
    let newline = if goal == OptimizationGoal::Size {
        "\r\n"
    } else {
        "\n"
    };
    let instrumented = source
        .replace("PROC Done=", "BYTE countA=$603,countB=$604\nPROC Done=")
        .replace("; counters", "countA=0 countB=0")
        .replace("; count first", "countA==+1")
        .replace("; count second", "countB==+1");
    let checked = support::Source::new(&instrumented.replace('\n', newline));
    let check = build(&checked.0, goal);
    for &(seed, out, counts) in paths {
        let bytes = run(&check, seed, 5).0;
        assert_eq!(&bytes[..3], out, "{label} {goal:?} {seed}");
        assert_eq!(&bytes[3..], counts, "{label} {goal:?} {seed}");
    }
    let file = support::Source::new(&source.replace('\n', newline));
    let timed = build(&file.0, goal);
    let cycles = paths
        .iter()
        .map(|&(seed, out, _)| {
            let (bytes, cycles) = run(&timed, seed, 3);
            assert_eq!(bytes, out, "{label} {goal:?} {seed}");
            cycles
        })
        .collect::<Vec<_>>();
    report(&timed, goal, label, &cycles);
}

pub(super) fn uses_sargs(program: &CompiledProgram) -> bool {
    program
        .source_listing()
        .lines()
        .any(|line| line.starts_with("; Runtime binding: SArgs ->"))
}

fn report(program: &CompiledProgram, goal: OptimizationGoal, label: &str, cycles: &[u64]) {
    let mut code = 0;
    let mut private = 0;
    let mut jumps = 0;
    let mut in_capture = false;
    let mut user_code = false;
    for line in program.source_listing().lines() {
        if line.starts_with("; =====") {
            in_capture = line.starts_with("; ===== DATA __actionc_value_");
            user_code = false;
        }
        if let Some(header) = line.strip_prefix("; ===== PROC ")
            && !header.starts_with("ACTION.RUNTIME.")
        {
            user_code = true;
            let (_, range) = header.split_once(" $").unwrap();
            let (start, end) = range.split_once("..$").unwrap();
            code += u16::from_str_radix(&end[..4], 16).unwrap()
                - u16::from_str_radix(start, 16).unwrap();
        }
        if in_capture && let Some(data) = line.trim_start().strip_prefix(".BYTE ") {
            private += data.split(';').next().unwrap().split(',').count();
        }
        if user_code && line.trim_start().starts_with("JMP (") {
            jumps += 1;
        }
    }
    assert!(code > 0);
    // Count static user sites, excluding the runtime's error vector.
    // The pointer controls read Points after Keep and Second after First.
    let expected = match label {
        "filter Indirect(item,@Keep,@Points)"
        | "steps Indirect(seed,@Second)"
        | "two callbacks"
        | "two widths" => 1,
        _ => 0,
    };
    // The syntax comparisons also use aggregate callbacks and the CIO ABI.
    // Report their actual costs separately from the scalar callback controls.
    if !label.starts_with("score-") && !label.starts_with("reader-") {
        assert_eq!(jumps, expected, "{label} {goal:?}");
        // These fixtures only exceed four ABI bytes when a dynamic callback
        // remains alongside the aggregate result and input pointers.
        assert_eq!(uses_sargs(program), expected == 1, "{label} {goal:?}");
    }
    eprintln!(
        "{goal:?} {label}: xex={} code={code} private={private} indirect={jumps} cycles={cycles:?}",
        program.object_bytes().len()
    );
}

fn compare(name: &str, goal: OptimizationGoal, variants: &[&str], paths: &[PathCheck]) {
    let text = fixture(name);
    let call = text
        .lines()
        .find(|line| line.starts_with("  LET answer="))
        .unwrap();
    assert_eq!(text.matches(call).count(), 1);
    let inline = call.strip_prefix("  LET answer=").unwrap();
    for expr in variants.iter().copied().chain([inline]) {
        run_pair(
            &text.replace(call, &format!("  LET answer={expr}")),
            goal,
            &format!("{name} {expr}"),
            paths,
            execute,
        );
    }
}

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!("../../fixtures/runtime/option-result/{name}.act"))
        .unwrap()
        .replace("\r\n", "\n")
}

fn specializations(source: &str) -> (usize, usize) {
    let file = support::Source::new(source);
    let loaded = load_compilation(&file.0, &ModuleLoadOptions::default()).unwrap();
    let model = analyze_compilation_with_options(&loaded, SemanticOptions::modern()).unwrap();
    (
        model.generics.instances.len(),
        model.generics.checked_bodies,
    )
}

fn reuse(goal: OptimizationGoal) {
    let wide = fixture("reuse");
    let two = wide
        .replace("@Wider", "@Increment")
        .replace("O.Option<CARD>", "O.Option<BYTE>");
    let one = two.replace("@Other", "@Increment");
    for (name, source, bodies, counts) in [
        ("one callback", one, 1, [3, 0]),
        ("two callbacks", two, 1, [2, 1]),
        ("two widths", wide, 2, [2, 1]),
    ] {
        // This driver only instantiates Map. Count instances before inlining.
        assert_eq!(specializations(&source).1, bodies);
        run_pair(&source, goal, name, &[(7, [8, 8, 8], counts)], execute);
    }
}

#[atari_test::case]
fn comparisons() {
    for goal in GOALS {
        compare(
            "filter",
            goal,
            &[
                "Direct(item)",
                "Indirect(item,@Keep,@Points)",
                "Wrapped(item)",
            ],
            &[
                (255, [0, 0, 0], [0, 0]),
                (10, [0, 0, 0], [1, 0]),
                (0, [1, 0, 1], [1, 1]),
                (7, [1, 7, 1], [1, 1]),
            ],
        );
        compare(
            "steps",
            goal,
            &[
                "Nested(seed)",
                "Checked(seed)",
                "Indirect(seed,@Second)",
                "Wrapped(seed)",
            ],
            &[
                (0, [0, 41, 0], [1, 0]),
                (1, [0, 42, 0], [1, 1]),
                (7, [1, 7, 1], [1, 1]),
            ],
        );
        compare(
            "translate",
            goal,
            &["Direct(item)", "Indirect(item,@Convert)", "Wrapped(item)"],
            &[(7, [1, 7, 0], [0, 0]), (134, [0, 134, 1], [1, 0])],
        );
        reuse(goal);
    }
}

#[atari_test::case]
fn score_and_reader_syntax() {
    for name in ["score", "reader"] {
        let baseline = specializations(&fixture(&format!("{name}-explicit")));
        assert_eq!(
            specializations(&fixture(&format!("{name}-modern"))),
            baseline
        );
        eprintln!("{name}: types={} routine bodies={}", baseline.0, baseline.1);
    }
    for goal in GOALS {
        for suffix in ["explicit", "modern"] {
            let score = format!("score-{suffix}");
            let reader = format!("reader-{suffix}");
            run_pair(
                &fixture(&score),
                goal,
                &score,
                &[
                    (7, [1, 188, 2], [1, 1]),
                    (0, [1, 0, 0], [1, 1]),
                    (10, [2, 0, 0], [1, 1]),
                    (42, [3, 42, 0], [1, 0]),
                ],
                execute,
            );
            run_pair(
                &fixture(&reader),
                goal,
                &reader,
                &[
                    (b'7', [1, 188, 2], [1, 1]),
                    (b'0', [1, 0, 0], [1, 1]),
                    (b'A', [2, 0, 0], [1, 1]),
                    (0, [3, 0, 0], [1, 0]),
                    (134, [4, 134, 0], [1, 0]),
                ],
                execute_reader,
            );
        }
    }
}
