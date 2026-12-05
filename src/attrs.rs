//! Feature `attrs`: attributes, and the parsers to write a helper attribute's grammar with.
//!
//! A derive reads its options with [`Attribute::parse_args`] and a grammar over
//! [`Tokens`]: [`key`] for an option's name, then [`eq`], [`parens`] or nothing,
//! with [`list`] around them.  See the [crate documentation](crate) for an example.
//! [`MetaItem`] and [`meta_list`] are the older API, which reads every entry the same way.

pub use crate::lit::{unescape, unquote};
use crate::tokens::{
    at, borrowed, eat, eat_path_sep, group, ident, inside, next, parse_inside, Next, Tokens, P,
};
use crate::{
    parse_stream, token_vec, Angles, Delimiter, Group, Ident, Input, Result, SharedStr, Span,
    SpanError, TokenStream, TokenTree,
};
use quote::ToTokens;
use winnow::combinator::{alt, cut_err, dispatch, empty, eof, peek, preceded, terminated};
use winnow::prelude::*;
use winnow::stream::Stream;
use winnow::token::any;

/// A parsed `#[path(...)]` attribute.
#[derive(Debug, Clone)]
pub struct Attribute {
    /// The name as written, `a::b` for a qualified one: compare it with `==`.
    pub path: SharedStr,
    /// The entries of `#[path(...)]`, read as [`MetaItem`]s; empty for other forms and other macros' attributes.
    pub meta: Vec<MetaItem>,
    /// The whole attribute as it was written, from the `#`.
    pub tokens: TokenStream,
    /// The `#`.
    pub span: Span,
    /// The tokens inside `#[path(...)]`, kept so that [`Attribute::parse_args`] can lend them.
    args: Option<Vec<TokenTree>>,
    /// The closing `)`, or the `]` without a list: where errors at the end point.
    close: Span,
}

/// Emits the attribute as it was written.
impl ToTokens for Attribute {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        tokens.extend(self.tokens.clone());
    }
}

/// A name that can be qualified: `skip`, `serde::rename` or `::a::b`.
#[derive(Debug, Clone)]
pub struct AttrPath {
    /// Whether it starts with `::`.
    pub leading_colon: bool,
    /// The names between the `::`s.
    pub segments: Vec<Ident>,
    /// The span of the first token.
    pub span: Span,
}

impl AttrPath {
    /// The name, if it is not qualified: `skip`, but not `foo::skip` or
    /// `::skip`.
    pub fn ident(&self) -> Option<&Ident> {
        match self.segments.as_slice() {
            [ident] if !self.leading_colon => Some(ident),
            _ => None,
        }
    }

    /// Whether this is exactly the unqualified `name`.
    pub fn is(&self, name: &str) -> bool {
        self.ident()
            .is_some_and(|ident| crate::ident_is(ident, name))
    }

    /// The first name, qualified or not.
    pub fn first(&self) -> Option<&Ident> {
        self.segments.first()
    }

    /// Every name, for code that has to check them all.
    pub fn idents(&self) -> Vec<Ident> {
        self.segments.clone()
    }
}

impl From<Ident> for AttrPath {
    fn from(ident: Ident) -> Self {
        Self {
            leading_colon: false,
            span: ident.span(),
            segments: vec![ident],
        }
    }
}

impl std::fmt::Display for AttrPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (index, segment) in self.segments.iter().enumerate() {
            if index > 0 || self.leading_colon {
                f.write_str("::")?;
            }
            write!(f, "{segment}")?;
        }
        Ok(())
    }
}

impl ToTokens for AttrPath {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        for (index, segment) in self.segments.iter().enumerate() {
            if index > 0 || self.leading_colon {
                let span = segment.span();
                tokens.extend(quote::quote_spanned!(span=> ::));
            }
            segment.to_tokens(tokens);
        }
    }
}

/// `a::b::c`
fn segments(input: &mut Tokens<'_>) -> Result<Vec<Ident>> {
    let mut segments = vec![ident(input)?.clone()];
    while eat_path_sep(input) {
        segments.push(cut_err(ident).parse_next(input)?.clone());
    }
    Ok(segments)
}

/// A name that can be qualified, and can start with `::`.
fn name(input: &mut Tokens<'_>) -> Result<AttrPath> {
    let span = input.first().map_or_else(Span::call_site, TokenTree::span);
    Ok(AttrPath {
        leading_colon: eat_path_sep(input),
        segments: segments(input)?,
        span,
    })
}

/// An option's name in an attribute grammar, like `skip` or `xml::ns`.
pub fn key(input: &mut Tokens<'_>) -> Result<AttrPath> {
    name.context("an option").parse_next(input)
}

/// `= value`
pub fn eq<'t, T>(
    value: impl Parser<Tokens<'t>, T, SpanError>,
) -> impl Parser<Tokens<'t>, T, SpanError> {
    preceded(P('=').context("`=`"), value)
}

/// `(...)`, all of it read by `inner`.  Its tokens are not the attribute's, so `inner` cannot return slices of them.
pub fn parens<'t, T>(
    inner: impl FnMut(&mut Tokens<'_>) -> Result<T>,
) -> impl Parser<Tokens<'t>, T, SpanError> {
    inside(Delimiter::Parenthesis, "`)`", inner)
}

/// A string literal, raw or not, unescaped.
pub fn lit_str(input: &mut Tokens<'_>) -> Result<SharedStr> {
    any.verify_map(|token: &TokenTree| match token {
        TokenTree::Literal(literal) => crate::lit::unquote_text(&literal.to_string()),
        _ => None,
    })
    .context("a string")
    .parse_next(input)
}

