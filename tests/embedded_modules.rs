use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use actionc::ast::{FundType, SourceUnitKind, Visibility};
use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
use actionc::includes::{ModuleLoadOptions, load_compilation};
use actionc::semantic::ir::{self, SemExprKind, SemItem, SemLiteral};
use actionc::semantic::{SymbolClass, SymbolId, ValueTypeBase, analyze_compilation};

static NEXT_TEMP_DIR: AtomicU64 = AtomicU64::new(0);

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        let sequence = NEXT_TEMP_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "actionc-embedded-modules-{}-{sequence}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create embedded-module test directory");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn source(&self, name: &str, source: &str) -> PathBuf {
        let path = self.path().join(name);
        fs::write(&path, source).expect("write Action source");
        path
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn sio_source(temp: &TestDir) -> PathBuf {
    temp.source(
        "sio.act",
        r#"MODULE SIO_CLIENT
USE ATARI.SIO AS SIO
BYTE status
PROC Main()
  SIO.Request request
  request.device=$71 request.unit=2 request.command=$43 request.timeout=15
  request.aux.word=0 request.phase=SIO.Transfer.NO_DATA
  LET result=SIO.Execute(request)
  CASE result OF
  WHEN SIO.Result.OK THEN
    status=1
  WHEN SIO.Result.ERROR(code) THEN
    status=code
  ESAC
RETURN
ENDMODULE
"#,
    )
}

#[atari_test::case]
fn sio_constants_are_typed_public_and_load_without_parent_implementations() {
    let temp = TestDir::new();
    let source = temp.source(
        "sio-constants.act",
        r#"MODULE SIO_CONSTANTS
USE ATARI.SIO.DEVICES AS DEV
USE ATARI.SIO.DISK.COMMANDS AS DISK
USE ATARI.FUJINET.NET.COMMANDS AS NET
BYTE value
PROC Main()
  value=DEV.DISK value=DEV.PRINTER value=DEV.FUJINET value=DEV.FUJINET_NETWORK
  value=DISK.READ value=DISK.WRITE value=DISK.WRITE_VERIFY value=DISK.STATUS
  value=NET.OPEN value=NET.CLOSE value=NET.READ value=NET.WRITE value=NET.STATUS value=NET.SET_TRANSLATION
RETURN
ENDMODULE
"#,
    );
    let loaded = load_compilation(&source, &ModuleLoadOptions::default()).unwrap();
    for parent in ["ATARI.SIO", "ATARI.SIO.DISK", "ATARI.FUJINET.NET"] {
        assert!(
            !loaded
                .modules
                .iter()
                .any(|m| m.origin.to_string() == format!("<embedded:{parent}>"))
        );
    }
    let model = analyze_compilation(&loaded).unwrap();
    for (module, constants) in [
        (
            "ATARI.SIO.DEVICES",
            vec![
                ("DISK", 0x31),
                ("PRINTER", 0x40),
                ("FUJINET", 0x70),
                ("FUJINET_NETWORK", 0x71),
            ],
        ),
        (
            "ATARI.SIO.DISK.COMMANDS",
            vec![
                ("READ", 0x52),
                ("WRITE", 0x50),
                ("WRITE_VERIFY", 0x57),
                ("STATUS", 0x53),
            ],
        ),
        (
            "ATARI.FUJINET.NET.COMMANDS",
            vec![
                ("OPEN", 0x4F),
                ("CLOSE", 0x43),
                ("READ", 0x52),
                ("WRITE", 0x57),
                ("STATUS", 0x53),
                ("SET_TRANSLATION", 0x54),
            ],
        ),
    ] {
        for (name, expected) in constants {
            let qualified = format!("{module}.{name}");
            let (id, symbol) = model
                .symbols
                .symbols
                .iter()
                .enumerate()
                .find(|(_, s)| s.qualified_name == qualified)
                .unwrap();
            assert_eq!(symbol.visibility, Visibility::Public);
            assert_eq!(symbol.class, SymbolClass::Const);
            assert!(matches!(
                symbol.ty.as_ref().map(|t| &t.base),
                Some(ValueTypeBase::Fund(FundType::Byte))
            ));
            assert_eq!(model.constants[&SymbolId(id)].bits, expected);
        }
    }
    for mode in [
        CompileMode::Compatibility,
        CompileMode::Optimized,
        CompileMode::Mir6502,
    ] {
        for runtime in atari_test::runtimes!(Runtime) {
            let output = compile_file(
                &source,
                &CompileOptions::for_mode(mode).with_runtime(runtime),
            )
            .unwrap();
            assert_eq!(
                count_instruction(output.object_bytes(), &[0x20, 0x59, 0xE4]),
                0
            );
        }
    }
}

#[test]
fn sio_private_os_overlay_has_exact_atari_layout_and_public_status_constants() {
    let temp = TestDir::new();
    let source = sio_source(&temp);
    let loaded = load_compilation(&source, &ModuleLoadOptions::default()).unwrap();
    let model = actionc::semantic::analyze_compilation_with_options(
        &loaded,
        actionc::semantic::SemanticOptions::modern(),
    )
    .unwrap();
    let fields = model.layout.record_for_name("ATARI.SIO.DcbFields").unwrap();
    assert_eq!(fields.size, 12);
    assert_eq!(
        fields
            .fields
            .iter()
            .map(|f| (f.offset, f.size))
            .collect::<Vec<_>>(),
        [
            (0, 1),
            (1, 1),
            (2, 1),
            (3, 1),
            (4, 2),
            (6, 1),
            (7, 1),
            (8, 2),
            (10, 2)
        ]
    );
    let image = model.layout.record_for_name("ATARI.SIO.DcbImage").unwrap();
    assert_eq!(image.kind, actionc::semantic::AggregateKind::Union);
    assert_eq!((image.size, image.alignment), (12, 1));
    assert!(image.fields.iter().all(|f| f.offset == 0 && f.size == 12));
    for (name, expected) in [
        ("SUCCESS", 1),
        ("BREAK_ABORT", 128),
        ("TIMEOUT", 138),
        ("NAK", 139),
        ("FRAMING_ERROR", 140),
        ("OVERRUN", 142),
        ("CHECKSUM_ERROR", 143),
        ("DEVICE_ERROR", 144),
    ] {
        let qualified = format!("ATARI.SIO.{name}");
        let (id, symbol) = model
            .symbols
            .symbols
            .iter()
            .enumerate()
            .find(|(_, s)| s.qualified_name == qualified)
            .unwrap();
        assert_eq!(symbol.visibility, Visibility::Public);
        assert!(matches!(
            symbol.ty.as_ref().map(|t| &t.base),
            Some(ValueTypeBase::Fund(FundType::Byte))
        ));
        assert_eq!(model.constants[&SymbolId(id)].bits, expected);
    }
    for name in ["dcb", "DcbFields", "DcbImage", "OsSio"] {
        let qualified = format!("ATARI.SIO.{name}");
        let symbol = model
            .symbols
            .symbols
            .iter()
            .find(|s| s.qualified_name == qualified)
            .unwrap();
        assert_ne!(symbol.visibility, Visibility::Public);
        if name == "dcb" {
            assert!(symbol.is_volatile);
        }
    }
}

#[test]
fn sio_transport_requires_modern_atari_execution() {
    let temp = TestDir::new();
    let source = sio_source(&temp);
    let error = compile_file(
        &source,
        &CompileOptions::for_mode(CompileMode::Compatibility),
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("not enabled"), "{error}");
    let error = actionc::compiler::native::compile_file(&source, &Default::default())
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("absolute routine entry requires a target adapter"),
        "{error}"
    );
}

