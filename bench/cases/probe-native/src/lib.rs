//! The macro of `../../probe.rs`, written with winnow-syn's own API instead of syn's.
//!
//! It accepts the same input and expands to the same code:
//!
//! ```text
//! options  = (option ("," option)* ","?)?
//! option   = "pub"? any-ident ":" kind ("{" (setting ";")* "}")?
//! kind     = "_" | "&" lifetime ident | "[" ident ("|" ident)* "]" | ident
//! setting  = "range" int (".." | "..=") int | "aliases" "(" strings ")" | "nested" "(" options ")"
//!          | "short" "=" char | "long" "=" string | "default" "=" literal | "hidden" "=" bool
//! ```

use proc_macro::TokenStream;
use proc_macro2::{Delimiter, Ident, Punct, Spacing, Span, TokenTree};
use quote::quote;
use winnow::combinator::{alt, eof, opt, repeat_till, separated, terminated};
use winnow::error::ModalError;
use winnow::prelude::*;
use winnow_syn::error::render;
use winnow_syn::grammar::{
    any_ident, braces, brackets, eq, ident, key, keyword, lifetime, list, lit, lit_bool, lit_char,
    lit_int, lit_str, parens, punct, Lifetime, Lit,
};
use winnow_syn::{token_vec, Result, SharedStr, SpanError, Tokens, P};

struct CliOption {
    public: bool,
    name: Ident,
    kind: Kind,
    settings: Vec<Setting>,
}

enum Kind {
    Flag,
    Value(Ident),
    Borrowed(Lifetime, Ident),
    OneOf(Vec<Ident>),
}

enum Setting {
    Short(char),
    Long(SharedStr),
    Aliases(Vec<SharedStr>),
    Default(Value),
    Range(usize, bool, usize),
    Hidden(bool),
    Nested(Vec<CliOption>),
}

enum Value {
    Str(SharedStr),
    Int(usize),
    /// Any other literal, of which only the suffix counts.
    Other(usize),
}

fn error(span: Span, message: impl Into<String>) -> SpanError {
    SpanError::new_owned(span, message).cut()
}

fn next_span(input: &Tokens<'_>) -> Span {
    input.first().map_or_else(Span::call_site, TokenTree::span)
}

fn option_list(input: &mut Tokens<'_>) -> Result<Vec<CliOption>> {
    list(option).parse_next(input)
}

fn option(input: &mut Tokens<'_>) -> Result<CliOption> {
    let public = opt(keyword("pub")).parse_next(input)?.is_some();
    let name = any_ident(input)?;
    P(':').context("`:`").parse_next(input)?;
    let kind = kind(input)?;
    let settings = opt(braces(settings)).parse_next(input)?.unwrap_or_default();
    Ok(CliOption {
        public,
        name,
        kind,
        settings,
    })
}

fn kind(input: &mut Tokens<'_>) -> Result<Kind> {
    if opt(keyword("_")).parse_next(input)?.is_some() {
        return Ok(Kind::Flag);
    }
    if let Some((lifetime, ty)) =
        opt((P('&'), lifetime, ident).map(|(_, lifetime, ty)| (lifetime, ty))).parse_next(input)?
    {
        return Ok(Kind::Borrowed(lifetime, ty));
    }
    if matches!(input.first(), Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Bracket)
    {
        return brackets(|input| separated(1.., ident, P('|')).parse_next(input))
            .map(Kind::OneOf)
            .parse_next(input);
    }
    ident(input).map(Kind::Value).map_err(|_| {
        error(
            next_span(input),
            "expected `_`, a type, a reference or `[a | b]`",
        )
    })
}

fn settings(input: &mut Tokens<'_>) -> Result<Vec<Setting>> {
    repeat_till(0.., terminated(setting, P(';').context("`;`")), eof)
        .map(|(settings, _): (Vec<_>, _)| settings)
        .parse_next(input)
}

