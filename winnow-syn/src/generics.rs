//! Feature `generics`: generic parameter lists and `where` clauses.
//!
//! There are two views of one grammar.  [`Generics`], which [`crate::derive::DeriveInput`]
//! has, is what an impl needs: defaults are kept as tokens for the item, and `'b: 'a`
//! stays on its parameter.
//! [`GenericsExt`] keeps everything as written, with each bound as a [`Bound`].

use crate::attrs::Attribute;
use crate::path::idents_in;
use crate::ty::{ty_tokens, Type};
use crate::*;
use proc_macro2::{Punct, Spacing};
use winnow::error::ModalError;

/// Generic parameters and their `where` clause, as an impl uses them.
/// [`emit::generics_for_impl`] emits them.
///
/// `ToTokens` emits the declaration form instead: parameters with their bounds
/// and defaults, then the `where` clause, lifetimes first.
#[derive(Debug, Clone, Default)]
pub struct Generics {
    /// The parameters, in order.
    pub params: Vec<GenericParam>,
    /// The predicates, with lifetime bounds moved here; `None` when there are none.
    pub where_clause: Option<WhereClause>,
    /// The span of the opening `<`, when the parameters were written in
    /// angle brackets. syn's `Spanned` underlines it for `Generics`.
    pub open: Option<Span>,
}

impl Generics {
    /// Every parameter, in order.
    pub fn params(&self) -> impl Iterator<Item = &GenericParam> {
        self.params.iter()
    }

    /// Every parameter, in order.
    pub fn params_mut(&mut self) -> impl Iterator<Item = &mut GenericParam> {
        self.params.iter_mut()
    }

    /// The lifetime parameters, as [`GenericParam::Lifetime`].
    pub fn lifetimes(&self) -> impl Iterator<Item = &GenericParam> {
        self.params
            .iter()
            .filter(|param| matches!(param, GenericParam::Lifetime { .. }))
    }

    /// The lifetime parameters, as [`GenericParam::Lifetime`].
    pub fn lifetimes_mut(&mut self) -> impl Iterator<Item = &mut GenericParam> {
        self.params
            .iter_mut()
            .filter(|param| matches!(param, GenericParam::Lifetime { .. }))
    }

    /// The type parameters, as [`GenericParam::Type`].
    pub fn type_params(&self) -> impl Iterator<Item = &GenericParam> {
        self.params
            .iter()
            .filter(|param| matches!(param, GenericParam::Type { .. }))
    }

    /// The type parameters, as [`GenericParam::Type`].
    pub fn type_params_mut(&mut self) -> impl Iterator<Item = &mut GenericParam> {
        self.params
            .iter_mut()
            .filter(|param| matches!(param, GenericParam::Type { .. }))
    }

    /// The const parameters, as [`GenericParam::Const`].
    pub fn const_params(&self) -> impl Iterator<Item = &GenericParam> {
        self.params
            .iter()
            .filter(|param| matches!(param, GenericParam::Const { .. }))
    }

    /// The const parameters, as [`GenericParam::Const`].
    pub fn const_params_mut(&mut self) -> impl Iterator<Item = &mut GenericParam> {
        self.params
            .iter_mut()
            .filter(|param| matches!(param, GenericParam::Const { .. }))
    }

    /// The `where` clause, created empty when there is none.
    pub fn make_where_clause(&mut self) -> &mut WhereClause {
        self.where_clause.get_or_insert_with(WhereClause::new)
    }

    /// Add a `where` clause that was written apart from the parameter list.
    #[cfg(feature = "derive")]
    pub(crate) fn extend_where(&mut self, clause: Option<WhereClause>) {
        match (&mut self.where_clause, clause) {
            (Some(own), Some(clause)) => own.predicates.extend(clause.predicates),
            (own @ None, clause) => *own = clause,
            (Some(_), None) => {}
        }
    }
}

/// One generic parameter.
#[derive(Debug, Clone)]
pub enum GenericParam {
    /// `'a` or `'a: 'b + 'static`, without the `'` of the name.
    Lifetime {
        /// `#[may_dangle]` and the like.
        attrs: Vec<Attribute>,
        /// The name, without the `'`.
        ident: Ident,
        /// The bounds after `:`; a lifetime bound is [`Type::Lifetime`].
        bounds: Vec<Type>,
    },
    /// `T: Bound`.
    Type {
        /// `#[may_dangle]` and the like.
        attrs: Vec<Attribute>,
        /// The name.
        ident: Ident,
        /// The bounds after `:`; `?Sized` is [`Type::Maybe`] and `'a` is [`Type::Lifetime`].
        bounds: Vec<Type>,
        /// The tokens after `=`, which an impl leaves out.
        default: Option<TokenStream>,
    },
    /// `const N: usize`.
    Const {
        /// Its attributes.
        attrs: Vec<Attribute>,
        /// The name.
        ident: Ident,
        /// Its type.
        ty: Type,
        /// The tokens after `=`, which an impl leaves out.
        default: Option<TokenStream>,
    },
}

impl GenericParam {
    /// The argument that refers to this parameter: `'a`, `T` or `N`.
    pub fn to_generic_argument(&self) -> crate::path::GenericArg {
        match self {
            GenericParam::Lifetime { ident, .. } => {
                crate::path::GenericArg::Lifetime(ident.clone())
            }
            GenericParam::Type { ident, .. } => {
                crate::path::GenericArg::Type(Type::Path(crate::path::Path::ident(ident.clone())))
            }
            GenericParam::Const { ident, .. } => {
                crate::path::GenericArg::Const(crate::path::ConstArg::Expr {
                    tokens: TokenStream::from(TokenTree::Ident(ident.clone())),
                    span: ident.span(),
                })
            }
        }
    }
}

/// A `where` clause.
#[derive(Debug, Clone, Default)]
pub struct WhereClause {
    /// Its predicates, in order.
    pub predicates: Vec<WherePredicate>,
}

