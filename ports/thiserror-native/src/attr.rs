use crate::error::{Error, Result};
use crate::scan_expr::expr_path_len;
use crate::tokens::{
    flatten_none, is_float, is_int, is_str, peek_group, peek_ident, peek_keyword, peek_punct,
    Index, LitStr,
};
use proc_macro2::{Delimiter, Group, Ident, Literal, Punct, Spacing, Span, TokenStream, TokenTree};
use quote::{format_ident, quote, quote_spanned, ToTokens};
use std::collections::BTreeSet as Set;
use winnow_syn::attrs::{AttrKind, Attribute};

pub struct Attrs<'a> {
    pub display: Option<Display<'a>>,
    pub source: Option<Source<'a>>,
    pub backtrace: Option<&'a Attribute>,
    pub from: Option<From<'a>>,
    pub transparent: Option<Transparent<'a>>,
    pub fmt: Option<Fmt<'a>>,
}

#[derive(Clone)]
pub struct Display<'a> {
    pub original: &'a Attribute,
    pub fmt: LitStr,
    pub args: TokenStream,
    pub requires_fmt_machinery: bool,
    pub has_bonus_display: bool,
    pub infinite_recursive: bool,
    pub implied_bounds: Set<(usize, Trait)>,
    pub bindings: Vec<(Ident, TokenStream)>,
}

#[derive(Copy, Clone)]
pub struct Source<'a> {
    pub original: &'a Attribute,
    pub span: Span,
}

#[derive(Copy, Clone)]
pub struct From<'a> {
    pub original: &'a Attribute,
    pub span: Span,
}

#[derive(Copy, Clone)]
pub struct Transparent<'a> {
    pub original: &'a Attribute,
    pub span: Span,
}

#[derive(Clone)]
pub struct Fmt<'a> {
    pub original: &'a Attribute,
    pub path: TokenStream,
}

#[derive(Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Debug)]
pub enum Trait {
    Debug,
    Display,
    Octal,
    LowerHex,
    UpperHex,
    Pointer,
    Binary,
    LowerExp,
    UpperExp,
}

pub fn get(input: &[Attribute]) -> Result<Attrs<'_>> {
    let mut attrs = Attrs {
        display: None,
        source: None,
        backtrace: None,
        from: None,
        transparent: None,
        fmt: None,
    };

    for attr in input {
        if attr.path() == "error" {
            parse_error_attribute(&mut attrs, attr)?;
        } else if attr.path() == "source" {
            require_path_only(attr)?;
            if attrs.source.is_some() {
                return Err(Error::new_spanned(attr, "duplicate #[source] attribute"));
            }
            attrs.source = Some(Source {
                original: attr,
                span: joined_span(attr),
            });
        } else if attr.path() == "backtrace" {
            require_path_only(attr)?;
            if attrs.backtrace.is_some() {
                return Err(Error::new_spanned(attr, "duplicate #[backtrace] attribute"));
            }
            attrs.backtrace = Some(attr);
        } else if attr.path() == "from" {
            match attr.kind() {
                AttrKind::Flag => {}
                AttrKind::List(_) | AttrKind::Value(_) => {
                    // Assume this is meant for derive_more crate or something.
                    continue;
                }
            }
            if attrs.from.is_some() {
                return Err(Error::new_spanned(attr, "duplicate #[from] attribute"));
            }
            attrs.from = Some(From {
                original: attr,
                span: joined_span(attr),
            });
        }
    }

    Ok(attrs)
}

/// The `#` and the brackets, as one span where the compiler can join them, or
/// else the name.
fn joined_span(attr: &Attribute) -> Span {
    let tokens: Vec<TokenTree> = attr.tokens().clone().into_iter().collect();
    let (Some(pound), Some(brackets)) = (tokens.first(), tokens.last()) else {
        return attr.span();
    };
    pound
        .span()
        .join(brackets.span())
        .unwrap_or_else(|| path_spans(attr).0)
}

