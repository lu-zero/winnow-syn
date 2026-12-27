//! Width-aware formatting for winnow-syn syntax trees and raw tokens.

/// The Oppen scan/print engine.
pub mod algorithm;
#[cfg(feature = "attrs")]
mod attr;
#[cfg(feature = "derive")]
mod data;
#[cfg(feature = "expr")]
mod expr;
#[cfg(feature = "expr")]
mod fixup;
#[cfg(feature = "generics")]
mod generics;
#[cfg(feature = "item")]
mod item;
#[cfg(feature = "expr")]
mod lit;
#[cfg(feature = "expr")]
mod mac;
#[cfg(feature = "types")]
mod member;
#[cfg(feature = "pat")]
mod pat;
#[cfg(feature = "types")]
mod path;
/// Context-aware raw token formatting.
pub mod token;
#[cfg(feature = "types")]
mod ty;

pub use algorithm::{
    delimited, BeginToken, BreakToken, Breaks, BufEntry, Delimited, DelimitedItem, Printer,
    RingBuffer, Token, INDENT, MARGIN, MIN_SPACE, SIZE_INFINITY,
};
#[cfg(feature = "attrs")]
pub use attr::{inner_attrs, is_inner};
#[cfg(feature = "expr")]
pub use mac::requires_semi;
#[cfg(feature = "types")]
pub use path::PathKind;
pub use token::{token_stream, token_stream_spaced};

/// A syntax node which can be formatted by [`Printer`].
pub trait Pretty {
    /// Enqueues this node's formatted representation.
    fn pretty(&self, printer: &mut Printer);

    /// Formats this node and resolves all pending breaks.
    fn to_pretty_string(&self) -> String {
        let mut printer = Printer::new();
        Pretty::pretty(self, &mut printer);
        printer.eof()
    }
}

/// Formats a node and resolves all pending breaks.
pub fn to_pretty_string<T: Pretty + ?Sized>(value: &T) -> String {
    Pretty::to_pretty_string(value)
}

impl Pretty for proc_macro2::TokenStream {
    fn pretty(&self, printer: &mut Printer) {
        token_stream(printer, self);
    }
}

impl Pretty for proc_macro2::TokenTree {
    fn pretty(&self, printer: &mut Printer) {
        token::token_tree(printer, self);
    }
}

impl Pretty for proc_macro2::Ident {
    fn pretty(&self, printer: &mut Printer) {
        token::ident(printer, self);
    }
}

impl Pretty for proc_macro2::Literal {
    fn pretty(&self, printer: &mut Printer) {
        token::token_literal(printer, self);
    }
}

#[cfg(all(test, feature = "item"))]
mod tests {
    use super::*;
    use crate::expr::{parse_expr, Lit};
    use crate::generics::{GenericParam, Generics};
    use proc_macro2::{Ident, Literal, Span};
    use quote::quote;

    #[test]
    fn raw_tokens_use_contextual_spacing() {
        let tokens = quote!(foo::bar!(x, y));
        assert_eq!(tokens.to_pretty_string(), "foo::bar!(x, y)");
    }

    #[test]
    fn expressions_preserve_shorthand_and_block_syntax() {
        let cases = [
            (quote!(Foo { x }), "Foo { x }"),
            (quote!(Foo { x: 1 }), "Foo { x: 1 }"),
            (quote!(unsafe { x }), "unsafe { x }"),
            (quote!(&raw const x), "&raw const x"),
        ];
        for (tokens, expected) in cases {
            let expr = parse_expr(tokens).unwrap();
            assert_eq!(expr.to_pretty_string(), expected);
        }
    }

    #[test]
    fn generic_parameters_print_lifetimes_first() {
        let ident = |name| Ident::new(name, Span::call_site());
        let generics = Generics {
            params: vec![
                GenericParam::Type {
                    attrs: Vec::new(),
                    ident: ident("T"),
                    bounds: Vec::new(),
                    default: None,
                },
                GenericParam::Lifetime {
                    attrs: Vec::new(),
                    ident: ident("a"),
                    bounds: Vec::new(),
                },
                GenericParam::Type {
                    attrs: Vec::new(),
                    ident: ident("U"),
                    bounds: Vec::new(),
                    default: None,
                },
            ],
            ..Generics::default()
        };
        assert_eq!(generics.to_pretty_string(), "<'a, T, U>");
    }

    #[test]
    fn named_struct_fields_use_multiline_layout() {
        let input = crate::derive::derive_input(quote!(
            struct S {
                x: u8,
            }
        ))
        .unwrap();
        assert_eq!(input.to_pretty_string(), "struct S {\n    x: u8,\n}\n");
    }

