# Policy D measurements

Both revisions produced the same values. Trial counts cover parameter homes and cross-call homes. DM1 lists ascending and descending cycles in that order.

| Case | Origin | XEX bytes | Parameter trials | Cross-call trials | Sort cycles |
| --- | --- | ---: | ---: | ---: | ---: |
| Sort-cart | `$3000` | 3,855 | 2 | 1 | 1,706,721 / 1,449,960 |
| Sort-standalone | `$3000` | 4,722 | 2 | 1 | 1,736,283 / 1,471,116 |
| Sort2-cart | `$3000` | 2,205 | 2 | 1 | 201,534 |
| Sort2-standalone | `$3000` | 2,696 | 2 | 1 | 203,160 |
| TN-cart | `$2C00` | 9,427 | 1 | 1 | — |
| TN-standalone | `$2C00` | 9,566 | 1 | 1 | — |
| Kal-cart | `$5000` | 3,101 | 2 | 1 | — |
| Kal-standalone | `$5000` | 4,022 | 2 | 1 | — |

## Scalar homes

Parentheses give the retained MIR block of each blocking call. The same object appears once per program.

| Case | Object | Bytes | ActionCart | Standalone | Blocking calls or placement |
| --- | --- | ---: | --- | --- | --- |
| Sort | `Partition.low` | 2 | `$308B` | `$308B` | Swap (1), Swap (3), Swap (5) |
| Sort | `Partition.high` | 2 | `$308D` | `$308D` | Swap (1), Swap (3), Swap (5), Swap (16) |
| Sort | `Partition.i` | 2 | `$308F` | `$308F` | Swap (16), Swap (18) |
| Sort | `Partition.j` | 2 | `$3091` | `$3091` | Swap (16) |
| Sort | `Partition.pivot` | 2 | `$3093` | `$3093` | Swap (16) |
| Sort | `Partition.mid` | 2 | `$3095` | `$3095` | Swap (1), Swap (3) |
| Sort2 | `Partition.low` | 2 | `$3010` | `$3010` | Swap (1), Swap (3), Swap (5) |
| Sort2 | `Partition.high` | 2 | `$3012` | `$3012` | Swap (1), Swap (3), Swap (5), Swap (16) |
| Sort2 | `Partition.i` | 2 | `$3014` | `$3014` | Swap (16), Swap (18) |
| Sort2 | `Partition.j` | 2 | `$3016` | `$3016` | Swap (16) |
| Sort2 | `Partition.pivot` | 2 | `$3018` | `$3018` | Swap (16) |
| Sort2 | `Partition.mid` | 2 | `$301A` | `$301A` | Swap (1), Swap (3) |
| TN | `Copy.mem` | 2 | `$2F94` | `$2F94` | Bget (15), SwapWin (22), Bput (24), SwapWin (24) |
| TN | `Copy.len` | 2 | `$2F96` | `$2F96` | Bget (15), Bput (24) |
| TN | `Copy.files` | 1 | `$2F98` | `$2F98` | Bget (15), Window (19), SwapWin (22), Bput (24), SwapWin (24) |
| TN | `Copy.j` | 1 | `$2F99` | `$2F99` | SwapWin (0), Window (9), Bget (15), Window (19), SwapWin (22), Bput (24), SwapWin (24) |
| TN | `Copy.k` | 1 | `$2F9A` | `$2F9A` | SwapWin (22), Bput (24), SwapWin (24) |
| TN | `Copy.flag` | 1 | `$2F9B` | `$2F9B` | Window (9), Window (19), SwapWin (22), Bput (24), SwapWin (24) |
| TN | `Copy.diskswap` | 1 | `$2F9C` | `$2F9C` | SwapWin (4), Window (9), Bget (15), Window (19), SwapWin (22), Bput (24), SwapWin (24) |
| TN | `Copy.isopen` | 1 | `$2F9D` | `$2F9D` | Window (9), Bget (15), Window (19), SwapWin (22) |
| Kal | `GetParam.param` | 2 | `$52CB` | `$52DD` | 6-byte frame, no eligible contiguous capture frame |
| Kal | `GetParam.cur` | 2 | `$52CD` | `$52DF` | 6-byte frame, no eligible contiguous capture frame |
| Kal | `GetParam.initial` | 2 | `$52CF` | `$52E1` | 6-byte frame, no eligible contiguous capture frame |
| Kal | `GetParam.resultC` | 2 | `$00E0` | `$00E0` | Resident |
