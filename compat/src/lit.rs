use std::ffi::{CStr, CString};
use std::fmt::{self, Display};
use std::str::FromStr;

use proc_macro2::{Group, Literal, Punct, Span, TokenStream, TokenTree};
use quote::{ToTokens, TokenStreamExt};
use winnow::combinator::alt;
use winnow::Parser as _;

use crate::buffer::{self, Input, TokenError};
use crate::parse::{Parse, ParseStream, Parser};
use crate::token::{Token, TokenMarker};
use crate::{Error, Ident, Result};

/// Any literal.
#[derive(Clone)]
#[non_exhaustive]
pub enum Lit {
    /// `"..."`
    Str(LitStr),
    /// `b"..."`
    ByteStr(LitByteStr),
    /// `c"..."`
    CStr(LitCStr),
    /// `b'.'`
    Byte(LitByte),
    /// `'.'`
    Char(LitChar),
    /// `1` or `1u8`
    Int(LitInt),
    /// `1.0` or `1e3`
    Float(LitFloat),
    /// `true` or `false`
    Bool(LitBool),
    /// A literal of no other kind.
    Verbatim(Literal),
}

/// A literal token, and its text split into value and suffix.
#[derive(Clone)]
struct Repr {
    token: Literal,
    /// The quoted text with its prefix and quotes, or the base 10 digits.
    value: Box<str>,
    suffix: Box<str>,
}

impl Repr {
    /// Splits a quoted literal after its closing quote.
    fn quoted(token: Literal, text: &str) -> Self {
        let close = text.rfind(['"', '\'']).map_or(text.len(), |at| at + 1);
        let hashes = text[close..].bytes().take_while(|&b| b == b'#').count();
        let (value, suffix) = text.split_at(close + hashes);
        Self {
            value: value.into(),
            suffix: suffix.into(),
            token,
        }
    }
}

macro_rules! define_literal {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone)]
        pub struct $name {
            repr: Box<Repr>,
        }

        impl $name {
            fn from_repr(repr: Repr) -> Self {
                Self {
                    repr: Box::new(repr),
                }
            }

            /// Where the literal is.
            pub fn span(&self) -> Span {
                self.repr.token.span()
            }

            /// Moves the literal to `span`.
            pub fn set_span(&mut self, span: Span) {
                self.repr.token.set_span(span);
            }

            /// The suffix, or an empty string.
            pub fn suffix(&self) -> &str {
                &self.repr.suffix
            }

            /// The literal as a token.
            pub fn token(&self) -> Literal {
                self.repr.token.clone()
            }
        }

        impl ToTokens for $name {
            fn to_tokens(&self, tokens: &mut TokenStream) {
                tokens.append(self.token());
            }
        }
    };
}

