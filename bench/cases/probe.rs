//! Measures what `compat/` costs: `probe-syn` and `probe-compat` both build this file, and only
//! what `syn` names is different.  `probe-native` is the same macro written with winnow-syn.
//!
//! The macro does nothing useful.  It parses a list of options, using much of syn's parsing API,
//! and expands to a checksum of what it read.

use proc_macro::TokenStream;
use quote::{quote, ToTokens};
use syn::ext::IdentExt;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{
    braced, bracketed, parenthesized, parse_macro_input, parse_quote, token, Error, Ident,
    Lifetime, Lit, LitBool, LitChar, LitInt, LitStr, Result, Token,
};

struct Options {
    options: Punctuated<CliOption, Token![,]>,
}

/// `pub name: kind { short = 'n'; long = "name"; }`, where `pub` and the braces are optional.
struct CliOption {
    public: Option<Token![pub]>,
    name: Ident,
    _colon: Token![:],
    kind: Kind,
    settings: Vec<Setting>,
}

enum Kind {
    Flag,
    Value(Ident),
    Borrowed(Token![&], Lifetime, Ident),
    OneOf(Punctuated<Ident, Token![|]>),
}

enum Setting {
    Short(LitChar),
    Long(LitStr),
    Aliases(Punctuated<LitStr, Token![,]>),
    Default(Lit),
    Range(LitInt, RangeEnd, LitInt),
    Hidden(LitBool),
    Nested(Options),
}

enum RangeEnd {
    Included(Token![..=]),
    Excluded(Token![..]),
}

impl Parse for Options {
    fn parse(input: ParseStream) -> Result<Self> {
        let options = input.parse_terminated(CliOption::parse, Token![,])?;
        let mut errors: Option<Error> = None;
        for (i, option) in options.iter().enumerate() {
            if options
                .iter()
                .take(i)
                .any(|other| other.name == option.name)
            {
                let error = Error::new_spanned(&option.name, "this option is defined twice");
                match &mut errors {
                    Some(errors) => errors.combine(error),
                    None => errors = Some(error),
                }
            }
        }
        match errors {
            Some(errors) => Err(errors),
            None => Ok(Options { options }),
        }
    }
}

impl Parse for CliOption {
    fn parse(input: ParseStream) -> Result<Self> {
        let public = input.parse()?;
        let name = input.call(Ident::parse_any)?;
        let colon = input.parse()?;
        let kind = input.parse()?;
        let mut settings = Vec::new();
        if input.peek(token::Brace) {
            let content;
            braced!(content in input);
            while !content.is_empty() {
                settings.push(content.parse()?);
                content.parse::<Token![;]>()?;
            }
        }
        Ok(CliOption {
            public,
            name,
            _colon: colon,
            kind,
            settings,
        })
    }
}

impl Parse for Kind {
    fn parse(input: ParseStream) -> Result<Self> {
        if input.peek(Token![_]) {
            input.parse::<Token![_]>()?;
            Ok(Kind::Flag)
        } else if input.peek(Token![&]) && input.peek2(Lifetime) {
            Ok(Kind::Borrowed(
                input.parse()?,
                input.parse()?,
                input.parse()?,
            ))
        } else if input.peek(token::Bracket) {
            let content;
            bracketed!(content in input);
            let names = Punctuated::parse_separated_nonempty(&content)?;
            Ok(Kind::OneOf(names))
        } else if input.peek(Ident) {
            input.parse().map(Kind::Value)
        } else {
            Err(input.error("expected `_`, a type, a reference or `[a | b]`"))
        }
    }
}

impl Parse for Setting {
    fn parse(input: ParseStream) -> Result<Self> {
        let name = input.call(Ident::parse_any)?;
        if name == "range" {
            let start = input.parse()?;
            let end = if input.peek(Token![..=]) {
                RangeEnd::Included(input.parse()?)
            } else {
                RangeEnd::Excluded(input.parse()?)
            };
            return Ok(Setting::Range(start, end, input.parse()?));
        }
        if name == "aliases" || name == "nested" {
            let content;
            parenthesized!(content in input);
            return Ok(if name == "aliases" {
                Setting::Aliases(Punctuated::parse_terminated(&content)?)
            } else {
                Setting::Nested(content.parse()?)
            });
        }
        input.parse::<Token![=]>()?;
        match name.to_string().as_str() {
            "short" => input.parse().map(Setting::Short),
            "long" => input.parse().map(Setting::Long),
            "default" => input.parse().map(Setting::Default),
            "hidden" => input.parse().map(Setting::Hidden),
            other => Err(Error::new(
                name.span(),
                format!("unknown setting `{other}`"),
            )),
        }
    }
}

impl Options {
    /// A number that depends on everything that was parsed.
    fn checksum(&self) -> Result<usize> {
        let mut sum = self.options.len();
        for option in &self.options {
            sum += option.name.unraw().to_string().len();
            sum += usize::from(option.public.is_some());
            sum += match &option.kind {
                Kind::Flag => 1,
                Kind::Value(ty) => ty.to_string().len(),
                Kind::Borrowed(and, lifetime, ty) => quote!(#and #lifetime #ty).into_iter().count(),
                Kind::OneOf(names) => names.to_token_stream().into_iter().count(),
            };
            for setting in &option.settings {
                sum += match setting {
                    Setting::Short(short) => short.value().len_utf8(),
                    Setting::Long(long) => long.value().len(),
                    Setting::Aliases(aliases) => aliases.iter().map(|a| a.value().len()).sum(),
                    Setting::Default(Lit::Str(text)) => text.value().len(),
                    Setting::Default(Lit::Int(int)) => int.base10_parse()?,
                    Setting::Default(lit) => lit.suffix().len(),
                    Setting::Range(start, end, stop) => {
                        let extra = match end {
                            RangeEnd::Included(dots) => dots.spans.len(),
                            RangeEnd::Excluded(_) => 0,
                        };
                        start.base10_parse::<usize>()? + stop.base10_parse::<usize>()? + extra
                    }
                    Setting::Hidden(hidden) => usize::from(hidden.value),
                    Setting::Nested(options) => options.checksum()?,
                };
            }
        }
        Ok(sum)
    }
}

#[proc_macro]
pub fn options(input: TokenStream) -> TokenStream {
    let options = parse_macro_input!(input as Options);
    match options.checksum() {
        Ok(sum) => {
            let sum: LitInt = parse_quote!(#sum);
            quote!(const _: usize = #sum;).into()
        }
        Err(error) => error.into_compile_error().into(),
    }
}
