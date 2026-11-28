//! Feature `attrs`: outer/inner attributes and `#[deser(...)]` meta lists.

use crate::*;

/// A parsed `#[path(...)]` attribute.
#[derive(Debug, Clone)]
pub struct Attribute {
    pub path: SharedStr,
    pub meta: Vec<MetaItem>,
    pub span: Span,
}

/// One `flag` or `key = value` entry inside an attribute.
#[derive(Debug, Clone)]
pub struct MetaItem {
    pub name: Ident,
    pub value: Option<TokenStream>,
}

impl MetaItem {
    /// The value as an unquoted string, if it is a string literal.
    pub fn value_str(&self) -> Option<SharedStr> {
        let raw = self.value.as_ref()?;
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
        unquote(self.value.as_ref()?)
    }
}

/// Unquote a string literal token stream: raw strings, `\"`, `\n`, `\t`, `\\`,
/// `\r` and `\0` are handled; an unknown escape is preserved verbatim.
/// Shared with `meta` for doc text and nested meta values; no `expr` needed.
pub fn unquote(tokens: &TokenStream) -> Option<SharedStr> {
    let raw = tokens.to_string();
    if let Some(rest) = raw.strip_prefix('r') {
        let hashes = rest.chars().take_while(|c| *c == '#').count();
        let inner = &rest[hashes + 1..];
        let suffix = format!("\"{}", "#".repeat(hashes));
        if let Some(value) = inner.strip_suffix(&suffix) {
            return Some(SharedStr::Owned(value.to_string()));
        }
    }
    if raw.starts_with('"') && raw.ends_with('"') && raw.len() >= 2 {
        let body = &raw[1..raw.len() - 1];
        let mut out = String::new();
        let mut chars = body.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some('0') => out.push('\0'),
                    Some('\\') => out.push('\\'),
                    Some('"') => out.push('"'),
                    Some('\'') => out.push('\''),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(c);
            }
        }
        return Some(SharedStr::Owned(out));
    }
    None
}

impl Attribute {
    /// True for `#[doc = "..."]` (including `///` comments).
    pub fn is_doc(&self) -> bool {
        self.path == "doc" && self.meta.first().is_some_and(|m| m.value.is_some())
    }

    /// The unquoted text of a `#[doc = "..."]` attribute.
    pub fn doc_text(&self) -> Option<SharedStr> {
        self.is_doc()
            .then(|| self.meta.first()?.unquoted())
            .flatten()
    }
}

/// Unquoted text of every `#[doc = "..."]` attribute, in source order.
pub fn doc_texts(attrs: &[Attribute]) -> Vec<SharedStr> {
    attrs.iter().filter_map(Attribute::doc_text).collect()
}

fn is_colon_colon(input: &[TokenTree]) -> bool {
    input.len() >= 2
        && matches!(&input[0], TokenTree::Punct(p) if p.as_char() == ':')
        && matches!(&input[1], TokenTree::Punct(p) if p.as_char() == ':')
}

/// Parse a comma-separated meta list (`rename = "x", skip, default`).
pub fn meta_list(input: &mut Input<'_>) -> PResult<Vec<MetaItem>> {
    let mut items = Vec::new();
    while !input.is_empty() {
        // Qualified keys are common in list-shaped attributes, e.g.
        // `#[derive(Debug, serde::Serialize)]`.  `MetaItem` keeps the final
        // segment as `name` (its frozen shape has no path field); the richer
        // `meta::NestedMeta` keeps the whole path plus raw tokens.
        if is_colon_colon(input) {
            *input = &input[2..];
        }
        let mut name = ident(input)?;
        while is_colon_colon(input) {
            *input = &input[2..];
            name = ident(input)?;
        }
        let value = if input
            .first()
            .is_some_and(|tt| matches!(tt, TokenTree::Punct(p) if p.as_char() == '='))
        {
            *input = &input[1..];
            Some(raw_until_comma(input)?)
        } else if input.first().is_some_and(
            |tt| matches!(tt, TokenTree::Group(g) if g.delimiter() == Delimiter::Parenthesis),
        ) {
            // Nested meta like `bound(T: Clone)`: keep the group as the value.
            let mut out = TokenStream::new();
            out.extend(std::iter::once(input[0].clone()));
            *input = &input[1..];
            Some(out)
        } else {
            None
        };
        items.push(MetaItem { name, value });
        if input
            .first()
            .is_some_and(|tt| matches!(tt, TokenTree::Punct(p) if p.as_char() == ','))
        {
            *input = &input[1..];
        } else if !input.is_empty() {
            return Err(ErrMode::Backtrack(SpanError::at(&*input, "`,")));
        }
    }
    Ok(items)
}

