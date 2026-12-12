# Status

Where winnow-syn stands, and what is open. `[x]` is done and tested, `[~]`
partial, `[ ]` not done. Size and speed against syn are in
[bench/RESULTS.md](../bench/RESULTS.md).

## Grammar

- [~] Derive input: compared with syn 3.0.6 on 151,647 items that carry a
      derive, from the latest version of each crate in a local registry. None
      differ, allowing for the decisions below, and none is rejected.
      Attributes are compared by their exact tokens, not by how they split
      into entries.
- [~] The rest: on 86 crates (1.12M lines), every type, expression, item and
      pattern round-trips, nested ones included (`--by-variant`).
      [`tools/syn-compare`](../tools/syn-compare/README.md) reproduces these,
      counting an `Opaque` part as a rejection.
- [x] Rejected on purpose, as rustc 1.100 and nightly 1.102 reject them:
      `builtin # offset_of(…)`, `box` expressions, `box` and `const { }` patterns,
      `S { x @ Some(_) }`.
- [x] Kept as tokens and parsed on demand: fn bodies (`FnBody::block()`),
      items in blocks (`StmtKind::item()`), const and static initializers
      (`expr_ast()`), generic defaults, and the patterns of `let`, `for`, match
      arms and closures (`pattern()` and the like).
- [ ] Not represented: `Expr::Group`, `Type::Group`, `Pat::Type` (only as a
      parameter) and `Pat::Guard` (a guard is `pat::PatWithGuard`). Lifetime
      and const arguments in `ty::PathSegment::args` are `Type` variants.
- [ ] `a..b..c`, which syn rejects, is accepted, and so are let chains in
      any edition: rustc wants edition 2024.
- [ ] Boundaries in generics, meta values and match-arm heads come from token
      scans; conditions end where the expression grammar ends. In a meta value, `X << 2, next` is ambiguous with a generic list.
- [ ] Literal spelling: raw byte strings are emitted escaped, and C strings
      with an interior NUL are dropped.
- [ ] The generics parser accepts bounds after a const parameter.

## Ports

Each is in `ports/`, has every feature of the released derive, and is compared
with it by `just bench`.

- [x] `args-native`, winnow-args-derive 0.6.5: 437/437 of the derive's copied tests.
- [x] `deser-native`, deser-derive 0.10.2: 397/397 of deser's derive tests, and its
      own tests in `ports/deser-native/tests/`.
- [x] `thiserror-native`, thiserror-impl 2.0.21: thiserror's tests, and the same
      expansions and messages (`tools/thiserror-suite`).
- [x] `miette-native`, miette-derive 7.6.0: miette's tests and the same expansions.
      One message differs: syn's "unexpected end of input, " prefix
      (`tools/miette-suite`).
- [ ] `args-native` and `args-syn` to winnow-args 0.6.8, whose new features and a
      changed internal trait keep `args-native` from building with it.
- [ ] deser-native's conformance test runs without `DESER_SRC`; it skips today.
- [ ] deser-native has about 30 unused items and an `#[allow(dead_code)]`, and its
      modules do not follow deser-derive's, so the two cannot be read side by side.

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
      `lifetime`/`Lifetime` and `unquote_char`; `attrs` re-exports them. A
      string literal that keeps its token, tuple `Index` and `Member` are not
      there. miette-native and thiserror-native have about 220 lines each.
- [ ] A span over a whole field, as syn's `Spanned` gives: miette-native's `field_span`.
- [ ] `Attribute::parse_args` only reads `(...)`; syn reads any delimiter.
- [ ] An error at the end of the input in the derive's own words.
- [ ] syn's wording for leftovers in `parens`: "unexpected token, expected `)`".
- [ ] Several errors at once, as syn's `combine` does: each port has an error type.

## API

- [x] The derive path is documented, with an example derive on the crate page;
      `missing_docs` keeps it so. `expr`, `pat`, `item` and `meta` are not.
- [x] Each feature builds alone.
- [ ] One attribute API: `MetaItem`, `meta::NestedMeta` and `meta::Attr` overlap
      with the attribute grammars. A helper name given to
      `derive_input_with_helpers` is read as a meta list before the grammar.
- [ ] One generics type: `Generics` and `GenericsExt` each lose something.
- [ ] One emission trait for every node; some only have `*_tokens` functions.
- [ ] A `Parse` trait or plain parsers: try both on the same code first.
- [ ] Which of `value_or`, `item_or`, `parens_list` and the `attr-values`
      recogniser a second port uses; the rest belongs in args-native.
- [ ] Fewer generic copies of the grammar helpers: args-native's add about 20 KB.
- [ ] `Type::span` is the call site for `Self`, `!`, `_` and `()`.
- [ ] 19 clippy warnings.

## Decisions

- **A subset, not all of Rust.** What a derive does not need stays as tokens.
- **Fn-pointer parameter names are dropped**: they are not part of the type.
- **`'b: 'a` on a parameter becomes `where 'b: 'a`** in `Generics`.
- **`derive_input` is strict, `derive_input_with_helpers` is not.** Lenient by
  default would ignore a malformed helper attribute.
- **The syn facade in `winnow-syn-compat/` is a migration aid for syn 3 only.** The native
  API may change as often as needed.
- **Code generation stays with `quote!`.**
- **A derive's features never change to make a port or a benchmark easier.**

## Compared with syn 3.0.6

Variant counts. Equal counts do not mean equal coverage.

| enum | syn | winnow-syn | notes |
|---|---:|---:|---|
| `Expr` | 40 | 40 | no `Group`, `Let`; ours adds `Labeled`, `Become` and `Attributed` |
| `Item` | 16 | 15 | structs, enums and unions share `Derive`; ours adds `Macro2` |
| `Pat` | 18 | 15 | no `Type`, `Const`, `Guard` |
| `Type` | 15 | 20 | no `Group`; ours adds `SelfType`, `TraitFn`, `Lifetime`, `PreciseCapture` and others |
| `Lit` | 9 | 9 | ours keeps decoded text, so the spelling can change |

syn also has `parse_quote!`, `Punctuated`, lookahead, visitors and
`syn::File`, and keeps every token and span. The native crate has none of
those; the facade in `winnow-syn-compat/` has `parse_quote!` and `Punctuated`.
