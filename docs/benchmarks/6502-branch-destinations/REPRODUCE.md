# Reproducing the branch destination audit

Run from the root of a repository containing the audit. Use Python
with assertions enabled and py65 installed. The measurements used
macOS arm64, rustc 1.99.0, Python 3.15.3, py65 1.2.0 and MADS 2.1.8.
The instructions use a fresh archive so local compiler and sample
edits stay outside the comparison.

```sh
set -eu
D="$PWD/docs/benchmarks/6502-branch-destinations"
W=$(mktemp -d)
W=$(cd "$W" && pwd)
mkdir "$W/tree"
git archive 2a4ab863 | tar -xf - -C "$W/tree"
cd "$W/tree"
export CARGO_TARGET_DIR="$W/cargo" CARGO_INCREMENTAL=0 PYTHONDONTWRITEBYTECODE=1
cargo build --release --locked --bin actionc
python3 docs/benchmarks/6502-indexed-word-reads/collect_images.py "$W"
python3 "$D/probe.py" "$W"
cargo build --release --locked --manifest-path tools/vm-runtime-tests/Cargo.toml \
    --target-dir "$W/vm" -p actionc-vm
python3 "$D/workload.py" "$W"
python3 "$D/link.py" "$W"
python3 "$D/check.py" "$W"
for name in images sites trials timings
do
    diff -u "$D/$name.csv" "$W/$name.csv"
done
```

The [collector](../6502-indexed-word-reads/collect_images.py) uses the
[existing matrix](../6502-address-across-calls/collect.py) and
[extra fixtures](../6502-address-across-calls/focused.py). It builds
32 release cases and 30 further cases at their standard origins.
[probe.py](probe.py) temporarily adds an [observation hook](probe.rs)
to the archive and builds it in a separate target directory. The hook
writes the selected block boundaries, terminators, typed successors,
bytes and fixups after outlining and loop layout. It makes no decisions.
Both compilers must produce the same images.

[sites.py](sites.py) uses payload offsets internally. It checks the
conditional form, block ownership, incoming references, relocation kind,
target and addend before pricing a deletion. Candidates must fit after
removing their own jump and previously accepted removals. It processes
simple branches first, then second and first arms of eight-byte branches,
then optional single-predecessor jump blocks. Prefer an unconditional
or pinned jump, then the shortest absolute displacement and lowest PC.
Directly reachable destinations are reserved for the direct shortcut
trial. After selection, every redirected branch must still reach a
surviving jump or its direct target.

[link.py](link.py) changes only the corresponding listing lines, adds
private labels and slides deferred storage by the reduction in size.
It independently reconstructs the load segment, RUNAD and all relocation
values from the control image. Each original-origin assembly must
match with both LF and CRLF inputs. A second assembly moves the origin
by `$0200` and must match the independent relocation at that origin.

[workload.py](workload.py) combines the [linked TN runner](../6502-outline-pair/workload.rs)
with the [current dispatch checks](../../../tools/vm-runtime-tests/tests/tn_dispatch.rs#L416).
The adapter verifies LF and CRLF inputs. The hooks read routine entry
addresses from the new MADS labels. Inline data precedes the changed
code. The original source listing comments elsewhere are diagnostic.

[check.py](check.py) compares the selected local count against exhaustive
per-routine enumeration under the same allowed transfers. Each branch
can remove at most one jump and must reach a surviving match in the
final layout. The CPU check executes each source branch and the relevant
jump, stopping at the corresponding successor. The script also checks
the signed displacement boundaries and the three-byte forward shift.

## Reading the tables

* [images.csv](images.csv) lists every input. `five` counts exact
  single-condition branches skipping a three-byte jump in the same
  terminator. `eligible_five` counts individual matches before pinning.
  `eight` counts two-jump terminators. `use_jump` and `use_arm` count
  local selections by retained target type. The four final columns are
  total bytes saved against the same production control.
* [trials.csv](trials.csv) lists five modes for the 22 images where
  any trial changed code. Identical plans reuse the first entry named
  in `artifact`. Follow that column to find the corresponding execution
  and timing rows.
* [sites.csv](sites.csv) contains one row per change per distinct
  artifact. PCs are hexadecimal. `target` is the deleted jump's original
  destination. `kept` is the retained jump's original PC, empty for a
  direct shortcut. `branch_to` is the new branch destination.
  The two cycle differences are new minus old on the path through the
  deleted jump and the other path, respectively.
* [timings.csv](timings.csv) lists TN workloads at `$2C00`. The copy
  arena pointer is hexadecimal. Peak stack is in bytes and the remaining
  workload columns are CPU cycles.

The scratch directory can be discarded after comparison.
