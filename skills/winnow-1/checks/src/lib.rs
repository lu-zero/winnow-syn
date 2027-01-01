//! The code is in `tests/`.  This is what must not compile.
//!
//! A function or closure works for every lifetime:
//!
//! ```
//! use winnow::{combinator::empty, error::EmptyError, prelude::*, stream::TokenSlice};
//! type Tokens<'t> = TokenSlice<'t, u8>;
//! fn local(mut parser: impl FnMut(&mut Tokens<'_>) -> winnow::Result<usize, EmptyError>) {
//!     parser(&mut Tokens::new(&vec![1])).unwrap();
//! }
//! local(|input| empty.value(1).parse_next(input));
//! ```
//!
//! An adapter, such as `.value(..)`, only works for one:
//!
//! ```compile_fail,E0277
//! use winnow::{combinator::empty, error::EmptyError, prelude::*, stream::TokenSlice};
//! type Tokens<'t> = TokenSlice<'t, u8>;
//! fn local(mut parser: impl for<'t> Parser<Tokens<'t>, usize, EmptyError>) {
//!     parser.parse_next(&mut Tokens::new(&vec![1])).unwrap();
//! }
//! local(empty.value(1));
//! ```
//!
//! So does `by_ref()`:
//!
//! ```compile_fail,E0277
//! use winnow::{error::EmptyError, prelude::*, stream::TokenSlice};
//! type Tokens<'t> = TokenSlice<'t, u8>;
//! fn local(mut parser: impl for<'t> Parser<Tokens<'t>, usize, EmptyError>) {
//!     parser.parse_next(&mut Tokens::new(&vec![1])).unwrap();
//! }
//! fn twice(mut parser: impl for<'t> Parser<Tokens<'t>, usize, EmptyError>) {
//!     local(parser.by_ref());
//! }
//! ```
