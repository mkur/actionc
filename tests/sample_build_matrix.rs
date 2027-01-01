use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use actionc::compiler::{CompileMode, CompileOptions, CompiledProgram, Runtime, compile_file};

const RUNAD: u16 = 0x02E2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BuildTier {
    Release,
    Experimental,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct BuildCase {
    tier: BuildTier,
    mode: CompileMode,
    runtime: Runtime,
    origin: Option<u16>,
    project_root: Option<&'static str>,
    module_paths: Vec<&'static str>,
    required_segment_start: Option<u16>,
    forbidden_ranges: Vec<(u16, u16)>,
    data_segments: &'static [(u16, u16)],
    program_range: Option<(u16, u16)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SampleRole {
    AmigaExecutable,
    Executable {
        builds: Vec<BuildCase>,
        mir6502_only_reason: Option<&'static str>,
    },
    Dependency { used_by: &'static [&'static str] },
    SourceOnly { reason: &'static str },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SampleSpec {
    path: &'static str,
    role: SampleRole,
}

fn release(mode: CompileMode, runtime: Runtime) -> BuildCase {
    BuildCase {
        tier: BuildTier::Release,
        mode,
        runtime,
        origin: None,
        project_root: None,
        module_paths: Vec::new(),
        required_segment_start: None,
        forbidden_ranges: Vec::new(),
        data_segments: &[],
        program_range: None,
    }
}

fn experimental(runtime: Runtime) -> BuildCase {
    BuildCase {
        tier: BuildTier::Experimental,
        ..release(CompileMode::Mir6502, runtime)
    }
}

impl BuildCase {
    fn at_origin(mut self, address: u16) -> Self {
        self.origin = Some(address);
        self.required_segment_start = Some(address);
        self
    }

    fn requiring_segment_start(mut self, address: u16) -> Self {
        self.required_segment_start = Some(address);
        self
    }

    fn with_data(mut self, segments: &'static [(u16, u16)]) -> Self {
        self.data_segments = segments;
        self
    }

    fn avoiding(mut self, start: u16, end: u16) -> Self {
        self.forbidden_ranges.push((start, end));
        self
    }

    fn fitting_in(mut self, start: u16, end: u16) -> Self {
        self.program_range = Some((start, end));
        self
    }
}

fn release_with_project_root(
    mode: CompileMode,
    runtime: Runtime,
    project_root: &'static str,
) -> BuildCase {
    BuildCase {
        project_root: Some(project_root),
        ..release(mode, runtime)
    }
}

fn release_with_module_path(
    mode: CompileMode,
    runtime: Runtime,
    module_path: &'static str,
) -> BuildCase {
    BuildCase {
        module_paths: vec![module_path],
        ..release(mode, runtime)
    }
}

fn experimental_with_project_root(runtime: Runtime, project_root: &'static str) -> BuildCase {
    BuildCase {
        project_root: Some(project_root),
        ..experimental(runtime)
    }
}

fn experimental_with_module_path(runtime: Runtime, module_path: &'static str) -> BuildCase {
    BuildCase {
        module_paths: vec![module_path],
        ..experimental(runtime)
    }
}

fn executable(path: &'static str, builds: Vec<BuildCase>) -> SampleSpec {
    SampleSpec {
        path,
        role: SampleRole::Executable {
            builds,
            mir6502_only_reason: None,
        },
    }
}

fn dependency(path: &'static str, used_by: &'static [&'static str]) -> SampleSpec {
    SampleSpec {
        path,
        role: SampleRole::Dependency { used_by },
    }
}

fn amiga(path: &'static str) -> SampleSpec {
    SampleSpec { path, role: SampleRole::AmigaExecutable }
}

fn source_only(path: &'static str, reason: &'static str) -> SampleSpec {
    SampleSpec {
        path,
        role: SampleRole::SourceOnly { reason },
    }
}

fn sample_catalog() -> Vec<SampleSpec> {
    use CompileMode::{Compatibility, Optimized};
    use Runtime::{ActionCart, Standalone};

    const PLASMA_DATA: &[(u16, u16)] = &[
        (0x5000, 0x51E6),
        (0x5400, 0x55E6),
        (0x6000, 0x60FF),
        (0x6100, 0x61FF),
        (0x6200, 0x62FF),
        (0x6400, 0x64FF),
    ];
    const BOBS_DATA: &[(u16, u16)] = &[
        (0x7000, 0x70CC),
        (0x7100, 0x727F),
        (0x7400, 0x74CC),
        (0x7800, 0x78CC),
        (0x7C00, 0x7CFF),
        (0x7D00, 0x7DFF),
        (0x7E00, 0x7EFF),
        (0x7F00, 0x7FFF),
    ];

    vec![
        executable(
            "samples/graphics/koala/high-level.act",
            vec![release(Optimized, ActionCart), release(Optimized, Standalone),
                experimental(ActionCart), experimental(Standalone)],
        ),
        dependency(
            "samples/graphics/koala/koala.act",
            &["samples/graphics/koala/high-level.act"],
        ),
        executable(
            "samples/graphics/koala/viewer.act",
            vec![release(Optimized, ActionCart), release(Optimized, Standalone),
                experimental(ActionCart), experimental(Standalone)],
        ),
        executable(
            "samples/graphics/mandelbrot/mbfixed-vbxe.act",
            vec![
                release_with_module_path(Optimized, Standalone, "samples/vbxe")
                    .avoiding(0xA000, 0xBFFF),
                experimental_with_module_path(Standalone, "samples/vbxe")
                    .avoiding(0xA000, 0xBFFF),
            ],
        ),
        dependency(
            "samples/graphics/mandelbrot/vbxe_palette.act",
            &["samples/graphics/mandelbrot/mbfixed-vbxe.act"],
        ),
        executable(
            "samples/graphics/mandelbrot/mbfixed.act",
            vec![release(Compatibility, ActionCart), release(Compatibility, Standalone),
                release(Optimized, ActionCart), release(Optimized, Standalone),
                experimental(ActionCart), experimental(Standalone)],
        ),
        executable(
            "samples/graphics/mandelbrot/probe.act",
            vec![release(Compatibility, ActionCart), release(Compatibility, Standalone),
                release(Optimized, ActionCart), release(Optimized, Standalone),
                experimental(ActionCart), experimental(Standalone)],
        ),
        dependency(
            "samples/graphics/mandelbrot/fractal/mandelbrot.act",
            &[
                "samples/graphics/mandelbrot/probe.act",
                "samples/graphics/mandelbrot/mbfixed.act",
                "samples/graphics/mandelbrot/mbfixed-vbxe.act",
            ],
        ),
        executable(
            "samples/fixed-point/q8_8.act",
            vec![
                release(Compatibility, ActionCart), release(Compatibility, Standalone),
                release(Optimized, ActionCart), release(Optimized, Standalone),
                experimental(ActionCart), experimental(Standalone),
            ],
        ),
        executable(
            "samples/long-integers/long-integers.act",
            vec![release(Compatibility, ActionCart), release(Compatibility, Standalone),
                release(Optimized, ActionCart), release(Optimized, Standalone),
                experimental(ActionCart), experimental(Standalone)],
        ),
        executable(
            "samples/enum-case.act",
            vec![release(Optimized, ActionCart), release(Optimized, Standalone), experimental(ActionCart), experimental(Standalone)],
        ),
        executable(
            "samples/sio/read-sector.act",
            vec![release(Optimized, ActionCart), release(Optimized, Standalone), experimental(ActionCart), experimental(Standalone)],
        ),
        executable(
            "samples/fujinet/http-fetch.act",
            vec![release(Optimized, ActionCart), release(Optimized, Standalone), experimental(ActionCart), experimental(Standalone)],
        ),
        executable(
            "samples/if-case-expressions.act",
            vec![release(Optimized, ActionCart), release(Optimized, Standalone), experimental(ActionCart), experimental(Standalone)],
        ),
        source_only(
            "samples/action-runtime/modern/ST.ACT",
            "library source fragment whose SYSBLK.ACT and SYSSTR.ACT inputs live outside the maintained sample tree",
        ),
        executable(
            "samples/atari-fuji-logo.act",
            vec![release(Compatibility, ActionCart)],
        ),
        dependency(
            "samples/benchmarks/bench/bsort.act",
            &[
                "samples/benchmarks/suite.act",
                "samples/benchmarks/suite-compat.act",
                "samples/benchmarks/suite-nongraphics.act",
            ],
        ),
        dependency(
            "samples/benchmarks/bench/chessboard.act",
            &[
                "samples/benchmarks/suite.act",
                "samples/benchmarks/suite-compat.act",
            ],
        ),
        dependency(
            "samples/benchmarks/bench/countdown_for.act",
            &[
                "samples/benchmarks/suite.act",
                "samples/benchmarks/suite-compat.act",
                "samples/benchmarks/suite-nongraphics.act",
            ],
        ),
        dependency(
            "samples/benchmarks/bench/countdown_while.act",
            &[
                "samples/benchmarks/suite.act",
                "samples/benchmarks/suite-compat.act",
                "samples/benchmarks/suite-nongraphics.act",
            ],
        ),
        dependency(
            "samples/benchmarks/bench/flames_array.act",
            &[
                "samples/benchmarks/suite.act",
                "samples/benchmarks/suite-compat.act",
            ],
        ),
        dependency(
            "samples/benchmarks/bench/flames_display.act",
            &[
                "samples/benchmarks/suite.act",
                "samples/benchmarks/suite-compat.act",
            ],
        ),
        dependency(
            "samples/benchmarks/bench/flames_pointer.act",
            &[
                "samples/benchmarks/suite.act",
                "samples/benchmarks/suite-compat.act",
            ],
        ),
        dependency(
            "samples/benchmarks/bench/floating_real.act",
            &[
                "samples/benchmarks/suite.act",
                "samples/benchmarks/suite-nongraphics.act",
            ],
        ),
        dependency(
            "samples/benchmarks/bench/guessing.act",
            &[
                "samples/benchmarks/suite.act",
                "samples/benchmarks/suite-compat.act",
                "samples/benchmarks/suite-nongraphics.act",
            ],
        ),
        dependency(
            "samples/benchmarks/bench/landscape.act",
            &[
                "samples/benchmarks/suite.act",
                "samples/benchmarks/suite-compat.act",
            ],
        ),
        dependency(
            "samples/benchmarks/bench/lipsum.act",
            &[
                "samples/benchmarks/suite.act",
                "samples/benchmarks/suite-compat.act",
            ],
        ),
        dependency(
            "samples/benchmarks/bench/ludolphian.act",
            &[
                "samples/benchmarks/suite.act",
                "samples/benchmarks/suite-nongraphics.act",
            ],
        ),
        dependency(
            "samples/benchmarks/bench/montecarlo.act",
            &[
                "samples/benchmarks/suite.act",
                "samples/benchmarks/suite-compat.act",
                "samples/benchmarks/suite-nongraphics.act",
            ],
        ),
        dependency(
            "samples/benchmarks/bench/qr_1d.act",
            &[
                "samples/benchmarks/suite.act",
                "samples/benchmarks/suite-compat.act",
            ],
        ),
        dependency(
            "samples/benchmarks/bench/sieve1028.act",
            &[
                "samples/benchmarks/suite.act",
                "samples/benchmarks/suite-compat.act",
                "samples/benchmarks/suite-nongraphics.act",
            ],
        ),
        dependency(
            "samples/benchmarks/bench/sieve1899.act",
            &[
                "samples/benchmarks/suite.act",
                "samples/benchmarks/suite-compat.act",
                "samples/benchmarks/suite-nongraphics.act",
            ],
        ),
        dependency(
            "samples/benchmarks/bench/support.act",
            &[
                "samples/benchmarks/suite.act",
                "samples/benchmarks/suite-compat.act",
                "samples/benchmarks/suite-nongraphics.act",
            ],
        ),
        dependency(
            "samples/benchmarks/bench/yoshplus.act",
            &[
                "samples/benchmarks/suite.act",
                "samples/benchmarks/suite-compat.act",
                "samples/benchmarks/suite-nongraphics.act",
            ],
        ),
        executable(
            "samples/benchmarks/suite-compat.act",
            vec![
                release_with_project_root(Compatibility, Standalone, "samples/benchmarks")
                    .requiring_segment_start(0x2000)
                    .avoiding(0x8000, 0x9FFF),
            ],
        ),
        executable(
            "samples/benchmarks/suite-nongraphics.act",
            vec![
                release_with_project_root(Optimized, Standalone, "samples/benchmarks")
                    .requiring_segment_start(0x2000)
                    .avoiding(0x8000, 0x9FFF),
                experimental_with_project_root(Standalone, "samples/benchmarks")
                    .requiring_segment_start(0x2000)
                    .avoiding(0x8000, 0x9FFF),
            ],
        ),
        executable(
            "samples/benchmarks/suite.act",
            vec![
                release_with_project_root(Optimized, Standalone, "samples/benchmarks")
                    .requiring_segment_start(0x2000)
                    .avoiding(0x8000, 0x9FFF),
                experimental_with_project_root(Standalone, "samples/benchmarks")
                    .requiring_segment_start(0x2000)
                    .avoiding(0x8000, 0x9FFF),
            ],
        ),
        SampleSpec {
            path: "samples/demoscene/kefrens.act",
            role: SampleRole::Executable {
                builds: vec![
                    experimental(ActionCart).avoiding(0x5000, 0x5FFF)
                        .with_data(&[(0x5000, 0x5125), (0x5500, 0x55FF), (0x5700, 0x57FF)]),
                    experimental(Standalone).avoiding(0x5000, 0x5FFF)
                        .with_data(&[(0x5000, 0x5125), (0x5500, 0x55FF), (0x5700, 0x57FF)]),
                ],
                mir6502_only_reason: Some(
                    "The Action! raster loop must paint each stroke during the repeated scanline.",
                ),
            },
        },
        executable(
            "samples/demoscene/plasma.act",
            [
                release(Optimized, ActionCart),
                release(Optimized, Standalone),
                experimental(ActionCart),
                experimental(Standalone),
            ]
            .into_iter()
            .map(|build| build.avoiding(0x5000, 0x64FF).with_data(PLASMA_DATA))
            .collect(),
        ),
        executable(
            "samples/demoscene/unlimited-bobs.act",
            [release(Optimized, Standalone), experimental(Standalone)]
                .into_iter()
                .map(|build| {
                    build
                        .requiring_segment_start(0x8000)
                        .fitting_in(0x7000, 0xBFFF)
                        .with_data(BOBS_DATA)
                })
                .collect(),
        ),
        executable(
            "samples/demoscene/unlimited-bobs-vbxe.act",
            vec![
                release_with_module_path(Optimized, Standalone, "samples")
                    .requiring_segment_start(0x2000)
                    .fitting_in(0x2000, 0x9BFF),
                experimental_with_module_path(Standalone, "samples")
                    .requiring_segment_start(0x2000)
                    .fitting_in(0x2000, 0x9BFF),
            ],
        ),
        dependency(
            "samples/demoscene/unlimited-bobs-vbxe-tracks.inc",
            &["samples/demoscene/unlimited-bobs-vbxe.act"],
        ),
        dependency(
            "samples/music/spaceship505.act",
            &["samples/demoscene/unlimited-bobs-vbxe.act"],
        ),
        executable(
            "samples/graphics/fedora.act",
            vec![release(Optimized, Standalone), experimental(Standalone)],
        ),
        executable(
            "samples/graphics/landscape.act",
            vec![
                release(Compatibility, ActionCart),
                release(Compatibility, Standalone),
                release(Optimized, ActionCart),
                release(Optimized, Standalone),
                experimental(ActionCart),
                experimental(Standalone),
            ],
        ),
        dependency(
            "samples/graphics/unknown-pleasures/unknown-pleasures-vbxe-data.inc",
            &["samples/graphics/unknown-pleasures/unknown-pleasures-vbxe.act"],
        ),
        executable(
            "samples/graphics/unknown-pleasures/unknown-pleasures-vbxe.act",
            vec![
                release(Optimized, Standalone).avoiding(0xA000, 0xBFFF),
                experimental(Standalone).avoiding(0xA000, 0xBFFF),
            ],
        ),
        dependency(
            "samples/graphics/unknown-pleasures/UPDATA.ACT",
            &["samples/graphics/unknown-pleasures/PLEASURE.ACT"],
        ),
        executable(
            "samples/graphics/unknown-pleasures/PLEASURE.ACT",
            vec![
                release(Compatibility, ActionCart)
                    .at_origin(0x2C00)
                    .fitting_in(0x2C00, 0x6FFF),
                release(Compatibility, Standalone)
                    .at_origin(0x2C00)
                    .fitting_in(0x2C00, 0x6FFF),
                release(Optimized, ActionCart)
                    .at_origin(0x2C00)
                    .fitting_in(0x2C00, 0x6FFF),
                release(Optimized, Standalone)
                    .at_origin(0x2C00)
                    .fitting_in(0x2C00, 0x6FFF),
                experimental(ActionCart)
                    .at_origin(0x2C00)
                    .fitting_in(0x2C00, 0x6FFF),
                experimental(Standalone)
                    .at_origin(0x2C00)
                    .fitting_in(0x2C00, 0x6FFF),
            ],
        ),
        executable(
            "samples/hello-world.act",
            vec![release(Compatibility, ActionCart), experimental(ActionCart)],
        ),
        executable(
            "samples/inline-asm-fine-scroll.act",
            vec![release(Compatibility, ActionCart)],
        ),
        executable(
            "samples/let-bindings.act",
            vec![
                release(Optimized, ActionCart),
                release(Optimized, Standalone),
                experimental(ActionCart),
                experimental(Standalone),
            ],
        ),
        executable(
            "samples/variant-tree.act",
            vec![
                release(Optimized, ActionCart),
                release(Optimized, Standalone),
                experimental(ActionCart),
                experimental(Standalone),
            ],
        ),
        SampleSpec {
            path: "samples/option-result/main.act",
            role: SampleRole::Executable {
                builds: vec![experimental(Standalone)],
                mir6502_only_reason: Some(
                    "The generic option operations require modern Atari MIR6502.",
                ),
            },
        },
        SampleSpec {
            path: "samples/option-result/stack.act",
            role: SampleRole::Executable {
                builds: vec![experimental(Standalone)],
                mir6502_only_reason: Some(
                    "The generic stack and option operations require modern Atari MIR6502.",
                ),
            },
        },
        SampleSpec {
            path: "samples/generic-routines/game.act",
            role: SampleRole::Executable {
                builds: vec![experimental(Standalone)],
                mir6502_only_reason: Some(
                    "Generic routines and constant parameters require modern Atari MIR6502.",
                ),
            },
        },
        dependency(
            "samples/generic-routines/stacks.act",
            &["samples/generic-routines/game.act"],
        ),
        executable(
            "samples/generic-types.act",
            vec![
                release(Optimized, ActionCart),
                release(Optimized, Standalone),
                experimental(ActionCart),
                experimental(Standalone),
            ],
        ),
        executable(
            "samples/union-views.act",
            vec![
                release(Optimized, ActionCart),
                release(Optimized, Standalone),
                experimental(ActionCart),
                experimental(Standalone),
            ],
        ),
        executable(
            "samples/algebraic-types.act",
            vec![
                release(Optimized, ActionCart),
                release(Optimized, Standalone),
                experimental(ActionCart),
                experimental(Standalone),
            ],
        ),
        executable(
            "samples/lexical-blocks.act",
            vec![release(Optimized, ActionCart)],
        ),
        executable("samples/logo.act", vec![release(Compatibility, ActionCart)]),
        executable(
            "samples/modules/hello.act",
            vec![release(Optimized, Standalone)],
        ),
        executable(
            "samples/modules/local-runtime-override.act",
            vec![release(Optimized, Standalone), experimental(Standalone)],
        ),
        executable(
            "samples/modules/native-real-library.act",
            vec![release(Optimized, Standalone), experimental(Standalone)],
        ),
        dependency(
            "samples/modules/project/demo/color.act",
            &["samples/modules/project/main.act"],
        ),
        executable(
            "samples/modules/project/main.act",
            vec![release(Optimized, Standalone), experimental(Standalone)],
        ),
        executable(
            "samples/modules/rainbow.act",
            vec![release(Optimized, Standalone), experimental(Standalone)],
        ),
        executable(
            "samples/modules/sys-memory-open.act",
            vec![release(Optimized, Standalone), experimental(Standalone)],
        ),
        executable(
            "samples/modules/sys-memory-qualified.act",
            vec![release(Optimized, Standalone), experimental(Standalone)],
        ),
        executable(
            "samples/rainbow.act",
            vec![release(Compatibility, ActionCart)],
        ),
        executable(
            "samples/rainbow_asm.act",
            vec![release(Compatibility, ActionCart)],
        ),
        SampleSpec {
            path: "samples/mr-robot/main.act",
            role: SampleRole::Executable {
                builds: vec![experimental_with_module_path(
                    Standalone,
                    "samples/mr-robot/practice",
                )],
                mir6502_only_reason: Some(
                    "The PAL game targets standalone MIR6502 for frame and memory qualification.",
                ),
            },
        },
        dependency("samples/mr-robot/practice/pack.act", &["samples/mr-robot/main.act"]),
        dependency("samples/mr-robot/practice/artwork.act", &["samples/mr-robot/main.act"]),
        dependency("samples/mr-robot/atari/artwork.act", &["samples/mr-robot/main.act"]),
        dependency("samples/mr-robot/room.act", &["samples/mr-robot/main.act"]),
        dependency("samples/mr-robot/play.act", &["samples/mr-robot/main.act"]),
        dependency("samples/mr-robot/audio.act", &["samples/mr-robot/main.act"]),
        dependency("samples/mr-robot/machine.act", &["samples/mr-robot/main.act"]),
        executable(
            "samples/reaction/boing.act",
            vec![
                release(Optimized, ActionCart),
                release(Optimized, Standalone),
                experimental(ActionCart),
                experimental(Standalone),
            ],
        ),
        executable(
            "samples/reaction/lander.act",
            vec![
                release(Optimized, ActionCart),
                release(Optimized, Standalone),
                experimental(ActionCart),
                experimental(Standalone),
            ],
        ),
        executable(
            "samples/real-basics.act",
            vec![release(Optimized, Standalone), experimental(Standalone)],
        ),
        executable(
            "samples/standalone/standalone-runtime.act",
            vec![release(Optimized, Standalone), experimental(Standalone)],
        ),
        dependency(
            "samples/tn/modern/LIB.ACT",
            &["samples/tn/modern/TN.ACT", "samples/tn/modern/TNDBG.ACT"],
        ),
        executable(
            "samples/tn/modern/TN.ACT",
            vec![release(Optimized, ActionCart), experimental(ActionCart)],
        ),
        executable(
            "samples/tn/modern/TNDBG.ACT",
            vec![release(Optimized, ActionCart), experimental(ActionCart)],
        ),
        source_only(
            "samples/toolkit/modern/.PMG_trace_default_no_appmhi.DM1",
            "retained compiler trace input, not a user-facing Toolkit program",
        ),
        source_only(
            "samples/toolkit/modern/ALLOCATE.ACT",
            "Toolkit library module retained as readable source; no maintained executable root currently includes it",
        ),
        executable(
            "samples/toolkit/modern/KALSCOPE.DEM",
            vec![release(Optimized, ActionCart), experimental(ActionCart)],
        ),
        dependency(
            "samples/toolkit/modern/IO.ACT",
            &["samples/toolkit/modern/MUSIC.DEM"],
        ),
        executable(
            "samples/toolkit/modern/MUSIC.DEM",
            vec![release(Optimized, ActionCart)],
        ),
        dependency(
            "samples/toolkit/modern/PMG.ACT",
            &[
                "samples/toolkit/modern/MUSIC.DEM",
                "samples/toolkit/modern/PMG.DM1",
                "samples/toolkit/modern/PMG.DM2",
            ],
        ),
        executable(
            "samples/toolkit/modern/PMG.DM1",
            vec![release(Optimized, ActionCart)],
        ),
        executable(
            "samples/toolkit/modern/PMG.DM2",
            vec![release(Optimized, ActionCart)],
        ),
        dependency(
            "samples/toolkit/modern/PRINTF.ACT",
            &["samples/toolkit/modern/PRINTF.DM1"],
        ),
        executable(
            "samples/toolkit/modern/PRINTF.DM1",
            vec![release(Optimized, ActionCart)],
        ),
        dependency(
            "samples/toolkit/modern/REAL.ACT",
            &["samples/toolkit/modern/REAL.DM1"],
        ),
        executable(
            "samples/toolkit/modern/REAL.DM1",
            vec![release(Optimized, ActionCart)],
        ),
        dependency(
            "samples/toolkit/modern/SORT.ACT",
            &[
                "samples/toolkit/modern/SORT.DM1",
                "samples/toolkit/modern/SORT.DM2",
            ],
        ),
        executable(
            "samples/toolkit/modern/SORT.DM1",
            vec![release(Optimized, ActionCart)],
        ),
        executable(
            "samples/toolkit/modern/SORT.DM2",
            vec![release(Optimized, ActionCart)],
        ),
        executable(
            "samples/vbxe/detect.act",
            vec![release(Optimized, Standalone), experimental(Standalone)],
        ),
        executable(
            "samples/vbxe/gradient.act",
            vec![
                release_with_module_path(Optimized, Standalone, "samples/vbxe")
                    .avoiding(0xA000, 0xBFFF),
                experimental_with_module_path(Standalone, "samples/vbxe").avoiding(0xA000, 0xBFFF),
            ],
        ),
        dependency(
            "samples/vbxe/raytracer/fuji/fuji_palette.act",
            &["samples/vbxe/raytracer/fuji/fuji_raytracer.act"],
        ),
        executable(
            "samples/vbxe/raytracer/fuji/fuji_raytracer.act",
            vec![
                release_with_module_path(Optimized, Standalone, "samples/vbxe")
                    .avoiding(0xA000, 0xBFFF),
                experimental_with_module_path(Standalone, "samples/vbxe").avoiding(0xA000, 0xBFFF),
            ],
        ),
        dependency(
            "samples/vbxe/raytracer/fuji/fuji_scene.act",
            &[
                "samples/vbxe/raytracer/fuji/fuji_raytracer.act",
                "samples/vbxe/raytracer/fuji/fuji_scene_probe.act",
            ],
        ),
        executable(
            "samples/vbxe/raytracer/fuji/fuji_scene_probe.act",
            vec![release(Optimized, Standalone), experimental(Standalone)],
        ),
        dependency(
            "samples/vbxe/raytracer/neon/neon_palette.act",
            &["samples/vbxe/raytracer/neon/neon_raytracer.act"],
        ),
        executable(
            "samples/vbxe/raytracer/neon/neon_raytracer.act",
            vec![
                release_with_module_path(Optimized, Standalone, "samples/vbxe")
                    .avoiding(0xA000, 0xBFFF),
                experimental_with_module_path(Standalone, "samples/vbxe").avoiding(0xA000, 0xBFFF),
            ],
        ),
        dependency(
            "samples/vbxe/raytracer/neon/neon_scene.act",
            &[
                "samples/vbxe/raytracer/neon/neon_raytracer.act",
                "samples/vbxe/raytracer/neon/neon_scene_probe.act",
            ],
        ),
        executable(
            "samples/vbxe/raytracer/neon/neon_scene_probe.act",
            vec![release(Optimized, Standalone), experimental(Standalone)],
        ),
        dependency(
            "samples/vbxe/raytracer/spheres/spheres_palette.act",
            &["samples/vbxe/raytracer/spheres/spheres_raytracer.act"],
        ),
        executable(
            "samples/vbxe/raytracer/spheres/spheres_raytracer.act",
            vec![
                release_with_module_path(Optimized, Standalone, "samples/vbxe")
                    .avoiding(0xA000, 0xBFFF),
                experimental_with_module_path(Standalone, "samples/vbxe").avoiding(0xA000, 0xBFFF),
            ],
        ),
        dependency(
            "samples/vbxe/raytracer/spheres/spheres_scene.act",
            &[
                "samples/vbxe/raytracer/spheres/spheres_raytracer.act",
                "samples/vbxe/raytracer/spheres/spheres_scene_probe.act",
            ],
        ),
        executable(
            "samples/vbxe/raytracer/spheres/spheres_scene_probe.act",
            vec![release(Optimized, Standalone), experimental(Standalone)],
        ),
        amiga("samples/amiga/hello.act"),
        amiga("samples/amiga/integer-array.act"),
        amiga("samples/amiga/insertsort.act"),
        amiga("samples/amiga/division-zero.act"),
        dependency(
            "samples/vbxe/shared/screen.act",
            &[
                "samples/vbxe/gradient.act",
                "samples/graphics/mandelbrot/mbfixed-vbxe.act",
                "samples/vbxe/raytracer/fuji/fuji_raytracer.act",
                "samples/vbxe/raytracer/neon/neon_raytracer.act",
                "samples/vbxe/raytracer/spheres/spheres_raytracer.act",
            ],
        ),
    ]
}

#[test]
fn sample_catalog_classifies_every_action_source() {
    let root = repository_root();
    let discovered = discover_action_sources(&root.join("samples"));
    let catalog = sample_catalog();
    let mut registered = BTreeMap::new();

    for spec in &catalog {
        assert!(
            root.join(spec.path).is_file(),
            "sample catalog path does not exist: {}",
            spec.path
        );
        assert!(
            registered.insert(spec.path, spec).is_none(),
            "sample catalog contains duplicate path: {}",
            spec.path
        );
    }

    let registered = registered
        .keys()
        .map(|path| (*path).to_string())
        .collect::<BTreeSet<_>>();
    assert_eq!(
        discovered, registered,
        "every Action-family source under samples/ must have an explicit catalog role"
    );
}

#[test]
fn sample_catalog_roles_are_complete_and_consistent() {
    let root = repository_root();
    let catalog = sample_catalog();
    let roles = catalog
        .iter()
        .map(|spec| (spec.path, &spec.role))
        .collect::<BTreeMap<_, _>>();

    for spec in &catalog {
        match &spec.role {
            SampleRole::AmigaExecutable => {},
            SampleRole::Executable {
                builds,
                mir6502_only_reason,
            } => {
                assert!(
                    !builds.is_empty(),
                    "executable sample has no declared build: {}",
                    spec.path
                );
                if let Some(reason) = mir6502_only_reason {
                    assert!(
                        reason.trim().len() >= 20 && !reason.to_ascii_lowercase().contains("todo"),
                        "MIR6502-only sample needs a meaningful explanation: {}",
                        spec.path
                    );
                    assert!(
                        builds
                            .iter()
                            .all(|build| build.tier == BuildTier::Experimental),
                        "MIR6502-only sample advertises a classic build: {}",
                        spec.path
                    );
                } else {
                    assert!(
                        builds.iter().any(|build| build.tier == BuildTier::Release),
                        "executable sample has no release-tier build: {}",
                        spec.path
                    );
                }
                let mut distinct = BTreeSet::new();
                for build in builds {
                    match build.tier {
                        BuildTier::Release => assert_ne!(
                            build.mode,
                            CompileMode::Mir6502,
                            "release-tier build must use a supported classic mode: {}",
                            spec.path
                        ),
                        BuildTier::Experimental => assert_eq!(
                            build.mode,
                            CompileMode::Mir6502,
                            "experimental build must exercise MIR6502: {}",
                            spec.path
                        ),
                    }
                    let identity = format!(
                        "{:?}/{:?}/{:?}/{:?}/{:?}",
                        build.tier,
                        build.mode,
                        build.runtime,
                        build.project_root,
                        build.module_paths
                    );
                    assert!(
                        distinct.insert(identity),
                        "sample has a duplicate build declaration: {}",
                        spec.path
                    );
                    let mut module_paths = BTreeSet::new();
                    if let Some(project_root) = build.project_root {
                        assert!(
                            root.join(project_root).is_dir(),
                            "sample build project root does not exist: {project_root}"
                        );
                    }
                    for module_path in &build.module_paths {
                        assert!(
                            root.join(module_path).is_dir(),
                            "sample build module path does not exist: {module_path}"
                        );
                        assert!(
                            module_paths.insert(*module_path),
                            "sample build repeats module path {module_path}: {}",
                            spec.path
                        );
                    }
                    for &(start, end) in &build.forbidden_ranges {
                        assert!(
                            start <= end,
                            "sample build has an inverted forbidden range ${start:04X}-${end:04X}: {}",
                            spec.path
                        );
                    }
                    if let Some((start, end)) = build.program_range {
                        assert!(
                            start <= end,
                            "sample build has an inverted program range ${start:04X}-${end:04X}: {}",
                            spec.path
                        );
                        if let Some(required_start) = build.required_segment_start {
                            assert!(
                                (start..=end).contains(&required_start),
                                "required segment start ${required_start:04X} lies outside the program range for {}",
                                spec.path
                            );
                        }
                    }
                    if build.tier == BuildTier::Experimental && mir6502_only_reason.is_none() {
                        assert!(
                            builds.iter().any(|release| {
                                release.tier == BuildTier::Release
                                    && release.runtime == build.runtime
                                    && release.project_root == build.project_root
                                    && release.module_paths == build.module_paths
                            }),
                            "experimental build has no release-tier counterpart with the same runtime and module configuration: {}",
                            spec.path
                        );
                    }
                }
            }
            SampleRole::Dependency { used_by } => {
                assert!(
                    !used_by.is_empty(),
                    "sample dependency has no executable owner: {}",
                    spec.path
                );
                let mut distinct = BTreeSet::new();
                for owner in *used_by {
                    assert_ne!(
                        *owner, spec.path,
                        "sample dependency cannot own itself: {}",
                        spec.path
                    );
                    assert!(
                        distinct.insert(*owner),
                        "sample dependency repeats owner {owner}: {}",
                        spec.path
                    );
                    assert!(
                        matches!(roles.get(owner), Some(SampleRole::Executable { .. } | SampleRole::AmigaExecutable)),
                        "sample dependency {} names a non-executable owner: {owner}",
                        spec.path
                    );
                }
            }
            SampleRole::SourceOnly { reason } => {
                assert!(
                    reason.trim().len() >= 20,
                    "source-only sample needs a meaningful explanation: {}",
                    spec.path
                );
                assert!(
                    !reason.to_ascii_lowercase().contains("todo"),
                    "source-only sample explanation cannot be a TODO: {}",
                    spec.path
                );
            }
        }
    }
}

#[test]
fn amiga_sample_builds_produce_relocatable_executables() {
    let root = repository_root();
    let mut count = 0;
    for spec in sample_catalog() {
        if spec.role != SampleRole::AmigaExecutable { continue; }
        let compiled = actionc::compiler::native::amiga::compile_file(root.join(spec.path), &Default::default())
            .unwrap_or_else(|error| panic!("{}: {error}", spec.path));
        assert!(compiled.executable.bytes.starts_with(&1011u32.to_be_bytes()));
        count += 1;
    }
    assert_eq!(count, 4);
}

#[atari_test::case]
fn release_sample_builds_produce_valid_load_files() {
    run_build_matrix(BuildTier::Release);
}

#[atari_test::case]
fn advertised_mir6502_sample_builds_produce_valid_load_files() {
    run_build_matrix(BuildTier::Experimental);
}

fn run_build_matrix(tier: BuildTier) {
    let root = repository_root();
    let mut failures = Vec::new();

    for spec in sample_catalog() {
        let SampleRole::Executable { builds, .. } = spec.role else {
            continue;
        };
        for build in builds.iter().filter(|build| build.tier == tier) {
            if atari_test::standalone_only!() && build.runtime != Runtime::Standalone {
                continue;
            }
            let description = build_description(spec.path, build);
            let mut options = CompileOptions::for_mode(build.mode).with_runtime(build.runtime);
            if let Some(origin) = build.origin {
                options = options.with_origin(origin);
            }
            if let Some(project_root) = build.project_root {
                options = options.with_project_root(root.join(project_root));
            }
            for module_path in &build.module_paths {
                options = options.with_module_path(root.join(module_path));
            }

            let source = root.join(spec.path);
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                compile_file(&source, &options)
            }));
            match result {
                Ok(Ok(compiled)) => {
                    if let Err(error) = validate_compiled_program(&compiled, build) {
                        failures.push(format!("{description}: {error}"));
                    }
                }
                Ok(Err(error)) => failures.push(format!("{description}: {error}")),
                Err(payload) => failures.push(format!(
                    "{description}: compiler panicked: {}",
                    panic_payload(payload)
                )),
            }
        }
    }

    assert!(
        failures.is_empty(),
        "{tier:?} sample build matrix failed:\n{}",
        failures.join("\n")
    );
}

