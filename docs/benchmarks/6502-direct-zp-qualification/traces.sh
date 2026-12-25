# Inspect the three changed emission counts. Retain all events through selection.
set -eu
for who in base final; do
  for c in allocate-cart robot-cart robot-standalone; do
    src=$(grep "^$c," docs/benchmarks/6502-constant-scaling/images.csv | cut -d, -f2)
    if [ "$c" = allocate-cart ]; then
      set --
    else
      set -- --module-path samples/mr-robot/practice --trace-routine M_MACHINE_LABEL_FB08D71A
    fi
    "$W/$who/actionc-emit" --profile modern --backend mir6502 --runtime "${c#*-}" \
      --origin 0x3000 -Os --trace-mir6502 "$W/$who-$c-details" --trace-max-bytes 134217728 \
      --emit-map "$@" "$src" > "$W/$who-$c.map"
    cmp "$W/$who-$c.map" "$W/$who-Os/$c.map"
  done
done