    #[test]
    fn formatted_expressions_reparse() {
        let cases = [
            quote!(a + b * c),
            quote!((a + b) * c),
            quote!(foo(a, b).bar::<u8>(x)?.await),
            quote!([1, 2, 3]),
            quote!([x; 4]),
            quote!((x,)),
            quote!(Foo { x, y: 1, ..base }),
            quote!(|x: u8, y| x + y),
            quote!(|| x),
            quote!(if let Some(x) = y { x } else { 0 }),
            quote!(match x {
                Some(y) if y > 0 => y,
                _ => {
                    0
                }
            }),
            quote!('outer: loop {
                break 'outer 1;
            }),
            quote!(while let Some(x) = y {
                break;
            }),
            quote!(for x in xs {
                foo(x);
            }),
            quote!(async move { x }),
            quote!(try { x }),
            quote!(const { x }),
            quote!(yield x),
            quote!(&raw mut x),
            quote!(..=y),
            quote!(x as u8),
            quote!(-x * &mut y),
        ];
        for tokens in cases {
            let expr = parse_expr(tokens).unwrap();
            let formatted = expr.to_pretty_string();
            let reparsed = formatted.parse().unwrap();
            parse_expr(reparsed).unwrap_or_else(|error| {
                panic!("formatted expression did not reparse: {formatted}\n{error:?}")
            });
        }
    }

    #[test]
    fn formatted_types_and_patterns_reparse() {
        let types = [
            quote!(&'a mut [T; N]),
            quote!(unsafe extern "C" fn(x: u8, ...) -> bool),
            quote!(for<'a> Fn(&'a str) -> bool),
            quote!(dyn A + B),
            quote!(impl A + B),
            quote!(*const T),
            quote!((A, B)),
            quote!(m!(T)),
            quote!(use<'a, T>),
        ];
        for tokens in types {
            let ty = crate::ty::parse_type(tokens).unwrap();
            let formatted = ty.to_pretty_string();
            let reparsed = formatted.parse().unwrap();
            crate::ty::parse_type(reparsed).unwrap_or_else(|error| {
                panic!("formatted type did not reparse: {formatted}\n{error:?}")
            });
        }

        let patterns = [
            quote!(ref mut x @ Some(_)),
            quote!(Foo { x, y: ref z, .. }),
            quote!(Foo(a, b)),
            quote!((a,)),
            quote!([a, ..]),
            quote!(&&mut x),
            quote!(A | B),
            quote!(a..=b),
            quote!(m!(x)),
        ];
        for tokens in patterns {
            let pat = crate::pat::parse_pattern(tokens).unwrap();
            let formatted = pat.to_pretty_string();
            let reparsed = formatted.parse().unwrap();
            crate::pat::parse_pattern(reparsed).unwrap_or_else(|error| {
                panic!("formatted pattern did not reparse: {formatted}\n{error:?}")
            });
        }
    }

    #[test]
    fn block_inner_attributes_are_preserved() {
        let block = crate::expr::parse_block(quote!(
            {
                #![allow(dead_code)]
                x;
            }
        ))
        .unwrap();
        assert_eq!(
            block.to_pretty_string(),
            "{\n    #![allow(dead_code)]\n    x;\n}"
        );
    }

    #[test]
    fn attributes_reconstruct_docs_and_nested_meta() {
        let outer = crate::attrs::parse_attribute(quote!(#[doc = " hello"])).unwrap();
        assert_eq!(outer.to_pretty_string(), "/// hello");

        let inner = crate::attrs::parse_attribute(quote!(#![doc = " hello"])).unwrap();
        assert_eq!(inner.to_pretty_string(), "//! hello");
        let mut printer = Printer::new();
        inner_attrs(&mut printer, std::slice::from_ref(&inner));
        assert_eq!(printer.eof(), "//! hello\n");

        let multiline = crate::attrs::parse_attribute(quote!(#[doc = "a\nb"])).unwrap();
        assert_eq!(multiline.to_pretty_string(), "/**a\nb*/");

        let regular = crate::attrs::parse_attribute(quote!(#[cfg(feature = "x")])).unwrap();
        assert_eq!(regular.to_pretty_string(), "#[cfg(feature = \"x\")]");
    }

    #[test]
    fn formatted_items_reparse_with_the_same_kind() {
        #[rustfmt::skip]
        let cases = [
            quote!(
                use a::{b, c as d};
            ),
            quote!(
                mod m {
                    fn f() {}
                }
            ),
            quote!(
                extern crate a as b;
            ),
            quote!(
                unsafe extern "C" {
                    pub static mut X: u8;
                    fn f(x: u8);
                    type T;
                }
            ),
            quote!(
                pub fn f<'a, T: Clone>(x: &'a T) -> u8
                where
                    T: 'a,
                {
                    x;
                }
            ),
            quote!(
                trait Tr: Clone {
                    type Out;
                    fn f(&self);
                }
            ),
            quote!(
                trait Alias = Clone + Send;
            ),
            quote!(
                unsafe impl<T> Trait<T> for Type<T>
                where
                    T: Clone,
                {
                    fn f() {}
                }
            ),
            quote!(type Alias<T> = Vec<T> where T: Clone;),
            quote!(
                const X: u8 = 1;
            ),
            quote!(
                static mut X: u8 = 1;
            ),
            quote!(m!(x);),
            quote!(
                macro_rules! m {
                    ($x:expr) => {
                        $x
                    };
                }
            ),
            quote!(
                macro m($x:expr) {
                    $x
                }
            ),
            quote!(
                struct S<T> {
                    x: T,
                }
            ),
            quote!(
                enum E {
                    A,
                    B(u8),
                    C { x: u8 },
                }
            ),
            quote!(union U { x: u8, y: u32 }),
        ];
        for (index, tokens) in cases.into_iter().enumerate() {
            let item = crate::item::parse_item_stream(tokens.clone()).unwrap_or_else(|error| {
                panic!("item fixture {index} did not parse: {tokens}\n{error:?}")
            });
            let kind = std::mem::discriminant(&item.kind);
            let formatted = item.to_pretty_string();
            let reparsed = formatted.parse().unwrap();
            let reparsed = crate::item::parse_item_stream(reparsed).unwrap_or_else(|error| {
                panic!("formatted item did not reparse: {formatted}\n{error:?}")
            });
            assert_eq!(
                kind,
                std::mem::discriminant(&reparsed.kind),
                "item kind changed after formatting:\n{formatted}"
            );
        }
    }

    #[test]
    fn interior_nul_in_c_string_becomes_compile_error() {
        let lit = Lit::CStr {
            bytes: vec![b'a', 0, b'b'],
            token: Literal::c_string(&std::ffi::CString::new("ab").unwrap()),
        };
        assert_eq!(
            lit.to_pretty_string(),
            "compile_error! { \"C string literal contains an interior NUL: [97, 0, 98]\" }"
        );
    }
}
