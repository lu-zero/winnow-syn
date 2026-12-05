// Ordinary syn client code.  `same_source.rs` includes it twice: once with
// `syn` naming real syn, and once with it naming this crate.  Results are
// strings, because each copy has its own types.

use proc_macro2::{Group, Literal, Punct, Span, TokenStream, TokenTree};
use quote::{quote, ToTokens};
use syn::ext::IdentExt;
use syn::parse::{Parse, ParseStream, Parser};
use syn::punctuated::{Pair, Punctuated};
use syn::{
    braced, bracketed, parenthesized, parse_quote, parse_quote_spanned, token, Error, Ident,
    Lifetime, Lit, LitBool, LitByte, LitByteStr, LitCStr, LitChar, LitFloat, LitInt, LitStr,
    Result, Token,
};

/// The span of every token, because spans cannot be compared directly.
fn spans(tokens: TokenStream) -> String {
    let mut out = String::new();
    for token in tokens {
        out += &format!("{:?};", token.span());
        if let TokenTree::Group(group) = token {
            out += &format!("({})", spans(group.stream()));
        }
    }
    out
}

fn show(value: impl ToTokens) -> String {
    let tokens = value.into_token_stream();
    format!("{tokens:?}")
}

/// Every span of an error, but not its text.
fn show_error(error: Error) -> String {
    let each: Vec<_> = (&error).into_iter().map(|e| format!("{:?}", e.span())).collect();
    let tokens = spans(error.to_compile_error());
    format!("error {:?} {each:?} {tokens}", error.span())
}

fn show_result<T>(result: Result<T>, show: impl FnOnce(T) -> String) -> String {
    result.map_or_else(show_error, show)
}

// ---- a small attribute-like grammar ----

struct Arg {
    name: Ident,
    value: Value,
}

enum Value {
    Flag,
    Lit(Token![=], Lit),
    List(token::Paren, Punctuated<Arg, Token![,]>),
    Names(token::Bracket, Punctuated<Ident, Token![|]>),
    Block(token::Brace, TokenStream),
}

impl Parse for Arg {
    fn parse(input: ParseStream) -> Result<Self> {
        let name = input.call(Ident::parse_any)?;
        let content;
        let value = if input.peek(Token![=]) {
            if input.peek2(Ident) && input.fork().parse::<Token![=]>().is_ok() {
                return Err(Error::new_spanned(&name, "no names").tap(input.error("here")));
            }
            Value::Lit(input.parse()?, input.parse()?)
        } else if input.peek(token::Paren) {
            let paren = parenthesized!(content in input);
            Value::List(paren, content.parse_terminated(Arg::parse, Token![,])?)
        } else if input.peek(token::Bracket) {
            let bracket = bracketed!(content in input);
            Value::Names(bracket, Punctuated::parse_separated_nonempty(&content)?)
        } else if input.peek(token::Brace) {
            let brace = braced!(content in input);
            Value::Block(brace, content.parse()?)
        } else {
            Value::Flag
        };
        Ok(Arg { name, value })
    }
}

trait Tap {
    fn tap(self, other: Error) -> Error;
}

impl Tap for Error {
    fn tap(mut self, other: Error) -> Error {
        self.combine(other);
        self
    }
}

impl ToTokens for Arg {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        self.name.to_tokens(tokens);
        match &self.value {
            Value::Flag => {}
            Value::Lit(eq, lit) => {
                eq.to_tokens(tokens);
                lit.to_tokens(tokens);
            }
            Value::List(paren, list) => paren.surround(tokens, |t| list.to_tokens(t)),
            Value::Names(bracket, list) => bracket.surround(tokens, |t| list.to_tokens(t)),
            Value::Block(brace, block) => brace.surround(tokens, |t| block.to_tokens(t)),
        }
    }
}

pub fn args(tokens: TokenStream) -> String {
    let parser = Punctuated::<Arg, Token![,]>::parse_terminated;
    show_result(parser.parse2(tokens), show)
}

