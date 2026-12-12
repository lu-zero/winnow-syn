use proc_macro2::Delimiter;

use crate::parse::{parse_delimited, ParseBuffer};
use crate::{token, Result};

/// The delimiters of a group and a buffer for its contents.
#[doc(hidden)]
pub struct Delimited<'a, T> {
    pub token: T,
    pub content: ParseBuffer<'a>,
}

macro_rules! define_group {
    ($function:ident, $delimiter:ident, $token:ident) => {
        #[doc(hidden)]
        pub fn $function<'a>(input: &ParseBuffer<'a>) -> Result<Delimited<'a, token::$token>> {
            let (span, content) = parse_delimited(input, Delimiter::$delimiter)?;
            Ok(Delimited {
                token: token::$token { span },
                content,
            })
        }
    };
}

define_group!(parse_parens, Parenthesis, Paren);
define_group!(parse_braces, Brace, Brace);
define_group!(parse_brackets, Bracket, Bracket);

/// Parses `(...)`, stores a buffer for its contents in `$content` and evaluates
/// to the [`token::Paren`].  Returns from the caller if that fails.
#[macro_export]
macro_rules! parenthesized {
    ($content:ident in $input:expr) => {
        $crate::__delimited!($content, $input, parse_parens)
    };
}

/// Like [`parenthesized!`], for `{...}`.
#[macro_export]
macro_rules! braced {
    ($content:ident in $input:expr) => {
        $crate::__delimited!($content, $input, parse_braces)
    };
}

/// Like [`parenthesized!`], for `[...]`.
#[macro_export]
macro_rules! bracketed {
    ($content:ident in $input:expr) => {
        $crate::__delimited!($content, $input, parse_brackets)
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __delimited {
    ($content:ident, $input:expr, $parse:ident) => {
        match $crate::__private::$parse(&$input) {
            $crate::__private::Ok(group) => {
                $content = group.content;
                // Callers may only need the token.
                let _ = &$content;
                group.token
            }
            $crate::__private::Err(error) => return $crate::__private::Err(error),
        }
    };
}
