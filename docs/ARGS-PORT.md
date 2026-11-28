# Sufficiency check: porting winnow-args-derive

Harness: `/home/lu_zero/Sources/deserde-test/args-check/`. It builds a facade
(`winnow-args-alt`) over the real `winnow-args` runtime, replacing only one
derive at a time. The copied behavior tests are in `it-tests/tests/it/` (55
modules) and the UI cases in `it-tests/tests/ui/`.

## What was ported

`ValueEnum`, one of the four derives in `winnow-args-derive` (9,679 lines
total). The ported derive is `winnow-args-derive-winnow/src/lib.rs`; it uses
`winnow_syn::derive::derive_input`, `winnow_syn::attrs` for `#[arg(...)]` and
`#[winnow_args(...)]`, and `winnow_syn::emit` for type tokens, name styles and
where clauses. It supports `rename_all` (including `verbatim`), `ignore_case`,
`name`, `alias`, `alias_hidden`, `hide`, `help`, hidden aliases, doc-comment
help and the `SPEC` constant.

## Result

- **437/437 behavior tests pass**, including choices, aliases, ignore-case,
  hidden variants, help text and `#[winnow_args(...)]`.
- **4 of 7 UI cases fail**, all from diagnostic text: `SpanError` carries one
  static `expected` string, so messages like "unknown rename_all", "unexpected
  ValueEnum attribute" and "two variants differ only in case" differ from the
  pinned syn messages. Runtime behavior is unaffected.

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

The other three derives (`Args`, `Subcommand`, `Occurrence`) are ~7,700 lines
and were not ported in this spike. Their syn usage is similar in kind (meta
parsing, type inspection, `parse_quote!`, byte/char literal construction,
`RangeLimits`), so the same gaps would need addressing before a full port.

Reproduce:

```sh
cd /home/lu_zero/Sources/deserde-test/args-check
cargo test --offline -p it-tests --test it
```