// ---- tokens ----

macro_rules! each_token {
    ($input:ident; $($token:tt)*) => {
        [$({
            let parser = |input: ParseStream| {
                let peeked = input.peek(Token![$token]);
                let optional: Option<Token![$token]> = input.fork().parse()?;
                let token: Token![$token] = input.parse()?;
                let made = Token![$token](Span::call_site());
                let default = <Token![$token]>::default();
                Ok(format!(
                    "{peeked} {} {} {} {}",
                    optional.is_some(), show(token), show(made), show(default),
                ))
            };
            let source = stringify!($token);
            (source, show_result(parser.parse2($input(source)), |s| s))
        }),*]
    };
}

/// Parses each token from `input` applied to its own text.
pub fn tokens(input: &dyn Fn(&str) -> TokenStream) -> Vec<(&'static str, String)> {
    each_token!(input;
        abstract as async auto await become box break const continue crate default do
        dyn else enum extern final fn for if impl in let loop macro match mod move mut
        override priv pub raw ref return safe Self self static struct super trait try
        type typeof union unsafe unsized use virtual where while yield & && &= @ ^ ^= :
        , $ . .. ... ..= = == => >= > <- <= < - -= != ! | |= || :: % %= + += # ? -> ; <<
        <<= >> >>= / /= * *= ~ _
    )
    .into()
}

pub fn token_fields(input: TokenStream) -> String {
    let parser = |input: ParseStream| {
        let eq: Token![=] = input.parse()?;
        let arrow: Token![->] = input.parse()?;
        let kw: Token![fn] = input.parse()?;
        let underscore: Token![_] = input.parse()?;
        let self_value: Token![self] = input.parse()?;
        let content;
        let paren = parenthesized!(content in input);
        let _: TokenStream = content.parse()?;
        Ok(format!(
            "{:?} {:?} {:?} {:?} {:?} {:?} {}",
            eq.span, arrow.spans, kw.span, underscore.span, paren.span.open(),
            paren.span.close(), Ident::from(self_value),
        ))
    };
    show_result(parser.parse2(input), |s| s)
}

// ---- literals, lifetimes and identifiers ----

fn show_lit(lit: Lit) -> String {
    let value = match &lit {
        Lit::Str(l) => format!("str {:?}", l.value()),
        Lit::ByteStr(l) => format!("bstr {:?}", l.value()),
        Lit::CStr(l) => format!("cstr {:?}", l.value()),
        Lit::Byte(l) => format!("byte {:?}", l.value()),
        Lit::Char(l) => format!("char {:?}", l.value()),
        Lit::Int(l) => format!(
            "int {l} {} {:?}", l.base10_digits(), l.base10_parse::<u64>().map_err(show_error),
        ),
        Lit::Float(l) => format!("float {l} {}", l.base10_digits()),
        Lit::Bool(l) => format!("bool {}", l.value),
        _ => "verbatim".to_owned(),
    };
    format!("{value} suffix={:?} {:?} {}", lit.suffix(), lit.span(), show(&lit))
}

pub fn lit(input: TokenStream) -> String {
    show_result(syn::parse2::<Lit>(input), show_lit)
}

pub fn lit_peeks(input: TokenStream) -> String {
    let parser = |input: ParseStream| {
        let peeks = [
            input.peek(Lit), input.peek(LitStr), input.peek(LitByteStr), input.peek(LitCStr),
            input.peek(LitByte), input.peek(LitChar), input.peek(LitInt), input.peek(LitFloat),
            input.peek(LitBool),
        ];
        let _: TokenStream = input.parse()?;
        Ok(format!("{peeks:?}"))
    };
    show_result(parser.parse2(input), |s| s)
}

