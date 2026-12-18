# Rosetta: syn 3 → winnow-syn

How each piece of a syn derive is written with winnow-syn. Every row is taken
from a port that passes its crate's tests: `ports/args-native`, `deser-native`,
`thiserror-native` and `miette-native` in the winnow-syn repository. Read one of them
next to its syn original when a row is not enough.

## Conventions

| | syn | winnow-syn |
|---|---|---|
| result | `syn::Result<T>` | `winnow_syn::Result<T>`, whose error is `SpanError` |
| a parser | `impl Parse for T`, `fn(ParseStream) -> Result<T>` | `fn(&mut Tokens<'_>) -> Result<T>`, a winnow parser |
| input of a parser | `ParseStream` | `Tokens<'_>`, which lends its tokens; older parsers take `Input<'_>` (`&[TokenTree]`) |
| lists | `Punctuated<T, Token![,]>` | `attrs::list(item)` → `Vec<T>` |
| strings | `String`, `LitStr` | `SharedStr` (`Cow<'static, str>`) |
| emission | `quote!(#node)` | `quote!(#node)` for `Type`, `Attribute`, `WherePredicate`, `Ident`; tokens kept as written elsewhere |
| combinators | `Lookahead1`, `peek`, `parse_terminated` | winnow: `opt`, `alt`, `dispatch!`, `peek`, `cut_err`, `.map`, `.verify_map` |

Use winnow-syn's own winnow version for the combinators (`cargo tree -i
winnow`); SKILL.md has the dependency line.

## Entry point

syn:

```rust
#[proc_macro_derive(Names, attributes(name))]
pub fn derive(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand(&input).unwrap_or_else(syn::Error::into_compile_error).into()
}
```

winnow-syn:

```rust
#[proc_macro_derive(Names, attributes(name))]
pub fn derive(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    let tokens = proc_macro2::TokenStream::from(input);
    match winnow_syn::derive::derive_input_with_helpers(tokens, &[]) {
        Ok(input) => expand(&input).unwrap_or_else(|e| e.to_compile_error()).into(),
        Err(e) => winnow_syn::error::render(&e).to_compile_error().into(),
    }
}
```

Pass the helper names the derive declares in
`#[proc_macro_derive(..., attributes(...))]`. A named helper is kept as tokens,
so the derive's grammar reads it: it is never read as a meta list first. An
attribute that is not a helper and not a meta list is kept whole, with an empty
`Attribute::meta`.

## Table