/// The tokens inside `#[...]`.
fn body(attr: &Attribute) -> Vec<TokenTree> {
    match attr.tokens().clone().into_iter().last() {
        Some(TokenTree::Group(group)) => {
            flatten_none(&group.stream().into_iter().collect::<Vec<_>>())
        }
        _ => Vec::new(),
    }
}

/// The first and the last segment of the path.
fn path_spans(attr: &Attribute) -> (Span, Span) {
    let body = body(attr);
    let mut idents = body
        .iter()
        .take_while(|token| match token {
            TokenTree::Ident(_) => true,
            TokenTree::Punct(punct) => punct.as_char() == ':',
            _ => false,
        })
        .filter(|token| matches!(token, TokenTree::Ident(_)));
    let first = idents.next().map_or(attr.span(), TokenTree::span);
    let last = idents.last().map_or(first, TokenTree::span);
    (first, last)
}

/// The `=` of `#[path = value]`.
fn eq_span(attr: &Attribute) -> Span {
    body(attr)
        .iter()
        .find(|token| matches!(token, TokenTree::Punct(punct) if punct.as_char() == '='))
        .map_or(attr.span(), TokenTree::span)
}

fn require_path_only(attr: &Attribute) -> Result<()> {
    let span = match attr.kind() {
        AttrKind::Flag => return Ok(()),
        AttrKind::List(group) => group.span_open(),
        AttrKind::Value(_) => eq_span(attr),
    };
    Err(Error::new(span, "unexpected token in attribute"))
}

enum Args {
    Display { fmt: LitStr, args: TokenStream },
    Transparent(Span),
    Fmt(TokenStream),
}

fn parse_error_attribute<'a>(attrs: &mut Attrs<'a>, attr: &'a Attribute) -> Result<()> {
    let group = match attr.kind() {
        AttrKind::List(group) => group,
        AttrKind::Flag => {
            let (start, end) = path_spans(attr);
            return Err(Error::new2(
                start,
                end,
                "expected attribute arguments in parentheses: #[error(...)]",
            ));
        }
        AttrKind::Value(_) => {
            return Err(Error::new(
                eq_span(attr),
                "expected parentheses: #[error(...)]",
            ));
        }
    };
    let tokens: Vec<TokenTree> = group.stream().into_iter().collect();
    let (args, rest) = parse_error_args(&tokens, group.span_close())?;

    match args {
        Args::Transparent(span) => {
            if attrs.transparent.is_some() {
                return Err(Error::new_spanned(
                    attr,
                    "duplicate #[error(transparent)] attribute",
                ));
            }
            attrs.transparent = Some(Transparent {
                original: attr,
                span,
            });
        }
        Args::Fmt(path) => {
            if attrs.fmt.is_some() {
                return Err(Error::new_spanned(
                    attr,
                    "duplicate #[error(fmt = ...)] attribute",
                ));
            }
            attrs.fmt = Some(Fmt {
                original: attr,
                path,
            });
        }
        Args::Display { fmt, args } => {
            let requires_fmt_machinery = !args.is_empty();
            let display = Display {
                original: attr,
                fmt,
                args,
                requires_fmt_machinery,
                has_bonus_display: false,
                infinite_recursive: false,
                implied_bounds: Set::new(),
                bindings: Vec::new(),
            };
            if attrs.display.is_some() {
                return Err(Error::new_spanned(
                    attr,
                    "only one #[error(...)] attribute is allowed",
                ));
            }
            attrs.display = Some(display);
        }
    }
    match rest {
        Some(span) => Err(Error::new(span, "unexpected token")),
        None => Ok(()),
    }
}

