//! Runs the same client code on real syn and on this crate.

use std::cell::RefCell;
use std::collections::HashMap;

use proc_macro2::{Delimiter, Group, Ident, Literal, Punct, Spacing, Span, TokenStream, TokenTree};

#[rustfmt::skip]
mod real {
    include!("client/mod.rs");
}

#[rustfmt::skip]
mod compat {
    use winnow_syn_compat as syn;
    include!("client/mod.rs");
}

fn lex(source: &str) -> TokenStream {
    source.parse().unwrap()
}

/// Compares two versions of a function on the same tokens.
fn assert_same(
    sources: &[&str],
    real: impl Fn(TokenStream) -> String,
    compat: impl Fn(TokenStream) -> String,
) {
    for source in sources {
        let tokens = lex(source);
        assert_eq!(compat(tokens.clone()), real(tokens), "{source}");
    }
}

#[test]
fn a_grammar() {
    let sources = [
        "",
        "a",
        "a,",
        "a, b = 1, c(d, e = \"x\", f(g,),), fn, h[i | j], k { l m }",
        "a b",
        "a,, b",
        "a = b",
        "a =",
        "a = -1, b = -x",
        "a(b c)",
        "a(b, c) d",
        "a(b(c(d e)))",
        "a(b = 1",
        "a[]",
        "a[b |]",
        "a[b c]",
        "a[fn]",
        "1",
        "'a",
    ];
    let sources: Vec<_> = sources
        .into_iter()
        .filter(|s| s.parse::<TokenStream>().is_ok())
        .collect();
    assert_same(&sources, real::args, compat::args);
}

#[test]
fn every_token() {
    // As itself, as the wrong token, at the end, followed by a joint `=`, in
    // an invisible group, and as a raw identifier.
    let inputs: [fn(&str) -> TokenStream; 6] = [
        lex,
        |_| lex("@@"),
        |_| TokenStream::new(),
        |text| lex(&format!("{text}=")),
        |text| invisible(lex(text)).into(),
        |_| lex("r#fn"),
    ];
    for input in inputs {
        // Lexing the same text again would give different spans.
        let cache = RefCell::new(HashMap::new());
        let input = |text: &str| {
            let mut cache = cache.borrow_mut();
            cache
                .entry(text.to_owned())
                .or_insert_with(|| input(text))
                .clone()
        };
        let (real, compat) = (real::tokens(&input), compat::tokens(&input));
        assert_eq!(real.len(), 101);
        for (compat, real) in compat.iter().zip(&real) {
            assert_eq!(compat, real);
        }
    }
}

#[test]
fn token_fields() {
    let sources = ["= -> fn _ self (a b)", "= - > fn _ self ()"];
    assert_same(&sources, real::token_fields, compat::token_fields);
}

const LITERALS: &[&str] = &[
    r#""""#,
    r#""a\n\r\t\0\\\'\"\x41\u{1F6_00}é""#,
    "\"a\\\n    b\\\n\n  c\"",
    "\"a\nb\"",
    r##"r"a\n""##,
    r###"r#"a"b'"#"###,
    r####"r##"a"#b"##"####,
    r#""a"suffix"#,
    r###"r#"a"#suffix"###,
    r#"b"a\xff\n\"""#,
    r###"br#"a"\x"#"###,
    r#"b"a"suffix"#,
    r#"c"a\xff\u{e9}é""#,
    r###"cr#"a"\x"#"###,
    r"b'a'",
    r"b'\''",
    r"b'\xff'",
    r#"b'"'"#,
    r"'a'",
    r"'\''",
    r#"'"'"#,
    r"'\u{1F600}'",
    "'é'",
    "'a'suffix",
    "0",
    "007",
    "1_000u8",
    "1usize",
    "1__",
    "0xFF",
    "0xffu8",
    "0xE5",
    "0x1f32",
    "0xDEAD_BEEF_i64",
    "0o17",
    "0b1010_u8",
    "0b_1",
    "0xffffffffffffffffffffffffffffffffffff",
    "340282366920938463463374607431768211456",
    "1f32",
    "1_f64",
    "1suffix",
    "1.",
    "1.0",
    "1.5f32",
    "1_0.0_1",
    "1e3",
    "1E3",
    "1e+3",
    "1e-3f64",
    "1_0e1_0",
    "1.5e1_f32",
    "0.0e0",
    "true",
    "false",
    "-1",
    "-0x1F",
    "-1.5",
    "-1e3",
    "- 1",
    "-true",
    "-\"a\"",
    "-'a'",
    "--1",
    "+1",
    "r#true",
    "a",
    "(1)",
    "1 2",
    "",
];

