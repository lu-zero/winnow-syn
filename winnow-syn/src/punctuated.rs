//! A list of values with punctuation between them.
//!
//! [`Punctuated`] keeps the values and the punctuation after each of them, so a
//! trailing separator can be told apart from none.  The parse methods are
//! winnow parsers over `Tokens`.

use std::ops::{Index, IndexMut};
use std::{slice, vec};

use proc_macro2::TokenStream;
use quote::ToTokens;

#[cfg(feature = "grammar")]
use crate::tokens::Tokens;
#[cfg(feature = "grammar")]
use crate::SpanError;
#[cfg(feature = "grammar")]
use winnow::prelude::*;
#[cfg(feature = "grammar")]
use winnow::stream::Stream;

/// Values of type `T` separated by `P`, with an optional trailing `P`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Punctuated<T, P> {
    values: Vec<T>,
    /// The punctuation after each value.  Only the last value can have none.
    puncts: Vec<P>,
}

/// Iterates over borrowed values.
pub type Iter<'a, T> = slice::Iter<'a, T>;
/// Iterates over mutably borrowed values.
pub type IterMut<'a, T> = slice::IterMut<'a, T>;
/// Iterates over owned values.
pub type IntoIter<T> = vec::IntoIter<T>;
/// Iterates over borrowed values and their punctuation.
pub type Pairs<'a, T, P> = PairIter<slice::Iter<'a, T>, slice::Iter<'a, P>>;
/// Iterates over mutably borrowed values and their punctuation.
pub type PairsMut<'a, T, P> = PairIter<slice::IterMut<'a, T>, slice::IterMut<'a, P>>;
/// Iterates over owned values and their punctuation.
pub type IntoPairs<T, P> = PairIter<vec::IntoIter<T>, vec::IntoIter<P>>;

impl<T, P> Punctuated<T, P> {
    /// An empty list.
    pub const fn new() -> Self {
        Self {
            values: Vec::new(),
            puncts: Vec::new(),
        }
    }

    /// Whether there are no values.
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// The number of values.
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// The first value.
    pub fn first(&self) -> Option<&T> {
        self.values.first()
    }

    /// The first value.
    pub fn first_mut(&mut self) -> Option<&mut T> {
        self.values.first_mut()
    }

    /// The last value.
    pub fn last(&self) -> Option<&T> {
        self.values.last()
    }

    /// The last value.
    pub fn last_mut(&mut self) -> Option<&mut T> {
        self.values.last_mut()
    }

    /// The value at `index`.
    pub fn get(&self, index: usize) -> Option<&T> {
        self.values.get(index)
    }

    /// The value at `index`.
    pub fn get_mut(&mut self, index: usize) -> Option<&mut T> {
        self.values.get_mut(index)
    }

