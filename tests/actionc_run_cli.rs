use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
use atrcopy_rs::AtrImage;

static NEXT_TEMP_DIR: AtomicU64 = AtomicU64::new(0);

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        let sequence = NEXT_TEMP_DIR.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("actionc-run-cli-{}-{sequence}", std::process::id()));
        fs::create_dir_all(&path).expect("create actionc-run test directory");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    #[cfg(unix)]
    fn executable(&self, name: &str, script: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;

        let path = self.0.join(name);
        fs::write(&path, script).expect("write fake emulator");
        let mut permissions = fs::metadata(&path)
            .expect("read fake emulator metadata")
            .permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&path, permissions).expect("make fake emulator executable");
        path
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn hello_world() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("samples")
        .join("hello-world.act")
}

fn standalone_minimal() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("runtime")
        .join("standalone_minimal.act")
}

fn standalone_sys_memory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("runtime")
        .join("standalone_sys_memory.act")
}

#[test]
fn help_documents_the_canonical_runtime_selector_and_no_cart_convenience() {
    let output = Command::new(env!("CARGO_BIN_EXE_actionc-run"))
        .arg("--help")
        .output()
        .expect("run actionc-run --help");

    assert!(output.status.success());
    let help = String::from_utf8_lossy(&output.stderr);
    assert!(help.lines().any(|line| line.contains("--runtime")
        && line.contains("standalone (default)")
        && line.contains("cart")));
    assert!(help.contains("--wait-for-key"));
    assert!(help.contains("--cart <path>"));
    assert!(help.contains("--no-cart"));
}

#[atari_test::case]
fn wait_for_key_is_in_the_saved_program_for_both_runtimes() {
    let temp = TestDir::new();
    for (name, runtime, file) in [
        ("cart", Runtime::ActionCart, "PROGRAM.AR1"),
        ("standalone", Runtime::Standalone, "PROGRAM.AR0"),
    ] {
        if atari_test::standalone_only!() && runtime != Runtime::Standalone {
            continue;
        }
        let path = temp.path().join(format!("{name}.atr"));
        let result = Command::new(env!("CARGO_BIN_EXE_actionc-run"))
            .args(["--no-run", "--wait-for-key", "--runtime", name, "--out-atr"])
            .arg(&path)
            .arg(hello_world())
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let disk = AtrImage::from_bytes(fs::read(path).unwrap()).unwrap();
        let program = disk.read_file_named(file).unwrap().unwrap();
        let options = CompileOptions::default()
            .with_runtime(runtime)
            .with_wait_for_key(true);
        let expected = compile_file(hello_world(), &options).unwrap();
        assert_eq!(program, expected.object_bytes());
    }
}

