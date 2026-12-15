mod attr_setters;
mod syntax_errors;

use crate::util::prelude::*;
use expect_test::{ExpectFile, expect_file};
use proc_macro2::{Delimiter, Spacing, TokenTree};

fn snapshot(test_name: &str) -> ExpectFile {
    let snapshot_path = format!(
        "{}/tests/snapshots/{test_name}.rs",
        env!("CARGO_MANIFEST_DIR")
    );
    expect_file![snapshot_path]
}

#[track_caller]
fn assert_snapshot(test_name: &'static str, actual: &dyn ToTokens) {
    let actual = pretty(actual.to_token_stream());
    snapshot(test_name).assert_eq(&actual);
}

/// A small token-based pretty printer for the snapshot tests.
///
/// It is deliberately simple: it only inserts line breaks after `;` and around
/// braces, and spaces between word-like tokens. The snapshots are regenerated
/// from its output, so it only has to be deterministic and readable.
pub(crate) fn pretty(tokens: TokenStream) -> String {
    let mut printer = PrettyPrinter::default();
    printer.print(tokens);

    let mut output = printer.out;
    while output.ends_with(' ') {
        output.pop();
    }
    if !output.is_empty() && !output.ends_with('\n') {
        output.push('\n');
    }
    output
}

#[derive(Default)]
struct PrettyPrinter {
    out: String,
    indent: usize,
}

impl PrettyPrinter {
    fn push(&mut self, text: &str) {
        self.out.push_str(text);
    }

    fn space(&mut self) {
        if !self.out.is_empty() && !self.out.ends_with([' ', '\n']) {
            self.out.push(' ');
        }
    }

    fn newline(&mut self) {
        while self.out.ends_with(' ') {
            self.out.pop();
        }

        if !self.out.is_empty() && !self.out.ends_with('\n') {
            self.out.push('\n');
        }

        for _ in 0..self.indent {
            self.out.push_str("    ");
        }
    }

    fn print(&mut self, tokens: TokenStream) {
        let mut prev: Option<TokenTree> = None;

        for token in tokens {
            match &token {
                TokenTree::Group(group) => match group.delimiter() {
                    Delimiter::Brace => {
                        self.space();
                        self.push("{");
                        if group.stream().is_empty() {
                            self.push("}");
                        } else {
                            self.indent += 1;
                            self.newline();
                            self.print(group.stream());
                            self.indent -= 1;
                            self.newline();
                            self.push("}");
                        }
                    }
                    Delimiter::Parenthesis => {
                        self.push("(");
                        self.print(group.stream());
                        self.push(")");
                    }
                    Delimiter::Bracket => {
                        self.push("[");
                        self.print(group.stream());
                        self.push("]");
                    }
                    Delimiter::None => self.print(group.stream()),
                },
                TokenTree::Ident(ident) => {
                    if needs_space(prev.as_ref()) {
                        self.space();
                    }
                    self.push(&ident.to_string());
                }
                TokenTree::Literal(lit) => {
                    if needs_space(prev.as_ref()) {
                        self.space();
                    }
                    self.push(&lit.to_string());
                }
                TokenTree::Punct(punct) => {
                    let ch = punct.as_char();
                    match ch {
                        ';' => {
                            self.push(";");
                            self.newline();
                        }
                        ',' => self.push(", "),
                        '#' => self.push("#"),
                        '\'' => self.push("'"),
                        _ if punct.spacing() == Spacing::Joint => self.push(&ch.to_string()),
                        '>' => {
                            let arrow = matches!(
                                prev,
                                Some(TokenTree::Punct(prev)) if matches!(prev.as_char(), '-' | '=')
                            );
                            self.push(">");
                            if arrow {
                                self.push(" ");
                            }
                        }
                        ':' => {
                            let colon = matches!(
                                prev,
                                Some(TokenTree::Punct(prev)) if prev.as_char() == ':'
                            );
                            self.push(":");
                            if !colon {
                                self.push(" ");
                            }
                        }
                        '=' | '+' | '|' => {
                            self.space();
                            self.push(&ch.to_string());
                            self.push(" ");
                        }
                        _ => self.push(&ch.to_string()),
                    }
                }
            }

            prev = Some(token);
        }
    }
}

fn needs_space(prev: Option<&TokenTree>) -> bool {
    match prev {
        Some(TokenTree::Ident(_) | TokenTree::Literal(_)) => true,
        Some(TokenTree::Group(group)) => {
            matches!(
                group.delimiter(),
                Delimiter::Parenthesis | Delimiter::Bracket
            )
        }
        Some(TokenTree::Punct(punct)) => matches!(punct.as_char(), '=' | '>' | '+' | '|'),
        None => false,
    }
}
