# Status

Where winnow-syn stands, and what is open. `[x]` is done and tested, `[~]`
partial, `[ ]` not done. Size and speed against syn are in
[bench/RESULTS.md](../bench/RESULTS.md).

## Grammar

- [~] Derive input: compared with syn 3.0.15 on 153,593 items that carry a
      derive, from the latest version of each crate in a local registry. None
      differ, allowing for the decisions below, and none is rejected.
      Attributes are compared by their exact tokens, not by how they split
      into entries. Checked by hand with `tools/syn-compare`; no test runs it.
- [~] The rest: on 86 crates (1.12M lines), every type, expression, item and
      pattern round-trips, nested ones included (`--by-variant`).
      [`tools/syn-compare`](../tools/syn-compare/README.md) reproduces these,
      counting an `Opaque` part as a rejection. Checked by hand; no test runs
      it.
- [~] Rejected on purpose, as rustc 1.100 and nightly 1.102 reject them:
      `box` expressions and `S { x @ Some(_) }`. `box` and `const { … }`
      patterns are still read as a path or a struct pattern.
- [x] Kept as tokens and parsed on demand: fn bodies (`FnBody::block()`),
      items in blocks (`StmtKind::item()`), const and static initializers
      (`expr_ast()`), generic defaults, and the patterns of `let`, `for`, match
      arms and closures (`pattern()` and the like).
- [x] Compiler builtin invocations, `k#name(…)` and the older
      `builtin # name(…)`, are kept verbatim as `Expr::Opaque` and
      `Type::Opaque`, as syn 3.0.11 keeps them `Verbatim`; the arguments are
      not parsed. Pattern position is not covered, matching syn's change.
- [x] Represented: `Expr::Group`, `Type::Group` and `Pat::Type`
      (`PatKind::Type`).  Not represented: `Pat::Guard` (a guard is
      `pat::PatWithGuard`). Lifetime and const arguments in
      `ty::PathSegment::args` are `Type` variants.
- [ ] Boundaries in generics, meta values and match-arm heads come from token
      scans; conditions end where the expression grammar ends. In a meta value,
      `X << 2, next` is ambiguous with a generic list.
- [x] Literal spelling: byte and C strings keep their token, so raw byte
      strings are emitted as written and a C string with an interior NUL is
      not rewritten.
- [x] The generics parser rejects bounds after a const parameter, as syn does.

## Ports

Each is in `ports/`, has every feature of the released derive, and is compared
with it by `just bench`.

- [x] `args-native`, winnow-args-derive 0.6.8: the released derive's own
      suite passes against it (behaviour, UI, spec fragments, doctests; run
      from the winnow-args repository with the derive swapped for the port),
      and `just check` compiles and tests the fragment emitter.
- [x] `deser-native`, deser-derive 0.10.2: 397/397 of deser's derive tests, and its
      own tests in `ports/deser-native/tests/`.
- [x] `thiserror-native`, thiserror 2.0.21: thiserror's tests, and the same
      expansions and messages (`tools/thiserror-suite`).
- [x] `miette-native`, miette-derive 7.6.0: miette's tests and the same expansions.
      One message differs: syn's "unexpected end of input, " prefix
      (`tools/miette-suite`).
- [~] `bon-native`, bon-macros 3.10.3: the released derive's runtime behavior,
      with `darling` and `prettyplease` replaced, and its compile-fail UI
      diagnostics byte-for-byte on 41 cases (37 of bon's own plus four
      fn-argument cases) diffed against the released macro. Ticking needs
      a repo-side runner (`tools/bon-suite`, planned).
- [ ] deser-native's conformance test runs without `DESER_SRC`; it skips today.
- [x] deser-native has no unused items or `#[allow(dead_code)]`: its unused
      resolution layer is gone.  Its modules still do not follow
      deser-derive's, so the two cannot be read side by side.