#[test]
fn no_run_writes_an_atr_with_the_bootstrap_and_compiler_object() {
    let temp = TestDir::new();
    let output_atr = temp.path().join("nested/hello world.atr");
    let output = Command::new(env!("CARGO_BIN_EXE_actionc-run"))
        .args(["--runtime", "cart"])
        .arg("--mode")
        .arg("optimized")
        .arg("--no-run")
        .arg("--out-atr")
        .arg(&output_atr)
        .arg(hello_world())
        .env(
            "ACTIONC_EMULATOR",
            temp.path().join("must-not-be-discovered"),
        )
        .output()
        .expect("run actionc-run --no-run");

    assert!(
        output.status.success(),
        "actionc-run failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let image = AtrImage::from_bytes(fs::read(&output_atr).expect("read output ATR"))
        .expect("parse output ATR");
    let bootstrap = image
        .read_file_named("BOOT.AR0")
        .expect("read output directory")
        .expect("find BOOT.AR0");
    let program = image
        .read_file_named("PROGRAM.AR1")
        .expect("read output directory")
        .expect("find PROGRAM.AR1");
    let compiled = compile_file(
        hello_world(),
        &CompileOptions::for_mode(CompileMode::Optimized).with_runtime(Runtime::ActionCart),
    )
    .expect("compile expected object");

    assert_eq!(
        bootstrap,
        [
            0xFF, 0xFF, 0x00, 0x30, 0x2D, 0x30, 0xA0, 0x00, 0x8C, 0xC9, 0x04, 0x8C, 0x00, 0xD5,
            0xA9, 0x06, 0x85, 0xB7, 0xA2, 0x60, 0xA9, 0x03, 0x9D, 0x42, 0x03, 0xA9, 0x2B, 0x9D,
            0x44, 0x03, 0xA9, 0x30, 0x9D, 0x45, 0x03, 0xA9, 0x0C, 0x9D, 0x4A, 0x03, 0xA9, 0x00,
            0x9D, 0x4B, 0x03, 0x20, 0x56, 0xE4, 0x60, 0x45, 0x3A, 0x9B, 0xE2, 0x02, 0xE3, 0x02,
            0x00, 0x30,
        ]
    );
    assert_eq!(program, compiled.object_bytes());
    assert!(
        image
            .read_file_named("AUTORUN.AR0")
            .expect("read output directory")
            .is_none()
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains(output_atr.to_string_lossy().as_ref())
    );
}

#[atari_test::case]
fn no_cart_writes_the_compiler_object_directly_as_ar0() {
    let temp = TestDir::new();
    let output_atr = temp.path().join("no-cart.atr");
    let output = Command::new(env!("CARGO_BIN_EXE_actionc-run"))
        .arg("--no-cart")
        .arg("--no-run")
        .arg("--out-atr")
        .arg(&output_atr)
        .arg(standalone_minimal())
        .output()
        .expect("run actionc-run --no-cart --no-run");

    assert!(
        output.status.success(),
        "actionc-run failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!String::from_utf8_lossy(&output.stderr).contains("GPL-3.0-or-later SYS runtime"));
    let image = AtrImage::from_bytes(fs::read(&output_atr).expect("read output ATR"))
        .expect("parse output ATR");
    let program = image
        .read_file_named("PROGRAM.AR0")
        .expect("read output directory")
        .expect("find PROGRAM.AR0");
    let compiled = compile_file(
        standalone_minimal(),
        &CompileOptions::for_mode(CompileMode::Mir6502).with_runtime(Runtime::Standalone),
    )
    .expect("compile expected standalone object");

    assert_eq!(program, compiled.object_bytes());
    assert!(
        image
            .read_file_named("BOOT.AR0")
            .expect("read output directory")
            .is_none()
    );
    assert!(
        image
            .read_file_named("PROGRAM.AR1")
            .expect("read output directory")
            .is_none()
    );
}

#[atari_test::case]
fn no_cart_warns_when_the_program_uses_sys_runtime_code() {
    let temp = TestDir::new();
    let output_atr = temp.path().join("sys-warning.atr");
    let output = Command::new(env!("CARGO_BIN_EXE_actionc-run"))
        .args(["--no-cart", "--no-run", "--out-atr"])
        .arg(&output_atr)
        .arg(standalone_sys_memory())
        .output()
        .expect("run standalone SYS program");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stderr).contains(
        "warning: standalone output links GPL-3.0-or-later runtime code: SYS procedures SYS.Zero"
    ));
    assert!(output_atr.is_file());
}

#[atari_test::case]
fn default_and_explicit_standalone_write_the_same_program_directly_as_ar0() {
    let temp = TestDir::new();
    let default_atr = temp.path().join("default.atr");
    let default = Command::new(env!("CARGO_BIN_EXE_actionc-run"))
        .args(["--no-run", "--out-atr"])
        .arg(&default_atr)
        .arg(hello_world())
        .output()
        .expect("run actionc-run with the default runtime");
    assert!(default.status.success(), "{}", String::from_utf8_lossy(&default.stderr));

    let output_atr = temp.path().join("standalone-runtime.atr");
    let output = Command::new(env!("CARGO_BIN_EXE_actionc-run"))
        .args(["--runtime", "standalone", "--no-run", "--out-atr"])
        .arg(&output_atr)
        .arg(hello_world())
        .output()
        .expect("run actionc-run --runtime standalone --no-run");

    assert!(
        output.status.success(),
        "actionc-run failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let bytes = fs::read(&output_atr).expect("read standalone ATR");
    assert_eq!(fs::read(default_atr).expect("read default ATR"), bytes);
    let image = AtrImage::from_bytes(bytes).expect("parse output ATR");
    let program = image
        .read_file_named("PROGRAM.AR0")
        .expect("read output directory")
        .expect("find PROGRAM.AR0");
    let compiled = compile_file(
        hello_world(),
        &CompileOptions::for_mode(CompileMode::Mir6502).with_runtime(Runtime::Standalone),
    )
    .expect("compile expected standalone object");

    assert_eq!(program, compiled.object_bytes());
    assert!(
        image
            .read_file_named("BOOT.AR0")
            .expect("read output directory")
            .is_none()
    );
    assert!(
        image
            .read_file_named("PROGRAM.AR1")
            .expect("read output directory")
            .is_none()
    );
}

#[test]
fn runtime_standalone_rejects_an_explicit_cartridge() {
    let output = Command::new(env!("CARGO_BIN_EXE_actionc-run"))
        .args(["--runtime=standalone", "--cart=action.car"])
        .arg(standalone_minimal())
        .output()
        .expect("run actionc-run with conflicting runtime and cartridge");

    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("--runtime standalone conflicts with --cart")
    );
}

