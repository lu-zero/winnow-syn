//! Native open enums (`#[deser::open_enum]` and `#[deser::variant]`), without `syn`.
//!
//! An open enum is a trait whose implementations are its variants.  The trait
//! gets a hidden method returning the variant of a value; `#[deser::variant]`
//! implements it and `OpenVariant<dyn Trait>` for the type.  The variant
//! carries its name in every `rename_all` style, the trait picks one.  All the
//! rest (registration, serialization, deserialization) lives in deser-core,
//! behind `__derive`.
//!
//! This module only needs the `attrs`, `expr`, `types` and `deser-attrs`
//! layers.  It deliberately does not use `item`/`meta`/`paths`: the items are
//! validated with the type layer and their original tokens are kept verbatim
//! so spans and everything the subset does not model survive into the output.
use proc_macro2::{Delimiter, Group, Literal, Punct, Spacing, TokenTree};
use quote::{quote, quote_spanned};
use winnow::error::ErrMode;

use winnow_syn::attrs::{MetaItem, MetaKind, deser_meta};
use winnow_syn::expr::{self, Expr, Lit};
use winnow_syn::ty::{self, Type};
use winnow_syn::{Ident, Input, SharedStr, Span, SpanError, TokenStream, token_vec};

use crate::deser_attrs::{self, Name, RenameAll, VariantName};

/// The hidden method injected into the trait and implemented by variants.
const METHOD: &str = "__deser_variant";

fn to_error(err: ErrMode<SpanError>) -> SpanError {
    err.into_inner()
        .unwrap_or_else(|_| SpanError::new(Span::call_site(), "incomplete attribute"))
}

fn err_at(tokens: &[TokenTree], expected: &'static str) -> SpanError {
    SpanError::new(
        tokens
            .first()
            .map(TokenTree::span)
            .unwrap_or_else(Span::call_site),
        expected,
    )
}

// ---------------------------------------------------------------------------
// Attribute values
// ---------------------------------------------------------------------------

/// A `Name` together with the source tokens it was parsed from.  Emission
/// uses the tokens so literals, paths and macro invocations keep their spans.
#[derive(Debug, Clone)]
pub struct NameValue {
    pub value: Name,
    pub tokens: TokenStream,
}

impl NameValue {
    pub fn as_lit(&self) -> Option<&str> {
        self.value.as_lit()
    }

    pub fn display(&self) -> String {
        self.value.display()
    }
}

/// A variant name together with its source tokens.
#[derive(Debug, Clone)]
pub struct VariantNameValue {
    pub value: VariantName,
    pub tokens: TokenStream,
}

impl VariantNameValue {
    pub fn display(&self) -> String {
        self.value.display()
    }
}

/// The arguments of `#[deser::open_enum(...)]`.
#[derive(Debug, Clone)]
pub struct OpenEnumArgs {
    pub rename: Option<NameValue>,
    pub tag: Option<NameValue>,
    pub tag_aliases: Vec<NameValue>,
    pub content: Option<NameValue>,
    pub content_aliases: Vec<NameValue>,
    pub rename_all: Option<RenameAll>,
    pub alias_all: Vec<RenameAll>,
    pub deny_unknown_fields: bool,
    pub untagged: bool,
    /// The tokens after `crate =`, validated as a path.
    pub crate_path: Option<TokenStream>,
}

/// The arguments of `#[deser::variant(...)]`.
#[derive(Debug, Clone)]
pub struct VariantArgs {
    pub rename: Option<VariantNameValue>,
    pub aliases: Vec<VariantNameValue>,
    /// The tokens after `crate =`, validated as a path.
    pub crate_path: Option<TokenStream>,
}

fn value_tokens(item: &MetaItem) -> Result<TokenStream, SpanError> {
    item.value()
        .cloned()
        .ok_or_else(|| SpanError::new(item.name.span(), "expected a value"))
}

fn set_once<T>(slot: &mut Option<T>, value: T, span: Span) -> Result<(), SpanError> {
    if slot.is_some() {
        return Err(SpanError::new(span, "duplicate attribute"));
    }
    *slot = Some(value);
    Ok(())
}

fn set_flag(slot: &mut bool, item: &MetaItem) -> Result<(), SpanError> {
    if !matches!(item.kind, MetaKind::Flag) {
        return Err(SpanError::new(
            item.name.span(),
            "flag does not take a value",
        ));
    }
    if *slot {
        return Err(SpanError::new(item.name.span(), "duplicate flag"));
    }
    *slot = true;
    Ok(())
}

