# winnow-syn checklist

Status of the winnow-based Rust-syntax subset used by both derive ports. The
released baselines are deser 0.10.2 and winnow-args 0.6.5, pinned in the
harness lockfiles. Grammar now has broad parity with syn 3.0.6 for derive
input; the remaining grammar TODOs are listed below. The main pending work is
making the API nicer to use — the current surface works but is subpar.

Each `[x]` is covered by a test, `[~]` is partial, `[ ]` is not done.
Measurements and the benchmark figure are in the parent [README](../README.md),
with full tables in `../deserde-test/{args-check,derive-check}/BENCH.md`.

Legend: `[x]` done, tested · `[~]` partial · `[ ]` not yet.

## Current status (authoritative)

- [x] Grammar: broad syn 3.0.6 parity for derive input; lexical, attribute,
      path, generic, type, expression, pattern, item and derive-input layers
      are implemented. The remaining grammar TODOs are below.
- [x] Semantics and codegen: direction filtering, level/kind validation,
      forwarding checks, `Self`/cycle checks, `_` rewriting, `default`/`repr`
      transforms, `rename_all`, `Spanned` helpers, a 17-case compile-fail
      corpus, and `quote!` emission for structs, adapters, bounds, lifetimes,
      crate aliases and all four enum representations with `other`.
- [x] Ports: **A** (shim-based) and **B** (native winnow-syn API) pass 437/437
      copied winnow-args tests against released 0.6.5; both deser ports pass
      397/397 against released 0.10.2. The native deser port also passes its
      crate tests and UI validation.
- [x] Verification: 134 library + 7 integration tests, clean `cargo fmt`,
      full deser checkout parses (1356 attributes, 1681 derive-shaped items,
      0 template cases), all gates re-run with the mbx cargo wrapper bypassed.
- [~] API ergonomics: winnow-shaped by design but rough in practice; the
      backlog below is the main pending work.
- [ ] Grammar polish and API work listed below.

Measured against released crates: runtime and user binaries are at parity with
syn; derive dylibs are 1.28–1.48× smaller and rebuild 1.17–1.95× faster with
matching profiles. Narrow derive parsing was 1.21× faster than syn in the
earlier microbenchmark. Full tables and caveats are in the two harness
`BENCH.md` files, not here.

## Grammar parity with syn 3.0.6

The pre-build inventory below is stale in both directions; this section is the
current status, and the [Rosetta table](./ROSETTA.md) lists API translations.

- [x] Token helpers and span-aware errors; typed attributes and nested meta,
      including `cfg_attr` predicates, tool attributes and doc extraction.
- [x] Paths with `QSelf`, HRTB and associated bindings; types with pointers,
      slices, qualified paths, `Self`, macros and `?Sized`.
- [x] Expression grammar with calls, casts, closures, control flow and the
      exotic prefixes; 15 pattern kinds; 13 item kinds; derive input for
      struct/enum/union; explicit `Spanned` impls, ranged `compile_error!` and
      `quote!` emit helpers.
- [~] Remaining grammar TODOs (each needs a test):
  - [ ] `Expr::Group`, `Expr::Let`, `Expr::RawAddr`; literal token spans and
        `Expr::span()` for literals.
  - [ ] `Item::TraitAlias`, macro 2.0 `name(...)` forms, fn bodies as typed
        blocks, per-parameter attributes.
  - [ ] `Pat::Type`, `Pat::Const`, `Pat::Guard` variants; typed patterns inside
        `if let`/`match`/`for`/closure expressions.
  - [ ] `Type::Group`; construct `Type::Paren`; bare-fn ABI/receiver/variadic;
        array lengths beyond literals, paths, blocks and simple binaries.
  - [ ] Typed lifetime/const/type arguments in `ty::PathSegment.args`.
  - [ ] Compound-punctuation registry and a generated keyword table.
  - [ ] Literal spelling fidelity: raw byte strings on emission and C-strings
        with interior NUL.