#[atari_test::case]
fn sio_sample_compiles_in_all_advertised_modes() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/sio/read-sector.act");
    for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
        for runtime in atari_test::runtimes!(Runtime) {
            compile_file(
                &source,
                &CompileOptions::for_mode(mode).with_runtime(runtime),
            )
            .unwrap();
        }
    }
}

#[atari_test::case]
fn unused_wide_sys_interfaces_do_not_require_mir6502() {
    let temp = TestDir::new();
    let source = temp.source("sys-narrow.act", "MODULE TEST USE SYS PROC Main() SYS.PrintCE(42) RETURN ENDMODULE");
    for mode in [CompileMode::Compatibility, CompileMode::Optimized, CompileMode::Mir6502] {
        for runtime in atari_test::runtimes!(Runtime) {
            compile_file(&source, &CompileOptions::for_mode(mode).with_runtime(runtime)).unwrap();
        }
    }
}

#[atari_test::case]
fn classic_supports_used_wide_sys_abis_even_with_narrow_arguments() {
    let temp = TestDir::new();
    for call in ["SYS.PrintLC(1)", "SYS.StrLI(1,text)", "value=SYS.ValLC(text)"] {
        let source = temp.source("sys-wide.act", &format!(
            "MODULE TEST USE SYS STRING text(12) CARD value PROC Main() {call} RETURN ENDMODULE"
        ));
        for mode in [CompileMode::Compatibility, CompileMode::Optimized] {
            for runtime in atari_test::runtimes!(Runtime) {
                compile_file(&source, &CompileOptions::for_mode(mode).with_runtime(runtime)).unwrap();
            }
        }
        let output = Command::new(env!("CARGO_BIN_EXE_actionc-emit"))
            .args(["--profile", "modern", "--backend", "classic", "--emit-code"])
            .arg(&source).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    }
}

#[test]
fn long_io_names_do_not_change_the_compatibility_prelude() {
    let temp = TestDir::new();
    let source = temp.source("user-long-name.act", "CARD FUNC ValLC(CARD n) RETURN(n) PROC PrintLC(CARD n) PrintCE(n) RETURN PROC Main() CARD value value=ValLC(42) PrintLC(value) RETURN");
    for mode in [CompileMode::Compatibility, CompileMode::Optimized] {
        compile_file(&source, &CompileOptions::for_mode(mode)).unwrap();
    }
}

fn hardware_source(temp: &TestDir) -> PathBuf {
    temp.source(
        "hardware.act",
        r#"MODULE HARDWARE.TEST
USE ATARI.ANTIC
USE ATARI.GTIA
USE ATARI.OS
USE ATARI.POKEY
USE ATARI.PIA
USE ATARI.VBXE

BYTE sink

PROC Main()
  sink=ANTIC.VCOUNT
  ANTIC.DMACTL=sink
  GTIA.COLBAK=sink
  OS.SDLST=$3456
  sink=OS.STICK0
  sink=OS.STRIG0
  POKEY.AUDF1=sink
  PIA.PORTA=sink
  sink=VBXE.D6_REGS(VBXE.REG_CORE_REVISION)
RETURN
ENDMODULE
"#,
    )
}

fn count_instruction(bytes: &[u8], instruction: &[u8]) -> usize {
    bytes
        .windows(instruction.len())
        .filter(|candidate| *candidate == instruction)
        .count()
}

#[test]
fn embedded_atari_registers_compile_with_exact_volatile_accesses_in_all_modes() {
    let temp = TestDir::new();
    let source = hardware_source(&temp);

    for mode in [
        CompileMode::Compatibility,
        CompileMode::Optimized,
        CompileMode::Mir6502,
    ] {
        let compiled = compile_file(&source, &CompileOptions::for_mode(mode))
            .unwrap_or_else(|error| panic!("compile embedded modules in {mode:?}: {error}"));
        let bytes = compiled.object_bytes();

        for (name, instruction) in [
            ("ANTIC.VCOUNT read", [0xAD, 0x0B, 0xD4]),
            ("ANTIC.DMACTL write", [0x8D, 0x00, 0xD4]),
            ("GTIA.COLBAK write", [0x8D, 0x1A, 0xD0]),
            ("OS.STICK0 read", [0xAD, 0x78, 0x02]),
            ("OS.STRIG0 read", [0xAD, 0x84, 0x02]),
            ("POKEY.AUDF1 write", [0x8D, 0x00, 0xD2]),
            ("PIA.PORTA write", [0x8D, 0x00, 0xD3]),
        ] {
            assert_eq!(
                count_instruction(bytes, &instruction),
                1,
                "{mode:?} must issue exactly one {name}: {bytes:02X?}"
            );
        }
        assert!(
            bytes.windows(3).any(|bytes| bytes == [0x8D, 0x30, 0x02]),
            "{mode:?} must write the low byte of OS.SDLST"
        );
        assert!(
            bytes.windows(3).any(|bytes| bytes == [0x8D, 0x31, 0x02]),
            "{mode:?} must write the high byte of OS.SDLST"
        );
        assert!(
            count_instruction(bytes, &[0xAD, 0x40, 0xD6]) >= 1,
            "{mode:?} must read VBXE's D6 core revision register"
        );
    }
}

#[test]
fn embedded_pokey_stereo_probe_is_opt_in() {
    let temp = TestDir::new();
    for (name, value, writes) in [("mono", "0", 0), ("probe", "POKEY.DetectStereo()", 2)] {
        let source = temp.source(
            &format!("{name}.act"),
            &format!(
                "MODULE SOUND USE ATARI.POKEY VOLATILE BYTE result=$0600 \
                 PROC Main() result={value} RETURN ENDMODULE"
            ),
        );
        for mode in [CompileMode::Mir6502, CompileMode::Optimized] {
            let options = CompileOptions::for_mode(mode).with_runtime(Runtime::Standalone);
            let compiled = compile_file(&source, &options).unwrap();
            assert_eq!(
                count_instruction(compiled.object_bytes(), &[0x8D, 0x1F, 0xD2]),
                writes,
                "{name} {mode:?} writes to second SKCTL"
            );
        }
    }
}

#[test]
fn native_real_square_root_compiles_with_both_backends() {
    let temp = TestDir::new();
    let source = temp.source(
        "real-square-root.act",
        r#"MODULE REAL_SQUARE_ROOT_TEST
USE ATARI.REAL AS FPP

REAL input,result

PROC Main()
  input=0
  FPP.Sqrt(@input,@result)
  input=1
  FPP.Sqrt(@input,@result)
  input=2
  FPP.Sqrt(@input,@result)
  input=4
  FPP.Sqrt(@input,@result)
  input=0.0001
  FPP.Sqrt(@input,@result)
  input=10000
  FPP.Sqrt(@input,@result)
RETURN

ENDMODULE
"#,
    );

    for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
        compile_file(&source, &CompileOptions::for_mode(mode))
            .unwrap_or_else(|error| panic!("compile native REAL square root in {mode:?}: {error}"));
    }
}