    /// Iterates over the values.
    pub fn iter(&self) -> Iter<'_, T> {
        self.values.iter()
    }

    /// Iterates over the values.
    pub fn iter_mut(&mut self) -> IterMut<'_, T> {
        self.values.iter_mut()
    }

    /// Iterates over the values and their punctuation.
    pub fn pairs(&self) -> Pairs<'_, T, P> {
        PairIter {
            values: self.values.iter(),
            puncts: self.puncts.iter(),
        }
    }

    /// Iterates over the values and their punctuation.
    pub fn pairs_mut(&mut self) -> PairsMut<'_, T, P> {
        PairIter {
            values: self.values.iter_mut(),
            puncts: self.puncts.iter_mut(),
        }
    }

    /// Iterates over the values and their punctuation.
    pub fn into_pairs(self) -> IntoPairs<T, P> {
        PairIter {
            values: self.values.into_iter(),
            puncts: self.puncts.into_iter(),
        }
    }

    /// Whether the list is empty or ends in punctuation, so that
    /// [`push_value`](Self::push_value) is allowed.
    pub fn empty_or_trailing(&self) -> bool {
        self.puncts.len() == self.values.len()
    }

    /// Whether the list ends in punctuation.
    pub fn trailing_punct(&self) -> bool {
        !self.is_empty() && self.empty_or_trailing()
    }

    /// Appends a value.
    ///
    /// # Panics
    ///
    /// If the last value has no punctuation after it.
    pub fn push_value(&mut self, value: T) {
        assert!(
            self.empty_or_trailing(),
            "Punctuated::push_value: punctuation is missing after the last value",
        );
        self.values.push(value);
    }

    /// Appends punctuation.
    ///
    /// # Panics
    ///
    /// If the list is empty or already ends in punctuation.
    pub fn push_punct(&mut self, punctuation: P) {
        assert!(
            !self.empty_or_trailing(),
            "Punctuated::push_punct: there is no value before the punctuation",
        );
        self.puncts.push(punctuation);
    }

    /// Appends a value, after default punctuation if there is none.
    pub fn push(&mut self, value: T)
    where
        P: Default,
    {
        if !self.empty_or_trailing() {
            self.puncts.push(P::default());
        }
        self.values.push(value);
    }

    /// Removes the trailing punctuation.
    pub fn pop_punct(&mut self) -> Option<P> {
        if self.trailing_punct() {
            self.puncts.pop()
        } else {
            None
        }
    }

    /// Removes the last value and any punctuation after it.
    pub fn pop_pair(&mut self) -> Option<Pair<T, P>> {
        let punct = self.pop_punct();
        let value = self.values.pop()?;
        Some(Pair::new(value, punct))
    }

    /// Removes the last value and any punctuation after it.
    pub fn pop(&mut self) -> Option<T> {
        self.pop_pair().map(Pair::into_value)
    }

    /// Removes everything.
    pub fn clear(&mut self) {
        self.values.clear();
        self.puncts.clear();
    }

    /// Parses values until the input is empty.  A trailing `P` is allowed.
    ///
    /// Any token stream works: [`Tokens`](crate::Tokens) and
    /// [`Input`](crate::Input).
    #[cfg(feature = "grammar")]
    pub fn parse_terminated<I, V, S>(mut value: V, mut punct: S) -> impl Parser<I, Self, SpanError>
    where
        I: Stream + Clone,
        V: Parser<I, T, SpanError>,
        S: Parser<I, P, SpanError>,
    {
        move |input: &mut I| {
            let mut list = Self::new();
            while input.eof_offset() > 0 {
                list.push_value(value.parse_next(input)?);
                if input.eof_offset() == 0 {
                    break;
                }
                list.push_punct(punct.parse_next(input)?);
            }
            Ok(list)
        }
    }

    /// Parses one or more values.  A trailing `P` is not allowed, and the list
    /// ends at the first token that is not a `P`.
    ///
    /// Any token stream works: [`Tokens`](crate::Tokens) and
    /// [`Input`](crate::Input).
    #[cfg(feature = "grammar")]
    pub fn parse_separated_nonempty<I, V, S>(
        mut value: V,
        mut punct: S,
    ) -> impl Parser<I, Self, SpanError>
    where
        I: Stream + Clone,
        V: Parser<I, T, SpanError>,
        S: Parser<I, P, SpanError>,
    {
        move |input: &mut I| {
            let mut list = Self::new();
            list.push_value(value.parse_next(input)?);
            while input.eof_offset() > 0 {
                let before = input.checkpoint();
                match punct.parse_next(input) {
                    Ok(punctuation) => {
                        list.push_punct(punctuation);
                        list.push_value(value.parse_next(input)?);
                    }
                    Err(error) if !error.is_cut() => {
                        input.reset(&before);
                        break;
                    }
                    Err(error) => return Err(error),
                }
            }
            Ok(list)
        }
    }
}

impl<T, P: Default> Extend<T> for Punctuated<T, P> {
    fn extend<I: IntoIterator<Item = T>>(&mut self, values: I) {
        for value in values {
            self.push(value);
        }
    }
}

