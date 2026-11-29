# Three-way comparison: syn / shim port / native port

## Released-crate re-measure (2026-11-29, authoritative)

With `winnow-args` / `winnow-args-derive` **=0.6.5** from crates.io and all
three derives built under one profile: runtime 9.0 / 8.9 / 9.1 ms, dylibs
3,602,584 / 2,575,672 / 2,439,424 B, warm derive rebuild 12,919 / 10,877 /
10,067 ms (harness profile) or 8,559 / 6,591 / 7,326 ms (plain release), for
syn / A / B. **A** is the shim-based port, **B** the native winnow-syn port;
they are 1.19× / 1.28× faster than syn with matching profiles. B saves 136 KB
of dylib over A. Full caveats are in
`../deserde-test/args-check/BENCH.md`; the tables below are from earlier
checkout-based runs.

Measured 2026-11-28, same toolchain and methodology as
[`ARGS-BENCH.md`](ARGS-BENCH.md). All three derives pass the same 437 copied
winnow-args tests, including the 7 trybuild UI cases.

## 2026-11-29 refresh (current numbers)

With the **released** `winnow-args` 0.6.5 crate (`=0.6.5` in the lockfile),
hyperfine `--warmup 3 --runs 20` gave 9.1 ± 0.3 ms (syn), 9.2 ± 0.3 ms (shim)
and 9.2 ± 0.2 ms (native); a
second syn binary in the native workspace showed 9.4 ± 0.9 ms with an outlier.
Stripped dylibs: 3,602,648 / 2,575,672 / 2,439,424 B. Warm derive rebuild,
three runs: 10,041 / 10,804 / 10,269 ms. Cold derive build, two runs: 11,624 /
11,827 / 11,272 ms. App rebuild, three runs: 2,195 / 2,176 / 2,167 ms. User
binaries are all 398,328 B. Removing the shim saves 136 KB of dylib; its
rebuild effect depends on the profile (see below). Runtime stays at parity.

The rebuild figures above mix profiles: syn has `debug = 1` and no LTO, the
ports have thin LTO, one codegen unit and stripping. Normalizing all three to
`CARGO_PROFILE_RELEASE_{LTO=off,CODEGEN_UNITS=16,STRIP=none,DEBUG=0}` gives
9,154 / 6,638 / 7,365 ms, so the ports are 1.38× / 1.24× faster with matching
profiles (native is 11% slower than shim here). `cargo check --release` is
1,409 / 1,499 / 1,402 ms: type-checking is not the cause. Full cold app builds share the harness profile and are
9,206 / 9,558 / 9,502 ms. The tables below are from the earlier run.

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
(~1,600 lines fewer than the shim port, ~1,300 fewer than syn). Its rebuild
effect is profile-dependent (see the 2026-11-29 refresh above); the large
dylib-size win is already present in either winnow port. Runtime and generated
binaries are unchanged.
