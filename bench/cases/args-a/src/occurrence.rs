//! `Occurrence` derive ported to winnow-syn.

use proc_macro2::{Literal, Span, TokenStream as TokenStream2, TokenTree};
use quote::quote;
use std::collections::HashMap;
use winnow_syn::attrs::MetaItem;
use winnow_syn::derive::{Data, DeriveInput, Fields, Variant};
use winnow_syn::emit::{type_tokens, unraw};
use winnow_syn::ty::{PathSegment, Type};
use winnow_syn::TokenStream;

use crate::common::{self, Error, Result};

/// How a variant whose `plus` equals its `short` holds the sign of `-x`/`+x`.
#[derive(Clone, Copy, PartialEq)]
enum Sign {
    None,
    Alone,
    Pair,
    Tuple,
}

pub fn expand(input: &DeriveInput) -> Result<TokenStream2> {
    let Data::Enum(variants) = &input.data else {
        return common::fail(
            input.span,
            "`Occurrence` can only be derived for enums",
        );
    };
    let (mut long_arms, mut short_arms, mut plus_arms) = (Vec::new(), Vec::new(), Vec::new());
    let (mut single_dash, mut prefixes): (Vec<String>, Vec<u8>) = (Vec::new(), Vec::new());
    let mut letters: Vec<TokenStream2> = Vec::new();
    let (mut word, mut unknown, mut bundle) = (None, None, None);
    let mut seen: HashMap<String, winnow_syn::Ident> = HashMap::new();
    let mut help_items: Vec<TokenStream2> = Vec::new();
    let (mut enum_hyphen_values, mut enum_keep_equals) = (false, false);

    for attr in common::ours_attrs(input) {
        for item in &attr.meta {
            match common::item_name(item).as_str() {
                "allow_hyphen_values" => enum_hyphen_values = true,
                "keep_equals" => enum_keep_equals = true,
                "spec" | "skip_spec" => {}
                _ => {
                    return Err(Error::new(
                        item.name.span(),
                        "expected `allow_hyphen_values`, `keep_equals` or `spec`",
                    ))
                }
            }
        }
    }

    for variant in variants {
        let ident = &variant.ident;
        let (mut short, mut plus): (Option<char>, Option<char>) = (None, None);
        let (mut longs, mut visible): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
        let mut positional = false;
        let (mut two_dashes, mut prefix, mut value_name) = (false, false, None);
        let (mut hyphen_values, mut negative_numbers) = (enum_hyphen_values, false);
        let (mut require_equals, mut default_missing) = (false, None);
        let mut keep_equals = enum_keep_equals;
        let mut detached_only = false;
        let (mut skip, mut is_unknown, mut is_bundle) = (false, false, false);

        for attr in variant.attrs.iter().filter(|a| common::ours(a)) {
            for item in &attr.meta {
                match common::item_name(item).as_str() {
                    "allow_hyphen_values" => hyphen_values = true,
                    "allow_negative_numbers" => negative_numbers = true,
                    "require_equals" => require_equals = true,
                    "keep_equals" => keep_equals = true,
                    "detached_only" => detached_only = true,
                    "default_missing" => {
                        default_missing = Some(string_value(item).ok_or_else(|| {
                            Error::new(item.name.span(), "expected a string literal")
                        })?);
                    }
                    "skip" => skip = true,
                    "bundle" => is_bundle = true,
                    "unknown" => is_unknown = true,
                    "short" => {
                        if short.is_some() {
                            return Err(Error::new(
                                item.name.span(),
                                "an `Occurrence` variant has one `short`",
                            ));
                        }
                        short = Some(char_value(item).ok_or_else(|| {
                            Error::new(item.name.span(), "expected a character literal")
                        })?);
                    }
                    "plus" => {
                        if plus.is_some() {
                            return Err(Error::new(
                                item.name.span(),
                                "an `Occurrence` variant has one `plus`",
                            ));
                        }
                        plus = Some(char_value(item).ok_or_else(|| {
                            Error::new(item.name.span(), "expected a character literal")
                        })?);
                    }
                    "long" => match item.value.as_ref() {
                        None => longs.push(kebab_case(&unraw(&ident.to_string()))),
                        Some(value) => {
                            let name = unquote(value).ok_or_else(|| {
                                Error::new(item.name.span(), "expected a string literal")
                            })?;
                            longs.push(name);
                        }
                    },
                    "alias" => longs.extend(aliases(item)),
                    "visible_alias" => visible.extend(aliases(item)),
                    "positional" => positional = true,
                    "two_dashes" => two_dashes = true,
                    "prefix" => prefix = true,
                    "value_name" => {
                        value_name = Some(string_value(item).ok_or_else(|| {
                            Error::new(item.name.span(), "expected a string literal")
                        })?);
                    }
                    "spec" | "skip_spec" | "verbatim_doc_comment" => {}
                    _ => {
                        return Err(Error::new(
                            item.name.span(),
                            "expected `short`, `plus`, `long`, `alias`, `visible_alias`, `positional`, `two_dashes`, `prefix`, \
                             `value_name`, `verbatim_doc_comment`, `allow_hyphen_values`, `allow_negative_numbers`, \
                             `require_equals`, `keep_equals`, `detached_only`, `default_missing`, `skip`, `unknown` or `bundle`",
                        ))
                    }
                }
            }
        }

        let held: Vec<Type> = match &variant.fields {
            Fields::Unit => Vec::new(),
            Fields::Unnamed(f) => f.iter().map(|f| f.ty.clone()).collect(),
            Fields::Named(_) => Vec::new(),
        };
        // `-x` and `+x` as one variant: it holds the sign, as the fields do.
        let same_letter = plus.is_some() && plus == short;
        let (sign, takes): (Sign, Option<Type>) = match (held.as_slice(), &variant.fields) {
            (_, Fields::Named(_)) => (Sign::None, None),
            ([], _) => (Sign::None, None),
            ([ty], _) if same_letter && is_bool(ty) => (Sign::Alone, None),
            ([ty], _) if same_letter && signed(ty).is_some() => (Sign::Tuple, signed(ty)),
            ([ty], _) => (Sign::None, Some(ty.clone())),
            ([sign_ty, ty], _) if same_letter && is_bool(sign_ty) => {
                (Sign::Pair, Some(ty.clone()))
            }
            _ => (Sign::None, None),
        };
        let shape_ok = match (&variant.fields, held.len()) {
            (Fields::Unit, _) | (Fields::Unnamed(_), 1) => true,
            (Fields::Unnamed(_), 2) => sign == Sign::Pair,
            _ => false,
        };
        if !shape_ok {
            return Err(Error::new(
                variant_span(variant),
                "an `Occurrence` variant is a unit (a switch) or holds one value; with `plus` \
                 equal to `short`, it holds the sign (`bool`) and may hold a value after it",
            ));
        }
        if same_letter && sign == Sign::None {
            return Err(Error::new(
                variant_span(variant),
                "with `plus` equal to `short`, the variant holds the sign of `-x` and `+x`: \
                 `bool`, `(bool, T)`, or `bool` and a value",
            ));
        }
        let takes = takes.as_ref();
        if skip {
            // Built by the program itself (from a `-z` keyword, say), never parsed.
            continue;
        }
        // A `Spanned<T>` value also records where it was and whether it was attached.
        let spanned = takes.and_then(|ty| {
            last_segment(ty)
                .filter(|s| s.ident == "Spanned")
                .and_then(inner)
        });
        // An `Option<T>` field takes `T`, and a bare flag is `None` under
        // `require_equals`, not a converted default.
        let optional = takes.and_then(|ty| {
            last_segment(ty)
                .filter(|s| s.ident == "Option")
                .and_then(inner)
        });

        if positional || is_unknown || is_bundle {
            let Some(ty) = takes else {
                return Err(Error::new(
                    variant_span(variant),
                    "a positional, `unknown` or `bundle` variant holds its value",
                ));
            };
            let ty = spanned.unwrap_or(ty);
            let ty_tokens = type_tokens(ty);
            let slot = if positional {
                &mut word
            } else if is_unknown {
                &mut unknown
            } else {
                &mut bundle
            };
            if slot.is_some() {
                return Err(Error::new(
                    variant_span(variant),
                    "at most one positional, one `unknown` and one `bundle` variant",
                ));
            }
            let name = value_name.unwrap_or_else(|| unraw(&ident.to_string()).to_uppercase());
            if positional {
                help_items.push(occurrence_item(
                    variant,
                    None,
                    None,
                    &[],
                    &[],
                    Some(&name),
                    Some(ty),
                    false,
                    false,
                )?);
            }
            let value = wrap(
                quote!(__word.convert::<#ty_tokens>(#name)?),
                quote!(__word.offset),
                quote!(false),
                spanned.is_some(),
            );
            *slot = Some(quote!({
                let __item = Self::#ident(#value);
                // Read here, so a value only printed is not dead code.
                match &__item {
                    Self::#ident(__read) => {
                        let _ = __read;
                    }
                    #[allow(unreachable_patterns)]
                    _ => {}
                }
                ::core::result::Result::Ok(::core::option::Option::Some(__item))
            }));
            continue;
        }
        if (positional || is_unknown || is_bundle) && plus.is_some() {
            return Err(Error::new(
                variant_span(variant),
                "a positional, `unknown` or `bundle` variant has no `plus`",
            ));
        }
        if plus.is_some() && prefix {
            return Err(Error::new(
                variant_span(variant),
                "`prefix` is for a `short` letter, not `plus`",
            ));
        }
        if short.is_none() && longs.is_empty() && plus.is_none() {
            longs.push(kebab_case(&unraw(&ident.to_string())));
        }
        let mut spelled: Vec<String> = Vec::with_capacity(1 + longs.len() + visible.len());
        if let Some(c) = short {
            spelled.push(format!("-{c}"));
        }
        if let Some(c) = plus {
            spelled.push(format!("+{c}"));
        }
        spelled.extend(
            longs
                .iter()
                .chain(visible.iter())
                .map(|l| format!("--{l}")),
        );
        for name in spelled {
            if let Some(other) = seen.insert(name.clone(), ident.clone()) {
                return Err(Error::new(
                    variant_span(variant),
                    format!("`{name}` is already used by `{other}`"),
                ));
            }
        }
        let value = takes.map(|ty| spanned.or(optional).unwrap_or(ty));
        help_items.push(occurrence_item(
            variant,
            short,
            plus,
            &longs,
            &visible,
            takes.is_some().then(|| value_name.as_deref().unwrap_or("VALUE")),
            value,
            require_equals,
            default_missing.is_some(),
        )?);
        // `true` for `-x` (or a long name), `false` for `+x`.
        let sign_of = (sign != Sign::None).then(|| {
            quote!(let __sign = !matches!(__arg, ::winnow_args::Arg::Short(__flag) if __flag.plus);)
        });
        let build = |value: TokenStream2| match sign {
            Sign::Pair => quote!(Self::#ident(__sign, #value)),
            Sign::Tuple => quote!(Self::#ident((__sign, #value))),
            Sign::None | Sign::Alone => quote!(Self::#ident(#value)),
        };
        let read_pattern = match sign {
            Sign::Pair => quote!(Self::#ident(_, __read)),
            _ => quote!(Self::#ident(__read)),
        };
        let body = match takes {
            None if sign == Sign::Alone => quote! {
                __arg.check_switch()?;
                #sign_of
                ::core::result::Result::Ok(::core::option::Option::Some(Self::#ident(__sign)))
            },
            None => quote! {
                __arg.check_switch()?;
                ::core::result::Result::Ok(::core::option::Option::Some(Self::#ident))
            },
            Some(_) => {
                let ty = spanned.or(optional).unwrap_or_else(|| takes.unwrap());
                let ty = type_tokens(ty);
                let options = quote! {
                    ::winnow_args::token::ValueOptions {
                        negative_numbers: #negative_numbers,
                        hyphen_values: #hyphen_values,
                        require_equals: #require_equals,
                        keep_equals: #keep_equals,
                        detached_only: #detached_only,
                    }
                };
                let attached = spanned
                    .is_some()
                    .then(|| quote!(let __attached = __arg.has_attached_value(__input);));
                let value = wrap(
                    quote!(__arg.convert::<#ty>(__value)?),
                    quote!(__arg.offset()),
                    quote!(__attached),
                    spanned.is_some(),
                );
                let item = if optional.is_some() && require_equals && default_missing.is_none() {
                    let some = build(quote!(::core::option::Option::Some(#value)));
                    let none = build(quote!(::core::option::Option::None));
                    quote! {
                        if let ::core::option::Option::Some(__value) =
                            __arg.read_value_opt_with(__input, #options)
                        {
                            #some
                        } else {
                            #none
                        }
                    }
                } else {
                    let read = match &default_missing {
                        Some(missing) => {
                            let bytes = Literal::byte_string(missing.as_bytes());
                            quote! {
                                __arg.read_value_or_with(
                                    __input,
                                    #options,
                                    ::winnow_args::__private::BStr::new(#bytes),
                                )
                            }
                        }
                        None => quote!(__arg.read_value_with(__input, #options)?),
                    };
                    let built = build(value);
                    quote! {{
                        let __value = #read;
                        #built
                    }}
                };
                quote! {
                    #attached
                    #sign_of
                    let __item = #item;
                    // Read here, so a value only printed is not dead code.
                    match &__item {
                        #read_pattern => {
                            let _ = __read;
                        }
                        #[allow(unreachable_patterns)]
                        _ => {}
                    }
                    ::core::result::Result::Ok(::core::option::Option::Some(__item))
                }
            }
        };
        let mut names = Vec::with_capacity(longs.len() + visible.len());
        names.extend(longs.iter().cloned());
        names.extend(visible.iter().cloned());
        if !names.is_empty() {
            let pattern = common::byte_patterns(names.iter().map(String::as_str));
            long_arms.push(quote!(#pattern => { #body }));
            if !two_dashes {
                single_dash.extend(names);
            }
        }
        if let Some(c) = short {
            if prefix {
                if !c.is_ascii() || takes.is_none() {
                    return Err(Error::new(
                        variant_span(variant),
                        "`prefix` is for a value-taking variant with an ASCII `short` letter",
                    ));
                }
                prefixes.push(c as u8);
            }
            let letter = common::char_literal(c);
            let takes_value = takes.is_some();
            letters.push(quote!(#letter => ::core::option::Option::Some(#takes_value),));
            short_arms.push(quote!(#letter => { #body }));
        }
        if let Some(c) = plus {
            let letter = common::char_literal(c);
            plus_arms.push(quote!(#letter => { #body }));
        }
    }

    // `+x` variants, read only where the parent has `plus_options`.
    let has_plus = !plus_arms.is_empty();
    let plus_match = has_plus.then(|| {
        quote! {
            ::winnow_args::Arg::Short(__flag) if __flag.plus => match __flag.letter {
                #(#plus_arms)*
                _ => ::core::result::Result::Ok(::core::option::Option::None),
            },
        }
    });
    let plus_const = has_plus.then(|| quote!(const PLUS: bool = true;));
    let has_positional = word.is_some();
    let word = word.unwrap_or_else(|| quote!(::core::result::Result::Ok(::core::option::Option::None)));
    let bundle = bundle.map(|body| {
        quote! {
            const BUNDLES: bool = true;

            fn from_bundle(
                __word: &::winnow_args::token::Word<'_>,
            ) -> ::core::result::Result<::core::option::Option<Self>, ::winnow_args::Error> {
                #body
            }
        }
    });
    let unknown = unknown.map(|body| {
        quote! {
            fn from_unknown(
                __word: &::winnow_args::token::Word<'_>,
            ) -> ::core::result::Result<::core::option::Option<Self>, ::winnow_args::Error> {
                #body
            }
        }
    });
    let is_long = matches_name(&single_dash);
    let name = &input.ident;
    let identity = unraw(&name.to_string()).to_owned();
    let (impl_generics, ty_generics, where_clause) = common::split_for_impl(&input.generics);

    Ok(quote! {
        #[automatically_derived]
        impl #impl_generics ::winnow_args::Occurrence for #name #ty_generics #where_clause {
            const SPEC: &'static str = #identity;

            const PREFIXES: &'static [u8] = &[#(#prefixes),*];

            const POSITIONAL: bool = #has_positional;

            #plus_const

            const ITEMS: &'static [::winnow_args::help::Item] = &[#(#help_items),*];

            fn from_arg<'__i>(
                __arg: &::winnow_args::Arg<'__i>,
                __input: &mut ::winnow_args::Argv<'__i>,
            ) -> ::core::result::Result<::core::option::Option<Self>, ::winnow_args::Error> {
                let _ = &__input;
                match __arg {
                    ::winnow_args::Arg::Long(__flag) => match __flag.name {
                        #(#long_arms)*
                        _ => ::core::result::Result::Ok(::core::option::Option::None),
                    },
                    ::winnow_args::Arg::Short(__flag) if !__flag.plus => match __flag.letter {
                        #(#short_arms)*
                        _ => ::core::result::Result::Ok(::core::option::Option::None),
                    },
                    #plus_match
                    _ => ::core::result::Result::Ok(::core::option::Option::None),
                }
            }

            fn from_word(
                __word: &::winnow_args::token::Word<'_>,
            ) -> ::core::result::Result<::core::option::Option<Self>, ::winnow_args::Error> {
                let _ = __word;
                #word
            }

            fn is_long(__name: &[u8]) -> bool {
                #is_long
            }

            #unknown

            #bundle

            fn short(__letter: char) -> ::core::option::Option<bool> {
                match __letter {
                    #(#letters)*
                    _ => ::core::option::Option::None,
                }
            }
        }
    })
}

/// An `Occurrence` variant's row in help.
fn occurrence_item(
    variant: &Variant,
    short: Option<char>,
    plus: Option<char>,
    longs: &[String],
    visible: &[String],
    value_name: Option<&str>,
    value: Option<&Type>,
    require_equals: bool,
    optional_value: bool,
) -> Result<TokenStream2> {
    let (doc, long_doc) = docs(&variant.attrs);
    let (help, long_help) = (common::text(&doc), common::text(&long_doc));
    let (choices, choice_help, hint) = match value {
        Some(ty) => {
            let ty = type_tokens(ty);
            (
                quote!(<#ty as ::winnow_args::FromArg>::CHOICES),
                choice_help_fn(&[], None, Some(&ty)),
                quote!(<#ty as ::winnow_args::FromArg>::HINT),
            )
        }
        None => (
            quote!(&[]),
            quote!(::core::option::Option::None),
            quote!(::winnow_args::complete::Hint::Nothing),
        ),
    };
    let positional = short.is_none() && plus.is_none() && longs.is_empty();
    let short = opt_char(short);
    let plus = opt_char(plus);
    let long = opt_str(longs.first().map(String::as_str));
    let aliases = longs.iter().skip(1);
    let value_name = opt_str(value_name);
    Ok(quote!(::winnow_args::help::Item {
        short: #short,
        long: #long,
        aliases: &[#(#aliases),*],
        visible_aliases: &[#(#visible),*],
        negate: ::core::option::Option::None,
        value_names: &[],
        value_name: #value_name,
        help: #help,
        long_help: #long_help,
        heading: ::core::option::Option::None,
        hide: false,
        positional: #positional,
        required: false,
        multiple: #positional,
        trailing: false,
        stop_flags: false,
        default: ::core::option::Option::None,
        env: ::core::option::Option::None,
        choices: #choices,
        choice_help: #choice_help,
        hide_choices: false,
        choices_open: false,
        deprecated: ::core::option::Option::None,
        require_equals: #require_equals,
        global: false,
        more_shorts: &[],
        plus: #plus,
        optional_value: #optional_value,
        values: 1,
        more_values: false,
        hint: #hint,
        complete: ::core::option::Option::None,
        admonitions: &[],
        warning: "",
    }))
}

/// A help item's `choice_help`: `None` unless a choice is described, and always
/// without the `help-text` feature, so most items cost no relocation.
fn choice_help_fn(
    written: &[String],
    declared: Option<&[String]>,
    ty: Option<&TokenStream2>,
) -> TokenStream2 {
    let arms = written
        .iter()
        .enumerate()
        .filter(|(_, help)| !help.is_empty())
        .map(|(index, help)| {
            let help = common::text(help);
            quote!(#index => #help,)
        });
    let default = quote!(match __index { #(#arms)* _ => "" });
    let said = written.iter().any(|help| !help.is_empty());
    let help_text = quote!(::winnow_args::__private::HELP_TEXT);
    let ask = match (ty, declared) {
        (Some(ty), Some(declared)) => quote! {
            let __declared: &[&str] = &[#(#declared),*];
            let __choices = <#ty as ::winnow_args::FromArg>::CHOICES;
            match __choices.iter().position(|c| __declared.get(__index) == Some(c)) {
                ::core::option::Option::Some(__at) => {
                    <#ty as ::winnow_args::FromArg>::choice_help(__at, #default)
                }
                ::core::option::Option::None => #default,
            }
        },
        (Some(ty), None) => quote!(<#ty as ::winnow_args::FromArg>::choice_help(__index, #default)),
        (None, _) => default,
    };
    let describes = match ty {
        Some(ty) => quote!(<#ty as ::winnow_args::FromArg>::DESCRIBES_CHOICES),
        None => quote!(false),
    };
    quote! {
        if (#said && #help_text) || #describes {
            ::core::option::Option::Some(|__index: usize| { #ask })
        } else {
            ::core::option::Option::None
        }
    }
}

/// A doc comment as help: its first paragraph, and the whole of it.
fn docs(attrs: &[winnow_syn::attrs::Attribute]) -> (String, String) {
    let verbatim = common::flag(attrs, "verbatim_doc_comment");
    let mut lines: Vec<String> = Vec::new();
    for attr in attrs.iter().filter(|a| a.is_doc()) {
        if let Some(text) = attr.doc_text() {
            for part in text.split('\n') {
                lines.push(
                    part.strip_prefix(' ')
                        .unwrap_or(part)
                        .trim_end()
                        .to_owned(),
                );
            }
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
    let long = long.trim().to_owned();
    let short = long
        .split("\n\n")
        .next()
        .unwrap_or_default()
        .replace('\n', " ");
    (short, long)
}

/// `Some("s")`/`None` and `Some('c')`/`None`, spelled out.
fn opt_str(s: Option<&str>) -> TokenStream2 {
    match s {
        Some(s) => quote!(::core::option::Option::Some(#s)),
        None => quote!(::core::option::Option::None),
    }
}

fn opt_char(c: Option<char>) -> TokenStream2 {
    match c {
        Some(c) => {
            let c = common::char_literal(c);
            quote!(::core::option::Option::Some(#c))
        }
        None => quote!(::core::option::Option::None),
    }
}

/// Whether `__name` is one of `names`.
fn matches_name(names: &[String]) -> TokenStream2 {
    if names.is_empty() {
        quote!(false)
    } else {
        let names = common::byte_patterns(names.iter().map(String::as_str));
        quote!(matches!(__name, #names))
    }
}

fn wrap(
    value: TokenStream2,
    offset: TokenStream2,
    attached: TokenStream2,
    spanned: bool,
) -> TokenStream2 {
    if spanned {
        quote! {
            ::winnow_args::value::Spanned {
                value: #value,
                offset: #offset,
                attached: #attached,
            }
        }
    } else {
        value
    }
}

/// The span syn would give a `Variant`: its first attribute, when it has one.
fn variant_span(variant: &Variant) -> Span {
    variant
        .attrs
        .first()
        .map(|attr| attr.span)
        .unwrap_or(variant.span)
}

/// `DryRun` → `dry-run`.
fn kebab_case(ident: &str) -> String {
    let mut out = String::new();
    for (index, c) in ident.chars().enumerate() {
        if c.is_uppercase() {
            if index > 0 {
                out.push('-');
            }
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// `alias = "x"` or `alias("x", "y")`.
fn aliases(item: &MetaItem) -> Vec<String> {
    let Some(tokens) = item.value.as_ref() else {
        return Vec::new();
    };
    if let Some(s) = unquote(tokens) {
        return vec![s];
    }
    let mut out = Vec::new();
    for tt in tokens.clone() {
        if let TokenTree::Group(g) = tt {
            for value in g.stream() {
                if let TokenTree::Literal(lit) = value {
                    if let Some(s) = unquote(&std::iter::once(TokenTree::Literal(lit)).collect()) {
                        out.push(s);
                    }
                }
            }
        }
    }
    out
}

fn string_value(item: &MetaItem) -> Option<String> {
    item.value.as_ref().and_then(unquote)
}

/// Unquote a string literal, including `\u{...}` escapes (which winnow-syn's
/// shared `unquote` does not decode yet).
fn unquote(tokens: &TokenStream) -> Option<String> {
    let raw = tokens.to_string();
    if let Some(rest) = raw.strip_prefix('r') {
        let hashes = rest.chars().take_while(|c| *c == '#').count();
        let inner = &rest[hashes + 1..];
        let suffix = format!("\"{}", "#".repeat(hashes));
        if let Some(value) = inner.strip_suffix(&suffix) {
            return Some(value.to_string());
        }
    }
    if !(raw.starts_with('"') && raw.ends_with('"') && raw.len() >= 2) {
        return None;
    }
    let body = &raw[1..raw.len() - 1];
    let mut out = String::new();
    let mut chars = body.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('0') => out.push('\0'),
            Some('\\') => out.push('\\'),
            Some('"') => out.push('"'),
            Some('\'') => out.push('\''),
            Some('u') if chars.peek() == Some(&'{') => {
                chars.next();
                let mut hex = String::new();
                while let Some(&c) = chars.peek() {
                    chars.next();
                    if c == '}' {
                        break;
                    }
                    hex.push(c);
                }
                if let Ok(value) = u32::from_str_radix(&hex, 16) {
                    if let Some(c) = char::from_u32(value) {
                        out.push(c);
                        continue;
                    }
                }
                out.push_str("\\u{");
                out.push_str(&hex);
                out.push('}');
            }
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    Some(out)
}

/// The value of a character literal such as `short = 'o'`.
fn char_value(item: &MetaItem) -> Option<char> {
    let mut iter = item.value.as_ref()?.clone().into_iter();
    let lit = match iter.next()? {
        TokenTree::Literal(lit) => lit,
        _ => return None,
    };
    if iter.next().is_some() {
        return None;
    }
    let raw = lit.to_string();
    let body = raw.strip_prefix('\'')?.strip_suffix('\'')?;
    let mut chars = body.chars();
    let c = chars.next()?;
    if c != '\\' {
        return Some(c);
    }
    match chars.next()? {
        'n' => Some('\n'),
        'r' => Some('\r'),
        't' => Some('\t'),
        '0' => Some('\0'),
        '\\' => Some('\\'),
        '\'' => Some('\''),
        '"' => Some('"'),
        'u' => {
            let rest: String = chars.collect();
            let hex = rest.strip_prefix('{')?.strip_suffix('}')?;
            char::from_u32(u32::from_str_radix(hex, 16).ok()?)
        }
        _ => None,
    }
}

fn last_segment(ty: &Type) -> Option<&PathSegment> {
    match ty {
        Type::Path(path) => path.segments.last(),
        _ => None,
    }
}

fn inner(segment: &PathSegment) -> Option<&Type> {
    segment.args.first()
}

fn is_bool(ty: &Type) -> bool {
    last_segment(ty).is_some_and(|s| s.ident == "bool" && s.args.is_empty())
}

/// `T` of a `(bool, T)` tuple.
fn signed(ty: &Type) -> Option<Type> {
    let Type::Tuple(elems) = ty else {
        return None;
    };
    match elems.as_slice() {
        [sign, value] if is_bool(sign) => Some(value.clone()),
        _ => None,
    }
}