impl<T, P: Default> FromIterator<T> for Punctuated<T, P> {
    fn from_iter<I: IntoIterator<Item = T>>(values: I) -> Self {
        let mut list = Self::new();
        list.extend(values);
        list
    }
}

/// Appends pairs, inserting `P::default()` first when the list has no
/// trailing punctuation.
///
/// # Panics
///
/// If a pair other than the last has no punctuation.
impl<T, P: Default> Extend<Pair<T, P>> for Punctuated<T, P> {
    fn extend<I: IntoIterator<Item = Pair<T, P>>>(&mut self, pairs: I) {
        if !self.empty_or_trailing() {
            self.push_punct(P::default());
        }
        for pair in pairs {
            let (value, punct) = pair.into_tuple();
            self.push_value(value);
            self.puncts.extend(punct);
        }
    }
}

impl<T, P: Default> FromIterator<Pair<T, P>> for Punctuated<T, P> {
    fn from_iter<I: IntoIterator<Item = Pair<T, P>>>(pairs: I) -> Self {
        let mut list = Self::new();
        list.extend(pairs);
        list
    }
}

impl<T, P> IntoIterator for Punctuated<T, P> {
    type Item = T;
    type IntoIter = IntoIter<T>;

    fn into_iter(self) -> IntoIter<T> {
        self.values.into_iter()
    }
}

impl<'a, T, P> IntoIterator for &'a Punctuated<T, P> {
    type Item = &'a T;
    type IntoIter = Iter<'a, T>;

    fn into_iter(self) -> Iter<'a, T> {
        self.iter()
    }
}

impl<'a, T, P> IntoIterator for &'a mut Punctuated<T, P> {
    type Item = &'a mut T;
    type IntoIter = IterMut<'a, T>;

    fn into_iter(self) -> IterMut<'a, T> {
        self.iter_mut()
    }
}

impl<T, P> Index<usize> for Punctuated<T, P> {
    type Output = T;

    fn index(&self, index: usize) -> &T {
        &self.values[index]
    }
}

impl<T, P> IndexMut<usize> for Punctuated<T, P> {
    fn index_mut(&mut self, index: usize) -> &mut T {
        &mut self.values[index]
    }
}

impl<T: ToTokens, P: ToTokens> ToTokens for Punctuated<T, P> {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        for pair in self.pairs() {
            pair.to_tokens(tokens);
        }
    }
}

/// Iterates over values and the punctuation after each of them.
#[derive(Clone, Debug)]
pub struct PairIter<V, P> {
    values: V,
    puncts: P,
}

impl<V: Iterator, P: Iterator> Iterator for PairIter<V, P> {
    type Item = Pair<V::Item, P::Item>;

    fn next(&mut self) -> Option<Self::Item> {
        let value = self.values.next()?;
        Some(Pair::new(value, self.puncts.next()))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.values.size_hint()
    }
}

impl<V, P> DoubleEndedIterator for PairIter<V, P>
where
    V: DoubleEndedIterator + ExactSizeIterator,
    P: DoubleEndedIterator + ExactSizeIterator,
{
    fn next_back(&mut self) -> Option<Self::Item> {
        let punct = if self.puncts.len() == self.values.len() {
            self.puncts.next_back()
        } else {
            None
        };
        let value = self.values.next_back()?;
        Some(Pair::new(value, punct))
    }
}

impl<V: ExactSizeIterator, P: Iterator> ExactSizeIterator for PairIter<V, P> {}

/// A value and the punctuation after it, if there is any.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pair<T, P> {
    /// A value with punctuation after it.
    Punctuated(T, P),
    /// The last value, without punctuation after it.
    End(T),
}

