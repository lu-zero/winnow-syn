use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};

use super::Printer;

const KEYWORDS: &[&str] = &[
    "as", "async", "await", "box", "break", "const", "continue", "crate", "dyn", "else", "enum",
    "extern", "fn", "for", "if", "impl", "in", "let", "loop", "macro", "match", "mod", "move",
    "mut", "pub", "ref", "return", "static", "self", "Self", "struct", "super", "trait", "type",
    "unsafe", "use", "where", "while", "abstract", "become", "do", "final", "override", "priv",
    "typeof", "unsized", "virtual", "yield", "try", "gen",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Start,
    Dollar,
    DollarCrate,
    DollarIdent,
    DollarIdentColon,
    DollarParen,
    DollarParenSep,
    Pound,
    PoundBang,
    Dot,
    Colon,
    Colon2,
    Ident,
    Literal,
    PathKeyword,
    IdentBang,
    Delim,
    Other,
}

fn is_keyword(ident: &proc_macro2::Ident) -> bool {
    KEYWORDS.iter().any(|keyword| ident == keyword)
}

/// Keywords that behave like identifiers when followed by `.` or `::`.
fn is_path_keyword(ident: &proc_macro2::Ident) -> bool {
    ident == "self" || ident == "Self" || ident == "super" || ident == "crate"
}

fn is_punct(token: &TokenTree, ch: char) -> bool {
    matches!(token, TokenTree::Punct(punct) if punct.as_char() == ch)
}

fn token_spacing(state: State, token: &TokenTree, matcher: bool) -> (bool, State) {
    match (state, token) {
        (State::Dollar, TokenTree::Ident(_)) if matcher => {
            return (false, State::DollarIdent);
        }
        (State::Dollar, TokenTree::Ident(ident)) if ident == "crate" => {
            return (false, State::DollarCrate);
        }
        (State::Dollar, TokenTree::Ident(_)) => return (false, State::Other),
        (State::DollarIdent, TokenTree::Punct(punct))
            if punct.as_char() == ':' && punct.spacing() == Spacing::Alone =>
        {
            return (false, State::DollarIdentColon);
        }
        (State::DollarIdentColon, TokenTree::Ident(_)) => return (false, State::Other),
        (State::DollarParen, TokenTree::Punct(punct))
            if matches!(punct.as_char(), '+' | '*' | '?') && punct.spacing() == Spacing::Alone =>
        {
            return (false, State::Other);
        }
        (State::DollarParen, TokenTree::Ident(_) | TokenTree::Literal(_)) => {
            return (false, State::DollarParenSep);
        }
        (State::DollarParen, TokenTree::Punct(punct)) if punct.spacing() == Spacing::Joint => {
            return (false, State::DollarParen);
        }
        (State::DollarParen, TokenTree::Punct(_)) => return (false, State::DollarParenSep),
        (State::DollarParenSep, TokenTree::Punct(punct))
            if matches!(punct.as_char(), '+' | '*') =>
        {
            return (false, State::Other);
        }
        (State::Pound, TokenTree::Punct(punct)) if punct.as_char() == '!' => {
            return (false, State::PoundBang);
        }
        (State::Dollar, TokenTree::Group(group)) if group.delimiter() == Delimiter::Parenthesis => {
            return (false, State::DollarParen);
        }
        (State::Pound | State::PoundBang, TokenTree::Group(group))
            if group.delimiter() == Delimiter::Bracket =>
        {
            return (false, State::Other);
        }
        (State::Ident, TokenTree::Group(group))
            if matches!(
                group.delimiter(),
                Delimiter::Parenthesis | Delimiter::Bracket
            ) =>
        {
            return (false, State::Delim);
        }
        (State::Ident, TokenTree::Punct(punct))
            if punct.as_char() == '!' && punct.spacing() == Spacing::Alone =>
        {
            return (false, State::IdentBang);
        }
        (State::IdentBang, TokenTree::Group(group))
            if matches!(
                group.delimiter(),
                Delimiter::Parenthesis | Delimiter::Bracket
            ) =>
        {
            return (false, State::Other);
        }
        (State::Colon, TokenTree::Punct(punct)) if punct.as_char() == ':' => {
            return (false, State::Colon2);
        }
        _ => {}
    }

    match token {
        TokenTree::Group(group) => match group.delimiter() {
            Delimiter::Parenthesis | Delimiter::Bracket => (true, State::Delim),
            Delimiter::Brace | Delimiter::None => (true, State::Other),
        },
        TokenTree::Ident(ident) if !is_keyword(ident) => {
            (!matches!(state, State::Dot | State::Colon2), State::Ident)
        }
        TokenTree::Ident(ident) if is_path_keyword(ident) => (
            !matches!(state, State::Dot | State::Colon2),
            State::PathKeyword,
        ),
        TokenTree::Literal(literal) if literal.to_string().ends_with('.') => {
            (state != State::Dot, State::Other)
        }
        TokenTree::Literal(_) => (state != State::Dot, State::Literal),
        TokenTree::Punct(punct) if matches!(punct.as_char(), ',' | ';') => (false, State::Other),
        TokenTree::Punct(punct) if punct.as_char() == '.' && !matcher => (
            !matches!(state, State::Ident | State::Delim | State::PathKeyword),
            State::Dot,
        ),
        TokenTree::Punct(punct) if punct.as_char() == ':' && punct.spacing() == Spacing::Joint => (
            !matches!(
                state,
                State::Ident | State::DollarCrate | State::PathKeyword
            ),
            State::Colon,
        ),
        TokenTree::Punct(punct) if punct.as_char() == '$' => (true, State::Dollar),
        TokenTree::Punct(punct) if punct.as_char() == '#' => (true, State::Pound),
        _ => (true, State::Other),
    }
}