#[test]
fn portable_math_constants_compile_with_both_backends() {
    let temp = TestDir::new();
    let source = temp.source(
        "math-constants.act",
        r#"MODULE MATH_CONSTANTS_TEST
USE MATH

REAL value

PROC Main()
  value=MATH.Pi
  value=MATH.HalfPi
  value=MATH.QuarterPi
  value=MATH.TwoPi
  value=MATH.E
  value=MATH.Ln2
  value=MATH.Ln10
  value=MATH.Log2E
  value=MATH.Log10E
  value=MATH.Sqrt2
  value=MATH.InvSqrt2
  value=MATH.DegToRad
  value=MATH.RadToDeg
RETURN

ENDMODULE
"#,
    );

    for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
        compile_file(&source, &CompileOptions::for_mode(mode))
            .unwrap_or_else(|error| panic!("compile MATH constants in {mode:?}: {error}"));
    }
}

#[atari_test::case]
fn classic_standalone_keeps_the_last_root_proc_as_the_run_address() {
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/modules/native-real-library.act");
    let compiled = compile_file(
        &source,
        &CompileOptions::for_mode(CompileMode::Optimized).with_runtime(Runtime::Standalone),
    )
    .expect("compile named standalone REAL library sample");
    let listing = compiled.source_listing();
    let entry_header = listing
        .lines()
        .find(|line| {
            line.starts_with("; ===== PROC NATIVE_REAL_LIBRARY.Main $") && line.contains(" entry $")
        })
        .expect("last root PROC listing header");
    let entry = entry_header
        .split(" entry $")
        .nth(1)
        .and_then(|tail| tail.split_whitespace().next())
        .and_then(|hex| u16::from_str_radix(hex, 16).ok())
        .expect("last root PROC entry address");

    assert_eq!(compiled.run_address(), entry);
}

#[atari_test::case]
fn sys_misc_routines_compile_standalone_with_both_backends() {
    let temp = TestDir::new();
    let source = temp.source(
        "sys-misc.act",
        r#"MODULE SYS_MISC_TEST
USE SYS

BYTE byteValue
CARD cardValue

PROC Main()
  byteValue=SYS.Rand(10)
  SYS.Sound(0,0,0,0)
  SYS.SndRst()
  byteValue=SYS.Paddle(0)
  byteValue=SYS.PTrig(0)
  byteValue=SYS.Stick(0)
  byteValue=SYS.STrig(0)
  byteValue=SYS.Peek($D20A)
  cardValue=SYS.PeekC($D20A)
  SYS.Poke($D01A,0)
  SYS.PokeC($0230,$4000)
RETURN

ENDMODULE
"#,
    );

    for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
        let options = CompileOptions::for_mode(mode).with_runtime(Runtime::Standalone);
        compile_file(&source, &options)
            .unwrap_or_else(|error| panic!("compile standalone SYS misc in {mode:?}: {error}"));
    }
}

#[atari_test::case]
fn sys_graphics_routines_link_cross_unit_standalone_dependencies() {
    let temp = TestDir::new();
    let source = temp.source(
        "sys-graphics.act",
        r#"MODULE SYS_GRAPHICS_TEST
USE SYS

BYTE pixel

PROC Main()
  SYS.Graphics(8)
  SYS.Position(10,20)
  SYS.DrawTo(30,40)
  pixel=SYS.Locate(10,20)
  SYS.COLOR=2
  SYS.Plot(10,20)
  pixel=SYS.COLOR
  SYS.SetColor(0,8,6)
  SYS.Fill(30,40)
RETURN

ENDMODULE
"#,
    );

    for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
        let options = CompileOptions::for_mode(mode).with_runtime(Runtime::Standalone);
        let compiled = compile_file(&source, &options)
            .unwrap_or_else(|error| panic!("compile standalone SYS graphics in {mode:?}: {error}"));
        let bytes = compiled.object_bytes();
        assert!(
            bytes.windows(3).any(|bytes| bytes == [0x8D, 0xFD, 0x02]),
            "{mode:?} must store SYS.COLOR at $02FD"
        );
        assert!(
            bytes.windows(3).any(|bytes| bytes == [0xAD, 0xFD, 0x02]),
            "{mode:?} must load SYS.COLOR from $02FD"
        );
    }
}

