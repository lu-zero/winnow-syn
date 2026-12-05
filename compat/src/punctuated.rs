//! A list of values with punctuation between them.

use std::ops::{Index, IndexMut};
use std::{slice, vec};

use proc_macro2::TokenStream;
use quote::ToTokens;

use crate::parse::{Parse, ParseStream};
use crate::token::Token;
use crate::Result;

/// Values of type `T` separated by `P`, with an optional trailing `P`.
#[derive(Clone)]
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

    /// Removes the last value and any punctuation after it.
    pub fn pop(&mut self) -> Option<T> {
        self.pop_pair().map(Pair::into_value)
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

    /// Whether the list ends in punctuation.
    pub fn trailing_punct(&self) -> bool {
        !self.is_empty() && self.empty_or_trailing()
    }

    /// Whether the list is empty or ends in punctuation, so that
    /// [`push_value`](Self::push_value) is allowed.
    pub fn empty_or_trailing(&self) -> bool {
        self.puncts.len() == self.values.len()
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

    /// Inserts a value, with default punctuation to separate it.
    ///
    /// # Panics
    ///
    /// If `index` is greater than the number of values.
    pub fn insert(&mut self, index: usize, value: T)
    where
        P: Default,
    {
        assert!(
            index <= self.len(),
            "Punctuated::insert: index out of range",
        );
        if index == self.len() {
            self.push(value);
        } else {
            self.values.insert(index, value);
            self.puncts.insert(index, P::default());
        }
    }

    /// Removes everything.
    pub fn clear(&mut self) {
        self.values.clear();
        self.puncts.clear();
    }

    /// Parses values until the input is empty.  A trailing `P` is allowed.
    pub fn parse_terminated(input: ParseStream) -> Result<Self>
    where
        T: Parse,
        P: Parse,
    {
        Self::parse_terminated_with(input, T::parse)
    }

    /// Like [`parse_terminated`](Self::parse_terminated), with a parser
    /// function for the values.
    pub fn parse_terminated_with<'a>(
        input: ParseStream<'a>,
        parser: fn(ParseStream<'a>) -> Result<T>,
    ) -> Result<Self>
    where
        P: Parse,
    {
        let mut list = Self::new();
        while !input.is_empty() {
            list.push_value(parser(input)?);
            if input.is_empty() {
                break;
            }
            list.push_punct(input.parse()?);
        }
        Ok(list)
    }

    /// Parses one or more values.  A trailing `P` is not allowed, and the list
    /// ends at the first token that is not a `P`.
    pub fn parse_separated_nonempty(input: ParseStream) -> Result<Self>
    where
        T: Parse,
        P: Token + Parse,
    {
        Self::parse_separated_nonempty_with(input, T::parse)
    }

    /// Like [`parse_separated_nonempty`](Self::parse_separated_nonempty), with
    /// a parser function for the values.
    pub fn parse_separated_nonempty_with<'a>(
        input: ParseStream<'a>,
        parser: fn(ParseStream<'a>) -> Result<T>,
    ) -> Result<Self>
    where
        P: Token + Parse,
    {
        let mut list = Self::new();
        list.push_value(parser(input)?);
        while P::peek(input.rest()) {
            list.push_punct(input.parse()?);
            list.push_value(parser(input)?);
        }
        Ok(list)
    }
}

impl<T, P> Default for Punctuated<T, P> {
    fn default() -> Self {
        Self::new()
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

/// Panics if a pair without punctuation is not the last one.
impl<T, P: Default> Extend<Pair<T, P>> for Punctuated<T, P> {
    fn extend<I: IntoIterator<Item = Pair<T, P>>>(&mut self, pairs: I) {
        if !self.empty_or_trailing() {
            self.puncts.push(P::default());
        }
        self.push_pairs(pairs);
    }
}

/// Panics if a pair without punctuation is not the last one.
impl<T, P> FromIterator<Pair<T, P>> for Punctuated<T, P> {
    fn from_iter<I: IntoIterator<Item = Pair<T, P>>>(pairs: I) -> Self {
        let mut list = Self::new();
        list.push_pairs(pairs);
        list
    }
}

impl<T, P> Punctuated<T, P> {
    fn push_pairs(&mut self, pairs: impl IntoIterator<Item = Pair<T, P>>) {
        for pair in pairs {
            let (value, punct) = pair.into_tuple();
            self.push_value(value);
            self.puncts.extend(punct);
        }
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
#[derive(Clone)]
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
#[derive(Clone, Copy)]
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
    pub fn into_value(self) -> T {
        self.into_tuple().0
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
