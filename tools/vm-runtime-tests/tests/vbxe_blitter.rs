//! Exercise the embedded display and blitter APIs on the VM bus. Check the
//! hardware command bytes in local RAM independently of any blitter emulator.
use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
use actionc_vm::{CompilerVm, ExecutionProfile, RunRequest, StopReason, VmRunner};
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

#[atari_test::case]
fn sr320_flips_pages_and_submits_packed_fill_and_overlay_commands() {
    let source =
        Source(std::env::temp_dir().join(format!("actionc-vbxe-blit-{}.act", std::process::id())));
    std::fs::write(&source.0, PROGRAM).unwrap();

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
    }
}