/// The arguments, and where tokens that they do not use start.
fn parse_error_args(tokens: &[TokenTree], close: Span) -> Result<(Args, Option<Span>)> {
    let flat = flatten_none(tokens);
    let input = flat.as_slice();
    let rest = |used: usize| input.get(used).map(TokenTree::span);
    match input.first() {
        Some(TokenTree::Literal(lit)) if is_str(lit) => {
            let fmt = LitStr::from_token(lit);
            // The arguments keep their invisible groups.
            let args_tokens = skip_flattened(tokens, 1);
            let args = if args_tokens.is_empty()
                || peek_punct(&args_tokens, ",") && args_tokens.len() == 1
            {
                TokenStream::new()
            } else {
                parse_token_expr(&args_tokens, false)?
            };
            Ok((Args::Display { fmt, args }, None))
        }
        Some(TokenTree::Ident(ident)) if ident == "transparent" => {
            Ok((Args::Transparent(ident.span()), rest(1)))
        }
        Some(TokenTree::Ident(ident)) if ident == "fmt" => {
            if !peek_punct(&input[1..], "=") {
                // A token is expected here, so there is no "end of input".
                let span = input.get(1).map_or(close, next_span);
                return Err(Error::new(span, "expected `=`"));
            }
            let len = expr_path_len(&input[2..], close)?;
            let path = input[2..2 + len].iter().cloned().collect();
            Ok((Args::Fmt(path), rest(2 + len)))
        }
        _ => Err(expected_at(
            input,
            close,
            "expected one of: string literal, `transparent`, `fmt`",
        )),
    }
}

/// An error at the next token, or at the closing delimiter at the end.
pub fn expected_at(input: &[TokenTree], close: Span, message: &str) -> Error {
    match input.first() {
        Some(token) => Error::new(next_span(token), message),
        None => Error::new(close, format!("unexpected end of input, {message}")),
    }
}

fn next_span(token: &TokenTree) -> Span {
    match token {
        TokenTree::Group(group) => group.span_open(),
        token => token.span(),
    }
}

/// The tokens after the first `count` tokens of the flattened stream, with
/// the invisible groups that are not entered kept.
fn skip_flattened(tokens: &[TokenTree], mut count: usize) -> Vec<TokenTree> {
    let mut out = Vec::new();
    for token in tokens {
        if count == 0 {
            out.push(token.clone());
            continue;
        }
        match token {
            TokenTree::Group(group) if group.delimiter() == Delimiter::None => {
                let inner: Vec<TokenTree> = group.stream().into_iter().collect();
                let size = flatten_none(&inner).len();
                if size <= count {
                    count -= size;
                } else {
                    out.extend(skip_flattened(&inner, count));
                    count = 0;
                }
            }
            _ => count -= 1,
        }
    }
    out
}