#[test]
fn literals() {
    assert_same(LITERALS, real::lit, compat::lit);
    assert_same(LITERALS, real::lit_peeks, compat::lit_peeks);
}

#[test]
fn literals_made_from_values() {
    let literals = || {
        [
            Literal::i32_suffixed(-1),
            Literal::i32_unsuffixed(-1),
            Literal::f64_unsuffixed(-1.5),
            Literal::f32_suffixed(1e30),
            Literal::string("\0\u{7f}\u{200b}\\"),
            Literal::byte_string(b"\0\xff\""),
            Literal::c_string(c"\x01\xff"),
            Literal::character('\u{0}'),
        ]
        .map(|literal| TokenStream::from(TokenTree::from(literal)))
    };
    for (a, b) in literals().into_iter().zip(literals()) {
        assert_eq!(compat::lit(a), real::lit(b));
    }
}

#[test]
fn constructors_and_parse_quote() {
    assert_eq!(compat::built(), real::built());
}

#[test]
fn string_contents() {
    let sources = [
        r#""a, b(c = 1)""#,
        r#""a, b(c d)""#,
        r#""a =""#,
        r#""a"suffix"#,
        r#""a(""#,
        r#""""#,
        "1",
    ];
    assert_same(&sources, real::in_string, compat::in_string);
    for source in ["a", "fn", "r#fn", "_", "a b", "", "("] {
        assert_eq!(compat::from_str(source), real::from_str(source), "{source}");
    }
}

#[test]
fn errors() {
    for source in ["a b (c)", "a", ""] {
        let tokens = lex(source);
        assert_eq!(compat::errors(tokens.clone()), real::errors(tokens));
    }
}

/// xorshift64*, so that failures are reproducible.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn bytes(&mut self, len: u64) -> Vec<u8> {
        (0..len).map(|_| self.next() as u8).collect()
    }
}

#[test]
fn random_punctuated_operations() {
    for seed in 0..2_000 {
        let ops = Rng::new(seed).bytes(40);
        assert_eq!(
            compat::punctuated(&ops),
            real::punctuated(&ops),
            "seed {seed}"
        );
    }
}

fn invisible(tokens: TokenStream) -> TokenTree {
    Group::new(Delimiter::None, tokens).into()
}

/// Random tokens, many of them in invisible groups.  `spans` has a different
/// span for each token.
fn random_tokens(rng: &mut Rng, depth: u64, spans: &mut dyn Iterator<Item = Span>) -> TokenStream {
    let mut out = Vec::new();
    for _ in 0..rng.below(6) {
        let span = spans.next().unwrap();
        let spacing = match rng.below(3) {
            0 => Spacing::Alone,
            _ => Spacing::Joint,
        };
        let mut token: TokenTree = match rng.below(if depth == 0 { 8 } else { 15 }) {
            0 => Ident::new("a", span).into(),
            1 => Ident::new(["fn", "_", "static", "true"][rng.below(4) as usize], span).into(),
            2 => Literal::u8_unsuffixed(1).into(),
            3 => Literal::string("s").into(),
            4 => Punct::new(['=', ',', '-'][rng.below(3) as usize], spacing).into(),
            5 => Punct::new('.', spacing).into(),
            6 | 7 => {
                let mut apostrophe = Punct::new('\'', Spacing::Joint);
                apostrophe.set_span(span);
                out.push(apostrophe.into());
                Ident::new("static", spans.next().unwrap()).into()
            }
            n => {
                let delimiter = match n {
                    8 => Delimiter::Parenthesis,
                    9 => Delimiter::Brace,
                    10 => Delimiter::Bracket,
                    _ => Delimiter::None,
                };
                Group::new(delimiter, random_tokens(rng, depth - 1, spans)).into()
            }
        };
        token.set_span(span);
        out.push(token);
    }
    out.into_iter().collect()
}

#[test]
fn random_parser_calls() {
    let source = lex(&"x ".repeat(4_000));
    let spans: Vec<_> = source.into_iter().map(|token| token.span()).collect();
    let (mut finished, mut failed) = (0, 0);
    for seed in 0..20_000 {
        let mut rng = Rng::new(seed);
        let tokens = random_tokens(&mut rng, 4, &mut spans.iter().copied());
        let ops = rng.bytes(1 + seed % 24);
        let real = real::random(tokens.clone(), &ops);
        let compat = compat::random(tokens.clone(), &ops);
        assert_eq!(compat, real, "seed {seed}, {ops:?}: {tokens:?}");
        match real.last().unwrap().as_str() {
            "ok" => finished += 1,
            _ => failed += 1,
        }
    }
    // Otherwise the calls would not test both outcomes.
    assert!(finished > 1_000 && failed > 1_000, "{finished} {failed}");
}
