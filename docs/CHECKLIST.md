# winnow-syn checklist

Status of the winnow-based Rust-syntax subset used by both derive ports. The
released baselines are deser 0.10.2 and winnow-args 0.6.5, pinned in the
harness lockfiles. Derive input matches syn 3.0.6 on the local registry, as
measured below; expressions and items still have gaps. The main pending work
is a lossless core, which [SYN-FACADE.md](./SYN-FACADE.md) drafts, and an API
that is nicer to use.

Each `[x]` is covered by a test, `[~]` is partial, `[ ]` is not done.
Size and speed are in [bench/RESULTS.md](../bench/RESULTS.md).

Legend: `[x]` done, tested · `[~]` partial · `[ ]` not yet.

## Current status (authoritative)

- [x] Grammar, derive input: compared with syn 3.0.6 on 153,571 items that
      carry a derive, from the latest version of each crate in the local
      registry. `derive_input_with_helpers` accepts 153,564 and none differ,
      allowing for the two decisions below. The 7 rejections have attributes on
      generic parameters. The comparison covers generics, field names and
      types, variants, discriminants and the exact tokens of every attribute,
      but not how attributes are split into entries.
- [~] Grammar, the rest: on 86 crates (1.12M lines), 265,793 of 265,796 types
      round-trip and the other 3 only lose parameter names, which is one of
      those decisions. 98.57% of outermost
      expressions round-trip; the rest are rejected and none differ. 98.96% of
      items and all patterns are accepted, but their output is not compared.
      [`tools/syn-compare`](../tools/syn-compare/README.md) reproduces both.
- [x] syn facade, stage 1: the parsing kernel (`compat/`) gives the same values
      and error spans as syn 3.0.6 for the same client source, also inside
      rustc (`compat/compiler-check`).
- [~] syn facade, stage 2: `parse_macro_input!` is done; there is no grammar
      yet. The probe in [bench/RESULTS.md](../bench/RESULTS.md) compares it with
      the same part of syn. See [SYN-FACADE.md](./SYN-FACADE.md).
- [ ] Ports: update `args-syn`, `args-a` and `args-b` to winnow-args 0.6.6. Its
      new features and a changed internal trait keep `args-a` and `args-b` from
      building with it. Also test a const parameter default, which `args-syn`
      changes.
- [ ] Helper attributes that are not a list of entries, such as thiserror's
      `#[error("…")]`: the whole input is rejected. See
      [ROADMAP.md](./ROADMAP.md), which also has the next ports.
- [ ] Attribute forms that syn rejects: of 108 that were tried with the
      winnow-args derive, 21 are still accepted by `args-a` or `args-b`. For
      example, `long("x")` is read as `long`, which loses the name.
- [ ] The deser conformance test is reported as passed when the deser checkout
      is missing, and only needs one attribute and one item to parse.
- [x] Semantics and codegen: direction filtering, level/kind validation,
      forwarding checks, `Self`/cycle checks, `_` rewriting, `default`/`repr`
      transforms, `rename_all`, `Spanned` helpers, a 17-case compile-fail
      corpus, and `quote!` emission for structs, adapters, bounds, lifetimes,
      crate aliases and all four enum representations with `other`.
- [x] Ports: **A** (shim-based) and **B** (native winnow-syn API) pass 437/437
      copied winnow-args tests against released 0.6.5; both deser ports pass
      397/397 against released 0.10.2. The native deser port also passes its
      crate tests and UI validation.
- [x] Verification: 136 library + 25 integration tests, 18 of which use syn as
      the reference (`tests/syn_roundtrip.rs`), clean `cargo fmt`, full deser checkout parses (1356 attributes, 1681 derive-shaped items,
      0 template cases), all gates re-run with the mbx cargo wrapper bypassed.
- [~] API ergonomics: winnow-shaped by design but rough in practice; the
      backlog below is the main pending work.
- [ ] Grammar polish and API work listed below.

Size and speed compared with syn: see [bench/RESULTS.md](../bench/RESULTS.md).

## Grammar parity with syn 3.0.6

This section is the current status, and the [Rosetta table](./ROSETTA.md) lists API translations.

- [x] Token helpers and span-aware errors; typed attributes and nested meta,
      including `cfg_attr` predicates, tool attributes and doc extraction.