#[atari_test::case]
fn sys_io_routines_compile_with_both_runtimes_and_backends() {
    let temp = TestDir::new();
    let source = temp.source(
        "sys-io.act",
        r#"MODULE SYS_IO_TEST
USE SYS

STRING fileName(0)="E:"
STRING text(0)="TEST"
STRING input(40)
CHAR value
CARD sector
BYTE offset
BYTE byteValue
CARD cardValue
INT intValue
REAL realValue

PROC Main()
  SYS.Put('A)
  SYS.PutE()
  SYS.PutD(0,'A)
  SYS.PutDE(0)
  SYS.Print(text)
  SYS.PrintE(text)
  SYS.PrintD(0,text)
  SYS.PrintDE(0,text)
  SYS.PrintF(text,cardValue)
  PrintF(text,cardValue)
  SYS.PrintH(cardValue)
  PrintH(cardValue)
  value=SYS.GetD(0)
  SYS.InputS(input)
  SYS.InputSD(0,input)
  SYS.InputMD(0,input,39)
  SYS.InputD(0,input)
  InputD(0,input)
  SYS.Open(1,fileName,4,0)
  SYS.Close(1)
  SYS.XIO(1,0,0,0,0,text)
  SYS.Note(1,@sector,@offset)
  SYS.Point(1,sector,offset)
  SYS.PrintB(byteValue)
  SYS.PrintBE(byteValue)
  SYS.PrintBD(0,byteValue)
  SYS.PrintBDE(0,byteValue)
  PrintBDE(0,byteValue)
  SYS.PrintC(cardValue)
  SYS.PrintCE(cardValue)
  SYS.PrintCD(0,cardValue)
  SYS.PrintCDE(0,cardValue)
  SYS.PrintI(intValue)
  SYS.PrintIE(intValue)
  SYS.PrintID(0,intValue)
  SYS.PrintIDE(0,intValue)
  byteValue=SYS.InputB()
  byteValue=SYS.InputBD(0)
  cardValue=SYS.InputC()
  cardValue=SYS.InputCD(0)
  intValue=SYS.InputI()
  intValue=SYS.InputID(0)
  byteValue=SYS.ValB(text)
  cardValue=SYS.ValC(text)
  intValue=SYS.ValI(text)
  SYS.StrR(@realValue,text)
  SYS.ValR(text,@realValue)
  SYS.PrintR(@realValue)
  SYS.PrintRE(@realValue)
  SYS.PrintRD(0,@realValue)
  SYS.PrintRDE(0,@realValue)
  SYS.InputR(@realValue)
  SYS.InputRD(0,@realValue)
RETURN

ENDMODULE
"#,
    );

    for runtime in atari_test::runtimes!(Runtime) {
        for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
            let options = CompileOptions::for_mode(mode).with_runtime(runtime);
            compile_file(&source, &options)
                .unwrap_or_else(|error| panic!("compile {runtime:?} SYS I/O in {mode:?}: {error}"));
        }
    }
}

#[test]
fn real_sys_extensions_do_not_claim_legacy_unqualified_names() {
    let temp = TestDir::new();
    let source = temp.source(
        "legacy-strr.act",
        r#"PROC StrR()
RETURN

PROC Main()
  StrR()
RETURN
"#,
    );

    compile_file(
        &source,
        &CompileOptions::for_mode(CompileMode::Compatibility),
    )
    .expect("legacy source may keep its own unqualified StrR");
}

#[test]
fn legacy_inputd_and_printbde_use_the_verified_cartridge_entries() {
    let temp = TestDir::new();
    let source = temp.source(
        "legacy-inputd.act",
        r#"STRING input(40)

PROC Main()
  InputD(0,input)
  PrintBDE(0,1)
RETURN
"#,
    );

    for mode in [
        CompileMode::Compatibility,
        CompileMode::Optimized,
        CompileMode::Mir6502,
    ] {
        let options = CompileOptions::for_mode(mode).with_runtime(Runtime::ActionCart);
        let compiled = compile_file(&source, &options)
            .unwrap_or_else(|error| panic!("compile legacy cartridge I/O in {mode:?}: {error}"));
        let bytes = compiled.object_bytes();
        assert!(
            bytes.windows(3).any(|bytes| bytes == [0x20, 0xA7, 0xA4]),
            "{mode:?} must call the verified InputD entry at $A4A7"
        );
        assert!(
            bytes
                .windows(3)
                .any(|bytes| { matches!(bytes, [0x20 | 0x4C, 0x08, 0xA5]) }),
            "{mode:?} must call or tail-call the verified PrintBDE entry at $A508"
        );
    }
}

fn implicit_sys_source(named: bool) -> &'static str {
    if named {
        r#"MODULE IMPLICIT_SYS_TEST

BYTE ARRAY buffer(8)
BYTE ARRAY left="A",right="B"
STRING input(40)
BYTE byteValue
CARD cardValue
INT comparison
INT intValue

PROC Main()
  Zero(buffer,8)
  byteValue=Rand(10)
  comparison=SCompare(left,right)
  Position(10,20)
  InputD(0,input)
  PrintBDE(0,byteValue)
  PrintF(input,cardValue)
  PrintH(cardValue)
  StrB(byteValue,input)
  StrC(cardValue,input)
  StrI(intValue,input)
  Error(1)
  Break()
RETURN

ENDMODULE
"#
    } else {
        r#"BYTE ARRAY buffer(8)
BYTE ARRAY left="A",right="B"
STRING input(40)
BYTE byteValue
CARD cardValue
INT comparison
INT intValue

PROC Main()
  Zero(buffer,8)
  byteValue=Rand(10)
  comparison=SCompare(left,right)
  Position(10,20)
  InputD(0,input)
  PrintBDE(0,byteValue)
  PrintF(input,cardValue)
  PrintH(cardValue)
  StrB(byteValue,input)
  StrC(cardValue,input)
  StrI(intValue,input)
  Error(1)
  Break()
RETURN
"#
    }
}

#[atari_test::case]
fn implicit_sys_compatibility_aliases_compile_in_all_backend_runtime_pairs() {
    let temp = TestDir::new();
    for (name, named) in [("legacy.act", false), ("named.act", true)] {
        let source = temp.source(name, implicit_sys_source(named));
        for runtime in atari_test::runtimes!(Runtime) {
            for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
                let options = CompileOptions::for_mode(mode).with_runtime(runtime);
                let compiled = compile_file(&source, &options).unwrap_or_else(|error| {
                    panic!("compile implicit SYS source {name} in {mode:?}/{runtime:?}: {error}")
                });
                assert_eq!(compiled.runtime(), runtime);
                if named && runtime == Runtime::ActionCart && mode == CompileMode::Optimized {
                    for address in [
                        0x04CB, 0xA3CC, 0xA4A7, 0xA508, 0xA544, 0xA54C, 0xA55B, 0xA6AE, 0xA6F1,
                        0xA78A, 0xA7DA, 0xA864,
                    ] {
                        assert!(
                            compiled.object_bytes().windows(3).any(|bytes| {
                                matches!(bytes[0], 0x20 | 0x4C)
                                    && bytes[1] == (address & 0x00FF) as u8
                                    && bytes[2] == (address >> 8) as u8
                            }),
                            "named classic cart output calls or tail-calls resident address ${address:04X}"
                        );
                    }
                }
            }
        }
    }
}

#[atari_test::case]
fn layout_queries_fold_and_unqualified_aliases_remain_shadowable() {
    let temp = TestDir::new();
    let source = temp.source(
        "layout-queries.act",
        r#"MODULE LAYOUT_QUERY_TEST
USE SYS

TYPE Pair=[BYTE tag CARD word]
BYTE ARRAY values(7)
BYTE ARRAY SizeOf(2)=[11 12]
CARD a,b,c,d,e,f

CARD FUNC Elements(CARD value)
RETURN(value+1)

PROC Main()
  a=SizeOf(1)
  b=Elements(4)
  c=SYS.SizeOf(Pair)
  d=SYS.Elements(values)
  e=SYS.AlignOf(Pair)
  f=SYS.OffsetOf(Pair,word)
RETURN

ENDMODULE
"#,
    );

    for runtime in atari_test::runtimes!(Runtime) {
        for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
            compile_file(
                &source,
                &CompileOptions::for_mode(mode).with_runtime(runtime),
            )
            .unwrap_or_else(|error| {
                panic!("compile layout queries in {mode:?}/{runtime:?}: {error}")
            });
        }
    }

    let loaded =
        load_compilation(&source, &ModuleLoadOptions::default()).expect("load layout-query module");
    let model = analyze_compilation(&loaded).expect("analyze layout-query module");
    let semir = ir::lower_compilation(&loaded, &model);
    let printed = ir::format_program(&semir);
    assert!(!printed.contains("call SYS.SizeOf"));
    assert!(!printed.contains("call SYS.Elements"));
    assert!(!printed.contains("call SYS.AlignOf"));
    assert!(!printed.contains("call SYS.OffsetOf"));
}