/// `item (, item)* ,?`, as the options in `#[arg(skip, name = "x",)]` are.  An element that fails
/// before the end of the input is an error, with the element's own message.
pub fn list<'t, T>(
    mut item: impl Parser<Tokens<'t>, T, SpanError>,
) -> impl Parser<Tokens<'t>, Vec<T>, SpanError> {
    move |input: &mut Tokens<'t>| {
        let mut items = Vec::new();
        list_loop(input, &mut |input| Ok(items.push(item.parse_next(input)?)))?;
        Ok(items)
    }
}

/// [`list`]'s loop, not generic, so that each grammar does not compile its own copy.
fn list_loop<'t>(
    input: &mut Tokens<'t>,
    item: &mut dyn FnMut(&mut Tokens<'t>) -> Result<()>,
) -> Result<()> {
    loop {
        if input.is_empty() {
            return Ok(());
        }
        item(input).map_err(SpanError::cut)?;
        let after = input.checkpoint();
        if P(',').parse_next(input).is_err() {
            input.reset(&after);
            return Ok(());
        }
    }
}

/// What a value is followed by: `,` or the end of the arguments.
fn value_end(input: &mut Tokens<'_>) -> Result<()> {
    peek(alt((P(',').void(), eof.void()))).parse_next(input)
}

/// An error with the derive's own words, no `expected` put in front.
fn said(span: Span, message: &'static str) -> SpanError {
    SpanError {
        message: Some(SharedStr::Borrowed(message)),
        ..SpanError::new(span, "error")
    }
    .cut()
}

/// `= value`, ending at `,` or the end.  Otherwise `message`, at the value's first token,
/// or at `key` when there is none, as in `#[arg(name)]` or `#[arg(name = ,)]`.
pub fn value_or<'t, T>(
    key: Span,
    message: &'static str,
    mut value: impl Parser<Tokens<'t>, T, SpanError>,
) -> impl Parser<Tokens<'t>, T, SpanError> {
    move |input: &mut Tokens<'t>| {
        let at = match &input[..] {
            [eq, TokenTree::Punct(p), ..] if is_punct_tt(eq, '=') && p.as_char() == ',' => key,
            [eq, value, ..] if is_punct_tt(eq, '=') => value.span(),
            [TokenTree::Group(group), ..] => group.span(),
            _ => key,
        };
        match preceded(P('='), terminated(value.by_ref(), value_end)).parse_next(input) {
            Err(error) if !error.cut => Err(said(at, message)),
            result => result,
        }
    }
}

/// `item`, ending at `,` or the end, or `message` at its first token.  At the end of the input
/// it fails without committing, so that a [`list`] can end there.
pub fn item_or<'t, T>(
    message: &'static str,
    mut item: impl Parser<Tokens<'t>, T, SpanError>,
) -> impl Parser<Tokens<'t>, T, SpanError> {
    move |input: &mut Tokens<'t>| {
        let Some(span) = input.first().map(TokenTree::span) else {
            return Err(SpanError::new(Span::call_site(), "an item"));
        };
        match terminated(item.by_ref(), value_end).parse_next(input) {
            Err(error) if !error.cut => Err(said(span, message)),
            result => result,
        }
    }
}

/// `(item, ...)`, each element read by `item` or reported with `message`.
pub fn parens_list<'t, T>(
    message: &'static str,
    mut item: impl FnMut(&mut Tokens<'_>) -> Result<T>,
) -> impl Parser<Tokens<'t>, Vec<T>, SpanError> {
    parens(move |input: &mut Tokens<'_>| list(item_or(message, &mut item)).parse_next(input))
}

/// A value whose grammar the derive does not know: the tokens up to the next comma outside
/// `<...>` and the parameters of a closure that starts it.  A heuristic: a `<` that is never
/// closed counts as a comparison, but `a < b, c > d` is read as one value.
pub fn opaque<'t>(input: &mut Tokens<'t>) -> Result<&'t [TokenTree]> {
    Ok(input.next_slice(value_len(input)))
}

/// An expression value, as the tokens it was written with.  The expression decides where it
/// ends, so `|a, b| a < b, next` stops before `, next`.  Only its extent is checked; rustc reads it.
#[cfg(feature = "attr-values")]
pub fn expr<'t>(input: &mut Tokens<'t>) -> Result<&'t [TokenTree]> {
    match crate::extent::expr(input) {
        Ok(len) => Ok(input.next_slice(len)),
        Err((at, expected)) => Err(SpanError::new(
            input.get(at).map_or_else(Span::call_site, TokenTree::span),
            expected,
        )),
    }
}

/// Parse a `::`-separated attribute name or key, with an optional leading `::`.
pub fn attr_path(input: &mut Input<'_>) -> Result<AttrPath> {
    borrowed(input, name)
}

/// How a [`MetaItem`] was written.
#[derive(Debug, Clone)]
pub enum MetaKind {
    /// `name`
    Flag,
    /// `name = value`, with the tokens after the `=`.
    Value(TokenStream),
    /// `name(...)`, with the group.  Only an attribute can use `[...]` or `{...}`.
    List(Group),
}

/// One `name`, `name = value` or `name(...)` entry inside an attribute.
#[derive(Debug, Clone)]
pub struct MetaItem {
    /// The name before the value or the list.
    pub path: AttrPath,
    /// How it was written, with its value or list.
    pub kind: MetaKind,
    /// Span covering the whole entry (`flag`, `key = value` or `key(...)`),
    /// not only the key.  Joins the first and last token when the compiler
    /// supports it and falls back to the first token's span otherwise.
    pub span: Span,
}

