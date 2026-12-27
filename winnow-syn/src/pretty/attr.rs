use crate::attrs::Attribute;
use proc_macro2::{Delimiter, TokenStream, TokenTree};

use super::token::{ident, token_literal, token_punct, token_stream};
use super::{Pretty, Printer, INDENT};

/// Formats attributes in source order, including inner attributes stored on the following node.
#[cfg(any(feature = "expr", feature = "derive"))]
pub(crate) fn leading_attrs(printer: &mut Printer, attrs: &[Attribute]) {
    for attr in attrs {
        attribute(printer, attr);
        printer.hardbreak();
    }
}

pub(crate) fn outer_attrs(printer: &mut Printer, attrs: &[Attribute]) {
    for attr in attrs.iter().filter(|attr| !is_inner(attr)) {
        attribute(printer, attr);
        printer.hardbreak();
    }
}

/// Formats every inner attribute followed by a hard break.
pub fn inner_attrs(printer: &mut Printer, attrs: &[Attribute]) {
    for attr in attrs.iter().filter(|attr| is_inner(attr)) {
        attribute(printer, attr);
        printer.hardbreak();
    }
}

/// Whether an attribute uses inner (`#![...]`) syntax.
pub fn is_inner(attr: &Attribute) -> bool {
    attr.is_inner()
}

pub(crate) fn attribute(printer: &mut Printer, attr: &Attribute) {
    let inner = is_inner(attr);
    if let Some(doc) = attr.doc_text() {
        if doc_comment(printer, &doc, inner) {
            return;
        }
    }

    let bracket = attr
        .tokens()
        .clone()
        .into_iter()
        .find_map(|token| match token {
            TokenTree::Group(group) if group.delimiter() == Delimiter::Bracket => Some(group),
            _ => None,
        });
    let Some(bracket) = bracket else {
        token_stream(printer, attr.tokens());
        return;
    };

    printer.word("#");
    if inner {
        printer.word("!");
    }
    printer.word("[");
    attribute_tokens(printer, &bracket.stream());
    printer.word("]");
}

fn doc_comment(printer: &mut Printer, doc: &str, inner: bool) -> bool {
    // Bare CR is not allowed in Rust doc comments; fall back to #[doc = "..."].
    if doc.contains('\r') {
        return false;
    }
    let outer = !inner;
    if !doc.contains('\n') && ((outer && !doc.starts_with('/')) || inner) {
        printer.word(if inner { "//!" } else { "///" });
        printer.word(doc.trim_end_matches(' ').to_owned());
        return true;
    }

    if can_be_block_comment(doc)
        && ((outer && !doc.starts_with('*') && !doc.starts_with('/')) || inner)
    {
        let doc = doc
            .split('\n')
            .map(|line| line.trim_end_matches(' '))
            .collect::<Vec<_>>()
            .join("\n");
        printer.word(if inner { "/*!" } else { "/**" });
        printer.word(doc);
        printer.word("*/");
        return true;
    }

    false
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AttrState {
    Word,
    Punct,
    TrailingComma,
}

fn attribute_tokens(printer: &mut Printer, stream: &TokenStream) -> AttrState {
    attribute_tokens_inner(printer, stream, AttrState::Word)
}

fn attribute_tokens_inner(
    printer: &mut Printer,
    stream: &TokenStream,
    initial_state: AttrState,
) -> AttrState {
    let tokens: Vec<TokenTree> = stream.clone().into_iter().collect();
    let mut state = initial_state;
    let mut need_space = false;
    let mut last_punct_char: Option<char> = None;

    for (index, token) in tokens.iter().enumerate() {
        match token {
            TokenTree::Ident(value) => {
                if state == AttrState::Word && need_space {
                    printer.space();
                }
                ident(printer, value);
                state = AttrState::Word;
                need_space = true;
                last_punct_char = None;
            }
            TokenTree::Literal(value) => {
                if state == AttrState::Word && need_space {
                    printer.space();
                }
                token_literal(printer, value);
                state = AttrState::Word;
                need_space = true;
                last_punct_char = None;
            }
            TokenTree::Punct(punct) => {
                let ch = punct.as_char();
                let joint = punct.spacing() == proc_macro2::Spacing::Joint;

                // Prevent comment synthesis: '/' followed by '/' or '*' would
                // form '//' or '/*'. Emit a space when the previous punct was
                // a non-joint '/'.
                if last_punct_char == Some('/') && (ch == '/' || ch == '*') {
                    printer.word(" ");
                }

                if state == AttrState::Word && ch == '=' && !joint {
                    printer.nbsp();
                }
                if ch == ',' && index + 1 == tokens.len() {
                    printer.trailing_comma(true);
                    state = AttrState::TrailingComma;
                    need_space = false;
                    last_punct_char = Some(ch);
                    continue;
                }

                token_punct(printer, ch);
                if ch == '=' && !joint {
                    printer.nbsp();
                } else if ch == ',' {
                    printer.space();
                }
                state = AttrState::Punct;
                need_space = matches!(ch, ',' | '=') && !joint;
                last_punct_char = Some(ch);
            }
            TokenTree::Group(group) => {
                let delimiter = group.delimiter();
                match delimiter {
                    Delimiter::Parenthesis => {
                        printer.word("(");
                        printer.cbox(INDENT);
                        printer.zerobreak();
                    }
                    Delimiter::Brace => printer.word("{"),
                    Delimiter::Bracket => printer.word("["),
                    Delimiter::None => {}
                }

                let group_state =
                    attribute_tokens_inner(printer, &group.stream(), AttrState::Punct);

                match delimiter {
                    Delimiter::Parenthesis => {
                        if group_state != AttrState::TrailingComma {
                            printer.zerobreak();
                        }
                        printer.offset(-INDENT);
                        printer.end();
                        printer.word(")");
                    }
                    Delimiter::Brace => printer.word("}"),
                    Delimiter::Bracket => printer.word("]"),
                    Delimiter::None => {}
                }
                state = AttrState::Punct;
                need_space = true;
                last_punct_char = None;
            }
        }
    }
    state
}

fn can_be_block_comment(value: &str) -> bool {
    if value.ends_with('/') {
        return false;
    }
    let mut chars = value.chars().peekable();
    let mut depth = 0usize;
    while let Some(ch) = chars.next() {
        if ch == '/' && chars.peek() == Some(&'*') {
            chars.next();
            depth += 1;
        } else if ch == '*' && chars.peek() == Some(&'/') {
            chars.next();
            if depth == 0 {
                return false;
            }
            depth -= 1;
        }
    }
    depth == 0
}

impl Pretty for Attribute {
    fn pretty(&self, printer: &mut Printer) {
        attribute(printer, self);
        printer.space();
    }
}
