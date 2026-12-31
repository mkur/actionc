use actionc::{
    compiler::{OptimizationGoal, Runtime},
    mir6502::{self, Mir6502Config, trace::Mir6502Trace},
};

fn nir(source: &str) -> actionc::nir::NirProgram {
    let source = source.replace("\r\n", "\n");
    let ast = actionc::parser::parse(&actionc::lexer::tokenize(&source).unwrap()).unwrap();
    let model =
        actionc::semantic::analyze_with_options(&ast, actionc::semantic::SemanticOptions::modern())
            .unwrap();
    actionc::nir::optimize_program(&actionc::nir::lower_program(
        &actionc::semantic::ir::lower_program(&ast, &model),
    ))
    .unwrap()
}

fn selected(source: &str, runtime: Runtime, config: &Mir6502Config) -> Vec<u8> {
    let mut trace = Mir6502Trace::default();
    let out =
        mir6502::generate_output_with_trace(&nir(source), 0x3000, config, runtime, &mut trace)
            .unwrap();
    out.bytes
}

const SCALAR: &str = "BYTE i=$600, v=$601
PROC Main()
 BYTE POINTER p
 BYTE c
 p=$60FF
 WHILE i<200 DO
  c=v
  i==+1
  p(i)=c&$7F
 OD
RETURN";

fn optimized_configs() -> [Mir6502Config; 3] {
    [
        OptimizationGoal::Balanced,
        OptimizationGoal::Speed,
        OptimizationGoal::Size,
    ]
    .map(|optimization_goal| Mir6502Config {
        optimization_goal,
        ..Mir6502Config::optimized()
    })
}

#[test]
fn scalar_store_saves_bytes_under_every_goal_and_respects_cleanup_gates() {
    let contains = |code: &[u8]| code.windows(4).any(|s| s == [0x29, 0x7f, 0x91, 0xac]);
    for rt in [Runtime::ActionCart, Runtime::Standalone] {
        for mut cfg in optimized_configs() {
            // Keep placement fixed when the cleanup gate changes.
            cfg.enable_placement_consolidation = false;
            let code = selected(SCALAR, rt, &cfg);
            assert!(contains(&code), "{rt:?} {:?}", cfg.optimization_goal);
            for address in ["$D000", "$7FFF", "$00AA"] {
                assert!(!contains(&selected(
                    &SCALAR.replace("$60FF", address),
                    rt,
                    &cfg
                )));
            }
            let off = Mir6502Config {
                enable_late_private_store_cleanup: false,
                ..cfg
            };
            let baseline = selected(SCALAR, rt, &off);
            assert!(!contains(&baseline));
            assert!(code.len() < baseline.len());
        }
    }
}

#[test]
fn keep_independent_loads_and_byte_steps_only_if_x_can_change() {
    let config = Mir6502Config::optimized();
    for rt in [Runtime::ActionCart, Runtime::Standalone] {
        let copy = "BYTE i=$600, j=$601, n=$602
            BYTE ARRAY data(256)=$50FF
            CARD stamp=$604
            PROC Mark(CARD k) stamp=k RETURN
            PROC Main()
             BYTE POINTER p
             Mark($1234)
             p=$60FF
             WHILE n DO
              p(i)=data(j+2)
              n==-1
             OD
            RETURN";
        let seq = [
            0xac, 0, 6, 0xae, 1, 6, 0xe8, 0xe8, 0xbd, 0xff, 0x50, 0x91, 0xaa,
        ];
        for cfg in optimized_configs() {
            let bytes = selected(copy, rt, &cfg);
            assert!(
                bytes.windows(seq.len()).any(|s| s == seq),
                "{rt:?} {:?}",
                cfg.optimization_goal
            );
        }
        // The last CARD uses both scratch bytes. Only closed callers
        // supplying the full argument list can establish fresh contents.
        let wide = copy
            .replace("CARD k", "CARD a,b,c,d,e,k")
            .replace("Mark($1234)", "Mark(1,2,3,4,5,$1234)");
        assert!(
            selected(&wide, rt, &config)
                .windows(seq.len())
                .any(|s| s == seq)
        );
        for other in [
            copy.replace("Mark($1234)", ""),
            copy.replace("j+2", "j+4"),
            wide.replace("5,$1234", "5"),
            wide.replace("p=$60FF", "stamp=Mark p=$60FF"),
        ] {
            let bytes = selected(&other, rt, &config);
            assert!(bytes.windows(3).any(|s| s == [0xb9, 0xff, 0x50]));
        }
    }
}

#[test]
fn ordered_pointer_input_survives_incrementing_global_destination() {
    let source = "VOLATILE CARD screen=$58
        BYTE POINTER p=$E0
        BYTE i=$E2
        BYTE ARRAY pixels(256)=$5000
        CARD saved,stamp=$604
        PROC Mark(CARD k) stamp=k RETURN
        PROC Main()
            Mark($1234)
            saved=screen
            p=saved
            FOR i=0 TO 174 DO
                p(i)=pixels(i)
                IF i=4 THEN p==+5 FI
            OD
        RETURN";
    for rt in [Runtime::ActionCart, Runtime::Standalone] {
        for cfg in optimized_configs() {
            let code = selected(source, rt, &cfg);
            assert_eq!(code.windows(2).filter(|s| *s == [0xa5, 0x58]).count(), 1);
            assert!(code.windows(2).any(|s| s == [0xa5, 0x59]));
            assert!(
                code.windows(9)
                    .any(|s| s == [0xa4, 0xe2, 0xa6, 0xe2, 0xbd, 0, 0x50, 0x91, 0xaa]),
                "{rt:?} {:?} {code:x?}",
                cfg.optimization_goal
            );
        }
    }
}
