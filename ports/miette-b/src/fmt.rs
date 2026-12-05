//! Format strings with arguments, as miette-derive took them from an early thiserror.

use crate::tokens::{int_parts, is_ident, is_punct, lit_str, Index, LitStr, Member, Parsed};
use proc_macro2::{Delimiter, Group, Ident, TokenStream, TokenTree};
use quote::{format_ident, quote_spanned};
use std::collections::HashSet;
use winnow::prelude::*;
use winnow::stream::Stream;
use winnow_syn::attrs::eq;
use winnow_syn::Tokens;

#[derive(Clone)]
pub struct Display {
    pub fmt: LitStr,
    pub args: TokenStream,
}

impl Display {
    /// `"error {var}"` as `"error {var}", var = var`: returns the format string and its arguments,
    /// which go into a format macro with nothing in between.
    pub fn expand_shorthand(&self, members: &HashSet<Member>) -> (LitStr, TokenStream) {
        self.try_expand(members)
            .unwrap_or_else(|| (self.fmt.clone(), self.args.clone()))
    }

    /// `None` for a format string that ends inside `{` or names too large a position: those
    /// stay as written.
    fn try_expand(&self, members: &HashSet<Member>) -> Option<(LitStr, TokenStream)> {
        let mut named_args = explicit_named_args(&self.args);
        let span = self.fmt.span();
        let mut read = self.fmt.value();
        let mut out = String::new();
        let mut args = self.args.clone();
        let mut has_trailing_comma =
            matches!(self.args.clone().into_iter().last(), Some(t) if is_punct(&t, ','));

        while let Some(brace) = read.find('{') {
            out += &read[..brace + 1];
            read = &read[brace + 1..];
            if read.starts_with('{') {
                out.push('{');
                read = &read[1..];
                continue;
            }
            let member = match read.chars().next()? {
                '0'..='9' => {
                    let int = take(&mut read, |c| c.is_ascii_digit());
                    let member = Member::Unnamed(Index {
                        index: int.parse().ok()?,
                        span,
                    });
                    if !members.contains(&member) {
                        out += int;
                        continue;
                    }
                    member
                }
                'a'..='z' | 'A'..='Z' | '_' => Member::Named(take_ident(&mut read, span)),
                _ => continue,
            };
            let local = member.binding();
            let mut formatvar = local.clone();
            if formatvar.to_string().starts_with("r#") {
                formatvar = format_ident!("r_{}", formatvar);
            }
            if formatvar.to_string().starts_with('_') {
                formatvar = format_ident!("field_{}", formatvar);
            }
            out += &formatvar.to_string();
            if !named_args.insert(formatvar.to_string()) {
                continue;
            }
            if !has_trailing_comma {
                args.extend(quote_spanned!(span=> ,));
            }
            args.extend(quote_spanned!(span=> #formatvar = #local));
            has_trailing_comma = false;
        }
        out += read;
        Some((LitStr::new(&out, span), args))
    }
}

/// `"format", args...`: the rest of a group.
pub fn parse(input: &mut Tokens<'_>) -> Parsed<Display> {
    let fmt = lit_str(input)?;
    let args = parse_token_expr(input.finish(), false)?;
    Ok(Display { fmt, args })
}

/// `= "format"`, without arguments.
pub fn parse_eq(input: &mut Tokens<'_>) -> Parsed<Display> {
    let fmt = eq(lit_str).parse_next(input)?;
    Ok(Display {
        fmt,
        args: TokenStream::new(),
    })
}

/// The names given by `, name = ...` among the arguments.
fn explicit_named_args(args: &TokenStream) -> HashSet<String> {
    let tokens = winnow_syn::token_vec(args.clone());
    tokens
        .windows(3)
        .filter_map(|window| match window {
            [comma, TokenTree::Ident(name), eq] if is_punct(comma, ',') && is_punct(eq, '=') => {
                Some(name.to_string())
            }
            _ => None,
        })
        .collect()
}

fn take<'a>(read: &mut &'a str, keep: impl Fn(char) -> bool) -> &'a str {
    let len = read.find(|c| !keep(c)).unwrap_or(read.len());
    let (taken, rest) = read.split_at(len);
    *read = rest;
    taken
}

fn take_ident(read: &mut &str, span: proc_macro2::Span) -> Ident {
    let raw = read.starts_with("r#");
    if raw {
        *read = &read[2..];
    }
    let name = take(read, |c| c.is_ascii_alphanumeric() || c == '_');
    match raw {
        true => Ident::new_raw(name, span),
        false => Ident::new(name, span),
    }
}

/// The arguments after a format string, with `.field` and `.0` at the start of an operand read
/// as the fields bound by the pattern.
pub fn parse_token_expr(tokens: &[TokenTree], mut begin_expr: bool) -> Parsed<TokenStream> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(token) = tokens.get(i) {
        if begin_expr && is_punct(token, '.') {
            if is_ident(tokens.get(i + 1)) {
                i += 1;
                begin_expr = false;
                continue;
            }
            if int_parts(tokens.get(i + 1)).is_some() {
                let index = Index::parse(&tokens[i + 1])?;
                out.push(TokenTree::Ident(format_ident!(
                    "_{}",
                    index.index,
                    span = index.span
                )));
                i += 2;
                begin_expr = false;
                continue;
            }
        }
        begin_expr = match token {
            TokenTree::Ident(word) => matches!(
                word.to_string().as_str(),
                "break" | "continue" | "if" | "in" | "match" | "mut" | "return" | "while"
            ),
            TokenTree::Punct(p) => "+&!^,/=><|%;*-".contains(p.as_char()),
            _ => false,
        };
        out.push(match token {
            TokenTree::Group(group) if group.delimiter() != Delimiter::None => {
                let inner = winnow_syn::token_vec(group.stream());
                let mut nested = Group::new(group.delimiter(), parse_token_expr(&inner, true)?);
                nested.set_span(group.span());
                TokenTree::Group(nested)
            }
            _ => token.clone(),
        });
        i += 1;
    }
    Ok(out.into_iter().collect())
}