/// Emits the entry in the form it was written in.
impl ToTokens for MetaItem {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let path = &self.path;
        tokens.extend(match &self.kind {
            MetaKind::Flag => quote::quote!(#path),
            MetaKind::Value(value) => quote::quote!(#path = #value),
            MetaKind::List(group) => quote::quote!(#path #group),
        });
    }
}

impl MetaItem {
    /// The tokens after the `=`.  `None` for `name` and for `name(...)`.
    pub fn value(&self) -> Option<&TokenStream> {
        match &self.kind {
            MetaKind::Value(value) => Some(value),
            MetaKind::Flag | MetaKind::List(_) => None,
        }
    }

    /// The value as an unquoted string, if it is a string literal.
    pub fn value_str(&self) -> Option<SharedStr> {
        let raw = self.value()?;
        let mut iter = raw.clone().into_iter();
        match iter.next()? {
            TokenTree::Literal(lit) => {
                let s = lit.to_string();
                Some(SharedStr::Owned(
                    s.strip_prefix('"')
                        .and_then(|s| s.strip_suffix('"'))
                        .unwrap_or(&s)
                        .to_string(),
                ))
            }
            _ => None,
        }
    }

    /// Like `value_str`, but also understands raw strings and escapes.
    pub fn unquoted(&self) -> Option<SharedStr> {
        unquote(self.value()?)
    }

    /// The value as a decoded character, for forms like `short = 'o'`.
    pub fn as_char(&self) -> Option<char> {
        unquote_char(self.value()?)
    }

    /// The string literals of a list like `alias("a", "b")` or
    /// `alias = ["a", "b"]`.  Returns `None` unless every element is a string
    /// literal; a trailing comma is allowed.
    pub fn value_str_list(&self) -> Option<Vec<SharedStr>> {
        match &self.kind {
            MetaKind::Flag => None,
            // `= ("a", "b")` is an expression, not a list.
            MetaKind::Value(value) => match value.clone().into_iter().next() {
                Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Bracket => {
                    string_list_tokens(value)
                }
                _ => None,
            },
            MetaKind::List(group) => string_list_tokens(&group.to_token_stream()),
        }
    }

    /// Span covering all tokens of this entry, not just the key.
    pub fn full_span(&self) -> Span {
        self.span
    }

    /// Syn-style alias of [`MetaItem::full_span`].
    ///
    /// Note: `error::Spanned::span` still reports the key's span for
    /// compatibility; use `Spanned::span(&item)` explicitly to get that.
    pub fn span(&self) -> Span {
        self.span
    }
}

/// Decode a character literal token stream such as `'o'`, `'\n'`, `'\x6F'`
/// or `'\u{1F600}'`.  Returns `None` for anything that is not exactly one
/// decoded character.
pub fn unquote_char(tokens: &TokenStream) -> Option<char> {
    let raw = tokens.to_string();
    let body = raw.strip_prefix('\'')?.strip_suffix('\'')?;
    if body.is_empty() {
        return None;
    }
    let decoded = unescape(body);
    let mut chars = decoded.chars();
    let ch = chars.next()?;
    chars.next().is_none().then_some(ch)
}

fn is_string_literal_text(text: &str) -> bool {
    text.starts_with('"') || text.starts_with("r\"") || text.starts_with("r#")
}

/// Decode a parenthesised (or bracketed) comma-separated list of string
/// literals into owned strings.  Nothing is coerced: a non-string element
/// makes the whole list fail, so callers get a structured result or `None`.
pub fn string_list_tokens(tokens: &TokenStream) -> Option<Vec<SharedStr>> {
    let mut iter = tokens.clone().into_iter();
    let group = match iter.next()? {
        TokenTree::Group(g)
            if matches!(g.delimiter(), Delimiter::Parenthesis | Delimiter::Bracket) =>
        {
            g
        }
        _ => return None,
    };
    if iter.next().is_some() {
        return None;
    }
    let inner: Vec<TokenTree> = group.stream().into_iter().collect();
    let parts = crate::split_commas(&inner);
    let mut out = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        if part.is_empty() && index + 1 == parts.len() {
            continue; // trailing comma
        }
        if part.len() != 1 {
            return None;
        }
        let TokenTree::Literal(lit) = &part[0] else {
            return None;
        };
        let text = lit.to_string();
        if !is_string_literal_text(&text) {
            return None;
        }
        let mut stream = TokenStream::new();
        stream.extend(std::iter::once(TokenTree::Literal(lit.clone())));
        out.push(unquote(&stream).unwrap_or_else(|| SharedStr::Owned(text)));
    }
    Some(out)
}

/// The length of a value: up to a comma that is outside of angle brackets and
/// of the parameters of a closure that starts it.  This has to be a scan,
/// because a derive decides what its values are.
fn value_len(tokens: &[TokenTree]) -> usize {
    // A `<` that is never closed was a comparison, as in `|x| x < 3, next = 1`.
    match scan_value(tokens, true) {
        (end, true) => end,
        (_, false) => scan_value(tokens, false).0,
    }
}

/// Where the value ends, and whether every `<` it opened was closed.
fn scan_value(tokens: &[TokenTree], track_angles: bool) -> (usize, bool) {
    let mut angles = Angles::default();
    // `||` is a closure without parameters.
    let mut closure_params = matches!(tokens, [first, rest @ ..]
        if is_punct_tt(first, '|') && !rest.first().is_some_and(|tt| is_punct_tt(tt, '|')));
    let end = tokens.iter().enumerate().position(|(index, token)| {
        if is_punct_tt(token, ',') && angles.depth == 0 && !closure_params {
            return true;
        }
        if index > 0 && is_punct_tt(token, '|') {
            closure_params = false;
        }
        if track_angles {
            angles.step(token);
        }
        false
    });
    (end.unwrap_or(tokens.len()), angles.depth == 0)
}

fn value(input: &mut Tokens<'_>) -> Result<TokenStream> {
    Ok(input.next_slice(value_len(input)).iter().cloned().collect())
}

/// Like [`crate::raw_until_comma`], but commas inside `|a, b|` closure
/// parameters do not end the value.  Used for meta values that may be
/// closures or lists of closures.
pub fn raw_until_comma_closure(input: &mut Input<'_>) -> TokenStream {
    let (value, rest) = input.split_at(value_len(input));
    *input = rest;
    value.iter().cloned().collect()
}

fn is_punct_tt(tt: &TokenTree, c: char) -> bool {
    matches!(tt, TokenTree::Punct(p) if p.as_char() == c)
}

/// Span covering every token in `tokens`, joining the ends when the compiler
/// supports it.  An empty slice yields `Span::call_site()`.
pub fn span_over(tokens: &[TokenTree]) -> Span {
    match (tokens.first(), tokens.last()) {
        (Some(first), Some(last)) => first
            .span()
            .join(last.span())
            .unwrap_or_else(|| first.span()),
        _ => Span::call_site(),
    }
}

/// Span covering the tokens consumed between `start` and `rest`.
pub fn consumed_span(start: &[TokenTree], rest: &[TokenTree]) -> Span {
    span_over(&start[..start.len().saturating_sub(rest.len())])
}

impl Attribute {
    /// True for `#[doc = "..."]` (including `///` comments).
    pub fn is_doc(&self) -> bool {
        self.path == "doc" && self.meta.first().is_some_and(|m| m.value().is_some())
    }

