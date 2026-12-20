//! Exercise the unmodified Toolkit demos with the inherited error handler.
use actionc::compiler::{CompileMode, CompileOptions, Runtime, compile_file};
use actionc_vm::{CompilerVm, CpuStep, RunRequest, StopReason, VmRunHooks, VmRunner};
use std::path::Path;

#[allow(dead_code)]
#[path = "support/fixed_point.rs"]
mod support;
#[allow(dead_code)]
#[path = "support/tn_symbols.rs"]
mod symbols;

const CIRCLES: usize = 16;

fn random_byte(seed: &mut u32) -> u8 {
    *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
    (*seed >> 24) as u8
}

fn expected_calls(demo: u8) -> Vec<(i32, i32, i32)> {
    let mut seed = 1;
    let mut rand = |limit: i32| (i32::from(random_byte(&mut seed)) * limit) >> 8;
    (0..CIRCLES)
        .map(|k| {
            if demo == 1 {
                (160, 80, 75 - 5 * k as i32)
            } else {
                let r = rand(30);
                (2 * rand(160 - r) + r, rand(160 - 2 * r) + r, r)
            }
        })
        .collect()
}

#[derive(Default)]
struct Drawing {
    circle: u16,
    plot: u16,
    rand: u16,
    seed: u32,
    return_to: Option<(u16, u8, u64)>,
    cycles: u64,
    calls: Vec<(i32, i32, i32)>,
    points: Vec<(i32, i32)>,
}

impl VmRunHooks for Drawing {
    type Error = String;

    fn before_step(&mut self, vm: &mut CompilerVm) -> Result<(), Self::Error> {
        let regs = vm.cpu().registers();
        let column = i32::from(u16::from_le_bytes([regs.a, regs.x]));
        let row = i32::from(regs.y);
        if regs.pc == self.circle {
            let ram = vm.bus().ram();
            assert_eq!(ram.read(0xa3), 0);
            assert_eq!(ram.read_word(0xa6), 1);
            self.calls
                .push((column, row, i32::from(ram.read_word(0xa4))));
            let pc = ram.read_word(0x101 + u16::from(regs.sp)) + 1;
            assert!(self.return_to.is_none());
            self.return_to = Some((pc, regs.sp + 2, vm.cpu().cycles()));
        } else if regs.pc == self.plot {
            self.points.push((column, row));
        } else if regs.pc == self.rand {
            // Vary POKEY RANDOM once per Rand invocation, independent of timing.
            vm.bus_mut().write(0xd20a, random_byte(&mut self.seed));
        }
        Ok(())
    }

    fn after_step(&mut self, vm: &CompilerVm, step: &CpuStep) -> Result<(), Self::Error> {
        if let Some((pc, stack, start)) = self.return_to
            && step.registers_after.pc == pc
        {
            assert_eq!(step.registers_after.sp, stack);
            self.cycles += vm.cpu().cycles() - start;
            self.return_to = None;
        }
        Ok(())
    }

    fn stop_reason(&self, _: &CompilerVm, step: &CpuStep) -> Option<StopReason> {
        (self.calls.len() == CIRCLES && self.return_to.is_none()).then_some(StopReason::PcReached {
            pc: step.registers_after.pc,
        })
    }
}

fn expected_points(calls: &[(i32, i32, i32)]) -> Vec<(i32, i32)> {
    let mut points = Vec::new();
    for &(x, y, radius) in calls {
        let (mut a, mut b) = (radius, 0);
        while b <= a {
            for (dx, dy) in [(a, b), (b, a)] {
                points.extend([
                    (x + dx, y + dy),
                    (x - dx, y + dy),
                    (x + dx, y - dy),
                    (x - dx, y - dy),
                ]);
            }
            // Choose the next point by its squared distance from the circle.
            b += 1;
            let error = |dx: i32| (dx * dx + b * b - radius * radius).abs();
            if error(a - 1) < error(a) {
                a -= 1;
            }
        }
    }
    points
}

#[test]
fn toolkit_circle_uses_the_inherited_handler_and_draws_the_expected_pixels() {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpora/toolkit/original/extracted");
    for demo in [1, 2] {
        let source = root.join(format!("CIRCLE.DM{demo}"));
        for runtime in [Runtime::ActionCart, Runtime::Standalone] {
            let options = CompileOptions::for_mode(CompileMode::Mir6502)
                .with_origin(0x3000)
                .with_runtime(runtime);
            let image = compile_file(&source, &options).unwrap();
            let listing = image.source_listing();
            for label in [
                "param_Circle_x",
                "param_Circle_y",
                "param_Circle_r",
                "param_Circle_c",
                "local_Circle_x1",
                "local_Circle_y1",
                "local_Circle_Phi",
                "local_Circle_Phiy",
            ] {
                let zp = listing
                    .lines()
                    .find_map(|line| line.strip_prefix(label)?.strip_prefix(" = $"))
                    .and_then(|hex| u16::from_str_radix(hex, 16).ok());
                assert!(zp.is_some_and(|p| p < 255), "{demo} {runtime:?} {label}");
            }
            let mut drawing = Drawing {
                circle: symbols::routine_address(&listing, "Circle"),
                plot: if runtime == Runtime::ActionCart {
                    0xa6c3
                } else {
                    symbols::routine_address(&listing, "ACTION.RUNTIME.RESIDENT::Plot")
                },
                rand: if runtime == Runtime::ActionCart || demo == 1 {
                    0xa6f1
                } else {
                    symbols::routine_address(&listing, "ACTION.RUNTIME.RESIDENT::Rand")
                },
                seed: 1,
                ..Default::default()
            };
            let (mut vm, profile) = support::vm_for(runtime);
            if runtime == Runtime::Standalone {
                vm.load_bundled_altirra_os().unwrap();
            }
            vm.load_atari_object_for_execution(profile, image.object_bytes())
                .unwrap();
            let outcome = VmRunner::new(vm)
                .run_with_hooks(
                    RunRequest {
                        max_steps: 5_000_000,
                        history_len: 4,
                        ..Default::default()
                    },
                    &mut drawing,
                )
                .unwrap();
            assert!(
                matches!(outcome.stop_reason(), StopReason::PcReached { .. }),
                "{:?}",
                outcome.report
            );
            let calls = expected_calls(demo);
            assert_eq!(drawing.calls, calls, "DM{demo} {runtime:?}");
            let expected = expected_points(&calls);
            assert_eq!(drawing.points.len(), expected.len());
            let mut pixels = vec![0u8; 320 * 192];
            for (actual, (x, y)) in drawing.points.iter().zip(expected) {
                assert_eq!(*actual, (x, y));
                pixels[(320 * y + x) as usize] = 1;
            }
            for y in 0..192u8 {
                for x in 0..320u16 {
                    assert_eq!(
                        outcome.vm.bus().graphics_pixel(x, y),
                        pixels[usize::from(y) * 320 + usize::from(x)],
                        "pixel ({x},{y})"
                    );
                }
            }
            println!(
                "DM{demo} {runtime:?} {} bytes, {} Circle cycles, {} points",
                image.object_bytes().len(),
                drawing.cycles,
                drawing.points.len()
            );
        }
    }
}
