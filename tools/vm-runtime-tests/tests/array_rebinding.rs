use actionc::compiler::{CompileOptions, compile_file};

#[path = "support/fixed_point.rs"]
mod support;

#[atari_test::case]
fn rebinding_updates_the_base_cell_and_preserves_element_storage() {
    let source = support::Source::new(
        r#"
BYTE ARRAY data(10),large(257),text="ABC",p
CARD ARRAY words(4),other(4)
BYTE ARRAY result(10)=$600
BYTE done=$6DF
PROC Main()
  BYTE ARRAY local(257),window=$7000
  data(0)=7
  large(0)=3
  result(0)=large(0)
  large=data
  result(1)=large(0)
  local=data
  local(0)=8
  result(2)=data(0)
  result(3)=text(1)
  text=data
  result(4)=text(0)
  window=data
  result(5)=window(0)
  p=data
  p(0)=9
  result(6)=large(0)
  words(0)=$1234
  other=words
  result(7)=BYTE(other(0))
  result(8)=BYTE(other(0) RSH 8)
  done=$A5
  DO OD
RETURN
"#,
    );
    for (mode, runtime) in support::lanes() {
        let compiled = compile_file(
            &source.0,
            &CompileOptions::for_mode(mode).with_runtime(runtime),
        )
        .unwrap_or_else(|error| panic!("{mode:?}/{runtime:?} {error}"));
        support::check(compiled.object_bytes(), mode, runtime, 0, 0, |page| {
            page[..9].copy_from_slice(&[3, 7, 8, b'A', 8, 8, 9, 0x34, 0x12]);
        });
    }
}