    /// The unquoted text of a `#[doc = "..."]` attribute.
    pub fn doc_text(&self) -> Option<SharedStr> {
        self.is_doc()
            .then(|| self.meta.first()?.unquoted())
            .flatten()
    }

    /// How the attribute was written: `#[path]`, `#[path = value]` or
    /// `#[path(...)]`.  Unlike an entry, its list can use any delimiter.
    pub fn kind(&self) -> Result<MetaKind> {
        let tokens = token_vec(self.tokens.clone());
        let Some(TokenTree::Group(brackets)) = tokens.last() else {
            return Err(SpanError::new(self.span, "`#[...]`"));
        };
        let body = attribute_body(brackets);
        parse_inside(
            &body,
            brackets.span_close(),
            "end of attribute",
            |input: &mut Tokens<'_>| {
                segments(input)?;
                dispatch! { next;
                    Next::Punct('=') => preceded(P('='), rest).map(MetaKind::Value),
                    Next::Group(_) => any_group.map(MetaKind::List),
                    _ => empty.map(|()| MetaKind::Flag),
                }
                .parse_next(input)
            },
        )
    }
}

impl Attribute {
    /// The arguments of `#[path(...)]`, all read by `parser`, which can borrow them.
    /// An error for `#[path]` and `#[path = ...]`.
    pub fn parse_args<'a, T>(&'a self, parser: impl Parser<Tokens<'a>, T, SpanError>) -> Result<T> {
        let Some(args) = &self.args else {
            return Err(SpanError::new(self.close, "`(`"));
        };
        terminated(parser, eof.context("end of arguments"))
            .parse_next(&mut Tokens::new(args))
            .map_err(|error| error.or_at(self.close).cut())
    }
}

/// The tokens of `path(...)` and the `)`, or none and `end` for the other forms.
fn arguments(body: &[TokenTree], end: Span) -> (Option<Vec<TokenTree>>, Span) {
    let mut input = Tokens::new(body);
    let list = preceded(segments, group(Delimiter::Parenthesis)).parse_next(&mut input);
    match list {
        Ok(group) => (Some(token_vec(group.stream())), group.span_close()),
        Err(_) => (None, end),
    }
}

fn rest(input: &mut Tokens<'_>) -> Result<TokenStream> {
    Ok(input.finish().iter().cloned().collect())
}

fn any_group(input: &mut Tokens<'_>) -> Result<Group> {
    any.verify_map(|token: &TokenTree| match token {
        TokenTree::Group(group) => Some(group.clone()),
        _ => None,
    })
    .parse_next(input)
}

/// Unquoted text of every `#[doc = "..."]` attribute, in source order.
pub fn doc_texts(attrs: &[Attribute]) -> Vec<SharedStr> {
    attrs.iter().filter_map(Attribute::doc_text).collect()
}

/// Nothing, `= value` or `(...)`
fn kind(input: &mut Tokens<'_>) -> Result<MetaKind> {
    dispatch! { next;
        Next::Punct('=') => preceded(P('='), value).map(MetaKind::Value),
        Next::Group(Delimiter::Parenthesis) => group(Delimiter::Parenthesis)
            .map(|group: &Group| MetaKind::List(group.clone())),
        _ => empty.map(|()| MetaKind::Flag),
    }
    .parse_next(input)
}

/// `name`, `name = value` or `name(...)`
fn entry(input: &mut Tokens<'_>) -> Result<MetaItem> {
    let start = input.peek_finish();
    let path = name(input)?;
    let kind = kind(input)?;
    let span = consumed_span(start, input);
    Ok(MetaItem { path, kind, span })
}

/// Entries up to the end of the input, with an optional trailing comma.
fn entries(input: &mut Tokens<'_>) -> Result<Vec<MetaItem>> {
    let mut entries = Vec::new();
    while !input.is_empty() {
        entries.push(entry(input)?);
        if !input.is_empty() {
            P(',').context("`,`").parse_next(input)?;
        }
    }
    Ok(entries)
}

/// Parse a comma-separated meta list (`rename = "x", skip, default`).
pub fn meta_list(input: &mut Input<'_>) -> Result<Vec<MetaItem>> {
    borrowed(input, entries)
}

/// The tokens inside `#[...]`.  A `$meta:meta` fragment wraps all of them in
/// one invisible group.
fn attribute_body(group: &Group) -> Vec<TokenTree> {
    let mut inner = token_vec(group.stream());
    while let [TokenTree::Group(g)] = inner.as_slice() {
        if g.delimiter() != Delimiter::None {
            break;
        }
        inner = token_vec(g.stream());
    }
    inner
}

