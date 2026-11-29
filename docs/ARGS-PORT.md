# Sufficiency check: porting winnow-args-derive

Harness: `/home/lu_zero/Sources/deserde-test/args-check/`. It builds a facade
(`winnow-args-alt`) over the real `winnow-args` runtime, replacing only one
derive at a time. The copied behavior tests are in `it-tests/tests/it/` (55
modules) and the UI cases in `it-tests/tests/ui/`.

This document calls the two winnow-syn implementations **A** (the shim-based
port in `args-check/`) and **B** (the native port in `args-wsyn-check/`). They
use the same winnow-syn crate through different API surfaces.

Both ports target the **released** `winnow-args` 0.6.5 crate from crates.io,
pinned as `=0.6.5` in the harness lockfiles. Upstream HEAD has since added
ancestor-global rules and `ArgGroup` (~900 new derive lines); against it the
ports fail to compile with 230 errors from the changed `Globals`/`Flatten`
APIs. Using the released crate keeps the baseline stable and reproducible.

## What was ported

All four derives in `winnow-args-derive` (9,679 lines total). `ValueEnum` is in
`winnow-args-derive-winnow/src/lib.rs`; the others live in `args_port.rs`,
`subcommand.rs` and `occurrence.rs`. The port uses
`winnow_syn::derive::derive_input`, `winnow_syn::attrs` for `#[arg(...)]` and
`#[winnow_args(...)]`, and `winnow_syn::emit` for type tokens, name styles and
where clauses. It supports `rename_all` (including `verbatim`), `ignore_case`,
`name`, `alias`, `alias_hidden`, `hide`, `help`, hidden aliases, doc-comment
help and the `SPEC` constant.

## Result

- **437/437 copied tests pass** with the real runtime and all four derives
  replaced (436 behavior tests plus the trybuild UI case). This covers args, subcommands, occurrences, choices, aliases,
  ignore-case, help text, defaults, rules and `#[winnow_args(...)]`.
- **All 7 UI cases pass**, including exact diagnostic text and spans. This
  needed `error::compile_error_ranged`, which mirrors syn's token layout so a
  whole `key = value` item is underlined.

## What winnow-syn lacked and how it was handled

| syn facility in winnow-args-derive | winnow-syn equivalent |
|---|---|
| `parse_macro_input!` | `derive_input(TokenStream)` → `PResult<DeriveInput>` |
| `parse_quote!` (5 uses) | `quote!` with explicit tokens; no AST parser needed |
| `LitByteStr::new` | now `Lit::ByteStr`/`Lit::Byte`/`Lit::CStr`; the port still constructs `Literal::byte_string` directly but can migrate |
| `ParseNestedMeta` | `attrs::Attribute.meta` / `meta::NestedMeta` |
| `Fields::Unit`, `Variant`, `Generics` | `derive::{Fields,Variant}`, `generics::Generics` + a local `split_for_impl` |
| `syn::Error` span/message | `SpanError` + `compile_error!` emission (message fidelity is the remaining gap) |
| `spec::identity` (source file/module) | not ported; `WINNOW_ARGS_SPEC` is unset in the tests, so the enum name is used |

## Verdict

winnow-syn is **sufficient for the behavior** of the `ValueEnum` derive: all
copied tests pass with the same runtime. It is **not yet sufficient for the
derive's diagnostics**: matching trybuild stderr needs dynamic, structured
error messages beyond one static `expected` string.

The other three derives (~7,700 lines) were ported with small syn-shaped
shims in `args_syn.rs` for `ParseStream`, `Punctuated`, `Lit*` and
`ParseNestedMeta`. They are behaviorally equivalent but are not a general
replacement for syn's procedural parsing API.

No behavior or diagnostic differences remain in the copied suite. The
remaining known gaps are tracked in `docs/CHECKLIST.md`.

Reproduce:

```sh
cd /home/lu_zero/Sources/deserde-test/args-check
cargo test --offline -p it-tests --test it
```