impl WhereClause {
    /// An empty clause.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether it has no predicates.
    pub fn is_empty(&self) -> bool {
        self.predicates.is_empty()
    }

    /// The number of predicates.
    pub fn len(&self) -> usize {
        self.predicates.len()
    }

    /// The predicates, in order.
    pub fn iter(&self) -> impl Iterator<Item = &WherePredicate> {
        self.predicates.iter()
    }

    /// Appends a predicate.
    pub fn push(&mut self, predicate: WherePredicate) {
        self.predicates.push(predicate);
    }
}

/// `bounded: bounds`.
#[derive(Debug, Clone)]
pub struct WherePredicate {
    /// The type or lifetime before `:`.
    pub bounded: Type,
    /// The bounds after it.
    pub bounds: Vec<Type>,
}

/// A single bound, retaining the syntax that `Type` cannot express.
#[derive(Debug, Clone)]
pub enum Bound {
    /// `'a` / `'static`.
    Lifetime(Ident),
    /// A trait or path bound, e.g. `Clone` or `Fn(u8) -> bool`.
    Trait(TokenStream),
    /// `?Sized` and any other optional bound.
    Maybe {
        /// The `?`.
        question: Span,
        /// The bound after it.
        bound: Box<Bound>,
    },
    /// `for<'a> Fn(&'a str)`.
    For {
        /// The `for`.
        for_span: Span,
        /// The lifetimes it introduces.
        lifetimes: Vec<crate::ty::ForLifetime>,
        /// What they apply to.
        bounds: Vec<Bound>,
    },
}

impl Bound {
    /// The span of its first token.
    pub fn span(&self) -> Span {
        match self {
            Bound::Lifetime(i) => i.span(),
            Bound::Trait(ts) => ts
                .clone()
                .into_iter()
                .next()
                .map(|tt| tt.span())
                .unwrap_or_else(Span::call_site),
            Bound::Maybe { question, .. } => *question,
            Bound::For { for_span, .. } => *for_span,
        }
    }

    /// Adds every identifier in it to `out`.
    pub fn idents(&self, out: &mut Vec<Ident>) {
        match self {
            Bound::Lifetime(i) => out.push(i.clone()),
            Bound::Trait(ts) => idents_in(ts.clone(), out),
            Bound::Maybe { bound, .. } => bound.idents(out),
            Bound::For {
                lifetimes, bounds, ..
            } => {
                for l in lifetimes {
                    out.push(l.ident.clone());
                    out.extend(l.bounds.iter().cloned());
                }
                for b in bounds {
                    b.idents(out);
                }
            }
        }
    }

    /// The bound's tokens, with `?` / `for<...>` reconstructed at their
    /// original spans.
    pub fn tokens(&self) -> TokenStream {
        match self {
            Bound::Lifetime(i) => lifetime_tokens(i),
            Bound::Trait(ts) => ts.clone(),
            Bound::Maybe { question, bound } => {
                let mut out = TokenStream::new();
                out.extend([punct_with('?', *question)]);
                out.extend(bound.tokens());
                out
            }
            Bound::For {
                for_span,
                lifetimes,
                bounds,
            } => {
                let mut out = TokenStream::new();
                let mut kw = Ident::new("for", *for_span);
                kw.set_span(*for_span);
                out.extend(std::iter::once(TokenTree::Ident(kw)));
                out.extend([punct_with('<', *for_span)]);
                for (i, lt) in lifetimes.iter().enumerate() {
                    if i > 0 {
                        out.extend([punct_with(',', lt.ident.span())]);
                    }
                    out.extend(crate::emit::for_lifetime_tokens(lt));
                }
                out.extend([punct_with('>', *for_span)]);
                for b in bounds {
                    out.extend(b.tokens());
                }
                out
            }
        }
    }
}

/// The fully structured view of a generic parameter list.
#[derive(Debug, Clone, Default)]
pub struct GenericsExt {
    /// The parameters, in order.
    pub params: Vec<GenericParamExt>,
    /// The `where` predicates, as written.
    pub where_predicates: Vec<PredicateExt>,
    /// The span of the opening `<`, when there is one.
    pub open: Option<Span>,
}

/// One generic parameter, as written.
#[derive(Debug, Clone)]
pub enum GenericParamExt {
    /// `'a: 'b + 'c`.
    Lifetime {
        /// Its attributes.
        attrs: Vec<Attribute>,
        /// The name, without the `'`.
        ident: Ident,
        /// The lifetimes after `:`.
        bounds: Vec<Ident>,
    },
    /// `T: ?Sized + for<'a> Fn(&'a str) = Default`.
    Type {
        /// Its attributes.
        attrs: Vec<Attribute>,
        /// The name.
        ident: Ident,
        /// The bounds after `:`.
        bounds: Vec<Bound>,
        /// The type after `=`.
        default: Option<TokenStream>,
    },
    /// `const N: usize = { 3 + 4 }`.
    Const {
        /// Its attributes.
        attrs: Vec<Attribute>,
        /// The name.
        ident: Ident,
        /// Its type, as written.
        ty: TokenStream,
        /// The value after `=`.
        default: Option<TokenStream>,
        /// Always empty: a bound after a const parameter is rejected as syn
        /// rejects it.  Kept so that the variant's shape does not change.
        bounds: Vec<Bound>,
    },
}

impl GenericParamExt {
    /// The default of a type parameter, parsed.
    pub fn default_type(&self) -> Result<Option<Type>> {
        match self {
            GenericParamExt::Type {
                default: Some(tokens),
                ..
            } => crate::ty::parse_type(tokens.clone()).map(Some),
            _ => Ok(None),
        }
    }

