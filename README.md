# winnow-syn (spike)

> [!WARNING]
> This is a **graduated proof of concept**, not a released or stable library.
> The copied deser 0.10.2 and winnow-args 0.6.5 derive suites pass, but the
> public API is provisional and **will change radically**. There are no semver
> guarantees yet; see the
> [API ergonomics backlog](docs/CHECKLIST.md#api-ergonomics-backlog-pending).

## Performance at a glance

Against released `winnow-args` 0.6.5 and `deser` 0.10.2, with one release
profile on every side and the mbx cargo wrapper bypassed:

- Proc-macro dylibs are **1.28–1.48× smaller** than the syn-based derives.
- Derive crates rebuild **1.17–1.95× faster** (A: 1.19–1.40×, B: 1.17–1.59×,
  depending on workload and profile).
- Generated programs run at parity with syn and user binaries are the same
  size.

The figure shows **relative** numbers, not absolutes: the top panel is rebuild
**speedup** against syn (syn = 1.00×, longer is faster), the bottom panel is
**dylib size** against syn (syn = 100%, shorter is smaller). **A** is the
shim-based port, **B** the native winnow-syn API.

![Derive rebuild speedup and relative proc-macro dylib size, A and B against syn](./docs/performance.svg)

Absolute times, methodology and caveats are in [docs/BENCH.md](./docs/BENCH.md).
Regenerate the figure with `python3 scripts/bench_graph.py docs/performance.svg`.

## Overview

A **pay-what-you-use Rust-syntax subset** for derive macros, built on winnow
1.0.5. It covers the syntax derive macros need — broadly at par with syn 3.0.6
for derive input — instead of all of Rust, and each layer is a Cargo feature:

```text
tokens (always) ──> attrs ───────────> derive
                └─> types ─> generics ─┘
```

| feature | module | what it parses |
|---|---|---|
| (always) | `lib.rs` | `&[TokenTree]` input, span-aware `SpanError`, `ident`, `punct`, `keyword`, `group_with`, `angle_args`, `split_commas` |
| `attrs` | `attrs.rs`, `meta.rs` | attributes, nested meta, `cfg_attr`, doc-comment text |
| `paths` | `path.rs` | paths with `::`, `QSelf`, generic args |
| `types` | `ty.rs` | refs, tuples, arrays, bare fn, `dyn`/`impl` bounds, `!`, `_`, opaque fallback |
| `generics` | `generics.rs` | lifetime/type/const params, bounds, `where` predicates |
| `expr` | `expr.rs`, `expr_ops.rs`, `expr_control.rs` | literals, calls, casts, closures, control flow, `emit` helpers |
| `pat` | `pat.rs` | patterns, bindings, guards |
| `derive` | `derive.rs` | `struct`/`enum`/`union` items, fields, variants, visibility, attributes |
| `item` | `item.rs` | item forms through `impl` and macros |
| `diagnostics` | `error.rs`, `error_lex.rs` | `Spanned`, token-exact spans, `compile_error!` rendering |
| `full` | — | all of the above (default) |

Enable only what you need, e.g.:

```toml
winnow-syn = { path = "path/to/winnow-syn", default-features = false, features = ["attrs"] }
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
cargo test --offline           # 134 library + 7 integration tests
cargo fmt --check
cargo run --offline --example show
cargo run --release --offline --example bench -- 20000
```

The last command is a parse-only microbenchmark against syn; it does not
measure code generation. The derive benchmarks in [docs/BENCH.md](./docs/BENCH.md)
are the meaningful end-to-end comparison.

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

## Derive ports A and B

Both ports use this crate, but through different API surfaces:

- **A** — winnow-syn behind a compatibility layer: `args_syn.rs` in the args
  derive, the `crate::attrs`/`crate::ty` re-exports in `deser-derive-winnow`.
- **B** — native use of winnow-syn's AST and `emit` API:
  `winnow-args-derive-wsyn` and `deser-derive-wsyn`, with no shim.

Their relative rebuild speed and dylib size are plotted at the top; absolute
times are in [docs/BENCH.md](./docs/BENCH.md).

## Limitations / next steps

- Not a full Rust grammar: missing `Expr::Group`/`Let`/`RawAddr`,
  `Pat::Type`/`Const`/`Guard`, `Item::TraitAlias`, `Type::Group`, typed
  lifetime/const generic arguments and some literal forms. The
  [grammar TODO list](docs/CHECKLIST.md#grammar-parity-with-syn-306) is current.
- Some syntax is kept as opaque tokens: cast types, fn bodies, array lengths,
  control-flow patterns and complex const expressions.
- Most winnow combinators used here are generic ones (`any`, `peek`,
  `verify_map`); byte/text combinators add nothing for token trees.
- The derive APIs are still rough: parser entry points, meta/attribute and
  generics types, emission helpers and diagnostics all need consolidation.
  The [API ergonomics backlog](docs/CHECKLIST.md#api-ergonomics-backlog-pending)
  tracks the work; expect breaking changes.

This is a graduated proof of concept, not a drop-in syn replacement. The
grammar is broadly at parity with syn 3.0.6 for derive input, but the API will
change radically before it should be depended on.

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
- [docs/BENCH.md](docs/BENCH.md) — released-crate benchmark tables and caveats
- [docs/ARGS-BENCH.md](docs/ARGS-BENCH.md) — syn vs winnow-syn benchmark for the args port
- [docs/ARGS-NATIVE-COMPARE.md](docs/ARGS-NATIVE-COMPARE.md) — syn / shim / native three-way comparison
- [docs/DESER-NATIVE-COMPARE.md](docs/DESER-NATIVE-COMPARE.md) — native deser-derive comparison
- [docs/WINNOW-STYLE.md](docs/WINNOW-STYLE.md) — style review against sibling winnow projects

Current status: 134 library + 7 integration tests pass, the full `deser`
checkout parses (1356 attributes, 1681 derive-shaped items), and `quote!`
emission covers structs and all four enum representations. Both derive ports
pass their copied suites against the released 0.10.2 and 0.6.5 crates.
See [docs/CHECKLIST.md](docs/CHECKLIST.md) for the remaining grammar TODOs and
the API ergonomics backlog, and [docs/BENCH.md](docs/BENCH.md) for numbers.