- [ ] syn-only infrastructure deliberately out of scope: `Parse`,
      `parse_macro_input!`, `parse_quote!`, `Punctuated`, `Lookahead`, `Token!`,
      `custom_keyword!`/`custom_punctuation!`, `syn::File`, visitors/folders,
      `extra-traits` and blanket `Spanned` (see [WINNOW-STYLE.md](./WINNOW-STYLE.md)).
      Not parity blockers for the two ports, but see the API backlog: several
      of these names stand for real ergonomic gaps.

## API ergonomics backlog (pending)

The API is intentionally winnow-shaped — parsers take `&mut Input` and return
`PResult`, and `punct`/`keyword`/`group_with` are `impl ModalParser` factories —
but it is subpar to use. Port A needed a 1,043-line syn-shaped shim; port B
removed it but still works around the surfaces below. Every item is `[ ]` until
it has a test and a call site that uses it.

- [ ] **One uniform parser entry point.** Today `derive_input` and the
      `parse_*` functions take `TokenStream`, while layer parsers take
      `&mut Input`; add a consistent generic wrapper (a `parse2`-style helper
      or `Parser` implementations) that works at every layer.
- [ ] **Construction from fragments.** Provide a `parse_quote!`-equivalent for
      building typed nodes from source snippets; the ports currently go
      through `quote!` plus `derive_input` or raw tokens.
- [ ] **Comma/punctuation lists with spans.** Replace bare `Vec<T>` fields with
      a small `Punctuated`-like container that keeps delimiter and separator
      spans; today many diagnostics fall back to `call_site()`.
- [ ] **Unify meta/attribute APIs.** `attrs::MetaItem`, `meta::NestedMeta` and
      `meta::Attr` overlap; provide one union with typed paths instead of a
      `String` path and last-identifier-only keys.
- [ ] **Helper-attribute discovery.** Read helper names from
      `#[proc_macro_derive(..., attributes(...))]` instead of requiring
      `attr_with_helpers` to be called explicitly.
- [ ] **Unify generics.** `Generics` (used by `DeriveInput`) and `GenericsExt`
      are separate and lose different information; add defaults and lifetime
      bounds to the main AST and stop reconstructing apostrophes by name in
      `emit::generics_for_impl`.
- [ ] **Coherent emission.** Only `Type`, `Expr`, `PathType` and
      `WherePredicate` implement `ToTokens`; the rest rely on ad-hoc
      `*_tokens` helpers. Choose one emission trait and cover every node.
- [ ] **Diagnostics with context.** `SpanError` mixes a static `expected` with
      an Optional owned message; add structured labels/`StrContext`, a
      `combine`-style multi-error path and consistent token spans, and move
      `Diagnostics` out of `deser-derive` if it is generally useful.
- [ ] **Literal and escape fidelity.** Decode `\xNN`/`\u{…}` in
      `expr::unquote`, retire non-decoding `MetaItem::value_str()`, and make
      `Spanned for MetaItem` report the whole item rather than the key.
- [ ] **Typed accessors at expression boundaries.** Cast types, item
      statements and control-flow patterns are raw token views; expose typed
      accessors without forcing callers to reparse tokens.
- [ ] **Feature boundaries.** Document what each feature gate enables, keep
      `deser_attrs` in `deser-derive`, and verify a la carte builds in CI.
- [ ] **Cookbook and Rosetta coverage.** Add short examples for the common
      derive tasks and keep the syn → winnow-syn translation table current.
- [ ] **Measure every API change.** Re-run the dylib-size, rebuild and parse
      benchmarks per `CONTRIBUTING.md`; ergonomics must not erase the current
      1.28–1.48× dylib win or the rebuild win.

Port-specific leftovers are listed below; the args ports now target the
released `winnow-args` 0.6.5 crate, so a moving upstream checkout no longer
changes the harness.

## Done

### Foundations