fn parse_name(tokens: TokenStream) -> Result<NameValue, SpanError> {
    let expr = expr::parse_expr(tokens.clone()).map_err(to_error)?;
    let value = match &expr {
        Expr::Lit(Lit::Str(s)) => Name::Lit(s.clone()),
        Expr::Path(_) | Expr::Macro { .. } => {
            deser_attrs::reject_self(&tokens).map_err(to_error)?;
            Name::Expr(expr.clone())
        }
        other => {
            return Err(SpanError::new(
                other.span(),
                "expected a string, a path or a macro invocation",
            ));
        }
    };
    Ok(NameValue { value, tokens })
}

fn parse_style(tokens: TokenStream) -> Result<RenameAll, SpanError> {
    let expr = expr::parse_expr(tokens).map_err(to_error)?;
    match &expr {
        Expr::Lit(Lit::Str(s)) => RenameAll::from_str(s)
            .ok_or_else(|| SpanError::new(expr.span(), "unknown rename_all style")),
        _ => Err(SpanError::new(expr.span(), "unknown rename_all style")),
    }
}

fn parse_crate_path(tokens: TokenStream) -> Result<TokenStream, SpanError> {
    let all = token_vec(tokens.clone());
    let mut input: Input<'_> = &all;
    ty::path_type(&mut input).map_err(to_error)?;
    if !input.is_empty() {
        return Err(SpanError::at(&input, "end of path"));
    }
    Ok(tokens)
}

fn parse_variant_name(tokens: TokenStream) -> Result<VariantNameValue, SpanError> {
    let value = deser_attrs::parse_variant_name(&tokens).map_err(to_error)?;
    Ok(VariantNameValue { value, tokens })
}

/// Parse the arguments of `#[deser::open_enum]`.
pub fn parse_open_enum_args(args: TokenStream) -> Result<OpenEnumArgs, SpanError> {
    let mut rv = OpenEnumArgs {
        rename: None,
        tag: None,
        tag_aliases: Vec::new(),
        content: None,
        content_aliases: Vec::new(),
        rename_all: None,
        alias_all: Vec::new(),
        deny_unknown_fields: false,
        untagged: false,
        crate_path: None,
    };
    for item in deser_meta(args).map_err(to_error)? {
        let name = item.name.to_string();
        let span = item.name.span();
        match name.as_str() {
            "rename" => {
                let value = parse_name(value_tokens(&item)?)?;
                set_once(&mut rv.rename, value, span)?;
            }
            "tag" => {
                let value = parse_name(value_tokens(&item)?)?;
                set_once(&mut rv.tag, value, span)?;
            }
            "tag_alias" => rv.tag_aliases.push(parse_name(value_tokens(&item)?)?),
            "content" => {
                let value = parse_name(value_tokens(&item)?)?;
                set_once(&mut rv.content, value, span)?;
            }
            "content_alias" => rv.content_aliases.push(parse_name(value_tokens(&item)?)?),
            "rename_all" => {
                let value = parse_style(value_tokens(&item)?)?;
                set_once(&mut rv.rename_all, value, span)?;
            }
            "alias_all" => rv.alias_all.push(parse_style(value_tokens(&item)?)?),
            "deny_unknown_fields" => set_flag(&mut rv.deny_unknown_fields, &item)?,
            "untagged" => set_flag(&mut rv.untagged, &item)?,
            "crate" => {
                let value = parse_crate_path(value_tokens(&item)?)?;
                set_once(&mut rv.crate_path, value, span)?;
            }
            _ => return Err(SpanError::new(span, "unsupported open enum attribute")),
        }
    }

    if rv.untagged && rv.tag.is_some() {
        return Err(SpanError::new(
            Span::call_site(),
            "untagged cannot be combined with tag",
        ));
    }
    if rv.tag.is_none() {
        if !rv.tag_aliases.is_empty() {
            return Err(SpanError::new(Span::call_site(), "tag_alias requires tag"));
        }
        if !rv.content_aliases.is_empty() {
            return Err(SpanError::new(
                Span::call_site(),
                "content_alias requires tag",
            ));
        }
        if rv.content.is_some() {
            return Err(SpanError::new(Span::call_site(), "content requires tag"));
        }
    }
    if rv.content.is_none() && !rv.content_aliases.is_empty() {
        return Err(SpanError::new(
            Span::call_site(),
            "content_alias requires content",
        ));
    }
    if rv.deny_unknown_fields && rv.content.is_none() {
        return Err(SpanError::new(
            Span::call_site(),
            "deny_unknown_fields only has an effect on adjacently tagged open enums",
        ));
    }
    // Like the derive, a string key cannot be given twice.
    let mut keys: Vec<&str> = Vec::new();
    for name in rv
        .tag
        .iter()
        .chain(&rv.tag_aliases)
        .chain(&rv.content)
        .chain(&rv.content_aliases)
    {
        if let Some(lit) = name.as_lit() {
            if keys.contains(&lit) {
                return Err(SpanError::new(
                    Span::call_site(),
                    "key is used more than once as tag or content key",
                ));
            }
            keys.push(lit);
        }
    }
    Ok(rv)
}