#[test]
fn implicit_sys_public_routines_share_the_compatibility_symbol_ids() {
    let temp = TestDir::new();
    for (name, named) in [("legacy.act", false), ("named.act", true)] {
        let source = temp.source(name, implicit_sys_source(named));
        let loaded = load_compilation(&source, &ModuleLoadOptions::default())
            .unwrap_or_else(|diagnostics| panic!("load implicit SYS source: {diagnostics:#?}"));
        let model = analyze_compilation(&loaded)
            .unwrap_or_else(|diagnostics| panic!("analyze implicit SYS source: {diagnostics:#?}"));
        let sys = loaded
            .modules
            .iter()
            .find(|module| {
                module
                    .declared_path
                    .as_ref()
                    .is_some_and(|path| path.canonical_name() == "sys")
            })
            .expect("implicit SYS module");
        let source_scope = model
            .module(loaded.root)
            .map(|module| module.scope)
            .unwrap_or_else(|| model.symbols.global_scope());
        let builtin_scope = model.symbols.builtin_scope().expect("builtin scope");
        let public_routines = model
            .symbols
            .symbols
            .iter()
            .enumerate()
            .filter_map(|(index, symbol)| {
                (symbol.defining_module == Some(sys.id)
                    && symbol.visibility == Visibility::Public
                    && matches!(symbol.class, SymbolClass::Proc | SymbolClass::Func))
                .then_some((SymbolId(index), symbol))
            })
            .collect::<Vec<_>>();

        assert_eq!(public_routines.len(), 97, "complete SYS API");
        for (symbol_id, symbol) in public_routines {
            if matches!(
                symbol.name.to_ascii_uppercase().as_str(),
                "CHECKBREAK"
                    | "STRR"
                    | "VALR"
                    | "PRINTR"
                    | "PRINTRE"
                    | "PRINTRD"
                    | "PRINTRDE"
                    | "INPUTR"
                    | "INPUTRD"
                    | "STRLC" | "STRLI" | "VALLC" | "VALLI"
                    | "PRINTLC" | "PRINTLCE" | "PRINTLCD" | "PRINTLCDE"
                    | "PRINTLI" | "PRINTLIE" | "PRINTLID" | "PRINTLIDE"
                    | "INPUTLC" | "INPUTLCD" | "INPUTLI" | "INPUTLID"
            ) {
                assert!(
                    model
                        .symbols
                        .lookup_exact(builtin_scope, &symbol.name)
                        .is_none()
                );
                continue;
            }
            let alias = model
                .symbols
                .resolve_action_name(source_scope, &symbol.name)
                .unwrap_or_else(|| panic!("compatibility alias for SYS.{}", symbol.name));
            assert_eq!(
                alias.id,
                model
                    .symbols
                    .lookup_exact(builtin_scope, &symbol.name)
                    .unwrap()
            );
            assert_eq!(alias.id, symbol_id);
        }
    }
}

#[test]
fn mir6502_machine_blocks_resolve_resident_routines_through_sys_bindings() {
    let temp = TestDir::new();
    let source = temp.source("machine-sys.act", "PROC Main() [$20Break] RETURN\n");
    let options = CompileOptions::for_mode(CompileMode::Mir6502).with_runtime(Runtime::ActionCart);
    let compiled = compile_file(&source, &options)
        .expect("compile machine reference to the implicit SYS interface");

    assert!(
        compiled
            .object_bytes()
            .windows(3)
            .any(|bytes| bytes == [0x20, 0xDA, 0xA7]),
        "MIR6502 must bind the structured Break relocation through sys-cart.act"
    );

    compile_file(
        &source,
        &CompileOptions::for_mode(CompileMode::Mir6502).with_runtime(Runtime::Standalone),
    )
    .expect("link machine reference to the standalone SYS implementation");
}