pub fn built() -> Vec<String> {
    let at = Span::call_site();
    let mut lifetime = Lifetime::new("'a", at);
    lifetime.set_span(at);
    let punctuated: Punctuated<Ident, Token![,]> = parse_quote!(a, b,);
    let lit: LitInt = parse_quote_spanned!(at=> 7u8);
    let boxed: Box<Ident> = parse_quote!(boxed);
    let raw: Ident = parse_quote!(r#type);
    vec![
        show(LitStr::new("a\"\n\u{1f600}", at)),
        LitStr::new("a\"\n\u{1f600}", at).value(),
        show(LitByteStr::new(b"a\xff\"", at)),
        format!("{:?}", LitCStr::new(c"a\xff", at).value()),
        format!("{:?}", LitByte::new(b'\'', at).value()),
        format!("{:?}", LitChar::new('"', at).value()),
        format!("{:?}", LitChar::new('\'', at).value()),
        show(LitInt::new("-1_0u8", at)),
        LitInt::new("-1_0u8", at).base10_digits().to_owned(),
        show(LitFloat::new("1_0.5e1f32", at)),
        show(LitBool::new(true, at)),
        show(&lifetime),
        format!("{lifetime} {}", lifetime == Lifetime::new("'a", at)),
        format!("{} {}", show(&punctuated), punctuated.trailing_punct()),
        show(lit),
        show(boxed),
        format!("{} {}", raw, raw.unraw()),
    ]
}

/// Parses the contents of a string literal.
pub fn in_string(input: TokenStream) -> String {
    let parsed = syn::parse2::<LitStr>(input).and_then(|s| s.parse_with(
        Punctuated::<Arg, Token![,]>::parse_terminated,
    ));
    show_result(parsed, show)
}

pub fn from_str(source: &str) -> String {
    let parsed = syn::parse_str::<Ident>(source);
    parsed.map_or_else(|_| "error".to_owned(), |ident| ident.to_string())
}

// ---- errors ----

pub fn errors(input: TokenStream) -> Vec<String> {
    let mut error = Error::new_spanned(&input, "first");
    error.extend([Error::new(Span::call_site(), "second"), Error::new_spanned(quote!(), "third")]);
    vec![
        error.to_string(),
        error.clone().into_iter().map(|e| e.to_string()).collect::<Vec<_>>().join(","),
        error.to_compile_error().to_string(),
        show_error(error),
    ]
}

// ---- Punctuated ----

type List = Punctuated<u8, Token![,]>;

fn show_list(list: &List) -> String {
    let pairs = |pair: Pair<&u8, &Token![,]>| (**pair.value(), pair.punct().is_some());
    format!(
        "{:?} {:?} {:?} first={:?} last={:?} get={:?} len={} {} {} {}",
        list.iter().rev().collect::<Vec<_>>(),
        list.pairs().map(pairs).collect::<Vec<_>>(),
        list.pairs().rev().map(pairs).collect::<Vec<_>>(),
        list.first(), list.last(), list.get(1), list.len(),
        list.is_empty(), list.trailing_punct(), list.empty_or_trailing(),
    )
}

/// Applies one operation for each byte.
pub fn punctuated(ops: &[u8]) -> Vec<String> {
    let mut list = List::new();
    let mut log = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        let value = i as u8;
        let comma = <Token![,]>::default();
        let note = match op % 14 {
            0 | 1 => { list.push(value); String::new() }
            2 if list.empty_or_trailing() => { list.push_value(value); String::new() }
            3 if !list.empty_or_trailing() => { list.push_punct(comma); String::new() }
            4 => format!("{:?}", list.pop()),
            5 => format!("{}", list.pop_punct().is_some()),
            6 => format!("{:?}", list.pop_pair().map(|p| p.into_tuple()).map(|(v, p)| (v, p.is_some()))),
            7 => { let at = usize::from(*op) % (list.len() + 1); list.insert(at, value); at.to_string() }
            8 => { list.extend([value, value]); String::new() }
            9 => { list.extend([Pair::Punctuated(value, comma), Pair::End(value)]); String::new() }
            10 => { for v in &mut list { *v = v.wrapping_add(1); } String::new() }
            11 => { list = list.into_pairs().collect(); String::new() }
            12 => { list = list.into_iter().collect(); String::new() }
            13 => {
                for mut pair in list.pairs_mut() { **pair.value_mut() ^= 1; }
                if let Some(last) = list.last_mut() { *last = value; }
                if let Some(first) = list.first_mut() { *first ^= 2; }
                if !list.is_empty() { list[0] ^= 4; }
                String::new()
            }
            _ => String::new(),
        };
        log.push(format!("{note} {}", show_list(&list.clone())));
    }
    log
}

