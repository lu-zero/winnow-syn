//! Feature `expr`: Rust expressions, from attribute literals to full syntax.
//!
//! The public surface used by the attribute layers (`Expr`, `Lit`, `unquote`,
//! `expr`, `parse_expr`, `Expr::as_str`, `is_path_or_macro`, `span`) is kept
//! intact; every richer form is a new variant.  Parsing is split into two
//! sibling modules: `expr_ops` owns postfix/operator/aggregate forms and
//! `expr_control` owns blocks, closures and control flow.

pub use crate::lit::unquote;
use crate::ty::{path_type, PathType, Type};
use crate::*;

#[path = "expr_control.rs"]
mod expr_control;
#[path = "expr_ops.rs"]
mod expr_ops;

#[derive(Debug, Clone)]
pub enum Lit {
    Str(SharedStr),
    Int(SharedStr),
    Float(SharedStr),
    Char(SharedStr),
    /// A `b"..."` literal: unescaped bytes plus the original token's span.
    ByteStr {
        bytes: Vec<u8>,
        span: Span,
    },
    /// A `b'x'` literal: the byte value plus the original token's span.
    Byte {
        value: u8,
        span: Span,
    },
    /// A `c"..."` literal: bytes without the trailing NUL, plus the span.
    CStr {
        bytes: Vec<u8>,
        span: Span,
    },
    Bool(bool),
    /// Anything not worth interpreting (raw tokens).
    Other(TokenStream),
}

impl Lit {
    /// The unquoted contents of a string literal.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Lit::Str(s) => Some(s),
            _ => None,
        }
    }

    /// The decoded bytes of a byte-string literal.
    pub fn as_byte_str(&self) -> Option<&[u8]> {
        match self {
            Lit::ByteStr { bytes, .. } => Some(bytes),
            _ => None,
        }
    }

    /// The value of a byte-character literal.
    pub fn as_byte(&self) -> Option<u8> {
        match self {
            Lit::Byte { value, .. } => Some(*value),
            _ => None,
        }
    }

    /// The decoded bytes of a C-string literal, excluding the trailing NUL.
    pub fn as_c_str(&self) -> Option<&[u8]> {
        match self {
            Lit::CStr { bytes, .. } => Some(bytes),
            _ => None,
        }
    }

    /// The original token span, for literals that retain one.
    pub fn span(&self) -> Option<Span> {
        match self {
            Lit::ByteStr { span, .. } | Lit::Byte { span, .. } | Lit::CStr { span, .. } => {
                Some(*span)
            }
            _ => None,
        }
    }
}

/// The binary operators of Rust, in one table.  Their binding powers live in
/// `expr_ops::binding_power`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    AndAnd,
    OrOr,
    Assign,
    AddAssign,
    SubAssign,
    MulAssign,
    DivAssign,
    RemAssign,
    BitAndAssign,
    BitOrAssign,
    BitXorAssign,
    ShlAssign,
    ShrAssign,
}

