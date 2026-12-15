use crate::util::prelude::*;
use proc_macro2::{Delimiter, TokenStream, TokenTree};

pub(crate) trait MetaListExt {
    fn require_parens_delim(&self) -> Result<()>;
    fn require_curly_braces_delim(&self) -> Result<()>;
}

impl MetaListExt for winnow_syn::meta::NestedMeta {
    fn require_parens_delim(&self) -> Result<()> {
        require_delim(self, MacroDelimKind::Paren)
    }

    fn require_curly_braces_delim(&self) -> Result<()> {
        require_delim(self, MacroDelimKind::Brace)
    }
}

fn require_delim(meta: &winnow_syn::meta::NestedMeta, expected: MacroDelimKind) -> Result<()> {
    let Some((delimiter, _)) = winnow_syn::meta::meta_group_tokens(meta) else {
        return Ok(());
    };

    let actual = match delimiter {
        Delimiter::Parenthesis => MacroDelimKind::Paren,
        Delimiter::Brace => MacroDelimKind::Brace,
        Delimiter::Bracket => MacroDelimKind::Bracket,
        Delimiter::None => return Ok(()),
    };

    if actual == expected {
        return Ok(());
    }

    let path = winnow_syn::meta::meta_path_to_string(meta);
    bail!(
        &meta.full_span,
        "wrong delimiter, expected {} e.g. `{path}{}`, but got {}: `{path}{}`",
        expected.name(),
        expected.example(),
        actual.name(),
        actual.example(),
    );
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum MacroDelimKind {
    Paren,
    Brace,
    Bracket,
}

impl MacroDelimKind {
    fn name(self) -> &'static str {
        match self {
            Self::Paren => "parentheses",
            Self::Brace => "curly braces",
            Self::Bracket => "square brackets",
        }
    }

    fn example(self) -> &'static str {
        match self {
            Self::Paren => "(...)",
            Self::Brace => "{...}",
            Self::Bracket => "[...]",
        }
    }
}

/// The tokens of the group that follows a meta item's path.
#[allow(dead_code)]
pub(crate) fn group_tokens(meta: &winnow_syn::meta::NestedMeta) -> Option<TokenStream> {
    winnow_syn::meta::meta_group_tokens(meta).map(|(_, tokens)| tokens)
}

/// The first top-level token tree of a stream.
#[allow(dead_code)]
pub(crate) fn first_token(tokens: TokenStream) -> Option<TokenTree> {
    tokens.into_iter().next()
}
