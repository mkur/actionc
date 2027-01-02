//! Run the intact samples and compare the bitmap at the same frame boundary
//! as ReAction c37919f. See samples/reaction/README.md for the input script.
use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
use actionc_vm::{CH_KEY_CODE, RTCLOK_LOW, SAVMSC_SCREEN_MEMORY_POINTER};
use std::path::Path;

#[allow(dead_code)]
#[path = "support/fixed_point.rs"]
mod support;
#[allow(dead_code)]
#[path = "support/tn_symbols.rs"]
mod symbols;

const SCREEN: u16 = 0x8000;
const END: u16 = SCREEN + 96 * 40;
const FRAMES: u32 = 120;

fn check(sample: &str, wait: &str, expected: u64) {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../samples/reaction")
        .join(sample);
    for mode in [CompileMode::Optimized, CompileMode::Mir6502] {
        for runtime in atari_test::runtimes!(Runtime) {
            let options = CompileOptions::for_mode(mode)
                .with_runtime(runtime)
                .with_origin(0x3000);
            let image = compile_file(&source, &options).unwrap();
            let listing = image.source_listing();
            let boundary = symbols::routine_address(&listing, wait);
            let start_key = (sample == "lander.act")
                .then(|| symbols::routine_address(&listing, "LANDER.AnyKey"));
            let (mut vm, profile) = support::vm_for(runtime);
            if runtime == Runtime::Standalone {
                vm.load_bundled_altirra_os().unwrap();
            }
            vm.load_atari_object_for_execution(profile, image.object_bytes())
                .unwrap();
            // The headless CIO screen does not allocate an ANTIC bitmap.
            let ram = vm.bus_mut().ram_mut();
            ram.write_word(SAVMSC_SCREEN_MEMORY_POINTER, SCREEN);
            ram.write(SCREEN - 1, 0x39);
            ram.write(END, 0x93);
            ram.write_word(RTCLOK_LOW - 1, 0x6600);
            ram.write(CH_KEY_CODE, 0xff);
            ram.write(0xd20f, 0xff); // No key held in SKSTAT.

            let mut frames = 0;
            let mut first = 0;
            let mut hash = 0xcbf29ce484222325_u64;
            for _ in 0..10_000_000 {
                let pc = vm.cpu().registers().pc;
                if Some(pc) == start_key {
                    assert_eq!(frames, 0);
                    vm.bus_mut().ram_mut().write(CH_KEY_CODE, 0x21);
                }
                if pc == boundary {
                    if frames == 0 {
                        first = vm.cpu().cycles();
                        assert_eq!(vm.bus().ram().read(0x03ab), 23); // Graphics 7+16
                    }
                    let ram = vm.bus().ram();
                    assert_eq!(ram.read(SCREEN - 1), 0x39);
                    assert_eq!(ram.read(END), 0x93);
                    // FNV-1a over the original packed bytes, including blank
                    // margins, erased sprites, terrain, floor and HUD.
                    for addr in SCREEN..END {
                        hash = (hash ^ u64::from(ram.read(addr))).wrapping_mul(0x100000001b3);
                    }
                    frames += 1;
                    if frames == FRAMES {
                        break;
                    }
                    if start_key.is_some() && frames <= 3 {
                        // Z, X and a short Space burn on the next three updates.
                        let key = [0x17, 0x16, 0x21][frames as usize - 1];
                        vm.bus_mut().ram_mut().write(CH_KEY_CODE, key);
                    }
                }
                vm.step_cpu().unwrap();
            }
            let lane = format!("{sample} {mode:?} {runtime:?}");
            assert_eq!(
                frames,
                FRAMES,
                "{lane} stopped at {:#06x}",
                vm.cpu().registers().pc
            );
            assert_eq!(hash, expected, "{lane}");
            eprintln!(
                "{lane}  XEX {} bytes  first frame {first} cycles  next {} updates {} cycles",
                image.object_bytes().len(),
                FRAMES - 1,
                vm.cpu().cycles() - first
            );
        }
    }
}

#[atari_test::case]
fn boing_matches_reaction_through_bounces_and_both_wall_turns() {
    check("boing.act", "BOING.WaitFrame", 0xb69c935a29564729);
}

#[atari_test::case]
fn lander_matches_reaction_during_flight_with_rotation_and_thrust() {
    check("lander.act", "LANDER.Wait", 0x45b7a4e33022eb07);
}
