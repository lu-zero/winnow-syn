# winnow-syn checklist

What this crate parses today, what it does not yet, and what a full
`deser-derive` port still needs. The target surface is deser 0.10.2:
`deser-derive/src/{attr,bound,ser,de,enums,forward,transparent,unnamed,open_enum}.rs`.
The design rule follows winnow-args' checklist: each `[x]` is covered by a
test, `[~]` is partial, `[ ]` is not done. Measurements are in the parent
[README](../README.md), not here.

Legend: `[x]` done, tested · `[~]` partial · `[ ]` not yet.

## Wave 3 status (authoritative)

The parallel build finished. Final tallies: **176 library tests + 7 integration
tests pass**, `/home/lu_zero/Sources/deserde-test/derive-check` runs **397/397** of deser's own tests with
winnow-syn-generated derives, formatting is clean, and the whole `deser`
checkout parses (1356 attributes and 1681 derive-shaped items, 0 failures;
template cases excluded). The baseline inventory below was written before the
build; this block is the current state.

Now done: the full lexical/attribute/path/generic/type/expression/pattern/item
surface listed below, except as marked partial; direction filtering, level
and kind validation, forwarding no-effect rules, `Self`/cycle checks, `_`
rewriting, `default`/`repr` transforms, `rename_all` application; `Spanned`
helpers, error rendering, a 17-case compile-fail corpus; `quote!` emission for
named/tuple/unit/transparent structs, container and field adapters, bounds,
lifetimes, crate aliases, and all four enum representations with `other`.

Still partial: byte-string literals, compound-punctuation registry, generated
keyword table, `cfg_attr` predicates and `bound(...)` as typed nested meta
(raw tokens are kept), array-length expressions beyond literals/paths/blocks/
basic binary operators, `const N = 3` binding prefixes, nested-token spans
inside `Type`/`Expr`, patterns in `if let`/`match`/`for`/closure parameters at
the expression layer (the pattern layer itself is complete), cast types as
raw captures, per-parameter attributes, and enum deserialization builders
(tuples instead of named helper structs; `other` tag-field exclusion).

Still open: `proc-macro2`'s `span-locations` feature for token-exact span
comparison, `yield`/`box`/const-block expression forms, deriving
`#[proc_macro_derive(..., attributes(...))]` declarations, open-enum
attribute macros, update-in-place/multimap codegen, and compiling generated
code against the real deser runtime (end-to-end derive, real program size).

Measured after integration: parsing a 28-token struct is 12,383 ns/parse vs
syn's 14,962 ns (1.21×; the wider grammar costs more per parse than the narrow
subset did). Stripped proc-macro dylib: `attrs` only 399,392 B, `full`
661,520 B; unstripped 616,464 B and 1,104,632 B.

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
- [x] Features are a la carte: `attrs`, `expr`, `types`, `generics`,
      `deser-attrs`, `derive`, `full`; a proc macro can compile only `attrs`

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

- [x] 14 unit tests covering the surface above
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
`docs/ARGS-PORT.md`.

- [x] `ValueEnum` behavior: 437/437 copied integration tests pass with the
      real winnow-args runtime and only this derive replaced
- [x] `Args` derive port (~4,700 lines); all behavior tests pass
- [x] `Subcommand` derive port (~770 lines); all behavior tests pass
- [x] `Occurrence` derive port (~930 lines); all Occurrence behavior and UI diagnostics pass
- [x] First-class byte-string / byte-char literals in `expr::Lit`
      (`Lit::ByteStr`, `Lit::Byte`, `Lit::CStr` with accessors, emission and
      span collection). The derive port still constructs literals directly but
      can now use these variants; raw byte-string spelling is normalized on
      emission and `Expr::span()` still returns `call_site()` for literals.
- [ ] Dynamic error messages in `SpanError` (one static `expected` string
      cannot reproduce winnow-args' pinned trybuild stderr)
- [ ] A `parse_quote!`-like AST constructor; worked around with `quote!`
- [ ] `spec` source-file/module identity for `WINNOW_ARGS_SPEC`; unused in the
      copied tests, so the port emits the type name as `SPEC`
- [ ] Ranged `compile_error!` emission: syn puts the start span on the macro
      path and the end span on the message literal, underlining a whole
      `key = value` item; winnow-syn emits one span and underlines only the key
      (2 of 7 UI cases still differ; 437 behavior tests pass)
- [ ] `attrs::unquote` / `MetaItem::unquoted` do not decode `\xNN` / `\u{…}`
      escapes (`default_missing = "\u{0}"` needs a local workaround)
- [ ] No character-literal accessor on `MetaItem` / `MetaValue`
      (`short = 'o'` needs manual `TokenTree::Literal` decoding)
- [ ] No span for a whole `key = value` / `key(...)` meta item, needed for
      syn-style `meta.error()` diagnostics
- [ ] No typed incremental meta cursor (`LitStr`/`LitChar`/`LitInt`/`LitBool`/
      `Path`/`Expr` with `parse_terminated`); the derive port uses a private shim
- [ ] `Field.span` is the ident only; no syn-style field span covering
      attributes or the parenthesized span of an unnamed field
- [x] `quote::ToTokens` for `Type`, `Expr`, `PathType` and `WherePredicate`
- [ ] No `parse_quote!`-style `DeriveInput` constructor for synthetic structs
- [x] `emit::generics_for_impl` restores lifetime bounds from bare identifiers;
      the args-derive port now uses it instead of a local workaround
- [ ] Nested meta values like `alias("a", "b")` expose raw tokens only; no
      structured comma-separated literal-list accessor
- [ ] `derive::Variant.span` covers only the identifier; syn's variant span
      starts at the first attribute's `#` (trybuild pins that span)
- [x] `SpanError::new_owned` / `message()` and dynamic `compile_error_tokens`;
      deser's `Diagnostics::push_span_error` now preserves owned messages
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
baseline**, not the current state; the "Resolved since the baseline" section
is authoritative. syn 3.0.6 is a general Rust grammar (51,763 lines, 46 source
modules); winnow-syn is a 22,999-line subset plus deser-specific semantics.
The differences that matter:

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
