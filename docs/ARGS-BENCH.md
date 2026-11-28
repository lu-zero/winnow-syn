# winnow-args-derive benchmark: syn vs winnow-syn

Measured 2026-11-28 on Linux aarch64, rustc/cargo 1.100.0, real cargo
`/home/lu_zero/.cargo/bin/cargo` (no cache wrapper for compile timings).

The two app crates in `/home/lu_zero/Sources/deserde-test/args-check/bench/`
include the **same** `bench-source.rs`: a `ValueEnum`, an `Occurrence` enum,
an `Args` struct for the occurrence sequence, a `Subcommand` enum with a
nested `Args` struct, and a top-level `Args` struct. Each iteration parses
two command lines 20,000 times. Both binaries print `280000`.

| setup | derives |
|---|---|
| `bench-args-syn` | real `winnow-args` 0.6.5 with `winnow-args-derive` (syn 3) |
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