/// Formats a raw token stream with context-aware spacing.
///
/// The stream is wrapped in an isolating `ibox(0)` so that space breaks
/// between tokens fire independently rather than all together when the
/// enclosing consistent box is broken.
pub fn token_stream(printer: &mut Printer, stream: &TokenStream) {
    printer.ibox(0);
    token_stream_spaced(printer, stream, false);
    printer.end();
}

/// Formats a raw token stream, optionally using macro-matcher spacing rules.
pub fn token_stream_spaced(printer: &mut Printer, stream: &TokenStream, matcher: bool) {
    let mut state = State::Start;
    // No separator is emitted before the first token in a stream or group.
    let mut previous_is_joint = true;
    for token in stream.clone() {
        let (needs_space, next_state) = token_spacing(state, &token, matcher);
        if !previous_is_joint {
            if needs_space {
                printer.space();
            } else if is_punct(&token, '.') {
                printer.zerobreak();
            }
        }
        previous_is_joint = match &token {
            TokenTree::Punct(punct) => punct.spacing() == Spacing::Joint || punct.as_char() == '$',
            _ => false,
        };
        single_token(printer, &token, matcher);
        state = next_state;
    }
}

fn single_token(printer: &mut Printer, token: &TokenTree, matcher: bool) {
    match token {
        TokenTree::Ident(value) => ident(printer, value),
        TokenTree::Punct(punct) => token_punct(printer, punct.as_char()),
        TokenTree::Literal(literal) => token_literal(printer, literal),
        TokenTree::Group(group) => {
            token_group(printer, group.delimiter(), &group.stream(), matcher);
        }
    }
}

pub(crate) fn token_group(
    printer: &mut Printer,
    delimiter: Delimiter,
    stream: &TokenStream,
    matcher: bool,
) {
    let (open, close) = match delimiter {
        Delimiter::Parenthesis => (Some('('), Some(')')),
        Delimiter::Brace => (Some('{'), Some('}')),
        Delimiter::Bracket => (Some('['), Some(']')),
        Delimiter::None => (None, None),
    };
    if let Some(open) = open {
        token_punct(printer, open);
    }
    if !stream.is_empty() {
        if delimiter == Delimiter::Brace {
            printer.space();
        }
        token_stream_spaced(printer, stream, matcher);
        if delimiter == Delimiter::Brace {
            printer.space();
        }
    }
    if let Some(close) = close {
        token_punct(printer, close);
    }
}

/// Writes an identifier.
pub fn ident(printer: &mut Printer, ident: &proc_macro2::Ident) {
    printer.word(ident.to_string());
}

/// Writes one punctuation character.
pub fn token_punct(printer: &mut Printer, ch: char) {
    // Static strings for ASCII punctuation avoid a per-char allocation.
    let s: &'static str = match ch {
        '(' => "(",
        ')' => ")",
        '[' => "[",
        ']' => "]",
        '{' => "{",
        '}' => "}",
        ',' => ",",
        ';' => ";",
        ':' => ":",
        '.' => ".",
        '=' => "=",
        '+' => "+",
        '-' => "-",
        '*' => "*",
        '/' => "/",
        '%' => "%",
        '&' => "&",
        '|' => "|",
        '^' => "^",
        '!' => "!",
        '?' => "?",
        '<' => "<",
        '>' => ">",
        '~' => "~",
        '@' => "@",
        '#' => "#",
        '$' => "$",
        _ => {
            printer.word(ch.to_string());
            return;
        }
    };
    printer.word(s);
}

/// Writes a literal using its original token text.
pub fn token_literal(printer: &mut Printer, literal: &proc_macro2::Literal) {
    printer.word(literal.to_string());
}

/// Writes a lifetime, including its leading apostrophe.
pub fn lifetime(printer: &mut Printer, value: &proc_macro2::Ident) {
    printer.word("'");
    ident(printer, value);
}

/// Formats one token tree.
pub fn token_tree(printer: &mut Printer, token: &TokenTree) {
    single_token(printer, token, false);
}
