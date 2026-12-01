//! Native `ValueEnum` derive, built only on winnow-syn's AST and emit APIs.
//!
//! Attributes are read straight out of `winnow_syn::attrs::Attribute`'s
//! `meta` vectors; there is no `syn` shape, cursor or `Punctuated` here.

use proc_macro2::{Literal, Span, TokenStream as TokenStream2, TokenTree};
use quote::quote;
use winnow_syn::attrs::{unquote, Attribute, MetaItem};
use winnow_syn::derive::{Data, DeriveInput, Fields, Variant};
use winnow_syn::TokenStream;

use crate::common::{self, Case, Error, Result};

/// The syn-like span of a variant: its first attribute's `#`, or its ident.
fn variant_span(variant: &Variant) -> Span {
    variant
        .attrs
        .first()
        .map(|a| a.span)
        .unwrap_or(variant.span)
}

/// The first paragraph of the doc comments, as one line of help.  An
/// indented line is kept as it was written unless `verbatim_doc_comment` is
/// set, in which case every line is.
fn about(attrs: &[Attribute]) -> String {
    let verbatim = common::flag(attrs, "verbatim_doc_comment");
    let mut lines = Vec::new();
    for attr in attrs.iter().filter(|a| a.is_doc()) {
        if let Some(text) = attr.doc_text() {
            let text = text.trim_end();
            lines.push(text.strip_prefix(' ').unwrap_or(text).to_string());
        }
    }
    let mut long = String::new();
    let mut joins = false;
    for line in lines {
        let kept = verbatim || line.starts_with([' ', '\t']);
        if joins && !kept && !line.is_empty() {
            long.push(' ');
        } else if !long.is_empty() {
            long.push('\n');
        }
        long.push_str(&line);
        joins = !kept && !line.is_empty();
    }
    long.split("\n\n")
        .next()
        .unwrap_or_default()
        .replace('\n', " ")
}

/// `__text!(prose)` for a literal, `__text!(@expr expr)` for a constant the
/// derive cannot read at expansion time.
fn text(prose: &str) -> TokenStream2 {
    common::text(prose)
}

