# Rosetta: syn 3 → winnow-syn

Common patterns translated. `syn` column uses the API in `deser-derive`; the
winnow-syn column uses this crate for syntax and `deser-derive-winnow` for
deser-specific attributes and code generation. Items named `deser_attrs` or
`codegen` below live in that second crate; everything else is in `winnow-syn`.

## Conventions

| | syn | winnow-syn |
|---|---|---|
| parse result | `syn::Result<T>` | `PResult<T> = Result<T, ErrMode<SpanError>>` |
| parse entry | `syn::parse2::<T>(tokens)`, `syn::parse_str::<T>(s)` | type-specific `parse_*` functions or `parse_stream(tokens, parser_fn)` |
| token helpers | `&mut ParseStream` | `&mut Input<'_>` (`&[TokenTree]`) |
| errors | `syn::Error` | `SpanError` (single `span` + static `expected`), `Diagnostics` for collecting |
| strings | `String` / `LitStr` | `SharedStr = Cow<'static, str>` |
| emission | `quote!(#node)` via `ToTokens` | explicit `*_tokens(&node)` helpers |
| crate scope | everything public | `expand_*`, parsers and error helpers public; `codegen` helpers `pub(crate)` |

## Proc-macro entry point

syn:
```rust
use syn::parse_macro_input;

#[proc_macro_derive(Serialize, attributes(deser))]
pub fn derive_serialize(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as syn::DeriveInput);
    match expand(&input) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}
```

winnow-syn:
```rust
use winnow_syn::{codegen, derive::derive_input, error};

#[proc_macro_derive(Serialize, attributes(deser))]
pub fn derive_serialize(input: TokenStream) -> TokenStream {
    let tokens: proc_macro2::TokenStream = input.into();
    let output = derive_input(tokens)
        .and_then(|input| codegen::expand_serialize(&input));
    match output {
        Ok(tokens) => tokens.into(),
        Err(mode) => {
            let err = match mode.into_inner() {
                Ok(err) => err,
                Err(_) => winnow_syn::SpanError::new(
                    winnow_syn::Span::call_site(), "incomplete input"),
            };
            error::compile_error_tokens(err.span, err.expected, None).into()
        }
    }
}
```

`derive_input` also has `derive_input_diagnostic`, which returns
`(Option<DeriveInput>, Vec<SpanError>)` when you want tolerant parsing.

## Rosetta table

| pattern | syn | winnow-syn |
|---|---|---|
| Parse the macro input | `parse_macro_input!(input as DeriveInput)` | `derive_input_with_helpers(input.into(), &["deser"])` → `PResult<DeriveInput>` |
| Parse a type | `syn::parse2::<syn::Type>(tokens)` | `ty::parse_type(tokens)` or `ty::ty(&mut input)` |
| Parse an expression | `syn::parse2::<syn::Expr>(tokens)` | `expr::parse_expr(tokens)` or `expr::expr(&mut input)` |
| Parse a pattern | `syn::parse2::<syn::Pat>(tokens)` | `pat::parse_pattern(tokens)` / `parse_pattern_with_guard` |
| Parse an item | `syn::parse2::<syn::Item>(tokens)` | `item::parse_item_stream(tokens)` / `parse_items` |
| Parse a path | `syn::parse2::<syn::Path>(tokens)` | `path::parse_path(tokens)` |
| Parse generics / where | `syn::parse2::<syn::Generics>` / `WherePredicate` | `generics::parse_generics(tokens)`, `where_predicates(tokens)`, `parse_generics_ext` |
| Parse attributes | `attr.parse_nested_meta(...)` | `attrs::deser_meta(tokens)`, `meta::parse_nested_meta(tokens)`, `meta::parse_attrs(tokens)` |
| Deser attribute struct | `ContainerAttrs::of(&input, direction)` | `codegen::expand_*` does it; `deser_attrs::DeserAttrs::parse(tokens, level)` |
| Check an attribute path | `attr.path().is_ident("deser")` | `attr.path == "deser"` or `attr.path.ends_with("::deser")` |
| Field/variant names | `ident.to_string()` + rename logic | `codegen::field_name_for(...)`, `variant_name_for(...)`, `name_to_tokens(&Name)` |
| Directional value | custom `Directional<T>` in deser-derive | `DeserAttrs::rename_for(direction)`, `adapter_for(direction)`, `bounds_for(direction)` |
| Generic impl split | `input.generics.split_for_impl()` | `codegen::generics_tokens_for(input, direction, attrs)` → `.decl`, `.ty_args`, `.where_clause()` |
| Helper generics (`'__a`, `'de`) | `bound::with_de_lifetime` | `GenericTokens::helper()` / `helper_ty_args` |
| Where clause tokens | `quote! { where #(#preds),* }` | `codegen::where_clause_tokens(&preds)` |
| Emit a type | `quote! { #ty }` (ToTokens) | `codegen::type_tokens(&ty)` |
| Emit an expression | `quote! { #expr }` | `codegen::expr_tokens(&expr)` |
| Emit a name as `&str` | `quote! { #name }` | `codegen::name_tokens(&name)` / `name_to_tokens` |
| Construct from source text | `parse_quote! { T: Clone }` | no `parse_quote!`; call the relevant `parse_*` on a `TokenStream` |
| Error with span | `syn::Error::new_spanned(node, msg)` | `SpanError::new(node.span(), "expected …")` / `err_at(&tokens, msg)` |
| Error to tokens | `err.to_compile_error()` | `error::compile_error_tokens(span, expected, note)` |
| Combine errors | `err.combine(other)` | `Diagnostics::error(...)` / `extend(...)` / `into_result()` |
| Span of a node | `use syn::spanned::Spanned; node.span()` | `use winnow_syn::error::Spanned; node.span()` or `span_or_call_site` |
| Compare spans | `Span: PartialEq` (proc-macro2) | `error::same_span(a, b)` (token-exact with span-locations) |
| Comma list | `Punctuated<T, Token![,]>` | `Vec<T>` + `split_commas(tokens)` |
| Literal string | `LitStr` / `Expr::Lit` | `expr::Lit::Str(SharedStr)`, `Expr::as_str()` |
| Raw identifier name | `ident.unraw()` (`syn::ext::IdentExt`) | `deser_attrs::ident_name(ident)` / `codegen::unraw(&str)` |
| Per-direction codegen | custom in deser-derive | `codegen::expand_serialize` / `expand_deserialize` / `expand_both` |
| Open enums | attribute macros in deser-derive | `open_enum::expand_open_enum` / `expand_variant` |

