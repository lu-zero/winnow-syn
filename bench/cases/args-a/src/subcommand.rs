//! The `Subcommand` derive, ported to winnow-syn.

use proc_macro2::{Literal, Span, TokenStream as TokenStream2, TokenTree};
use quote::{format_ident, quote};
use winnow_syn::attrs::{Attribute, MetaItem};
use winnow_syn::derive::{Data, DeriveInput, Field, Fields, Variant};
use winnow_syn::emit::{
    apply_variant_style, bound_tokens, lifetime_names, lifetime_tokens, type_tokens, unraw,
    where_clause_tokens, where_predicate_tokens_with,
};
use winnow_syn::generics::{GenericParam, Generics};
use winnow_syn::ty::Type;
use winnow_syn::Ident;

use crate::common;

/// How a variant's name is spelled when it gives none.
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
        let ident = unraw(name);
        match self {
            Case::Kebab => apply_variant_style(Some("kebab-case"), ident),
            Case::Lower => apply_variant_style(Some("lowercase"), ident),
            Case::Upper => apply_variant_style(Some("UPPERCASE"), ident),
            Case::Snake => apply_variant_style(Some("snake_case"), ident),
            Case::Verbatim => ident.to_owned(),
        }
    }
}

#[derive(Clone, Copy)]
enum Runs {
    Sync,
    Async,
}

#[derive(Default)]
struct EnumOptions {
    runs: Option<Runs>,
    multicall: bool,
}

/// A variant's spellings, help and documentation-only attributes.
struct Info {
    names: Vec<String>,
    shown: usize,
    hide: bool,
    about: String,
    about_constant: Option<TokenStream2>,
    deprecation: Option<Deprecation>,
    stated_spec: Option<String>,
}

/// A deprecated subcommand, as its command and its warning are built.
#[derive(Default)]
struct Deprecation {
    message: String,
    constant: Option<TokenStream2>,
    warn_at: Option<String>,
    remove_at: Option<String>,
}

fn error(span: Span, message: impl Into<String>) -> common::Error {
    common::Error::new(span, message.into())
}

/// A whole `key = value` item's span, where the compiler gives one.
fn item_span(item: &MetaItem) -> Span {
    item.span
}

fn item_end_span(item: &MetaItem) -> Span {
    item.value
        .as_ref()
        .and_then(|v| v.clone().into_iter().last())
        .map(|tt| tt.span())
        .unwrap_or(item.name.span())
}

fn str_literal(item: &MetaItem) -> common::Result<(String, Span)> {
    match item.value.as_ref().and_then(|value| common::literal_string(value)) {
        Some(found) => Ok(found),
        None => Err(error(
            item.name.span(),
            "expected a string literal or `env!(\"VAR\")`",
        )),
    }
}

