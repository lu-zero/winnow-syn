//! Tokens.  [`Token!`](crate::Token) names them by their syntax.
//!
//! Each token is a type and a function with the same name.  The function makes
//! a token from a span, and lets `peek(Token![=])` name the type as a value.

use proc_macro2::extra::DelimSpan;
use proc_macro2::{Delimiter, Group, Ident, Punct, Spacing, Span, TokenStream};
use quote::{ToTokens, TokenStreamExt};

use crate::buffer::{self, Input};
use crate::parse::{Parse, ParseStream};
use crate::Result;

/// A type that can be peeked for.
pub trait Token {
    #[doc(hidden)]
    fn peek(input: Input<'_>) -> bool;
}

/// A type without values.  Token functions accept it so that `peek` can infer
/// the token type, but cannot be called with it.
#[doc(hidden)]
pub enum TokenMarker {}

/// Spans that a token function accepts.
pub trait IntoSpans<S> {
    #[doc(hidden)]
    fn into_spans(self) -> S;
}

impl<S> IntoSpans<S> for TokenMarker {
    fn into_spans(self) -> S {
        match self {}
    }
}

impl IntoSpans<Span> for Span {
    fn into_spans(self) -> Span {
        self
    }
}

impl IntoSpans<Span> for [Span; 1] {
    fn into_spans(self) -> Span {
        self[0]
    }
}

impl<const N: usize> IntoSpans<[Span; N]> for Span {
    fn into_spans(self) -> [Span; N] {
        [self; N]
    }
}

impl<const N: usize> IntoSpans<[Span; N]> for [Span; N] {
    fn into_spans(self) -> [Span; N] {
        self
    }
}

impl IntoSpans<DelimSpan> for DelimSpan {
    fn into_spans(self) -> DelimSpan {
        self
    }
}

impl IntoSpans<DelimSpan> for Span {
    fn into_spans(self) -> DelimSpan {
        let mut group = Group::new(Delimiter::None, TokenStream::new());
        group.set_span(self);
        group.delim_span()
    }
}

macro_rules! define_token {
    ($name:ident, $doc:expr, $field:ident: $spans:ty) => {
        #[doc = $doc]
        #[derive(Clone, Copy)]
        pub struct $name {
            /// Where the token is.
            pub $field: $spans,
        }

        #[doc(hidden)]
        #[allow(non_snake_case)]
        pub fn $name<S: IntoSpans<$spans>>(span: S) -> $name {
            $name {
                $field: span.into_spans(),
            }
        }

        impl std::default::Default for $name {
            fn default() -> Self {
                $name(Span::call_site())
            }
        }
    };
}

macro_rules! define_keywords {
    ($($text:literal $name:ident)*) => {$(
        define_token!($name, concat!("`", $text, "`"), span: Span);

        impl Token for $name {
            fn peek(input: Input<'_>) -> bool {
                buffer::peek_keyword(input, $text)
            }
        }

        impl Parse for $name {
            fn parse(input: ParseStream) -> Result<Self> {
                let span = input.winnow(buffer::keyword($text))?;
                Ok($name { span })
            }
        }

        impl ToTokens for $name {
            fn to_tokens(&self, tokens: &mut TokenStream) {
                tokens.append(Ident::new($text, self.span));
            }
        }
    )*};
}

macro_rules! define_punctuation {
    ($($text:literal $name:ident $len:literal)*) => {$(
        define_token!($name, concat!("`", $text, "`"), spans: [Span; $len]);
        impl_punctuation!($text $name $len, spans);
    )*};
}

macro_rules! define_single_punctuation {
    ($($text:literal $name:ident)*) => {$(
        define_token!($name, concat!("`", $text, "`"), span: Span);
        impl_punctuation!($text $name 1, span);
    )*};
}

macro_rules! impl_punctuation {
    ($text:literal $name:ident $len:literal, $field:ident) => {
        impl Token for $name {
            fn peek(input: Input<'_>) -> bool {
                buffer::peek_puncts::<$len>(input, $text)
            }
        }

        impl Parse for $name {
            fn parse(input: ParseStream) -> Result<Self> {
                let spans: [Span; $len] = input.winnow(buffer::puncts($text))?;
                Ok($name(spans))
            }
        }

        impl ToTokens for $name {
            fn to_tokens(&self, tokens: &mut TokenStream) {
                let spans: [Span; $len] = self.$field.into_spans();
                append_puncts($text, &spans, tokens);
            }
        }
    };
}

/// Appends `text` with every character joint except the last.
fn append_puncts(text: &str, spans: &[Span], tokens: &mut TokenStream) {
    for (i, (ch, span)) in text.chars().zip(spans).enumerate() {
        let spacing = if i + 1 == spans.len() {
            Spacing::Alone
        } else {
            Spacing::Joint
        };
        let mut punct = Punct::new(ch, spacing);
        punct.set_span(*span);
        tokens.append(punct);
    }
}

macro_rules! define_delimiters {
    ($($delimiter:ident $name:ident $text:literal)*) => {$(
        define_token!($name, concat!("`", $text, "`"), span: DelimSpan);

        impl $name {
            /// Appends a group with these delimiters.  `f` fills it.
            pub fn surround(&self, tokens: &mut TokenStream, f: impl FnOnce(&mut TokenStream)) {
                let mut content = TokenStream::new();
                f(&mut content);
                let mut group = Group::new(Delimiter::$delimiter, content);
                group.set_span(self.span.join());
                tokens.append(group);
            }
        }

        impl Token for $name {
            fn peek(input: Input<'_>) -> bool {
                buffer::peek_group(input, Delimiter::$delimiter)
            }
        }
    )*};
}

define_delimiters! {
    Brace Brace "{...}"
    Bracket Bracket "[...]"
    Parenthesis Paren "(...)"
}

define_token!(Underscore, "`_`", span: Span);

impl Token for Underscore {
    fn peek(input: Input<'_>) -> bool {
        buffer::peek_keyword(input, "_") || buffer::peek_puncts::<1>(input, "_")
    }
}

impl Parse for Underscore {
    fn parse(input: ParseStream) -> Result<Self> {
        use winnow::combinator::alt;
        use winnow::Parser;

        let span = input.winnow(alt((
            buffer::puncts("_").map(|[span]: [Span; 1]| span),
            buffer::keyword("_"),
        )))?;
        Ok(Underscore { span })
    }
}

impl ToTokens for Underscore {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        tokens.append(Ident::new("_", self.span));
    }
}