/// Parse the arguments of `#[deser::variant]`.
pub fn parse_variant_args(args: TokenStream) -> Result<VariantArgs, SpanError> {
    let mut rv = VariantArgs {
        rename: None,
        aliases: Vec::new(),
        crate_path: None,
    };
    for item in deser_meta(args).map_err(to_error)? {
        let name = item.name.to_string();
        let span = item.name.span();
        match name.as_str() {
            "rename" => {
                let value = parse_variant_name(value_tokens(&item)?)?;
                set_once(&mut rv.rename, value, span)?;
            }
            "alias" => rv.aliases.push(parse_variant_name(value_tokens(&item)?)?),
            "crate" => {
                let value = parse_crate_path(value_tokens(&item)?)?;
                set_once(&mut rv.crate_path, value, span)?;
            }
            _ => return Err(SpanError::new(span, "unsupported variant attribute")),
        }
    }
    Ok(rv)
}

// ---------------------------------------------------------------------------
// Item shapes and raw-token surgery
// ---------------------------------------------------------------------------

struct ItemParts<'a> {
    body_index: usize,
    body: &'a Group,
}

/// Find the last brace group of an item — its body.  Generic defaults and
/// where clauses never contain a brace group in the forms we accept, and the
/// body is always the final token of a trait or impl.
fn brace_body_index(tokens: &[TokenTree]) -> Option<usize> {
    tokens
        .iter()
        .rposition(|tt| matches!(tt, TokenTree::Group(g) if g.delimiter() == Delimiter::Brace))
}

/// Find the brace body of an item and keep its head untouched.
fn split_body(tokens: &[TokenTree]) -> Result<ItemParts<'_>, SpanError> {
    let body_index = brace_body_index(tokens)
        .ok_or_else(|| SpanError::new(Span::call_site(), "expected a brace body"))?;
    let body = match &tokens[body_index] {
        TokenTree::Group(group) => group,
        _ => unreachable!(),
    };
    if body_index + 1 != tokens.len() {
        return Err(err_at(&tokens[body_index + 1..], "end of trait or impl"));
    }
    Ok(ItemParts { body_index, body })
}

/// The tokens before the body (or all of them when there is no body, so a
/// wrong item kind gets the more useful "expected a trait/impl" diagnostic).
fn head_tokens<'a>(tokens: &'a [TokenTree]) -> &'a [TokenTree] {
    match brace_body_index(tokens) {
        Some(index) => &tokens[..index],
        None => tokens,
    }
}

fn find_keyword(tokens: &[TokenTree], keyword: &str) -> Option<usize> {
    tokens
        .iter()
        .position(|tt| matches!(tt, TokenTree::Ident(i) if i == keyword))
}

fn at_punct(tokens: &[TokenTree], index: usize, c: char) -> bool {
    matches!(tokens.get(index), Some(TokenTree::Punct(p)) if p.as_char() == c)
}

fn at_single_colon(tokens: &[TokenTree], index: usize) -> bool {
    at_punct(tokens, index, ':') && !at_punct(tokens, index + 1, ':')
}

struct TraitHead<'a> {
    ident: &'a Ident,
    supertraits: Vec<Type>,
}

fn parse_trait_head(head: &[TokenTree]) -> Result<TraitHead<'_>, SpanError> {
    let kw = find_keyword(head, "trait")
        .ok_or_else(|| SpanError::new(Span::call_site(), "expected a trait"))?;
    let ident = match head.get(kw + 1) {
        Some(TokenTree::Ident(i)) => i,
        _ => return Err(err_at(&head[kw + 1..], "trait name")),
    };
    let mut index = kw + 2;
    if at_punct(head, index, '<') {
        return Err(err_at(
            &head[index..],
            "open enums cannot have generic parameters",
        ));
    }
    if find_keyword(&head[index..], "where").is_some() {
        return Err(err_at(
            &head[index..],
            "open enums cannot have generic parameters",
        ));
    }
    let mut supertraits = Vec::new();
    if at_single_colon(head, index) {
        index += 1;
        let end = find_keyword(&head[index..], "where")
            .map(|offset| index + offset)
            .unwrap_or(head.len());
        let sub = &head[index..end];
        let mut input: Input<'_> = sub;
        supertraits = ty::bounds(&mut input).map_err(to_error)?;
        if !input.is_empty() {
            return Err(SpanError::at(&input, "end of supertraits"));
        }
    }
    Ok(TraitHead { ident, supertraits })
}