fn setting(input: &mut Tokens<'_>) -> Result<Setting> {
    let name = key(input)?;
    match name.to_string().as_str() {
        "range" => {
            let start = int(input)?;
            let included = alt((punct("..=").map(|_| true), punct("..").map(|_| false)))
                .context("`..` or `..=`")
                .parse_next(input)?;
            Ok(Setting::Range(start, included, int(input)?))
        }
        "aliases" => parens(|input: &mut Tokens<'_>| list(lit_str).parse_next(input))
            .map(Setting::Aliases)
            .parse_next(input),
        "nested" => parens(option_list).map(Setting::Nested).parse_next(input),
        "short" => eq(lit_char).map(Setting::Short).parse_next(input),
        "long" => eq(lit_str).map(Setting::Long).parse_next(input),
        "default" => eq(value).map(Setting::Default).parse_next(input),
        "hidden" => eq(lit_bool).map(Setting::Hidden).parse_next(input),
        other => Err(error(name.span, format!("unknown setting `{other}`"))),
    }
}

fn int(input: &mut Tokens<'_>) -> Result<usize> {
    lit_int
        .verify_map(|literal| {
            let integer = literal.suffix().is_empty() || literal.suffix().starts_with(['i', 'u']);
            integer.then(|| literal.base10_parse().ok()).flatten()
        })
        .context("integer literal")
        .parse_next(input)
}

/// Any literal, `true`, `false` or a negative number.
fn value(input: &mut Tokens<'_>) -> Result<Value> {
    let span = next_span(input);
    let negative = opt(P('-')).parse_next(input)?.is_some();
    if negative {
        let Some(TokenTree::Literal(literal)) = input.first() else {
            return Err(error(span, "expected literal"));
        };
        if !literal
            .to_string()
            .starts_with(|c: char| c.is_ascii_digit())
        {
            return Err(error(span, "expected literal"));
        }
    }
    match (negative, lit(input)?) {
        (true, Lit::Int(int)) if int.base10_parse::<usize>().is_ok() => {
            Err(error(span, "invalid digit found in string"))
        }
        (true, lit) => Ok(Value::Other(lit.suffix().len())),
        (false, Lit::Str { value, .. }) => Ok(Value::Str(value)),
        (false, Lit::Int(int)) => Ok(int.base10_parse().map_or(Value::Other(0), Value::Int)),
        (false, Lit::Bool { .. }) => Ok(Value::Other(0)),
        (false, lit) => Ok(Value::Other(lit.suffix().len())),
    }
}

fn duplicates(options: &[CliOption], errors: &mut Vec<SpanError>) {
    for (i, option) in options.iter().enumerate() {
        if options[..i].iter().any(|other| other.name == option.name) {
            errors.push(error(option.name.span(), "this option is defined twice"));
        }
        for setting in &option.settings {
            if let Setting::Nested(nested) = setting {
                duplicates(nested, errors);
            }
        }
    }
}

/// A number that depends on everything that was parsed.
fn checksum(options: &[CliOption]) -> usize {
    let mut sum = options.len();
    for option in options {
        sum += option.name.to_string().trim_start_matches("r#").len();
        sum += usize::from(option.public);
        sum += match &option.kind {
            Kind::Flag => 1,
            Kind::Value(ty) => ty.to_string().len(),
            Kind::Borrowed(lifetime, ty) => {
                let apostrophe = Punct::new('\'', Spacing::Joint);
                let ident = &lifetime.ident;
                quote!(& #apostrophe #ident #ty).into_iter().count()
            }
            Kind::OneOf(names) => quote!(#(#names)|*).into_iter().count(),
        };
        for setting in &option.settings {
            sum += match setting {
                Setting::Short(short) => short.len_utf8(),
                Setting::Long(long) => long.len(),
                Setting::Aliases(aliases) => aliases.iter().map(|a| a.len()).sum(),
                Setting::Default(Value::Str(text)) => text.len(),
                Setting::Default(Value::Int(int)) => *int,
                Setting::Default(Value::Other(suffix)) => *suffix,
                Setting::Range(start, included, stop) => {
                    start + stop + if *included { 3 } else { 0 }
                }
                Setting::Hidden(hidden) => usize::from(*hidden),
                Setting::Nested(options) => checksum(options),
            };
        }
    }
    sum
}

fn expand(tokens: &[TokenTree]) -> std::result::Result<proc_macro2::TokenStream, Vec<SpanError>> {
    let options = terminated(option_list, eof.context("`,`"))
        .parse_next(&mut Tokens::new(tokens))
        .map_err(|error| vec![error])?;
    let mut errors = Vec::new();
    duplicates(&options, &mut errors);
    if !errors.is_empty() {
        return Err(errors);
    }
    let sum = checksum(&options);
    Ok(quote!(const _: usize = #sum;))
}

#[proc_macro]
pub fn options(input: TokenStream) -> TokenStream {
    match expand(&token_vec(input.into())) {
        Ok(output) => output.into(),
        Err(errors) => errors
            .iter()
            .map(|error| render(error).to_compile_error())
            .collect::<proc_macro2::TokenStream>()
            .into(),
    }
}