- [x] Paths with `QSelf`, HRTB and associated bindings; types with pointers,
      slices, qualified paths, `Self`, macros and `?Sized`.
- [~] Expression grammar with calls, casts, closures, control flow and the
      exotic prefixes, with the gaps listed below.
- [x] 15 pattern kinds; 13 item kinds; derive input for
      struct/enum/union; explicit `Spanned` impls, ranged `compile_error!` and
      `quote!` emit helpers.
- [~] Remaining grammar TODOs (each needs a test):
  - [ ] Common expressions that are rejected: method turbofish
        (`.parse::<T>()`), `let … else`, a block-like statement without `;`
        (`{ if a {} b }`), match arms without commas, `for<'a> |x| …` and
        `S { 0: x }`.
  - [ ] `use self::…`.
  - [ ] Attributes on generic parameters.
  - [ ] `let` chains keep their tokens, but the AST puts the rest of the chain
        in the `let` value. Chained comparisons and `a..b..c`, which syn
        rejects, are accepted.
  - [ ] Boundaries in generics, meta values and match arms still come from
        token scans. In a meta value, `X << 2, next` is ambiguous with a
        generic list. The lossless core should remove the scans.
  - [ ] Macro invocations are always emitted with `(…)` delimiters.
  - [ ] `Expr::Group`, `Expr::Let`, `Expr::RawAddr`; literal token spans and
        `Expr::span()` for literals.
  - [ ] `Item::TraitAlias`, macro 2.0 `name(...)` forms, fn bodies as typed
        blocks, per-parameter attributes.
  - [ ] `Pat::Type`, `Pat::Const`, `Pat::Guard` variants; typed patterns inside
        `if let`/`match`/`for`/closure expressions.
  - [ ] `Type::Group`; typed bare-fn variadics; array lengths beyond literals, paths, blocks and simple binaries.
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
`Result`, and `punct`/`keyword`/`group_with` are parser factories —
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
      `meta::Attr` overlap. The keys of both use `AttrPath`, but
      `Attribute::path` is still text. Provide one union.
- [ ] **Helper-attribute discovery.** Read helper names from
      `#[proc_macro_derive(..., attributes(...))]` instead of passing them to
      `derive_input_with_helpers` and `attr_with_helpers`. Plain
      `derive_input` still rejects attributes such as `#[error("…")]`.
- [ ] **Unify generics.** `Generics` (used by `DeriveInput`) and `GenericsExt`
      are separate and lose different information; add defaults and lifetime
      bounds to the main AST. Bounds now use `Type::Lifetime`, so
      `lifetime_names` and the by-name apostrophes in `bound_tokens` can go
      once the ports stop calling them.
- [ ] **Coherent emission.** Only `Type`, `Expr`, `PathType`,
      `WherePredicate`, `Attribute`, `MetaItem` and `AttrPath` implement
      `ToTokens`; the rest rely on ad-hoc `*_tokens` helpers or cannot be
      emitted. Choose one emission trait and cover every node.
- [ ] **Diagnostics with context.** `SpanError` mixes a static `expected` with
      an Optional owned message; add structured labels/`StrContext`, a
      `combine`-style multi-error path and consistent token spans, and move
      `Diagnostics` out of `deser-derive` if it is generally useful.
- [ ] **Literal and escape fidelity.** Retire non-decoding `MetaItem::value_str()`, and make
      `Spanned for MetaItem` report the whole item rather than the key.
- [ ] **Typed accessors at expression boundaries.** Cast types, item
      statements and control-flow patterns are raw token views; expose typed
      accessors without forcing callers to reparse tokens.
- [ ] **Feature boundaries.** Fix `--no-default-features`, which does not
      build because `lib.rs` always needs `winnow/parser`. Document what each feature gate enables, keep
      `deser_attrs` in `deser-derive`, and verify a la carte builds in CI.
- [ ] **Cookbook and Rosetta coverage.** Add short examples for the common
      derive tasks and keep the syn → winnow-syn translation table current.
- [ ] **Rustdoc.** Some older public items have no doc comment. `cargo doc`
      also fails under `-D warnings`: `path` is both a function and a module,
      and some links are broken.