define_keywords! {
    "abstract" Abstract
    "as" As
    "async" Async
    "auto" Auto
    "await" Await
    "become" Become
    "box" Box
    "break" Break
    "const" Const
    "continue" Continue
    "crate" Crate
    "default" Default
    "do" Do
    "dyn" Dyn
    "else" Else
    "enum" Enum
    "extern" Extern
    "final" Final
    "fn" Fn
    "for" For
    "if" If
    "impl" Impl
    "in" In
    "let" Let
    "loop" Loop
    "macro" Macro
    "match" Match
    "mod" Mod
    "move" Move
    "mut" Mut
    "override" Override
    "priv" Priv
    "pub" Pub
    "raw" Raw
    "ref" Ref
    "return" Return
    "safe" Safe
    "static" Static
    "struct" Struct
    "super" Super
    "trait" Trait
    "try" Try
    "type" Type
    "typeof" Typeof
    "union" Union
    "unsafe" Unsafe
    "unsized" Unsized
    "use" Use
    "virtual" Virtual
    "where" Where
    "while" While
    "yield" Yield
    "Self" SelfType
    "self" SelfValue
}

define_single_punctuation! {
    "&" And
    "@" At
    "^" Caret
    ":" Colon
    "$" Dollar
    "." Dot
    "=" Eq
    ">" Gt
    "<" Lt
    "-" Minus
    "!" Not
    "|" Or
    "%" Percent
    "+" Plus
    "#" Pound
    "?" Question
    ";" Semi
    "/" Slash
    "*" Star
    "~" Tilde
    "," Comma
}

define_punctuation! {
    "&&" AndAnd 2
    "&=" AndEq 2
    "^=" CaretEq 2
    ".." DotDot 2
    "..." DotDotDot 3
    "..=" DotDotEq 3
    "==" EqEq 2
    "=>" FatArrow 2
    ">=" Ge 2
    "<-" LArrow 2
    "<=" Le 2
    "-=" MinusEq 2
    "!=" Ne 2
    "::" PathSep 2
    "%=" PercentEq 2
    "+=" PlusEq 2
    "->" RArrow 2
    "<<" Shl 2
    "<<=" ShlEq 3
    ">>" Shr 2
    ">>=" ShrEq 3
    "/=" SlashEq 2
    "*=" StarEq 2
    "|=" OrEq 2
    "||" OrOr 2
}

