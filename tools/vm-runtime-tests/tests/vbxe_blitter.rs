//! Exercise the embedded display and blitter APIs on the VM bus. Check the
//! hardware command bytes in local RAM independently of any blitter emulator.
use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
use actionc_vm::{CompilerVm, ExecutionProfile, RunOutcome, RunRequest, StopReason, VmRunner};
use std::path::PathBuf;
#[path = "support/vbxe.rs"]
mod vbxe;

const PROGRAM: &str = r#"
MODULE BLIT_TEST
USE ATARI.VBXE.SR320 AS Video
USE ATARI.VBXE.BLITTER AS Blit
VOLATILE Blit.Command ARRAY list(2)=Video.WINDOW_BASE+$100
PROC Done=$0700()

PROC Main()
  Blit.Wait()
  IF Video.Open(0,0,320) THEN RETURN FI
  IF Video.Open(1,0,319) THEN RETURN FI
  IF Video.Open(1,0,320)=0 THEN RETURN FI
  IF Video.Open(2,0,320) THEN RETURN FI
  Video.SelectColor(254)
  Video.RGB(17,34,51)
  Video.RGB(68,85,102)
  Video.Show()
  Video.Map(2)
  Video.Window(6)=$A5
  Video.SetBuffer(3,$1000)

  IF Blit.Prepare(@list(0),0,1,320,Blit.COPY) THEN RETURN FI
  IF Blit.Prepare(@list(0),513,1,320,Blit.COPY) THEN RETURN FI
  IF Blit.Fill(@list(0),320,257,320,1) THEN RETURN FI
  IF Blit.Fill(@list(0),512,256,512,$73)=0 THEN RETURN FI
  list(0).control=Blit.COPY%Blit.MORE
  list(0).dstBank=4
  IF Blit.Prepare(@list(1),16,12,320,Blit.OVERLAY)=0 THEN RETURN FI
  list(1).src=$1234
  list(1).srcBank=2
  list(1).dst=$CDEF
  list(1).dstBank=3
  Blit.Start(0,$100)
  Blit.Wait()
  Video.Close()
  Done()
RETURN
ENDMODULE
"#;

struct Source(PathBuf);
impl Drop for Source {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn run_program(name: &str, program: &str, check: impl Fn(u16, &vbxe::Vbxe, &RunOutcome)) {
    let source = Source(
        std::env::temp_dir().join(format!("actionc-vbxe-{name}-{}.act", std::process::id())),
    );
    std::fs::write(&source.0, program).unwrap();
    for (mode, base) in [
        (CompileMode::Mir6502, 0xD640),
        (CompileMode::Optimized, 0xD740),
    ] {
        let options = CompileOptions::for_mode(mode).with_runtime(Runtime::Standalone);
        let program = compile_file(&source.0, &options).unwrap();
        let mut vm = CompilerVm::default();
        vm.load_bundled_altirra_os().unwrap();
        vm.load_atari_object_for_execution(
            ExecutionProfile::StandaloneObject,
            program.object_bytes(),
        )
        .unwrap();
        vm.bus_mut().ram_mut().write(0x700, 0xEA);
        let mut card = vbxe::Vbxe::new(&mut vm, Some((base, 0x26)));
        let outcome = VmRunner::new(vm)
            .run_with_hooks(
                RunRequest {
                    max_steps: 100_000,
                    stop_after_pc: Some(0x700),
                    history_len: 8,
                },
                &mut card,
            )
            .unwrap();
        assert_eq!(
            outcome.stop_reason(),
            StopReason::PcReached { pc: 0x700 },
            "{mode:?} {:?}",
            outcome.report
        );
        check(base, &card, &outcome);
    }
}

#[atari_test::case]
fn sr320_flips_pages_and_submits_packed_fill_and_overlay_commands() {
    run_program("blit", PROGRAM, |base, card, outcome| {
        assert_eq!(
            &card.local[..16],
            &[
                0x24, 0, 23, 0x62, 8, 191, 0, 0x10, 3, 0x40, 1, 0x11, 0xFF, 0x24, 0x80, 23
            ]
        );
        assert_eq!(card.local[0x2006], 0xA5);
        assert_eq!(card.palettes[1][254..], [[17, 34, 51], [68, 85, 102]]);
        assert_eq!(
            &card.local[0x100..0x12A],
            &[
                0, 0, 0, 0, 2, 1, 0, 0, 4, 0, 2, 1, 255, 1, 255, 0, 0x73, 0, 0, 0, 8, 0x34, 0x12,
                2, 16, 0, 1, 0xEF, 0xCD, 3, 0x40, 1, 1, 15, 0, 11, 255, 0, 0, 0, 0, 1,
            ]
        );
        assert!(card.writes.windows(4).any(|w| w
            == [
                (base + 0x10, 0),
                (base + 0x11, 1),
                (base + 0x12, 0),
                (base + 0x13, 1)
            ]));
        assert_eq!(card.blitter_status_reads, [0, 2, 0]);
        assert_eq!(card.registers[0], 0);
        assert_eq!(&card.registers[0x1E..], &[0, 0]);
        assert_eq!(outcome.vm.bus().io().read(0xD301), Some(0xFD));
        assert_eq!(outcome.memory().read(0xA100), 0x5A);
    });
}

const FRAMEBUFFER: &str = r#"
MODULE FRAMEBUFFER_TEST
USE ATARI.VBXE.FRAMEBUFFER AS Video
PROC Done=$0700()

PROC Main()
  BYTE POINTER row
  IF Video.Init()=0 THEN RETURN FI
  IF Video.Init() THEN RETURN FI
  IF Video.RowAddress(192)#0 THEN RETURN FI
  Video.Clear($35)
  Video.FillRow(0,$41)
  Video.FillRow(95,$42)
  Video.FillRow(96,$43)
  Video.FillRow(191,$44)
  Video.FillRow(192,$FF)
  row=Video.RowAddress(15)
  row(319)=$A1
  row=Video.RowAddress(16)
  row(0)=$A2
  Video.Show()
  Video.Shutdown()
  Done()
RETURN
ENDMODULE
"#;

#[atari_test::case]
fn framebuffer_fills_across_64k_and_maps_only_requested_cpu_bands() {
    run_program("framebuffer", FRAMEBUFFER, |base, card, outcome| {
        assert_eq!(card.banks, [0, 4, 6].into_iter().collect());
        assert_eq!(card.blitter_status_reads, [0, 2, 0].repeat(6));
        for (y, row) in card.local[0x4000..0x1C000].chunks_exact(512).enumerate() {
            let color = match y {
                0 => 0x41,
                95 => 0x42,
                96 => 0x43,
                191 => 0x44,
                _ => 0x35,
            };
            let mut expected = [0xCC; 512];
            expected[..320].fill(color);
            if y == 15 {
                expected[319] = 0xA1;
            }
            if y == 16 {
                expected[0] = 0xA2;
            }
            assert_eq!(row, expected, "row {y}");
        }
        assert_eq!(card.local[0x1C000], 0xCC);
        assert_eq!(card.palettes, [[[0xCC; 3]; 256]; 4]);
        assert!(card.writes.contains(&(base, 5)));
        assert_eq!(card.registers[0], 0);
        assert_eq!(&card.registers[0x1E..], &[0, 0]);
        assert_eq!(outcome.vm.bus().io().read(0xD301), Some(0xFD));
        assert_eq!(outcome.memory().read(0xA000), 0x5A);
    });
}
