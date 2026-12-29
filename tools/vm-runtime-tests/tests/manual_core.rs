//! Check the printed modern Action! programs against their actual Atari output.
use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
use actionc_vm::{
    CompilerVm, DEFAULT_CART_BASE, ExecutionProfile, ImageKind, OS_ROM_BASE, RunRequest,
    StopReason, VmRunner,
};
use std::path::{Path, PathBuf};

struct Source(PathBuf);

impl Drop for Source {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn check_program(root: &Path, label: &str, program: &str, output: &str) {
    // Stop in the entry procedure so a return to the host cannot add output.
    let (main, tail) = program.rsplit_once("\nRETURN").expect("entry RETURN");
    let source =
        Source(std::env::temp_dir().join(format!("actionc-manual-{}.act", std::process::id())));
    std::fs::write(&source.0, format!("{main}\n  DO OD\nRETURN{tail}\n")).unwrap();
    let expected: Vec<_> = output
        .bytes()
        .map(|b| if b == b'\n' { 0x9b } else { b })
        .collect();
    for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            let case = format!("{label} {mode:?} {runtime:?}");
            let compiled = compile_file(
                &source.0,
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

fn listings(markdown: &str) -> impl Iterator<Item = (&str, &str)> {
    markdown.split("\n```action\n").skip(1).map(|listing| {
        let (program, rest) = listing
            .split_once("\n```\n\n```output\n")
            .expect("missing output after listing");
        let (output, _) = rest.split_once("```").expect("closing output fence");
        (program, output)
    })
}

#[test]
fn modern_listings_print_the_documented_results() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let manual = root.join("manual");
    let mut files = vec![manual.join("guide.md"), manual.join("outline.md")];
    for chapter in 4..=12 {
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
        for (index, (program, output)) in programs.into_iter().enumerate() {
            check_program(
                &root,
                &format!("{name} listing {}", index + 1),
                program,
                output,
            );
        }
    }
}
