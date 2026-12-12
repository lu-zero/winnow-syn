//! What thiserror reads with syn's `peek` and token types, on plain tokens.

use proc_macro2::{Delimiter, Literal, Span, TokenStream, TokenTree};
use quote::ToTokens;
use std::hash::{Hash, Hasher};

/// Whether `tokens` starts with the punctuation `op`, as syn's `Token![op]`
/// peeks it: every character but the last must be joint to the next.
pub fn peek_punct(tokens: &[TokenTree], op: &str) -> bool {
    let count = op.chars().count();
    op.chars().enumerate().all(|(i, ch)| match tokens.get(i) {
        Some(TokenTree::Punct(punct)) => {
            punct.as_char() == ch
                && (i + 1 == count || punct.spacing() == proc_macro2::Spacing::Joint)
        }
        _ => false,
    })
}

pub fn peek_keyword(tokens: &[TokenTree], keyword: &str) -> bool {
    matches!(tokens.first(), Some(TokenTree::Ident(ident)) if ident == keyword)
}

/// An identifier that is not a keyword, as `syn::Ident` parses it.
pub fn peek_ident(tokens: &[TokenTree]) -> bool {
    matches!(tokens.first(), Some(TokenTree::Ident(ident)) if accept_as_ident(&ident.to_string()))
}

pub fn accept_as_ident(repr: &str) -> bool {
    !matches!(
        repr,
        "_" | "abstract"
            | "as"
            | "async"
            | "await"
            | "become"
            | "box"
            | "break"
            | "const"
            | "continue"
            | "crate"
            | "do"
            | "dyn"
            | "else"
            | "enum"
            | "extern"
            | "false"
            | "final"
            | "fn"
            | "for"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "macro"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "override"
            | "priv"
            | "pub"
            | "ref"
            | "return"
            | "Self"
            | "self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "true"
            | "try"
            | "type"
            | "typeof"
            | "unsafe"
            | "unsized"
            | "use"
            | "virtual"
            | "where"
            | "while"
            | "yield"
    )
}

pub fn peek_group(tokens: &[TokenTree], delimiter: Delimiter) -> bool {
    matches!(tokens.first(), Some(TokenTree::Group(group)) if group.delimiter() == delimiter)
}

pub fn peek_lifetime(tokens: &[TokenTree]) -> bool {
    peek_punct(tokens, "'") && matches!(tokens.get(1), Some(TokenTree::Ident(_)))
}

/// How many tokens a literal takes, as `syn::Lit` parses it: a literal,
/// `true`, `false`, or a negative number.
pub fn lit_len(tokens: &[TokenTree]) -> Option<usize> {
    match tokens.first()? {
        TokenTree::Literal(_) => Some(1),
        TokenTree::Ident(ident) if ident == "true" || ident == "false" => Some(1),
        TokenTree::Punct(punct) if punct.as_char() == '-' => match tokens.get(1)? {
            TokenTree::Literal(lit)
                if lit.to_string().starts_with(|c: char| c.is_ascii_digit()) =>
            {
                Some(2)
            }
            _ => None,
        },
        _ => None,
    }
}

pub fn is_str(lit: &Literal) -> bool {
    let repr = lit.to_string();
    repr.starts_with('"') || repr.starts_with("r\"") || repr.starts_with("r#")
}

pub fn is_int(lit: &Literal) -> bool {
    int_parts(&lit.to_string()).is_some()
}

pub fn is_float(lit: &Literal) -> bool {
    let repr = lit.to_string();
    repr.starts_with(|c: char| c.is_ascii_digit()) && !is_int(lit)
}

/// The base 10 digits and the suffix of an integer literal.
fn int_parts(repr: &str) -> Option<(String, &str)> {
    let (radix, body) = match repr.get(..2) {
        Some("0x") => (16, &repr[2..]),
        Some("0o") => (8, &repr[2..]),
        Some("0b") => (2, &repr[2..]),
        _ => (10, repr),
    };
    let end = body
        .find(|c: char| !(c.is_digit(radix) || c == '_'))
        .unwrap_or(body.len());
    let (digits, suffix) = body.split_at(end);
    let digits: String = digits.chars().filter(|&c| c != '_').collect();
    if digits.is_empty() || suffix.starts_with(['.', 'e', 'E']) && radix == 10 {
        return None;
    }
    if !suffix.is_empty() && !suffix.starts_with(|c: char| c.is_alphabetic() || c == '_') {
        return None;
    }
    if radix == 10 && matches!(suffix, "f32" | "f64") {
        return None;
    }
    let value = u128::from_str_radix(&digits, radix).ok()?;
    Some((value.to_string(), suffix))
}

/// A tuple index, as `syn::Index` parses it from an integer literal.
#[derive(Clone)]
pub struct Index {
    pub index: u32,
    pub span: Span,
}

impl Index {
    pub fn parse(lit: &Literal) -> Result<Index, String> {
        let repr = lit.to_string();
        let (digits, suffix) = int_parts(&repr).ok_or("expected integer literal")?;
        if !suffix.is_empty() {
            return Err("expected unsuffixed integer".into());
        }
        let index = digits.parse::<u32>().map_err(|err| err.to_string())?;
        Ok(Index {
            index,
            span: lit.span(),
        })
    }

    /// Like `syn::parse_str::<Index>`: the whole text must be one index.
    pub fn parse_str(text: &str) -> Option<Index> {
        let tokens: Vec<TokenTree> = text.parse::<TokenStream>().ok()?.into_iter().collect();
        match tokens.as_slice() {
            [TokenTree::Literal(lit)] => Index::parse(lit).ok(),
            _ => None,
        }
    }
}

impl PartialEq for Index {
    fn eq(&self, other: &Self) -> bool {
        self.index == other.index
    }
}

impl Eq for Index {}

impl Hash for Index {
    fn hash<H: Hasher>(&self, hasher: &mut H) {
        self.index.hash(hasher);
    }
}

impl ToTokens for Index {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let mut lit = Literal::u32_unsuffixed(self.index);
        lit.set_span(self.span);
        tokens.extend([TokenTree::Literal(lit)]);
    }
}

/// A string literal, kept as written until it is replaced.
#[derive(Clone)]
pub struct LitStr {
    token: Literal,
}

impl LitStr {
    pub fn from_token(token: &Literal) -> LitStr {
        LitStr {
            token: token.clone(),
        }
    }

    pub fn new(value: &str, span: Span) -> LitStr {
        let mut token = Literal::string(value);
        token.set_span(span);
        LitStr { token }
    }

    pub fn span(&self) -> Span {
        self.token.span()
    }

    pub fn value(&self) -> String {
        let repr = self.token.to_string();
        let quoted = match repr.rfind(['"', '#']) {
            Some(end) => &repr[..=end],
            None => &repr,
        };
        let tokens = quoted.parse().unwrap_or_default();
        winnow_syn::attrs::unquote(&tokens).map_or_else(String::new, |value| value.to_string())
    }
}

impl ToTokens for LitStr {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        tokens.extend([TokenTree::Literal(self.token.clone())]);
    }
}

/// Replaces each invisible group with its contents, as syn's cursor reads
/// through them.
pub fn flatten_none(tokens: &[TokenTree]) -> Vec<TokenTree> {
    let mut out = Vec::new();
    for token in tokens {
        match token {
            TokenTree::Group(group) if group.delimiter() == Delimiter::None => {
                let inner: Vec<TokenTree> = group.stream().into_iter().collect();
                out.extend(flatten_none(&inner));
            }
            _ => out.push(token.clone()),
        }
    }
    out
}
