# winnow-syn (spike)

> [!WARNING]
> This is a **graduated proof of concept**, not a released or stable library.
> The copied deser 0.10.2 and winnow-args 0.6.5 derive suites pass, but the
> public API is provisional and **will change radically**. There are no semver
> guarantees yet; see the
> [API ergonomics backlog](docs/CHECKLIST.md#api-ergonomics-backlog-pending).

## Performance

The goal is for derives built on this crate to be smaller and faster than the
same derives built on syn. [bench/RESULTS.md](bench/RESULTS.md) says where we
are, including where we are behind. `just bench` generates it, and
[bench/README.md](bench/README.md) explains how the comparison is kept fair.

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
cargo test --offline           # 136 library + 25 integration tests
cargo fmt --check
cargo run --offline --example show
cargo run --release --offline --example bench -- 20000
```

The last command is a parse-only microbenchmark against syn; it does not
measure code generation. `just bench` is the
end-to-end comparison.

## Pay-what-you-use sizes

`size-demo/` has two proc-macro crates with different feature sets. They show
how to leave out whole grammar layers. They are not a benchmark.

## Derive ports A and B

Both ports use this crate, but through different API surfaces:

- **A** — winnow-syn behind a compatibility layer: `args_syn.rs` in the args
  derive, the `crate::attrs`/`crate::ty` re-exports in `deser-derive-winnow`.
- **B** — native use of winnow-syn's AST and `emit` API:
  `winnow-args-derive-wsyn` and `deser-derive-wsyn`, with no shim.

Both are in [`bench/cases`](bench/README.md), next to the syn derives that they
are compared with.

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

## The larger build

- [docs/CHECKLIST.md](docs/CHECKLIST.md) — what exists, what is missing,
  the comparison with syn, and the attribute dependency map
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
- [skills/port-syn-derive](skills/port-syn-derive/SKILL.md) — how to port a syn derive, and the syn → winnow-syn [API map](skills/port-syn-derive/references/rosetta.md)
- [docs/ARGS-PORT.md](docs/ARGS-PORT.md) — sufficiency check against winnow-args-derive
- [bench/README.md](bench/README.md) — the benchmark, and how it is kept fair
- [docs/SYN-FACADE.md](docs/SYN-FACADE.md) — the syn 3 facade in `compat/`, a migration aid
- [tools/syn-compare](tools/syn-compare/README.md) — compares results with syn on real crates
- [docs/WINNOW-STYLE.md](docs/WINNOW-STYLE.md) — how the parsers use winnow, and why

Current status: 136 library + 25 integration tests pass, the full `deser`
checkout parses (1356 attributes, 1681 derive-shaped items), and `quote!`
emission covers structs and all four enum representations. Both derive ports
pass their copied suites against the released 0.10.2 and 0.6.5 crates.
See [docs/CHECKLIST.md](docs/CHECKLIST.md) for the remaining grammar TODOs and
the API ergonomics backlog, and [bench/RESULTS.md](bench/RESULTS.md) for numbers.