fn build_description(path: &str, build: &BuildCase) -> String {
    format!("{path} ({:?}/{:?})", build.mode, build.runtime)
}

fn panic_payload(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_string()
    } else {
        "non-string panic payload".to_string()
    }
}

fn validate_compiled_program(compiled: &CompiledProgram, build: &BuildCase) -> Result<(), String> {
    if compiled.runtime() != build.runtime {
        return Err(format!(
            "selected runtime {:?}, expected {:?}",
            compiled.runtime(),
            build.runtime
        ));
    }

    let segments = parse_load_file(compiled.object_bytes())?;
    let program_segments = segments
        .iter()
        .filter(|segment| !(segment.start == RUNAD && segment.end == RUNAD + 1))
        .collect::<Vec<_>>();
    if program_segments.is_empty() {
        return Err("load file has no program segment".to_string());
    }

    let run_address = read_loaded_word(&segments, RUNAD)
        .ok_or_else(|| "load file does not initialize RUNAD".to_string())?;
    if run_address != compiled.run_address() {
        return Err(format!(
            "RUNAD is ${run_address:04X}, compiler reports ${:04X}",
            compiled.run_address()
        ));
    }
    if !program_segments
        .iter()
        .any(|segment| segment.contains(run_address))
    {
        return Err(format!(
            "RUNAD ${run_address:04X} is outside every program segment"
        ));
    }

    if let Some(required_start) = build.required_segment_start
        && !program_segments
            .iter()
            .any(|segment| segment.start == required_start)
    {
        return Err(format!(
            "no program segment starts at required address ${required_start:04X}"
        ));
    }
    if !build.data_segments.is_empty() {
        let extra = program_segments.iter().skip(1).map(|s| (s.start,s.end)).collect::<Vec<_>>();
        if extra != build.data_segments {
            return Err(format!("unexpected data load ranges {extra:04X?}"));
        }
    }
    for &(forbidden_start, forbidden_end) in &build.forbidden_ranges {
        if let Some((_, segment)) = program_segments
            .iter().enumerate()
            .find(|(i, segment)| segment.overlaps(forbidden_start, forbidden_end)
                && (*i == 0 || !build.data_segments.contains(&(segment.start, segment.end))))
        {
            return Err(format!(
                "segment ${:04X}-${:04X} overlaps forbidden range ${forbidden_start:04X}-${forbidden_end:04X}",
                segment.start, segment.end
            ));
        }
    }
    if let Some((allowed_start, allowed_end)) = build.program_range
        && let Some(segment) = program_segments
            .iter()
            .find(|segment| segment.start < allowed_start || segment.end > allowed_end)
    {
        return Err(format!(
            "segment ${:04X}-${:04X} is outside required program range ${allowed_start:04X}-${allowed_end:04X}",
            segment.start, segment.end
        ));
    }

    Ok(())
}