| syn | winnow-syn |
|---|---|
| `parse_macro_input!(input as DeriveInput)` | `derive::derive_input_with_helpers(tokens, &[])` |
| `DeriveInput { attrs, vis, ident, generics, data }` | the same names; `vis` is the tokens as written |
| `Data::Struct(DataStruct { fields, .. })` | `Data::Struct(fields)` |
| `Data::Enum(DataEnum { variants, .. })` | `Data::Enum(variants)`, a `Vec<Variant>` |
| `Fields::Named(f) => f.named` | `Fields::Named(fields)`, a `Vec<Field>` |
| `fields.iter()`, `.len()`, `.is_empty()` | the same on `Fields` |
| `field.ty` (`syn::Type`) | `field.ty` (`ty::Type`) to inspect and emit (`ToTokens`) |
| `variant.discriminant` | `variant.discriminant`, the tokens after `=` |
| `attr.path().is_ident("name")` | `attr.path == "name"` |
| `attr.meta` (`Meta::Path`, `List`, `NameValue`) | `attr.kind()?` → `MetaKind::Flag`, `List(group)`, `Value(tokens)` |
| `attr.parse_args_with(parser)` | `attr.parse_args(parser)`; only for `#[name(...)]` |
| `attr.parse_nested_meta(\|meta\| ...)` | `attr.parse_args(list(option))`, with `option` written with `attrs::key` |
| `meta.path.is_ident("skip")` | `key(input)?.is("skip")` |
| `meta.value()?.parse::<LitStr>()?.value()` | `eq(lit_str)` → `SharedStr` |
| `meta.input.parse::<Expr>()` kept as tokens | `attrs::expr` (feature `attr-values`) → the tokens; `attrs::opaque` up to the next comma |
| content of `#[name(...)]` in parentheses | `attrs::parens(inner)` |
| `Ident::unraw` | `emit::unraw(&ident.to_string())` |
| `generics.split_for_impl()` | `emit::generics_for_impl(&generics)` → three `TokenStream`s |
| `generics.make_where_clause().predicates.push(..)` | `generics.make_where_clause().push(pred)` |
| `generics.type_params()` | `generics.type_params()`, then match `GenericParam::Type { ident, bounds }` |
| `parse_quote!(T: Clone)` | `parse_quote!(T: Clone)` (feature `parse-quote`), or `parse_stream(quote!(T: Clone), generics::where_predicates)`, `ty::parse_type(quote!(..))`, `path::parse_path(quote!(..))` |
| `syn::parse2::<Type>(tokens)` | `ty::parse_type(tokens)` |
| `syn::parse2::<Path>(tokens)` | `path::parse_path(tokens)` |
| `syn::Error::new(span, msg)` | `SpanError::new_owned(span, msg)` |
| `syn::Error::new_spanned(node, msg)` | `SpanError::ranged(first, last, msg)`, or `error::compile_error_ranged(first, last, msg, None)` |
| `err.to_compile_error()` | `error::render(&err).to_compile_error()` |
| `err.combine(other)` | `SpanError::combine`; a port that needs ranged spans keeps a `Vec` of errors and renders each; see [errors](#errors) |
| `use syn::spanned::Spanned; node.span()` | `use winnow_syn::error::Spanned;` see [spans](#spans) for how they differ |
| `LitStr`, `LitInt`, `LitChar` | `grammar::lit_str`, `grammar::lit_int`, `grammar::lit_char`, or `grammar::lit` for any |
| `Index`, `Member` | `member::Index`, `member::Member` |
| `Token![,]`, `Token![..=]`, `custom_keyword!` | `winnow_syn::P(',')`, `grammar::punct("..=")`, `grammar::keyword("pub")` or `attrs::key(input)?.is("word")` |
| `input.peek(Token![=])` | `input.first()` and a `match`, or `dispatch!` on a peeked token |

## Recipes

### Attribute grammars

One function per option, returning an enum, and `list` around it. A wrong key
is committed with `.cut()`, so `list` reports it instead of stopping there:

```rust
use winnow::prelude::*;
use winnow_syn::attrs::{eq, key, list, lit_str, parens};
use winnow_syn::{Result, SharedStr, SpanError, Tokens};

enum Opt { Skip, Rename(SharedStr), With(Vec<SharedStr>) }

fn opt(input: &mut Tokens<'_>) -> Result<Opt> {
    let key = key(input)?;
    if key.is("skip") {
        Ok(Opt::Skip)
    } else if key.is("rename") {
        eq(lit_str).map(Opt::Rename).parse_next(input)
    } else if key.is("with") {
        parens(|input: &mut Tokens<'_>| list(lit_str).parse_next(input)).map(Opt::With).parse_next(input)
    } else {
        Err(SpanError::new_owned(key.span, format!("unknown option `{key}`")).cut())
    }
}

// for attr in field.attrs.iter().filter(|a| a.path == "name") { attr.parse_args(list(opt))? }
// #[name(skip, rename = "a", with("x", "y"))] gives three options; #[name(bogus)] says "unknown option `bogus`".
```

- `attrs::value_or(key.span, "expected a string", lit_str)` and
  `attrs::item_or` put the derive's own message where a value is missing or
  wrong, for a derive that wants its own message instead of syn's.
- In `parse_args`, input that ends too early is reported at the closing `)`, as
  syn does; tokens left over get "expected end of arguments" at the first one.
- `Attribute::parse_args` only reads `#[name(...)]`. For `#[name = ...]` and
  `#[name]`, match `attr.kind()?` first.

### The form of an attribute

```rust
match attr.kind()? {
    MetaKind::Flag => {}                       // #[source]
    MetaKind::Value(tokens) => {}              // #[label = "x"]
    MetaKind::List(group) => {}                // #[error(...)], #[error[...]] or #[error{...}]
}
```

To read a `Value` or a `List` with a grammar:
`let tokens = winnow_syn::token_vec(group.stream()); parser.parse_next(&mut Tokens::new(&tokens))`.
Check that nothing is left after it, as `parse_args` does.

### Errors

`SpanError` holds a main message and, through `combine`, any related
diagnostics. A derive that needs a range for each error, as syn's `combine`
allows, keeps its own error type, a few lines long. This is miette-native's:

```rust
pub struct Error(Vec<(Span, Span, String)>);

impl Error {
    pub fn new(span: Span, message: impl Display) -> Self { Error(vec![(span, span, message.to_string())]) }
    pub fn combine(&mut self, other: Error) { self.0.extend(other.0) }
    pub fn to_compile_error(&self) -> TokenStream {
        self.0.iter()
            .map(|(start, end, msg)| winnow_syn::error::compile_error_ranged(*start, *end, msg.clone(), None))
            .collect()
    }
}

impl From<SpanError> for Error {
    fn from(error: SpanError) -> Self {
        let rendered = winnow_syn::error::render(&error);
        Error(vec![(rendered.span, rendered.end.unwrap_or(rendered.span), rendered.message())])
    }
}
```

`new_spanned(tokens, msg)` is then the first and the last span of
`tokens.into_token_stream()`. Messages that syn makes, such as "expected
identifier", come from `.context(...)` and from `SpanError::new`; compare them
with the released derive's.

### Where clauses

```rust
let (impl_generics, ty_generics, where_clause) = winnow_syn::emit::generics_for_impl(&input.generics);
let where_clause = match (where_clause.is_empty(), extra.is_empty()) {
    (_, true) => where_clause,
    (true, false) => quote!(where #(#extra,)*),
    (false, false) => quote!(#where_clause, #(#extra,)*),
};
```

`generics_for_impl` already drops parameter defaults, as syn's `split_for_impl` does.

### Spans

`Spanned` exists for the parsed nodes, but some spans are not syn's:

| node | syn | winnow-syn |
|---|---|---|
| `Field` | the first token to the end of the type | the name, or the type for a tuple field; `full_span()` adds the attributes, `whole_span()` covers the whole field |
| `Type` | the whole type | its first token's span (`T` in `&T`, `(` in `()`) |
| `Attribute` | `#` to `]` | the `#`; join it with `attr.tokens`' last token for the whole |

Where a message's underline matters, use `Field::whole_span`: it joins the
first token with the field's last token as written, closing delimiters
included. `Variant::whole_span` and `DeriveInput::whole_span` do the same for
their nodes. When the tokens as written are still at hand (`attr.tokens`),
join those too.

### A darling config struct

`darling` is a derive layer over syn's attributes. Its job can be done with
`winnow_syn::meta` plus the `meta-derive` feature (`meta::config`), which was
grown in `bon-native` and moved into the library.

| darling | winnow-syn |
|---|---|
| `NestedMeta` (`Path`/`NameValue`/`List`) | `meta::NestedMeta`, an alias of `attrs::MetaItem`, with `NestedMetaKind::{Flag, Value, List}` |
| `FromMeta` | `meta::FromMeta`, with impls for `()`, `bool`, `String`, `Ident`, `Flag`, `Option`, and several AST nodes |
| `FromAttributes` | `meta::FromAttributes`, implemented by `impl_from_meta!` with `@attributes("name")` |
| `#[darling(rename = "x")]` | a leading string literal on the field: `"x" field: T = [];` |
| `#[darling(default)]` | `field: T = [default];` |
| `#[darling(with = f)]`, `map = g` | `field: T = [with(f)]`, or `[with(f) map(g)]`; `[default with(f)]` adds a fallback |
| `#[darling(multiple)]` | `field: Vec<T> = [multiple with(f)];` |
| `#[darling(flatten)]` | `field: T = [flatten];`: `T` gets the unclaimed items through `FromMeta::from_list` |
| `#[darling(skip)]` | `field: T = [skip];`, initialized with `Default::default()` |
| `Flag` | a bool set by the presence of a bare key |
| `Error::accumulator` | keep a `Vec` of `SpanError` and render each (see [errors](#errors)) |
| `Error::unknown_field_with_alts` | compare the key, then suggest with a Jaro-Winkler score |
| `Error::with_span` | `SpanError` already carries the span |
| `darling::util::path_to_string` | match `AttrPath` segments, or `SharedStr::to_string` |
| `darling::ast::Data` | `derive::Data` |
| `darling::ast::Fields` | `derive::Fields` |

`multiple` collects what `with(f)` parses: there is no `FromMeta` for `Vec`,
so with `field: Vec<T>`, `[multiple]` alone does not compile. `meta-derive`
provides the error type with field locations and "did you mean", `Flag`, and
the `macro_rules!` that generates the `FromMeta` impls (a proc-macro crate
cannot use its own derive).

## No counterpart yet

- `syn::File`: parse the items with `item::parse_items`, and handle a shebang
  and inner attributes yourself.
- `Attribute::parse_args` for `#[name[...]]` and `#[name{...}]`: read
  `MetaKind::List(group)` and parse the group.
- An error at the end of the input in the derive's own words: `SpanError::at_end()`
  says whether the input ended, and `input.is_empty()` checks it before parsing.