#[test]
fn embedded_atari_interfaces_preserve_addresses_types_visibility_and_origins() {
    let temp = TestDir::new();
    let source = hardware_source(&temp);
    let loaded = load_compilation(&source, &ModuleLoadOptions::default())
        .expect("load embedded Atari modules");
    let model = analyze_compilation(&loaded).expect("analyze embedded Atari modules");
    let semir = ir::lower_compilation(&loaded, &model);

    for path in [
        "ATARI.ANTIC",
        "ATARI.GTIA",
        "ATARI.OS",
        "ATARI.POKEY",
        "ATARI.PIA",
        "ATARI.VBXE",
    ] {
        let module = loaded
            .modules
            .iter()
            .find(|module| match &module.program.source_kind {
                SourceUnitKind::Named(declaration) => declaration.path.display_name() == path,
                SourceUnitKind::Legacy => false,
            })
            .unwrap_or_else(|| panic!("loaded module {path}"));
        assert_eq!(module.origin.to_string(), format!("<embedded:{path}>"));
    }

    for (qualified_name, address, fund_type) in [
        ("ATARI.ANTIC.DLIST", 0xD402, FundType::Card),
        ("ATARI.GTIA.COLBAK", 0xD01A, FundType::Byte),
        ("ATARI.GTIA.M0PF", 0xD000, FundType::Byte),
        ("ATARI.GTIA.M1PF", 0xD001, FundType::Byte),
        ("ATARI.GTIA.M2PF", 0xD002, FundType::Byte),
        ("ATARI.GTIA.M3PF", 0xD003, FundType::Byte),
        ("ATARI.GTIA.P0PF", 0xD004, FundType::Byte),
        ("ATARI.GTIA.P1PF", 0xD005, FundType::Byte),
        ("ATARI.GTIA.P2PF", 0xD006, FundType::Byte),
        ("ATARI.GTIA.P3PF", 0xD007, FundType::Byte),
        ("ATARI.GTIA.M0PL", 0xD008, FundType::Byte),
        ("ATARI.GTIA.M1PL", 0xD009, FundType::Byte),
        ("ATARI.GTIA.M2PL", 0xD00A, FundType::Byte),
        ("ATARI.GTIA.M3PL", 0xD00B, FundType::Byte),
        ("ATARI.GTIA.P0PL", 0xD00C, FundType::Byte),
        ("ATARI.GTIA.P1PL", 0xD00D, FundType::Byte),
        ("ATARI.GTIA.P2PL", 0xD00E, FundType::Byte),
        ("ATARI.GTIA.P3PL", 0xD00F, FundType::Byte),
        ("ATARI.GTIA.TRIG0", 0xD010, FundType::Byte),
        ("ATARI.GTIA.TRIG1", 0xD011, FundType::Byte),
        ("ATARI.GTIA.TRIG2", 0xD012, FundType::Byte),
        ("ATARI.GTIA.TRIG3", 0xD013, FundType::Byte),
        ("ATARI.GTIA.PAL", 0xD014, FundType::Byte),
        ("ATARI.OS.RTCLOK", 0x0012, FundType::Byte),
        ("ATARI.OS.RTCLOK_MID", 0x0013, FundType::Byte),
        ("ATARI.OS.RTCLOK_LO", 0x0014, FundType::Byte),
        ("ATARI.OS.ATRACT", 0x004D, FundType::Byte),
        ("ATARI.OS.LMARGIN", 0x0052, FundType::Byte),
        ("ATARI.OS.RMARGIN", 0x0053, FundType::Byte),
        ("ATARI.OS.ROWCRS", 0x0054, FundType::Byte),
        ("ATARI.OS.COLCRS", 0x0055, FundType::Card),
        ("ATARI.OS.DINDEX", 0x0057, FundType::Byte),
        ("ATARI.OS.SAVMSC", 0x0058, FundType::Card),
        ("ATARI.OS.RAMTOP", 0x006A, FundType::Byte),
        ("ATARI.OS.VDSLST", 0x0200, FundType::Card),
        ("ATARI.OS.SDMCTL", 0x022F, FundType::Byte),
        ("ATARI.OS.SDLST", 0x0230, FundType::Card),
        ("ATARI.OS.GPRIOR", 0x026F, FundType::Byte),
        ("ATARI.OS.STICK0", 0x0278, FundType::Byte),
        ("ATARI.OS.STICK1", 0x0279, FundType::Byte),
        ("ATARI.OS.STICK2", 0x027A, FundType::Byte),
        ("ATARI.OS.STICK3", 0x027B, FundType::Byte),
        ("ATARI.OS.STRIG0", 0x0284, FundType::Byte),
        ("ATARI.OS.STRIG1", 0x0285, FundType::Byte),
        ("ATARI.OS.STRIG2", 0x0286, FundType::Byte),
        ("ATARI.OS.STRIG3", 0x0287, FundType::Byte),
        ("ATARI.OS.TXTROW", 0x0290, FundType::Byte),
        ("ATARI.OS.TXTCOL", 0x0291, FundType::Card),
        ("ATARI.OS.TINDEX", 0x0293, FundType::Byte),
        ("ATARI.OS.TXTMSC", 0x0294, FundType::Card),
        ("ATARI.OS.PCOLR0", 0x02C0, FundType::Byte),
        ("ATARI.OS.PCOLR1", 0x02C1, FundType::Byte),
        ("ATARI.OS.PCOLR2", 0x02C2, FundType::Byte),
        ("ATARI.OS.PCOLR3", 0x02C3, FundType::Byte),
        ("ATARI.OS.COLOR0", 0x02C4, FundType::Byte),
        ("ATARI.OS.COLOR1", 0x02C5, FundType::Byte),
        ("ATARI.OS.COLOR2", 0x02C6, FundType::Byte),
        ("ATARI.OS.COLOR3", 0x02C7, FundType::Byte),
        ("ATARI.OS.COLOR4", 0x02C8, FundType::Byte),
        ("ATARI.OS.CRSINH", 0x02F0, FundType::Byte),
        ("ATARI.OS.CHACT", 0x02F3, FundType::Byte),
        ("ATARI.OS.CHBAS", 0x02F4, FundType::Byte),
        ("ATARI.OS.CH", 0x02FC, FundType::Byte),
        ("ATARI.POKEY.RANDOM", 0xD20A, FundType::Byte),
        ("ATARI.PIA.PORTA", 0xD300, FundType::Byte),
        ("ATARI.PIA.DDRA", 0xD300, FundType::Byte),
        ("ATARI.PIA.DDRB", 0xD301, FundType::Byte),
    ] {
        let symbol = model
            .symbols
            .symbols
            .iter()
            .find(|symbol| symbol.qualified_name == qualified_name)
            .unwrap_or_else(|| panic!("semantic symbol {qualified_name}"));
        assert_eq!(symbol.class, SymbolClass::Var);
        assert_eq!(symbol.visibility, Visibility::Public);
        assert!(symbol.is_volatile);
        assert!(matches!(
            symbol.ty.as_ref().map(|ty| &ty.base),
            Some(ValueTypeBase::Fund(actual)) if *actual == fund_type
        ));

        let declaration = semir
            .modules
            .iter()
            .flat_map(|module| &module.items)
            .find_map(|item| match item {
                SemItem::Declaration(declaration)
                    if declaration.symbol.qualified_name == qualified_name =>
                {
                    Some(declaration)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("SemIR declaration {qualified_name}"));
        assert!(matches!(
            declaration.initializer.as_ref().map(|initializer| &initializer.kind),
            Some(SemExprKind::Literal(SemLiteral::Number(number)))
                if number.value == Some(address)
        ));
    }

    for (qualified_name, value) in [
        ("ATARI.ANTIC.CHACTL_REFLECT", 0x04),
        ("ATARI.ANTIC.MODE_2", 0x02),
        ("ATARI.ANTIC.MODE_F", 0x0F),
        ("ATARI.ANTIC.DL_HSCROL", 0x10),
        ("ATARI.ANTIC.BLANK_1", 0x00),
        ("ATARI.ANTIC.BLANK_8", 0x70),
        ("ATARI.ANTIC.NMI_DLI", 0x80),
        ("ATARI.GTIA.MODE_9", 0x40),
        ("ATARI.GTIA.PRIOR_FIFTH_PLAYER", 0x10),
        ("ATARI.GTIA.LATCH_TRIGGERS", 0x04),
        ("ATARI.GTIA.COLLISION_3", 0x08),
        ("ATARI.GTIA.TV_PAL", 0x01),
        ("ATARI.GTIA.CONSOL_START", 0x01),
        ("ATARI.POKEY.AUDC_VOLUME_MASK", 0x0F),
        ("ATARI.POKEY.AUDCTL_POLY9", 0x80),
        ("ATARI.POKEY.IRQ_TIMER4", 0x04),
        ("ATARI.POKEY.SKCTL_NORMAL", 0x03),
        ("ATARI.POKEY.KBCODE_MASK", 0x3F),
        ("ATARI.PIA.CONTROL_PORT_ACCESS", 0x04),
        ("ATARI.PIA.CONTROL_C2_HIGH", 0x38),
        ("ATARI.VBXE.REG_CORE_REVISION", 0x00),
        ("ATARI.VBXE.REG_MEMAC_BANK_SEL", 0x1F),
        ("ATARI.VBXE.VIDEO_XDL_ENABLE", 0x01),
        ("ATARI.VBXE.XDLC_LOW_RES", 0x20),
        ("ATARI.VBXE.MEMAC_SIZE_16K", 0x02),
    ] {
        let symbol_id = model
            .symbols
            .symbols
            .iter()
            .position(|symbol| symbol.qualified_name == qualified_name)
            .map(SymbolId)
            .unwrap_or_else(|| panic!("semantic constant {qualified_name}"));
        let symbol = &model.symbols.symbols[symbol_id.0];
        assert_eq!(symbol.class, SymbolClass::Const);
        assert_eq!(symbol.visibility, Visibility::Public);
        assert!(!symbol.is_volatile);
        assert_eq!(model.constants[&symbol_id].bits, value, "{qualified_name}");
    }
}

#[test]
fn module_derived_listing_is_byte_identical_across_compilations() {
    let temp = TestDir::new();
    let source = hardware_source(&temp);
    let options = CompileOptions::for_mode(CompileMode::Optimized);
    let first = compile_file(&source, &options).expect("first module compilation");
    let second = compile_file(&source, &options).expect("second module compilation");

    assert_eq!(first.object_bytes(), second.object_bytes());
    assert_eq!(first.source_listing(), second.source_listing());
    assert!(
        first
            .source_listing()
            .contains("global_ATARI_ANTIC_VCOUNT = $D40B")
    );

    let emit_map = || {
        let output = Command::new(env!("CARGO_BIN_EXE_actionc-emit"))
            .args(["--profile", "modern", "--backend", "classic", "--emit-map"])
            .arg(&source)
            .output()
            .expect("emit module-derived map");
        assert!(
            output.status.success(),
            "map emission failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output.stdout
    };
    let first_map = emit_map();
    let second_map = emit_map();
    assert_eq!(first_map, second_map);
    assert!(
        String::from_utf8(first_map)
            .expect("map is UTF-8")
            .contains("M_HARDWARE_TEST_MAIN_")
    );
}

#[test]
fn optimized_modes_select_only_reachable_user_module_routines() {
    let temp = TestDir::new();
    let library = temp.path().join("lib/util.act");
    fs::create_dir_all(library.parent().expect("library parent")).expect("create module directory");
    fs::write(
        &library,
        r#"MODULE LIB.UTIL
BYTE sink

PUBLIC PROC Used()
  Private()
RETURN

PROC Private()
  sink=1
RETURN

PROC Unused()
  sink=2
RETURN

ENDMODULE
"#,
    )
    .expect("write user module");
    let source = temp.source(
        "app.act",
        r#"MODULE APP
USE LIB.UTIL

PROC Main()
  UTIL.Used()
RETURN

ENDMODULE
"#,
    );

    for mode in [
        CompileMode::Compatibility,
        CompileMode::Optimized,
        CompileMode::Mir6502,
    ] {
        let compiled = compile_file(&source, &CompileOptions::for_mode(mode))
            .unwrap_or_else(|error| panic!("compile selected user module in {mode:?}: {error}"));
        let listing = compiled.source_listing();
        // Listings retain declaration spelling; check definitions so a call
        // reference alone cannot make a missing routine appear reachable.
        let defines = |label: &str| listing.lines().any(|line| line == label);
        assert!(
            defines("proc_LIB_UTIL_Used:"),
            "{mode:?} omitted the referenced user routine:\n{listing}"
        );
        assert!(
            defines("proc_LIB_UTIL_Private:"),
            "{mode:?} omitted a private transitive callee:\n{listing}"
        );
        let expects_unused = mode == CompileMode::Compatibility;
        assert!(
            defines("proc_LIB_UTIL_Unused:") == expects_unused,
            "{mode:?} has the wrong unreferenced-routine policy:\n{listing}"
        );
    }
}

#[atari_test::case]
fn copied_compiler_compiles_standalone_plasma_without_adjacent_support_files() {
    let temp = TestDir::new();
    let compiler_source = Path::new(env!("CARGO_BIN_EXE_actionc"));
    let compiler = temp.path().join(
        compiler_source
            .file_name()
            .expect("compiler executable has a file name"),
    );
    fs::copy(compiler_source, &compiler).expect("copy compiler executable");

    let sample_source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("samples")
        .join("demoscene")
        .join("plasma.act");
    let sample = temp.path().join("plasma.act");
    fs::copy(sample_source, &sample).expect("copy module sample");
    let output = temp.path().join("plasma.com");

    let result = Command::new(&compiler)
        .current_dir(temp.path())
        .args(["--mode", "mir6502", "--runtime", "standalone", "-o"])
        .arg(&output)
        .arg(&sample)
        .output()
        .expect("run copied compiler");
    assert!(
        result.status.success(),
        "copied compiler failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(output.exists());
    assert_eq!(
        fs::read_dir(temp.path())
            .expect("read copied compiler directory")
            .count(),
        3,
        "embedded modules must not be extracted beside the compiler"
    );
}

#[test]
fn fujinet_status_overlay_and_channel_have_the_documented_atari_layout() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/fujinet/http-fetch.act");
    let loaded = load_compilation(&source, &ModuleLoadOptions::default()).unwrap();
    let model = actionc::semantic::analyze_compilation_with_options(
        &loaded,
        actionc::semantic::SemanticOptions::modern(),
    )
    .unwrap();
    for (name, size, offsets) in [
        ("StatusFields", 4, vec![(0, 2), (2, 1), (3, 1)]),
        ("NetworkStatus", 4, vec![(0, 4), (0, 4)]),
        ("Channel", 6, vec![(0, 1), (1, 1), (2, 1), (3, 1), (4, 2)]),
    ] {
        let layout = model
            .layout
            .record_for_name(&format!("ATARI.FUJINET.NET.{name}"))
            .unwrap();
        assert_eq!(layout.size, size);
        assert_eq!(
            layout
                .fields
                .iter()
                .map(|f| (f.offset, f.size))
                .collect::<Vec<_>>(),
            offsets
        );
    }
    for (name, fund, bits) in [
        ("DEFAULT_TIMEOUT", FundType::Byte, 15),
        ("DEFAULT_CHUNK", FundType::Card, 256),
        ("READ_ONLY", FundType::Byte, 4),
        ("WRITE_ONLY", FundType::Byte, 8),
        ("READ_WRITE", FundType::Byte, 12),
        ("HTTP_GET", FundType::Byte, 12),
        ("HTTP_POST", FundType::Byte, 13),
        ("HTTP_PUT", FundType::Byte, 14),
        ("BINARY", FundType::Byte, 0),
        ("TRANSLATE_CR", FundType::Byte, 1),
        ("TRANSLATE_LF", FundType::Byte, 2),
        ("TRANSLATE_CRLF", FundType::Byte, 3),
        ("NETWORK_SUCCESS", FundType::Byte, 1),
        ("NETWORK_EOF", FundType::Byte, 136),
    ] {
        let (id, symbol) = model
            .symbols
            .symbols
            .iter()
            .enumerate()
            .find(|(_, s)| s.qualified_name == format!("ATARI.FUJINET.NET.{name}"))
            .unwrap();
        assert_eq!(symbol.visibility, Visibility::Public);
        assert_eq!(symbol.ty.as_ref().unwrap().base, ValueTypeBase::Fund(fund));
        assert_eq!(model.constants[&SymbolId(id)].bits, bits);
    }
}

#[atari_test::case]
fn fujinet_example_compiles_in_both_atari_backends_and_runtimes() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/fujinet/http-fetch.act");
    for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
        for runtime in atari_test::runtimes!(Runtime) {
            compile_file(
                &source,
                &CompileOptions::for_mode(mode).with_runtime(runtime),
            )
            .unwrap();
        }
    }
}

#[atari_test::case]
fn check_break_is_qualified_and_linked_only_on_use() {
    let dir = TestDir::new();
    let local = dir.source("legacy-check.act", "PROC CheckBreak() RETURN PROC Main() CheckBreak() RETURN");
    compile_file(&local, &CompileOptions::for_mode(CompileMode::Compatibility)).unwrap();
    let invalid = dir.source("arity.act", "MODULE App USE SYS PROC Main() SYS.CheckBreak(1) RETURN ENDMODULE");
    let unused = dir.source("empty.act", "MODULE App USE SYS PROC Main() RETURN ENDMODULE");
    let used = dir.source("used.act", "MODULE App USE SYS PROC Main() SYS.CheckBreak() RETURN ENDMODULE");
    for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
        for runtime in atari_test::runtimes!(Runtime).into_iter().rev() {
            let opts = CompileOptions::for_mode(mode).with_runtime(runtime);
            assert!(compile_file(&invalid, &opts).is_err());
            for (file, wanted) in [(&unused, false), (&used, true)] {
                let image = compile_file(file, &opts).unwrap();
                // LDA BRKKEY / BNE / INC BRKKEY / JMP
                assert_eq!(image.object_bytes().windows(7)
                    .filter(|b| *b == [0xa5,0x11,0xd0,5,0xe6,0x11,0x4c]).count(), usize::from(wanted));
            }
        }
    }
}

