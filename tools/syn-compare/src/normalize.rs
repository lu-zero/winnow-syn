//! Renders tokens so that differences that do not matter compare equal.

use proc_macro2::{Delimiter, TokenStream, TokenTree};

/// Ignores spacing, invisible groups, optional trailing commas and `+`, and the spelling
/// of string literals.
pub fn normalize(tokens: TokenStream) -> String {
    let mut out = Vec::new();
    push_tokens(tokens, &mut out);
    if out.last().is_some_and(|last| last == ",") {
        out.pop();
    }
    out.join(" ")
}

fn push_tokens(tokens: TokenStream, out: &mut Vec<String>) {
    let mut prev: Option<TokenTree> = None;
    for token in tokens {
        match &token {
            TokenTree::Group(group) => {
                let mut inner = Vec::new();
                push_tokens(group.stream(), &mut inner);
                let is_paren = group.delimiter() == Delimiter::Parenthesis;
                let one_tuple =
                    is_paren && comma_count(group.stream()) == 1 && !is_callee(prev.as_ref());
                if inner.last().is_some_and(|last| last == ",") && !one_tuple {
                    inner.pop();
                }
                // The end of a `where` clause, `where T: A, { … }`.
                if group.delimiter() == Delimiter::Brace
                    && out.last().is_some_and(|last| last == ",")
                {
                    out.pop();
                }
                let (open, close) = match group.delimiter() {
                    Delimiter::None => ("", ""),
                    Delimiter::Parenthesis => ("(", ")"),
                    Delimiter::Brace => ("{", "}"),
                    Delimiter::Bracket => ("[", "]"),
                };
                out.extend((!open.is_empty()).then(|| open.to_owned()));
                out.extend(inner);
                out.extend((!close.is_empty()).then(|| close.to_owned()));
            }
            TokenTree::Punct(punct) => {
                let closes = matches!(punct.as_char(), '>' | ';');
                if closes && out.last().is_some_and(|last| last == ",") {
                    out.pop();
                }
                // `'a: 'b +,` and `T: A +>`; before `=` it would be `+=`.
                if matches!(punct.as_char(), ',' | '>')
                    && out.last().is_some_and(|last| last == "+")
                {
                    out.pop();
                }
                out.push(punct.as_char().to_string());
            }
            TokenTree::Literal(literal) => out.push(match syn::Lit::new(literal.clone()) {
                syn::Lit::Str(s) => format!("{:?}", s.value()),
                syn::Lit::ByteStr(s) => format!("b{:?}", s.value()),
                syn::Lit::CStr(s) => format!("c{:?}", s.value()),
                syn::Lit::Byte(b) => format!("b'{}'", b.value()),
                _ => literal.to_string(),
            }),
            TokenTree::Ident(ident) => out.push(ident.to_string()),
        }
        prev = Some(token);
    }
}

fn comma_count(tokens: TokenStream) -> usize {
    tokens
        .into_iter()
        .filter(|tt| matches!(tt, TokenTree::Punct(p) if p.as_char() == ','))
        .count()
}

/// Whether parentheses after `prev` hold arguments, where `(x,)` is `(x)`
/// instead of a tuple.
fn is_callee(prev: Option<&TokenTree>) -> bool {
    const BEFORE_A_TUPLE: &[&str] = &[
        "as", "break", "dyn", "else", "if", "impl", "in", "match", "mut", "return",
    ];
    match prev {
        Some(TokenTree::Ident(ident)) => !BEFORE_A_TUPLE.contains(&ident.to_string().as_str()),
        Some(TokenTree::Punct(p)) => matches!(p.as_char(), '>' | '?' | '!'),
        Some(TokenTree::Group(_)) => true,
        Some(TokenTree::Literal(_)) | None => false,
    }
}