macro_rules! define_quoted_literal {
    ($(#[$doc:meta])* $name:ident, $value:ty, $constructor:ident) => {
        define_literal!($(#[$doc])* $name);

        impl $name {
            /// A literal with this value and no suffix.
            pub fn new(value: $value, span: Span) -> Self {
                let mut token = Literal::$constructor(value);
                token.set_span(span);
                let text = token.to_string();
                Self::from_repr(Repr::quoted(token, &text))
            }
        }
    };
}

define_quoted_literal!(
    /// A string literal: `"..."`.
    LitStr,
    &str,
    string
);
define_quoted_literal!(
    /// A byte string literal: `b"..."`.
    LitByteStr,
    &[u8],
    byte_string
);
define_quoted_literal!(
    /// A C string literal: `c"..."`.
    LitCStr,
    &CStr,
    c_string
);
define_quoted_literal!(
    /// A byte literal: `b'.'`.
    LitByte,
    u8,
    byte_character
);
define_quoted_literal!(
    /// A character literal: `'.'`.
    LitChar,
    char,
    character
);
define_literal!(
    /// An integer literal: `1` or `1u8`.
    LitInt
);
define_literal!(
    /// A float literal: `1.0` or `1e3`.
    LitFloat
);

/// A boolean literal: `true` or `false`.
#[derive(Clone)]
pub struct LitBool {
    /// The value.
    pub value: bool,
    /// Where the literal is.
    pub span: Span,
}

const VALID: &str = "a literal token is always valid Rust";

impl LitStr {
    /// The string.
    pub fn value(&self) -> String {
        String::from_utf8(unquote(&self.repr.value)).expect(VALID)
    }

    /// Parses the contents of the string, all at this literal's span.
    pub fn parse<T: Parse>(&self) -> Result<T> {
        self.parse_with(T::parse)
    }

    /// Like [`parse`](Self::parse), with a parser function.
    pub fn parse_with<F: Parser>(&self, parser: F) -> Result<F::Output> {
        let span = self.span();
        let tokens = TokenStream::from_str(&self.value()).map_err(|e| Error::new(span, e))?;
        let value = parser.__parse_scoped(span, respan(tokens, span))?;
        if !self.suffix().is_empty() {
            let message = format!("unexpected suffix `{}` on string literal", self.suffix());
            return Err(Error::new(span, message));
        }
        Ok(value)
    }
}

fn respan(tokens: TokenStream, span: Span) -> TokenStream {
    tokens
        .into_iter()
        .map(|mut token| {
            if let TokenTree::Group(group) = &token {
                token = Group::new(group.delimiter(), respan(group.stream(), span)).into();
            }
            token.set_span(span);
            token
        })
        .collect()
}

impl LitByteStr {
    /// The bytes.
    pub fn value(&self) -> Vec<u8> {
        unquote(&self.repr.value)
    }
}

impl LitCStr {
    /// The string.
    pub fn value(&self) -> CString {
        CString::new(unquote(&self.repr.value)).expect(VALID)
    }
}

impl LitByte {
    /// The byte.
    pub fn value(&self) -> u8 {
        unquote(&self.repr.value)[0]
    }
}

impl LitChar {
    /// The character.
    pub fn value(&self) -> char {
        let text = String::from_utf8(unquote(&self.repr.value)).expect(VALID);
        text.chars().next().expect(VALID)
    }
}

impl LitInt {
    /// A literal from its text.
    ///
    /// # Panics
    ///
    /// If `repr` is not an integer literal.
    pub fn new(repr: &str, span: Span) -> Self {
        match parse_number(repr, span) {
            Some(Lit::Int(lit)) => lit,
            _ => panic!("not an integer literal: `{repr}`"),
        }
    }

    /// The value in base 10, without `_` or suffix.
    pub fn base10_digits(&self) -> &str {
        &self.repr.value
    }

    /// Parses the value.  The suffix is ignored.
    pub fn base10_parse<N>(&self) -> Result<N>
    where
        N: FromStr,
        N::Err: Display,
    {
        let parsed = self.base10_digits().parse();
        parsed.map_err(|error| Error::new(self.span(), error))
    }
}

impl LitFloat {
    /// A literal from its text.
    ///
    /// # Panics
    ///
    /// If `repr` is not a float literal.
    pub fn new(repr: &str, span: Span) -> Self {
        match parse_number(repr, span) {
            Some(Lit::Float(lit)) => lit,
            _ => panic!("not a float literal: `{repr}`"),
        }
    }

    /// The value in base 10, without `_` or suffix.
    pub fn base10_digits(&self) -> &str {
        &self.repr.value
    }

    /// Parses the value.  The suffix is ignored.
    pub fn base10_parse<N>(&self) -> Result<N>
    where
        N: FromStr,
        N::Err: Display,
    {
        let parsed = self.base10_digits().parse();
        parsed.map_err(|error| Error::new(self.span(), error))
    }
}

fn parse_number(text: &str, span: Span) -> Option<Lit> {
    let mut token = Literal::from_str(text).ok()?;
    token.set_span(span);
    Some(Lit::new(token))
}

impl Display for LitInt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.repr.token.fmt(f)
    }
}

impl Display for LitFloat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.repr.token.fmt(f)
    }
}

impl LitBool {
    /// A literal with this value.
    pub fn new(value: bool, span: Span) -> Self {
        Self { value, span }
    }