#[atari_test::case]
fn option_result_copied_compiler_builds_independent_and_combined_clients() {
    let dir = TestDir::new();
    let original = Path::new(env!("CARGO_BIN_EXE_actionc"));
    let compiler = dir.path().join(original.file_name().unwrap());
    fs::copy(original, &compiler).unwrap();
    let build_mode = |mode: &str, uses: &str, body: &str| {
        dir.source(
            "main.act",
            &format!("MODULE CLIENT\nUSE SYS\n{uses}\nPROC Main()\n{body}\nRETURN\nENDMODULE"),
        );
        let output = Command::new(&compiler)
            .current_dir(dir.path())
            .args([
                "--mode",
                mode,
                "--runtime",
                "standalone",
                "-o",
                "main.xex",
                "main.act",
            ])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{uses}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let image = fs::read(dir.path().join("main.xex")).unwrap();
        assert!(!image.is_empty());
        image
    };
    let build = |uses, body| build_mode("mir6502", uses, body);
    let both = "USE OPTIONS AS O\nUSE RESULTS AS R";
    let baseline = build("", "SYS.PrintBE(1)");
    assert_eq!(build("USE RESULTS.TYPES AS RT", "SYS.PrintBE(1)"), baseline);
    build_mode(
        "optimized",
        "USE RESULTS.TYPES AS RT",
        "LET RT.Status<BYTE> status=.OK
        LET RT.Result<CARD,BYTE> item=.OK(512)
        CASE status OF
          WHEN .ERROR(e) THEN SYS.PrintBE(e)
          WHEN .OK THEN
            CASE item OF
              WHEN .ERROR(e) THEN SYS.PrintBE(e)
              WHEN .OK(n) THEN SYS.PrintCE(n)
            ESAC
        ESAC",
    );
    assert_eq!(
        build(both, "SYS.PrintBE(1)"),
        baseline,
        "unused imports changed the executable"
    );
    build(
        "USE OPTIONS AS O",
        "SYS.PrintBE(O.IsNone(O.Option<BYTE>.NONE))",
    );
    build(
        "USE RESULTS AS R",
        "SYS.PrintBE(R.IsError(R.Result<BYTE,BYTE>.ERROR(7)))",
    );
    build(
        both,
        "LET item=O.Option<BYTE>.SOME(0)
        LET value=R.Result<O.Option<BYTE>,BYTE>.OK(item)
        SYS.PrintBE(O.UnwrapOr(R.UnwrapOr(value,O.Option<BYTE>.NONE),99))",
    );
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
}

