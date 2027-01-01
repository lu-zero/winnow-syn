# Changelog

## 0.5.0 (2027-01-01)

### Changed

- `derive::Field` has a `ty_tokens` field again, removed in 0.3.0: the
  type's token slice captured before parsing, puncts and groups included,
  for consumers that need the original spans, such as codegen that
  interpolates user syntax into generated items. Emission still re-emits
  from `Field::ty` (0.5.0, breaking): a downstream struct literal for
  `Field` needs the new field.
- `item::TypedArg` has a `ty_tokens` field, mirroring `pat_tokens`:
  captured at parse, refreshed by `visit_pat_type_mut` and `fold_pat_type`
  when a mutation changes the type's text, and honored by emission
  (0.5.0, breaking): a downstream struct literal for `TypedArg` needs the
  new field.
- `path::GenericArgs` has a `close_span` field, the closing angle
  bracket's span, mirroring `open_span`: captured at parse and honored by
  emission, so boundary puncts of path generics keep their written spans
  through mutations and diagnostics land on the user's source
  (0.5.0, breaking): a downstream struct literal for `GenericArgs` needs
  the new field.

### Fixed

- `meta`'s default `from_value` names the literal's type in type errors
  and spans the value, as darling's defaults do, instead of rejecting
  every literal as a generic "value".

## 0.4.0 (2026-12-28)

### Added

- Compiler builtin invocations parse in expression and type position:
  `k#name(…)`, which current rustc passes as one identifier token, and the
  older `builtin # name(…)`, which expression position previously rejected.
  Both are kept verbatim as `Expr::Opaque` and `Type::Opaque`, as syn 3.0.11
  keeps them `Verbatim`; the arguments are not parsed.

### Changed

- `Expr` has a new `Opaque` variant, a public shape change (0.4.0, breaking):
  a downstream match over `Expr` needs an arm for it.
- The proc-macro2 minimum is 1.0.112, which lexes `k#name` as one identifier
  like current rustc does, and still builds on rust 1.71.

## 0.3.1 (2026-12-27)

### Added

- `pretty`: opt-in width-aware pretty-printer (Oppen 1979 scan/print engine)
  with a `Pretty` trait and `to_pretty_string` for expressions, types,
  patterns, paths, generics, items, attributes, macros, and literals.
  Behavior-compatible reimplementation; formatting behavior follows
  prettyplease 0.3.0 by David Tolnay (MIT OR Apache-2.0).
  Not part of `full`.

## 0.3.0 (2026-12-19)

### Added

- `Expr::Group` and `Type::Group`, an invisible group around an expression
  or type, as a `$e:expr` or `$t:ty` fragment arrives, and `PatKind::Type`
  (`pat::TypePat`), a `pat: Type` pattern.  Each is parsed, emitted, and
  walked by `Visit`, `VisitMut` and `Fold`.
- `DeriveInput::close_span`, `Field::close_span` and `Variant::close_span`,
  the span of the node's last token as written, `Field::ty_span`, the span of
  a field type's first token, and `DeriveInput::whole_span` and
  `Variant::whole_span`, as syn's `Spanned` gives them.
- `item::File`, a whole Rust file with a shebang, inner attributes and items,
  with `item::parse_file` for a token stream and `item::parse_file_str` for
  source text, and `ParseQuote` for it behind `parse-quote`.
- `Visit::visit_file`, `VisitMut::visit_file_mut` and `Fold::fold_file`,
  walking a `File`'s inner attributes and items.
- The `visit` feature gates the traversal layer: `Visit`, `VisitMut` and
  `Fold` compile only when it is enabled.  `full` includes it, so the default
  is unchanged, and a derive that does not traverse no longer compiles it.
- `Visit`, `VisitMut` and `Fold` descend into `FnBody::Block`, with
  `visit_fn_body`, `visit_fn_body_mut` and `fold_fn_body`, and walk the
  patterns and items kept as tokens in statements, match arms, closure
  parameters, conditions and `for` expressions. A body or pattern that does
  not parse is skipped, and a mutable walk writes a body, pattern or item
  back only when its re-emitted text changed: `to_string()` is the
  comparison, so a walk that changes only spans keeps the original tokens.

### Changed

- `Visit` no longer takes a lifetime: `Visit<'ast>` is `Visit`, and its
  methods take `&T` instead of `&'ast T`. The AST owns its data, and the
  lifetime blocked walking a node parsed on demand inside a walk (0.3.0,
  breaking).
- `generics::GenericsExt`, `GenericParamExt` and `PredicateExt` are gone:
  `Generics` is the one type, with each bound a `generics::Bound` that keeps
  `?Sized`, `for<'a>` and the bound's syntax, parsed const-parameter types and
  defaults, and the `where` clause in `Generics::where_clause`.
  `Generics::idents`, `GenericParam::default_type` and
  `GenericParam::const_default` replace the `GenericsExt` helpers,
  `Bound::to_type` and `Bound::from_type` convert between bounds and types,
  and `parse_bounds`/`bounds` replace `parse_bounds_ext`/`bounds_ext`
  (`where_predicates_ext` is `where_predicates`) (0.3.0, breaking).