    /// The default of a const parameter, parsed.
    #[cfg(feature = "expr")]
    pub fn const_default(&self) -> Result<Option<crate::expr::Expr>> {
        match self {
            GenericParamExt::Const {
                default: Some(tokens),
                ..
            } => crate::expr::parse_expr(tokens.clone()).map(Some),
            _ => Ok(None),
        }
    }
}

/// One `where` predicate, as written.
#[derive(Debug, Clone)]
pub struct PredicateExt {
    /// The bounded type, e.g. `<T as Trait>::Assoc` or `for<'a> Fn(&'a str)`.
    pub bounded: TokenStream,
    /// The bounds after `:`.
    pub bounds: Vec<Bound>,
}

impl GenericsExt {
    /// Every identifier in the parameters and the predicates.
    pub fn idents(&self) -> Vec<Ident> {
        let mut out = Vec::new();
        for p in &self.params {
            match p {
                GenericParamExt::Lifetime { ident, bounds, .. } => {
                    out.push(ident.clone());
                    out.extend(bounds.iter().cloned());
                }
                GenericParamExt::Type { ident, bounds, .. } => {
                    out.push(ident.clone());
                    for b in bounds {
                        b.idents(&mut out);
                    }
                }
                GenericParamExt::Const {
                    ident, ty, bounds, ..
                } => {
                    out.push(ident.clone());
                    idents_in(ty.clone(), &mut out);
                    for b in bounds {
                        b.idents(&mut out);
                    }
                }
            }
        }
        for pred in &self.where_predicates {
            idents_in(pred.bounded.clone(), &mut out);
            for b in &pred.bounds {
                b.idents(&mut out);
            }
        }
        out
    }
}

fn is_punct(tt: &TokenTree, c: char) -> bool {
    matches!(tt, TokenTree::Punct(p) if p.as_char() == c)
}

fn punct_with(c: char, span: Span) -> TokenTree {
    let mut p = Punct::new(c, Spacing::Alone);
    p.set_span(span);
    TokenTree::Punct(p)
}

/// Render `'ident` with a joint apostrophe: rustc only recognises a lifetime
/// when the `'` is joint with the following identifier.
fn lifetime_tokens(i: &Ident) -> TokenStream {
    let mut apostrophe = Punct::new('\'', Spacing::Joint);
    apostrophe.set_span(i.span());
    let mut out = TokenStream::new();
    out.extend([TokenTree::Punct(apostrophe), TokenTree::Ident(i.clone())]);
    out
}

fn tokens_of(parts: &[TokenTree]) -> TokenStream {
    let mut out = TokenStream::new();
    out.extend(parts.iter().cloned());
    out
}

/// Depth of `<…>`, where the `>` of `->` closes nothing.
#[derive(Default)]
struct AngleDepth {
    depth: isize,
    prev_dash: bool,
}

impl AngleDepth {
    fn step(&mut self, tt: &TokenTree) {
        if let TokenTree::Punct(p) = tt {
            match p.as_char() {
                '<' => self.depth += 1,
                '>' if !self.prev_dash && self.depth > 0 => self.depth -= 1,
                _ => {}
            }
            self.prev_dash = p.as_char() == '-';
        } else {
            self.prev_dash = false;
        }
    }
}

/// Consume tokens until one of `stops` appears at top level (outside groups
/// and angle brackets).  The `>` in `->` does not close an angle.
fn take_until(input: &mut Tokens<'_>, stops: &[char]) -> TokenStream {
    let mut out = TokenStream::new();
    let mut angles = AngleDepth::default();
    while let Some(tt) = input.peek_token() {
        if let TokenTree::Punct(p) = tt {
            let c = p.as_char();
            // `::` is part of a path, never the `:` that starts a bound list.
            if c == ':'
                && stops.contains(&':')
                && matches!(input.get(1), Some(TokenTree::Punct(next)) if next.as_char() == ':')
            {
                out.extend([input[0].clone(), input[1].clone()]);
                input.next_slice(2);
                continue;
            }
            if angles.depth == 0 && stops.contains(&c) {
                break;
            }
        }
        angles.step(tt);
        out.extend(std::iter::once(input[0].clone()));
        input.next_token();
    }
    out
}

