//! ValueEnum derive built on winnow-syn (sufficiency spike).
//!
//! The runtime is the real winnow-args crate; only this derive is replaced.

mod args;
mod common;
mod occurrence;
mod subcommand;

use proc_macro::TokenStream;
use proc_macro2::{Literal, Span, TokenStream as TokenStream2};
use quote::{quote, quote_spanned};
use winnow_syn::attrs::{Attribute, MetaItem};
use winnow_syn::derive::{Data, DeriveInput, Fields, Variant};
use winnow_syn::emit::{apply_variant_style, type_tokens, where_predicate_tokens};
use winnow_syn::generics::{GenericParam, Generics};
use winnow_syn::{SpanError, TokenTree};

const HELPERS: &[&str] = &["arg", "winnow_args"];

#[proc_macro_derive(ValueEnum, attributes(arg, winnow_args))]
pub fn value_enum(input: TokenStream) -> TokenStream {
    let tokens: TokenStream2 = input.into();
    match winnow_syn::derive::derive_input_with_helpers(tokens, HELPERS) {
        Ok(input) => match expand(&input) {
            Ok(tokens) => tokens.into(),
            Err(err) => compile_error(err.span, err.message()).into(),
        },
        Err(mode) => {
            let err = match mode.into_inner() {
                Ok(err) => err,
                Err(_) => SpanError::new(Span::call_site(), "incomplete derive input"),
            };
            compile_error(err.span, err.message()).into()
        }
    }
}