- `Generics::where_clause` holds the `where` predicates as written rather
  than lifetime bounds moved in from the parameters (0.3.0, breaking).
- `expr::Lit::ByteStr`, `Lit::Byte` and `Lit::CStr` keep their `Literal`
  token instead of a `Span`; the decoded value stays available from
  `as_byte_str`, `as_byte` and `as_c_str` (0.3.0, breaking).
- `ty::Type::SelfType` holds an `Ident`, `Type::Never` and `Type::Infer` hold
  a `Span`, and `Type::Tuple` is `{ span, elems }`, with the span of the
  opening parenthesis (0.3.0, breaking).
- `derive::DeriveInput`, `derive::Field` and `derive::Variant` have a
  `close_span` field; `Field::whole_span` ends there, so it covers the
  closing delimiters of the type (0.3.0, breaking).

- `emit::lifetime_names`, `emit::bound_tokens` and
  `emit::where_predicate_tokens_with` are gone: a bound keeps its kind
  (`Bound::Lifetime`), so emission no longer guesses a lifetime from a bare
  path name, and `where_predicate_tokens` is the one predicate renderer
  (0.3.0, breaking).
- One attribute API (0.3.0, breaking): `attrs::Attribute` is the attribute
  type and `attrs::MetaItem` the entry type. `meta::Attr` is now an alias of
  `Attribute`, `meta::NestedMeta` an alias of `MetaItem`, and `meta::AttrForm`
  a view returned by `Attribute::form(helpers)`. `Attribute`'s fields are
  private: `tokens()` is the source of truth, and `set_tokens` re-parses
  `path()`, `kind()`, `meta()` and `args()`. `args_tokens()` is removed in
  favour of `args()`, which lends a slice. `Attribute::kind()` returns
  `&AttrKind` instead of `Result<MetaKind>`.
- `MetaKind` is the entry kind for both APIs: `Value` holds a `MetaValue`,
  `List` a `Group` whose entries `MetaItem::items()` parses on demand, and
  `Opaque` keeps entries that are not meta items. `MetaValue`,
  `MetaValueKind` and `MetaItem::span` (the key; `full_span` covers the entry)
  follow the nested meta API. `MetaItem::value_str_list` becomes
  `as_str_list`, and `MetaItem::as_meta_item` is gone: the types are the same.
- `derive::derive_input_with_helpers` keeps helper attributes as tokens
  instead of reading them as meta lists, so the derive reads them with its
  own grammar. Their `Attribute::meta` is empty.

- `winnow` is required as `1.0.5` or newer in the `1.x` series, instead of
  exactly `1.0.5`, so a consumer is no longer forced to duplicate it.

### Fixed

- Byte and C string literals are emitted as they were written: a raw or
  escaped spelling round-trips, and a C string with an interior NUL is no
  longer turned into a `compile_error!`.
- `Type::span` is the first token's span for `Self`, `!`, `_` and `()`,
  instead of the call site.

### Removed

- `derive::Field::ty_tokens` (0.3.0, breaking): emit `Field::ty` with
  `quote!` instead.

## 0.2.1 (2026-12-18)

### Added

- `Data::as_struct`, `Data::as_enum` and `Data::as_union`, the fields or
  variants of one kind, as syn's `DataStruct`, `DataEnum` and `DataUnion`
  payloads give them.
- `Field::whole_span`, the span of a whole field, attributes, visibility,
  name and type included, as syn's `Spanned` gives it.
- `ParseQuote` for `Attribute`, behind `parse-quote`.
- `SpanError::at_eof` and `SpanError::unexpected`, which word an error at the
  end of the input and a leftover token as syn does
  (`unexpected end of input, expected X` and
  `unexpected token, expected X`).

### Changed

- `Attribute::parse_args` reads an attribute's arguments from `(...)`,
  `[...]` and `{...}`, as syn does; an invisible group stays rejected.
- `Expr::span` of a compound expression starts at its first token, as syn's
  `Spanned` does, instead of at the operator.

### Fixed

- The generics parser rejects a bound after a const parameter, as syn and
  rustc do. `GenericParamExt::Const::bounds` stays for API compatibility and
  is always empty.
- A chained range operator (`a..b..c`, or a range after a leading or open
  range) is an error at the second operator, as syn rejects it.
- `AttrPath::is` matches a raw identifier by its name, so `#[r#on_error]`
  matches `on_error`.
- Every clippy warning in the workspace.

The `Lit` token shape (byte and C strings keeping their token) and the
`Type` span shape (`Self`, `!`, `_` and `()`) are deferred to 0.3.0, since
both change a public shape.

## 0.2.0 (2026-12-17)

### Added

- `DeriveInput::keyword_span`, the span of the `struct`, `enum` or `union`
  keyword, and `Generics::open`, the span of the opening `<`, so a derive can
  underline what syn's `Spanned` does.
- `Visit`, `VisitMut` and `Fold` over the native AST, with one default method
  per node and syn's pruning semantics.
