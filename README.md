# winnow-syn

Parsers for the Rust syntax that derive macros read, built with
[winnow](https://crates.io/crates/winnow) on `proc_macro2` tokens.

> [!WARNING]
> Not released yet. The API will change; there are no semver guarantees.
> [docs/CHECKLIST.md](docs/CHECKLIST.md) says what is open.

## Why

A derive built on winnow-syn should be smaller and faster to build than the
same derive on syn, with the same features, output and error messages.
[bench/RESULTS.md](bench/RESULTS.md) says where we are, including where we are
behind, and [bench/README.md](bench/README.md) how the comparison is kept fair.

The biggest win, not building syn at all, only comes when every proc macro in
a build avoids it. Each derive still gets smaller and builds faster on its own.

## What it parses

winnow-syn does not parse all of Rust. It parses derive input, the types and
generics in it, and the helper attributes a derive defines. Each layer is a
Cargo feature, so a derive only compiles what it uses:

| feature | adds |
|---|---|
| (always) | `SpanError`, the token parsers |
| `attrs` | attributes, and parsers to write their grammars with |
| `types`, `generics` | types, paths, generics and `where` clauses |
| `derive` | `DeriveInput`: structs, enums and unions |
| `diagnostics` | `compile_error!` output and spans |
| `attr-values` | where an expression in an attribute ends, without parsing it |
| `meta` | `cfg_attr`, doc comments and the older meta API |
| `expr`, `pat`, `item` | expressions, patterns and items |
| `full` (default) | all of them |

A derive usually needs `derive` and `diagnostics`:

```toml
winnow-syn = { git = "https://github.com/lu-zero/winnow-syn", default-features = false, features = ["derive", "diagnostics"] }
```

`cargo doc --open` shows how to write a derive, with a complete example.

## Ported derives

[`ports/`](ports/Cargo.toml) has four derives ported from syn: winnow-args
0.6.5 (`args-b`), deser 0.10.2 (`deser-b`), thiserror 2.0.21 (`thiserror-b`)
and miette 7.6.0 (`miette-b`). They pass their crates' tests, and the
benchmark compares each with the released derive.
[skills/port-syn-derive](skills/port-syn-derive/SKILL.md) says how to port
another one, with a [syn → winnow-syn map](skills/port-syn-derive/references/rosetta.md)
and a script that compares a port with the original.

## Layout

| path | what it is |
|---|---|
| `src/` | the library |
| `tests/` | the library's tests, many against syn 3 |
| `ports/` | the ported derives, in their own workspace |
| `bench/` | the benchmark, in its own workspace |
| `compat/` | a syn 3 facade, to help migrate; `compat/compiler-check` compares it with syn inside rustc |
| `tools/syn-compare/` | compares the library with syn on the crates of a registry |
| `tools/*-suite/` | runs miette's and thiserror's tests with their ports |
| `skills/port-syn-derive/` | how to port a derive |
| `docs/CHECKLIST.md` | the status |

The `history` branch has the plans and notes from before this layout.

## Checking

```sh
just check          # formatting, the library's and the ports' tests, the benchmark cases
just bench-quick    # one round of the benchmark, not saved
```

[CONTRIBUTING.md](CONTRIBUTING.md) has the rules.
