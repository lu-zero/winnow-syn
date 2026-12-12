//! Compares syn with winnow-syn-compat inside the compiler, on its own tokens
//! and spans.  The client code is the same as in `compat/tests`.

use proc_macro::TokenStream;

#[allow(dead_code)]
#[rustfmt::skip]
mod real {
    include!("../../tests/client/mod.rs");
}

#[allow(dead_code)]
#[rustfmt::skip]
mod compat {
    use winnow_syn_compat as syn;
    include!("../../tests/client/mod.rs");
}

const RANDOM_RUNS: u64 = 500;

/// Runs the client code on the input.  Expands to the number of random runs
/// that parsed everything and the number that did not, as a tuple.
#[proc_macro]
pub fn check(input: TokenStream) -> TokenStream {
    let input = proc_macro2::TokenStream::from(input);
    type Client = fn(proc_macro2::TokenStream) -> String;
    let clients: [(&str, Client, Client); 5] = [
        ("args", real::args, compat::args),
        ("lit", real::lit, compat::lit),
        ("lit_peeks", real::lit_peeks, compat::lit_peeks),
        ("in_string", real::in_string, compat::in_string),
        ("token_fields", real::token_fields, compat::token_fields),
    ];
    for (name, real, compat) in clients {
        assert_eq!(compat(input.clone()), real(input.clone()), "{name}");
    }
    assert_eq!(compat::errors(input.clone()), real::errors(input.clone()));

    let (mut finished, mut failed) = (0usize, 0usize);
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    for run in 0..RANDOM_RUNS {
        let ops: Vec<u8> = (0..1 + run % 24)
            .map(|_| {
                state ^= state >> 12;
                state ^= state << 25;
                state ^= state >> 27;
                (state.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 56) as u8
            })
            .collect();
        let real = real::random(input.clone(), &ops);
        assert_eq!(compat::random(input.clone(), &ops), real, "{ops:?}");
        if real.last().is_some_and(|last| last == "ok") {
            finished += 1;
        } else {
            failed += 1;
        }
    }
    quote::quote!((#finished, #failed)).into()
}

/// The debug output of the input, to check what the compiler passes.
#[proc_macro]
pub fn debug(input: TokenStream) -> TokenStream {
    let text = format!("{input:?}");
    quote::quote!(#text).into()
}