fn bound_ident(ty: &Type) -> Option<&Ident> {
    match ty {
        Type::Path(path) => path.segments.last().map(|segment| &segment.ident),
        Type::Paren(inner) => bound_ident(inner),
        _ => None,
    }
}

struct ImplHead {
    trait_ty: Type,
    self_ty: Type,
}

fn parse_impl_head(head: &[TokenTree]) -> Result<ImplHead, SpanError> {
    let kw = find_keyword(head, "impl")
        .ok_or_else(|| SpanError::new(Span::call_site(), "expected an impl"))?;
    let index = kw + 1;
    if at_punct(head, index, '<') {
        return Err(err_at(
            &head[index..],
            "generic implementations cannot be variants",
        ));
    }
    if at_punct(head, index, '!') {
        return Err(err_at(
            &head[index..],
            "negative implementations cannot be variants",
        ));
    }
    let for_pos = find_keyword(&head[index..], "for")
        .map(|offset| index + offset)
        .ok_or_else(|| SpanError::new(Span::call_site(), "expected `impl Trait for Type`"))?;
    let trait_tokens = &head[index..for_pos];
    let after = &head[for_pos + 1..];
    if find_keyword(after, "where").is_some() {
        return Err(err_at(after, "generic implementations cannot be variants"));
    }
    let mut trait_input: Input<'_> = trait_tokens;
    let trait_ty = ty::ty(&mut trait_input).map_err(to_error)?;
    if !trait_input.is_empty() {
        return Err(SpanError::at(&trait_input, "end of trait path"));
    }
    match &trait_ty {
        Type::Path(path) => {
            if path
                .segments
                .last()
                .is_some_and(|segment| !segment.args.is_empty())
            {
                return Err(SpanError::new(
                    Span::call_site(),
                    "open enums cannot have generic parameters",
                ));
            }
        }
        _ => {
            return Err(SpanError::new(Span::call_site(), "expected a trait path"));
        }
    }
    let mut self_input: Input<'_> = after;
    let self_ty = ty::ty(&mut self_input).map_err(to_error)?;
    if !self_input.is_empty() {
        return Err(SpanError::at(&self_input, "end of self type"));
    }
    Ok(ImplHead { trait_ty, self_ty })
}

fn type_ident(ty: &Type) -> Option<(String, Span)> {
    match ty {
        Type::Path(path) => {
            let segment = path.segments.last()?;
            segment.args.is_empty().then(|| {
                (
                    deser_attrs::ident_name(&segment.ident),
                    segment.ident.span(),
                )
            })
        }
        Type::Paren(inner) => type_ident(inner),
        Type::Opaque(tokens) => {
            let all = token_vec(tokens.clone());
            let mut input: Input<'_> = &all;
            let inner = ty::ty(&mut input).ok()?;
            input
                .is_empty()
                .then(|| ())
                .and_then(|_| type_ident(&inner))
        }
        _ => None,
    }
}

fn colon_pair(span: Span) -> TokenStream {
    let mut first = Punct::new(':', Spacing::Joint);
    first.set_span(span);
    let mut second = Punct::new(':', Spacing::Alone);
    second.set_span(span);
    [TokenTree::Punct(first), TokenTree::Punct(second)]
        .into_iter()
        .collect()
}