    /// The value.
    pub fn value(&self) -> bool {
        self.value
    }

    /// Where the literal is.
    pub fn span(&self) -> Span {
        self.span
    }

    /// Moves the literal to `span`.
    pub fn set_span(&mut self, span: Span) {
        self.span = span;
    }

    /// The literal as a token.
    pub fn token(&self) -> Ident {
        Ident::new(if self.value { "true" } else { "false" }, self.span)
    }
}

impl ToTokens for LitBool {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        tokens.append(self.token());
    }
}

impl Lit {
    /// The kind of literal that `token` is.
    pub fn new(token: Literal) -> Self {
        let text = token.to_string();
        let quoted = || Repr::quoted(token.clone(), &text);
        match text.as_bytes() {
            [b'"', ..] | [b'r', ..] => Lit::Str(LitStr::from_repr(quoted())),
            [b'b', b'\'', ..] => Lit::Byte(LitByte::from_repr(quoted())),
            [b'b', ..] => Lit::ByteStr(LitByteStr::from_repr(quoted())),
            [b'c', ..] => Lit::CStr(LitCStr::from_repr(quoted())),
            [b'\'', ..] => Lit::Char(LitChar::from_repr(quoted())),
            _ => {
                if let Some((value, suffix)) = split_int(&text) {
                    Lit::Int(LitInt::from_repr(Repr {
                        token,
                        value,
                        suffix,
                    }))
                } else if let Some((value, suffix)) = split_float(&text) {
                    Lit::Float(LitFloat::from_repr(Repr {
                        token,
                        value,
                        suffix,
                    }))
                } else {
                    Lit::Verbatim(token)
                }
            }
        }
    }

    /// The suffix, or an empty string.
    pub fn suffix(&self) -> &str {
        match self {
            Lit::Str(lit) => lit.suffix(),
            Lit::ByteStr(lit) => lit.suffix(),
            Lit::CStr(lit) => lit.suffix(),
            Lit::Byte(lit) => lit.suffix(),
            Lit::Char(lit) => lit.suffix(),
            Lit::Int(lit) => lit.suffix(),
            Lit::Float(lit) => lit.suffix(),
            Lit::Bool(_) | Lit::Verbatim(_) => "",
        }
    }

    /// Where the literal is.
    pub fn span(&self) -> Span {
        match self {
            Lit::Str(lit) => lit.span(),
            Lit::ByteStr(lit) => lit.span(),
            Lit::CStr(lit) => lit.span(),
            Lit::Byte(lit) => lit.span(),
            Lit::Char(lit) => lit.span(),
            Lit::Int(lit) => lit.span(),
            Lit::Float(lit) => lit.span(),
            Lit::Bool(lit) => lit.span,
            Lit::Verbatim(lit) => lit.span(),
        }
    }

    /// Moves the literal to `span`.
    pub fn set_span(&mut self, span: Span) {
        match self {
            Lit::Str(lit) => lit.set_span(span),
            Lit::ByteStr(lit) => lit.set_span(span),
            Lit::CStr(lit) => lit.set_span(span),
            Lit::Byte(lit) => lit.set_span(span),
            Lit::Char(lit) => lit.set_span(span),
            Lit::Int(lit) => lit.set_span(span),
            Lit::Float(lit) => lit.set_span(span),
            Lit::Bool(lit) => lit.span = span,
            Lit::Verbatim(lit) => lit.set_span(span),
        }
    }
}

impl ToTokens for Lit {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        match self {
            Lit::Str(lit) => lit.to_tokens(tokens),
            Lit::ByteStr(lit) => lit.to_tokens(tokens),
            Lit::CStr(lit) => lit.to_tokens(tokens),
            Lit::Byte(lit) => lit.to_tokens(tokens),
            Lit::Char(lit) => lit.to_tokens(tokens),
            Lit::Int(lit) => lit.to_tokens(tokens),
            Lit::Float(lit) => lit.to_tokens(tokens),
            Lit::Bool(lit) => lit.to_tokens(tokens),
            Lit::Verbatim(lit) => lit.to_tokens(tokens),
        }
    }
}