- [x] Input is `&[proc_macro2::TokenTree]`; winnow's generic `Stream for &[T:
      Clone + Debug]` is used, with its checkpoint/backtracking and no text or
      byte combinators (`ascii`, `binary`, `simd` are off)
- [x] `SpanError` implements `ParserError` and carries a `Span`, so diagnostics
      can point at the offending token without syn's `Spanned`
- [x] `token_vec` / `parse_stream` helpers for `TokenStream` → slice and whole-
      stream parses
- [x] Shared token helpers: `ident`, `punct`, `keyword`, `literal`,
      `group_with`, `angle_args`, `split_commas`, `raw_until_comma`
- [x] No `unsafe`; no dependency on syn in the library (syn is a dev-dependency
      for the benchmark only)
- [x] Features are a la carte: `attrs`, `meta`, `expr`, `types`, `paths`,
      `generics`, `derive`, `pat`, `item`, `diagnostics`, `full`; a proc macro
      can compile only `attrs`. `deser_attrs` is a module of `deser-derive`,
      not a feature of this crate

### Attributes (the `attr.rs` surface)

- [x] Outer and inner `#`/`#!` attributes, attribute paths with `::`
- [x] Meta list entries: flags, `key = value`, and nested `key(...)` groups
      (needed by `bound(T: Clone)`), trailing commas, raw token values
- [x] Container: `rename`, `rename_all`, `rename_all_fields`, `alias_all`,
      `tag`, `tag_alias`, `content`, `content_alias`, `repr`, `untagged`,
      `default`, `skip_serializing_optionals`, `deny_unknown_fields`,
      `transparent`, `crate`, `bound` / `serialize_bound` / `deserialize_bound`,
      `as` / `serialize_as` / `deserialize_as`
- [x] Named field: `rename`, `alias`, `default` (implicit and explicit),
      `flatten`, `skip_serializing_if`, `skip`, `skip_serializing`,
      `skip_deserializing`, `required`, `tag` flag, adapters and bounds
- [x] Variant: `rename`, `rename_all`, `alias`, `other`, `default`,
      `deny_unknown_fields`, `untagged`, `skip*`, adapters and bounds
- [x] `Name` values: string literal, path to a constant, macro invocation
      (`concat!(...)`), with escapes and raw strings unquoted
- [x] All eight `rename_all` styles validated, with the style defined by
      deser's `RenameAll`
- [x] Repeatable aliases (`alias`, `tag_alias`, `content_alias`, `alias_all`)
      collected; duplicate use of one-shot attributes rejected
- [x] The attributes deser does not have are recognised and carry its hint:
      `validate`, `with`, `serialize_with`, `deserialize_with`, `from`,
      `try_from`, `into`, `borrow`, `remote`, `getter`,
      `field_identifier`, `variant_identifier`
- [x] Each parsed attribute name and span is kept in `seen`, for the adapter
      checks in `forward.rs`
- [x] `Level` distinguishes container, variant, named field and unnamed field
      (field `tag` is a flag there, container `tag` a name)

### Types, generics, where clauses

- [x] Paths with `::` and generic arguments, including leading `::` and `_`
- [x] References with lifetime and `mut`, tuples, arrays with length tokens,
      bare fn pointers with return type, `dyn`/`impl` bounds with `+`,
      `!`, `_`, parenthesised types
- [x] `Type::idents()` collects every identifier in a type — the input to
      `bound.rs`'s bounds analysis
- [x] Generic parameters: lifetimes, types with bounds, consts; `where`
      predicates, shared between item generics and `bound(...)`
- [x] Types outside the subset are kept as `Type::Opaque(TokenStream)` instead
      of being rejected

### Derive input

- [x] `struct` with named fields, tuple struct, unit struct
- [x] `enum` with unit, newtype, tuple and struct variants; discriminants
      captured as raw tokens
- [x] `union` with named fields (its own `Data::Union` variant)
- [x] Visibility (kept as tokens), attributes on item/field/variant
- [x] Spans on `DeriveInput`, `Field`, `Variant`, `Type`, `Expr` and `Attribute`

### Verification

- [x] 134 unit tests in `src/` plus 63 in `deser-derive/src/` covering the
      surface above
- [x] `examples/show.rs` dumps a parsed struct; `examples/bench.rs` compares
      with syn (1.8× faster on the sample)
- [x] `size-demo/` shows the cost of features: `attrs` only vs `full`

## Decisions