/// A path as text: `deser`, `my::path`.
/// `a::b`, or `::a::b` as in `#[::core::prelude::v1::derive(Clone)]`.
fn path_text(path: &AttrPath) -> SharedStr {
    let mut text = String::new();
    for (n, segment) in path.segments.iter().enumerate() {
        if path.leading_colon || n > 0 {
            text.push_str("::");
        }
        text.push_str(&segment.to_string());
    }
    SharedStr::Owned(text)
}

/// Parse one attribute that belongs to another macro, whose arguments need not
/// be a meta list (`#[error("...")]`).  Returns `None` when a segment of its
/// path is one of `helpers`.
#[cfg(feature = "types")]
pub(crate) fn foreign_attribute(tokens: &[TokenTree], helpers: &[&str]) -> Option<Attribute> {
    let (Some(hash), Some(TokenTree::Group(group))) = (tokens.first(), tokens.last()) else {
        return None;
    };
    let inner = attribute_body(group);
    let path = name(&mut Tokens::new(&inner)).ok()?;
    if path
        .segments
        .iter()
        .any(|segment| helpers.iter().any(|helper| segment == helper))
    {
        return None;
    }
    let (args, close) = arguments(&inner, group.span_close());
    Some(Attribute {
        path: path_text(&path),
        meta: Vec::new(),
        tokens: tokens.iter().cloned().collect(),
        span: hash.span(),
        args,
        close,
    })
}

/// What is inside `#[...]`: a path, then `= value`, `(entries)` or entries.
fn body(input: &mut Tokens<'_>) -> Result<(SharedStr, Vec<MetaItem>)> {
    let start = input.peek_finish();
    let path = name(input)?;
    // `#[doc = "..."]` or a qualified helper `#[serde::rename = "..."]`: the
    // last path segment is the meta key.
    let key = &path.segments[path.segments.len() - 1];
    let meta = dispatch! { next;
        Next::Punct('=') => |input: &mut Tokens<'_>| {
            let value = preceded(P('='), value).parse_next(input)?;
            Ok(vec![MetaItem {
                path: key.clone().into(),
                kind: MetaKind::Value(value),
                span: consumed_span(start, input),
            }])
        },
        Next::Group(Delimiter::Parenthesis) =>
            inside(Delimiter::Parenthesis, "end of attribute", entries),
        _ => entries,
    }
    .parse_next(input)?;
    Ok((path_text(&path), meta))
}

fn attribute(input: &mut Tokens<'_>) -> Result<Attribute> {
    let start = input.peek_finish();
    let hash = P('#').parse_next(input)?;
    eat(input, '!');
    let group = cut_err(group(Delimiter::Bracket)).parse_next(input)?;
    let tokens = attribute_body(group);
    let (path, meta) = parse_inside(&tokens, group.span_close(), "end of attribute", body)?;
    let (args, close) = arguments(&tokens, group.span_close());
    Ok(Attribute {
        path,
        meta,
        tokens: start[..start.len() - input.len()].iter().cloned().collect(),
        span: hash.span(),
        args,
        close,
    })
}

/// Parse all leading `#` attributes, leaving the rest of the input untouched.
pub fn attributes(input: &mut Input<'_>) -> Result<Vec<Attribute>> {
    borrowed(input, |input: &mut Tokens<'_>| {
        let mut attrs = Vec::new();
        while at(input, '#') {
            attrs.push(attribute(input)?);
        }
        Ok(attrs)
    })
}

/// Leading attributes as Rust allows them: one whose arguments are not meta entries, such as
/// `#[case(1, "x")]`, keeps an empty [`Attribute::meta`].
#[cfg(feature = "types")]
pub(crate) fn any_attributes(input: &mut Input<'_>) -> Result<Vec<Attribute>> {
    let mut attrs = Vec::new();
    while matches!(input.first(), Some(TokenTree::Punct(p)) if p.as_char() == '#') {
        let bang = matches!(input.get(1), Some(TokenTree::Punct(p)) if p.as_char() == '!');
        let end = 2 + usize::from(bang);
        let Some(part) = input.get(..end) else {
            return attributes(input);
        };
        let mut strict: Input<'_> = part;
        match attributes(&mut strict) {
            Ok(parsed) => attrs.extend(parsed),
            Err(error) => attrs.push(foreign_attribute(part, &[]).ok_or(error)?),
        }
        *input = &input[end..];
    }
    Ok(attrs)
}

/// The entries of a meta list, from the tokens inside the parentheses.
pub fn deser_meta(input: TokenStream) -> Result<Vec<MetaItem>> {
    parse_stream(input, meta_list)
}