#[derive(Debug)]
struct LoadSegment<'a> {
    start: u16,
    end: u16,
    data: &'a [u8],
}

impl LoadSegment<'_> {
    fn contains(&self, address: u16) -> bool {
        self.start <= address && address <= self.end
    }

    fn overlaps(&self, start: u16, end: u16) -> bool {
        self.start <= end && start <= self.end
    }
}

fn parse_load_file(bytes: &[u8]) -> Result<Vec<LoadSegment<'_>>, String> {
    if !bytes.starts_with(&[0xFF, 0xFF]) {
        return Err("load file does not start with the $FFFF marker".to_string());
    }

    let mut cursor = 0usize;
    let mut segments = Vec::new();
    while cursor < bytes.len() {
        while bytes.get(cursor..cursor + 2) == Some(&[0xFF, 0xFF]) {
            cursor += 2;
        }
        if cursor == bytes.len() {
            return Err("load file ends after a $FFFF marker".to_string());
        }
        if cursor + 4 > bytes.len() {
            return Err(format!("truncated segment header at byte {cursor}"));
        }

        let start = u16::from_le_bytes([bytes[cursor], bytes[cursor + 1]]);
        let end = u16::from_le_bytes([bytes[cursor + 2], bytes[cursor + 3]]);
        cursor += 4;
        if end < start {
            return Err(format!("invalid segment range ${start:04X}-${end:04X}"));
        }
        let size = usize::from(end - start) + 1;
        let data_end = cursor
            .checked_add(size)
            .ok_or_else(|| "segment size overflow".to_string())?;
        let data = bytes
            .get(cursor..data_end)
            .ok_or_else(|| format!("truncated segment data for ${start:04X}-${end:04X}"))?;
        segments.push(LoadSegment { start, end, data });
        cursor = data_end;
    }

    if segments.is_empty() {
        return Err("load file has no segments".to_string());
    }
    Ok(segments)
}