#[atari_test::case]
fn option_result_embedded_origins_precede_host_files() {
    let dir = TestDir::new();
    dir.source("options.act", "MODULE OPTIONS\nENDMODULE");
    dir.source("results.act", "MODULE RESULTS\nENDMODULE");
    fs::create_dir(dir.path().join("results")).unwrap();
    dir.source("results/types.act", "MODULE RESULTS.TYPES\nENDMODULE");
    let source = dir.source(
        "main.act",
        "MODULE CLIENT
        USE OPTIONS AS O
        USE RESULTS AS R
        PROC Main()
          LET value=O.IsNone(O.Option<BYTE>.NONE)
        RETURN
        ENDMODULE",
    );
    let loaded = load_compilation(&source, &ModuleLoadOptions::default()).unwrap();
    for name in ["OPTIONS", "RESULTS", "RESULTS.TYPES"] {
        assert!(
            loaded
                .modules
                .iter()
                .any(|m| m.origin.to_string() == format!("<embedded:{name}>"))
        );
    }
    let classic =
        CompileOptions::for_mode(CompileMode::Optimized).with_runtime(Runtime::Standalone);
    let error = compile_file(&source, &classic).unwrap_err();
    assert!(
        error.diagnostics().iter().any(|d| d
            .message
            .contains("generic routines require modern Atari MIR6502")),
        "{error:?}"
    );
}

#[atari_test::case]
fn cio_buffer_is_embedded_and_optional_for_channel_clients() {
    let dir = TestDir::new();
    let client = |imports: &str, body: &str| {
        dir.source(
            "main.act",
            &format!(
                "MODULE CLIENT USE ATARI.CIO {imports} USE SYS
             PROC Main() {body} RETURN ENDMODULE"
            ),
        )
    };
    let options = CompileOptions::for_mode(CompileMode::Mir6502).with_runtime(Runtime::Standalone);
    let channel = "LET ch=CIO.GetD(2)";
    let path = client("", channel);
    let modules = load_compilation(&path, &ModuleLoadOptions::default()).unwrap();
    let buffer = "<embedded:ATARI.CIO.BUFFER>";
    assert!(
        !modules
            .modules
            .iter()
            .any(|m| m.origin.to_string() == buffer)
    );
    let direct = compile_file(&path, &options).unwrap();
    let imports = "USE ATARI.CIO.BUFFER AS Buf";
    let unused = compile_file(client(imports, channel), &options).unwrap();
    assert_eq!(direct.object_bytes(), unused.object_bytes());
    assert!(
        !unused
            .source_listing()
            .contains("; ===== PROC ATARI.CIO.BUFFER.")
    );

    let source = client(
        imports,
        "Buf.Reader input
        Buf.InitReader(@input,2,0,0)
        CASE Buf.ReadByte(@input) OF
          WHEN .OK(b) THEN SYS.PrintBE(b)
          WHEN .ERROR(e) THEN SYS.PrintBE(BYTE(e))
        ESAC",
    );
    let clean = compile_file(&source, &options).unwrap();
    fs::create_dir_all(dir.path().join("atari/cio")).unwrap();
    dir.source("atari/cio/buffer.act", "MODULE ATARI.CIO.BUFFER ENDMODULE");
    let loaded = load_compilation(&source, &ModuleLoadOptions::default()).unwrap();
    assert!(
        loaded
            .modules
            .iter()
            .any(|m| m.origin.to_string() == buffer)
    );
    let model = actionc::semantic::analyze_compilation_with_options(
        &loaded,
        actionc::semantic::SemanticOptions::modern(),
    )
    .unwrap();
    for name in [
        "Reader",
        "InitReader",
        "ReadByte",
        "ReadBytes",
        "SkipBytes",
        "NextByte",
        "ReadExact",
        "SkipExact",
    ] {
        let retired = format!("ATARI.CIO.{name}");
        assert!(
            !model
                .symbols
                .symbols
                .iter()
                .any(|symbol| symbol.visibility == Visibility::Public
                    && symbol.qualified_name.eq_ignore_ascii_case(&retired)),
            "unexpected public export {retired}"
        );
    }
    let shadowed = compile_file(&source, &options).unwrap();
    assert_eq!(clean.object_bytes(), shadowed.object_bytes());
}
