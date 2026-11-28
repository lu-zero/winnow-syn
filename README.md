# winnow-syn (spike)

A **pay-what-you-use Rust-syntax subset** for derive macros, built on winnow
1.0.5. It parses exactly the shapes `deser-derive` needs instead of all of
Rust, and each layer is a Cargo feature:

```text
tokens (always) ──> attrs ───────────> derive
                └─> types ─> generics ─┘
```

| feature | module | what it parses |
|---|---|---|
| (always) | `lib.rs` | `&[TokenTree]` input, span-aware `SpanError`, `ident`, `punct`, `keyword`, `group_with`, `angle_args`, `split_commas` |
| `attrs` | `attrs.rs` | `#[path(...)]` attributes, `#[deser(...)]` meta lists, `name = value` |
| `types` | `ty.rs` | paths + generic args, refs, tuples, arrays, bare fn, `dyn`/`impl` bounds, `!`, `_`, opaque fallback |
| `generics` | `generics.rs` | lifetime/type/const params, bounds, `where` predicates |
| `derive` | `derive.rs` | `struct`/`enum`/`union` items, fields, variants, visibility, attributes |
| `full` | — | all of the above (default) |

Enable only what you need, e.g.:

```toml
winnow-syn = { path = "../winnow-syn", default-features = false, features = ["attrs"] }
```

## Design notes

- Input is `&[proc_macro2::TokenTree]`. Winnow's `Stream` is implemented for
  `&[T: Clone + Debug]`, so its generic combinators work on token trees; the
  byte/text modules (`ascii`, `binary`, `simd`) are not used.
- `SpanError` carries a `proc_macro2::Span`, so diagnostics can point at the
  offending token without syn's `Spanned` trait.
- The AST owns its data (no borrowing from the token slice), so parsed items
  can outlive the parse call.
- Anything outside the subset is preserved as `Type::Opaque(TokenStream)`
  rather than rejected — a derive generally only needs to find type
  parameters and spans, not understand every Rust type.

## Verification

```sh
cd /home/lu_zero/Sources/winnow-syn
cargo test --offline           # 9 tests: attrs, types, generics, structs, enums
cargo run --offline --example show
cargo run --release --offline --example bench -- 20000
```

Parsing a representative 28-token struct with generics and a where clause:

| parser | ns/parse |
|---|---:|
| syn 3.0.6 (full grammar) | 15,379 |
| winnow-syn (subset) | 8,398 |

~1.8× faster on this input. This is a microbenchmark of parsing only — no
code generation is involved.

## Pay-what-you-use sizes

`size-demo/` has two proc-macro dylibs built from the same crate with
different feature sets (release, identical profile):

| dylib | unstripped | stripped |
|---|---:|---:|
| `demo-attrs` (`attrs` only) | 613,824 B | 399,392 B |
| `demo-full` (`full`) | 810,536 B | 530,448 B |

For reference, the attribute-parser-only dylibs from the earlier spikes were
464,936 B stripped (unsnn/winnow) and 1,644,560 B stripped (syn). This crate
carries more attribute machinery than the tiny spike, which accounts for the
difference. The point stands: you can leave whole grammar layers out.

## Limitations / next steps

- Not a full Rust grammar: no expressions beyond attribute values, no macros in
  types beyond opaque fallback, no `impl` blocks or traits as items, limited
  path/const-generic handling.
- Where-clause and field parsing use token-slice heuristics rather than a
  complete grammar; unusual syntax (e.g. `for<'a>` HRTBs, `pub(in path)` in
  nested positions) may need extension.
- The winnow combinators used here are mostly generic ones (`any`, `peek`,
  `verify_map`); most of winnow's byte-oriented library offers no leverage on
  token trees.
- A real port would still need to rewrite the ~8.6k lines of `deser-derive`
  codegen against this AST, plus span-preserving emission with `quote!`.

This is a feasibility spike, not a drop-in syn replacement.

## Crate boundary

`winnow-syn` (this crate) is the generic Rust-syntax subset: tokens, paths,
generics, types, expressions, patterns, items, attributes, derive input,
token emission and diagnostics. The deser-specific layer — `#[deser(...)]`
semantics, validation, adapters, code generation and open enums — lives in
the sibling crate `deser-derive/` (`deser-derive-winnow`) in this workspace.
See [docs/SPLIT.md](docs/SPLIT.md).

## The larger build

- [docs/CHECKLIST.md](docs/CHECKLIST.md) — what exists, what is missing for
  deser, the full Rust grammar inventory, and the attribute dependency map
- [docs/PLAN.md](docs/PLAN.md) — work packages, wave structure, agent counts
  and the parallelism estimate (9 primaries, up to 18 children, depth capped
  at two)
- [docs/IMPLEMENTATION-NOTES.md](docs/IMPLEMENTATION-NOTES.md) — how we got
  here and the backstory of the plan
- [docs/DERIVE-CHECK.md](docs/DERIVE-CHECK.md) — the real derive harness and
  its wire-up
- [docs/FAILURE-ANALYSIS.md](docs/FAILURE-ANALYSIS.md) — the 66 failures,
  their root causes and the fixes
- [docs/EXPLICITIZE.md](docs/EXPLICITIZE.md) — implicit state machines found
  and the typed/named-state refactors
- [docs/ROSETTA.md](docs/ROSETTA.md) — syn 3 → winnow-syn API translation
- [docs/SPLIT.md](docs/SPLIT.md) — boundary between winnow-syn and deser-derive-winnow
- [docs/ARGS-PORT.md](docs/ARGS-PORT.md) — sufficiency check against winnow-args-derive
- [docs/ARGS-BENCH.md](docs/ARGS-BENCH.md) — syn vs winnow-syn benchmark for the args port
- [docs/ARGS-NATIVE-COMPARE.md](docs/ARGS-NATIVE-COMPARE.md) — syn / shim / native three-way comparison
- [docs/DESER-NATIVE-COMPARE.md](docs/DESER-NATIVE-COMPARE.md) — native deser-derive comparison
- [docs/WINNOW-STYLE.md](docs/WINNOW-STYLE.md) — style review against sibling winnow projects

After the parallel build: 176 library + 7 integration tests pass, the full
`deser` checkout parses (1356 attributes, 1681 derive-shaped items), and
`quote!` emission covers structs and all four enum representations. Narrow
derive parsing is 1.21× faster than syn; stripped dylibs are 399 KB with
`attrs` only and 662 KB with `full`. See the wave-3 status at the top of the
checklist for the remaining gaps.
