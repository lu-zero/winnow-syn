# winnow-args-derive benchmark: syn vs winnow-syn

## Released-crate re-measure (2026-11-29, authoritative)

Baseline: `winnow-args` / `winnow-args-derive` **=0.6.5** from crates.io, all
three derives built under one profile. hyperfine `--warmup 3 --runs 20`,
checksum `280000`. **A** is the shim-based port, **B** the native winnow-syn
port. Runtime 9.0 / 8.9 / 9.1 ms and dylibs 3,602,584 / 2,575,672 / 2,439,424 B
(syn / A / B). Warm derive rebuild with the harness profile: 12,919 / 10,877 /
10,067 ms; with plain release: 8,559 / 6,591 / 7,326 ms. User binaries are
398,328 B. A and B are 1.19× / 1.28× faster with matching profiles. See
`../deserde-test/args-check/BENCH.md` for the full caveats; the tables below
are from earlier checkout-based runs.

Measured 2026-11-28 on Linux aarch64, rustc/cargo 1.100.0, real cargo
`/home/lu_zero/.cargo/bin/cargo` (no cache wrapper for compile timings).

## 2026-11-29 refresh (current numbers)

Re-measured on the same host with the **released** `winnow-args` 0.6.5 crate
from crates.io (`=0.6.5` in the lockfile) and all three derives in one
comparison. All four binaries print `280000`.
Full methodology and reproduce commands are in
`../deserde-test/args-check/BENCH.md`; the tables below are from the earlier
run.

| setup | runtime, 20 runs | app rebuild | derive rebuild (3 runs) | cold derive build | stripped dylib |
|---|---:|---:|---:|---:|---:|
| syn 2 | 9.1 ± 0.3 ms | 2,195 ms | 10,041 ms | 11,624 ms | 3,602,648 B |
| shim port | 9.2 ± 0.3 ms | 2,176 ms | 10,804 ms | 11,827 ms | 2,575,672 B |
| native port | 9.2 ± 0.2 ms | 2,167 ms | 10,269 ms | 11,272 ms | 2,439,424 B |

User binaries are 398,328 B in all three setups. The win is dylib size
(1.40× / 1.48× smaller than syn); runtime and app rebuild are parity. Dropping
the shim saves 136 KB of dylib; its rebuild effect depends on the profile
(see below).

The derive-rebuild column above compares different release profiles: syn is
built with `debug = 1` and no LTO, the ports with thin LTO, one codegen unit
and stripping. With `CARGO_PROFILE_RELEASE_{LTO=off,CODEGEN_UNITS=16,STRIP=none,DEBUG=0}`
applied to all three, rebuilds are 9,154 / 6,638 / 7,365 ms: the ports are
1.38× / 1.24× **faster** with matching profiles (the native port is 11%
slower than the shim port there, reversing the harness-profile ordering).
`cargo check --release` is 1,409 / 1,499 / 1,402 ms, so the apparent slowdown
is codegen/profile, not type-checking. Full cold app builds use the same harness profile on both sides
(9,206 / 9,558 / 9,502 ms), a real 1–4% difference.

The two app crates in `/home/lu_zero/Sources/deserde-test/args-check/bench/`
include the **same** `bench-source.rs`: a `ValueEnum`, an `Occurrence` enum,
an `Args` struct for the occurrence sequence, a `Subcommand` enum with a
nested `Args` struct, and a top-level `Args` struct. Each iteration parses
two command lines 20,000 times. Both binaries print `280000`.

| setup | derives |
|---|---|
| `bench-args-syn` | real `winnow-args` 0.6.5 with `winnow-args-derive` (syn 2) |
| `bench-args-winnow` | harness facade with the four winnow-syn ports |

## Runtime (`hyperfine --warmup 2 --runs 10`, release, stripped)

| | mean | range |
|---|---:|---:|
| syn | 9.1 ms ± 0.2 | 8.8 – 9.4 ms |
| winnow-syn | 8.9 ms ± 0.4 | 8.6 – 9.9 ms |

Summary: winnow-syn `1.02 ± 0.05` times faster — within noise. This is
expected: the generated impls are behaviorally equivalent and both binaries
print the same checksum.

## User binary (release, `lto = "thin"`, `codegen-units = 1`, stripped)

| | bytes |
|---|---:|
| syn | 398,328 |
| winnow-syn | 398,328 |

Identical size. Hash differs only because of crate names in symbols.

## Proc-macro dylib (release, stripped)

| | bytes |
|---|---:|
| `winnow-args-derive` (syn) | 3,012,424 |
| `winnow-args-derive-winnow` (winnow-syn) | 1,723,712 |

The winnow-syn dylib is **1.75× smaller**, consistent with the deser spike.

## Derive crate rebuild (isolated target dirs, deps warm, source mtime touched)

Six runs each; runs 4–6 were interleaved to reduce drift. Original mtimes
were restored after every run.

| | runs (ms) | mean | interleaved mean |
|---|---|---:|---:|
| syn | 9241 / 9868 / 11230 / 9121 / 9064 / 9282 | 9,634 ms | 9,156 ms |
| winnow-syn | 10180 / 10154 / 10160 / 10059 / 10218 / 10244 | 10,169 ms | 10,174 ms |

Unlike the deser spike (where winnow-syn rebuilt 1.34× faster), here syn is
about **1.11× faster** in the interleaved runs. Both derive crates are
~8.8k–9.7k lines; the winnow port carries the syn-shaped shim in
`args_syn.rs`, so the source volume is comparable. The syn-only first session
had an 11.2 s outlier; the interleaved numbers are the more reliable ones.

## App rebuild (derive expansion only, warm deps)

| | runs (ms) | mean (excluding cold outlier) |
|---|---:|---:|
| syn | 8829 / 2142 / 2135 / 2122 / 2129 | 2,132 ms |
| winnow-syn | 2135 / 2112 / 2129 / 2124 / 2127 | 2,125 ms |

Equivalent within noise; the first syn run was a cold-cache outlier.

## Interpretation

For this workload the win is dylib size (1.75× smaller), not speed: runtime,
user binary size and app rebuild are at parity, and derive-crate rebuild is
slightly *in favor of syn*. This differs from the deser port, where winnow-syn
won the rebuild by 1.34×. The args port's local syn-shaped compatibility shim
likely erodes the compile-time advantage.

## Reproduce

```sh
cd /home/lu_zero/Sources/deserde-test/args-check
cargo build --release --offline -p bench-args-syn -p bench-args-winnow
hyperfine --warmup 2 --runs 10 \
  ./target/release/bench-args-syn ./target/release/bench-args-winnow
# Derive rebuilds: use separate CARGO_TARGET_DIR values, warm once, touch the
# derive crate's source, time `cargo build --release --offline -p <derive>`,
# then restore the original mtime with `touch -d @<orig>`.
```