/// Parse all leading `#` attributes, leaving the rest of the input untouched.
pub fn attributes(input: &mut Input<'_>) -> PResult<Vec<Attribute>> {
    let mut attrs = Vec::new();
    loop {
        // `#` optionally followed by `!`
        let Some(TokenTree::Punct(hash)) = input.first() else {
            break;
        };
        if hash.as_char() != '#' {
            break;
        }
        let span = hash.span();
        *input = &input[1..];
        if input
            .first()
            .is_some_and(|tt| matches!(tt, TokenTree::Punct(p) if p.as_char() == '!'))
        {
            *input = &input[1..];
        }
        let group: Group = any
            .verify_map(|tt: TokenTree| match tt {
                TokenTree::Group(g) if g.delimiter() == Delimiter::Bracket => Some(g),
                _ => None,
            })
            .parse_next(input)?;
        let inner: Vec<TokenTree> = group.stream().into_iter().collect();
        let mut sub: Input<'_> = &inner;
        // path: `deser`, `serde`, `my::path`
        let mut last = ident(&mut sub)?;
        let mut path = SharedStr::Owned(last.to_string());
        while sub.len() >= 2
            && matches!(&sub[0], TokenTree::Punct(p) if p.as_char() == ':')
            && matches!(&sub[1], TokenTree::Punct(p) if p.as_char() == ':')
        {
            sub = &sub[2..];
            path.to_mut().push_str("::");
            last = ident(&mut sub)?;
            path.to_mut().push_str(&last.to_string());
        }
        let meta = if sub.is_empty() {
            Vec::new()
        } else if matches!(&sub[0], TokenTree::Punct(p) if p.as_char() == '=') {
            // `#[doc = "..."]` or a qualified helper `#[serde::rename = "..."]`:
            // the last path segment is the meta key.
            sub = &sub[1..];
            let value = raw_until_comma(&mut sub)?;
            vec![MetaItem {
                name: last,
                value: Some(value),
            }]
        } else if matches!(&sub[0], TokenTree::Group(g) if g.delimiter() == Delimiter::Parenthesis)
        {
            let g = match &sub[0] {
                TokenTree::Group(g) => g.clone(),
                _ => unreachable!(),
            };
            sub = &sub[1..];
            let inner2: Vec<TokenTree> = g.stream().into_iter().collect();
            let mut sub2: Input<'_> = &inner2;
            let items = meta_list(&mut sub2)?;
            if !sub2.is_empty() {
                return Err(ErrMode::Backtrack(SpanError::at(&sub2, "end of attribute")));
            }
            items
        } else {
            meta_list(&mut sub)?
        };
        if !sub.is_empty() {
            return Err(ErrMode::Backtrack(SpanError::at(&sub, "end of attribute")));
        }
        attrs.push(Attribute { path, meta, span });
    }
    Ok(attrs)
}

/// Parse just the inner tokens of a `#[deser(...)]` attribute — the entry
/// point needed to replace `attr.rs`'s `ParseNestedMeta` code.
pub fn deser_meta(input: TokenStream) -> PResult<Vec<MetaItem>> {
    parse_stream(input, meta_list)
}

/// The richer attribute/nested-meta API lives behind `meta` (which depends on
/// `attrs`); re-export it here so callers only need one module path.
#[cfg(feature = "meta")]
pub use crate::meta::{
    attr, attr_path, attr_with_helpers, attrs, attrs_with_helpers, parse_attr, parse_attrs,
    parse_nested_meta, Attr, AttrForm, AttrPath, AttrStyle, CfgAttr, MetaValue, MetaValueKind,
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
        assert!(attrs[2].value.is_none());
        assert_eq!(
            attrs[3].value.as_ref().unwrap().to_string(),
            "adapters :: Wrap < u32 , u8 >"
        );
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
        assert_eq!(items[1].name.to_string(), "Serialize");
        assert!(items[1].value.is_none());
        assert_eq!(items[2].name.to_string(), "b");
        assert_eq!(items[2].value_str().as_deref(), Some("x"));
        assert_eq!(items[3].name.to_string(), "Deserialize");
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
        assert_eq!(attrs[0].meta[1].name.to_string(), "Serialize");
        assert_eq!(attrs[0].meta[2].name.to_string(), "Deserialize");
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
        assert_eq!(attrs[0].meta[0].name.to_string(), "rename");
        assert_eq!(attrs[0].meta[0].value_str().as_deref(), Some("x"));
    }
}