/// Names a token by its syntax: `Token![=]` is [`token::Eq`](struct@Eq).
#[macro_export]
macro_rules! Token {
    [abstract] => { $crate::token::Abstract };
    [as] => { $crate::token::As };
    [async] => { $crate::token::Async };
    [auto] => { $crate::token::Auto };
    [await] => { $crate::token::Await };
    [become] => { $crate::token::Become };
    [box] => { $crate::token::Box };
    [break] => { $crate::token::Break };
    [const] => { $crate::token::Const };
    [continue] => { $crate::token::Continue };
    [crate] => { $crate::token::Crate };
    [default] => { $crate::token::Default };
    [do] => { $crate::token::Do };
    [dyn] => { $crate::token::Dyn };
    [else] => { $crate::token::Else };
    [enum] => { $crate::token::Enum };
    [extern] => { $crate::token::Extern };
    [final] => { $crate::token::Final };
    [fn] => { $crate::token::Fn };
    [for] => { $crate::token::For };
    [if] => { $crate::token::If };
    [impl] => { $crate::token::Impl };
    [in] => { $crate::token::In };
    [let] => { $crate::token::Let };
    [loop] => { $crate::token::Loop };
    [macro] => { $crate::token::Macro };
    [match] => { $crate::token::Match };
    [mod] => { $crate::token::Mod };
    [move] => { $crate::token::Move };
    [mut] => { $crate::token::Mut };
    [override] => { $crate::token::Override };
    [priv] => { $crate::token::Priv };
    [pub] => { $crate::token::Pub };
    [raw] => { $crate::token::Raw };
    [ref] => { $crate::token::Ref };
    [return] => { $crate::token::Return };
    [safe] => { $crate::token::Safe };
    [static] => { $crate::token::Static };
    [struct] => { $crate::token::Struct };
    [super] => { $crate::token::Super };
    [trait] => { $crate::token::Trait };
    [try] => { $crate::token::Try };
    [type] => { $crate::token::Type };
    [typeof] => { $crate::token::Typeof };
    [union] => { $crate::token::Union };
    [unsafe] => { $crate::token::Unsafe };
    [unsized] => { $crate::token::Unsized };
    [use] => { $crate::token::Use };
    [virtual] => { $crate::token::Virtual };
    [where] => { $crate::token::Where };
    [while] => { $crate::token::While };
    [yield] => { $crate::token::Yield };
    [Self] => { $crate::token::SelfType };
    [self] => { $crate::token::SelfValue };
    [&] => { $crate::token::And };
    [@] => { $crate::token::At };
    [^] => { $crate::token::Caret };
    [:] => { $crate::token::Colon };
    [$] => { $crate::token::Dollar };
    [.] => { $crate::token::Dot };
    [=] => { $crate::token::Eq };
    [>] => { $crate::token::Gt };
    [<] => { $crate::token::Lt };
    [-] => { $crate::token::Minus };
    [!] => { $crate::token::Not };
    [|] => { $crate::token::Or };
    [%] => { $crate::token::Percent };
    [+] => { $crate::token::Plus };
    [#] => { $crate::token::Pound };
    [?] => { $crate::token::Question };
    [;] => { $crate::token::Semi };
    [/] => { $crate::token::Slash };
    [*] => { $crate::token::Star };
    [~] => { $crate::token::Tilde };
    [,] => { $crate::token::Comma };
    [&&] => { $crate::token::AndAnd };
    [&=] => { $crate::token::AndEq };
    [^=] => { $crate::token::CaretEq };
    [..] => { $crate::token::DotDot };
    [...] => { $crate::token::DotDotDot };
    [..=] => { $crate::token::DotDotEq };
    [==] => { $crate::token::EqEq };
    [=>] => { $crate::token::FatArrow };
    [>=] => { $crate::token::Ge };
    [<-] => { $crate::token::LArrow };
    [<=] => { $crate::token::Le };
    [-=] => { $crate::token::MinusEq };
    [!=] => { $crate::token::Ne };
    [::] => { $crate::token::PathSep };
    [%=] => { $crate::token::PercentEq };
    [+=] => { $crate::token::PlusEq };
    [->] => { $crate::token::RArrow };
    [<<] => { $crate::token::Shl };
    [<<=] => { $crate::token::ShlEq };
    [>>] => { $crate::token::Shr };
    [>>=] => { $crate::token::ShrEq };
    [/=] => { $crate::token::SlashEq };
    [*=] => { $crate::token::StarEq };
    [|=] => { $crate::token::OrEq };
    [||] => { $crate::token::OrOr };
    [_] => { $crate::token::Underscore };
}