/// Render the small type shapes accepted above, keeping the original idents.
fn type_tokens(ty: &Type) -> TokenStream {
    match ty {
        Type::Path(path) => {
            let mut out = TokenStream::new();
            if path.leading_colon {
                out.extend(colon_pair(
                    path.segments
                        .first()
                        .map(|segment| segment.ident.span())
                        .unwrap_or_else(Span::call_site),
                ));
            }
            for (index, segment) in path.segments.iter().enumerate() {
                if index > 0 {
                    out.extend(colon_pair(segment.ident.span()));
                }
                out.extend(std::iter::once(TokenTree::Ident(segment.ident.clone())));
                if !segment.args.is_empty() {
                    let args = segment.args.iter().map(type_tokens);
                    out.extend(quote! { < #(#args),* > });
                }
            }
            out
        }
        Type::Paren(inner) => {
            let inner = type_tokens(inner);
            quote! { (#inner) }
        }
        Type::Opaque(tokens) => tokens.clone(),
        _ => TokenStream::new(),
    }
}

fn inject_method(tokens: TokenStream, body_index: usize, method: TokenStream) -> TokenStream {
    let mut all: Vec<TokenTree> = tokens.into_iter().collect();
    let old = match &all[body_index] {
        TokenTree::Group(group) => group.clone(),
        _ => unreachable!("split_body found a brace group"),
    };
    let mut inner: Vec<TokenTree> = old.stream().into_iter().collect();
    inner.extend(method);
    let mut body = Group::new(Delimiter::Brace, inner.into_iter().collect());
    body.set_span(old.span());
    all[body_index] = TokenTree::Group(body);
    all.into_iter().collect()
}

fn has_hidden_method(body: &Group) -> bool {
    let tokens: Vec<TokenTree> = body.stream().into_iter().collect();
    tokens.iter().enumerate().any(|(index, tt)| {
        matches!(tt, TokenTree::Ident(i) if i == "fn")
            && matches!(tokens.get(index + 1), Some(TokenTree::Ident(i)) if i == METHOD)
    })
}

// ---------------------------------------------------------------------------
// Emission
// ---------------------------------------------------------------------------

fn deser_path(crate_path: Option<&TokenStream>) -> TokenStream {
    match crate_path {
        Some(path) => path.clone(),
        None => quote! { ::deser },
    }
}

fn enum_key(deser: &TokenStream, name: &NameValue, aliases: &[NameValue]) -> TokenStream {
    let name = &name.tokens;
    let aliases = aliases.iter().map(|alias| &alias.tokens);
    quote! {
        #deser::__derive::EnumKey {
            name: #name,
            aliases: &[#(#aliases),*],
        }
    }
}

fn string_lit(value: &str, span: Span) -> TokenStream {
    let mut literal = Literal::string(value);
    literal.set_span(span);
    std::iter::once(TokenTree::Literal(literal)).collect()
}

/// Styles paired with the slot expected by `VariantEntry::styled` in
/// deser-core. Keeping the index beside the style makes the two impossible to
/// reorder independently.
const STYLES: [(RenameAll, usize); 8] = [
    (RenameAll::PascalCase, 0),
    (RenameAll::LowerCase, 1),
    (RenameAll::UpperCase, 2),
    (RenameAll::CamelCase, 3),
    (RenameAll::SnakeCase, 4),
    (RenameAll::ScreamingSnakeCase, 5),
    (RenameAll::KebabCase, 6),
    (RenameAll::ScreamingKebabCase, 7),
];

fn style_index(style: RenameAll) -> usize {
    STYLES
        .iter()
        .find(|(candidate, _)| *candidate == style)
        .map(|(_, index)| *index)
        .expect("rename_all style is in STYLES")
}

fn tag(deser: &TokenStream, name: &VariantNameValue) -> TokenStream {
    let tokens = &name.tokens;
    match &name.value {
        VariantName::Str(_) | VariantName::Expr(_) => {
            quote! { #deser::__derive::Tag::Str(#tokens) }
        }
        VariantName::U64(_) => quote! { #deser::__derive::Tag::U64(#tokens) },
        VariantName::I64(_) => quote! { #deser::__derive::Tag::I64(#tokens) },
        VariantName::Bool(_) => quote! { #deser::__derive::Tag::Bool(#tokens) },
    }
}

/// Expand `#[deser::open_enum]` on a trait.
pub fn expand_open_enum(args: TokenStream, input: TokenStream) -> Result<TokenStream, SpanError> {
    let args = parse_open_enum_args(args)?;
    let tokens = token_vec(input);
    let head = parse_trait_head(head_tokens(&tokens))?;
    let parts = split_body(&tokens)?;
    let body_index = parts.body_index;

    for bound in ["Send", "Sync"] {
        if !head
            .supertraits
            .iter()
            .any(|ty| bound_ident(ty).is_some_and(|ident| ident == bound))
        {
            return Err(SpanError::new(
                head.ident.span(),
                "open enums need Send and Sync as supertraits",
            ));
        }
    }

    let deser = deser_path(args.crate_path.as_ref());
    let ident = head.ident.clone();
    let method = Ident::new(METHOD, Span::call_site());
    let trait_item = inject_method(
        tokens.into_iter().collect(),
        body_index,
        quote! {
            #[doc(hidden)]
            fn #method(&self) -> #deser::__derive::VariantValue<'_>;
        },
    );

    let name = match &args.rename {
        Some(name) => name.clone(),
        None => NameValue {
            tokens: string_lit(&deser_attrs::ident_name(&ident), ident.span()),
            value: Name::Lit(SharedStr::Owned(deser_attrs::ident_name(&ident))),
        },
    };
    let name_tokens = &name.tokens;
    let repr = match (&args.tag, &args.content) {
        (None, _) if args.untagged => quote! { #deser::__derive::OpenRepr::Untagged },
        (None, _) => quote! { #deser::__derive::OpenRepr::External },
        (Some(tag), None) => {
            let tag = enum_key(&deser, tag, &args.tag_aliases);
            quote! { #deser::__derive::OpenRepr::Internal { tag: #tag } }
        }
        (Some(tag), Some(content)) => {
            let tag = enum_key(&deser, tag, &args.tag_aliases);
            let content = enum_key(&deser, content, &args.content_aliases);
            let deny = args.deny_unknown_fields;
            quote! {
                #deser::__derive::OpenRepr::Adjacent {
                    tag: #tag,
                    content: #content,
                    deny_unknown_fields: #deny,
                }
            }
        }
    };
    let rename_all = style_index(args.rename_all.unwrap_or(RenameAll::PascalCase));
    let alias_all = args
        .alias_all
        .iter()
        .copied()
        .map(style_index)
        .collect::<Vec<_>>();
    let object = quote! { dyn #ident };

    Ok(quote! {
        #trait_item

        #[doc(hidden)]
        const _: () = {
            #[automatically_derived]
            impl #deser::OpenEnum for #object {
                const INFO: &'static #deser::__derive::OpenEnumInfo = &#deser::__derive::OpenEnumInfo {
                    name: #name_tokens,
                    repr: #repr,
                    rename_all: #rename_all,
                    alias_all: &[#(#alias_all),*],
                };

                #[inline]
                fn __private_variant(value: &Self) -> #deser::__derive::VariantValue<'_> {
                    value.#method()
                }
            }

            #[automatically_derived]
            impl #deser::Serialize for #object {
                fn serialize<'__a>(
                    __value: &'__a Self,
                    __state: &mut #deser::State,
                ) -> #deser::__derive::Result<#deser::ser::Emit<'__a>> {
                    #deser::__derive::open_enum_serialize::<Self>(__value, __state)
                }

                fn describe(__value: &Self, __d: &mut dyn #deser::ser::Describe) {
                    #deser::__derive::open_enum_describe::<Self>(__value, __d)
                }

                fn container_shape(_: &Self) -> #deser::ContainerShape {
                    #deser::__derive::open_enum_container_shape::<Self>()
                }
            }

            #[automatically_derived]
            impl<'de> #deser::Deserialize<'de> for #deser::__derive::Box<#object> {
                fn deserialize_into<'__out>(
                    __slot: &'__out mut #deser::__derive::Option<Self>,
                    __state: &mut #deser::State,
                ) -> #deser::de::SinkHandle<'__out, 'de> {
                    #deser::__derive::open_enum_deserialize_box::<#object>(__slot, __state)
                }

                fn expecting() -> #deser::__derive::StrCow<'static> {
                    #deser::__derive::StrCow::Borrowed(#name_tokens)
                }
            }

            #[automatically_derived]
            impl<'de> #deser::__derive::DeserializeArc<'de, #object> for #object {
                fn __private_arc_into<'__out>(
                    __slot: &'__out mut #deser::__derive::Option<#deser::__derive::Arc<Self>>,
                    __state: &mut #deser::State,
                ) -> #deser::de::SinkHandle<'__out, 'de> {
                    #deser::__derive::open_enum_deserialize_arc::<Self>(__slot, __state)
                }

                fn __private_arc_expecting() -> #deser::__derive::StrCow<'static> {
                    #deser::__derive::StrCow::Borrowed(#name_tokens)
                }
            }
        };
    })
}

