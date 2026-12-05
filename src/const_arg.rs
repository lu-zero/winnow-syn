//! Const generic arguments, shared by the path and type grammars.

use crate::*;

/// A const generic argument.
#[derive(Debug, Clone)]
pub enum ConstArg {
    /// A literal such as `3`.
    Lit(Literal),
    /// `{ N + 1 }`; `tokens` are the tokens *inside* the braces.
    Block {
        /// Inside the braces.
        tokens: TokenStream,
        /// The braces.
        span: Span,
    },
    /// `true`, `false` or `-1`, as written.
    Expr {
        /// As written.
        tokens: TokenStream,
        /// The first token.
        span: Span,
    },
}

impl ConstArg {
    /// The literal, the braces, or the first token.
    pub fn span(&self) -> Span {
        match self {
            ConstArg::Lit(l) => l.span(),
            ConstArg::Block { span, .. } | ConstArg::Expr { span, .. } => *span,
        }
    }

    /// The tokens of the const argument, with braces for [`ConstArg::Block`].
    pub fn tokens(&self) -> TokenStream {
        match self {
            ConstArg::Lit(l) => {
                let mut out = TokenStream::new();
                out.extend(std::iter::once(TokenTree::Literal(l.clone())));
                out
            }
            ConstArg::Block { tokens, .. } => {
                let mut g = Group::new(Delimiter::Brace, tokens.clone());
                g.set_span(self.span());
                let mut out = TokenStream::new();
                out.extend(std::iter::once(TokenTree::Group(g)));
                out
            }
            ConstArg::Expr { tokens, .. } => tokens.clone(),
        }
    }

    /// Whether this is a braced `{ ... }` const argument.
    pub fn is_block(&self) -> bool {
        matches!(self, ConstArg::Block { .. })
    }
}

/// A literal, `-` and a literal, `true`, `false` or a `{ … }` block; anything else is a type or a path.
pub(crate) fn const_arg(part: &[TokenTree]) -> Option<ConstArg> {
    let expr = |first: &TokenTree| ConstArg::Expr {
        tokens: part.iter().cloned().collect(),
        span: first.span(),
    };
    match part {
        [TokenTree::Group(g)] if g.delimiter() == Delimiter::Brace => Some(ConstArg::Block {
            tokens: g.stream(),
            span: g.span(),
        }),
        [TokenTree::Literal(l)] => Some(ConstArg::Lit(l.clone())),
        [b @ TokenTree::Ident(i)] if i == "true" || i == "false" => Some(expr(b)),
        [m @ TokenTree::Punct(p), TokenTree::Literal(_)] if p.as_char() == '-' => Some(expr(m)),
        _ => None,
    }
}