impl BinOp {
    /// The operator as written in the source.
    pub fn as_str(&self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Rem => "%",
            BinOp::BitAnd => "&",
            BinOp::BitOr => "|",
            BinOp::BitXor => "^",
            BinOp::Shl => "<<",
            BinOp::Shr => ">>",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
            BinOp::AndAnd => "&&",
            BinOp::OrOr => "||",
            BinOp::Assign => "=",
            BinOp::AddAssign => "+=",
            BinOp::SubAssign => "-=",
            BinOp::MulAssign => "*=",
            BinOp::DivAssign => "/=",
            BinOp::RemAssign => "%=",
            BinOp::BitAndAssign => "&=",
            BinOp::BitOrAssign => "|=",
            BinOp::BitXorAssign => "^=",
            BinOp::ShlAssign => "<<=",
            BinOp::ShrAssign => ">>=",
        }
    }

    /// Whether this operator is an assignment operator.
    pub fn is_assign(&self) -> bool {
        matches!(
            self,
            BinOp::Assign
                | BinOp::AddAssign
                | BinOp::SubAssign
                | BinOp::MulAssign
                | BinOp::DivAssign
                | BinOp::RemAssign
                | BinOp::BitAndAssign
                | BinOp::BitOrAssign
                | BinOp::BitXorAssign
                | BinOp::ShlAssign
                | BinOp::ShrAssign
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeOp {
    /// `..`
    HalfOpen,
    /// `..=`
    Inclusive,
}

impl RangeOp {
    pub fn as_str(&self) -> &'static str {
        match self {
            RangeOp::HalfOpen => "..",
            RangeOp::Inclusive => "..=",
        }
    }
}

/// A field name: `foo.0` keeps the literal and its span.
#[derive(Debug, Clone)]
pub enum Member {
    Named(Ident),
    Unnamed { index: Literal, span: Span },
}

impl Member {
    pub fn as_ident(&self) -> Option<&Ident> {
        match self {
            Member::Named(i) => Some(i),
            _ => None,
        }
    }

    pub fn span(&self) -> Span {
        match self {
            Member::Named(i) => i.span(),
            Member::Unnamed { span, .. } => *span,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Label {
    pub name: Ident,
    pub colon: Span,
}

/// The condition of `if`, `while` and `while let`.
#[derive(Debug, Clone)]
pub enum Cond {
    Expr(Box<Expr>),
    Let {
        /// Raw pattern tokens; `pat.rs` can refine these later.
        pat: TokenStream,
        expr: Box<Expr>,
        let_span: Span,
    },
}

#[derive(Debug, Clone)]
pub enum StmtKind {
    Expr(Expr),
    Let {
        /// Raw pattern tokens; `pat.rs` can refine these later.
        pat: TokenStream,
        expr: Option<Expr>,
    },
    /// An item inside a block, kept verbatim (items are parsed by `item.rs`).
    Item(TokenStream),
}

#[derive(Debug, Clone)]
pub struct Stmt {
    pub kind: StmtKind,
    /// Whether this statement ended in `;`.
    pub semi: bool,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct Block {
    pub span: Span,
    pub stmts: Vec<Stmt>,
}

#[derive(Debug, Clone)]
pub struct StructField {
    pub member: Member,
    /// `None` for the shorthand `Foo { x }`.
    pub colon: Option<Span>,
    pub expr: Expr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct MatchArm {
    /// Raw pattern tokens; `pat.rs` can refine these later.
    pub pat: TokenStream,
    pub guard: Option<Expr>,
    pub guard_span: Option<Span>,
    pub body: Expr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum Expr {
    // ---- the original subset (do not change: WP1/WP7 match these) ----
    Lit(Lit),
    Path(PathType),
    Macro {
        path: PathType,
        bang: Span,
        args: TokenStream,
    },
    Unary {
        op: char,
        span: Span,
        expr: Box<Expr>,
    },
    Opaque(TokenStream),

    // ---- operators and postfix ----
    Binary {
        op: BinOp,
        span: Span,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    /// The `=` / `op=` family is kept separate from `Binary`.
    Assign {
        op: BinOp,
        span: Span,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Cast {
        span: Span,
        expr: Box<Expr>,
        ty: TokenStream,
    },
    Range {
        start: Option<Box<Expr>>,
        op: RangeOp,
        span: Span,
        end: Option<Box<Expr>>,
    },
    Call {
        func: Box<Expr>,
        paren: Span,
        args: Vec<Expr>,
    },
    MethodCall {
        recv: Box<Expr>,
        dot: Span,
        method: Ident,
        args: Vec<Expr>,
    },
    Field {
        base: Box<Expr>,
        dot: Span,
        member: Member,
    },
    Index {
        base: Box<Expr>,
        bracket: Span,
        index: Box<Expr>,
    },
    Try {
        expr: Box<Expr>,
        span: Span,
    },
    Await {
        expr: Box<Expr>,
        span: Span,
    },
    Borrow {
        span: Span,
        mutable: bool,
        expr: Box<Expr>,
    },
    /// `<T as Trait>::Assoc`; the qualified self type is kept verbatim.
    QPath {
        span: Span,
        qself: TokenStream,
        path: PathType,
    },
    Infer {
        span: Span,
    },

    // ---- aggregates ----
    Paren {
        span: Span,
        expr: Box<Expr>,
    },
    Tuple {
        span: Span,
        elems: Vec<Expr>,
    },
    Array {
        span: Span,
        elems: Vec<Expr>,
    },
    /// `[expr; count]`
    Repeat {
        span: Span,
        elem: Box<Expr>,
        len: Box<Expr>,
    },
    Struct {
        path: PathType,
        brace: Span,
        fields: Vec<StructField>,
        /// The `..`, which may have no `rest` in a destructuring assignment.
        dot2: Option<Span>,
        rest: Option<Box<Expr>>,
    },
    Block(Block),

    // ---- control flow and blocks ----
    Closure {
        span: Span,
        async_span: Option<Span>,
        move_span: Option<Span>,
        params: Vec<TokenStream>,
        output: Option<Box<Type>>,
        body: Box<Expr>,
    },
    If {
        span: Span,
        cond: Cond,
        then: Block,
        else_: Option<Box<Expr>>,
    },
    Match {
        span: Span,
        expr: Box<Expr>,
        arms: Vec<MatchArm>,
    },
    Loop {
        span: Span,
        label: Option<Label>,
        body: Block,
    },
    While {
        span: Span,
        label: Option<Label>,
        cond: Cond,
        body: Block,
    },
    For {
        span: Span,
        label: Option<Label>,
        pat: TokenStream,
        expr: Box<Expr>,
        body: Block,
    },
    Return {
        span: Span,
        expr: Option<Box<Expr>>,
    },
    Break {
        span: Span,
        label: Option<Ident>,
        expr: Option<Box<Expr>>,
    },
    Continue {
        span: Span,
        label: Option<Ident>,
    },
    Labeled {
        label: Label,
        expr: Box<Expr>,
    },
    Async {
        span: Span,
        move_span: Option<Span>,
        expr: Box<Expr>,
    },
    TryBlock {
        span: Span,
        expr: Box<Expr>,
    },
    Unsafe {
        span: Span,
        expr: Box<Expr>,
    },
    /// Contextual `yield [expr]` keyword (nightly/incomplete syntax).
    Yield {
        span: Span,
        expr: Option<Box<Expr>>,
    },
    /// Contextual `box expr` keyword.
    Box {
        span: Span,
        expr: Box<Expr>,
    },
    /// A `const { ... }` block.
    ConstBlock {
        span: Span,
        block: Block,
    },
}

pub(crate) fn lit_to_stream(lit: &Literal) -> TokenStream {
    let mut out = TokenStream::new();
    out.extend(std::iter::once(TokenTree::Literal(lit.clone())));
    out
}

/// Decode the body of a byte/C string literal into bytes.
///
/// Mirrors the escapes handled by [`unquote`], plus `\xNN` and `\u{...}`
/// (the latter is useful for C strings). Unsupported escapes yield `None`
/// so the caller can keep the literal as opaque tokens instead of losing it.
fn unescape_bytes(body: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(body.len());
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            let mut buf = [0u8; 4];
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            continue;
        }
        match chars.next()? {
            'n' => out.push(b'\n'),
            'r' => out.push(b'\r'),
            't' => out.push(b'\t'),
            '0' => out.push(0),
            '\\' => out.push(b'\\'),
            '"' => out.push(b'"'),
            '\'' => out.push(b'\''),
            'x' => {
                let hi = chars.next()?.to_digit(16)?;
                let lo = chars.next()?.to_digit(16)?;
                out.push(((hi << 4) | lo) as u8);
            }
            'u' => {
                if chars.next()? != '{' {
                    return None;
                }
                let mut value = 0u32;
                let mut digits = 0;
                while let Some(c) = chars.clone().next() {
                    if c == '}' {
                        break;
                    }
                    value = value.checked_mul(16)?.checked_add(c.to_digit(16)?)?;
                    chars.next();
                    digits += 1;
                }
                if digits == 0 || chars.next()? != '}' {
                    return None;
                }
                let ch = char::from_u32(value)?;
                let mut buf = [0u8; 4];
                out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
            }
            _ => return None,
        }
    }
    Some(out)
}

/// Decode a `b"..."` or `c"..."` literal (including the raw `br`/`cr` forms)
/// into its bytes.
fn unquote_bytes(text: &str, prefix: char) -> Option<Vec<u8>> {
    let rest = text.strip_prefix(prefix)?;
    if let Some(raw) = rest.strip_prefix('r') {
        let hashes = raw.chars().take_while(|&c| c == '#').count();
        let inner = raw.get(hashes + 1..)?;
        let suffix = format!("\"{}", "#".repeat(hashes));
        return Some(inner.strip_suffix(&suffix)?.as_bytes().to_vec());
    }
    unescape_bytes(rest.strip_prefix('"')?.strip_suffix('"')?)
}

/// Decode a `b'x'` literal into its byte value.
fn unquote_byte(text: &str) -> Option<u8> {
    let body = text.strip_prefix("b'")?.strip_suffix('\'')?;
    let mut bytes = unescape_bytes(body)?.into_iter();
    let value = bytes.next()?;
    bytes.next().is_none().then_some(value)
}

/// Whether a numeric literal is a float: `1.0` and `1e3`, but not `1usize` or
/// `0xE5`.  As in syn, `1f32` is an integer literal with an `f32` suffix.
fn is_float_text(text: &str) -> bool {
    let text = text.strip_prefix('-').unwrap_or(text);
    if ["0x", "0o", "0b"].iter().any(|p| text.starts_with(p)) {
        return false;
    }
    let rest = text.trim_start_matches(|c: char| c.is_ascii_digit() || c == '_');
    if let Some(exponent) = rest.strip_prefix(['e', 'E']) {
        return exponent.starts_with(|c: char| c.is_ascii_digit() || "+-_".contains(c));
    }
    rest.starts_with('.')
}

pub(crate) fn literal_expr(input: &mut Input<'_>) -> PResult<Expr> {
    let lit = crate::literal(input)?;
    let span = lit.span();
    let text = lit.to_string();
    let kind = if text.starts_with("b'") {
        match unquote_byte(&text) {
            Some(value) => Lit::Byte { value, span },
            None => Lit::Other(lit_to_stream(&lit)),
        }
    } else if text.starts_with("b\"") || text.starts_with("br\"") || text.starts_with("br#") {
        match unquote_bytes(&text, 'b') {
            Some(bytes) => Lit::ByteStr { bytes, span },
            None => Lit::Other(lit_to_stream(&lit)),
        }
    } else if text.starts_with("c\"") || text.starts_with("cr\"") || text.starts_with("cr#") {
        match unquote_bytes(&text, 'c') {
            Some(bytes) => Lit::CStr { bytes, span },
            None => Lit::Other(lit_to_stream(&lit)),
        }
    } else {
        let is_str = text.starts_with('"') || text.starts_with("r\"") || text.starts_with("r#");
        let is_char = text.starts_with('\'');
        let is_float = is_float_text(&text);
        let value = if is_str {
            unquote(&lit_to_stream(&lit)).unwrap_or_else(|| SharedStr::Owned(text.clone()))
        } else {
            SharedStr::Owned(text.clone())
        };
        if is_str {
            Lit::Str(value)
        } else if is_char {
            Lit::Char(SharedStr::Owned(text))
        } else if is_float {
            Lit::Float(SharedStr::Owned(text))
        } else {
            Lit::Int(SharedStr::Owned(text))
        }
    };
    Ok(Expr::Lit(kind))
}

pub(crate) fn is_punct(tt: &TokenTree, c: char) -> bool {
    matches!(tt, TokenTree::Punct(p) if p.as_char() == c)
}

pub(crate) fn is_ident(tt: &TokenTree, name: &str) -> bool {
    matches!(tt, TokenTree::Ident(i) if i == name)
}

/// Consume one punctuation token, returning its span.
pub(crate) fn eat_punct(input: &mut Input<'_>, c: char) -> Option<Span> {
    if input.first().is_some_and(|tt| is_punct(tt, c)) {
        let span = input[0].span();
        *input = &input[1..];
        Some(span)
    } else {
        None
    }
}

/// Consume a compound punctuation sequence such as `::`, `..=` or `&&`.
/// Every token but the last must have `Joint` spacing, which distinguishes
/// `&&` (binary) from `& &x` (two borrows).
pub(crate) fn eat_puncts(input: &mut Input<'_>, chars: &[char]) -> Option<Span> {
    if chars.is_empty() || input.len() < chars.len() {
        return None;
    }
    for (n, c) in chars.iter().enumerate() {
        let TokenTree::Punct(p) = &input[n] else {
            return None;
        };
        if p.as_char() != *c {
            return None;
        }
        if n + 1 < chars.len() && p.spacing() != proc_macro2::Spacing::Joint {
            return None;
        }
    }
    let span = input[0].span();
    *input = &input[chars.len()..];
    Some(span)
}

/// Consume a keyword identifier, returning its span.
pub(crate) fn eat_keyword(input: &mut Input<'_>, kw: &str) -> Option<Span> {
    if input.first().is_some_and(|tt| is_ident(tt, kw)) {
        let span = input[0].span();
        *input = &input[1..];
        Some(span)
    } else {
        None
    }
}

/// Consume a delimited group, returning the opening span and its contents.
pub(crate) fn eat_group(
    input: &mut Input<'_>,
    delim: Delimiter,
) -> PResult<(Span, Vec<TokenTree>)> {
    let group: Group = any
        .verify_map(|tt: TokenTree| match tt {
            TokenTree::Group(g) if g.delimiter() == delim => Some(g),
            _ => None,
        })
        .parse_next(input)?;
    let span = group.span();
    Ok((span, group.stream().into_iter().collect()))
}

/// Split expression-list tokens on top-level commas (groups stay intact).
/// Unlike the frozen `split_commas`, `<` is *not* tracked here: in expression
/// position it is the comparison operator, not a generic argument list.
pub(crate) fn split_expr_commas(tokens: &[TokenTree]) -> Vec<Vec<TokenTree>> {
    let mut parts = Vec::new();
    let mut current = Vec::new();
    let mut depth = 0usize;
    for tt in tokens {
        if let TokenTree::Group(g) = tt {
            if g.delimiter() != Delimiter::None {
                depth += 1;
            }
        }
        if depth == 0 && is_punct(tt, ',') {
            parts.push(std::mem::take(&mut current));
            continue;
        }
        current.push(tt.clone());
        if let TokenTree::Group(g) = tt {
            if g.delimiter() != Delimiter::None {
                depth -= 1;
            }
        }
    }
    if !current.is_empty() || !parts.is_empty() {
        parts.push(current);
    }
    parts
}

/// Parse an entire token slice as one expression (with full consumption).
pub(crate) fn parse_part(tokens: &[TokenTree]) -> PResult<Expr> {
    let mut input: Input<'_> = tokens;
    let out = expr(&mut input)?;
    if !input.is_empty() {
        return Err(ErrMode::Backtrack(SpanError::at(
            &input,
            "end of expression",
        )));
    }
    Ok(out)
}

pub(crate) fn parse_args(input: &mut Input<'_>, delim: Delimiter) -> PResult<(Span, Vec<Expr>)> {
    let (span, inner) = eat_group(input, delim)?;
    let (args, _) = comma_exprs(&inner)?;
    Ok((span, args))
}

/// Parse a whole comma-separated list, and whether it has a trailing comma.
/// Each expression finds its own end: a comma can also belong to `f::<A, B>()`
/// or to closure parameters.
pub(crate) fn comma_exprs(tokens: &[TokenTree]) -> PResult<(Vec<Expr>, bool)> {
    let mut input: Input<'_> = tokens;
    let mut exprs = Vec::new();
    let mut trailing_comma = false;
    while !input.is_empty() {
        exprs.push(comma_expr(&mut input)?);
        trailing_comma = eat_comma(&mut input)?;
    }
    Ok((exprs, trailing_comma))
}

/// One non-empty expression of a comma-separated list.
pub(crate) fn comma_expr(input: &mut Input<'_>) -> PResult<Expr> {
    if input.is_empty() || is_punct(&input[0], ',') {
        return Err(ErrMode::Backtrack(SpanError::at(input, "expression")));
    }
    expr(input)
}

/// The `,` after a list element; only the end of the list may replace it.
pub(crate) fn eat_comma(input: &mut Input<'_>) -> PResult<bool> {
    if eat_punct(input, ',').is_some() {
        Ok(true)
    } else if input.is_empty() {
        Ok(false)
    } else {
        Err(ErrMode::Backtrack(SpanError::at(input, "`,`")))
    }
}

/// Path parsing for expressions.  `ty::path_type` treats any `<` after an
/// identifier as the start of generic arguments, which is wrong in expression
/// position: `x < y` is a comparison and `a << b` is a shift.  Only consume a
/// balanced `<...>` sequence when what follows can only belong to a path.
pub(crate) fn expr_path_type(input: &mut Input<'_>) -> PResult<PathType> {
    let mut pos = 0usize;
    let mut rewritten = Vec::new();
    if input.len() >= 2 && is_punct(&input[0], ':') && is_punct(&input[1], ':') {
        rewritten.extend_from_slice(&input[..2]);
        pos = 2;
    }
    let mut segments = 0usize;
    loop {
        let Some(TokenTree::Ident(_)) = input.get(pos) else {
            break;
        };
        rewritten.push(input[pos].clone());
        pos += 1;
        segments += 1;

        // `Foo<T>` and the turbofish `Foo::<T>` both become `Foo<T>` for the
        // type parser; drop the `::` we just appended before a generic list.
        let turbofish = pos + 1 < input.len()
            && is_punct(&input[pos], ':')
            && is_punct(&input[pos + 1], ':')
            && input.get(pos + 2).is_some_and(|tt| is_punct(tt, '<'));
        let generic_at = if input.get(pos).is_some_and(|tt| is_punct(tt, '<')) {
            Some(pos)
        } else if turbofish {
            Some(pos + 2)
        } else {
            None
        };
        if let Some(at) = generic_at {
            if let Some(end) = angle_end(input, at) {
                if follows_path(&input[end..]) {
                    rewritten.extend_from_slice(&input[at..end]);
                    pos = end;
                }
            }
        }
        if pos + 1 < input.len() && is_punct(&input[pos], ':') && is_punct(&input[pos + 1], ':') {
            rewritten.extend_from_slice(&input[pos..pos + 2]);
            pos += 2;
            continue;
        }
        break;
    }
    if segments == 0 {
        return Err(ErrMode::Backtrack(SpanError::at(&*input, "path")));
    }
    let mut head: Input<'_> = &rewritten;
    let path = path_type(&mut head)?;
    *input = &input[pos..];
    Ok(path)
}

/// Index just past the `>` closing the `<` at `at`, if there is one.
fn angle_end(input: &Input<'_>, at: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (n, tt) in input.iter().enumerate().skip(at) {
        match tt {
            TokenTree::Punct(p) if p.as_char() == '<' => depth += 1,
            TokenTree::Punct(p) if p.as_char() == '>' => {
                depth -= 1;
                if depth == 0 {
                    return Some(n + 1);
                }
            }
            TokenTree::Group(_) => {}
            _ => {}
        }
    }
    None
}

/// Whether the token after a generic argument list could still be part of a
/// path (as opposed to a binary operator).
fn follows_path(rest: &[TokenTree]) -> bool {
    match rest.first() {
        None => true,
        Some(TokenTree::Ident(_)) | Some(TokenTree::Literal(_)) => false,
        Some(TokenTree::Group(_)) => true,
        Some(TokenTree::Punct(p)) => matches!(
            p.as_char(),
            ':' | '!' | '(' | '[' | '{' | '?' | '.' | ',' | ';' | ')' | ']' | '}'
        ),
    }
}

/// Parse one expression from the token slice, with Rust precedence.
pub fn expr(input: &mut Input<'_>) -> PResult<Expr> {
    expr_ops::expr_prec(input, 0)
}

/// Parse a standalone expression token stream.
pub fn parse_expr(tokens: TokenStream) -> PResult<Expr> {
    parse_stream(tokens, expr)
}

/// Whether an expression is a plain string literal (deser's `Name::Lit`).
impl Expr {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Expr::Lit(Lit::Str(s)) => Some(s),
            _ => None,
        }
    }

    /// The underlying literal, when this expression is one.
    pub fn as_lit(&self) -> Option<&Lit> {
        match self {
            Expr::Lit(lit) => Some(lit),
            _ => None,
        }
    }

    /// The decoded bytes of a byte-string literal.
    pub fn as_byte_str(&self) -> Option<&[u8]> {
        match self {
            Expr::Lit(lit) => lit.as_byte_str(),
            _ => None,
        }
    }

    /// The value of a byte-character literal.
    pub fn as_byte(&self) -> Option<u8> {
        match self {
            Expr::Lit(lit) => lit.as_byte(),
            _ => None,
        }
    }

    /// The decoded bytes of a C-string literal, excluding the trailing NUL.
    pub fn as_c_str(&self) -> Option<&[u8]> {
        match self {
            Expr::Lit(lit) => lit.as_c_str(),
            _ => None,
        }
    }

    pub fn is_path_or_macro(&self) -> bool {
        matches!(self, Expr::Path(_) | Expr::Macro { .. })
    }

    pub fn span(&self) -> Span {
        match self {
            // These three keep their historical spans for the attribute layer.
            Expr::Lit(_) => Span::call_site(),
            Expr::Path(p) => p
                .segments
                .first()
                .map(|s| s.ident.span())
                .unwrap_or_else(Span::call_site),
            Expr::Macro { bang, .. } => *bang,
            Expr::Unary { span, .. }
            | Expr::Binary { span, .. }
            | Expr::Assign { span, .. }
            | Expr::Cast { span, .. }
            | Expr::Range { span, .. }
            | Expr::Try { span, .. }
            | Expr::Await { span, .. }
            | Expr::Borrow { span, .. }
            | Expr::QPath { span, .. }
            | Expr::Infer { span }
            | Expr::Paren { span, .. }
            | Expr::Tuple { span, .. }
            | Expr::Array { span, .. }
            | Expr::Repeat { span, .. }
            | Expr::Closure { span, .. }
            | Expr::If { span, .. }
            | Expr::Match { span, .. }
            | Expr::Loop { span, .. }
            | Expr::While { span, .. }
            | Expr::For { span, .. }
            | Expr::Return { span, .. }
            | Expr::Break { span, .. }
            | Expr::Continue { span, .. }
            | Expr::Async { span, .. }
            | Expr::TryBlock { span, .. }
            | Expr::Unsafe { span, .. }
            | Expr::Yield { span, .. }
            | Expr::Box { span, .. }
            | Expr::ConstBlock { span, .. } => *span,
            Expr::Call { paren, .. } => *paren,
            Expr::MethodCall { dot, .. } | Expr::Field { dot, .. } => *dot,
            Expr::Index { bracket, .. } => *bracket,
            Expr::Struct { brace, .. } => *brace,
            Expr::Block(b) => b.span,
            Expr::Labeled { label, .. } => label.name.span(),
            Expr::Opaque(ts) => ts
                .clone()
                .into_iter()
                .next()
                .map(|tt| tt.span())
                .unwrap_or_else(Span::call_site),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literals_and_paths() {
        assert_eq!(
            parse_expr("\"camelCase\"".parse().unwrap())
                .unwrap()
                .as_str(),
            Some("camelCase")
        );
        assert!(matches!(
            parse_expr("MY_CONST".parse().unwrap()).unwrap(),
            Expr::Path(_)
        ));
        assert!(matches!(
            parse_expr("a::b::CONST".parse().unwrap()).unwrap(),
            Expr::Path(_)
        ));
        assert!(matches!(
            parse_expr("-1".parse().unwrap()).unwrap(),
            Expr::Unary { op: '-', .. }
        ));
    }

    #[test]
    fn macros_and_escapes() {
        let e = parse_expr("concat!(\"a\", \"b\")".parse().unwrap()).unwrap();
        assert!(matches!(e, Expr::Macro { .. }));
        assert!(e.is_path_or_macro());
        assert_eq!(
            parse_expr(r#""a\nb""#.parse().unwrap()).unwrap().as_str(),
            Some("a\nb")
        );
        assert_eq!(
            parse_expr("r#\"raw\"#".parse().unwrap()).unwrap().as_str(),
            Some("raw")
        );
    }

    #[test]
    fn every_expression_form_is_promoted() {
        let sources = [
            "1",
            "1.5",
            "'c'",
            "true",
            "\"s\"",
            "x",
            "a::b",
            "m!(x)",
            "-x",
            "!x",
            "&mut x",
            "*p",
            "a + b",
            "a <<= b",
            "a as u8",
            "a..=b",
            "..a",
            "a..",
            "f(x)",
            "x.m(y)",
            "x.0",
            "x[k]",
            "x?",
            "x.await",
            "(x)",
            "(x,)",
            "[x, y]",
            "[0; 3]",
            "S { a: 1 }",
            "{ let x = 1; x }",
            "|x| x",
            "move |x| x",
            "async { 1 }",
            "async move |x| x",
            "try { x? }",
            "unsafe { x }",
            "if x { 1 } else { 2 }",
            "if let Some(x) = y { 1 }",
            "match x { _ => 1 }",
            "loop {}",
            "while x {}",
            "while let Some(x) = y {}",
            "for x in y {}",
            "return x",
            "break",
            "continue",
            "'a: loop {}",
            "'a: { 1 }",
            "<T as Trait>::C",
            "_",
        ];
        for src in sources {
            match parse_expr(src.parse().unwrap()) {
                Ok(Expr::Opaque(_)) => panic!("{src} fell back to Opaque"),
                Ok(_) => {}
                Err(e) => panic!("{src}: {e:?}"),
            }
        }
    }

    #[test]
    fn byte_and_c_string_literals() {
        let e = parse_expr("b\"abc\"".parse().unwrap()).unwrap();
        assert_eq!(e.as_byte_str(), Some(&b"abc"[..]));
        assert!(matches!(e, Expr::Lit(Lit::ByteStr { .. })));
        assert!(e.as_lit().unwrap().span().is_some());

        let e = parse_expr(r#"b"\x00\xff\n\"""#.parse().unwrap()).unwrap();
        assert_eq!(e.as_byte_str(), Some(&[0, 0xff, b'\n', b'"'][..]));

        let e = parse_expr("br#\"raw\\n\"#".parse().unwrap()).unwrap();
        assert_eq!(e.as_byte_str(), Some(&b"raw\\n"[..]));

        let e = parse_expr("b'x'".parse().unwrap()).unwrap();
        assert_eq!(e.as_byte(), Some(b'x'));
        let e = parse_expr(r"b'\xFF'".parse().unwrap()).unwrap();
        assert_eq!(e.as_byte(), Some(0xff));

        let e = parse_expr("c\"hi\"".parse().unwrap()).unwrap();
        assert_eq!(e.as_c_str(), Some(&b"hi"[..]));
        assert!(matches!(e, Expr::Lit(Lit::CStr { .. })));
    }

    #[test]
    fn byte_literals_round_trip_through_emission() {
        let escaped: [u8; 4] = [0, 0xff, b'\n', b'"'];
        let cases: [(&str, &[u8]); 3] = [
            ("b\"abc\"", b"abc"),
            (r#"b"\x00\xff\n\"""#, &escaped),
            ("br#\"raw\\n\"#", b"raw\\n"),
        ];
        for (src, expected) in cases {
            let expr = parse_expr(src.parse().unwrap()).unwrap();
            let emitted = crate::emit::expr_tokens(&expr);
            let again = parse_expr(emitted).unwrap();
            assert_eq!(again.as_byte_str(), Some(expected), "{src}");
        }
        for (src, expected) in [("b'x'", b'x'), (r"b'\xFF'", 0xff)] {
            let expr = parse_expr(src.parse().unwrap()).unwrap();
            let again = parse_expr(crate::emit::expr_tokens(&expr)).unwrap();
            assert_eq!(again.as_byte(), Some(expected), "{src}");
        }
        let expr = parse_expr("c\"hi\"".parse().unwrap()).unwrap();
        let again = parse_expr(crate::emit::expr_tokens(&expr)).unwrap();
        assert_eq!(again.as_c_str(), Some(&b"hi"[..]));
    }

    #[test]
    fn spans_on_operators_and_nodes() {
        let tokens: Vec<TokenTree> = "a + b"
            .parse::<TokenStream>()
            .unwrap()
            .into_iter()
            .collect();
        let e = parse_expr(tokens.iter().cloned().collect()).unwrap();
        assert!(matches!(e, Expr::Binary { op: BinOp::Add, .. }));
        // A node's span is the operator's span for binary expressions.
        assert_eq!(format!("{:?}", e.span()), format!("{:?}", tokens[1].span()));
    }
}