Next ports, each for what it needs from the library: `facet` 0.46.5 (unsynn,
grammars declared by other crates), `serde_derive` 1.0.229 (spans in strings,
comparing nodes, combining errors), `derive_more` 2.1.1 (type lists, `!name`),
`zeroize_derive` 1.5.0 (walking types).

## Library gaps the ports work around

Each port has its own copy of these. Add one when a second port needs it, and
measure it with `just bench`.

- [~] syn's token types: `grammar` has `AttrPath`, `key`, `eq`,
      `parens`/`braces`/`brackets`, `list`, `lit_str`, `lit_char`, `lit_bool`,
      `lit_int`/`LitInt`, `lit`/`Lit`, `ident`/`any_ident`, `keyword`, `punct`,
      `lifetime`/`Lifetime` and `unquote_char`; `attrs` re-exports them, and
      `LitStr` keeps its token. `member` has `Index` and `Member`. miette-native
      and thiserror-native still have their own copies.
- [x] A span over a whole field, as syn's `Spanned` gives: `Field::whole_span`,
      which covers the type's closing delimiters.  `Variant::whole_span` and
      `DeriveInput::whole_span` do the same for their nodes.
- [x] `Attribute::parse_args` reads any delimiter, as syn does.
- [x] An error at the end of the input in the derive's own words:
      `SpanError::at_eof`.
- [x] syn's wording for leftovers in `parens`: `SpanError::unexpected`.
- [~] Several errors at once: `SpanError::combine` keeps each message and span,
      `extend_errors` and `into_error` use it, and `render` emits all of them;
      `miette-native` combines its own ranged error type instead (`Error` in
      `ports/miette-native/src/error.rs`), and `meta-derive`'s `ConfigError`
      accumulates its own errors. A downstream port keeps a ranged error type
      of its own.
- [x] `Generics` is `ToTokens` (the declaration form), and so are
      `GenericParam`, `WhereClause` and `GenericArg`; `emit::generics_for_impl`
      gives the impl form.
- [x] `AttrPath::is` matches a raw identifier by its name (`r#on_error` is
      `on_error`) without a downstream workaround.
- [x] `DeriveInput`, `Field` and `Variant` keep their closing delimiter as
      `close_span`, so `whole_span` covers the whole node from the parsed node
      alone.
- [x] `Expr::span` of a compound expression is its first token's span, as
      syn's is.
- [~] `Data` has `as_struct`/`as_enum`/`as_union`; its inherent `fields()`
      still hides an extension trait of the same name, which a downstream port
      has for `Data`, `Fields` and `&[Variant]` (about 90 lines).
- [x] `syn::File` is `item::File`, and `visit`, `visit_mut` and `fold`
      descend into fn bodies, and into the patterns and items in them. A
      mutable walk writes them back only when the re-emitted text changes
      (`to_string()`), so span-only changes are dropped and the original
      tokens stay.
- [x] `Attribute` is `ParseQuote`.
- [x] `Type::Group` is represented.

## API

- [~] The derive path is documented, with an example derive on the crate page.
      Checked by hand: `missing_docs` is a warning, not a gate, and `expr`,
      `pat`, `item` and `meta` allow it.
- [x] `meta-derive`: `FromMeta`, `FromAttributes`, `Flag`, `ConfigError` and
      `impl_from_meta!`, tested in `meta::config`.
- [x] `attrs::parse_attribute`, `attrs::doc_attribute`,
      `derive::visibility_from_tokens` and `item::validate_fn_bodies`, each
      with its tests.
- [x] `flatten_invisible_groups` and `flatten_invisible_slice` splice
      `Delimiter::None` groups, tested through the parsers and in `lib`.
- [~] Each feature builds alone (the library), checked by hand with
      `cargo check` per feature; no test does it. Some features also need
      `diagnostics` to test, for example `meta-derive`.
- [x] One attribute API: `Attribute` is the attribute type and `MetaItem` the
      entry type; `meta::Attr` and `meta::NestedMeta` are aliases, and the
      richer meta views are parsed on demand. A helper name given to
      `derive_input_with_helpers` is kept as tokens for the derive's grammar.
