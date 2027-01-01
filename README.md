# winnow-syn

Parsers for the Rust syntax that derive macros read, built with
[winnow](https://crates.io/crates/winnow) on `proc_macro2` tokens. It builds
with rustc 1.71 or newer (checked with 1.71.0 through 1.100.1); the benchmark
pins rustc 1.100.0 for its numbers.

## Why

A derive built on winnow-syn should be smaller and faster to build than the
same derive on syn, with the same features and output. Its error messages
should match too, apart from the differences
[docs/CHECKLIST.md](docs/CHECKLIST.md) records. [bench/RESULTS.md](bench/RESULTS.md)
says where we are, including where we are behind;
[bench/README.md](bench/README.md) explains how the comparison stays fair.

![How the derives compare with syn](docs/performance.svg)

The biggest win, not building syn at all, comes only when every proc macro in
a build avoids it. Each derive still gets smaller and builds faster on its own.

## What it parses

winnow-syn does not parse all of Rust: what a derive does not need — fn
bodies, initializers, generic defaults — stays as tokens, parsed on demand.
It parses derive input and the helper attributes a derive defines, and with
the `full` feature the whole type, expression, pattern and item grammar.
Each layer is a Cargo feature, so a derive only compiles what it uses:

| feature | adds |
|---|---|
| (always) | `SpanError`, the token parsers |
| `grammar` | `Tokens`, `P` and the parsers to write attribute grammars with |
| `attrs` | attributes, and the `MetaItem` API |
| `types`, `generics` | types, paths, generics and `where` clauses |
| `derive` | `DeriveInput`: structs, enums and unions |
| `diagnostics` | `compile_error!` output and spans |
| `attr-values` | where an expression in an attribute ends, without parsing it |
| `meta` | `cfg_attr`, doc comments and the older meta API |
| `meta-derive` | a darling-style config layer on `meta`: `FromAttributes`, `Flag`, `ConfigError` and `impl_from_meta!` |
| `parse-quote` | `parse_quote!` and `ParseQuote`, building AST nodes from tokens |
| `expr`, `pat`, `item` | expressions, patterns and items |
| `visit` | `Visit`, `VisitMut` and `Fold`, traversal of the AST |
| `full` (default) | everything above except `meta-derive` |

A derive usually needs `derive` and `diagnostics`:

```toml
winnow-syn = { version = "0.1", default-features = false, features = ["derive", "diagnostics"] }
```

![Coverage against syn](docs/features.svg)

The crate-level docs (`cargo doc --open`) walk through a complete example
derive.

## Ported derives

[`ports/`](ports/Cargo.toml) has five derives ported from syn, each compared
with the released derive by `just bench`:

- **`args-native`** - winnow-args-derive 0.6.8, adapted from the released
  derive. The released derive's own suite passes against it - behaviour, UI,
  spec fragments and doctests - run from the winnow-args repository with the
  derive swapped for this port. Setting `WINNOW_ARGS_SPEC` compiles its
  fragment emitter; without it that code is left out of the build, and
  `just check` compiles and tests it once.
- **`deser-native`** - deser-derive 0.10.2. Its 397 derive tests pass, and so
  do the port's own in [`ports/deser-native/tests/`](ports/deser-native/tests).
  The conformance walk needs a deser checkout at `DESER_SRC` and skips without
  it.
- **`thiserror-native`** - thiserror 2.0.21. Its tests pass, and
  [`tools/thiserror-suite`](tools/thiserror-suite) checks that the expansions
  and messages match the released derive's.
- **`miette-native`** - miette-derive 7.6.0. Its tests pass and the expansions
  match, apart from one message: syn's "unexpected end of input, " prefix
  ([`tools/miette-suite`](tools/miette-suite)).
- **`bon-native`** - bon-macros 3.10.3, adapted from the released source. Its
  runtime tests pass; its compile-fail diagnostics are not yet identical to
  the released derive's. [bench/RESULTS.md](bench/RESULTS.md) has the numbers.

[skills/port-syn-derive](skills/port-syn-derive/SKILL.md) says how to port
another one, with a [syn → winnow-syn map](skills/port-syn-derive/references/rosetta.md)
and a script that compares a port with the original.

## Layout

| path | what it is |
|---|---|
| `winnow-syn/` | the library |
| `winnow-syn/tests/` | the library's tests, many against syn 3 |
| `winnow-syn/examples/` | `show` parses and prints a struct; `bench` times `derive_input` against syn |
| `ports/` | the ported derives, in their own workspace |
| `bench/` | the benchmark, in its own workspace |
| `docs/` | the status and release notes; `tools/docs_svgs.py` draws the figures, and `just release-card` renders `release-template.svg` |
| `winnow-syn-compat/` | a syn 3 facade, to help migrate; `compiler-check/` compares it with syn inside rustc |
| `tools/syn-compare/` | compares the library with syn on the crates of a registry |
| `tools/*-suite/` | runs miette's and thiserror's tests with their ports |
| `skills/port-syn-derive/` | how to port a derive |
| `skills/winnow-1/` | the winnow 1.x API, with runnable checks |

The `history` branch has the plans and notes from before this layout.

## Checking

```sh
just check              # formatting, the library's and the ports' tests, the benchmark cases
just compare <registry> # no differences from syn on a cargo registry's crates
just bench-quick        # one round of the benchmark, not saved
```

[CONTRIBUTING.md](CONTRIBUTING.md) has the rules.

## License

MIT OR Apache-2.0, at your option.