/// A string literal, a constant expression, and the text the pages can read.
fn const_text(item: &MetaItem) -> (TokenStream2, Option<String>) {
    match &item.value {
        Some(value) => match common::literal_string(value) {
            Some((text, _)) => (quote!(#text), Some(text)),
            None => (value.clone(), None),
        },
        None => (TokenStream2::new(), None),
    }
}

fn literal_token(tt: &TokenTree) -> Option<String> {
    match tt {
        TokenTree::Literal(_) => common::literal_string(&std::iter::once(tt.clone()).collect())
            .map(|(s, _)| s),
        _ => None,
    }
}

/// `alias = "x"` or `alias("x", "y")`.
fn aliases(item: &MetaItem) -> common::Result<Vec<String>> {
    let Some(value) = &item.value else {
        return Err(error(
            item.name.span(),
            "expected a string literal or `env!(\"VAR\")`",
        ));
    };
    if let Some((text, _)) = common::literal_string(value) {
        return Ok(vec![text]);
    }
    let mut out = Vec::new();
    for tt in value.clone() {
        match tt {
            TokenTree::Group(group) => {
                for inner in group.stream() {
                    if let Some(text) = literal_token(&inner) {
                        out.push(text);
                    }
                }
            }
            other => {
                if let Some(text) = literal_token(&other) {
                    out.push(text);
                }
            }
        }
    }
    if out.is_empty() {
        Err(error(
            item.name.span(),
            "expected a string literal or `env!(\"VAR\")`",
        ))
    } else {
        Ok(out)
    }
}

/// `spec = "Name"`, whose text is a type's file name.
fn spec_item(item: &MetaItem) -> common::Result<String> {
    let (text, span) = str_literal(item)?;
    if text.is_empty() || text.contains(['/', '\\', ':', '.']) {
        return Err(error(
            span,
            "`spec` is a name as a type's is: a file is named after it",
        ));
    }
    Ok(text)
}

fn spec_name(attrs: &[Attribute]) -> common::Result<Option<String>> {
    let mut name = None;
    for attr in attrs.iter().filter(|a| common::ours(a)) {
        for item in &attr.meta {
            if common::item_name(item) == "spec" {
                name = Some(spec_item(item)?);
            }
        }
    }
    Ok(name)
}

/// The name a derived enum is filed under.
fn filed(input: &DeriveInput) -> common::Result<String> {
    Ok(spec_name(&input.attrs)?.unwrap_or_else(|| unraw(&input.ident.to_string()).to_owned()))
}

/// Read one of `deprecated`, `deprecated_warn_at`, `deprecated_remove_at`.
fn deprecation_option(item: &MetaItem, slot: &mut Option<Deprecation>) -> common::Result<bool> {
    match common::item_name(item).as_str() {
        "deprecated" => {
            let doc = slot.get_or_insert_with(Deprecation::default);
            if item.value.is_some() {
                let (tokens, text) = const_text(item);
                doc.constant = text.is_none().then_some(tokens);
                doc.message = text.unwrap_or_default();
            }
        }
        "deprecated_warn_at" => {
            slot.get_or_insert_with(Deprecation::default).warn_at = Some(str_literal(item)?.0);
        }
        "deprecated_remove_at" => {
            slot.get_or_insert_with(Deprecation::default).remove_at = Some(str_literal(item)?.0);
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// The help data's `Option<&'static Deprecation>`.
fn deprecation_tokens(doc: Option<&Deprecation>) -> TokenStream2 {
    let Some(doc) = doc else {
        return quote!(::core::option::Option::None);
    };
    let message = match &doc.constant {
        Some(constant) => quote!(::winnow_args::__text!(@expr #constant)),
        None => {
            let text = &doc.message;
            quote!(#text)
        }
    };
    let warn_at = match &doc.warn_at {
        Some(text) => quote!(::core::option::Option::Some(#text)),
        None => quote!(::core::option::Option::None),
    };
    let remove_at = match &doc.remove_at {
        Some(text) => quote!(::core::option::Option::Some(#text)),
        None => quote!(::core::option::Option::None),
    };
    quote! {
        ::core::option::Option::Some({
            const __DEPRECATION: ::winnow_args::warn::Deprecation =
                ::winnow_args::warn::Deprecation::new(#message, #warn_at, #remove_at);
            &__DEPRECATION
        })
    }
}

/// The enum's `rename_all`, `run`, `run_async` and `multicall`.
fn enum_options(input: &DeriveInput, options: &mut EnumOptions) -> common::Result<Case> {
    let mut case = Case::Kebab;
    for attr in common::ours_attrs(input) {
        for item in &attr.meta {
            match common::item_name(item).as_str() {
                "spec" => {
                    spec_item(item)?;
                }
                "verbatim_doc_comment" => {}
                "multicall" => options.multicall = true,
                "run" | "run_async" => {
                    let run = if common::item_name(item) == "run" {
                        Runs::Sync
                    } else {
                        Runs::Async
                    };
                    if options.runs.replace(run).is_some() {
                        return Err(error(item.name.span(), "`run` or `run_async`, once"));
                    }
                }
                "rename_all" => {
                    let (text, span) = str_literal(item)?;
                    case = match text.as_str() {
                        "kebab-case" => Case::Kebab,
                        "lowercase" => Case::Lower,
                        "UPPERCASE" => Case::Upper,
                        "snake_case" => Case::Snake,
                        "verbatim" => Case::Verbatim,
                        _ => {
                            return Err(error(
                                span,
                                "expected \"kebab-case\", \"lowercase\", \"UPPERCASE\", \"snake_case\" or \"verbatim\"",
                            ))
                        }
                    };
                }
                _ => {
                    return Err(error(
                        item.name.span(),
                        "expected `rename_all`, `run`, `run_async`, `multicall` or `spec`",
                    ))
                }
            }
        }
    }
    Ok(case)
}

/// A doc comment as help: its first paragraph, and the whole of it.
fn docs(attrs: &[Attribute]) -> common::Result<(String, String)> {
    let verbatim = attrs
        .iter()
        .filter(|a| common::ours(a))
        .flat_map(|a| a.meta.iter())
        .any(|item| common::item_name(item) == "verbatim_doc_comment");
    let mut text = Vec::new();
    for attr in attrs.iter().filter(|a| a.path == "doc") {
        for item in &attr.meta {
            if let Some(value) = &item.value {
                if let Some((line, _)) = common::literal_string(value) {
                    text.push(line);
                }
            }
        }
    }
    let lines = text
        .into_iter()
        .map(|line| line.strip_prefix(' ').unwrap_or(&line).trim_end().to_owned());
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
    Ok((short, long))
}

/// A variant's spellings, checked for duplicates, and its help.
fn variant_names(
    variant: &Variant,
    seen: &mut Vec<(String, Ident)>,
    case: Case,
) -> common::Result<Info> {
    let holds_type = !matches!(variant.fields, Fields::Unit);
    let named = matches!(variant.fields, Fields::Named(_));
    let (mut name, mut alias, mut hidden) = (None, Vec::new(), Vec::new());
    let mut hide = false;
    let mut help = None;
    let mut about_constant = None;
    let mut deprecation = None;
    let mut stated_spec = None;
    for attr in variant.attrs.iter().filter(|a| common::ours(a)) {
        for item in &attr.meta {
            if deprecation_option(item, &mut deprecation)? {
                continue;
            }
            match common::item_name(item).as_str() {
                "name" => name = Some(str_literal(item)?.0),
                "alias" => alias.extend(aliases(item)?),
                "alias_hidden" => hidden.extend(aliases(item)?),
                "hide" => hide = true,
                "help" => match const_text(item) {
                    (_, Some(text)) => help = Some(text),
                    (tokens, None) => about_constant = Some(tokens),
                },
                "long_help" => {
                    str_literal(item)?;
                }
                "surface" if !named => {
                    str_literal(item)?;
                }
                "available_if" if !named => {
                    aliases(item)?;
                }
                "verbatim_doc_comment" if !holds_type => {}
                "spec" => {
                    stated_spec = Some(spec_item(item)?);
                    if !holds_type {
                        return Err(error(
                            item.name.span(),
                            "`spec` names the type a variant holds, and this one holds none",
                        ));
                    }
                }
                _ if named => {}
                _ => {
                    return Err(error(
                        item.name.span(),
                        "expected `name`, `alias`, `alias_hidden`, `hide`, `help`, `long_help`, `surface`, \
                         `available_if` or `deprecated`; a command's options, such as `validate`, go on a \
                         variant with fields or on the struct it holds",
                    ))
                }
            }
        }
    }
    let ident = &variant.ident;
    let shown = alias.len();
    let names = std::iter::once(name.unwrap_or_else(|| case.apply(&ident.to_string())))
        .chain(alias)
        .chain(hidden)
        .collect::<Vec<_>>();
    for spelling in &names {
        if let Some((_, other)) = seen.iter().find(|(n, _)| n == spelling) {
            return Err(error(
                ident.span(),
                format!("`{spelling}` is already used by `{other}`"),
            ));
        }
        seen.push((spelling.clone(), ident.clone()));
    }
    let about = match help {
        Some(text) => text
            .split("\n\n")
            .next()
            .unwrap_or_default()
            .replace('\n', " "),
        None => docs(&variant.attrs)?.0,
    };
    Ok(Info {
        names,
        shown,
        hide,
        about,
        about_constant,
        deprecation,
        stated_spec,
    })
}

/// `T` in `Box<T>`.
fn boxed(ty: &Type) -> Option<&Type> {
    let last = last_segment(ty)?;
    if last.ident == "Box" {
        inner(last)
    } else {
        None
    }
}

fn last_segment(ty: &Type) -> Option<&winnow_syn::ty::PathSegment> {
    match ty {
        Type::Path(path) => path.segments.last(),
        _ => None,
    }
}

fn inner(segment: &winnow_syn::ty::PathSegment) -> Option<&Type> {
    segment.args.first()
}

/// The `T` of an `#[arg(external)]` variant, `Other(Vec<T>)`.
fn external_variant(variant: &Variant) -> common::Result<Option<Type>> {
    let mut found = None;
    let mut others: Vec<&MetaItem> = Vec::new();
    for attr in variant.attrs.iter().filter(|a| common::ours(a)) {
        for item in &attr.meta {
            if common::item_name(item) == "external" && item.value.is_none() {
                found = Some(item);
            } else {
                others.push(item);
            }
        }
    }
    let Some(path) = found else {
        return Ok(None);
    };
    if let Some(other) = others.first() {
        return Err(common::Error::new_ranged(
            other.name.span(),
            item_end_span(other),
            "`external` takes no other option",
        ));
    }
    let words = match &variant.fields {
        Fields::Unnamed(fields) if fields.len() == 1 => {
            last_segment(&fields[0].ty)
                .filter(|s| s.ident == "Vec")
                .and_then(inner)
        }
        _ => None,
    };
    words.cloned().map(Some).ok_or_else(|| {
        error(
            path.name.span(),
            "an `external` variant holds the words in a `Vec`, as `Other(Vec<String>)`",
        )
    })
}

/// The struct a variant with named fields is parsed as.
fn variant_struct(
    input: &DeriveInput,
    variant: &Variant,
    info: &Info,
) -> common::Result<(Ident, TokenStream2, Option<String>, Option<TokenStream2>)> {
    let Fields::Named(fields) = &variant.fields else {
        unreachable!("called for a variant with named fields");
    };
    if !input.generics.params.is_empty() {
        return Err(error(
            variant.ident.span(),
            "a variant with fields in a generic enum is not supported: hold a struct that derives `Args`",
        ));
    }
    let name = format_ident!("__{}_{}", input.ident, variant.ident);
    let mut options: Vec<MetaItem> = Vec::new();
    let mut validate = None;
    for attr in variant.attrs.iter().filter(|a| common::ours(a)) {
        for item in &attr.meta {
            let key = common::item_name(item);
            match key.as_str() {
                "name" | "alias" | "alias_hidden" | "hide" | "deprecated"
                | "deprecated_warn_at" | "deprecated_remove_at" => {}
                "validate" if item.value.is_some() => {
                    if validate.is_some() {
                        return Err(error(item.name.span(), "`validate` is given twice"));
                    }
                    validate = item.value.clone();
                }
                "help" => options.push(MetaItem {
                    name: Ident::new("about", item.name.span()),
                    value: item.value.clone(),
                    span: item.span,
                }),
                "long_help" => options.push(MetaItem {
                    name: Ident::new("long_about", item.name.span()),
                    value: item.value.clone(),
                    span: item.span,
                }),
                _ => options.push(item.clone()),
            }
        }
    }
    let filed = filed(input)?;
    let stated = (info.stated_spec.is_none() && input.ident.to_string() != filed)
        .then(|| format!("__{}_{}", filed, variant.ident));
    if let Some(stated) = &stated {
        options.push(MetaItem {
            name: Ident::new("spec", variant.ident.span()),
            value: Some(quote!(#stated)),
            span: variant.ident.span(),
        });
    }
    let attrs: Vec<Attribute> = variant
        .attrs
        .iter()
        .filter(|a| a.path == "doc")
        .cloned()
        .collect();
    let mut attrs = attrs;
    attrs.push(Attribute {
        path: "arg".into(),
        meta: options,
        span: variant.span,
    });
    let derived = DeriveInput {
        span: variant.span,
        attrs,
        vis: TokenStream2::new(),
        ident: name.clone(),
        generics: Generics::default(),
        data: Data::Struct(Fields::Named(fields.clone())),
    };
    let args = crate::args::expand(&derived)?;
    let plain = fields.iter().map(|field: &Field| {
        let attrs = field.attrs.iter().filter(|a| a.path == "cfg").map(|attr| {
            let path = Ident::new(&attr.path, attr.span);
            let metas = attr.meta.iter().map(|item| {
                let name = &item.name;
                match item.value.as_ref().and_then(|v| v.clone().into_iter().next()) {
                    Some(TokenTree::Group(group)) => {
                        let inner = group.stream();
                        quote!(#name(#inner))
                    }
                    Some(_) => {
                        let value = item.value.as_ref().unwrap();
                        quote!(#name = #value)
                    }
                    None => quote!(#name),
                }
            });
            quote!(#[#path(#(#metas),*)])
        });
        let ident = field.ident.as_ref().expect("a named field");
        let ty = type_tokens(&field.ty);
        quote!(#(#attrs)* #ident: #ty)
    });
    let tokens = quote! {
        #[doc(hidden)]
        #[allow(non_camel_case_types)]
        struct #name { #(#plain),* }
        #args
    };
    Ok((name, tokens, stated, validate))
}

fn generic_param_tokens(param: &GenericParam, lifetimes: &std::collections::HashSet<String>) -> TokenStream2 {
    match param {
        GenericParam::Lifetime(l) => lifetime_tokens(l),
        GenericParam::Type { ident, bounds } => {
            if bounds.is_empty() {
                quote!(#ident)
            } else {
                let bounds = bounds.iter().map(|b| bound_tokens(b, lifetimes));
                quote!(#ident : #(#bounds)+*)
            }
        }
        GenericParam::Const { ident, ty } => {
            let ty = type_tokens(ty);
            quote!(const #ident : #ty)
        }
    }
}

/// Like `common::split_for_impl`, but restoring the apostrophe of lifetime
/// bounds that winnow-syn's frozen generics store as bare identifiers.
fn split_for_impl(g: &Generics) -> (TokenStream2, TokenStream2, TokenStream2) {
    let lifetimes = lifetime_names(Some(g));
    let mut decl = Vec::new();
    let mut args = Vec::new();
    for param in &g.params {
        decl.push(generic_param_tokens(param, &lifetimes));
        match param {
            GenericParam::Lifetime(l) => args.push(lifetime_tokens(l)),
            GenericParam::Type { ident, .. } | GenericParam::Const { ident, .. } => {
                args.push(quote!(#ident))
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
        .map(|wc| {
            wc.predicates
                .iter()
                .map(|p| where_predicate_tokens_with(p, &lifetimes))
                .collect()
        })
        .unwrap_or_default();
    (decl, args, where_clause_tokens(&predicates))
}

/// `Run` or `RunAsync` for an enum of subcommands.
fn run_impl(
    input: &DeriveInput,
    runs: Runs,
    held: &[(Ident, Type, bool)],
) -> TokenStream2 {
    if held.is_empty() {
        return quote!();
    }
    let name = &input.ident;
    let (_, ty_generics, _) = split_for_impl(&input.generics);
    let lifetimes = lifetime_names(Some(&input.generics));
    let params = input
        .generics
        .params
        .iter()
        .map(|p| generic_param_tokens(p, &lifetimes));
    let (the_trait, method) = match runs {
        Runs::Sync => (quote!(::winnow_args::run::Run), quote!(run)),
        Runs::Async => (quote!(::winnow_args::run::RunAsync), quote!(run_async)),
    };
    let bounds = held.iter().map(|(_, ty, _)| {
        let ty = type_tokens(ty);
        quote!(#ty : #the_trait<__C, Output = __O>)
    });
    let own_bounds = input
        .generics
        .where_clause
        .iter()
        .flat_map(|clause| clause.predicates.iter())
        .map(|p| where_predicate_tokens_with(p, &lifetimes));
    let arms = held.iter().map(|(ident, ty, is_boxed)| {
        let ty = type_tokens(ty);
        let command = match is_boxed {
            true => quote!(*__command),
            false => quote!(__command),
        };
        let call = quote!(<#ty as #the_trait<__C>>::#method(#command, __context));
        match runs {
            Runs::Sync => quote!(Self::#ident(__command) => #call,),
            Runs::Async => quote!(Self::#ident(__command) => #call.await,),
        }
    });
    let function = match runs {
        Runs::Sync => quote!(fn run(self, __context: __C) -> Self::Output),
        Runs::Async => quote!(async fn run_async(self, __context: __C) -> Self::Output),
    };
    quote! {
        #[automatically_derived]
        #[allow(clippy::future_not_send)]
        impl<#(#params,)* __C, __O> #the_trait<__C> for #name #ty_generics
        where
            #(#own_bounds,)*
            #(#bounds,)*
        {
            type Output = __O;

            #function {
                match self {
                    #(#arms)*
                }
            }
        }
    }
}

pub fn expand(input: &DeriveInput) -> common::Result<TokenStream2> {
    let Data::Enum(data) = &input.data else {
        return common::fail(
            input.span,
            "`Subcommand` can only be derived for enums",
        );
    };
    let mut options = EnumOptions::default();
    let case = enum_options(input, &mut options)?;
    let EnumOptions { runs, multicall } = options;
    let mut names: Vec<(String, Ident)> = Vec::new();
    let mut arms = Vec::new();
    let mut patterns = Vec::new();
    let mut negatives = Vec::new();
    let mut subs = Vec::new();
    let mut held: Vec<(Ident, Type, bool)> = Vec::new();
    let mut structs = Vec::new();
    let mut external: Option<(Ident, Type)> = None;
    let filed = filed(input)?;
    let identity = filed;

    for variant in data {
        let ident = &variant.ident;
        if let Some(ty) = external_variant(variant)? {
            if runs.is_some() {
                return Err(error(
                    ident.span(),
                    "`run` calls the type a variant holds, and an `external` variant holds words",
                ));
            }
            if external.replace((ident.clone(), ty)).is_some() {
                return Err(error(ident.span(), "one variant at most is `external`"));
            }
            continue;
        }
        let info = variant_names(variant, &mut names, case)?;
        let pattern = common::byte_patterns(info.names.iter().map(String::as_str));
        let primary = Literal::string(&info.names[0]);
        let fields_of = match &variant.fields {
            Fields::Named(_) => Some(variant_struct(input, variant, &info)?),
            _ => None,
        };
        let inner = match (&variant.fields, &fields_of) {
            (Fields::Unnamed(fields), _) if fields.len() == 1 => {
                let ty = &fields[0].ty;
                boxed(ty).unwrap_or(ty).clone()
            }
            (_, Some((name, ..))) => {
                let name = name.to_string();
                Type::Path(winnow_syn::ty::PathType {
                    leading_colon: false,
                    segments: vec![winnow_syn::ty::PathSegment {
                        ident: Ident::new(&name, ident.span()),
                        args: Vec::new(),
                    }],
                })
            }
            _ => Type::Path(winnow_syn::ty::PathType {
                leading_colon: false,
                segments: vec![winnow_syn::ty::PathSegment {
                    ident: ident.clone(),
                    args: Vec::new(),
                }],
            }),
        };
        let has_inner = match &variant.fields {
            Fields::Unnamed(fields) if fields.len() == 1 => true,
            Fields::Named(_) => true,
            _ => false,
        };
        if has_inner {
            for name in &info.names {
                let name = Literal::byte_string(name.as_bytes());
                let ty = type_tokens(&inner);
                negatives.push(quote!((#name, <#ty as ::winnow_args::Args>::NEGATIVE_FIRST)));
            }
        }
        let mut filed_as = None;
        let mut validate = None;
        if let Some((_, tokens, stated, check)) = fields_of {
            structs.push(tokens);
            filed_as = stated;
            validate = check;
            if runs.is_some() {
                return Err(error(
                    ident.span(),
                    "`run` calls the type a variant holds, and this variant has fields of its own",
                ));
            }
        }
        match &variant.fields {
            Fields::Unnamed(fields) if fields.len() == 1 => {
                let ty = &fields[0].ty;
                let is_boxed = boxed(ty).is_some();
                held.push((ident.clone(), inner.clone(), is_boxed));
            }
            Fields::Named(_) => {}
            _ if runs.is_some() => {
                return Err(error(
                    ident.span(),
                    "`run` calls the type a variant holds, and this variant holds none",
                ));
            }
            _ => {}
        }
        let unit_long_about = match has_inner {
            true => None,
            false => {
                let (doc, long_doc) = docs(&variant.attrs)?;
                Some(if doc == info.about {
                    long_doc
                } else {
                    info.about.clone()
                })
            }
        };
        let inner_tokens = type_tokens(&inner);
        let command = match has_inner {
            true => quote!(<#inner_tokens as ::winnow_args::Args>::HELP),
            false => {
                let (about, long_about) = match &info.about_constant {
                    Some(c) => {
                        let shown = quote!(::winnow_args::__text!(@expr #c));
                        (shown.clone(), shown)
                    }
                    None => (
                        common::text(&info.about),
                        common::text(unit_long_about.as_deref().unwrap_or_default()),
                    ),
                };
                quote!(&::winnow_args::help::Command {
                    about: #about,
                    long_about: #long_about,
                    help_flag: true,
                    help_short: true,
                    ..::winnow_args::help::Command::EMPTY
                })
            }
        };
        let about = match (&info.about_constant, has_inner, info.about.is_empty()) {
            (Some(c), _, _) => quote!(::winnow_args::__text!(@expr #c)),
            (None, true, true) => quote!(<#inner_tokens as ::winnow_args::Args>::HELP.about),
            _ => common::text(&info.about),
        };
        let shown = &info.names[1..=info.shown];
        let all = &info.names;
        let hide = info.hide;
        let deprecated = deprecation_tokens(info.deprecation.as_ref());
        subs.push(quote! {
            ::winnow_args::help::Sub {
                name: #primary,
                aliases: &[#(#shown),*],
                names: &[#(#all),*],
                command: #command,
                about: #about,
                hide: #hide,
                deprecated: #deprecated,
            }
        });
        let read_payload = quote! {
            |__item| match __item {
                Self::#ident(__read) => {
                    let _ = __read;
                }
                #[allow(unreachable_patterns)]
                _ => {}
            }
        };
        let parse = match &variant.fields {
            Fields::Unit => {
                let index = subs.len() - 1;
                quote! {
                    __wa::finish_with(
                        __input,
                        __globals,
                        <Self as ::winnow_args::Args>::HELP.subcommands[#index].command,
                    )
                    .map(|()| Self::#ident)
                }
            }
            Fields::Unnamed(fields) if fields.len() == 1 => {
                let ty = &fields[0].ty;
                let ty_tokens = type_tokens(ty);
                match boxed(ty) {
                    Some(inner) => {
                        let inner_tokens = type_tokens(inner);
                        quote! {
                            <#inner_tokens as ::winnow_args::Args>::parse_argv_with(__input, __globals)
                                .map(|v| Self::#ident(::std::boxed::Box::new(v)))
                                .inspect(#read_payload)
                        }
                    }
                    None => quote! {
                        <#ty_tokens as ::winnow_args::Args>::parse_argv_with(__input, __globals)
                            .map(Self::#ident)
                            .inspect(#read_payload)
                    },
                }
            }
            Fields::Named(named) => {
                let ty = &inner;
                let ty_tokens = type_tokens(ty);
                let names: Vec<_> = named.iter().map(|f| f.ident.as_ref().unwrap()).collect();
                let check = validate.as_ref().map(|path| {
                    quote! {
                        .and_then(|__built| {
                            (#path)(&__built)?;
                            ::core::result::Result::Ok(__built)
                        })
                    }
                });
                quote! {
                    <#ty_tokens as ::winnow_args::Args>::parse_argv_with(__input, __globals)
                        .map(|#ty_tokens { #(#names),* }| Self::#ident { #(#names),* })
                        #check
                }
            }
            _ => {
                return Err(error(
                    variant.span,
                    "a subcommand variant is a unit, holds one `Args` type or has named fields",
                ))
            }
        };
        let record = info.deprecation.as_ref().map(|_| {
            quote! {
                if let ::core::option::Option::Some(__deprecation) = #deprecated {
                    __wa::deprecated_command(__name, __deprecation);
                }
            }
        });
        arms.push(quote!(#pattern => { #record (#parse).map_err(|e| e.within(#primary)) },));
        patterns.push(pattern);
        let _ = filed_as;
    }
    let (about_text, long_about_text) = docs(&input.attrs)?;
    let about = common::text(&about_text);
    let long_about = common::text(&long_about_text);

    let has_external = external.is_some();
    let (external_const, external_arm, external_word) = match &external {
        Some((ident, ty)) => {
            let ty = type_tokens(ty);
            (
                quote!(const EXTERNAL: bool = true;),
                quote! {
                    _ => __wa::external::<#ty>(__name, __input, "<COMMAND>").map(Self::#ident),
                },
                quote! {
                    if !__word.after_separator {
                        return <Self as __wa::Subcommand>::parse_subcommand(
                            &**__word.value, __input, __globals,
                        );
                    }
                },
            )
        }
        None => (
            quote!(),
            quote! {
                _ => ::core::result::Result::Err(__wa::Error::unexpected_arg(
                    __input.offset(),
                    ::std::string::String::from_utf8_lossy(__name),
                )),
            },
            quote!(),
        ),
    };
    let has_body = match patterns.is_empty() {
        true => quote!(false),
        false => quote!(matches!(__name, #(#patterns)|*)),
    };
    let negative_first = (!negatives.is_empty()).then(|| {
        quote! {
            const NEGATIVE_FIRST: &'static [(&'static [u8], bool)] = &[#(#negatives),*];
        }
    });
    let name = &input.ident;
    let (impl_generics, ty_generics, where_clause) = split_for_impl(&input.generics);
    let run_impl = runs.map(|runs| run_impl(input, runs, &held));
    let multicall = match multicall {
        true => quote!(true),
        false => quote!(false),
    };
    Ok(quote! {
        #(#structs)*
        #run_impl
        #[automatically_derived]
        impl #impl_generics ::winnow_args::Subcommand for #name #ty_generics #where_clause {
            const SPEC: &'static str = #identity;
            #external_const

            #[inline]
            fn has(__name: &[u8]) -> bool {
                #has_body
            }

            #negative_first

            fn parse_subcommand(
                __name: &[u8],
                __input: &mut ::winnow_args::Argv<'_>,
                __globals: &mut dyn ::winnow_args::Globals,
            ) -> ::core::result::Result<Self, ::winnow_args::Error> {
                use ::winnow_args::__private as __wa;
                match __name {
                    #(#arms)*
                    #external_arm
                }
            }
        }

        #[automatically_derived]
        impl #impl_generics ::winnow_args::Args for #name #ty_generics #where_clause {
            const SPEC: &'static str = #identity;

            #[inline(never)]
            fn help_data() -> &'static ::winnow_args::help::Command {
                <Self as ::winnow_args::Args>::HELP
            }

            const HELP: &'static ::winnow_args::help::Command = &::winnow_args::help::Command {
                about: #about,
                long_about: #long_about,
                subcommands: &[#(#subs),*],
                subcommand_required: true,
                help_flag: true,
                help_short: true,
                multicall: #multicall,
                external_subcommands: #has_external,
                ..::winnow_args::help::Command::EMPTY
            };

            fn parse_argv_with(
                __input: &mut ::winnow_args::Argv<'_>,
                __globals: &mut dyn ::winnow_args::Globals,
            ) -> ::core::result::Result<Self, ::winnow_args::Error> {
                use ::winnow_args::__private as __wa;
                let __help = <Self as ::winnow_args::Args>::HELP;
                loop {
                    if __input.is_empty() {
                        return ::core::result::Result::Err(
                            __wa::Error::missing_subcommand(__input.offset()),
                        );
                    }
                    let __arg = __wa::arg(__input)?;
                    match __arg {
                        __wa::Arg::Word(__word) => {
                            if <Self as __wa::Subcommand>::has(&**__word.value) {
                                return <Self as __wa::Subcommand>::parse_subcommand(
                                    &**__word.value, __input, __globals,
                                );
                            }
                            if &**__word.value == b"help" {
                                return ::core::result::Result::Err(__wa::help_word(__help, __input));
                            }
                            #external_word
                        }
                        __wa::Arg::Long(_) | __wa::Arg::Short(_)
                            if __globals.bind(&__arg, __input)? =>
                        {
                            continue;
                        }
                        __wa::Arg::Long(__flag) if __flag.name == b"help" => {
                            return ::core::result::Result::Err(__wa::Error::help(__help, true));
                        }
                        __wa::Arg::Short(__flag) if __flag.letter == 'h' => {
                            return ::core::result::Result::Err(__wa::Error::help(__help, false));
                        }
                        _ => {}
                    }
                    return ::core::result::Result::Err(__arg.unexpected());
                }
            }
        }
    })
}
