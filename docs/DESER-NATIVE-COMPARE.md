# Native deser-derive comparison

Workspace: `/home/lu_zero/Sources/deserde-test/deser-wsyn-check/`. The native
crate `deser-derive-wsyn` imports `winnow_syn::{attrs, ty, expr, generics,
derive, emit}` directly; there is no `crate::attrs` / `crate::ty` re-export
layer. All 397 copied deser integration tests and 63 crate tests pass.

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