## Recipes

### Read a struct's fields once

syn:
```rust
let fields: Vec<_> = match &input.data {
    syn::Data::Struct(data) => data.fields.iter().collect(),
    _ => return Err(syn::Error::new_spanned(&input.ident, "expected struct")),
};
```

winnow-syn:
```rust
let fields: Vec<_> = match &input.data {
    winnow_syn::derive::Data::Struct(data) => data.iter().collect(),
    _ => return Err(winnow_syn::SpanError::new(
        input.span, "expected struct")),
};
```

### Emit an impl header

syn:
```rust
let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();
quote! {
    #[automatically_derived]
    impl #impl_generics Trait for #ident #ty_generics #where_clause {}
}
```

winnow-syn (inside the crate; external users call `expand_*`):
```rust
let g = codegen::generics_tokens_for(input, direction, attrs);
let (decl, ty_args) = (&g.decl, &g.ty_args);
let where_clause = g.where_clause();
quote! {
    #[automatically_derived]
    impl #decl Trait for #ident #ty_args #where_clause {}
}
```

### Parse and validate `#[deser(...)]`

syn/deser-derive:
```rust
let mut seen = Vec::new();
attr.parse_nested_meta(|meta| {
    let name = meta.path.get_ident().unwrap().to_string();
    seen.push(name);
    Ok(())
})?;
```

winnow-syn:
```rust
let attrs = deser_attrs::DeserAttrs::parse(tokens, deser_attrs::Level::Container)?;
// `attrs.seen` holds (name, span); typed values are behind `*_for(direction)`
```

### Build a compile error with a note

syn:
```rust
syn::Error::new_spanned(field, "use an adapter")
    .to_compile_error()
```

winnow-syn:
```rust
error::render_with_note(&err, "use an adapter").to_compile_error()
// or directly:
error::compile_error_tokens(err.span, err.expected, Some("use an adapter"))
```

## No counterpart

- `parse_quote!` macro.
- `ToTokens` trait and blanket `quote!(#node)` emission; each node has a
  `*_tokens` helper instead.
- `Punctuated<T, P>`; lists are plain `Vec<T>`.
- `Visit`, `VisitMut`, `Fold`, `extra-traits`, `full`, `test` features.
- `custom_keyword!`, `custom_punctuation!`, `syn::File`, byte/CStr literal
  types, verbatim nodes.
- `syn::Error::to_compile_error()` for multiple combined errors; use
  `Diagnostics` + `render_policy_diagnostics`.

When a pattern is missing, the usual translation is: parse the token stream
with the matching `parse_*` function, keep the result in the typed AST, and
emit it with the matching `*_tokens` helper.