fn parse_token_expr(input: &[TokenTree], mut begin_expr: bool) -> Result<TokenStream> {
    let mut tokens = Vec::new();
    let mut turbofish = 0usize;
    let mut i = 0;
    while i < input.len() {
        let rest = &input[i..];
        if peek_group(rest, Delimiter::None) {
            tokens.push(rest[0].clone());
            i += 1;
            begin_expr = false;
            continue;
        }

        if begin_expr && peek_punct(rest, ".") {
            let second = flatten_none(&rest[1..rest.len().min(2)]);
            if peek_ident(&second) {
                i += 1;
                begin_expr = false;
                continue;
            } else if let Some(TokenTree::Literal(lit)) = second.first() {
                if is_int(lit) {
                    let int =
                        Index::parse(lit).map_err(|message| Error::new(lit.span(), message))?;
                    tokens.push(TokenTree::Ident(format_ident!(
                        "_{}",
                        int.index,
                        span = int.span
                    )));
                    i += 2;
                    begin_expr = false;
                    continue;
                } else if is_float(lit) {
                    let repr = lit.to_string();
                    let mut indices = repr.split('.').map(Index::parse_str);
                    if let (Some(Some(first)), Some(Some(second)), None) =
                        (indices.next(), indices.next(), indices.next())
                    {
                        i += 2;
                        tokens.push(TokenTree::Ident(format_ident!(
                            "_{}",
                            first.index,
                            span = lit.span()
                        )));
                        let mut punct = Punct::new('.', Spacing::Alone);
                        punct.set_span(lit.span());
                        tokens.push(TokenTree::Punct(punct));
                        let mut literal = Literal::u32_unsuffixed(second.index);
                        literal.set_span(lit.span());
                        tokens.push(TokenTree::Literal(literal));
                        begin_expr = false;
                        continue;
                    }
                }
            }
        }

        let closes_turbofish = if peek_punct(rest, "<") {
            if turbofish > 0 || follows_path_sep(&tokens) {
                turbofish += 1;
            }
            false
        } else if turbofish > 0 && peek_punct(rest, ">") && !follows_hyphen(&tokens) {
            turbofish -= 1;
            true
        } else {
            false
        };

        begin_expr = [
            "break", "continue", "if", "in", "match", "mut", "return", "while",
        ]
        .iter()
        .any(|keyword| peek_keyword(rest, keyword))
            || [
                "+", "&", "!", "^", ",", "/", "=", "<", "|", "%", ";", "*", "-",
            ]
            .iter()
            .any(|op| peek_punct(rest, op))
            || peek_punct(rest, ">") && !closes_turbofish;

        let token = match &rest[0] {
            TokenTree::Group(group) if group.delimiter() != Delimiter::None => {
                let inner: Vec<TokenTree> = group.stream().into_iter().collect();
                let nested = parse_token_expr(&inner, true)?;
                let mut new = Group::new(group.delimiter(), nested);
                new.set_span(group.span());
                TokenTree::Group(new)
            }
            token => token.clone(),
        };
        tokens.push(token);
        i += 1;
    }
    Ok(TokenStream::from_iter(tokens))
}

fn follows_path_sep(tokens: &[TokenTree]) -> bool {
    matches!(
        tokens.last_chunk(),
        Some([TokenTree::Punct(p), TokenTree::Punct(q)])
            if p.spacing() == Spacing::Joint
                && p.as_char() == ':'
                && q.as_char() == ':',
    )
}

fn follows_hyphen(tokens: &[TokenTree]) -> bool {
    matches!(
        tokens.last(),
        Some(TokenTree::Punct(p))
            if p.spacing() == Spacing::Joint && p.as_char() == '-',
    )
}

impl ToTokens for Display<'_> {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        if self.infinite_recursive {
            let span = self.fmt.span();
            tokens.extend(quote_spanned! {span=>
                #[warn(unconditional_recursion)]
                fn _fmt() { _fmt() }
            });
        }

        let fmt = &self.fmt;
        let args = &self.args;

        // Currently `write!(f, "text")` produces less efficient code than
        // `f.write_str("text")`. We recognize the case when the format string
        // has no braces and no interpolated values, and generate simpler code.
        let write = if self.requires_fmt_machinery {
            quote! {
                ::core::write!(__formatter, #fmt #args)
            }
        } else {
            quote! {
                __formatter.write_str(#fmt)
            }
        };

        tokens.extend(if self.bindings.is_empty() {
            write
        } else {
            let locals = self.bindings.iter().map(|(local, _value)| local);
            let values = self.bindings.iter().map(|(_local, value)| value);
            quote! {
                match (#(#values,)*) {
                    (#(#locals,)*) => #write
                }
            }
        });
    }
}

impl ToTokens for Trait {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let trait_name = match self {
            Trait::Debug => "Debug",
            Trait::Display => "Display",
            Trait::Octal => "Octal",
            Trait::LowerHex => "LowerHex",
            Trait::UpperHex => "UpperHex",
            Trait::Pointer => "Pointer",
            Trait::Binary => "Binary",
            Trait::LowerExp => "LowerExp",
            Trait::UpperExp => "UpperExp",
        };
        let ident = Ident::new(trait_name, Span::call_site());
        tokens.extend(quote!(::core::fmt::#ident));
    }
}