// ---- random parser calls ----

fn step(input: ParseStream, op: u8, ops: &mut std::slice::Iter<u8>, log: &mut Vec<String>) -> Result<()> {
    log.push(format!(
        "{:?} {} {} {:?} {:?}", input.span(), input.is_empty(), input,
        [
            input.peek(Ident), input.peek(Ident::peek_any), input.peek(Lifetime), input.peek(Lit),
            input.peek(Token![=]), input.peek(Token![..=]), input.peek(Token![fn]),
            input.peek(Token![_]), input.peek(token::Paren), input.peek(token::Brace),
            input.peek2(Ident), input.peek2(Token![=]), input.peek2(token::Paren),
            input.peek2(Lifetime), input.peek3(Ident::peek_any), input.peek3(Lit),
            input.peek3(token::Bracket),
        ],
        input.error("").span(),
    ));
    let content;
    let value = match op % 20 {
        0 => show(input.parse::<Ident>()?),
        1 => show(input.call(Ident::parse_any)?),
        2 => show(input.parse::<Lifetime>()?),
        3 => show_lit(input.parse()?),
        4 => show(input.parse::<Token![=]>()?),
        5 => show(input.parse::<Token![..=]>()?),
        6 => show(input.parse::<Option<Token![fn]>>()?),
        7 => show(input.parse::<TokenTree>()?),
        8 => show(input.parse::<Group>()?),
        9 => show(input.parse::<Punct>()?),
        10 => show(input.parse::<Literal>()?),
        11 => {
            let paren = parenthesized!(content in input);
            run(&content, ops, log)?;
            format!("{:?}", paren.span.join())
        }
        12 => {
            let brace = braced!(content in input);
            run(&content, ops, log)?;
            format!("{:?}", brace.span.join())
        }
        13 => {
            bracketed!(content in input);
            run(&content, ops, log)?;
            String::new()
        }
        14 => {
            let fork = input.fork();
            show_result(run(&fork, ops, log), |()| String::new())
        }
        15 => show(input.parse::<Token![_]>()?),
        16 => show(input.call(Lifetime::parse_any)?),
        17 => show(Punctuated::<TokenTree, Token![,]>::parse_separated_nonempty(input)?),
        18 => show(input.parse::<LitInt>()?),
        _ => show(input.parse::<Box<TokenTree>>()?),
    };
    log.push(value);
    Ok(())
}

fn run(input: ParseStream, ops: &mut std::slice::Iter<u8>, log: &mut Vec<String>) -> Result<()> {
    while let Some(&op) = ops.next() {
        match op {
            // Leaves the group early, usually with tokens left over.
            240.. => return Ok(()),
            // Takes everything that is left.
            200.. => log.push(show(input.parse::<TokenStream>()?)),
            // Reports an error and continues after it.
            100.. => {
                if let Err(error) = step(input, op, ops, log) {
                    log.push(show_error(error));
                }
            }
            _ => step(input, op, ops, log)?,
        }
    }
    Ok(())
}

pub fn random(input: TokenStream, ops: &[u8]) -> Vec<String> {
    let mut log = Vec::new();
    let result = (|input: ParseStream| run(input, &mut ops.iter(), &mut log)).parse2(input);
    log.push(show_result(result, |()| "ok".to_owned()));
    log
}
