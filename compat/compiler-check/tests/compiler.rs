//! Each `check!` fails to compile if syn and the facade disagree.

use compiler_check::{check, debug};

const RANDOM_RUNS: usize = 500;

fn assert_ran((finished, failed): (usize, usize)) {
    assert_eq!(finished + failed, RANDOM_RUNS);
}

#[test]
fn source_tokens() {
    assert_ran(check!());
    assert_ran(check!(a, b = 1, c(d, e = "x", f(g,),), fn, h[i | j], k { l m }));
    assert_ran(check!(a(b c)));
    assert_ran(check!(a = b));
    assert_ran(check!(a = -1, b = -1.5));
    assert_ran(check!(= -> fn _ self (a b)));
    assert_ran(check!('a 'static '_ ..= ... .. . = == => r#fn r#type));
    for ran in [
        check!("a\x41\u{e9}\n"),
        check!(r#"a"b"#),
        check!(b"\xff"),
        check!(c"a"),
        check!(b'\''),
        check!('"'),
        check!(0xFF_u8),
        check!(1_0E+3),
        check!(1usize),
        check!(-1),
        check!(true),
        check!("a, b(c = 1)"),
        check!("a, b(c d)"),
    ] {
        assert_ran(ran);
    }
}

/// Passes fragments on, which the compiler puts in invisible groups.
macro_rules! forward {
    ($vis:vis $ident:ident $lifetime:lifetime $literal:literal $ty:ty, $path:path, $expr:expr) => {
        [
            check!($ident = $literal, $ident($ident = $literal)),
            check!($literal),
            check!(-$literal),
            check!($vis $ident $lifetime $literal),
            check!($expr),
            check!($ident = $expr),
            check!($expr, $ty, $path; ($expr $vis) [$ty] { $path }),
            check!($vis),
        ]
    };
}

macro_rules! nested {
    ($expr:expr) => {
        forward!(pub(crate) name 'a 1 Vec<$expr>, ::std::vec::Vec<u8>, $expr)
    };
}

#[test]
fn fragments() {
    for ran in forward!(name 'a "text" Vec<u8>, ::std::vec::Vec<u8>, a + (b * 1)) {
        assert_ran(ran);
    }
    for ran in forward!(pub name 'static -1 &'a [u8], u8, "text") {
        assert_ran(ran);
    }
    for ran in nested!({ 1 + 2 }) {
        assert_ran(ran);
    }
}

#[test]
fn fragments_are_in_invisible_groups() {
    macro_rules! debug_expr {
        ($expr:expr) => {
            debug!($expr)
        };
    }
    assert!(debug_expr!(a + 1).contains("delimiter: None"));
}