#[cfg(feature = "meta")]
pub use crate::meta::{
    attr, attr_with_helpers, attrs, attrs_with_helpers, parse_attr, parse_attrs, parse_nested_meta,
    Attr, AttrForm, AttrStyle, CfgAttr, MetaAtom, MetaValue, MetaValueCursor, MetaValueKind,
    NestedMeta, NestedMetaKind,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deser_meta_items() {
        let attrs = deser_meta(
            "rename_all = \"camelCase\", tag = \"kind\", skip, as = adapters::Wrap<u32, u8>"
                .parse()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(attrs.len(), 4);
        assert_eq!(attrs[0].value_str().as_deref(), Some("camelCase"));
        assert!(matches!(attrs[2].kind, MetaKind::Flag));
        assert_eq!(
            attrs[3].value().unwrap().to_string(),
            "adapters :: Wrap < u32 , u8 >"
        );

        let attrs =
            deser_meta("check = |x| x < 3, next = 1, last = a < b".parse().unwrap()).unwrap();
        assert_eq!(attrs.len(), 3);
        assert_eq!(attrs[0].value().unwrap().to_string(), "| x | x < 3");
        assert_eq!(attrs[1].value().unwrap().to_string(), "1");
        assert_eq!(attrs[2].value().unwrap().to_string(), "a < b");
    }

    #[test]
    fn outer_attributes() {
        let tokens: TokenStream =
            "#[derive(Debug, Clone)] #[deser(rename = \"x\", default)] struct X;"
                .parse()
                .unwrap();
        let all: Vec<TokenTree> = tokens.into_iter().collect();
        let mut input: Input<'_> = &all;
        let attrs = attributes(&mut input).unwrap();
        assert_eq!(attrs.len(), 2);
        assert_eq!(attrs[0].path, "derive");
        assert_eq!(attrs[1].path, "deser");
        assert_eq!(attrs[1].meta[0].value_str().as_deref(), Some("x"));
        assert_eq!(input[0].to_string(), "struct");
    }

    #[test]
    fn each_form_of_an_entry_is_kept() {
        let source = "a, b = (1, 2).0, c = (x), d(x), e::f, ::g::h = 1";
        let items = deser_meta(source.parse().unwrap()).unwrap();
        assert!(matches!(items[0].kind, MetaKind::Flag));
        assert!(matches!(items[1].kind, MetaKind::Value(_)));
        assert!(matches!(items[2].kind, MetaKind::Value(_)));
        assert!(matches!(items[3].kind, MetaKind::List(_)));
        let emitted = quote::quote!(#(#items),*);
        let expected: TokenStream = source.parse().unwrap();
        assert_eq!(emitted.to_string(), expected.to_string());
    }

    #[test]
    fn attributes_are_emitted_as_written() {
        let source = "#[a] #![b(c::d, e = (1, 2).0)] #[x::y = \"z\"] #[f(g(h),)]";
        let all = token_vec(source.parse().unwrap());
        let attrs = attributes(&mut all.as_slice()).unwrap();
        assert_eq!(attrs.len(), 4);
        let emitted = quote::quote!(#(#attrs)*);
        let expected: TokenStream = source.parse().unwrap();
        assert_eq!(emitted.to_string(), expected.to_string());
    }

    /// Kept whole, as `derive_input_with_helpers` keeps the attributes that are not helpers.
    #[cfg(feature = "derive")]
    fn one(source: &str) -> Attribute {
        foreign_attribute(&token_vec(source.parse().unwrap()), &[]).unwrap()
    }

    #[cfg(feature = "derive")]
    #[derive(Debug, PartialEq)]
    enum Opt {
        Name(String),
        Group(Vec<String>),
        Skip,
    }

    #[cfg(feature = "derive")]
    fn word(input: &mut Tokens<'_>) -> Result<String> {
        ident
            .map(ToString::to_string)
            .context("identifier")
            .parse_next(input)
    }

    #[cfg(feature = "derive")]
    fn option(input: &mut Tokens<'_>) -> Result<Opt> {
        let key = key(input)?;
        if key.is("name") {
            cut_err(eq(word)).map(Opt::Name).parse_next(input)
        } else if key.is("group") {
            cut_err(parens(|input: &mut Tokens<'_>| {
                list(word).parse_next(input)
            }))
            .map(Opt::Group)
            .parse_next(input)
        } else if key.is("skip") {
            Ok(Opt::Skip)
        } else {
            Err(SpanError::new(key.span, "a known option").cut())
        }
    }

    #[cfg(feature = "derive")]
    #[test]
    fn an_attribute_grammar() {
        let opts = one("#[arg(skip, name = x, group(a, b),)]")
            .parse_args(list(option))
            .unwrap();
        assert_eq!(
            opts,
            [
                Opt::Skip,
                Opt::Name("x".into()),
                Opt::Group(vec!["a".into(), "b".into()])
            ]
        );
    }

    #[cfg(feature = "derive")]
    #[test]
    fn where_attribute_grammar_errors_point() {
        let error = |source: &str| {
            let error = one(source).parse_args(list(option)).unwrap_err();
            (error.expected, error.span.start().column)
        };
        assert_eq!(error("#[arg]"), ("`(`", 5));
        assert_eq!(error("#[arg = 1]"), ("`(`", 9));
        assert_eq!(error("#[arg(name)]"), ("`=`", 10));
        assert_eq!(error("#[arg(name = )]"), ("identifier", 13));
        assert_eq!(error("#[arg(other)]"), ("a known option", 6));
        assert_eq!(error("#[arg(skip skip)]"), ("end of arguments", 11));
        assert_eq!(error("#[arg(skip,,)]"), ("an option", 11));
        assert_eq!(error("#[arg(skip, 1)]"), ("an option", 12));
        assert_eq!(error("#[arg(skip, name)]"), ("`=`", 16));
    }

    /// `name = word` or `names(word, ...)`, each with the derive's own message.
    #[cfg(feature = "derive")]
    fn worded(input: &mut Tokens<'_>) -> Result<Vec<String>> {
        let key = key(input)?;
        if key.is("names") {
            parens_list("a name is a word", word).parse_next(input)
        } else {
            value_or(key.span, "a name is a word", word.map(|w| vec![w])).parse_next(input)
        }
    }

    #[cfg(feature = "derive")]
    #[test]
    fn derive_messages_point_at_the_value() {
        let names = one("#[arg(names(a, b,), name = c)]")
            .parse_args(list(worded))
            .unwrap();
        assert_eq!(names, [vec!["a".to_owned(), "b".into()], vec!["c".into()]]);
        let error = |source: &str| {
            let error = one(source).parse_args(list(worded)).unwrap_err();
            (error.message().to_owned(), error.span.start().column)
        };
        assert_eq!(error("#[arg(name)]"), ("a name is a word".into(), 6));
        assert_eq!(error("#[arg(name = ,)]"), ("a name is a word".into(), 6));
        assert_eq!(error("#[arg(name = 1)]"), ("a name is a word".into(), 13));
        assert_eq!(error("#[arg(name = a b)]"), ("a name is a word".into(), 13));
        assert_eq!(error("#[arg(name(a))]"), ("a name is a word".into(), 10));
        assert_eq!(
            error("#[arg(names(a, 1))]"),
            ("a name is a word".into(), 15)
        );
        // A committed error from inside the value is passed on as it is.
        let cut = |input: &mut Tokens<'_>| -> Result<Vec<String>> {
            key(input)?;
            value_or(Span::call_site(), "unused", |input: &mut Tokens<'_>| {
                Err(SpanError::new(input[0].span(), "inner").cut())
            })
            .parse_next(input)
        };
        let error = one("#[arg(name = x)]").parse_args(list(cut)).unwrap_err();
        assert_eq!((error.expected, error.span.start().column), ("inner", 13));
    }

    #[cfg(feature = "diagnostics")]
    #[test]
    fn ranged_errors_underline_from_start_to_end() {
        let tokens = token_vec("a b".parse().unwrap());
        let error = SpanError::ranged(tokens[0].span(), tokens[1].span(), "both");
        let rendered = crate::error::render(&error);
        let text = rendered.to_compile_error().to_string();
        assert_eq!(
            rendered.into_error().end().map(|s| s.start().column),
            Some(2)
        );
        assert!(text.starts_with(":: core :: compile_error !"), "{text}");
    }

    #[test]
    fn ident_is_compares_the_whole_text() {
        let ident = |text: &str| match text.parse::<TokenStream>().unwrap().into_iter().next() {
            Some(TokenTree::Ident(ident)) => ident,
            _ => unreachable!(),
        };
        assert!(crate::ident_is(&ident("name"), "name"));
        assert!(!crate::ident_is(&ident("name"), "nam"));
        assert!(!crate::ident_is(&ident("nam"), "name"));
        assert!(!crate::ident_is(&ident("r#type"), "type"));
        assert!(crate::ident_is(&ident("r#type"), "r#type"));
    }

    #[cfg(feature = "derive")]
    #[test]
    fn kind_of_a_foreign_attribute() {
        let kind = |source: &str| {
            let all = token_vec(source.parse().unwrap());
            foreign_attribute(&all, &[]).unwrap().kind().unwrap()
        };
        assert!(matches!(kind("#[a::b]"), MetaKind::Flag));
        assert!(matches!(kind("#[a = b c]"), MetaKind::Value(v) if v.to_string() == "b c"));
        assert!(matches!(kind("#[a{1}]"), MetaKind::List(g) if g.delimiter() == Delimiter::Brace));
        let all = token_vec("#[a(1) 2]".parse().unwrap());
        let error = foreign_attribute(&all, &[]).unwrap().kind().unwrap_err();
        assert_eq!(error.expected, "end of attribute");
    }

    #[test]
    fn attribute_paths_can_start_with_a_separator() {
        let all = token_vec(
            "#[::core::prelude::v1::derive(Clone)] #[::a]"
                .parse()
                .unwrap(),
        );
        let attrs = attributes(&mut all.as_slice()).unwrap();
        assert_eq!(attrs[0].path, "::core::prelude::v1::derive");
        assert_eq!(attrs[1].path, "::a");
    }

    #[cfg(feature = "derive")]
    #[test]
    fn foreign_attributes_keep_their_arguments() {
        let source = "#[error(\"{0}\", .x)]";
        let all = token_vec(source.parse().unwrap());
        assert!(attributes(&mut all.as_slice()).is_err());
        let attr = foreign_attribute(&all, &["deser"]).unwrap();
        let expected: TokenStream = source.parse().unwrap();
        assert_eq!(attr.to_token_stream().to_string(), expected.to_string());
    }

    #[test]
    fn doc_comments_extracted() {
        let tokens: TokenStream = "#[doc = \" first \"] #[doc = \"second\\nline\"] \
                                  #[doc = r#\"raw \\\" text\"#] struct X;"
            .parse()
            .unwrap();
        let all: Vec<TokenTree> = tokens.into_iter().collect();
        let mut input: Input<'_> = &all;
        let attrs = attributes(&mut input).unwrap();
        assert_eq!(attrs.len(), 3);
        assert!(attrs.iter().all(Attribute::is_doc));
        assert_eq!(attrs[0].doc_text().as_deref(), Some(" first "));
        assert_eq!(attrs[1].doc_text().as_deref(), Some("second\nline"));
        assert_eq!(attrs[2].doc_text().as_deref(), Some("raw \\\" text"));
        assert_eq!(
            doc_texts(&attrs),
            vec![" first ", "second\nline", "raw \\\" text"]
        );
        assert_eq!(input[0].to_string(), "struct");
    }

    #[test]
    fn unquote_handles_escapes_and_raw_strings() {
        assert_eq!(
            unquote(&"\"a\\nb\\t\\\\c\"".parse().unwrap()).as_deref(),
            Some("a\nb\t\\c")
        );
        assert_eq!(
            unquote(&"r#\"a\\nb\"#".parse().unwrap()).as_deref(),
            Some("a\\nb")
        );
        assert_eq!(unquote(&"42".parse().unwrap()), None);
        let items = deser_meta("rename = r##\"raw \\\" name\"##".parse().unwrap()).unwrap();
        assert_eq!(items[0].unquoted().as_deref(), Some("raw \\\" name"));
    }

    #[test]
    fn qualified_meta_list_entries() {
        let items = deser_meta(
            "Debug, serde::Serialize, ::a::b = \"x\", serde::de::Deserialize"
                .parse()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(items.len(), 4);
        assert!(items[0].path.is("Debug"));
        assert_eq!(items[1].path.to_string(), "serde::Serialize");
        assert!(items[1].path.ident().is_none());
        assert!(!items[1].path.is("Serialize"));
        assert!(matches!(items[1].kind, MetaKind::Flag));
        assert_eq!(items[2].path.to_string(), "::a::b");
        assert_eq!(items[2].value_str().as_deref(), Some("x"));
        assert_eq!(items[3].path.to_string(), "serde::de::Deserialize");
    }

    #[test]
    fn derive_list_with_qualified_paths() {
        let tokens: TokenStream =
            "#[derive(Debug, serde::Serialize, serde::Deserialize)] struct X;"
                .parse()
                .unwrap();
        let all: Vec<TokenTree> = tokens.into_iter().collect();
        let mut input: Input<'_> = &all;
        let attrs = attributes(&mut input).unwrap();
        assert_eq!(attrs.len(), 1);
        assert_eq!(attrs[0].path, "derive");
        assert_eq!(attrs[0].meta.len(), 3);
        assert_eq!(attrs[0].meta[1].path.to_string(), "serde::Serialize");
        assert_eq!(attrs[0].meta[2].path.to_string(), "serde::Deserialize");
        assert_eq!(input[0].to_string(), "struct");
    }

    #[test]
    fn qualified_attribute_with_value() {
        let tokens: TokenStream = "#[serde::rename = \"x\"] struct X;".parse().unwrap();
        let all: Vec<TokenTree> = tokens.into_iter().collect();
        let mut input: Input<'_> = &all;
        let attrs = attributes(&mut input).unwrap();
        assert_eq!(attrs.len(), 1);
        assert_eq!(attrs[0].path, "serde::rename");
        assert_eq!(attrs[0].meta.len(), 1);
        assert!(attrs[0].meta[0].path.is("rename"));
        assert_eq!(attrs[0].meta[0].value_str().as_deref(), Some("x"));
    }

    #[test]
    fn unquote_decodes_hex_and_unicode_escapes() {
        assert_eq!(
            unquote(&"\"a\\x41b\\u{42}c\"".parse().unwrap()).as_deref(),
            Some("aAbBc")
        );
        assert_eq!(
            unquote(&"\"\\u{1F600}\"".parse().unwrap()).as_deref(),
            Some("😀")
        );
        // Malformed escapes keep their original spelling.  Checked on the
        // decoder directly: Rust's lexer rejects these inside literals.
        assert_eq!(unescape(r"\xZZ \u{zz} \q"), "\\xZZ \\u{zz} \\q");
        // Raw strings are still left alone.
        assert_eq!(
            unquote(&"r#\"\\x41\\u{42}\"#".parse().unwrap()).as_deref(),
            Some("\\x41\\u{42}")
        );
        let items = deser_meta("default_missing = \"\\u{0}\"".parse().unwrap()).unwrap();
        assert_eq!(items[0].unquoted().as_deref(), Some("\0"));
    }

    #[test]
    fn meta_item_char_and_string_list_accessors() {
        let items = deser_meta(
            "short = 'o', newline = '\\n', unicode = '\\u{1F600}', alias(\"a\", \"b\\x21\"), alias_hidden(\"c\",), skip"
                .parse()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(items[0].as_char(), Some('o'));
        assert_eq!(items[1].as_char(), Some('\n'));
        assert_eq!(items[2].as_char(), Some('😀'));
        assert_eq!(items[3].as_char(), None);
        assert_eq!(
            items[3].value_str_list(),
            Some(vec!["a".into(), "b!".into()])
        );
        assert_eq!(items[4].value_str_list(), Some(vec!["c".into()]));
        assert_eq!(items[5].value_str_list(), None);
        assert_eq!(items[5].as_char(), None);
        assert_eq!(items[4].value_str(), None);
        let items = deser_meta("a = [\"x\"], b = (\"x\")".parse().unwrap()).unwrap();
        assert_eq!(items[0].value_str_list(), Some(vec!["x".into()]));
        assert_eq!(items[1].value_str_list(), None);
    }

    #[test]
    fn meta_item_spans_cover_the_whole_entry() {
        let items = deser_meta("rename = \"x\", alias(\"a\"), skip".parse().unwrap()).unwrap();
        let span_key = |span: Span| format!("{span:?}");
        for item in &items {
            assert_eq!(span_key(item.span()), span_key(item.full_span()));
        }
        // A bare flag covers exactly its identifier.
        assert_eq!(span_key(items[2].span), span_key(items[2].path.span));
        // `key = value` covers the value token too, when joining is supported.
        let value_span = items[0]
            .value()
            .unwrap()
            .clone()
            .into_iter()
            .next()
            .unwrap()
            .span();
        let expected = items[0]
            .path
            .span
            .join(value_span)
            .unwrap_or_else(|| items[0].path.span);
        assert_eq!(span_key(items[0].span), span_key(expected));
        let attrs: Vec<TokenTree> = "#[serde::rename = \"x\"] struct X;"
            .parse::<TokenStream>()
            .unwrap()
            .into_iter()
            .collect();
        let mut input: Input<'_> = &attrs;
        let parsed = attributes(&mut input).unwrap();
        let TokenTree::Group(bracket) = &attrs[1] else {
            panic!("expected attribute bracket group")
        };
        let inner: Vec<TokenTree> = bracket.stream().into_iter().collect();
        let value_span = parsed[0].meta[0]
            .value()
            .unwrap()
            .clone()
            .into_iter()
            .next()
            .unwrap()
            .span();
        // The qualified item spans from `serde`, not only from `rename`.
        let expected = inner[0]
            .span()
            .join(value_span)
            .unwrap_or_else(|| inner[0].span());
        assert_eq!(span_key(parsed[0].meta[0].span), span_key(expected));
    }
}
