//! Compare `winnow_syn::derive_input` with `syn::parse_derive_input`.
//!
//! `cargo run --release --example bench -- [iterations]`

use std::hint::black_box;
use std::time::Instant;

use winnow_syn::{derive::derive_input, TokenStream};

const SRC: &str = r#"
    #[derive(Debug, Serialize)]
    #[deser(rename_all = "camelCase", tag = "kind")]
    pub struct Account<'a, T: Clone + Send, const N: usize>
    where T: 'a
    {
        id: u64,
        #[deser(default)]
        holder: &'a str,
        extra: std::collections::HashMap<String, T>,
        tags: [u8; N],
        callback: fn(&str) -> bool,
    }
"#;

fn main() {
    let iterations: usize = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(20_000);
    let tokens: TokenStream = SRC.parse().unwrap();

    let ours = derive_input(tokens.clone()).unwrap();
    let theirs: syn::DeriveInput = syn::parse2(tokens.clone()).unwrap();
    assert_eq!(ours.ident.to_string(), theirs.ident.to_string());

    let t0 = Instant::now();
    for _ in 0..iterations {
        black_box(syn::parse2::<syn::DeriveInput>(tokens.clone()).unwrap());
    }
    let syn_time = t0.elapsed();

    let t0 = Instant::now();
    for _ in 0..iterations {
        black_box(derive_input(tokens.clone()).unwrap());
    }
    let our_time = t0.elapsed();

    println!(
        "input: {} tokens, {iterations} iterations",
        tokens.into_iter().count()
    );
    println!(
        "syn 3.0.6   {:>9.2?} total, {:>7.0} ns/parse",
        syn_time,
        syn_time.as_nanos() as f64 / iterations as f64
    );
    println!(
        "winnow-syn  {:>9.2?} total, {:>7.0} ns/parse",
        our_time,
        our_time.as_nanos() as f64 / iterations as f64
    );
    println!(
        "speedup: {:.2}x",
        syn_time.as_secs_f64() / our_time.as_secs_f64()
    );
}