/// A `:` in a const parameter's default that is not part of a path or of a
/// closure's typed parameters, as in `const N: usize = 3: Clone`.
fn stray_colon(tokens: &TokenStream) -> Option<Span> {
    let all: Vec<TokenTree> = tokens.clone().into_iter().collect();
    let mut closure_params = false;
    let mut i = 0;
    while i < all.len() {
        match &all[i] {
            TokenTree::Punct(p) if p.as_char() == '|' => {
                if closure_params {
                    closure_params = false;
                } else if i == 0 || matches!(&all[i - 1], TokenTree::Ident(word) if word == "move")
                {
                    closure_params = true;
                }
            }
            TokenTree::Punct(p) if p.as_char() == ':' => {
                let path_sep = p.spacing() == Spacing::Joint
                    && matches!(all.get(i + 1), Some(TokenTree::Punct(next)) if next.as_char() == ':');
                if path_sep {
                    i += 2;
                    continue;
                }
                if !closure_params {
                    return Some(p.span());
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Find a top-level single `:` (skipping `::` and angle-bracketed colons),
/// before the next top-level comma.
fn find_colon(tokens: &[TokenTree]) -> Option<usize> {
    let mut angles = AngleDepth::default();
    let mut i = 0;
    while i < tokens.len() {
        if let TokenTree::Punct(p) = &tokens[i] {
            let c = p.as_char();
            if angles.depth == 0 && c == ',' {
                return None;
            }
            if c == ':' && angles.depth == 0 {
                // A `::` starts with a joint `:`; in `S: ::a::B` the lone `:` comes first.
                if p.spacing() == proc_macro2::Spacing::Joint
                    && tokens.get(i + 1).is_some_and(|tt| is_punct(tt, ':'))
                {
                    i += 2;
                    continue;
                }
                return Some(i);
            }
        }
        angles.step(&tokens[i]);
        i += 1;
    }
    None
}

fn parse_bound(input: &mut Tokens<'_>) -> Result<Bound> {
    if input.is_empty() {
        return Err(SpanError::at(input, "bound"));
    }
    if is_punct(&input[0], '?') {
        let question = input[0].span();
        input.next_token();
        let inner = parse_bound(input)?;
        return Ok(Bound::Maybe {
            question,
            bound: Box::new(inner),
        });
    }
    if matches!(input.first(), Some(TokenTree::Ident(i)) if i == "for")
        && matches!(input.get(1), Some(TokenTree::Punct(p)) if p.as_char() == '<')
    {
        let for_span = input[0].span();
        input.next_token();
        let lifetimes = crate::ty::for_lifetimes_tokens(input)?;
        // The bound after `for<...>` ends where the next one starts, which is
        // where `parse_bound` stops too: no need to copy it out and re-parse.
        if input.is_empty()
            || matches!(input.first(), Some(TokenTree::Punct(p)) if matches!(p.as_char(), '+' | ',' | '='))
        {
            return Err(SpanError::at(input, "higher-ranked bound"));
        }
        let bounds = vec![parse_bound(input)?];
        return Ok(Bound::For {
            for_span,
            lifetimes,
            bounds,
        });
    }
    if input.len() >= 2 && is_punct(&input[0], '\'') && matches!(input[1], TokenTree::Ident(_)) {
        let lt = input[1].clone();
        input.next_slice(2);
        if let TokenTree::Ident(i) = lt {
            return Ok(Bound::Lifetime(i));
        }
        unreachable!()
    }
    let tokens = take_until(input, &['+', ',', '=']);
    if tokens.is_empty() {
        return Err(SpanError::at(input, "bound"));
    }
    Ok(Bound::Trait(tokens))
}

/// `+`-separated bounds, including `?`, `for<'a>` and lifetime bounds; none at all after `T:`.
pub fn bounds_ext(input: &mut Input<'_>) -> Result<Vec<Bound>> {
    crate::tokens::borrowed(input, bounds_ext_tokens)
}

fn bounds_ext_tokens(input: &mut Tokens<'_>) -> Result<Vec<Bound>> {
    if input.is_empty() || matches!(input.first(), Some(TokenTree::Punct(p)) if p.as_char() == ',')
    {
        return Ok(Vec::new());
    }
    let mut out = vec![parse_bound(input)?];
    while matches!(input.first(), Some(TokenTree::Punct(p)) if p.as_char() == '+') {
        input.next_token();
        if input.is_empty()
            || matches!(input.first(), Some(TokenTree::Punct(p)) if p.as_char() == ',')
        {
            break;
        }
        out.push(parse_bound(input)?);
    }
    Ok(out)
}

/// [`bounds_ext`] on a whole stream.
pub fn parse_bounds_ext(tokens: TokenStream) -> Result<Vec<Bound>> {
    crate::parse_stream_tokens(tokens, bounds_ext_tokens)
}

fn parse_param_ext(part: &Tokens<'_>) -> Result<GenericParamExt> {
    let whole = part.peek_finish();
    let mut input = part.clone();
    let attrs = crate::attrs::any_attributes_tokens(&mut input)?;
    if input.is_empty() {
        return Err(SpanError::at(whole, "generic parameter"));
    }
    if is_punct(&input[0], '\'') {
        input.next_token();
        let name = crate::tokens::ident(&mut input)?.clone();
        let mut bounds = Vec::new();
        if matches!(input.first(), Some(TokenTree::Punct(p)) if p.as_char() == ':') {
            input.next_token();
            while let Some(tt) = input.first() {
                if is_punct(tt, '\'') {
                    input.next_token();
                    bounds.push(crate::tokens::ident(&mut input)?.clone());
                } else if is_punct(tt, '+') {
                    input.next_token();
                } else {
                    break;
                }
            }
        }
        if !input.is_empty() && !is_punct(&input[0], ',') {
            return Err(SpanError::at(&input, "`,` or `>`").cut());
        }
        return Ok(GenericParamExt::Lifetime {
            attrs,
            ident: name,
            bounds,
        });
    }
    if matches!(input.first(), Some(TokenTree::Ident(i)) if i == "const") {
        input.next_token();
        let name = crate::tokens::ident(&mut input)?.clone();
        if matches!(input.first(), Some(TokenTree::Punct(p)) if p.as_char() == ':') {
            input.next_token();
        }
        let ty = take_until(&mut input, &['=', ',', ':']);
        if ty.is_empty() {
            return Err(SpanError::at(whole, "const parameter type"));
        }
        let default = if matches!(input.first(), Some(TokenTree::Punct(p)) if p.as_char() == '=') {
            input.next_token();
            let value = take_until(&mut input, &[',']);
            if value.is_empty() {
                return Err(SpanError::at(whole, "const parameter default"));
            }
            if let Some(span) = stray_colon(&value) {
                return Err(SpanError::new(span, "`,`").cut());
            }
            Some(value)
        } else {
            None
        };
        // `const N: usize: Clone` is not Rust: a const parameter has a type and
        // a default, nothing after them.
        if !input.is_empty() && !is_punct(&input[0], ',') {
            return Err(SpanError::at(&input, "`,`").cut());
        }
        return Ok(GenericParamExt::Const {
            attrs,
            ident: name,
            ty,
            default,
            bounds: Vec::new(),
        });
    }
    let name = crate::tokens::ident(&mut input)?.clone();
    let bounds = if matches!(input.first(), Some(TokenTree::Punct(p)) if p.as_char() == ':') {
        input.next_token();
        bounds_ext_tokens(&mut input)?
    } else {
        Vec::new()
    };
    let default = if matches!(input.first(), Some(TokenTree::Punct(p)) if p.as_char() == '=') {
        input.next_token();
        let value = take_until(&mut input, &[',']);
        if value.is_empty() {
            return Err(SpanError::at(whole, "type parameter default"));
        }
        Some(value)
    } else {
        None
    };
    Ok(GenericParamExt::Type {
        attrs,
        ident: name,
        bounds,
        default,
    })
}

/// Parse optional `<...>` and a following `where ...` clause, with the full
/// bound grammar.
pub fn generics_ext(input: &mut Input<'_>) -> Result<GenericsExt> {
    crate::tokens::borrowed(input, generics_ext_tokens)
}

fn generics_ext_tokens(input: &mut Tokens<'_>) -> Result<GenericsExt> {
    let mut rv = GenericsExt::default();
    if matches!(input.first(), Some(TokenTree::Punct(p)) if p.as_char() == '<') {
        let (inner, open) = crate::path::angle_inner_tokens(input)?;
        rv.open = Some(open);
        let mut params = Tokens::new(inner);
        loop {
            // What the split on commas left empty between two of them.
            while matches!(params.first(), Some(tt) if is_punct(tt, ',')) {
                params.next_token();
            }
            if params.is_empty() {
                break;
            }
            rv.params.push(parse_param_ext(&mut params)?);
            // A parameter ends at a comma; what it left before one is dropped,
            // as the split part was.
            skip_to_comma(&mut params);
        }
    }
    if matches!(input.first(), Some(TokenTree::Ident(i)) if i == "where") {
        input.next_token();
        rv.where_predicates = where_predicates_ext_tokens(input)?;
    }
    Ok(rv)
}

/// [`generics_ext`] on a whole stream.
pub fn parse_generics_ext(tokens: TokenStream) -> Result<GenericsExt> {
    crate::parse_stream_tokens(tokens, generics_ext_tokens)
}

/// Parse a comma-separated list of where predicates with the full grammar.
pub fn where_predicates_ext(input: &mut Input<'_>) -> Result<Vec<PredicateExt>> {
    crate::tokens::borrowed(input, where_predicates_ext_tokens)
}

fn where_predicates_ext_tokens(input: &mut Tokens<'_>) -> Result<Vec<PredicateExt>> {
    let mut predicates = Vec::new();
    loop {
        // What the split on commas left empty between two of them.
        while matches!(input.first(), Some(tt) if is_punct(tt, ',')) {
            input.next_token();
        }
        if input.is_empty() {
            break;
        }
        let all = input.peek_finish();
        let Some(colon) = find_colon(all) else {
            return Err(SpanError::at(all, "`:`"));
        };
        let bounded = tokens_of(&all[..colon]);
        if bounded.is_empty() {
            return Err(SpanError::at(all, "bounded type"));
        }
        input.next_slice(colon + 1);
        let bounds = bounds_ext_tokens(input)?;
        predicates.push(PredicateExt { bounded, bounds });
        // Bounds stop before a bound that is not one, as the split part did.
        skip_to_comma(input);
        if !input.is_empty() {
            input.next_token();
        }
    }
    Ok(predicates)
}

/// Skips to the next top-level comma, leaving it in the input.
fn skip_to_comma(input: &mut Tokens<'_>) {
    let mut angles = AngleDepth::default();
    while let Some(tt) = input.first() {
        if let TokenTree::Punct(p) = tt {
            if angles.depth == 0 && p.as_char() == ',' {
                break;
            }
        }
        angles.step(tt);
        input.next_token();
    }
}

fn ty_from_tokens(tokens: &TokenStream) -> Type {
    crate::parse_stream_tokens(tokens.clone(), ty_tokens)
        .unwrap_or_else(|_| Type::Opaque(tokens.clone()))
}

fn bound_to_type(bound: &Bound) -> Type {
    match bound {
        Bound::Lifetime(lt) => Type::Lifetime(lt.clone()),
        Bound::Maybe { bound, .. } => Type::Maybe(Box::new(bound_to_type(bound))),
        _ => ty_from_tokens(&bound.tokens()),
    }
}

fn to_legacy(ext: &GenericsExt) -> Generics {
    let mut params = Vec::new();
    let mut predicates = Vec::new();
    for p in &ext.params {
        match p {
            GenericParamExt::Lifetime {
                attrs,
                ident,
                bounds,
            } => {
                params.push(GenericParam::Lifetime {
                    attrs: attrs.clone(),
                    ident: ident.clone(),
                    bounds: bounds.iter().cloned().map(Type::Lifetime).collect(),
                });
            }
            GenericParamExt::Type {
                attrs,
                ident,
                bounds,
                default,
            } => params.push(GenericParam::Type {
                attrs: attrs.clone(),
                ident: ident.clone(),
                bounds: bounds.iter().map(bound_to_type).collect(),
                default: default.clone(),
            }),
            GenericParamExt::Const {
                attrs,
                ident,
                ty,
                default,
                ..
            } => params.push(GenericParam::Const {
                attrs: attrs.clone(),
                ident: ident.clone(),
                ty: ty_from_tokens(ty),
                default: default.clone(),
            }),
        }
    }
    predicates.extend(ext.where_predicates.iter().map(|p| WherePredicate {
        bounded: ty_from_tokens(&p.bounded),
        bounds: p.bounds.iter().map(bound_to_type).collect(),
    }));
    Generics {
        params,
        where_clause: (!predicates.is_empty()).then_some(WhereClause { predicates }),
        open: ext.open,
    }
}

/// Parse optional `<...>` and a following `where ...` clause.
pub fn generics(input: &mut Input<'_>) -> Result<Generics> {
    crate::tokens::borrowed(input, generics_tokens)
}

pub(crate) fn generics_tokens(input: &mut Tokens<'_>) -> Result<Generics> {
    Ok(to_legacy(&generics_ext_tokens(input)?))
}

/// Parse one generic parameter, as in `<T: Clone = u8>`.
pub fn parse_generic_param(tokens: TokenStream) -> Result<GenericParam> {
    let all = token_vec(crate::flatten_invisible_groups(tokens));
    let span = all
        .first()
        .map(TokenTree::span)
        .unwrap_or_else(Span::call_site);
    let mut parts: Vec<Vec<TokenTree>> = split_commas(&all)
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect();
    if parts.len() != 1 {
        return Err(SpanError::new_owned(span, "one generic parameter"));
    }
    let part = parts.remove(0);
    let ext = parse_param_ext(&Tokens::new(&part))?;
    let mut legacy = to_legacy(&GenericsExt {
        params: vec![ext],
        where_predicates: Vec::new(),
        open: None,
    });
    Ok(legacy.params.remove(0))
}

/// Parse a `where` clause, with or without the `where` keyword, as in
/// `where T: Clone, U: Send`.
pub fn parse_where_clause(tokens: TokenStream) -> Result<WhereClause> {
    let all = token_vec(crate::flatten_invisible_groups(tokens));
    let mut input = Tokens::new(&all);
    if matches!(input.first(), Some(TokenTree::Ident(word)) if word == "where") {
        input.next_token();
    }
    Ok(WhereClause {
        predicates: where_predicates_tokens(&mut input)?,
    })
}

/// Parse one `where` predicate, as in `T: Clone + Send`.
pub fn parse_where_predicate(tokens: TokenStream) -> Result<WherePredicate> {
    let span = tokens
        .clone()
        .into_iter()
        .next()
        .map(|token| token.span())
        .unwrap_or_else(Span::call_site);
    let mut predicates = parse_where_clause(tokens)?.predicates;
    if predicates.len() != 1 {
        return Err(SpanError::new_owned(span, "one where predicate"));
    }
    Ok(predicates.remove(0))
}

/// Parse a comma-separated list of where predicates, as in an attribute like `bound(T: Clone)`.
pub fn where_predicates(input: &mut Input<'_>) -> Result<Vec<WherePredicate>> {
    crate::tokens::borrowed(input, where_predicates_tokens)
}

pub(crate) fn where_predicates_tokens(input: &mut Tokens<'_>) -> Result<Vec<WherePredicate>> {
    // In a derive input the `where` clause is followed by the item's `;`; that
    // semicolon is not a predicate and must not be rendered into `impl` headers.
    let all = input.peek_finish();
    let mut end = all.len();
    while end > 0 && matches!(&all[end - 1], TokenTree::Punct(p) if p.as_char() == ';') {
        end -= 1;
    }
    let mut trimmed = Tokens::new(&all[..end]);
    let ext = where_predicates_ext_tokens(&mut trimmed)?;
    input.next_slice(all.len());
    Ok(ext
        .iter()
        .map(|p| WherePredicate {
            bounded: ty_from_tokens(&p.bounded),
            bounds: p.bounds.iter().map(bound_to_type).collect(),
        })
        .collect())
}

/// Parse a standalone `<...> where ...` token stream.
pub fn parse_generics(tokens: TokenStream) -> Result<Generics> {
    crate::parse_stream_tokens(tokens, generics_tokens)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_and_where() {
        let g = parse_generics(
            "<'a, T: Clone + Send, const N: usize> where T: 'a, Vec<T>: Clone"
                .parse()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(g.params.len(), 3);
        assert!(matches!(g.params[0], GenericParam::Lifetime { .. }));
        match &g.params[1] {
            GenericParam::Type { ident, bounds, .. } => {
                assert_eq!(ident.to_string(), "T");
                assert_eq!(bounds.len(), 2);
            }
            _ => panic!(),
        }
        assert!(matches!(g.params[2], GenericParam::Const { .. }));
        let wc = g.where_clause.unwrap();
        assert_eq!(wc.predicates.len(), 2);
    }

    #[test]
    fn where_bound_with_a_leading_path_separator() {
        let generics = parse_generics("<S> where S: ::serde::Ser".parse().unwrap()).unwrap();
        let predicate = &generics.where_clause.unwrap().predicates[0];
        assert!(matches!(predicate.bounded, Type::Path(_)), "{predicate:?}");
        assert!(
            matches!(predicate.bounds[..], [Type::Path(_)]),
            "{predicate:?}"
        );
    }

    #[test]
    fn maybe_bounds_and_hrtb() {
        let ext = parse_generics_ext(
            "<T: ?Sized + for<'a> Fn(&'a str) -> bool> where U: ?Clone"
                .parse()
                .unwrap(),
        )
        .unwrap();
        let GenericParamExt::Type { bounds, .. } = &ext.params[0] else {
            panic!()
        };
        assert_eq!(bounds.len(), 2);
        match &bounds[0] {
            Bound::Maybe { bound, .. } => {
                assert!(matches!(**bound, Bound::Trait(_)));
            }
            other => panic!("expected ? bound, got {other:?}"),
        }
        match &bounds[1] {
            Bound::For {
                lifetimes, bounds, ..
            } => {
                assert_eq!(lifetimes.len(), 1);
                assert_eq!(lifetimes[0].ident.to_string(), "a");
                assert!(matches!(&bounds[0], Bound::Trait(_)));
            }
            other => panic!("expected for bound, got {other:?}"),
        }
        // The legacy view keeps both bounds and their original tokens.
        let legacy =
            parse_generics("<T: ?Sized + for<'a> Fn(&'a str) -> bool>".parse().unwrap()).unwrap();
        match &legacy.params[0] {
            GenericParam::Type { bounds, .. } => {
                assert_eq!(bounds.len(), 2);
                assert!(matches!(bounds[0], Type::Maybe(_)), "{bounds:?}");
            }
            _ => panic!(),
        }
    }

    #[test]
    fn const_defaults_with_block_expression() {
        let ext = parse_generics_ext("<const N: usize = { 3 + 4 }>".parse().unwrap()).unwrap();
        let GenericParamExt::Const {
            ident, ty, default, ..
        } = &ext.params[0]
        else {
            panic!()
        };
        assert_eq!(ident.to_string(), "N");
        assert_eq!(ty.to_string(), "usize");
        let tokens = token_vec(default.clone().unwrap());
        assert!(matches!(
            tokens.first(),
            Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace
        ));

        let legacy = parse_generics("<const N: usize = { 3 + 4 }>".parse().unwrap()).unwrap();
        match &legacy.params[0] {
            GenericParam::Const {
                ident, ty, default, ..
            } => {
                assert_eq!(ident.to_string(), "N");
                assert_eq!(ty.idents()[0].to_string(), "usize");
                assert_eq!(default.as_ref().unwrap().to_string(), "{ 3 + 4 }");
            }
            _ => panic!(),
        }
    }

    #[test]
    fn lifetime_params_reject_trailing_tokens() {
        for bad in ["<'a: 'b junk>", "<'a junk>", "<'a: 'b + junk>"] {
            let error = parse_generics(bad.parse().unwrap()).unwrap_err();
            assert!(error.is_cut(), "{bad}: {error:?}");
        }
        assert!(parse_generics("<'a: 'b + 'c, T>".parse().unwrap()).is_ok());
    }

    #[test]
    fn lifetime_bounds_on_every_kind() {
        let ext =
            parse_generics_ext("<'a: 'b + 'c, T: 'a, const N: usize>".parse().unwrap()).unwrap();
        match &ext.params[0] {
            GenericParamExt::Lifetime { ident, bounds, .. } => {
                assert_eq!(ident.to_string(), "a");
                assert_eq!(
                    bounds.iter().map(ToString::to_string).collect::<Vec<_>>(),
                    ["b", "c"]
                );
            }
            _ => panic!(),
        }
        match &ext.params[1] {
            GenericParamExt::Type { bounds, .. } => {
                assert!(matches!(&bounds[0], Bound::Lifetime(_)));
            }
            _ => panic!(),
        }
        assert!(matches!(&ext.params[2], GenericParamExt::Const { .. }));
        assert_eq!(
            ext.idents()
                .into_iter()
                .map(|i| i.to_string())
                .collect::<Vec<_>>(),
            ["a", "b", "c", "T", "a", "N", "usize"]
        );
    }

    #[test]
    fn const_params_reject_bounds_like_syn() {
        for bad in ["<const N: usize: Clone>", "<const N: usize = 3: Clone>"] {
            let error = parse_generics(bad.parse().unwrap()).unwrap_err();
            assert_eq!(error.expected, "`,`", "{bad}: {error:?}");
        }
        // A const parameter after a type parameter still reads its type.
        let ext = parse_generics_ext("<T, const N: usize>".parse().unwrap()).unwrap();
        assert_eq!(ext.params.len(), 2);
    }

    #[test]
    fn where_clause_with_qself_and_hrtb() {
        let ext = parse_generics_ext(
            "<T> where <T as Iterator<Item = u8>>::Item: for<'a> Fn(&'a str) + 'a"
                .parse()
                .unwrap(),
        )
        .unwrap();
        let pred = &ext.where_predicates[0];
        assert_eq!(
            pred.bounded.to_string(),
            "< T as Iterator < Item = u8 >>:: Item"
        );
        assert_eq!(pred.bounds.len(), 2);
        assert!(matches!(&pred.bounds[0], Bound::For { .. }));
        assert!(matches!(&pred.bounds[1], Bound::Lifetime(_)));

        // `::` inside a bounded path must not be mistaken for the `:`.
        let ext = parse_generics_ext("where std::fmt::Debug: Clone".parse().unwrap()).unwrap();
        assert_eq!(
            ext.where_predicates[0].bounded.to_string(),
            "std :: fmt :: Debug"
        );
    }

    #[test]
    fn bound_tokens_round_trip() {
        let bounds = parse_bounds_ext(
            "for<'a, 'b> Fn(&'a str) -> &'b str + ?Sized"
                .parse()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(bounds.len(), 2);
        let again = parse_bounds_ext(bounds[0].tokens()).unwrap();
        assert!(matches!(&again[0], Bound::For { .. }));
        let mut ids = Vec::new();
        again[0].idents(&mut ids);
        let names: Vec<String> = ids.into_iter().map(|i| i.to_string()).collect();
        assert_eq!(names, ["a", "b", "Fn", "a", "str", "b", "str"]);
    }

    #[test]
    fn reconstructed_lifetimes_have_joint_apostrophes() {
        let bounds = parse_bounds_ext("for<'a> Fn(&'a str) + 'b".parse().unwrap()).unwrap();
        for b in &bounds {
            let tt = token_vec(b.tokens());
            assert!(
                tt.iter().any(|t| matches!(
                    t,
                    TokenTree::Punct(p) if p.as_char() == '\'' && p.spacing() == Spacing::Joint
                )),
                "lifetime apostrophe must be joint: {b:?}"
            );
        }
    }

    #[test]
    fn higher_ranked_bounds_keep_lifetime_bounds() {
        for src in ["for < # [x] 'a : 'b + 'c > Fn (& 'a str)", "for < > Fn ()"] {
            let bounds = parse_bounds_ext(src.parse().unwrap()).unwrap();
            assert_eq!(bounds[0].tokens().to_string(), src);
        }
    }

    #[test]
    fn legacy_where_predicates_accept_extended_bounds() {
        // `deser_attrs.rs` calls `where_predicates` for `bound(...)`; it must
        // consume the same extended grammar as `generics`.
        let tokens: TokenStream = "T: ?Sized + for<'a> Fn(&'a str), U: 'b".parse().unwrap();
        let all = token_vec(tokens);
        let mut input: Input<'_> = &all;
        let preds = where_predicates(&mut input).unwrap();
        assert!(input.is_empty());
        assert_eq!(preds.len(), 2);
        assert_eq!(preds[0].bounds.len(), 2);
        assert_eq!(preds[1].bounds.len(), 1);
        // Lifetime bounds may be represented as a synthetic path or kept
        // opaque to retain the apostrophe; the identifier must survive either way.
        assert_eq!(
            preds[1].bounds[0]
                .idents()
                .into_iter()
                .map(|i| i.to_string())
                .collect::<Vec<_>>(),
            ["b"]
        );
    }

    #[test]
    fn lifetime_bounds_stay_on_the_parameter() {
        let g = parse_generics("<'a: 'b + 'static, T>".parse().unwrap()).unwrap();
        assert!(g.where_clause.is_none());
        let GenericParam::Lifetime { bounds, .. } = &g.params[0] else {
            panic!("expected a lifetime")
        };
        assert_eq!(bounds.len(), 2);
        assert!(matches!(bounds[0], Type::Lifetime(_)), "{bounds:?}");
        assert!(matches!(bounds[1], Type::Lifetime(_)), "{bounds:?}");
    }

    #[test]
    fn params_are_iterated_by_kind() {
        let mut g = parse_generics("<'a, T: Clone, const N: usize, U>".parse().unwrap()).unwrap();
        let names = |params: Vec<&GenericParam>| {
            params
                .into_iter()
                .map(|param| match param {
                    GenericParam::Lifetime { ident, .. }
                    | GenericParam::Type { ident, .. }
                    | GenericParam::Const { ident, .. } => ident.to_string(),
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(names(g.params().collect()), ["a", "T", "N", "U"]);
        assert_eq!(names(g.lifetimes().collect()), ["a"]);
        assert_eq!(names(g.type_params().collect()), ["T", "U"]);
        assert_eq!(names(g.const_params().collect()), ["N"]);

        for param in g.type_params_mut() {
            if let GenericParam::Type { ident, .. } = param {
                ident.set_span(Span::call_site());
            }
        }
        assert_eq!(g.lifetimes_mut().count(), 1);
        assert_eq!(g.const_params_mut().count(), 1);
        assert_eq!(g.params_mut().count(), 4);
    }

    #[test]
    fn parameters_become_generic_arguments() {
        use quote::ToTokens;
        let g = parse_generics("<'a, T, const N: usize>".parse().unwrap()).unwrap();
        let args: Vec<String> = g
            .params
            .iter()
            .map(|param| param.to_generic_argument().to_token_stream().to_string())
            .collect();
        assert_eq!(args, ["'a", "T", "N"]);
    }

    #[test]
    fn make_where_clause_creates_it_once() {
        let mut g = parse_generics("<T>".parse().unwrap()).unwrap();
        assert!(g.where_clause.is_none());
        let wc = g.make_where_clause();
        assert!(wc.is_empty());
        wc.push(WherePredicate {
            bounded: Type::Opaque("T".parse().unwrap()),
            bounds: Vec::new(),
        });
        assert_eq!(g.make_where_clause().len(), 1);
        assert_eq!(g.where_clause.unwrap().iter().count(), 1);
    }

    #[test]
    fn bounds_ext_consumes_parenthesised_fn_bounds() {
        let bounds = parse_bounds_ext("Fn(u8) -> bool + Send + ?Sized".parse().unwrap()).unwrap();
        assert_eq!(bounds.len(), 3);
        assert!(matches!(&bounds[0], Bound::Trait(_)));
        assert_eq!(bounds[0].tokens().to_string(), "Fn (u8) -> bool");
        assert!(matches!(&bounds[2], Bound::Maybe { .. }));
    }

    #[test]
    fn entry_points_splice_invisible_groups() {
        // A fragment like `$t:ty` arrives as one invisible group.
        let param = parse_generic_param(crate::test_support::invisible("T: Clone")).unwrap();
        assert!(matches!(param, GenericParam::Type { .. }));

        let clause =
            parse_where_clause(crate::test_support::invisible("where T: Clone, U: Send")).unwrap();
        assert_eq!(clause.predicates.len(), 2);
    }

    #[test]
    fn angle_depth_is_shared_by_the_scans() {
        let depth = |source: &str| {
            let mut angles = AngleDepth::default();
            for tt in token_vec(source.parse().unwrap()) {
                angles.step(&tt);
            }
            angles.depth
        };
        assert_eq!(depth("Fn() -> u8"), 0);
        assert_eq!(depth("Vec<Fn() -> u8>"), 0);
        assert_eq!(depth("Vec<T"), 1);
        // Every `<` opens, even after a literal: this scan is no comparison.
        assert_eq!(depth("a < b"), 1);

        let stop = |source: &str, stops: &[char]| {
            take_until(&mut Tokens::new(&token_vec(source.parse().unwrap())), stops).to_string()
        };
        assert_eq!(stop("Fn() -> u8, T", &[',']), "Fn () -> u8");
        assert_eq!(stop("Vec<Fn() -> u8>, T", &[',']), "Vec < Fn () -> u8 >");
        // An unbalanced `<` keeps the comma inside the angle.
        assert_eq!(stop("Vec<T, U", &[',']), "Vec < T , U");

        let colon = |source: &str| find_colon(&token_vec(source.parse().unwrap()));
        assert_eq!(colon("T: Fn() -> u8"), Some(1));
        assert_eq!(colon("T<A, B>: C"), Some(6));
        assert_eq!(colon("T, U: V"), None);

        let skip = |source: &str| {
            let all = token_vec(source.parse().unwrap());
            let mut input = Tokens::new(&all);
            skip_to_comma(&mut input);
            input.peek_finish().len()
        };
        assert_eq!(skip("Fn() -> u8, T"), 2);
        assert_eq!(skip("A<B, C>, D"), 2);
        assert_eq!(skip("Vec<T, U"), 0);
    }
}
