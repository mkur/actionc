//! Check the printed modern Action! programs against their actual Atari output.
use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
use actionc_vm::{
    CH_KEY_CODE, CIO_COMMAND_OPEN, CIOV, CompilerVm, DEFAULT_CART_BASE, ExecutionProfile,
    IOCB_AUX1_BASE, IOCB_BUFFER_BASE, IOCB_COMMAND_BASE, IOCB_LENGTH_BASE, ImageKind, OS_ROM_BASE,
    RunRequest, StopReason, VmRunner,
};
use std::path::{Component, Path, PathBuf};

struct Project(PathBuf);

impl Project {
    fn write(program: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "actionc-manual-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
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

// Simulate the loader's JSR so a premature return is an observable test failure.
const CALL: u16 = 0x0605;
const RESUME: u16 = CALL + 3;

fn start_program(vm: &mut CompilerVm, entry: u16, input: &[u8]) {
    let ram = vm.bus_mut().ram_mut();
    let [lo, hi] = entry.to_le_bytes();
    ram.map(CALL, &[0x20, lo, hi, 0xEA]).unwrap(); // JSR entry, NOP
    ram.write(CH_KEY_CODE, 0x0C); // RETURN left over from the loader
    if input.is_empty() {
        vm.set_pc(CALL);
    } else {
        // Open the VM's scripted Q: device on channel zero before calling the
        // unmodified program. LDX #0 / JSR CIOV falls through to the call.
        const DEVICE: u16 = 0x0610;
        let [lo, hi] = CIOV.to_le_bytes();
        ram.map(CALL - 5, &[0xA2, 0, 0x20, lo, hi]).unwrap();
        ram.map(DEVICE, b"Q:\x9b").unwrap();
        ram.write(IOCB_COMMAND_BASE, CIO_COMMAND_OPEN);
        ram.write_word(IOCB_BUFFER_BASE, DEVICE);
        ram.write_word(IOCB_LENGTH_BASE, 3);
        ram.write(IOCB_AUX1_BASE, 4);
        vm.bus_mut().queue_scripted_cio_input_bytes(input);
        vm.set_pc(CALL - 5);
    }
}

fn check_program(
    root: &Path,
    label: &str,
    program: &str,
    input: &str,
    output: &str,
    modes: &[CompileMode],
) {
    let project = Project::write(program);
    let source = project.0.join("main.act");
    let input = atascii_lines(input);
    let expected = atascii_lines(output);
    for &mode in modes {
        for runtime in atari_test::runtimes!(Runtime) {
            let case = format!("{label} {mode:?} {runtime:?}");
            let compiled = compile_file(
                &source,
                &CompileOptions::for_mode(mode)
                    .with_runtime(runtime)
                    .with_wait_for_key(true),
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
            let load = vm
                .load_atari_object_for_execution(profile, compiled.object_bytes())
                .unwrap();
            let sp = vm.cpu().registers().sp;
            start_program(&mut vm, load.run_address.unwrap(), &input);
            let max_steps = 100_000;
            let run = VmRunner::new(vm).run(RunRequest {
                max_steps,
                stop_after_pc: Some(RESUME),
                ..Default::default()
            });
            assert_eq!(
                run.stop_reason(),
                StopReason::StepLimit { max_steps },
                "{case}"
            );
            assert_eq!(run.vm.bus().cio_channel0_output(), expected, "{case}");
            assert_eq!(run.vm.bus().ram().read(CH_KEY_CODE), 0xFF, "{case}");

            let mut vm = run.vm;
            vm.bus_mut().queue_key_code(0x21); // SPACE
            let resumed = VmRunner::new(vm).run(RunRequest {
                max_steps: 64,
                stop_after_pc: Some(RESUME),
                ..Default::default()
            });
            assert_eq!(
                resumed.stop_reason(),
                StopReason::PcReached { pc: RESUME },
                "{case}"
            );
            assert_eq!(resumed.vm.cpu().registers().sp, sp, "{case}");
            assert_eq!(resumed.vm.bus().ram().read(CH_KEY_CODE), 0xFF, "{case}");
            assert_eq!(resumed.vm.bus().cio_channel0_output(), expected, "{case}");
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Listing {
    program: String,
    input: String,
    output: String,
    mir_only: bool,
}

fn listings(markdown: &str) -> Vec<Listing> {
    let markdown = markdown.replace("\r\n", "\n");
    markdown
        .split("\n```action")
        .skip(1)
        .map(|listing| {
            let (options, listing) = listing.split_once('\n').expect("source after fence");
            let mir_only = match options {
                "" => false,
                " mir6502" => true,
                _ => panic!("unknown Action! listing options: {options}"),
            };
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
            Listing {
                program: program.to_owned(),
                input,
                output,
                mir_only,
            }
        })
        .collect()
}

#[test]
fn listings_preserve_source_input_and_output_across_line_endings() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../manual/chapters");
    for chapter in [
        "07-control.md",
        "17-generics.md",
        "18-errors.md",
        "19-modules.md",
    ] {
        let lf = std::fs::read_to_string(root.join(chapter))
            .unwrap()
            .replace("\r\n", "\n");
        let crlf = lf.replace('\n', "\r\n");
        let programs = listings(&lf);
        assert!(!programs.is_empty(), "missing listing in {chapter}");
        assert_eq!(listings(&crlf), programs, "{chapter}");
    }
}

fn check_file(root: &Path, file: &Path, modes: &[CompileMode]) {
    let name = file.file_stem().unwrap().to_str().unwrap();
    let programs = listings(&std::fs::read_to_string(file).unwrap());
    assert!(!programs.is_empty(), "missing listing in {name}");
    for (index, listing) in programs.into_iter().enumerate() {
        check_program(
            root,
            &format!("{name} listing {}", index + 1),
            &listing.program,
            &listing.input,
            &listing.output,
            if listing.mir_only {
                &[CompileMode::Mir6502]
            } else {
                modes
            },
        );
    }
}

#[atari_test::case]
fn traditional_load_address_keeps_the_entry_and_data_after_the_launcher() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    check_program(
        &root,
        "Chapter 12 SET origin",
        "SET $E=$4000\nSET $491=$4000\nCARD score=[950]\n\
         PROC Main()\n  PrintCE(score)\nRETURN\n",
        "",
        "950\n",
        &[
            CompileMode::Compatibility,
            CompileMode::Optimized,
            CompileMode::Mir6502,
        ],
    );
}

#[atari_test::case]
fn landing_page_examples_print_the_documented_results() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let file = root.join("README.md");
    let lf = std::fs::read_to_string(&file)
        .unwrap()
        .replace("\r\n", "\n");
    assert_eq!(listings(&lf), listings(&lf.replace('\n', "\r\n")));
    check_file(&root, &file, &[CompileMode::Mir6502]);
}

#[atari_test::case]
fn modern_listings_print_the_documented_results() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let manual = root.join("manual");
    let mut files = vec![manual.join("guide.md"), manual.join("contents.md")];
    for chapter in (4..=17).chain([19, 20, 27]) {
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
        check_file(
            &root,
            &file,
            &[CompileMode::Optimized, CompileMode::Mir6502],
        );
    }
}

#[atari_test::case]
fn error_handling_listings_run_with_both_mir6502_runtimes() {
    // Checked results require MIR6502 throughout the error handling chapter.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let chapter = root.join("manual/chapters/18-errors.md");
    check_file(&root, &chapter, &[CompileMode::Mir6502]);
}