impl<T, P> Pair<T, P> {
    /// A pair from a value and optional punctuation.
    pub fn new(value: T, punct: Option<P>) -> Self {
        match punct {
            Some(punct) => Pair::Punctuated(value, punct),
            None => Pair::End(value),
        }
    }

    /// The value.
    pub fn value(&self) -> &T {
        match self {
            Pair::Punctuated(value, _) | Pair::End(value) => value,
        }
    }

    /// The value.
    pub fn value_mut(&mut self) -> &mut T {
        match self {
            Pair::Punctuated(value, _) | Pair::End(value) => value,
        }
    }

    /// The punctuation.
    pub fn punct(&self) -> Option<&P> {
        match self {
            Pair::Punctuated(_, punct) => Some(punct),
            Pair::End(_) => None,
        }
    }

    /// The punctuation.
    pub fn punct_mut(&mut self) -> Option<&mut P> {
        match self {
            Pair::Punctuated(_, punct) => Some(punct),
            Pair::End(_) => None,
        }
    }

    /// The value and the punctuation.
    pub fn into_tuple(self) -> (T, Option<P>) {
        match self {
            Pair::Punctuated(value, punct) => (value, Some(punct)),
            Pair::End(value) => (value, None),
        }
    }

    /// The value.
    pub fn into_value(self) -> T {
        self.into_tuple().0
    }
}

impl<T: Clone, P: Clone> Pair<&T, &P> {
    /// Clones the value and the punctuation.
    pub fn cloned(self) -> Pair<T, P> {
        let (value, punct) = self.into_tuple();
        Pair::new(value.clone(), punct.cloned())
    }
}

impl<T: ToTokens, P: ToTokens> ToTokens for Pair<T, P> {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        self.value().to_tokens(tokens);
        self.punct().to_tokens(tokens);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{token_vec, TokenTree};

    fn token_list(text: &str) -> Vec<TokenTree> {
        token_vec(text.parse().unwrap())
    }

    #[test]
    fn push_pop_and_index() {
        let mut list: Punctuated<&str, char> = Punctuated::new();
        assert!(list.is_empty());
        list.push_value("a");
        list.push_punct(',');
        list.push_value("b");
        assert_eq!(list.len(), 2);
        assert_eq!(list[0], "a");
        assert_eq!(list.last(), Some(&"b"));
        assert!(!list.trailing_punct());

        list.push_punct(',');
        assert!(list.trailing_punct());
        assert_eq!(list.pop_punct(), Some(','));
        assert_eq!(list.pop(), Some("b"));
        assert_eq!(list.pop(), Some("a"));
        assert!(list.is_empty());
    }

    #[derive(Clone, Debug, Default, PartialEq)]
    struct Sep;

    #[test]
    fn push_inserts_default_punctuation() {
        let mut list: Punctuated<u8, Sep> = Punctuated::new();
        list.push(1);
        list.push(2);
        assert_eq!(
            list.pairs()
                .map(|pair| pair.cloned().into_tuple())
                .collect::<Vec<_>>(),
            [(1, Some(Sep)), (2, None)]
        );
    }

    #[test]
    fn pairs_and_into_pairs() {
        let list: Punctuated<u8, char> = [
            Pair::Punctuated(1, ','),
            Pair::Punctuated(2, ','),
            Pair::End(3),
        ]
        .into_iter()
        .collect();
        assert_eq!(
            list.pairs().map(|p| p.cloned()).collect::<Vec<_>>(),
            [
                Pair::Punctuated(1, ','),
                Pair::Punctuated(2, ','),
                Pair::End(3)
            ]
        );
        assert_eq!(
            list.clone()
                .into_pairs()
                .map(Pair::into_value)
                .collect::<Vec<_>>(),
            [1, 2, 3]
        );
    }

