# Three-way comparison: syn / shim port / native port

Measured 2026-11-28, same toolchain and methodology as
[`ARGS-BENCH.md`](ARGS-BENCH.md). All three derives pass the same 437 copied
winnow-args tests, including the 7 trybuild UI cases.

| setup | path | source LOC | deps |
|---|---|---:|---|
| syn | `winnow-args/winnow-args-derive` | 9,679 | syn 2, quote, proc-macro2 |
| shim port | `deserde-test/args-check/winnow-args-derive-winnow` | 10,025 | winnow-syn + 1,043-line `args_syn.rs` shim |
| native port | `deserde-test/args-wsyn-check/winnow-args-derive-wsyn` | 8,392 | winnow-syn only, no shim |

## Proc-macro dylib (release, stripped)

| | bytes | vs syn |
|---|---:|---:|
| syn | 3,012,424 | 1.00× |
| shim port | 1,723,712 | 1.75× smaller |
| native port | 1,718,536 | 1.75× smaller |

Removing the shim saves only ~5 KB in the dylib; almost all of the size win
comes from not linking syn.

## Derive crate rebuild (warm deps, source mtime touched)

Interleaved pairs, three runs each, original mtimes restored.

| | runs (ms) | mean | relative |
|---|---:|---:|---:|
| syn | 9286 / 10209 / 9432 | 9,642 | 1.00× |
| shim port | 10653 / 10685 / 10784 | 10,707 | 1.11× slower |
| native port | 9895 / 10520 / 9971 | 10,129 | 1.05× slower |

A separate interleaving of shim vs native gave 10,707 ms vs 10,129 ms, so
removing the shim recovers roughly half the rebuild gap to syn; the remaining
~5% is within session noise (syn vs native in the other pairing was only
1.02×).

## Cold full build (fresh target dir, deps included)

| | runs (ms) | mean |
|---|---:|---:|
| syn | 12327 / 11055 | 11,691 |
| shim port | 11532 / 11466 | 11,499 |
| native port | 11284 / 11405 | 11,344 |

Cold builds slightly favor the winnow side, as winnow-syn is ~14.7k lines
versus syn 2's ~50k lines.

## User binary and runtime

All three release binaries are 398,328 bytes and print `280000`.
`hyperfine --warmup 5 --runs 20` gave 9.4 / 9.4 / 8.9 ms (syn / shim /
native), but variance was high on this host; treat runtime as parity.

## Conclusion

Dropping the compatibility shim mainly improves **source clarity and volume**
(~1,600 lines fewer than the shim port, ~1,300 fewer than syn) and closes about
half of the warm rebuild gap. The large dylib-size win is already present in
either winnow port. Runtime and generated binaries are unchanged.