fn constant(expr: &TokenStream) -> TokenStream2 {
    quote!(::winnow_args::__text!(@expr #expr))
}

/// `key = "..."`, including `env!("VAR")` where the value is a string macro.
fn literal_text(item: &MetaItem) -> Option<String> {
    if let Some(text) = item.unquoted() {
        return Some(text.to_string());
    }
    let mut iter = item.value()?.clone().into_iter();
    if !matches!(iter.next(), Some(TokenTree::Ident(ref id)) if id == "env") {
        return None;
    }
    if !matches!(iter.next(), Some(TokenTree::Punct(ref p)) if p.as_char() == '!') {
        return None;
    }
    let group = match iter.next()? {
        TokenTree::Group(g) => g,
        _ => return None,
    };
    if iter.next().is_some() {
        return None;
    }
    let stream: TokenStream = group.stream();
    unquote(&stream).map(|s| s.to_string())
}

/// `help = "text"` gives prose; `help = CONST` gives an expression only help
/// can evaluate.  Both are accepted; the literal also feeds the spec pages.
fn help_value(item: &MetaItem) -> Result<(String, Option<TokenStream>)> {
    if let Some(text) = literal_text(item) {
        let text = text
            .split("\n\n")
            .next()
            .unwrap_or_default()
            .replace('\n', " ");
        return Ok((text, None));
    }
    let tokens = item.value().cloned().unwrap_or_default();
    if tokens.is_empty() {
        return Err(Error::new(
            common::value_span(item),
            "expected a string or an expression",
        ));
    }
    Ok((String::new(), Some(tokens)))
}

/// An enum's `rename_all` and `ignore_case`, with its other options checked.
fn enum_options(input: &DeriveInput) -> Result<(Case, bool)> {
    let mut case = Case::Kebab;
    let mut ignore_case = false;
    for attr in common::ours_attrs(&input.attrs) {
        for item in &attr.meta {
            match common::item_name(item).as_str() {
                "ignore_case" => ignore_case = true,
                "rename_all" => case = common::parse_case(item)?,
                "spec" => {
                    if literal_text(item).is_none() {
                        return Err(Error::new(common::value_span(item), "expected a string"));
                    }
                }
                _ => {
                    return Err(Error::new(
                        item.name.span(),
                        "expected `rename_all`, `ignore_case` or `spec`",
                    ));
                }
            }
        }
    }
    Ok((case, ignore_case))
}

/// The name a value enum's `SPEC` carries.  Without `WINNOW_ARGS_SPEC` it is
/// just the filed name, as in the original derive.
fn identity(filed: &str) -> String {
    filed.to_owned()
}

struct Info {
    ident: winnow_syn::Ident,
    span: Span,
    /// Primary name, then shown aliases, then hidden aliases; hidden aliases
    /// still match on the command line, but are not in `CHOICES`.
    names: Vec<String>,
    hide: bool,
    doc: String,
    about_constant: Option<TokenStream>,
}

fn variant_info(variant: &Variant, case: Case) -> Result<Info> {
    if !matches!(variant.fields, Fields::Unit) {
        return Err(Error::new(
            variant.span,
            "a `ValueEnum` variant holds no data",
        ));
    }
    let mut name = None;
    let mut aliases = Vec::new();
    let mut hidden = Vec::new();
    let mut hide = false;
    let mut help = None;
    let mut about_constant = None;
    for attr in common::ours_attrs(&variant.attrs) {
        for item in &attr.meta {
            match common::item_name(item).as_str() {
                "name" => match literal_text(item) {
                    Some(text) => name = Some(text),
                    None => return Err(Error::new(common::value_span(item), "expected a string")),
                },
                "alias" | "visible_alias" | "alias_hidden" => {
                    if item.value_str_list().is_none() && item.unquoted().is_none() {
                        return Err(Error::new_ranged(
                            item.name.span(),
                            common::item_end_span(item),
                            "expected one or more strings",
                        ));
                    }
                    let names = common::str_list(item);
                    if common::item_name(item) == "alias_hidden" {
                        hidden.extend(names);
                    } else {
                        aliases.extend(names);
                    }
                }
                "hide" => hide = true,
                "help" => {
                    let (text, constant) = help_value(item)?;
                    if let Some(text) = constant {
                        about_constant = Some(text);
                    } else {
                        help = Some(text);
                    }
                }
                "long_help" => {
                    if literal_text(item).is_none() {
                        return Err(Error::new(common::value_span(item), "expected a string"));
                    }
                }
                "surface" => {
                    if literal_text(item).is_none() {
                        return Err(Error::new(common::value_span(item), "expected a string"));
                    }
                }
                "available_if" | "verbatim_doc_comment" => {}
                "deprecated" => {
                    return Err(Error::new(
                        variant_span(variant),
                        "`deprecated` is for a flag, a positional or a subcommand, not a value",
                    ));
                }
                _ => {
                    return Err(Error::new_ranged(
                        item.name.span(),
                        common::item_end_span(item),
                        "expected `name`, `alias`, `alias_hidden`, `hide`, `help`, `long_help`, \
                         `surface`, `available_if` or `deprecated`; a command's options, such as \
                         `validate`, go on a variant with fields or on the struct it holds",
                    ));
                }
            }
        }
    }
    let mut names = vec![name.unwrap_or_else(|| case.apply(&variant.ident.to_string()))];
    names.extend(aliases);
    names.extend(hidden);
    Ok(Info {
        span: variant_span(variant),
        ident: variant.ident.clone(),
        names,
        hide,
        doc: help.unwrap_or_else(|| about(&variant.attrs)),
        about_constant,
    })
}

pub fn expand(input: &DeriveInput) -> Result<TokenStream2> {
    let Data::Enum(data) = &input.data else {
        return Err(Error::new(
            input.span,
            "`ValueEnum` can only be derived for enums",
        ));
    };
    let (case, ignore_case) = enum_options(input)?;
    let enum_name = &input.ident;
    let filed = common::filed(input);
    let spec = identity(&filed);

    let mut infos = Vec::new();
    for variant in data {
        infos.push(variant_info(variant, case)?);
    }

    let mut seen: Vec<(String, String)> = Vec::new();
    let mut folded: Vec<(String, String)> = Vec::new();
    let mut fold_arms = Vec::new();
    let mut longest = 0usize;
    let mut visible = Vec::new();
    let mut visible_help: Vec<Option<TokenStream2>> = Vec::new();
    let mut arms = Vec::new();
    let mut variants = Vec::new();
    let mut name_arms = Vec::new();
    let mut help_of = Vec::new();

    for info in &infos {
        let ident = &info.ident;
        let ident_name = ident.to_string();
        if !info.hide {
            visible.push(Literal::string(&info.names[0]));
            visible_help.push(match &info.about_constant {
                Some(c) => Some(constant(c)),
                None => (!info.doc.is_empty()).then(|| text(&info.doc)),
            });
        }
        for spelling in &info.names {
            if let Some((_, other)) = seen.iter().find(|(n, _)| n == spelling) {
                return Err(Error::new(
                    ident.span(),
                    format!("`{spelling}` is already used by `{other}`"),
                ));
            }
            seen.push((spelling.clone(), ident_name.clone()));
        }
        let pattern = common::byte_patterns(info.names.iter().map(String::as_str));
        arms.push(quote!(#pattern => ::core::result::Result::Ok(Self::#ident),));
        if ignore_case {
            let mut lower = Vec::new();
            for spelling in &info.names {
                let spelling = spelling.to_ascii_lowercase();
                longest = longest.max(spelling.len());
                if let Some((_, other)) = folded.iter().find(|(n, _)| n == &spelling) {
                    if other != &ident_name {
                        return Err(Error::new(
                            info.span,
                            format!("`{spelling}` is also `{other}`'s, ignoring case"),
                        ));
                    }
                } else {
                    folded.push((spelling.clone(), ident_name.clone()));
                    lower.push(spelling);
                }
            }
            if !lower.is_empty() {
                let pattern = common::byte_patterns(lower.iter().map(String::as_str));
                fold_arms.push(quote!(#pattern => ::core::result::Result::Ok(Self::#ident),));
            }
        }
        variants.push(quote!(#enum_name::#ident));
        let spellings = &info.names;
        name_arms.push(quote!(Self::#ident => &[#(#spellings),*],));
        let about = match &info.about_constant {
            Some(c) => constant(c),
            None => text(&info.doc),
        };
        help_of.push(quote!(Self::#ident => #about,));
    }

    let describes = visible_help.iter().any(Option::is_some);
    let help_arms = visible_help
        .iter()
        .enumerate()
        .filter_map(|(index, help)| help.as_ref().map(|help| quote!(#index => #help,)));
    let choice_help = describes.then(|| {
        quote! {
            const DESCRIBES_CHOICES: bool = ::winnow_args::__private::HELP_TEXT;

            fn choice_help(__index: usize, __default: &'static str) -> &'static str {
                if !__default.is_empty() {
                    return __default;
                }
                match __index {
                    #(#help_arms)*
                    _ => __default,
                }
            }
        }
    });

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

    let (impl_generics, ty_generics, where_clause) = common::split_for_impl(&input.generics);
    Ok(quote! {
        #[automatically_derived]
        impl #impl_generics ::winnow_args::FromArg for #enum_name #ty_generics #where_clause {
            const CHOICES: &'static [&'static str] = &[#(#visible),*];
            #choice_help
            const SPEC: &'static str = #spec;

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
                // No type arguments here: an inner `const` cannot name the
                // enum's parameters, and elided arguments are inferred.
                const VARIANTS: &[#enum_name] = &[#(#variants),*];
                VARIANTS
            }

            fn names(&self) -> &'static [&'static str] {
                match *self {
                    #(#name_arms)*
                }
            }

            fn help(&self) -> &'static str {
                match *self {
                    #(#help_of)*
                }
            }
        }
    })
}
