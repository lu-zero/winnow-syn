//! Rendering of patterns.

use super::*;
use crate::expr::RangeOp;
use crate::pat::{Binding, FieldPatKind, Pat, PatKind, PatLit};
use proc_macro2::{Delimiter, Group};

/// A pattern back to tokens.
pub fn pat_tokens(pat: &Pat) -> TokenStream {
    let span = pat.span;
    match &pat.kind {
        PatKind::Wildcard => Ident::new("_", span).into_token_stream(),
        PatKind::Rest => dots(&['.', '.'], span),
        PatKind::Lit(lit) => lit_tokens(lit, span),
        PatKind::Ident(binding) => binding_tokens(binding),
        PatKind::Path(path) => path_tokens(path),
        PatKind::Struct(s) => {
            let path = path_tokens(&s.path);
            let fields = s.fields.iter().map(|field| {
                let attrs = &field.attrs;
                let body = match &field.kind {
                    FieldPatKind::Field {
                        member, colon, pat, ..
                    } => {
                        let ident = super::expression::member_tokens(member);
                        let colon = punct_tokens(':', *colon);
                        let pat = pat_tokens(pat);
                        quote! { #ident #colon #pat }
                    }
                    FieldPatKind::Shorthand(binding) => binding_tokens(binding),
                };
                quote! { #(#attrs)* #body }
            });
            let rest = s.rest.map(|span| dots(&['.', '.'], span));
            let comma = (!s.fields.is_empty() && rest.is_some()).then(|| quote! { , });
            quote! { #path { #(#fields),* #comma #rest } }
        }
        PatKind::TupleStruct(t) => {
            let path = path_tokens(&t.path);
            let fields = t.fields.iter().map(pat_tokens);
            quote! { #path ( #(#fields),* ) }
        }
        PatKind::Tuple(pats) => {
            let one = pats.len() == 1 && !matches!(pats[0].kind, PatKind::Rest);
            let comma = one.then(|| quote! { , });
            let pats = pats.iter().map(pat_tokens);
            group(Delimiter::Parenthesis, span, quote! { #(#pats),* #comma })
        }
        PatKind::Grouped(pat) => group(Delimiter::Parenthesis, span, pat_tokens(pat)),
        PatKind::Type(t) => {
            let pat = pat_tokens(&t.pat);
            let colon = punct_tokens(':', t.colon);
            let ty = type_tokens(&t.ty);
            quote! { #pat #colon #ty }
        }
        PatKind::Slice(pats) => {
            let pats = pats.iter().map(pat_tokens);
            group(Delimiter::Bracket, span, quote! { #(#pats),* })
        }
        PatKind::Ref(r) => {
            let amps = (0..r.amp_count).map(|_| punct_tokens('&', r.amp_span));
            let mutability = r.mut_span.map(|span| Ident::new("mut", span));
            let pat = pat_tokens(&r.pat);
            quote! { #(#amps)* #mutability #pat }
        }
        PatKind::Or { leading, cases } => {
            let leading = leading.map(|span| punct_tokens('|', span));
            let cases = cases.iter().map(pat_tokens);
            quote! { #leading #(#cases)|* }
        }
        PatKind::Range(r) => {
            let start = r.start.as_deref().map(pat_tokens);
            let op = match r.op {
                RangeOp::HalfOpen => dots(&['.', '.'], r.dots_span),
                RangeOp::Inclusive => dots(&['.', '.', '='], r.dots_span),
            };
            let end = r.end.as_deref().map(pat_tokens);
            quote! { #start #op #end }
        }
        PatKind::Macro(m) => {
            let path = path_tokens(&m.path);
            let bang = punct_tokens('!', m.bang);
            let args = group(m.delimiter, m.bang, m.args.clone());
            quote! { #path #bang #args }
        }
        PatKind::Opaque(tokens) => tokens.clone(),
    }
}

impl ToTokens for Pat {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        tokens.extend(pat_tokens(self));
    }
}

impl PartialEq for Pat {
    fn eq(&self, other: &Self) -> bool {
        super::identity_tokens(self) == super::identity_tokens(other)
    }
}

impl Eq for Pat {}

impl std::hash::Hash for Pat {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        super::identity_hash(self, state);
    }
}

fn lit_tokens(lit: &PatLit, span: Span) -> TokenStream {
    match lit {
        PatLit::Token(lit) => TokenTree::Literal(lit.clone()).into(),
        PatLit::Bool(value) => {
            Ident::new(if *value { "true" } else { "false" }, span).into_token_stream()
        }
        PatLit::Negative(lit, minus) => {
            let minus = punct_tokens('-', *minus);
            let lit = lit_tokens(lit, span);
            quote! { #minus #lit }
        }
    }
}

fn binding_tokens(b: &Binding) -> TokenStream {
    let by_ref = b.ref_span.map(|span| Ident::new("ref", span));
    let mutability = b.mut_span.map(|span| Ident::new("mut", span));
    let ident = &b.ident;
    let subpat = b.subpat.as_deref().map(|pat| {
        let pat = pat_tokens(pat);
        quote! { @ #pat }
    });
    quote! { #by_ref #mutability #ident #subpat }
}

/// Joint punctuation such as `..=`, all with one span.
fn dots(chars: &[char], span: Span) -> TokenStream {
    let last = chars.len() - 1;
    chars
        .iter()
        .enumerate()
        .map(|(n, &c)| {
            let mut p = Punct::new(
                c,
                if n == last {
                    Spacing::Alone
                } else {
                    Spacing::Joint
                },
            );
            p.set_span(span);
            TokenTree::Punct(p)
        })
        .collect()
}

fn group(delimiter: Delimiter, span: Span, stream: TokenStream) -> TokenStream {
    let mut g = Group::new(delimiter, stream);
    g.set_span(span);
    TokenTree::Group(g).into()
}

/// A path in pattern position, where generic arguments need a turbofish.
fn path_tokens(path: &crate::path::Path) -> TokenStream {
    path_tokens_with(path, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_are_emitted_as_written() {
        for src in [
            "(a ,)",
            "(..)",
            "(a)",
            "S { a , ref mut b , c : x @ 1 ..= 2 , .. }",
            "S { .. }",
            "E :: V :: < u8 > (_ , & & mut x)",
            "1 .. | ..= 5 | - 1 ... 3",
            "m ! [a]",
            "[a , .. , true]",
            "| [0xfe , ..] | [0xcf , ..]",
            "| A",
            "< T as :: a :: Tr > :: C",
            "< T > :: V { x , .. }",
            "< T as Tr > :: V (a , b)",
            "S { 0 : a , 1 : ref b , .. }",
            "x @ Some (_) | y",
            "x @ (A | B)",
            "File { path , # [cfg (x)] ref name , # [a] n : 1 }",
            ".. 60 | 60 .. | .. - 1 | .. X",
        ] {
            let pat = crate::pat::parse_pattern(src.parse().unwrap()).unwrap();
            assert!(!format!("{pat:?}").contains("Opaque"), "{src}: {pat:?}");
            let want = src
                .replace("...", "..=")
                .parse::<TokenStream>()
                .unwrap()
                .to_string();
            assert_eq!(pat_tokens(&pat).to_string(), want, "{src}");
        }
        for bad in [
            "S { 0 }",
            "S { ref x: y }",
            "S { mut x: y }",
            "S { ref 0: y }",
        ] {
            assert!(
                crate::pat::parse_pattern(bad.parse().unwrap()).is_err(),
                "{bad}"
            );
        }
    }
}