fn read_loaded_word(segments: &[LoadSegment<'_>], address: u16) -> Option<u16> {
    let mut bytes = [None, None];
    for segment in segments {
        for (offset, byte) in bytes.iter_mut().enumerate() {
            let target = address.checked_add(offset as u16)?;
            if segment.contains(target) {
                *byte = Some(segment.data[usize::from(target - segment.start)]);
            }
        }
    }
    Some(u16::from_le_bytes([bytes[0]?, bytes[1]?]))
}

fn repository_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn discover_action_sources(samples: &Path) -> BTreeSet<String> {
    let root = repository_root();
    let mut discovered = BTreeSet::new();
    discover_action_sources_into(samples, &root, &mut discovered);
    discovered
}

fn discover_action_sources_into(dir: &Path, root: &Path, discovered: &mut BTreeSet<String>) {
    let mut entries = fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("read sample directory {}: {error}", dir.display()))
        .map(|entry| entry.expect("read sample directory entry").path())
        .collect::<Vec<_>>();
    entries.sort();

    for path in entries {
        if path.is_dir() {
            discover_action_sources_into(&path, root, discovered);
        } else if is_action_source(&path) {
            let relative = path
                .strip_prefix(root)
                .expect("sample source is inside repository")
                .to_string_lossy()
                .replace('\\', "/");
            discovered.insert(relative);
        }
    }
}

fn is_action_source(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "act" | "lib" | "dem" | "dm1" | "dm2" | "inc"
            )
        })
}