- `meta-derive`: `FromAttributes`, `Flag`, `ConfigError`, `impl_from_meta!`
  and `FromMeta` impls for standard types and AST nodes, outside `full`.
- `attrs::parse_attribute`, `attrs::doc_attribute`,
  `derive::visibility_from_tokens`, `item::validate_fn_bodies` and
  `FnItem::validate_body`.
- Invisible (`Delimiter::None`) groups are transparent to the syntax parsers,
  and `SpanError::at_end` says when an error is at the end of the input.
- Recovering parsers: `parse_block_recovering` keeps a statement that does
  not parse as an `OpaqueStmt`, and `parse_nested_meta_recovering` keeps a
  meta entry that does not parse.
- `ErrorKind`, `SpanError::kind`, `SpanError::is_unsupported` and
  `SpanError::unsupported`, so a parser can tell invalid syntax from valid
  syntax that it does not parse.
- `SpanError::combine`, `extend_errors`, `combined`, `messages` and
  `related`, and `render` emits every combined diagnostic.
- `derive::Visibility` and `VisibilityKind`, with the restricted path and the
  `in` span, and `TryFrom<TokenStream>`.
- `Signature` accessors for the `fn`, `const`, `async`, `unsafe` and `safe`
  keywords, and `Safety::span` and `Safety::is_unsafe`.
- `Generics` parameter helpers (`params`, `lifetimes`, `type_params`,
  `const_params`, and their `_mut` forms, and `make_where_clause`), and
  `WhereClause`'s `new`, `is_empty`, `len`, `iter` and `push`.
- `Path::get_ident` and `Path::is_ident`, and `format_ident!`.
- `LitStr` keeps its token, suffix and span, and `Lit` re-emits it.
- `parse-quote`: `parse_quote!` builds native AST nodes from a token stream.
- `punctuated::Punctuated`, `member::Member` and `const_arg::ConstArg`.
- A fifth port, `bon-native` against bon-macros 3.10.3, with `darling` and
  `prettyplease` replaced by `meta-derive` and the native emitter.

### Changed

- `ty::BareFnArg` keeps a named fn-pointer parameter (`x: u8`) instead of
  dropping the name, as syn 3's `NamedArg` does.
- `Member::Unnamed` now holds an `Index` (its value and span) instead of the
  `{ index: Literal, span: Span }` shape of 0.1.0. This breaks code that
  matches the old variant, so this release is 0.2.0.

### Fixed

- Invisible groups are spliced at every parser entry point, including brace
  bodies parsed on their own, generics, where clauses, match arms, meta lists
  and `cfg` predicates. An attribute's argument group stays opaque.
- A lone `box` or `builtin` is a missing expression, not unsupported syntax.
- `impl_from_meta!` keeps a renamed field's name and the errors reported
  before it.
- The `Visit`, `VisitMut` and `Fold` walks reach impl method attributes,
  labels, every enum variant and named fn-pointer parameters.
- `Punctuated`'s `Extend<Pair>` inserts a separator instead of panicking.
- A lifetime parameter rejects trailing tokens.
- An unknown item keeps its terminating `;` or body, a type named `de`
  parses, and the `_` placeholder and C string literals are kept.
- Diagnostics keep every message, span, error kind and note.

## 0.1.0 (2026-12-12)

The first release.

### Added

- Derive input parsing: `DeriveInput`, fields, variants, attributes, generics
  and `where` clauses, with span-bearing `SpanError`s.
- The wider grammar behind `full`: types, paths, generic arguments,
  expressions, patterns, items, attributes, `cfg_attr` and diagnostics.
- Cargo features for each layer: `grammar`, `attrs`, `types`, `generics`,
  `derive`, `diagnostics`, `attr-values`, `meta`, `expr`, `pat` and `item`.
- Grammar helpers over borrowed tokens (`Tokens`): `key`, `eq`, `parens`,
  `braces`, `brackets`, `list`, `lit_str`, `lit_bool`, `lit_int`/`LitInt`,
  `lit`/`Lit`, `lit_char`, `ident`/`any_ident`, `keyword`, `punct`,
  `lifetime`/`Lifetime` and `unquote_char`.
- `winnow-syn-compat`, a syn 3 facade for migrating an existing derive, and
  `winnow-syn-compat/compiler-check`, which compares it with syn inside rustc.
- Four derives ported in `ports/`, against winnow-args 0.6.5, deser 0.10.2,
  thiserror 2.0.21 and miette 7.6.0, with checking suites for thiserror and
  miette.
- A benchmark comparing each port with the released derive on syn, and
  `probe-syn` with `probe-compat` and `probe-native`, in three profiles, with
  its results and figures in the README.

### Notes

- The minimum supported Rust version is 1.71.
- `bench/RESULTS.md` records where winnow-syn is behind as well as ahead; the
  syn-compatibility facade is slower to build than syn, and the deser,
  thiserror and miette ports are behind in some rows.
- Not represented yet: `Expr::Group`, `Type::Group`, `Pat::Type` and
  `Pat::Guard`. [docs/CHECKLIST.md](docs/CHECKLIST.md) has the open work.
