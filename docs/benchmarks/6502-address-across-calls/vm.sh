#!/bin/sh
# Run in the disposable instrumented source tree.
set -eu
W=$1
export CARGO_TARGET_DIR="$W/vm" CARGO_INCREMENTAL=0
manifest=tools/vm-runtime-tests/Cargo.toml
unset AUDIT_PROC AUDIT_MOVE AUDIT_TRACE AUDIT_READ
export ACTIONC_TN_HOME_CYCLES=1
for side in base read
do
    if [ "$side" = read ]; then export AUDIT_READ=1; fi
    cargo test --release --locked --manifest-path "$manifest" --test tn_dispatch optimization_goal_directory -- --ignored --nocapture > "$W/$side-vm.log" 2>&1
    tail -2 "$W/$side-vm.log"
done
unset AUDIT_READ
AUDIT_DIR="$W" cargo test --release --locked --manifest-path "$manifest" --test audit_pair -- --nocapture > "$W/fixture.log" 2>&1
tail -2 "$W/fixture.log"