/// Decodes a quoted literal, including its prefix and quotes.
fn unquote(text: &str) -> Vec<u8> {
    let raw = text.trim_start_matches(['b', 'c']).starts_with('r');
    let open = text.find(['"', '\'']).expect(VALID);
    let close = text.rfind(['"', '\'']).expect(VALID);
    let body = &text[open + 1..close];
    if raw {
        return body.replace("\r\n", "\n").into_bytes();
    }
    let mut out = Vec::with_capacity(body.len());
    let mut rest = body;
    while let Some(ch) = rest.chars().next() {
        rest = &rest[ch.len_utf8()..];
        match ch {
            '\\' => rest = unescape(rest, &mut out),
            '\r' if rest.starts_with('\n') => {}
            _ => out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
    out
}

/// Decodes one escape, without its `\`, and returns the text after it.
fn unescape<'a>(text: &'a str, out: &mut Vec<u8>) -> &'a str {
    let (kind, rest) = text.split_at(1);
    let byte = match kind {
        "n" => b'\n',
        "r" => b'\r',
        "t" => b'\t',
        "0" => b'\0',
        "x" => {
            let (digits, rest) = rest.split_at(2);
            out.push(u8::from_str_radix(digits, 16).expect(VALID));
            return rest;
        }
        "u" => {
            let (digits, rest) = rest[1..].split_once('}').expect(VALID);
            let code = u32::from_str_radix(&digits.replace('_', ""), 16).expect(VALID);
            let ch = char::from_u32(code).expect(VALID);
            out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
            return rest;
        }
        // A line continuation also skips the next line's indentation.
        "\n" | "\r" => return rest.trim_start_matches([' ', '\t', '\n', '\r']),
        other => other.as_bytes()[0],
    };
    out.push(byte);
    rest
}

fn is_suffix(text: &str) -> bool {
    let mut chars = text.chars();
    chars
        .next()
        .is_none_or(|first| first == '_' || first.is_alphabetic())
        && chars.all(|c| c == '_' || c.is_alphanumeric())
}

/// Splits an integer literal into its base 10 digits and its suffix.
fn split_int(text: &str) -> Option<(Box<str>, Box<str>)> {
    let (sign, text) = split_sign(text);
    let (radix, text) = match text.get(..2) {
        Some("0x") => (16, &text[2..]),
        Some("0o") => (8, &text[2..]),
        Some("0b") => (2, &text[2..]),
        _ => (10, text),
    };
    let end = text
        .find(|c: char| c != '_' && !c.is_digit(radix))
        .unwrap_or(text.len());
    let (digits, suffix) = text.split_at(end);
    let has_exponent = radix == 10 && split_exponent(suffix).is_some();
    if !digits.contains(|c: char| c != '_') || !is_suffix(suffix) || has_exponent {
        return None;
    }
    let value = match small_base10(digits, radix) {
        Some(value) => value.to_string(),
        None => to_base10(digits.chars().filter_map(|c| c.to_digit(radix)), radix),
    };
    Some(((sign.to_owned() + &value).into(), suffix.into()))
}

/// The value of `digits` in base 10, while it fits in a `u64`.
fn small_base10(digits: &str, radix: u32) -> Option<u64> {
    let mut value: u64 = 0;
    for c in digits.chars().filter(|&c| c != '_') {
        value = value
            .checked_mul(radix as u64)?
            .checked_add(c.to_digit(radix)? as u64)?;
    }
    Some(value)
}

fn split_sign(text: &str) -> (&str, &str) {
    text.split_at(usize::from(text.starts_with('-')))
}

/// Converts a number of any length.
fn to_base10(digits: impl Iterator<Item = u32>, radix: u32) -> String {
    // Least significant digit first.
    let mut base10 = vec![0];
    for mut carry in digits {
        for digit in &mut base10 {
            carry += *digit * radix;
            *digit = carry % 10;
            carry /= 10;
        }
        while carry > 0 {
            base10.push(carry % 10);
            carry /= 10;
        }
    }
    base10
        .iter()
        .rev()
        .filter_map(|&digit| char::from_digit(digit, 10))
        .collect()
}