    #[test]
    fn extending_pairs_inserts_a_separator() {
        let mut list: Punctuated<u8, Sep> = Punctuated::new();
        list.push(1);
        list.extend([Pair::Punctuated(2, Sep), Pair::End(3)]);
        assert_eq!(
            list.pairs().map(|pair| pair.cloned()).collect::<Vec<_>>(),
            [
                Pair::Punctuated(1, Sep),
                Pair::Punctuated(2, Sep),
                Pair::End(3)
            ]
        );

        let list: Punctuated<u8, Sep> = [Pair::End(1)].into_iter().collect();
        assert_eq!(
            list.pairs().map(|pair| pair.cloned()).collect::<Vec<_>>(),
            [Pair::End(1)]
        );
    }

    #[test]
    #[should_panic(expected = "punctuation is missing")]
    fn a_pair_without_punctuation_must_be_last() {
        let mut list: Punctuated<u8, Sep> = Punctuated::new();
        list.extend([Pair::End(1), Pair::End(2)]);
    }

    #[test]
    fn emits_values_and_punctuation() {
        use proc_macro2::{Punct, Spacing};
        let mut list: Punctuated<proc_macro2::Ident, Punct> = Punctuated::new();
        list.push_value(proc_macro2::Ident::new("a", proc_macro2::Span::call_site()));
        list.push_punct(Punct::new(',', Spacing::Alone));
        list.push_value(proc_macro2::Ident::new("b", proc_macro2::Span::call_site()));
        assert_eq!(list.to_token_stream().to_string(), "a , b");
    }

    #[cfg(feature = "grammar")]
    mod parsing {
        use super::*;
        use crate::grammar::ident;
        use crate::tokens::P;

        fn terminated(text: &str) -> (Vec<String>, bool) {
            let tokens = token_list(text);
            let mut parser = Punctuated::<_, _>::parse_terminated(ident, P(','));
            let list = parser.parse_next(&mut Tokens::new(&tokens)).unwrap();
            (
                list.iter().map(ToString::to_string).collect(),
                list.trailing_punct(),
            )
        }

        #[test]
        fn terminated_takes_a_trailing_punctuation() {
            let (names, trailing) = terminated("a, b,");
            assert_eq!(names, ["a", "b"]);
            assert!(trailing);
            assert!(!terminated("a, b").1);
        }

        #[test]
        fn terminated_rejects_a_missing_separator() {
            let tokens = token_list("a b");
            let mut parser = Punctuated::<_, _>::parse_terminated(ident, P(','));
            assert!(parser.parse_next(&mut Tokens::new(&tokens)).is_err());
        }

        #[test]
        fn separated_stops_before_other_tokens() {
            let tokens = token_list("a, b ; c");
            let mut parser = Punctuated::<_, _>::parse_separated_nonempty(ident, P(','));
            let mut input = Tokens::new(&tokens);
            let list = parser.parse_next(&mut input).unwrap();
            assert_eq!(list.len(), 2);
            assert!(!list.trailing_punct());
            assert_eq!(input.len(), 2);
        }

        #[test]
        fn parses_over_input_too() {
            let tokens = token_list("a, b,");
            let mut input: crate::Input<'_> = &tokens;
            let mut parser = Punctuated::<_, _>::parse_terminated(crate::ident, crate::punct(','));
            let list = parser.parse_next(&mut input).unwrap();
            assert_eq!(list.len(), 2);
            assert!(list.trailing_punct());
            assert!(input.is_empty());

            let tokens = token_list("a, b ; c");
            let mut input: crate::Input<'_> = &tokens;
            let mut parser =
                Punctuated::<_, _>::parse_separated_nonempty(crate::ident, crate::punct(','));
            let list = parser.parse_next(&mut input).unwrap();
            assert_eq!(list.len(), 2);
            assert_eq!(input.len(), 2);
        }

        #[test]
        fn separated_needs_a_value() {
            let tokens = token_list("");
            let mut parser = Punctuated::<_, _>::parse_separated_nonempty(ident, P(','));
            assert!(parser.parse_next(&mut Tokens::new(&tokens)).is_err());
        }
    }
}