fn compile_error(span: Span, message: &str) -> TokenStream2 {
    quote_spanned! {span=> compile_error! { #message } }
}

fn ours(attr: &Attribute) -> bool {
    attr.path == "arg" || attr.path == "winnow_args" || attr.path.ends_with("::winnow_args")
}

fn item_name(item: &MetaItem) -> String {
    item.name.to_string()
}

fn text(prose: &str) -> TokenStream2 {
    if prose.is_empty() {
        quote!("")
    } else {
        quote!(::winnow_args::__text!(#prose))
    }
}

/// First paragraph of the doc comments on an item.
fn about(attrs: &[Attribute]) -> String {
    let mut out = String::new();
    for attr in attrs.iter().filter(|a| a.path == "doc") {
        for item in &attr.meta {
            if let Some(value) = item.value.as_ref().and_then(|v| {
                let mut iter = v.clone().into_iter();
                match iter.next()? {
                    TokenTree::Literal(lit) => {
                        let s = lit.to_string();
                        Some(s.strip_prefix('"')?.strip_suffix('"')?.to_string())
                    }
                    _ => None,
                }
            }) {
                if out.is_empty() && value.trim().is_empty() {
                    continue;
                }
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(value.trim());
            }
        }
    }
    out.split("\n\n").next().unwrap_or("").to_string()
}

#[derive(Clone, Copy)]
enum Case {
    Kebab,
    Lower,
    Upper,
    Snake,
    Verbatim,
}

impl Case {
    fn apply(self, name: &str) -> String {
        let ident = name.strip_prefix("r#").unwrap_or(name);
        match self {
            Case::Kebab => apply_variant_style(Some("kebab-case"), ident),
            Case::Lower => ident.to_ascii_lowercase(),
            Case::Upper => ident.to_ascii_uppercase(),
            Case::Snake => apply_variant_style(Some("snake_case"), ident),
            Case::Verbatim => ident.to_string(),
        }
    }
}

fn container(input: &DeriveInput) -> Result<(Case, bool, String), SpanError> {
    let mut case = Case::Kebab;
    let mut ignore_case = false;
    let mut spec_name = None;
    for attr in input.attrs.iter().filter(|a| ours(a)) {
        for item in &attr.meta {
            match item_name(item).as_str() {
                "ignore_case" => ignore_case = true,
                "rename_all" => {
                    let value = item
                        .value
                        .as_ref()
                        .and_then(|v| common::literal_string(v));
                    case = match value.as_ref().map(|(s, _)| s.as_str()) {
                        Some("kebab-case") => Case::Kebab,
                        Some("lowercase") => Case::Lower,
                        Some("UPPERCASE") => Case::Upper,
                        Some("snake_case") => Case::Snake,
                        Some("verbatim") => Case::Verbatim,
                        Some(_) => {
                            return Err(SpanError::new(
                                value.map(|(_, span)| span).unwrap_or(item.name.span()),
                                "expected \"kebab-case\", \"lowercase\", \"UPPERCASE\", \"snake_case\" or \"verbatim\"",
                            ));
                        }
                        None => return Err(SpanError::new(item.name.span(), "expected a string")),
                    };
                }
                "spec" => {
                    spec_name = item.value.as_ref().and_then(|v| {
                        let mut iter = v.clone().into_iter();
                        match iter.next()? {
                            TokenTree::Literal(lit) => {
                                let s = lit.to_string();
                                Some(s.strip_prefix('"')?.strip_suffix('"')?.to_string())
                            }
                            _ => None,
                        }
                    });
                }
                "skip_spec" => {}
                other => {
                    return Err(SpanError::new(
                        item.name.span(),
                        match other {
                            "verbatim_doc_comment" => "unexpected verbatim_doc_comment",
                            _ => "expected `rename_all`, `ignore_case` or `spec`",
                        },
                    ));
                }
            }
        }
    }
    Ok((case, ignore_case, spec_name.unwrap_or_else(|| input.ident.to_string())))
}

struct VariantInfo {
    span: Span,
    ident: winnow_syn::Ident,
    names: Vec<String>,
    hidden: Vec<String>,
    hide: bool,
    doc: String,
    help: Option<TokenStream2>,
}

fn variant_info(variant: &Variant, case: Case, ident: &winnow_syn::Ident) -> Result<VariantInfo, SpanError> {
    if !matches!(variant.fields, Fields::Unit) {
        return Err(SpanError::new(variant.span, "a `ValueEnum` variant holds no data"));
    }
    let mut name = None;
    let mut aliases = Vec::new();
    let mut hidden = Vec::new();
    let mut hide = false;
    let mut help = None;
    for attr in variant.attrs.iter().filter(|a| ours(a)) {
        for item in &attr.meta {
            let value_str = || {
                item.value.as_ref().and_then(|v| {
                    let mut iter = v.clone().into_iter();
                    match iter.next()? {
                        TokenTree::Literal(lit) => {
                            let s = lit.to_string();
                            Some(s.strip_prefix('"')?.strip_suffix('"')?.to_string())
                        }
                        _ => None,
                    }
                })
            };
            match item_name(item).as_str() {
                "name" => name = value_str(),
                "alias" => {
                    if let Some(s) = value_str() {
                        aliases.push(s);
                    } else if let Some(tokens) = item.value.as_ref() {
                        for tt in tokens.clone() {
                            if let TokenTree::Literal(lit) = tt {
                                let s = lit.to_string();
                                if let Some(s) = s.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
                                    aliases.push(s.to_string());
                                }
                            }
                        }
                    }
                }
                "alias_hidden" => {
                    if let Some(tokens) = item.value.as_ref() {
                        for tt in tokens.clone() {
                            if let TokenTree::Literal(lit) = tt {
                                let s = lit.to_string();
                                if let Some(s) = s.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
                                    hidden.push(s.to_string());
                                }
                            }
                        }
                    }
                }
                "hide" => hide = true,
                "help" => {
                    let tokens = item.value.as_ref().ok_or_else(|| {
                        SpanError::new(item.name.span(), "expected a help expression")
                    })?;
                    help = Some(quote!(#tokens));
                }
                "long_help" => {}
                "deprecated" => {
                    return Err(SpanError::new(
                        attr.span,
                        "`deprecated` is for a flag, a positional or a subcommand, not a value",
                    ));
                }
                other => {
                    return Err(SpanError::new(
                        item.name.span(),
                        match other {
                            "rename_all" => "unexpected rename_all on a variant",
                            _ => "unexpected ValueEnum variant attribute",
                        },
                    ));
                }
            }
        }
    }
    let primary = name.unwrap_or_else(|| case.apply(&ident.to_string()));
    let mut names = vec![primary];
    names.extend(aliases);
    Ok(VariantInfo {
        span: variant
            .attrs
            .iter()
            .find(|a| ours(a))
            .map(|a| a.span)
            .unwrap_or(variant.span),
        ident: ident.clone(),
        names,
        hidden,
        hide,
        doc: about(&variant.attrs),
        help,
    })
}

fn byte_patterns<'a>(names: impl IntoIterator<Item = &'a str>) -> TokenStream2 {
    let literals: Vec<_> = names
        .into_iter()
        .map(|n| Literal::byte_string(n.as_bytes()))
        .collect();
    quote!(#(#literals)|*)
}

fn split_for_impl(g: &Generics) -> (TokenStream2, TokenStream2, TokenStream2) {
    let mut decl = Vec::new();
    let mut args = Vec::new();
    for param in &g.params {
        match param {
            GenericParam::Lifetime(l) => {
                let lt = winnow_syn::emit::lifetime_tokens(l);
                decl.push(lt.clone());
                args.push(lt);
            }
            GenericParam::Type { ident, bounds } => {
                let bounds: Vec<_> = bounds.iter().map(type_tokens).collect();
                let name = ident.to_string();
                decl.push(if bounds.is_empty() {
                    quote!(#ident)
                } else {
                    quote!(#ident : #(#bounds)+*)
                });
                args.push(quote!(#ident));
                let _ = name;
            }
            GenericParam::Const { ident, ty } => {
                let ty = type_tokens(ty);
                decl.push(quote!(const #ident : #ty));
                args.push(quote!(#ident));
            }
        }
    }
    let decl = if decl.is_empty() {
        TokenStream2::new()
    } else {
        quote!(< #(#decl),* >)
    };
    let args = if args.is_empty() {
        TokenStream2::new()
    } else {
        quote!(< #(#args),* >)
    };
    let predicates: Vec<_> = g
        .where_clause
        .as_ref()
        .map(|wc| wc.predicates.iter().map(where_predicate_tokens).collect())
        .unwrap_or_default();
    let where_clause = winnow_syn::emit::where_clause_tokens(&predicates);
    (decl, args, where_clause)
}

fn expand(input: &DeriveInput) -> Result<TokenStream2, SpanError> {
    let Data::Enum(data) = &input.data else {
        return Err(SpanError::new(input.span, "`ValueEnum` can only be derived for enums"));
    };
    let (case, ignore_case, filed) = container(input)?;
    let mut variants = Vec::new();
    for variant in data {
        variants.push(variant_info(variant, case, &variant.ident)?);
    }

    let mut visible = Vec::new();
    let mut arms = Vec::new();
    let mut fold_arms: Vec<TokenStream2> = Vec::new();
    let mut folded: Vec<(String, String)> = Vec::new();
    let mut seen: Vec<(String, String)> = Vec::new();
    let mut longest = 0usize;
    let mut name_arms = Vec::new();
    let mut help_of = Vec::new();
    let mut choice_help = Vec::new();
    let enum_name = &input.ident;

    for info in &variants {
        let ident = &info.ident;
        let spellings = &info.names;
        let literal = Literal::string(&spellings[0]);
        let about = info.help.clone().unwrap_or_else(|| text(&info.doc));
        if !info.hide {
            visible.push(literal.clone());
            choice_help.push(
                info.help.clone().or_else(|| (!info.doc.is_empty()).then(|| text(&info.doc))),
            );
        }
        for spelling in spellings.iter().chain(info.hidden.iter()) {
            if let Some((_, other)) = seen.iter().find(|(s, _)| s == spelling) {
                return Err(SpanError::new_owned(
                    ident.span(),
                    format!("`{spelling}` is already used by `{other}`"),
                ));
            }
            seen.push((spelling.clone(), ident.to_string()));
        }
        let pattern = byte_patterns(spellings.iter().map(String::as_str));
        arms.push(quote!(#pattern => ::core::result::Result::Ok(Self::#ident),));
        if ignore_case {
            let mut lower = Vec::new();
            for spelling in spellings.iter().chain(info.hidden.iter()) {
                let spelling = spelling.to_ascii_lowercase();
                longest = longest.max(spelling.len());
                if let Some((_, other)) = folded.iter().find(|(s, _)| *s == spelling) {
                    if other != &ident.to_string() {
                        return Err(SpanError::new_owned(
                            info.span,
                            format!("`{spelling}` is also `{other}`'s, ignoring case"),
                        ));
                    }
                } else {
                    folded.push((spelling.clone(), ident.to_string()));
                    lower.push(spelling);
                }
            }
            if !lower.is_empty() {
                let pattern = byte_patterns(lower.iter().map(String::as_str));
                fold_arms.push(quote!(#pattern => ::core::result::Result::Ok(Self::#ident),));
            }
        }
        let all: Vec<&str> = spellings.iter().chain(info.hidden.iter()).map(String::as_str).collect();
        name_arms.push(quote!(Self::#ident => &[#(#all),*],));
        help_of.push(quote!(Self::#ident => #about,));
        // The help impl uses the same text as `choice_help` below.
    }
    let miss = if ignore_case {
        quote! {{
            let mut __buffer = [0u8; #longest];
            match __buffer.get_mut(..__value.len()) {
                ::core::option::Option::Some(__lower) => {
                    __lower.copy_from_slice(&**__value);
                    __lower.make_ascii_lowercase();
                    match &*__lower {
                        #(#fold_arms)*
                        _ => ::core::result::Result::Err(::std::boxed::Box::new(
                            ::winnow_args::ChoiceError { choices: Self::CHOICES },
                        )),
                    }
                }
                ::core::option::Option::None => ::core::result::Result::Err(::std::boxed::Box::new(
                    ::winnow_args::ChoiceError { choices: Self::CHOICES },
                )),
            }
        }}
    } else {
        quote! {
            ::core::result::Result::Err(::std::boxed::Box::new(
                ::winnow_args::ChoiceError { choices: Self::CHOICES },
            ))
        }
    };

    let describes = choice_help.iter().any(Option::is_some);
    let choice_help = if describes {
        let arms: Vec<_> = choice_help
            .iter()
            .enumerate()
            .filter_map(|(index, value)| value.as_ref().map(|v| quote!(#index => #v,)))
            .collect();
        quote! {
            const DESCRIBES_CHOICES: bool = ::winnow_args::__private::HELP_TEXT;
            fn choice_help(__index: usize, __default: &'static str) -> &'static str {
                if !__default.is_empty() { return __default; }
                match __index { #(#arms)* _ => __default }
            }
        }
    } else {
        TokenStream2::new()
    };

    let variant_paths: Vec<_> = variants.iter().map(|v| {
        let ident = &v.ident;
        quote!(#enum_name::#ident)
    }).collect();
    let (impl_generics, ty_generics, where_clause) = split_for_impl(&input.generics);

    Ok(quote! {
        #[automatically_derived]
        impl #impl_generics ::winnow_args::FromArg for #enum_name #ty_generics #where_clause {
            const CHOICES: &'static [&'static str] = &[#(#visible),*];
            #choice_help
            const SPEC: &'static str = #filed;

            fn from_arg(
                __value: &::winnow_args::__private::BStr,
            ) -> ::core::result::Result<Self, ::winnow_args::__private::BoxError> {
                match &**__value {
                    #(#arms)*
                    _ => #miss,
                }
            }
        }

        #[automatically_derived]
        #[allow(deprecated)]
        impl #impl_generics ::winnow_args::ValueEnum for #enum_name #ty_generics #where_clause {
            fn variants() -> &'static [Self] {
                const VARIANTS: &[#enum_name] = &[#(#variant_paths),*];
                VARIANTS
            }

            fn names(&self) -> &'static [&'static str] {
                match *self { #(#name_arms)* }
            }

            fn help(&self) -> &'static str {
                match *self { #(#help_of)* }
            }
        }
    })
}


#[proc_macro_derive(Args, attributes(arg, winnow_args))]
pub fn derive_args(input: TokenStream) -> TokenStream {
    let tokens: proc_macro2::TokenStream = input.into();
    match winnow_syn::derive::derive_input_with_helpers(tokens, HELPERS) {
        Ok(input) => common::finish(args::expand(&input)).into(),
        Err(mode) => common::finish(common::fail(winnow_syn::Span::call_site(), "incomplete derive input")).into(),
    }
}

#[proc_macro_derive(Subcommand, attributes(arg, winnow_args))]
pub fn derive_subcommand(input: TokenStream) -> TokenStream {
    let tokens: proc_macro2::TokenStream = input.into();
    match winnow_syn::derive::derive_input_with_helpers(tokens, HELPERS) {
        Ok(input) => common::finish(subcommand::expand(&input)).into(),
        Err(_) => common::finish(common::fail(winnow_syn::Span::call_site(), "incomplete derive input")).into(),
    }
}

#[proc_macro_derive(Occurrence, attributes(arg, winnow_args))]
pub fn derive_occurrence(input: TokenStream) -> TokenStream {
    let tokens: proc_macro2::TokenStream = input.into();
    match winnow_syn::derive::derive_input_with_helpers(tokens, HELPERS) {
        Ok(input) => common::finish(occurrence::expand(&input)).into(),
        Err(_) => common::finish(common::fail(winnow_syn::Span::call_site(), "incomplete derive input")).into(),
    }
}