- [x] One generics type: `Generics` keeps parameters, bounds, defaults and
      the `where` clause; `Bound` keeps `?`/`for<...>` structure and converts
      to and from `Type`.
- [ ] One emission trait for every node; some only have `*_tokens` functions.
- [x] Plain parsers, no `Parse` trait: the spike that tried one (every AST
      type through `T::parse`/`T::parse_tokens`) only rewrote call sites and had
      to keep the free functions for the types with several grammars, so it
      added a second API without removing the first.
- [ ] Which of `value_or`, `item_or`, `parens_list` and the `attr-values`
      recogniser a second port uses; the rest belongs in args-native.
- [ ] Fewer generic copies of the grammar helpers: args-native's add about 20 KB.
- [x] `Type::span` is the first token's span for `Self`, `!`, `_` and `()`.
- [x] No clippy warnings.

## Decisions

- **A subset, not all of Rust.** What a derive does not need stays as tokens.
- **`derive_input` is strict, `derive_input_with_helpers` is not.** Lenient by
  default would ignore a malformed helper attribute.
- **The syn facade in `winnow-syn-compat/` is a migration aid for syn 3 only.** The native
  API may change as often as needed.
- **Code generation stays with `quote!`.**
- **One attribute API: `Attribute` and `MetaItem`.** `Attribute::tokens` is
  the only source of truth, and `set_tokens` rebuilds its parsed views, so
  eager parsing cannot go stale. `MetaItem` is the one entry type, keeping its
  tokens and exact spans; the `meta` layer's `NestedMeta` and `Attr` are
  aliases, and `cfg_attr`, the attribute form and the typed list contents are
  views parsed from the tokens on demand. Helper attributes are kept as
  tokens, because a derive's grammar is the authority on them.
- **An attribute's argument group stays opaque.** Its values are emitted
  again, and a fragment's group carries their precedence, so the parsers
  flatten the tokens around it but not inside it.
- **A derive's features never change to make a port or a benchmark easier.**
- **Parsers stay free functions; there is no `Parse` trait.** A type can have
  several grammars (`Generics` has five entry points) and the parsers compose
  with winnow combinators, which a single trait method cannot express.
  `ParseQuote` stays as the whole-stream trait behind `parse_quote!`.
- **A fn-pointer parameter is a subset of syn 3's `NamedArg`.** `fn(#[allow(x)] u8)`
  is held as `Type::Opaque`, and `args: ...` is an ordinary input where syn 3
  has `NamedArg.attrs` and `FnPtrVariadic`.
- **A bound keeps its kind.** `Bound` has a `Lifetime` variant, so emitting a
  bound never guesses a lifetime from a bare `Type::Path` name, and no
  lifetime set is passed to the emitters: `where a: Clone` stays a type even
  when `'a` is declared.
- **Written bound spacing is not compared directly.** `Bound::Trait` holds the
  parsed `Type`, so `syn_roundtrip` compares the impl header after both sides
  go through syn instead of comparing the emitted strings.
