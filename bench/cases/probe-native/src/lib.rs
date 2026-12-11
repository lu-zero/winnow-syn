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
use proc_macro2::{Delimiter, Ident, Span, TokenTree};
use quote::quote;
use winnow::combinator::{eof, opt, preceded, repeat_till, separated, terminated};
use winnow::error::ModalError;
use winnow::prelude::*;
use winnow::stream::Stream;
use winnow::token::any;
use winnow_syn::grammar::{
    any_ident, braces, brackets, eq, ident, key, list, lit_bool, lit_int, lit_str, parens,
    unquote_char,
};
use winnow_syn::error::render;
use winnow_syn::{ident_is, token_vec, Result, SharedStr, SpanError, Tokens, P};

struct CliOption {
    public: bool,
    name: Ident,
    kind: Kind,
    settings: Vec<Setting>,
}

enum Kind {
    Flag,
    Value(Ident),
    Borrowed(Vec<TokenTree>),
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
    let public = matches!(input.first(), Some(TokenTree::Ident(word)) if ident_is(word, "pub"));
    if public {
        input.next_token();
    }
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

/// `&` followed by the `'` of a lifetime.
fn is_reference(input: &Tokens<'_>) -> bool {
    matches!(&**input, [TokenTree::Punct(and), TokenTree::Punct(quote), ..]
        if and.as_char() == '&' && quote.as_char() == '\'')
}

fn kind(input: &mut Tokens<'_>) -> Result<Kind> {
    match input.first() {
        Some(TokenTree::Ident(word)) if ident_is(word, "_") => {
            input.next_token();
            Ok(Kind::Flag)
        }
        _ if is_reference(input) => (P('&'), P('\''), any_ident, ident)
            .take()
            .map(|tokens: &[TokenTree]| Kind::Borrowed(tokens.to_vec()))
            .parse_next(input),
        Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Bracket => {
            brackets(|input| separated(1.., ident, P('|')).parse_next(input))
                .map(Kind::OneOf)
                .parse_next(input)
        }
        _ => ident(input).map(Kind::Value).map_err(|_| {
            error(
                next_span(input),
                "expected `_`, a type, a reference or `[a | b]`",
            )
        }),
    }
}

fn settings(input: &mut Tokens<'_>) -> Result<Vec<Setting>> {
    repeat_till(0.., terminated(setting, P(';').context("`;`")), eof)
        .map(|(settings, _): (Vec<_>, _)| settings)
        .parse_next(input)
}

fn setting(input: &mut Tokens<'_>) -> Result<Setting> {
    let name = key(input)?;
    if name.is("range") {
        let start = int(input)?;
        let included = preceded((P('.'), P('.')), opt(P('=')))
            .context("`..` or `..=`")
            .parse_next(input)?
            .is_some();
        Ok(Setting::Range(start, included, int(input)?))
    } else if name.is("aliases") {
        parens(|input: &mut Tokens<'_>| list(lit_str).parse_next(input))
            .map(Setting::Aliases)
            .parse_next(input)
    } else if name.is("nested") {
        parens(option_list).map(Setting::Nested).parse_next(input)
    } else if name.is("short") {
        eq(character).map(Setting::Short).parse_next(input)
    } else if name.is("long") {
        eq(lit_str).map(Setting::Long).parse_next(input)
    } else if name.is("default") {
        eq(value).map(Setting::Default).parse_next(input)
    } else if name.is("hidden") {
        eq(lit_bool).map(Setting::Hidden).parse_next(input)
    } else {
        Err(error(name.span, format!("unknown setting `{name}`")))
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

fn character(input: &mut Tokens<'_>) -> Result<char> {
    any.verify_map(|token: &TokenTree| match token {
        TokenTree::Literal(literal) => unquote_char(&TokenTree::from(literal.clone()).into()),
        _ => None,
    })
    .context("character literal")
    .parse_next(input)
}

/// Any literal, `true`, `false` or a negative number.
fn value(input: &mut Tokens<'_>) -> Result<Value> {
    let span = next_span(input);
    let negative = opt(P('-')).parse_next(input)?.is_some();
    if !negative && opt(lit_bool).parse_next(input)?.is_some() {
        return Ok(Value::Other(0));
    }
    let Some(TokenTree::Literal(literal)) = input.first() else {
        return Err(error(span, "expected literal"));
    };
    let text = literal.to_string();
    let number = text.starts_with(|c: char| c.is_ascii_digit());
    if negative && !number {
        return Err(error(span, "expected literal"));
    }
    if text.starts_with(['"', 'r']) {
        return lit_str.map(Value::Str).parse_next(input);
    }
    let mut ahead = input.clone();
    let parsed = int(&mut ahead).ok();
    input.next_token();
    match parsed {
        Some(_) if negative => Err(error(span, "invalid digit found in string")),
        Some(int) => Ok(Value::Int(int)),
        // A float's suffix is `f32` or `f64`; a quoted literal's follows the quote.
        None if number => Ok(Value::Other(text.find('f').map_or(0, |at| text.len() - at))),
        None => {
            let end = text.rfind(['\'', '"', '#']).map_or(0, |at| at + 1);
            Ok(Value::Other(text.len() - end))
        }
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
            Kind::Borrowed(tokens) => quote!(#(#tokens)*).into_iter().count(),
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