/// Expand `#[deser::variant]` on an implementation of an open enum.
pub fn expand_variant(args: TokenStream, input: TokenStream) -> Result<TokenStream, SpanError> {
    let args = parse_variant_args(args)?;
    let tokens = token_vec(input);
    let head = parse_impl_head(head_tokens(&tokens))?;
    let parts = split_body(&tokens)?;
    if has_hidden_method(parts.body) {
        return Err(SpanError::new(
            Span::call_site(),
            "this method is implemented by #[deser::variant]",
        ));
    }
    let body_index = parts.body_index;

    let deser = deser_path(args.crate_path.as_ref());
    let self_ty_tokens = type_tokens(&head.self_ty);
    let ident_span = head.self_ty.span();
    let ident = match type_ident(&head.self_ty) {
        Some((ident, span)) => {
            // Diagnostics about the type point at it (it is the supertrait of
            // `OpenVariant`).
            let _ = ident_span;
            (ident, span)
        }
        None if args.rename.is_some() => (String::new(), ident_span),
        None => {
            return Err(SpanError::new(
                ident_span,
                "the variant needs a name as the type has generic arguments or is not a path",
            ));
        }
    };
    let styled = STYLES
        .iter()
        .map(|(style, _)| string_lit(&style.apply_to_variant(&ident.0), ident.1))
        .collect::<Vec<_>>();
    let rename = match &args.rename {
        Some(name) => {
            let tag = tag(&deser, name);
            quote! { #deser::__derive::Some(#tag) }
        }
        None => quote! { #deser::__derive::None },
    };
    let aliases = args
        .aliases
        .iter()
        .map(|name| tag(&deser, name))
        .collect::<Vec<_>>();

    let trait_tokens = type_tokens(&head.trait_ty);
    let object = quote! { dyn #trait_tokens };
    let method = Ident::new(METHOD, Span::call_site());
    let variant = quote_spanned! { ident.1=>
        #deser::__derive::VariantValue::new(
            <Self as #deser::OpenVariant<#object>>::ENTRY,
            self,
        )
    };
    let impl_item = inject_method(
        tokens.into_iter().collect(),
        body_index,
        quote! {
            #[doc(hidden)]
            #[inline]
            fn #method(&self) -> #deser::__derive::VariantValue<'_> {
                #variant
            }
        },
    );

    Ok(quote! {
        #impl_item

        #[automatically_derived]
        impl #deser::OpenVariant<#object> for #self_ty_tokens {
            const ENTRY: &'static #deser::__derive::VariantEntry = &#deser::__derive::VariantEntry {
                styled: &[#(#styled),*],
                rename: #rename,
                aliases: &[#(#aliases),*],
            };

            #[inline]
            fn __private_into_box(self) -> #deser::__derive::Box<#object> {
                #deser::__derive::Box::new(self)
            }
        }
    })
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_err(result: Result<impl std::fmt::Debug, SpanError>) -> String {
        match result {
            Ok(_) => panic!("expected an error"),
            Err(err) => err.expected.to_string(),
        }
    }

    #[test]
    fn parses_trait_arg_surface() {
        let args = parse_open_enum_args(
            r#"rename = "Kind", tag = "kind", tag_alias = "type", tag_alias = TAG,
                content = "data", content_alias = "body", rename_all = "snake_case",
                alias_all = "camelCase", alias_all = "SCREAMING-KEBAB-CASE",
                deny_unknown_fields, crate = my::deser"#
                .parse()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(args.rename.unwrap().as_lit(), Some("Kind"));
        assert_eq!(args.tag.unwrap().as_lit(), Some("kind"));
        assert_eq!(args.tag_aliases.len(), 2);
        assert_eq!(args.tag_aliases[0].as_lit(), Some("type"));
        assert!(args.tag_aliases[1].value.as_lit().is_none());
        assert_eq!(args.content.unwrap().as_lit(), Some("data"));
        assert_eq!(args.content_aliases.len(), 1);
        assert_eq!(args.rename_all, Some(RenameAll::SnakeCase));
        assert_eq!(
            args.alias_all,
            vec![RenameAll::CamelCase, RenameAll::ScreamingKebabCase]
        );
        assert!(args.deny_unknown_fields);
        assert!(!args.untagged);
        assert_eq!(args.crate_path.unwrap().to_string(), "my :: deser");
    }

    #[test]
    fn parses_flags_and_expressions() {
        let args = parse_open_enum_args(
            "untagged, rename = NAME, rename_all = \"PascalCase\""
                .parse()
                .unwrap(),
        )
        .unwrap();
        assert!(args.untagged);
        assert!(args.rename.unwrap().tokens.to_string() == "NAME");
        let variant = parse_variant_args(
            "rename = 3, alias = -4, alias = true, alias = \"other\", alias = CONST"
                .parse()
                .unwrap(),
        )
        .unwrap();
        assert!(matches!(variant.rename.unwrap().value, VariantName::U64(3)));
        assert_eq!(variant.aliases.len(), 4);
        assert!(matches!(variant.aliases[0].value, VariantName::I64(-4)));
        assert!(matches!(variant.aliases[1].value, VariantName::Bool(true)));
    }

    #[test]
    fn rejects_bad_args() {
        assert_eq!(
            parse_err(parse_open_enum_args(
                "tag = \"t\", untagged".parse().unwrap()
            )),
            "untagged cannot be combined with tag"
        );
        assert_eq!(
            parse_err(parse_open_enum_args("tag_alias = \"t\"".parse().unwrap())),
            "tag_alias requires tag"
        );
        assert_eq!(
            parse_err(parse_open_enum_args(
                "tag = \"t\", content_alias = \"b\"".parse().unwrap()
            )),
            "content_alias requires content"
        );
        assert_eq!(
            parse_err(parse_open_enum_args(
                "tag = \"x\", tag_alias = \"x\"".parse().unwrap()
            )),
            "key is used more than once as tag or content key"
        );
        assert_eq!(
            parse_err(parse_open_enum_args(
                "rename_all = \"nope\"".parse().unwrap()
            )),
            "unknown rename_all style"
        );
        assert_eq!(
            parse_err(parse_open_enum_args(
                "rename = \"a\", rename = \"b\"".parse().unwrap()
            )),
            "duplicate attribute"
        );
        assert_eq!(
            parse_err(parse_open_enum_args("untagged = true".parse().unwrap())),
            "flag does not take a value"
        );
        assert_eq!(
            parse_err(parse_open_enum_args("nope".parse().unwrap())),
            "unsupported open enum attribute"
        );
        assert_eq!(
            parse_err(parse_variant_args(
                "rename = 1, rename = 2".parse().unwrap()
            )),
            "duplicate attribute"
        );
        assert_eq!(
            parse_err(parse_variant_args("nope".parse().unwrap())),
            "unsupported variant attribute"
        );
    }

    #[test]
    fn styles_match_variant_entry_order() {
        assert_eq!(
            STYLES.iter().map(|(_, index)| *index).collect::<Vec<_>>(),
            (0..8).collect::<Vec<_>>()
        );
        assert_eq!(
            RenameAll::PascalCase.apply_to_variant("HttpRequest"),
            "HttpRequest"
        );
        assert_eq!(
            RenameAll::SnakeCase.apply_to_variant("HttpRequest"),
            "http_request"
        );
    }

    #[test]
    fn trait_tokens_have_all_impls() {
        let out = expand_open_enum(
            "tag = \"kind\", content = \"data\"".parse().unwrap(),
            "pub trait Shape: Debug + Send + Sync { fn area(&self) -> u32; }"
                .parse()
                .unwrap(),
        )
        .unwrap()
        .to_string();
        assert!(out.contains("__deser_variant"));
        assert!(out.contains("OpenEnumInfo"));
        assert!(out.contains("OpenRepr :: Adjacent"));
        assert!(out.contains("deny_unknown_fields : false"));
        assert!(out.contains("impl :: deser :: Serialize for dyn Shape"));
        assert!(out.contains("impl < 'de > :: deser :: Deserialize < 'de > for :: deser :: __derive :: Box < dyn Shape >"));
        assert!(out.contains("DeserializeArc < 'de , dyn Shape >"));
        assert!(out.contains("rename_all : 0"));
        assert!(!out.contains("syn::"));
    }

    #[test]
    fn variant_tokens_have_entry_and_hidden_method() {
        let out = expand_variant(
            "rename = \"circle\", alias = 2, crate = my::deser"
                .parse()
                .unwrap(),
            "impl Shape for Circle { fn area(&self) -> u32 { 0 } }"
                .parse()
                .unwrap(),
        )
        .unwrap()
        .to_string();
        assert!(out.contains("fn __deser_variant"));
        assert!(out.contains("VariantValue :: new"));
        assert!(out.contains("OpenVariant < dyn Shape > for Circle"));
        assert!(out.contains("VariantEntry"));
        assert!(out.contains("my :: deser :: __derive :: Tag :: Str (\"circle\")"));
        assert!(out.contains("my :: deser :: __derive :: Tag :: U64 (2)"));
        assert!(out.contains("styled : & [\"Circle\" , \"circle\" , \"CIRCLE\""));
        assert!(out.contains("Box :: new (self)"));
    }

    #[test]
    fn rejects_wrong_item_shapes() {
        let err = parse_err(expand_open_enum(
            TokenStream::new(),
            "struct S;".parse().unwrap(),
        ));
        assert_eq!(err, "expected a trait");
        let err = parse_err(expand_open_enum(
            TokenStream::new(),
            "trait S<T>: Send + Sync {}".parse().unwrap(),
        ));
        assert_eq!(err, "open enums cannot have generic parameters");
        let err = parse_err(expand_open_enum(
            TokenStream::new(),
            "trait S: Send {}".parse().unwrap(),
        ));
        assert_eq!(err, "open enums need Send and Sync as supertraits");
        let err = parse_err(expand_variant(
            TokenStream::new(),
            "struct S;".parse().unwrap(),
        ));
        assert_eq!(err, "expected an impl");
        let err = parse_err(expand_variant(
            TokenStream::new(),
            "impl !Shape for S {}".parse().unwrap(),
        ));
        assert_eq!(err, "negative implementations cannot be variants");
        let err = parse_err(expand_variant(
            TokenStream::new(),
            "impl Shape for Vec<u8> {}".parse().unwrap(),
        ));
        assert_eq!(
            err,
            "the variant needs a name as the type has generic arguments or is not a path"
        );
        let err = parse_err(expand_variant(
            TokenStream::new(),
            "impl Shape for S { fn __deser_variant(&self) {} }"
                .parse()
                .unwrap(),
        ));
        assert_eq!(err, "this method is implemented by #[deser::variant]");
    }
}