#[cfg(unix)]
#[atari_test::case]
fn no_cart_launches_atari800_with_standalone_program_and_no_cart_argument() {
    let temp = TestDir::new();
    let record = temp.path().join("atari800-no-cart-args.txt");
    let output_atr = temp.path().join("standalone.atr");
    let emulator = temp.executable(
        "atari800",
        "#!/bin/sh\nset -eu\ntest -s \"$2\"\ntest -s \"$6\"\ntest -s \"$7\"\nprintf '%s\\n' \"$@\" > \"$ACTIONC_TEST_RECORD\"\n",
    );

    let output = Command::new(env!("CARGO_BIN_EXE_actionc-run"))
        .arg("--no-cart")
        .arg("--mode=optimized")
        .arg("--emulator=atari800")
        .arg("--emulator-path")
        .arg(&emulator)
        .arg("--out-atr")
        .arg(&output_atr)
        .arg(standalone_minimal())
        .env("ACTIONC_TEST_RECORD", &record)
        .output()
        .expect("run standalone program with fake Atari800");

    assert!(
        output.status.success(),
        "actionc-run failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let args = fs::read_to_string(&record).expect("read Atari800 arguments");
    let args = args.lines().collect::<Vec<_>>();
    assert_eq!(args.len(), 7);
    assert_eq!(args[0], "-config");
    assert_eq!(args[2], "-no-autosave-config");
    assert_eq!(args[3], "-xl");
    assert_eq!(args[4], "-xlxe_rom");
    assert!(!args.contains(&"-cart"));
    assert_eq!(Path::new(args[6]), output_atr);

    let image = AtrImage::from_bytes(fs::read(&output_atr).expect("read output ATR"))
        .expect("parse standalone ATR");
    assert!(
        image
            .read_file_named("PROGRAM.AR0")
            .expect("read output directory")
            .is_some()
    );
    assert!(
        image
            .read_file_named("BOOT.AR0")
            .expect("read output directory")
            .is_none()
    );
}

#[atari_test::case]
fn no_run_replaces_an_existing_atr() {
    let temp = TestDir::new();
    let output_atr = temp.path().join("existing.atr");
    fs::write(&output_atr, b"old contents").expect("write old ATR");

    let output = Command::new(env!("CARGO_BIN_EXE_actionc-run"))
        .arg("--no-run")
        .arg("--out-atr")
        .arg(&output_atr)
        .arg(hello_world())
        .output()
        .expect("replace existing ATR");

    assert!(
        output.status.success(),
        "actionc-run failed\nstderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    AtrImage::from_bytes(fs::read(output_atr).expect("read replacement ATR"))
        .expect("replacement is an ATR");
}

#[test]
fn failed_compilation_does_not_create_an_atr() {
    let temp = TestDir::new();
    let source = temp.path().join("broken.act");
    let output_atr = temp.path().join("broken.atr");
    fs::write(&source, "PROC Broken( RETURN").expect("write broken source");

    let output = Command::new(env!("CARGO_BIN_EXE_actionc-run"))
        .arg("--no-run")
        .arg("--out-atr")
        .arg(&output_atr)
        .arg(&source)
        .output()
        .expect("run actionc-run with invalid source");

    assert_eq!(output.status.code(), Some(1));
    assert!(!output_atr.exists());
    assert!(String::from_utf8_lossy(&output.stderr).contains("expected"));
}

#[cfg(unix)]
#[test]
fn launches_atari800_with_embedded_assets_and_the_prepared_atr() {
    let temp = TestDir::new();
    let record = temp.path().join("atari800-args.txt");
    let output_atr = temp.path().join("program.atr");
    let emulator = temp.executable(
        "atari800",
        "#!/bin/sh\nset -eu\ntest -s \"$3\"\ntest -s \"$5\"\ntest -s \"$6\"\nprintf '%s\\n' \"$@\" > \"$ACTIONC_TEST_RECORD\"\n",
    );

    let output = Command::new(env!("CARGO_BIN_EXE_actionc-run"))
        .args(["--runtime", "cart"])
        .arg("--emulator")
        .arg("atari800")
        .arg("--emulator-path")
        .arg(&emulator)
        .arg("--out-atr")
        .arg(&output_atr)
        .arg(hello_world())
        .env("ACTIONC_TEST_RECORD", &record)
        .output()
        .expect("run actionc-run with fake Atari800");

    assert!(
        output.status.success(),
        "actionc-run failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let args = fs::read_to_string(&record).expect("read Atari800 arguments");
    let args = args.lines().collect::<Vec<_>>();
    assert_eq!(args.len(), 6);
    assert_eq!(args[0], "-xl");
    assert_eq!(args[1], "-xlxe_rom");
    assert_eq!(args[3], "-cart");
    assert_eq!(Path::new(args[5]), output_atr);
    assert!(output_atr.is_file());
    assert!(
        !Path::new(args[2]).exists(),
        "run directory should be removed"
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("Launching Atari800"));
}

#[cfg(unix)]
#[test]
fn launches_altirra_with_separate_switch_and_media_arguments() {
    let temp = TestDir::new();
    let record = temp.path().join("altirra-args.txt");
    let output_atr = temp.path().join("program.atr");
    let emulator = temp.executable(
        "Altirra64.exe",
        "#!/bin/sh\nset -eu\ntest -s \"$6\"\ntest -s \"$8\"\nprintf '%s\\n' \"$@\" > \"$ACTIONC_TEST_RECORD\"\n",
    );

    let output = Command::new(env!("CARGO_BIN_EXE_actionc-run"))
        .args(["--runtime", "cart"])
        .arg("--emulator=altirra")
        .arg("--emulator-path")
        .arg(&emulator)
        .arg("--out-atr")
        .arg(&output_atr)
        .arg(hello_world())
        .env("ACTIONC_TEST_RECORD", &record)
        .output()
        .expect("run actionc-run with fake Altirra");

    assert!(
        output.status.success(),
        "actionc-run failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let args = fs::read_to_string(&record).expect("read Altirra arguments");
    let args = args.lines().collect::<Vec<_>>();
    assert_eq!(
        &args[..5],
        &[
            "/tempprofile",
            "/hardware:800xl",
            "/kernel:llexl",
            "/nobasic",
            "/cart",
        ]
    );
    assert_eq!(args[6], "/disk");
    assert_eq!(Path::new(args[7]), output_atr);
    assert!(
        !Path::new(args[5]).exists(),
        "run directory should be removed"
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("Launching Altirra"));
}

#[cfg(unix)]
#[test]
fn unsuccessful_emulator_exit_is_reported_and_the_run_directory_is_removed() {
    let temp = TestDir::new();
    let record = temp.path().join("failed-run-args.txt");
    let emulator = temp.executable(
        "atari800",
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$ACTIONC_TEST_RECORD\"\nexit 7\n",
    );

    let output = Command::new(env!("CARGO_BIN_EXE_actionc-run"))
        .arg("--emulator=atari800")
        .arg("--emulator-path")
        .arg(&emulator)
        .arg(hello_world())
        .env("ACTIONC_TEST_RECORD", &record)
        .output()
        .expect("run failing fake emulator");

    assert_eq!(output.status.code(), Some(1));
    let args = fs::read_to_string(record).expect("read failed launch arguments");
    let os_rom = Path::new(args.lines().nth(5).expect("find OS ROM argument"));
    assert!(!os_rom.exists(), "failed run directory should be removed");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("exited unsuccessfully"));
    assert!(stderr.contains("7"));
}

#[cfg(unix)]
#[test]
fn keep_retains_and_reports_the_complete_run_directory() {
    let temp = TestDir::new();
    let record = temp.path().join("kept-run-args.txt");
    let emulator = temp.executable(
        "atari800",
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$ACTIONC_TEST_RECORD\"\n",
    );

    let output = Command::new(env!("CARGO_BIN_EXE_actionc-run"))
        .arg("--emulator=atari800")
        .arg("--emulator-path")
        .arg(&emulator)
        .arg("--keep")
        .arg(hello_world())
        .env("ACTIONC_TEST_RECORD", &record)
        .output()
        .expect("run fake emulator with --keep");

    assert!(output.status.success());
    let args = fs::read_to_string(record).expect("read kept launch arguments");
    let args = args.lines().collect::<Vec<_>>();
    let run_directory = Path::new(args[5])
        .parent()
        .expect("OS ROM has a parent")
        .to_path_buf();
    assert_eq!(run_directory.parent(), Some(std::env::temp_dir().as_path()));
    assert!(
        run_directory
            .file_name()
            .expect("run directory name")
            .to_string_lossy()
            .starts_with("actionc-run-")
    );
    let metadata = fs::symlink_metadata(&run_directory).expect("read kept directory metadata");
    assert!(metadata.is_dir());
    assert!(!metadata.file_type().is_symlink());
    assert!(run_directory.join("program.atr").is_file());
    assert!(!run_directory.join("action.car").exists());
    assert!(run_directory.join("atari800-no-cart.cfg").is_file());
    assert!(run_directory.join("altirraos-xl.rom").is_file());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains(&format!("Run directory: {}", run_directory.display())));

    fs::remove_dir_all(&run_directory).expect("remove validated kept test directory");
}

#[atari_test::case]
fn unannotated_atari_programs_default_to_modern_mir6502_across_tools() {
    let temp = TestDir::new();
    let source = temp.path().join("modern.act");
    fs::write(&source, "PROC Main() LET value=42 PrintCE(value) RETURN").unwrap();
    let expected = compile_file(&source, &CompileOptions::for_mode(CompileMode::Mir6502)).unwrap();
    assert_eq!(
        compile_file(&source, &CompileOptions::default()).unwrap(),
        expected
    );

    let run = |bin: &str, args: &[&str]| {
        let out = Command::new(bin)
            .current_dir(temp.path())
            .args(args)
            .arg(&source)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    };
    run(env!("CARGO_BIN_EXE_actionc"), &[]);
    assert_eq!(
        fs::read(temp.path().join("modern.xex")).unwrap(),
        expected.object_bytes()
    );
    let emit = env!("CARGO_BIN_EXE_actionc-emit");
    assert_eq!(run(emit, &["--emit-load"]), expected.object_bytes());
    run(env!("CARGO_BIN_EXE_actionc-run"), &["--no-run", "-O2"]);
    let disk = AtrImage::from_bytes(fs::read(temp.path().join("modern.atr")).unwrap()).unwrap();
    assert_eq!(
        disk.read_file_named("PROGRAM.AR0").unwrap().unwrap(),
        expected.object_bytes()
    );

    let options = CompileOptions::for_mode(CompileMode::Mir6502)
        .with_optimization_goal(actionc::compiler::OptimizationGoal::Size)
        .with_integer_card_output(true)
        .with_initial_error_handler_exits(false);
    let optimized = compile_file(&source, &options).unwrap();
    let flags = [
        "-Os",
        "--integer-card-output",
        "--initial-error-handler-may-return",
        "--emit-load",
    ];
    assert_eq!(run(emit, &flags), optimized.object_bytes());
}

#[atari_test::case]
fn optimization_goal_reaches_compiler_runner_and_inspection() {
    use actionc::compiler::OptimizationGoal::{Balanced, Size, Speed};
    let temp = TestDir::new();
    let src = temp.path().join("goal.act");
    let atr = temp.path().join("goal.atr");
    let xex = temp.path().join("goal.xex");
    // Keep the three goals distinguishable in the emitted program. Size
    // keeps both calls, balanced inlines Small, and speed also inlines ShiftMix.
    let program = ";@actionc profile modern\n;@actionc backend mir6502\n\
        BYTE input=$600,output=$601\n\
        BYTE FUNC ShiftMix(BYTE x) RETURN((((((((((x LSH 5) XOR 1) RSH 5) XOR 2) LSH 5) XOR 3) RSH 5) XOR 4) LSH 5) XOR 5)\n\
        INLINE BYTE FUNC Small(BYTE x) RETURN(x+3)\n\
        PROC Main() output=Small(input) output=ShiftMix(output) RETURN\n";
    for (runtime, name, text) in [
        (Runtime::ActionCart, "PROGRAM.AR1", program.to_owned()),
        (
            Runtime::Standalone,
            "PROGRAM.AR0",
            program.replace('\n', "\r\n"),
        ),
    ] {
        if atari_test::standalone_only!() && runtime != Runtime::Standalone {
            continue;
        }
        fs::write(&src, text).unwrap();
        let options = CompileOptions::default().with_runtime(runtime);
        let mut images = Vec::new();
        let mut dumps = Vec::new();
        for (goal, flag, value) in [
            (Size, "-Os", "size"),
            (Balanced, "-O2", "balanced"),
            (Speed, "-O3", "speed"),
        ] {
            let expected =
                compile_file(&src, &options.clone().with_optimization_goal(goal)).unwrap();
            let bytes = expected.object_bytes();
            if goal == Balanced {
                assert_eq!(compile_file(&src, &options).unwrap(), expected);
            }
            let run = |bin: &str, extra: &[&str]| {
                let out = Command::new(bin)
                    .args(["--runtime", runtime.as_str()])
                    .args(extra)
                    .arg(&src)
                    .output()
                    .unwrap();
                assert!(
                    out.status.success(),
                    "{extra:?} {}",
                    String::from_utf8_lossy(&out.stderr)
                );
                out.stdout
            };
            run(
                env!("CARGO_BIN_EXE_actionc"),
                &[
                    "--mode",
                    "mir6502",
                    flag,
                    "--optimize-for",
                    value,
                    "-o",
                    xex.to_str().unwrap(),
                ],
            );
            assert_eq!(fs::read(&xex).unwrap(), bytes);
            run(
                env!("CARGO_BIN_EXE_actionc-run"),
                &[
                    "--no-run",
                    &format!("--optimize-for={value}"),
                    "--out-atr",
                    atr.to_str().unwrap(),
                ],
            );
            let disk = AtrImage::from_bytes(fs::read(&atr).unwrap()).unwrap();
            assert_eq!(disk.read_file_named(name).unwrap().unwrap(), bytes);
            let emit = env!("CARGO_BIN_EXE_actionc-emit");
            assert_eq!(
                run(
                    emit,
                    &[
                        "--profile",
                        "modern",
                        "--backend",
                        "mir6502",
                        flag,
                        "--emit-load"
                    ]
                ),
                bytes
            );
            images.push(bytes.len());
            dumps.push(run(emit, &[flag, "--emit-materialized-mir6502"]));
        }
        assert!(
            images[0] < images[1] && images[1] < images[2],
            "{runtime:?} {images:?}"
        );
        assert_ne!(dumps[0], dumps[1]);
        assert_ne!(dumps[1], dumps[2]);
    }
}

#[test]
fn explicit_goals_reject_conflicts_unsupported_routes_and_unused_requests() {
    use actionc::compiler::OptimizationGoal;
    let temp = TestDir::new();
    let src = temp.path().join("plain.act");
    fs::write(&src, "PROC Main() RETURN").unwrap();
    assert!(
        compile_file(
            &src,
            &CompileOptions::for_mode(CompileMode::Compatibility)
                .with_optimization_goal(OptimizationGoal::Balanced)
        )
        .is_err()
    );
    let reject = |bin: &str, args: &[&str]| {
        let out = Command::new(bin)
            .current_dir(temp.path())
            .arg(&src)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(2),
            "{args:?} {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    let compiler = env!("CARGO_BIN_EXE_actionc");
    reject(compiler, &["--mode", "compatibility", "-Os"]);
    reject(compiler, &["--mode", "optimized", "-O2"]);
    reject(compiler, &["--target", "motorola-68000", "-O3"]);
    for flags in [
        &["-Os", "--optimize-for=speed"][..],
        &["--optimize-for=speed", "-Os"],
        &["--optimize-for"],
        &["--optimize-for=wrong"],
        &["-O0"],
        &["-O1"],
        &["-Oz"],
        &["-OS"],
    ] {
        let mut args = vec!["--mode", "mir6502"];
        args.extend_from_slice(flags);
        reject(compiler, &args);
        args.push("--no-run");
        reject(env!("CARGO_BIN_EXE_actionc-run"), &args);
    }
    for dump in [
        "--emit-tokens",
        "--emit-link-plan",
        "--emit-semir",
        "--emit-nir",
        "--emit-optimized-nir",
        "--emit-nir-stats",
        "--emit-mir6502",
    ] {
        reject(
            env!("CARGO_BIN_EXE_actionc-emit"),
            &["--profile", "modern", "--backend", "mir6502", "-O2", dump],
        );
    }
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
}
