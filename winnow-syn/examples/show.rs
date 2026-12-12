//! Show the parsed AST for a derive-shaped input.
//!
//! `cargo run --example show`

use winnow_syn::{derive::derive_input, TokenStream};

fn main() {
    let src: TokenStream = r#"
        #[deser(rename_all = "camelCase")]
        pub struct Account<'a, T: Clone> where T: Send {
            id: u64,
            #[deser(default)]
            holder: &'a str,
        }
    "#
    .parse()
    .unwrap();
    let input = derive_input(src).unwrap();
    println!("{input:#?}");
}
