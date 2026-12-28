//! Feature `expr`: Rust expressions, from attribute literals to full syntax.
//!
//! The public surface used by the attribute layers (`Expr`, `Lit`, `unquote`,
//! `expr`, `parse_expr`, `Expr::as_str`, `is_path_or_macro`, `span`) is kept
//! intact; every richer form is a new variant.  Parsing is split into two
//! sibling modules: `expr_ops` owns postfix/operator/aggregate forms and
//! `expr_control` owns blocks, closures and control flow.

pub use crate::lit::unquote;
pub use crate::member::{Index, Member};
use crate::path::{GenericArgs, Path};
use crate::tokens::{advance, advance_tokens};
use crate::ty::Type;
use crate::*;

#[path = "expr_control.rs"]
mod expr_control;
#[path = "expr_ops.rs"]
mod expr_ops;
#[cfg(feature = "pat")]
pub(crate) use expr_ops::field_member_tokens;
pub(crate) use expr_ops::is_block_like;

#[derive(Debug, Clone)]
pub enum Lit {
    Str(SharedStr),
    Int(SharedStr),
    Float(SharedStr),
    Char(SharedStr),
    /// A `b"..."` literal: unescaped bytes plus the token as written.
    ByteStr {
        bytes: Vec<u8>,
        token: Literal,
    },
    /// A `b'x'` literal: the byte value plus the token as written.
    Byte {
        value: u8,
        token: Literal,
    },
    /// A `c"..."` literal: bytes without the trailing NUL, plus the token as written.
    CStr {
        bytes: Vec<u8>,
        token: Literal,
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
            Lit::ByteStr { token, .. } | Lit::Byte { token, .. } | Lit::CStr { token, .. } => {
                Some(token.span())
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
    /// `let A = b && c && let D = e`: a `&&` chain with a `let` in it, one element each.
    Chain(Vec<Cond>),
}

#[derive(Debug, Clone)]
pub enum StmtKind {
    Expr(Expr),
    Let {
        /// Raw pattern tokens; `pattern()` parses them.
        pat: TokenStream,
        /// The span of `:` and the type.
        ty: Option<(Span, Box<Type>)>,
        expr: Option<Expr>,
        /// The block of `let … else { … }`.
        else_: Option<Block>,
    },
    /// An item inside a block with its attributes, kept verbatim (items are parsed by `item.rs`).
    Item(TokenStream),
    /// A `;` that ends no statement, as after `macro_rules! m { … }`; `Stmt.span` is the `;`.
    Empty,
}

#[derive(Debug, Clone)]
pub struct ClosureParam {
    pub attrs: Vec<crate::attrs::Attribute>,
    /// Raw pattern tokens; `Expr::closure_patterns()` parses them.
    pub pat: TokenStream,
    /// The span of `:` and the type.
    pub ty: Option<(Span, Box<Type>)>,
}

#[derive(Debug, Clone)]
pub struct Stmt {
    /// Outer attributes; an item keeps them in its tokens instead.
    pub attrs: Vec<crate::attrs::Attribute>,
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

/// A statement that a recovering parse kept as tokens.
#[derive(Debug, Clone)]
pub struct OpaqueStmt {
    /// The statement's tokens, ending at its `;` when it had one.
    pub tokens: TokenStream,
    /// The span of its first token.
    pub span: Span,
    /// Why it did not parse.
    pub error: SpanError,
}

/// A block parsed with recovery: the statements that parsed, and the ones
/// kept as tokens in [`RecoveredBlock::opaque`].
#[derive(Debug, Clone)]
pub struct RecoveredBlock {
    /// The block, with the statements that parsed.
    pub block: Block,
    /// The statements that did not.
    pub opaque: Vec<OpaqueStmt>,
}

#[derive(Debug, Clone)]
pub struct StructField {
    pub attrs: Vec<crate::attrs::Attribute>,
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
    pub guard: Option<Cond>,
    pub guard_span: Option<Span>,
    pub body: Expr,
    /// The `,` after the body, which a block-like body may leave out.
    pub comma: Option<Span>,
    pub span: Span,
}

/// An expression.  Equality and hashing compare the emitted token text, so
/// spans and source whitespace do not matter.
#[derive(Debug, Clone)]
pub enum Expr {
    // ---- the original subset (do not change: WP1/WP7 match these) ----
    Lit(Lit),
    /// Also the qualified `<T as Trait>::f`.
    Path(Path),
    Macro {
        path: Path,
        bang: Span,
        delimiter: Delimiter,
        args: TokenStream,
    },
    Unary {
        op: char,
        span: Span,
        expr: Box<Expr>,
    },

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
        ty: Box<Type>,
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
        /// The `::<...>`, empty without one.
        turbofish: GenericArgs,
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
    /// `&raw const x` or, with `mutable`, `&raw mut x`; `span` is the `&`.
    RawAddr {
        span: Span,
        mutable: bool,
        expr: Box<Expr>,
    },
    Infer {
        span: Span,
    },

    // ---- aggregates ----
    Paren {
        span: Span,
        expr: Box<Expr>,
    },
    /// An invisible group around an expression, as a `$e:expr` fragment
    /// arrives.  A visible group has its own variant (`Paren`, `Array`,
    /// `Block`), so this is a `Delimiter::None` group.
    Group {
        /// The group's span.
        span: Span,
        /// What is inside.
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
        path: Path,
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
        /// The lifetimes of `for<'a> |x: &'a u8| x` (nightly); `Some(vec![])` is `for<>`.
        binder: Option<Vec<crate::ty::ForLifetime>>,
        async_span: Option<Span>,
        move_span: Option<Span>,
        params: Vec<ClosureParam>,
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
    /// `become f(x)`, a tail call (nightly `explicit_tail_calls`).
    Become {
        span: Span,
        expr: Box<Expr>,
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
    /// A `const { ... }` block.
    ConstBlock {
        span: Span,
        block: Block,
    },
    /// `#[cfg(x)] a` inside another expression; a statement keeps its own in [`Stmt::attrs`].
    Attributed {
        attrs: Vec<crate::attrs::Attribute>,
        expr: Box<Expr>,
    },
    /// A compiler builtin invocation, `k#name(…)` or `builtin # name(…)`,
    /// kept verbatim; the arguments are not parsed as expressions.
    Opaque(TokenStream),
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
        if c == '\r' && chars.clone().next() == Some('\n') {
            continue;
        }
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
            '\n' | '\r' => {
                while chars
                    .clone()
                    .next()
                    .is_some_and(|c| matches!(c, ' ' | '\t' | '\n' | '\r'))
                {
                    chars.next();
                }
            }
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

pub(crate) fn literal_expr_tokens(input: &mut Tokens<'_>) -> Result<Expr> {
    let lit = crate::tokens::literal(input)?.clone();
    let text = lit.to_string();
    let kind = if text.starts_with("b'") {
        match unquote_byte(&text) {
            Some(value) => Lit::Byte {
                value,
                token: lit.clone(),
            },
            None => Lit::Other(lit_to_stream(&lit)),
        }
    } else if text.starts_with("b\"") || text.starts_with("br\"") || text.starts_with("br#") {
        match unquote_bytes(&text, 'b') {
            Some(bytes) => Lit::ByteStr {
                bytes,
                token: lit.clone(),
            },
            None => Lit::Other(lit_to_stream(&lit)),
        }
    } else if text.starts_with("c\"") || text.starts_with("cr\"") || text.starts_with("cr#") {
        match unquote_bytes(&text, 'c') {
            Some(bytes) => Lit::CStr {
                bytes,
                token: lit.clone(),
            },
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
pub(crate) fn eat_punct_tokens(input: &mut Tokens<'_>, c: char) -> Option<Span> {
    let span = match input.first() {
        Some(tt) if is_punct(tt, c) => tt.span(),
        _ => return None,
    };
    advance(input);
    Some(span)
}

/// Consume a compound punctuation sequence such as `::`, `..=` or `&&`.
/// Every token but the last must have `Joint` spacing, which distinguishes
/// `&&` (binary) from `& &x` (two borrows).
pub(crate) fn eat_puncts_tokens(input: &mut Tokens<'_>, chars: &[char]) -> Option<Span> {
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
    advance_tokens(input, chars.len());
    Some(span)
}

/// Consume a keyword identifier, returning its span.
pub(crate) fn eat_keyword_tokens(input: &mut Tokens<'_>, kw: &str) -> Option<Span> {
    let span = match input.first() {
        Some(tt) if is_ident(tt, kw) => tt.span(),
        _ => return None,
    };
    advance(input);
    Some(span)
}

/// Consume a delimited group, returning the opening span and its contents.
pub(crate) fn eat_group_tokens(
    input: &mut Tokens<'_>,
    delim: Delimiter,
) -> Result<(Span, Vec<TokenTree>)> {
    let group: Group = match input.first() {
        Some(TokenTree::Group(group)) if group.delimiter() == delim => {
            let group = group.clone();
            advance(input);
            group
        }
        _ => return Err(SpanError::at(input, "token")),
    };
    let span = group.span();
    Ok((span, group.stream().into_iter().collect()))
}

/// Parse an entire token slice as one expression (with full consumption).
pub(crate) fn parse_part_tokens(tokens: &Tokens<'_>) -> Result<Expr> {
    let mut input = tokens.clone();
    let out = expr_tokens(&mut input)?;
    if !input.is_empty() {
        return Err(SpanError::at(&input, "end of expression"));
    }
    Ok(out)
}

pub(crate) fn parse_args_tokens(
    input: &mut Tokens<'_>,
    delim: Delimiter,
) -> Result<(Span, Vec<Expr>)> {
    let (span, inner) = eat_group_tokens(input, delim)?;
    let (args, _) = comma_exprs_tokens(&Tokens::new(&inner))?;
    Ok((span, args))
}

/// Parse a whole comma-separated list, and whether it has a trailing comma.
/// Each expression finds its own end: a comma can also belong to `f::<A, B>()`
/// or to closure parameters.
pub(crate) fn comma_exprs_tokens(tokens: &Tokens<'_>) -> Result<(Vec<Expr>, bool)> {
    let mut input = tokens.clone();
    let mut exprs = Vec::new();
    let mut trailing_comma = false;
    while !input.is_empty() {
        exprs.push(comma_expr_tokens(&mut input)?);
        trailing_comma = eat_comma_tokens(&mut input)?;
    }
    Ok((exprs, trailing_comma))
}

/// One non-empty expression of a comma-separated list.
pub(crate) fn comma_expr_tokens(input: &mut Tokens<'_>) -> Result<Expr> {
    if input.is_empty() || is_punct(&input[0], ',') {
        return Err(SpanError::at(input, "expression"));
    }
    expr_tokens(input)
}

/// The `,` after a list element; only the end of the list may replace it.
pub(crate) fn eat_comma_tokens(input: &mut Tokens<'_>) -> Result<bool> {
    if eat_punct_tokens(input, ',').is_some() {
        Ok(true)
    } else if input.is_empty() {
        Ok(false)
    } else {
        Err(SpanError::at(input, "`,`"))
    }
}

/// Parse one expression from the token slice, with Rust precedence.
pub fn expr(input: &mut Input<'_>) -> Result<Expr> {
    crate::tokens::borrowed(input, expr_tokens)
}

pub(crate) fn expr_tokens(input: &mut Tokens<'_>) -> Result<Expr> {
    expr_ops::expr_prec_tokens(input, 0, expr_ops::Mode::Expr)
}

/// Parse a standalone expression token stream.
pub fn parse_expr(tokens: TokenStream) -> Result<Expr> {
    crate::parse_stream_tokens(tokens, expr_tokens)
}

/// Parse a `{ … }` group as a block of statements.
pub fn parse_block(tokens: TokenStream) -> Result<Block> {
    crate::parse_stream_tokens(tokens, expr_control::parse_block_tokens)
}

/// Parse a `{ ... }` group, keeping a statement that does not parse as opaque
/// tokens instead of failing the block.
pub fn parse_block_recovering(tokens: TokenStream) -> Result<RecoveredBlock> {
    crate::parse_stream_tokens(tokens, expr_control::parse_block_recovering_tokens)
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
            Expr::Attributed { expr, .. } => expr.span(),
            // These three keep their historical spans for the attribute layer.
            Expr::Lit(_) => Span::call_site(),
            Expr::Path(p) => p.span(),
            Expr::Macro { bang, .. } => *bang,
            // A compound expression starts at its left operand, as syn's
            // `Spanned` gives: not at the operator that joins it.
            Expr::Binary { left, .. } | Expr::Assign { left, .. } => left.span(),
            Expr::Cast { expr, .. } => expr.span(),
            Expr::Range { start, span, .. } => start.as_ref().map_or(*span, |start| start.span()),
            Expr::Call { func, .. } => func.span(),
            Expr::MethodCall { recv, .. } | Expr::Field { base: recv, .. } => recv.span(),
            Expr::Index { base, .. } => base.span(),
            Expr::Try { expr, .. } | Expr::Await { expr, .. } => expr.span(),
            Expr::Struct { path, .. } => path.span(),
            Expr::Unary { span, .. }
            | Expr::Borrow { span, .. }
            | Expr::RawAddr { span, .. }
            | Expr::Infer { span }
            | Expr::Paren { span, .. }
            | Expr::Group { span, .. }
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
            | Expr::Become { span, .. }
            | Expr::Break { span, .. }
            | Expr::Continue { span, .. }
            | Expr::Async { span, .. }
            | Expr::TryBlock { span, .. }
            | Expr::Unsafe { span, .. }
            | Expr::Yield { span, .. }
            | Expr::ConstBlock { span, .. } => *span,
            Expr::Block(b) => b.span,
            Expr::Opaque(tokens) => tokens
                .clone()
                .into_iter()
                .next()
                .map(|tt| tt.span())
                .unwrap_or_else(Span::call_site),
            Expr::Labeled { label, .. } => label.name.span(),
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
            if let Err(e) = parse_expr(src.parse().unwrap()) {
                panic!("{src}: {e:?}");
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
        let cases: [(&str, &[u8]); 4] = [
            ("b\"abc\"", b"abc"),
            (r#"b"\x00\xff\n\"""#, &escaped),
            ("br#\"raw\\n\"#", b"raw\\n"),
            ("b\"a\\\r\n  b\r\nc\"", b"ab\nc"),
        ];
        for (src, expected) in cases {
            let expr = parse_expr(src.parse().unwrap()).unwrap();
            let emitted = crate::emit::expr_tokens(&expr);
            // The written spelling is kept, raw or escaped.
            assert_eq!(emitted.to_string(), src);
            let again = parse_expr(emitted).unwrap();
            assert_eq!(again.as_byte_str(), Some(expected), "{src}");
        }
        for (src, expected) in [("b'x'", b'x'), (r"b'\xFF'", 0xff)] {
            let expr = parse_expr(src.parse().unwrap()).unwrap();
            let emitted = crate::emit::expr_tokens(&expr);
            assert_eq!(emitted.to_string(), src);
            let again = parse_expr(emitted).unwrap();
            assert_eq!(again.as_byte(), Some(expected), "{src}");
        }
        // A C string keeps its token too.
        for (src, expected) in [("c\"hi\"", &b"hi"[..]), (r#"c"a\\b""#, &b"a\\b"[..])] {
            let expr = parse_expr(src.parse().unwrap()).unwrap();
            let emitted = crate::emit::expr_tokens(&expr);
            assert_eq!(emitted.to_string(), src);
            let again = parse_expr(emitted).unwrap();
            assert_eq!(again.as_c_str(), Some(expected), "{src}");
        }
    }

    #[test]
    fn spans_start_at_the_first_token() {
        for source in [
            "a + b", "a = b", "a.b", "a()", "a[0]", "a as u8", "a..b", "a?", "a.await",
        ] {
            let tokens: Vec<TokenTree> =
                source.parse::<TokenStream>().unwrap().into_iter().collect();
            let e = parse_expr(tokens.iter().cloned().collect()).unwrap();
            // As syn's `Spanned`: the left operand, not the operator.
            assert_eq!(
                format!("{:?}", e.span()),
                format!("{:?}", tokens[0].span()),
                "{source}"
            );
        }
        // A range with no start starts at its operator.
        let tokens: Vec<TokenTree> = "..b".parse::<TokenStream>().unwrap().into_iter().collect();
        let e = parse_expr(tokens.iter().cloned().collect()).unwrap();
        assert_eq!(format!("{:?}", e.span()), format!("{:?}", tokens[0].span()));
    }

    #[test]
    fn invisible_groups_are_transparent() {
        // `$e:expr` arrives as one invisible group.
        let e = parse_expr(crate::test_support::invisible("a + b")).unwrap();
        let Expr::Binary {
            op, left, right, ..
        } = e
        else {
            panic!("expected a binary expression, got {e:?}")
        };
        assert_eq!(op, BinOp::Add);
        assert!(matches!(*left, Expr::Path(_)));
        assert!(matches!(*right, Expr::Path(_)));

        // A visible parenthesis group is still a parenthesized expression.
        assert!(matches!(
            parse_expr("(a)".parse().unwrap()).unwrap(),
            Expr::Paren { .. }
        ));
    }

    #[test]
    fn nested_invisible_groups_are_group_expressions() {
        // `expr` keeps a group it is given; only the entry points that read a
        // whole stream splice them.
        let tokens: Vec<TokenTree> = crate::test_support::invisible("a + b")
            .into_iter()
            .collect();
        let mut input: Input<'_> = &tokens;
        let e = expr(&mut input).unwrap();
        assert!(input.is_empty());
        let Expr::Group { expr, .. } = &e else {
            panic!("expected a group, got {e:?}")
        };
        assert!(matches!(expr.as_ref(), Expr::Binary { .. }));

        // It round-trips: the group keeps its delimiter.
        let emitted = crate::emit::expr_tokens(&e);
        let again = parse_expr(emitted).unwrap();
        assert!(matches!(again, Expr::Binary { .. }));
    }

    #[test]
    fn underscore_is_the_infer_placeholder() {
        let source: TokenStream = "_".parse().unwrap();
        let span = source.clone().into_iter().next().unwrap().span();
        let expr = parse_expr(source).unwrap();
        let Expr::Infer { span: parsed } = expr else {
            panic!("expected Infer, got {expr:?}")
        };
        assert_eq!(format!("{parsed:?}"), format!("{span:?}"));

        // It is still the left side of an assignment, not a path.
        let Expr::Assign { left, .. } = parse_expr("_ = x".parse().unwrap()).unwrap() else {
            panic!("expected an assignment")
        };
        assert!(matches!(*left, Expr::Infer { .. }), "{left:?}");
    }
}
