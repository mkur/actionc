//! Check the printed modern Action! programs against their actual Atari output.
use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
use actionc_vm::{
    CompilerVm, DEFAULT_CART_BASE, ExecutionProfile, ImageKind, OS_ROM_BASE, RunRequest,
    StopReason, VmRunner,
};
use std::path::{Component, Path, PathBuf};

struct Project(PathBuf);

impl Project {
    fn write(program: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("actionc-manual-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let project = Self(dir);
        if let Some(files) = program.strip_prefix("; File ") {
            for file in files.split("\n; File ") {
                let (name, source) = file.split_once('\n').expect("source after filename");
                let path = Path::new(name);
                assert!(path.components().all(|c| matches!(c, Component::Normal(_))));
                let path = project.0.join(path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, source).unwrap();
            }
        } else {
            std::fs::write(project.0.join("main.act"), program).unwrap();
        }
        project
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn atascii_lines(text: &str) -> Vec<u8> {
    text.bytes()
        .map(|b| if b == b'\n' { 0x9b } else { b })
        .collect()
}

fn check_program(root: &Path, label: &str, program: &str, input: &str, output: &str) {
    // Stop in the entry procedure so a return to the host cannot add output.
    let (main, tail) = program.rsplit_once("\nRETURN").expect("entry RETURN");
    // The VM's Q: device supplies full lines in place of the screen editor.
    let wrapper = if input.is_empty() {
        ""
    } else {
        "\nRETURN\nPROC RunWithInput()\n  Open(0,\"Q:\",4,0)\n  Main()"
    };
    let project = Project::write(&format!("{main}{wrapper}\n  DO OD\nRETURN{tail}\n"));
    let source = project.0.join("main.act");
    let input = atascii_lines(input);
    let expected = atascii_lines(output);
    for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            let case = format!("{label} {mode:?} {runtime:?}");
            let compiled = compile_file(
                &source,
                &CompileOptions::for_mode(mode).with_runtime(runtime),
            )
            .unwrap_or_else(|e| panic!("{case}: {e}"));
            let mut vm = CompilerVm::default();
            vm.load_image_bytes(
                ImageKind::Rom,
                "altirraos-xl.rom",
                OS_ROM_BASE,
                std::fs::read(root.join("roms/altirraos-xl.rom")).unwrap(),
            )
            .unwrap();
            let profile = if runtime == Runtime::ActionCart {
                vm.load_image_bytes(
                    ImageKind::Cartridge,
                    "action.rom",
                    DEFAULT_CART_BASE,
                    std::fs::read(root.join("roms/action.rom")).unwrap(),
                )
                .unwrap();
                ExecutionProfile::CartridgeObject
            } else {
                ExecutionProfile::StandaloneObject
            };
            vm.load_atari_object_for_execution(profile, compiled.object_bytes())
                .unwrap();
            vm.bus_mut().queue_scripted_cio_input_bytes(&input);
            let max_steps = 100_000;
            let run = VmRunner::new(vm).run(RunRequest {
                max_steps,
                ..Default::default()
            });
            assert_eq!(
                run.stop_reason(),
                StopReason::StepLimit { max_steps },
                "{case}"
            );
            assert_eq!(run.vm.bus().cio_channel0_output(), expected, "{case}");
        }
    }
}

fn listings(markdown: &str) -> impl Iterator<Item = (&str, String, String)> {
    markdown.split("\n```action\n").skip(1).map(|listing| {
        let (program, rest) = listing
            .split_once("\n```\n\n```output\n")
            .expect("missing output after listing");
        let (first, mut rest) = rest.split_once("```").expect("closing output fence");
        let mut output = first.to_owned();
        let mut input = String::new();
        while let Some(turn) = rest.strip_prefix("\n\n```input\n") {
            let (typed, reply) = turn
                .split_once("```\n\n```output\n")
                .expect("reply after input");
            let (printed, tail) = reply.split_once("```").expect("closing output fence");
            input.push_str(typed);
            output.push_str(printed);
            rest = tail;
        }
        (program, input, output)
    })
}

#[test]
fn modern_listings_print_the_documented_results() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let manual = root.join("manual");
    let mut files = vec![manual.join("guide.md"), manual.join("contents.md")];
    for chapter in (4..=19).chain([26]) {
        let prefix = format!("{chapter:02}-");
        let path = std::fs::read_dir(manual.join("chapters"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| {
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with(&prefix)
            })
            .unwrap_or_else(|| panic!("missing chapter {chapter}"));
        files.push(path);
    }
    for file in files {
        let name = file.file_stem().unwrap().to_str().unwrap();
        let text = std::fs::read_to_string(&file)
            .unwrap()
            .replace("\r\n", "\n");
        let programs: Vec<_> = listings(&text).collect();
        assert!(!programs.is_empty(), "missing listing in {name}");
        for (index, (program, input, output)) in programs.into_iter().enumerate() {
            check_program(
                &root,
                &format!("{name} listing {}", index + 1),
                program,
                &input,
                &output,
            );
        }
    }
}