- **Subset, not a full Rust grammar.** Unknown syntax becomes opaque tokens;
  a derive usually only needs spans and type parameters, not a complete type
  system. This keeps the parser small and linear.
- **`expr` is limited** to literals, paths, macros and unary operators;
  everything else is `Expr::Opaque`. That covers deser's `Name`, `default`
  and function-path attributes without a full expression parser.
- **The raw `attrs` layer stays available alone** (small proc macros); the
  typed deser attribute set is a separate feature that pulls in `expr`,
  `types` and `generics` because its values really do use those forms.
- **Code generation stays with `quote!`.** This crate replaces syn only on
  the parsing side; it does not reimplement `ToTokens`.
- **`Level` records where an attribute appeared**, but level-specific
  rejection is left to the derive (the grammar parses, the derive decides).

## Resolved since the baseline

All of these were listed as open before the parallel build; they are now
implemented and covered by the harness (397/397 deser tests pass).

- [x] Direction filtering, directional rename/adapter/bound slots (mirrored
      slots were removed in the explicitize pass; see `docs/EXPLICITIZE.md`)
- [x] Level and item-kind validation, `forward.rs` no-effect checks
- [x] `reject_self`, adapter cycle checks, `_` → `Same`/`Derived` rewrites
- [x] `default = "text"` → `Into::into("text")`, `repr` discriminants,
      `rename_all`/`alias_all` application
- [x] Qualified paths, HRTB, macro and pointer types, doc-comment text helpers
- [x] Full expression grammar (exotic prefixes remain typed views over opaque
      tokens), patterns with guards, item forms through `impl` and macros
- [x] `Spanned` impls, token-exact errors, 17 compile-fail fixtures
- [x] Serialize/Deserialize generation, all four enum representations,
      `other`/default variants, forwarding, transparent/unnamed/unit structs,
      lifetime injection, open-enum macros, crate-path alias
- [x] Deser's derive suite run through the facade (397/397), conformance scan
      of the whole checkout, end-to-end compile and binary-size benchmarks
      (`/home/lu_zero/Sources/deserde-test/derive-check/BENCH.md`)

Remaining partial items:

- [~] Nested-token spans inside `Type`/`Expr`: `TokenSpans` reports stored
      spans, but implied punctuation and literal-only nodes have none.
- [x] Exotic expression forms (`yield`, `box`, `const {}`) are first-class
      `Expr` variants; the typed accessors remain for convenience.
- [~] Const-generic expressions and array lengths beyond literals/paths/blocks/
      simple binary forms degrade to opaque tokens.

## winnow-args-derive port gaps

Sufficiency check in `/home/lu_zero/Sources/deserde-test/args-check/`; see
`docs/ARGS-PORT.md`. All four derives are ported and **437/437 copied tests
pass**, including trybuild UI diagnostics. **A** is the shim-based port,
**B** the native winnow-syn port; they are two different ways to use this
crate, not different crates.

- [x] `Args` derive port (~4,700 lines); all behavior tests pass
- [x] `Subcommand` derive port (~770 lines); all behavior tests pass
- [x] `Occurrence` derive port (~930 lines); all behavior and UI diagnostics pass
- [x] `ValueEnum` derive port; all behavior and UI diagnostics pass
- [x] First-class byte-string / byte-char literals in `expr::Lit`
      (`Lit::ByteStr`, `Lit::Byte`, `Lit::CStr`) with accessors, emission and
      span collection
- [x] Dynamic error messages: `SpanError::new_owned` / `message()` and
      `compile_error_tokens`; deser's `Diagnostics` preserves owned messages
- [x] Ranged `compile_error!` emission (`error::compile_error_ranged`) matches
      syn's start/end token layout, so whole `key = value` items are underlined
- [x] `unescape` in `attrs` decodes `\xNN` and `\u{…}`; char literals get
      `as_char()`, lists get `value_str_list()` / `as_str_list()`
- [x] Whole meta-item spans: `MetaItem.span` / `full_span`,
      `NestedMeta.full_span`, `MetaValue.full_span`
