# Native deser-derive comparison

## Released-crate re-measure (2026-11-29, authoritative)

Baseline: `deser` / `deser-derive` / `deser-json` **=0.10.2** from crates.io,
all three derives built under one profile. **A** is the reference port with
the `crate::attrs` / `crate::ty` re-export layer, **B** the native winnow-syn
port. Runtime 10.2 / 10.1 / 10.4 ms and dylibs 2,866,256 / 2,170,152 /
2,235,672 B (syn / A / B); one syn binary had a 10.8 ± 2.8 ms outlier. Warm
derive rebuild with the harness profile: 8,132 / 4,169 / 5,114 ms; with plain
release: 4,247 / 3,028 / 3,064 ms. User binaries are 660,512 B. A and B are
1.95× / 1.59× faster with matching profiles. Full caveats are in `../deserde-test/derive-check/BENCH.md`;
the tables below are from earlier checkout-based runs.

Workspace: `/home/lu_zero/Sources/deserde-test/deser-wsyn-check/`. The native
crate `deser-derive-wsyn` imports `winnow_syn::{attrs, ty, expr, generics,
derive, emit}` directly; there is no `crate::attrs` / `crate::ty` re-export
layer. All 397 copied deser integration tests and 63 crate tests pass.

## 2026-11-29 refresh (current numbers)

Same host and toolchain, real cargo, `winnow-syn` ee7133f, **released**
`deser` / `deser-json` 0.10.2 crates (`=0.10.2` in the lockfile). hyperfine
`--warmup 3 --runs 20`: 10.3 ± 0.4 ms (syn), 10.2 ± 0.3 ms (reference winnow),
10.4 ± 0.2 ms (native), all printing `2005000`. User binaries are 660,512 B.
Stripped proc-macro wrapper dylibs: 2,866,096 / 2,170,144 / 2,235,664 B. Warm
derive-payload rebuild, three runs: 3,963 / 4,158 / 5,004 ms. Cold derive
build, two runs: 5,147 / 5,446 / 6,377 ms. App rebuild, three runs: 2,244 /
2,243 / 2,307 ms. Those rebuild numbers compare different release profiles:
syn uses the default profile in `deser`, the ports use thin LTO, one codegen
unit and stripping in the harness. With
`CARGO_PROFILE_RELEASE_{LTO=off,CODEGEN_UNITS=16,STRIP=none,DEBUG=0}` applied
to all three, warm rebuilds are 4,021 / 3,091 / 3,128 ms: the ports are 1.30×
/ 1.29× **faster** with matching profiles. `cargo check --release` is
1,154 / 1,434 / 1,484 ms, so the ports do cost more to type-check (~10.3k
lines against syn's 8.7k), but plain-release codegen still wins. Full cold app
builds, which use the harness profile on both sides, are 6,440 / 6,669 /
6,666 ms. The native rewrite's dylib is 65 KB larger than the reference port;
runtime and app rebuild are parity. The tables below are from the earlier run.

| setup | source LOC | stripped proc-macro dylib |
|---|---:|---:|
| `deser-derive` (syn 3) | 8,669 | 2,340,048 B |
| `deser-derive-winnow` (reference winnow port) | 10,272 | 2,170,176 B |
| `deser-derive-wsyn` (native rewrite) | 10,279 | 2,170,192 B |

The native rewrite is source-size neutral and dylib-size identical to the
reference winnow port. Both are ~7% smaller than the syn dylib in this build.

## Derive crate rebuild (warm deps, interleaved, mtimes restored)

| | runs (ms) | mean, first run excluded |
|---|---:|---:|
| syn | 3820 / 3709 / 3813 | 3,781 |
| reference winnow | 5504 / 3900 / 3826 / 4441 / 3832 / 3806 | 3,961 |
| native winnow | 6235 / 4734 / 4727 / 4862 / 4817 / 4729 | 4,774 |

Excluding the first cold-ish sample, the native rewrite rebuilds about
**1.21× slower than the reference winnow port** and **1.26× slower than syn**.
That is the opposite of the earlier deser spike result (winnow 1.34× faster
than syn). The bodies of the native modules are import-only rewrites of the
reference; no behavioral difference was found, so this is likely compile-time
noise or name-resolution cost from direct imports rather than a semantic gap.
It should be re-measured on a quieter host before drawing a firm conclusion.

## User binary and runtime

All three release binaries are 660,512 bytes and print `2005000`.
`hyperfine --warmup 3 --runs 15`: 11.2 ms (syn, high variance), 10.2 ms
(reference winnow), 10.2 ms (native) — parity within noise.

## Conclusion

Removing the re-export layer preserved behavior exactly but did **not** change
binary size or runtime, and the observed rebuild time is slightly worse than
the reference winnow port. As with the args rewrite, the value is API
clarity: each module now states its winnow-syn dependencies directly, and the
crate no longer pretends `attrs`/`ty`/`expr` are its own modules.
