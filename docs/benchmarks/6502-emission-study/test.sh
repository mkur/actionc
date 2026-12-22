#!/bin/sh
# Use a dedicated test tree. Positional argument is the new directory to create.
set -eu
here=$(dirname "$0")
python3 -B "$here/instrument.py" "$1"
ln -s "$PWD/surveys" "$1/surveys"
ln -s "$PWD/tests" "$1/tests"
cp "$here/boundaries.rs" "$1/src/mir6502/"
printf '\ninclude!("boundaries.rs");\n' >> "$1/src/mir6502/emit.rs"
MIR_STUDY=record MIR_CHECK=1 CARGO_PROFILE_TEST_DEBUG=0 cargo test --locked \
    --manifest-path "$1/Cargo.toml" --lib -- study_boundaries mir6502_emission_ whole_image_cost selected_result_owns_its_checkpoint mir6502::late_cleanup:: mir6502::materialize::inlining:: mir6502::materialize::word_load_sharing::
MIR_STUDY=record MIR_CHECK=1 CARGO_PROFILE_TEST_DEBUG=0 cargo test --locked \
    --manifest-path "$1/Cargo.toml" --test mir6502_cross_call_homes whole_image_cost
if command -v mads >/dev/null 2>&1 || [ -n "${ACTIONC_MADS:-}" ]; then
    MIR_STUDY=record MIR_CHECK=1 CARGO_PROFILE_TEST_DEBUG=0 cargo test --locked \
        --manifest-path "$1/Cargo.toml" --lib -- --ignored \
        private_compaction_listings_reconstruct_and_relocate_with_lf_and_crlf \
        pruned_tail_mads_reconstruction_relocation_lf_crlf
fi