- [x] Typed incremental meta cursor (`MetaValueCursor`, `MetaAtom`) with
      closure-aware comma splitting
- [x] `Variant::full_span`, `Field::full_span`, `Field::tuple_span` and
      `Field::delim_span` for syn-style field and variant spans
- [x] `quote::ToTokens` for `Type`, `Expr`, `PathType` and `WherePredicate`
- [x] `emit::generics_for_impl` restores lifetime bounds from bare identifiers
- [x] Synthetic `DeriveInput` from variant fields: feed `quote!` tokens through
      `derive_input`, demonstrated by a test (no interpolation macro added)

Still open:

- [ ] A literal `parse_quote!` interpolation macro; worked around with `quote!`
      plus `derive_input`
- [ ] `spec` source-file/module identity for `WINNOW_ARGS_SPEC`; unused in the
      copied tests, so the port emits the type name as `SPEC`
- [ ] `ty::PathSegment.args: Vec<Type>` cannot distinguish lifetime/const
      args from type args; `Spanned<'a, T>` lookup is ambiguous without context

### Follow-up details from the gap work

- [ ] `expr::unquote` still leaves `\xNN` / `\u{…}` raw in `Expr::as_str()`
      (the meta layer decodes them, the expression layer does not)
- [ ] `error::Spanned for MetaItem` still reports the key span; use the
      inherent `MetaItem::span()` / `full_span()` for whole-item diagnostics
- [ ] `MetaItem::value_str()` is a legacy non-decoding accessor; prefer
      `unquoted()`
- [ ] Raw byte-string spelling (`br#"…"#`) is normalized to escaped `b"…"`
      on emission; bytes are preserved
- [ ] `Expr::span()` returns `call_site()` for literals; spans are available
      through `Lit::span()` and `TokenSpans`
- [ ] C-string emission drops literals containing an interior NUL (not a
      valid Rust literal anyway)

## Not gaps

- **Text/byte parsing combinators** are intentionally unused; token trees are
  the input, so winnow's string helpers add nothing.
- **A full expression evaluator** is not needed: attribute expressions are
  emitted verbatim into generated code, not interpreted.
- **Windows-specific behavior**, `no_std` support and `unsafe` are out of
  scope for this spike.

## Full Rust grammar inventory

The inventory below is the *whole* syntax surface we are scaling the crate
towards, not just what deser uses today. `[x]` means a parser and a test exist;
`[~]` means the current opaque fallback covers it; `[ ]` means unsupported.
Module names are the intended owners in the parallel build described in
[PLAN.md](./PLAN.md).

### Lexical layer — `lib.rs`, `lex.rs`

- [x] Token trees, spans, `ParserError`, checkpoint/backtracking
- [x] `ident`, `punct`, `keyword`, `literal`, delimited groups
- [~] Every literal form: strings/raw strings/bytes/byte strings/chars/
      integers/floats/booleans (numbers and strings parsed; bytes opaque)
- [ ] Compound punctuation (`::`, `->`, `=>`, `..=`, `<<=`, `&&`) as single
      parsers with a shared registry
- [ ] Keyword set as a generated table (reserved, weak, contextual, raw)
- [ ] Doc comments as `#[doc = "..."]` with text extraction
- [ ] Nested macro token trees recovered with their spans

### Attributes — `attrs.rs`, `meta.rs`

- [x] Outer/inner attributes, paths with `::`
- [x] Meta list: flags, `key = value`, `key(...)`, trailing comma
- [~] `cfg_attr(...)`, tool attributes (`#![feature(...)]`), macro attributes
      (opaque tokens preserved)
- [ ] Attribute path qualification (`serde::rename`) and helper attributes
      declared by `proc_macro_derive`
- [ ] Nested meta as a first-class AST with expression values (today raw
      tokens are kept, see "Attribute dependency map")

### Paths and generics — `path.rs`, `generics.rs`

- [x] Simple paths, leading `::`, generic args, lifetimes, const params,
      type params with bounds, `where` predicates