/// Splits an exponent, with its `e`, from the text after it.
fn split_exponent(text: &str) -> Option<(&str, &str)> {
    let digits = text.strip_prefix(['e', 'E'])?;
    let digits = digits.strip_prefix(['+', '-']).unwrap_or(digits);
    let suffix = digits.trim_start_matches(|c: char| c == '_' || c.is_ascii_digit());
    let digits = &digits[..digits.len() - suffix.len()];
    digits
        .contains(|c: char| c != '_')
        .then(|| text.split_at(text.len() - suffix.len()))
}

/// Splits a float literal into its digits and its suffix.
fn split_float(text: &str) -> Option<(Box<str>, Box<str>)> {
    let (_, unsigned) = split_sign(text);
    if !unsigned.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let mut suffix =
        unsigned.trim_start_matches(|c: char| c == '_' || c == '.' || c.is_ascii_digit());
    if let Some((_, rest)) = split_exponent(suffix) {
        suffix = rest;
    }
    let digits = &text[..text.len() - suffix.len()];
    if !is_suffix(suffix) || !digits.contains(['.', 'e', 'E']) {
        return None;
    }
    // Like syn: `1_0E+3` becomes `10e3`.
    let digits = digits.replace(['_', '+'], "").replace('E', "e");
    Some((digits.into(), suffix.into()))
}

fn lit(input: &mut Input<'_>) -> winnow::Result<Lit, TokenError> {
    alt((
        buffer::literal.map(Lit::new),
        buffer::keyword("true").map(|span| Lit::Bool(LitBool::new(true, span))),
        buffer::keyword("false").map(|span| Lit::Bool(LitBool::new(false, span))),
        (buffer::punct, buffer::literal).verify_map(negative),
    ))
    .parse_next(input)
}

/// A number after a `-`, as one negative literal.
fn negative((minus, literal): (Punct, Literal)) -> Option<Lit> {
    let text = literal.to_string();
    if minus.as_char() != '-' || !text.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let span = minus.span();
    let span = span.join(literal.span()).unwrap_or(span);
    parse_number(&format!("-{text}"), span)
}

impl Parse for Lit {
    fn parse(input: ParseStream) -> Result<Self> {
        let start = input.fork();
        input
            .winnow(lit)
            .map_err(|_| start.error("expected literal"))
    }
}

impl Token for Lit {
    fn peek(mut input: Input<'_>) -> bool {
        lit(&mut input).is_ok()
    }
}

/// Lets `peek(Lit)` name the type as a value.
#[doc(hidden)]
#[allow(non_snake_case)]
pub fn Lit(marker: TokenMarker) -> Lit {
    match marker {}
}

macro_rules! impl_parse {
    ($($variant:ident $name:ident $expected:literal)*) => {$(
        impl Parse for $name {
            fn parse(input: ParseStream) -> Result<Self> {
                let start = input.fork();
                match input.parse() {
                    Ok(Lit::$variant(lit)) => Ok(lit),
                    _ => Err(start.error(concat!("expected ", $expected, " literal"))),
                }
            }
        }

        impl Token for $name {
            fn peek(mut input: Input<'_>) -> bool {
                matches!(lit(&mut input), Ok(Lit::$variant(_)))
            }
        }

        /// Lets `peek` name the type as a value.
        #[doc(hidden)]
        #[allow(non_snake_case)]
        pub fn $name(marker: TokenMarker) -> $name {
            match marker {}
        }

        impl From<$name> for Lit {
            fn from(lit: $name) -> Self {
                Lit::$variant(lit)
            }
        }
    )*};
}

impl_parse! {
    Str LitStr "string"
    ByteStr LitByteStr "byte string"
    CStr LitCStr "C string"
    Byte LitByte "byte"
    Char LitChar "character"
    Int LitInt "integer"
    Float LitFloat "floating point"
    Bool LitBool "boolean"
}