- **`args-native` error texts and spans can drift from the released derive.**
  A bare value option (`spec`, `name`, `alias`) reports the port's own message
  at the key, where the released derive errors at the next token ("expected
  `=`", or "expected parentheses" for `alias`): the port cannot see past the
  key. Message texts match where the grammars share them.
- **Builtin invocations follow syn 3.0.11 and later, including the pinned
  syn 3.0.15.** `k#name(…)` and `builtin # name(…)` parse as `Expr::Opaque`
  and `Type::Opaque` here, and as `Verbatim` in syn since 3.0.11 (3.0.6
  rejected them); both sides keep the arguments unparsed.

## Compared with syn 3.0.15

Variant counts. Equal counts do not mean equal coverage.

| enum | syn | winnow-syn | notes |
|---|---:|---:|---|
| `Expr` | 40 | 42 | no `Let`; ours adds `Labeled`, `Become`, `Attributed` and `Opaque` |
| `Item` | 16 | 15 | structs, enums and unions share `Derive`; ours adds `Macro2` |
| `Pat` | 18 | 16 | no `Const`, `Guard` |
| `Type` | 15 | 21 | ours adds `SelfType`, `TraitFn`, `Lifetime`, `PreciseCapture` and others |
| `Lit` | 9 | 9 | ours keeps decoded text for most, and the token for byte and C strings |

syn also has `parse_quote!`, `Punctuated`, lookahead, visitors and
`syn::File`, and keeps every token and span. The native crate has
`parse_quote!` behind `parse-quote`, its own `Punctuated`, `visit`,
`visit_mut` and `fold` for traversal, and `item::File`, but no lookahead; the
facade in `winnow-syn-compat/` has syn-shaped `parse_quote!` and
`Punctuated`.

## Performance

The winnow-1 audit triaged 592 findings; the measured fixes are in (no
owned-token closures, no needless stream copies). What is left:

- [x] Migrate the `Input = &[TokenTree]` parsers to `Tokens` (`TokenSlice`):
      `&[T]` clones every token it reads. This was the largest remaining cost.
      Every grammar parses borrowed tokens; the `Input` functions left are
      public entry points that bridge to it with `tokens::borrowed`.
- [x] Rewrite the list rules that split tokens before parsing, proving the
      scanner boundaries stay. `derive::parse_fields`, the `generics`
      parameter list and `where` predicates read their entries in place,
      `generics::parse_bound` parses a higher-ranked bound instead of copying
      it out and re-parsing it, and the `ty` comma lists (tuple elements, fn
      pointer parameters, `for<...>` lifetimes), `path` generic arguments and
      `meta::cfg_predicate` no longer pre-scan.
- [x] Audit the `item`, `expr` and `pat` scanners in their own pass. Nothing
      remains: they parse `Tokens`, their `Input` functions are entry points
      that delegate to it, and the comma splits they keep are ranges over a
      slice, which copy no token.
- [x] The copied-then-parsed sites (`expr_control`, `generics`, `meta`): the
      clones are `Rc` bumps of tokens kept for the fallback, and the typed
      views (`pattern()`, `default_type()`, ...) parse on demand. The pattern
      view copied its slice a second time; it now parses it in place.
- [~] Optimized bon expansion is not below syn yet; [bench/RESULTS.md](../bench/RESULTS.md)
      has the numbers. A spike of syn's flat token buffer (2026-12-16) removed
      nothing measurable: 3,317.31M vs 3,317.50M instructions for the
      attribute prefix, and converting every attribute was +29.6M. The residual
      is in emission (`quote` -> `Group::new` ->
      `DeferredTokenStream::evaluate_now` -> `ts_concat_trees`), not input
      decoding. A full flat migration (197 signatures, 234 `&mut Tokens`, 51
      `.stream()` sites, a breaking `Attribute::args`) is not worth it.

### Measured at 0.3.0

The saved bon family at `d14bf27` is the baseline: clean build -37.6% dev,
-37.4% release, -58.9% optimized; expansion -10.6/-8.6/-1.3%; stripped dylib
3114/2986/2410 KiB.  The emission batch after it (`b39edc1`, `96ccfc5`)
measures another -0.99% of native instructions; both are covered by the
saved runs below.  For sub-1% deltas use `perf stat -e instructions:u`
through `~/.local/bin/perf-node` (interleaved A/B, at least 4 runs):
task-clock is load-sensitive and has produced false alarms before.

### Measured after 0.4.0

The saved bon family at `435a9c2` (`ebd60b6`): clean build -35.2/-35.1/-55.1%,
expansion -10.3/-9.8/+0.4%, stripped dylib 3307/3115/2731 KiB. Re-measured at
`706c2ed` (`44e742e`) after the fn-argument and close-span retention commits:
within-run numbers unchanged within noise, every stripped dylib identical.

Items to measure with the bump: the emission residual, the `Attribute`
single-source rewrite, `Group` variants, closing-delimiter spans, and the
generics/attribute API merges.