- [~] `_` in generic args (kept as `Infer`)
- [ ] Qualified paths `<T as Trait>::Assoc`
- [ ] Higher-ranked trait bounds `for<'a> Fn(&'a str) -> ...`
- [ ] Associated type/const bindings `Iterator<Item = u8, N = 3>`
- [ ] `dyn`/`impl` lifetime bounds and `?Sized`
- [ ] Const generic block/expression arguments `{ N + 1 }`

### Types — `ty.rs`

- [x] Paths, references, tuples, arrays, slices in arrays, bare fn, `dyn`,
      `impl`, `!`, `_`, parentheses
- [ ] Raw pointers `*const T` / `*mut T` as first-class nodes (opaque today)
- [ ] Qualified path types, `Self`, macro types `m!{}`
- [ ] Trait object lifetime bounds, `for<'a>` inside types
- [ ] `impl Trait` with associated bindings, `dyn Trait + Send + 'a`
- [ ] Slice `[T]` and array length expressions as AST (length tokens today)

### Expressions — `expr.rs`

- [x] Literals, paths, macros, unary `-`/`!`, opaque fallback
- [ ] Calls, method calls, field access, indexing, `?`, ranges, casts
- [ ] Binary/unary operator precedence table (Rust's full precedence)
- [ ] Struct literals, tuple/array literals, blocks
- [ ] Closures (with `move`, `|...|`), `async` blocks, `await`, `try`
- [ ] `if`/`if let`, `match` with guards, `loop`/`while`/`for`
- [ ] `return`/`break`/`continue`, labelled blocks, `unsafe` blocks
- [ ] Cast and range expressions with spans on every operator

### Patterns — `pat.rs`

- [ ] Wildcard, literals, identifiers (`ref`/`mut`/`@`), paths
- [ ] Struct, tuple, slice, reference patterns
- [ ] Or-patterns, ranges, `if` guards
- [ ] Rest patterns `..`, subpattern spans

### Items — `item.rs`, `derive.rs`

- [x] Struct (named/tuple/unit), enum (all variant shapes), union, visibility,
      generic params, discriminants, attributes, spans
- [ ] `use` trees (glob, nested, `as`, `self`)
- [ ] `mod` (inline and file), `extern crate`, `extern "C" { ... }`
- [ ] `fn` (signature, ABI, `async`, `unsafe`, `const`, `extern`)
- [ ] `trait`, `impl` (inherent and trait, negative, `unsafe`)
- [ ] `type` aliases, `const`, `static`, `macro_rules!`, item macros
- [ ] Associated items inside `impl`/`trait` blocks
- [ ] Derive input parity with syn for every edge case in deser's tests

### Diagnostics and codegen — `error.rs`, `codegen.rs`

- [x] Span-aware errors in the parser
- [ ] Node-level `Spanned` helper for every AST type
- [ ] Compile-fail corpus for each rejected form
- [ ] `quote!`-based emission of impls (`ser.rs`, `de.rs`, `enums.rs`,
      `forward.rs`, `transparent.rs`, `unnamed.rs`, `open_enum.rs`)

## Syn comparison (current state)

The marks in the "Full Rust grammar inventory" above are the **pre-build
baseline**, not the current state; the "Gap review 2026-11-29" and "Resolved
since the baseline" sections are authoritative. syn 3.0.6 has 28,676 lines
across 48 source modules; winnow-syn has 14,681 lines in `src/` plus about
10,000 in `deser-derive/src/`. The differences that matter:

| syn surface | winnow-syn equivalent | difference |
|---|---|---|
| `expr.rs` (66 `Expr` variants) | `expr.rs` + `expr_ops.rs` + `expr_control.rs` (~36 variants) | Full precedence/control flow; exotic prefixes (`yield`, `box`, `const {}`) are typed views over opaque tokens, not variants |
| `item.rs` (47 variants) | `item.rs` (13) + `derive.rs` | Covers the item forms deser tests use; no trait aliases, full associated-item details or macro-expansion forms |
| `pat.rs` (22) / `ty.rs` (23) / `lit.rs` (13) | `pat.rs` (15), `ty.rs` (11), `Lit` (6) | Missing byte strings, C strings, verbatim literals, group types, some type prefixes; values stored as `Cow`, so original lexical spelling can still be lost |
| `attr.rs`, `meta.rs` | `attrs.rs`, `meta.rs`, `deser_attrs.rs` | We add direction-aware deser attributes and hints that syn does not model |
| `derive.rs`, `data.rs` | `derive.rs`, `derive_levels.rs`, `deser_rules.rs` | We add level validation, forwarding checks and a resolved input view |
| `error.rs`, `spanned.rs`, `span.rs` | `error.rs`, `error_lex.rs` | `SpanError` + `impl_spanned!`; no syn-style blanket `Spanned` over all nodes, implied punctuation has no span |
| `parse.rs`, `parse_quote.rs`, `punctuated.rs`, `token.rs`, `tt.rs`, `lookahead.rs`, `classify.rs`, `fixup.rs` | `lib.rs` helpers + proc-macro2 types | No `parse_quote!`, no `Punctuated`, no lookahead API; hand-written token helpers instead |
| `visit`, `visit-mut`, `fold`, `extra-traits`, `full`, `test` features | a la carte grammar features | No AST visitors/folders or debug/extra-trait derives |
| `file.rs`, `bigint.rs` | none | Not needed for derive input |

Behavioral differences: syn is a complete grammar with faithful token/span
preservation and multi-error reporting; we use opaque fallbacks, store many
literals as `Cow`, and report one error at a time (plus a `Diagnostics`
collector in the semantic layer). Conversely, we provide deser-specific
semantics, a 17-fixture compile-fail corpus and a read-only conformance walker
that syn does not. Measured effect: a 2.5× smaller proc-macro dylib and a 1.30×
faster derive rebuild, with identical generated code and user binary size.

## Attribute dependency map

Every deser attribute is resolved by parsing a value form owned by a lower
layer. This is the order in which the parallel build must deliver layers; an
attribute cannot be implemented before the layer it depends on.

| Attribute (level) | Value form | Grammar layer it depends on | State |
|---|---|---|---|
| `skip`, `skip_serializing`, `skip_deserializing`, `required`, `flatten`, `other`, `untagged`, `transparent`, `deny_unknown_fields`, `skip_serializing_optionals`, `repr` | none (flag) | tokens only | done |
| `rename`, `tag`, `content`, `expecting` (container/variant) | string, path-to-const, macro | `expr` (atoms + macros) | done, full expr pending |
| `alias`, `tag_alias`, `content_alias` (repeatable) | same as `rename` | `expr` | done |
| `rename_all`, `rename_all_fields`, `alias_all` | style string | literals + style table | done |
| `default` (container/field/variant) | absent, or arbitrary expression | full `expr` | partial (opaque for complex exprs) |
| `skip_serializing_if` | path to a function | `path` | done (no qself) |
| `crate` | path to the crate | `path` | done (no qself) |
| `as`, `serialize_as`, `deserialize_as` | adapter `Type` with `_` | full `ty` + `_` rewriting | partial (parser done, rewriting pending) |
| `bound`, `serialize_bound`, `deserialize_bound` | `bound(T: Trait, U: Other)` = where predicates | `generics` (shared parser) | done |
| `validate`, `with`, `serialize_with`, `deserialize_with`, `from`, `try_from`, `into`, `borrow`, `remote`, `getter`, `field_identifier`, `variant_identifier` | rejected with a hint | hint table only | done |
| `tag` (field) | flag, not a name | tokens only | done |
| `deser(crate = path)` on the derive | path alias | `path` + codegen emission | parser done, emission pending |

Rules derived from the table:

1. **Foundation first** — `SpanError`, token helpers and the feature gates are
   frozen before any grammar agent starts.
2. **`expr` precedes typed names and defaults**; `path` precedes functions and
   crate paths; `generics` precedes bounds; `ty` precedes adapters.
3. **`deser-attrs` is last** among the grammar layers: it only wires the
   parsed values into the typed struct.
4. **Codegen is a separate wave** and depends on all grammar layers plus the
   span helper; it is not blocked on grammar completeness for a first, narrow
   derive (structs with named fields).