- [ ] **Measure every API change** with `just bench`. It must not make a derive
      bigger or slower.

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

- [x] Attributes keep their original tokens, including those of other macros.
      Entries keep their form: `name`, `name = value` or `name(...)`, and
      their whole name, so `foo::skip` is not `skip`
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
      bare fn pointers with `unsafe`, ABI and return type, `dyn`/`impl` bounds
      with `+` (including `Fn(A) -> B` and lifetimes), `!`, `_`, parenthesised
      types
- [x] `Type::idents()` collects every identifier in a type — the input to
      `bound.rs`'s bounds analysis
- [x] Generic parameters: lifetimes, types with bounds, consts; `where`
      predicates, shared between item generics and `bound(...)`
- [~] Types outside the subset are kept as `Type::Opaque(TokenStream)` inside
      generic arguments and bounds. Elsewhere, leftover tokens are an error

### Derive input

- [x] `struct` with named fields, tuple struct, unit struct
- [x] `enum` with unit, newtype, tuple and struct variants; discriminants
      captured as raw tokens, including `1 << 2`
- [x] Attributes of other macros, through `derive_input_with_helpers`;
      `$vis` and `$meta` fragments in invisible groups
- [x] `union` with named fields (its own `Data::Union` variant)
- [x] Visibility (kept as tokens), attributes on item/field/variant
- [x] Spans on `DeriveInput`, `Field`, `Variant`, `Type`, `Expr` and `Attribute`

### Verification

- [x] 136 unit tests in `src/`, 18 tests against syn, plus 63 in `deser-derive/src/` covering the
      surface above
- [x] `examples/show.rs` dumps a parsed struct; `examples/bench.rs` compares
      with syn
- [x] `size-demo/` shows the cost of features: `attrs` only vs `full`

## Decisions

- **Subset, not a full Rust grammar.** Unknown syntax becomes opaque tokens;
  a derive usually only needs spans and type parameters, not a complete type
  system. This keeps the parser small and linear.
- **Fn-pointer parameter names are dropped** (`fn(x: u8)` is emitted as
  `fn(u8)`). They are not part of the type.
- **`'b: 'a` on a parameter becomes `where 'b: 'a`** in `Generics`, where
  `GenericParam::Lifetime` has no bounds. The two mean the same.
- **`derive_input` is strict, `derive_input_with_helpers` is not.** Being
  lenient by default would silently ignore a malformed helper attribute.
- **The syn facade is a migration aid, for syn 3 only**; see
  [SYN-FACADE.md](./SYN-FACADE.md). The native API may break as often as needed.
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
- [x] Expression grammar (gaps are listed above), patterns with guards, item forms through `impl` and macros
- [x] `Spanned` impls, token-exact errors, 17 compile-fail fixtures
- [x] Serialize/Deserialize generation, all four enum representations,
      `other`/default variants, forwarding, transparent/unnamed/unit structs,
      lifetime injection, open-enum macros, crate-path alias
- [x] Deser's derive suite run through the facade (397/397), conformance scan
      of the whole checkout, end-to-end compile and binary-size benchmarks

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

- [x] `expr::unquote` and `attrs::unquote` share one decoder, which handles
      `\xNN`, `\u{…}` and line continuations, and no longer panics on `r`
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

## Syn comparison

Variant counts against syn 3.0.6, counted from both sources. Equal counts do
not mean equal coverage: the variants differ, and ours include `Opaque`.

| enum | syn | winnow-syn | notes |
|---|---:|---:|---|
| `Expr` | 40 | 40 | no `Group`, `Let`, `RawAddr`; ours adds `QPath`, `Box`, `Labeled` and others |
| `Item` | 16 | 13 | structs, enums and unions share `Derive`; no `TraitAlias` |
| `Pat` | 18 | 15 | no `Type`, `Const`, `Guard` |
| `Type` | 15 | 21 | no `Group`; ours adds `SelfType`, `TraitFn`, `Lifetime` and others |
| `Lit` | 9 | 9 | ours keeps decoded text, so the spelling can change |

syn also has `parse_quote!`, `Punctuated`, lookahead, visitors, `extra-traits`
and `syn::File`, keeps every token and span, and combines errors. winnow-syn
has none of those; its `deser-derive` crate adds deser's own rules.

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
