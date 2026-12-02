# API design

How the winnow-shaped API should work. The goal is a short derive-facing API
that is still made of winnow parsers. The ports use the current one and have to
work around it.

**Status:** the attribute types are done. Everything else is a proposal, and
its names and signatures can change. The
[API backlog](./CHECKLIST.md#api-ergonomics-backlog-pending) tracks the work.

## Goals

- One obvious way to parse a token stream into a typed node.
- One obvious way to read attributes and meta values.
- One obvious way to emit a node as tokens, with spans preserved.
- Errors that point at tokens without repeating span plumbing in every derive.
- **The easy way is the correct way.** Input in a form that a derive does not
  expect is an error, never a missing value.
- No `ParseStream`, `Punctuated<T, P>` or lookahead API just to imitate syn.
- A derive that uses the API is smaller and faster than with syn.
  [RESULTS.md](../bench/RESULTS.md) has the current results.

## What syn gets right conceptually

| syn idea | keep the idea, not the shape |
|---|---|
| `parse2::<T>(tokens)` / `parse_macro_input!` | one entry point that consumes the whole stream |
| `ToTokens` on every node | one trait covering the whole AST; `quote!(#node)` just works |
| `Generics::split_for_impl()` | a method returning declaration, type arguments and where clause |
| `parse_quote!` | a `parse_quote!`-style macro for constructing typed nodes from source text |
| `Spanned` | a blanket way to get a node's span, plus ranged spans |
| `Attribute::parse_nested_meta` | entries that the derive reads one at a time, each with its form checked |

What not to copy: `ParseStream` mutation, `Punctuated`'s generic separator
machinery, `custom_keyword!`/`custom_punctuation!`, `Lookahead`, visitors and
`extra-traits`. They solve syn's full-grammar problem and add callback and type
complexity without helping a derive. Whether to have a `Parse` trait is
[still open](#open-questions).

## What exists

| area | today |
|---|---|
| entry points | `derive_input_with_helpers` accepts attributes of other macros in any form. `derive_input` only accepts meta lists. `parse_stream` runs any `FnOnce(&mut Input) -> Result<T>` on a whole stream, and most node types also have their own `parse_*` function. |
| attributes | `Attribute` keeps its original `tokens`. `MetaItem` has a `path: AttrPath` and a `kind`: `Flag`, `Value` or `List`. |
| names | `AttrPath::ident()` and `is()` only match an unqualified name, so `foo::skip` is not `skip`. Both attribute APIs use it. |
| emission | `ToTokens` for `Type`, `Expr`, `PathType`, `WherePredicate`, `Attribute`, `MetaItem` and `AttrPath`. The rest have `emit::*_tokens` functions or nothing. |
| generics | `emit::generics_for_impl`. `Generics` and `GenericsExt` are separate, and each one loses something the other keeps. |
| errors | `SpanError` has one message, as a static `expected` or an owned `message`. `error` renders it, also over a range. `derive_input_diagnostic` collects parse errors, but each derive has to collect the errors in its own options. |

## What the ports show

Each workaround is first a question about the library. **Gap** means that it
cannot do what the port needs, **API** that it can but the port still needs its
own code, and **port** that the port has to change. The causes are what we
think today; some still have to be checked.

| finding | cause | state |
|---|---|---|
| All four ports rebuilt attribute tokens from parsed parts. Both deser ports rejected valid code because of it. | gap | fixed |
| `foo::skip` was read as `skip`, and deser left the field out. | gap | fixed |
| The form of an attribute is lost: `#[from]` and `#[from()]` look the same. `thiserror` accepts the first and ignores the second. | gap | open |
| A helper attribute has to be a list of entries, or the whole input is rejected. This affects 1,119 of 1,261 types that use `thiserror` and 1,424 in total. No port shows it, because their attributes are lists. See the [roadmap](./ROADMAP.md). | gap | open |
| Every port has its own helpers to read entries. `args-b` has 15 for finding and reading them, such as `has_value`, `value_span` and `str_list`. | API | open |
| `deser-b` has two sets of these helpers. `open_enum.rs` has its own for values, flags, duplicates, names and styles. | API, port | open |
| An option that a port gets wrong can look like a missing one. `args-a` and `args-b` read `long("x")` as `long`. The [checklist](./CHECKLIST.md) counts the forms that syn rejects and a port accepts. | API, port | open |
| `deser-b` checks all attributes once, then reads them again when it generates code. `field_attrs` alone has 10 calls. Some calls replace an error with the default. | port, maybe API | open |
| `args-b` splits lists with `split_commas`, and then parses each part. | API | open |
| `deser-b` scans tokens for paths and generic arguments. | not checked | open |
| `open_enum.rs` finds the parts of a trait or `impl` by scanning tokens and copies the rest. `item` can parse them, but whether it can write everything back has not been checked. | not checked | open |
| None of the ports need the typed values in `meta.rs`. `args-a`, `args-b` and `deser-b` build without it. | not checked | open |
| `contains_ident` and `variant_name_tokens` are written twice in `deser-b`. | port | open |

Their test suites did not find the first two. Comparing the ports with syn on
the same input did. The next two came from reading `thiserror` and from running
winnow-syn on the input of other derives.

## Proposed surface

### 1. Parsing: one entry point, ordinary combinators

`parse_stream` already runs any winnow parser in a closure:

```rust
parse_stream(tokens, |input| (ident, ty::ty).parse_next(input))
```

Taking the parser itself, as in `parse_all(tokens, (ident, ty::ty))`, would save
the closure. The bound has to be `impl for<'a> Parser<Input<'a>, O,
SpanError>`. `ty::ty`, `expr::expr` and `(ident, ty::ty)` then compile, but
`keyword("x")` does not: it returns a parser for one lifetime only. `punct` is
declared in the same way. Either these factories change first, or the closure
stays.

Combinator factories should cover the shapes that every grammar needs:

```rust
pub fn delimited<D, O>(open: char, close: char, inner: impl Parser<...>) -> impl Parser<...>;
pub fn comma_separated<O>(inner: impl Parser<...>) -> impl Parser<..., Vec<Spanned<O>>, SpanError>;
```

`comma_separated` would replace `split_commas` in `args-b`. `group_with`,
`angle_args` and `split_commas` stay available for low-level work.

A `parse_quote!`-style macro would build a typed node from source tokens.

### 2. Attributes: read each entry once, in the form it must have

**Done:**

```rust
pub struct Attribute {
    pub path: SharedStr,
    pub meta: Vec<MetaItem>,
    pub tokens: TokenStream, // all of `#[...]`, as written
    pub span: Span,
}

pub struct MetaItem {
    pub path: AttrPath,
    pub kind: MetaKind,
    pub span: Span,
}

pub enum MetaKind {
    Flag,               // skip
    Value(TokenStream), // rename = "x"
    List(Group),        // rename(serialize = "x")
}
```

**Proposed first:** give `Attribute` the same shape as an entry, and parse its
arguments only when the derive asks for them. This comes from what
[`thiserror` needs](./ROADMAP.md#what-thiserror-needs):

```rust
pub struct Attribute {
    pub path: AttrPath,      // was text
    pub kind: MetaKind,      // Flag, Value or List; replaces `meta`
    pub tokens: TokenStream,
    pub span: Span,
    // private: the result of `entries`
}

impl Attribute {
    /// The arguments as a list of entries, parsed the first time.
    pub fn entries(&self) -> Result<&[MetaItem]>;
    /// All arguments, with the derive's own grammar.
    pub fn parse_args<T>(&self, parser: impl FnOnce(&mut Input<'_>) -> Result<T>)
        -> Result<T>;
}
```

- **Form:** `#[source]`, `#[source()]` and `#[source = 1]` are different, so a
  derive can accept one and reject or ignore the others. `List` keeps its
  delimiter, because an attribute can also use `[…]` and `{…}`.
- **Both methods need a list.** For `#[error]` and `#[error = "x"]`, they return
  an error at the path. Both also have to read all of the arguments.
- **`entries` keeps its result**, so a derive can read an attribute many times,
  as `deser-b` does, and borrow the entries, as `args-a` and `args-b` do. It
  needs a `OnceCell`, whose cost has to be measured. `parse_args` does not keep
  anything.
- **`parse_args` takes a function or closure**, like `parse_stream`. Any winnow
  parser works in a closure, without the lifetime problem in
  [section 1](#1-parsing-one-entry-point-ordinary-combinators).
- **Errors at the end of the arguments point to the closing delimiter.** A
  `SpanError` at the end of its input has no token to point to and uses
  `call_site`. It needs a private flag, so that these methods can replace the
  span and `group_with` can do the same.
- **`derive_input` accepts any attribute with a valid path and form**, also with
  a leading `::`. `derive_input_with_helpers` and the special case for other
  macros' attributes can go.

**What changes for a derive:** a mistake in an attribute is only found when the
derive reads it, as with syn. Code that does not handle the error of `entries`
can still hide it, so each use in the four ports has to be checked. Today they
read `meta` in 1 place in each deser port and in 17 in each args port, by text
search. A derive also has to check the form: today `#[deser]` and
`#[deser = "x"]` both give it a list of entries. What syn's derives do for each
form has to be checked first.

**Proposed for entries:** one method for each form that an option can have. Each one is an
error for every other form, points at the entry, and must use all of its input.
The caller gives the parser for the value, so the library does not decide which
values exist:

```rust
impl MetaItem {
    pub fn expect_flag(&self) -> Result<()>;                        // skip
    pub fn parse_value<T>(&self, parser: Parser<T>) -> Result<T>;   // rename = "x"
    pub fn parse_list<T>(&self, parser: Parser<T>) -> Result<T>;    // bound(T: Clone)
    pub fn parse_optional<T>(&self, parser: Parser<T>) -> Result<Option<T>>; // long, long = "x"
}
```

`Parser<T>` stands for a winnow parser. Its exact type is an
[open question](#open-questions), with the same limit on lifetimes as in
[section 1](#1-parsing-one-entry-point-ordinary-combinators). The methods are
generic, so the derive compiles a copy for each use, and their size and build
time have to be measured.

A derive still matches on the name, so it decides what an unknown option means.
A helper has to go through the entries of all its attributes, reject qualified
names and repeated options, and collect the errors.

**Not proposed any more:** lookups by name such as `attrs.string("arg",
"rename")`. They return `None` for a missing option and for `rename("x")`, which
hides the mistake. They also search all entries again for every option, and
cannot report unknown ones.

Next:

- Use one set of types for `attrs` and `meta`. First find out why the ports do
  not need the typed values in `meta`.
- The ports accept both `deser` and `a::deser` as their attribute. With an
  `AttrPath`, matching has to say which one it means.

### 3. Derive input: accessors for the shapes derives actually use

```rust
impl DeriveInput {
    fn fields(&self) -> Option<&Fields>;
    fn named_fields(&self) -> Option<&[Field]>;
    fn variant(&self, name: &str) -> Option<&Variant>;
}

impl Generics {
    fn split_for_impl(&self) -> (TokenStream, TokenStream, TokenStream);
    fn with_lifetime(&self, lifetime: &str) -> Self;
}
```

The `Generics` and `GenericsExt` split disappears. Defaults and lifetime bounds
live in one AST, so `emit::generics_for_impl` no longer has to rebuild
apostrophes. This AST can also keep attributes on generic parameters. They
cause the only 7 rejections of derive input that `syn-compare` finds.

### 4. Emission: one trait, tokens preserved

Implement `quote::ToTokens` for every AST node, as the attribute types do, so
that `quote!(#node)` works everywhere. A separate `Emit` trait would give every
node two ways to be emitted, so it needs a use that `ToTokens` does not cover,
such as giving a node another span.

- A node that keeps its original tokens emits them, with their spans.
- A node that does not keep them must not lose anything when it is emitted.
- `emit::*_tokens` functions stay only until the ports stop using them.

### 5. Diagnostics: structured, combinable, ranged

```rust
impl SpanError {
    fn new(span: Span, message: impl Into<SharedStr>) -> Self;
    fn at(node: &impl Spanned, message: impl Into<SharedStr>) -> Self;
    fn with_label(mut self, span: Span, label: impl Into<SharedStr>) -> Self;
}

pub struct Diagnostics { /* Vec<SpanError> */ }
impl Diagnostics {
    fn error(&mut self, error: SpanError) -> &mut Self;
    fn into_result<T>(self, value: T) -> Result<T, Self>;
}
```

One message replaces the static `expected` and the optional owned `message`.
Ranged emission stays automatic for whole meta items. `Spanned` covers all
nodes, including the full span of a `MetaItem` and the spans of literal tokens.

`deser-derive` and `deser-b` already have a `Diagnostics` that reports all
attribute errors together. Move it to the library only if the args ports can
use it too.

## Example

In `args-b`, an option that can have a value takes three helpers. This is how
its `Occurrence` derive reads `long`:

```rust
"long" => {
    if common::has_value(item) {
        longs.push(
            common::str_value(item)
                .ok_or_else(|| meta_error(item, "expected a string literal"))?,
        );
    } else {
        longs.push(common::Case::Kebab.apply(unraw(&ident.to_string())));
    }
}
```

This rejects `long("x")`, but only because `has_value` is also true for a list.
The `Args` derive uses `eq_value` instead, which is `None` for a list, and so it
reads `long("x")` as `long`.

Proposed, with the forms checked in one place (`string` is a parser):

```rust
"long" => longs.push(match item.parse_optional(string)? {
    Some(name) => name,
    None => common::Case::Kebab.apply(unraw(&ident.to_string())),
}),
```

## Open questions

1. **Is there a `Parse` trait?** The branch `api/parse-emit` has one, with
   `T::parse` and `T::parse_tokens` in place of the `parse_*` functions. It has
   not been built or tested, and starts before the parser fixes. Its
   `DeriveInput::parse` copies the input but never advances it, so nothing can
   be parsed after it. It also cannot take the helper attribute names. The other
   choice is plain parsers with `parse_stream` or `parse_all`. Try both on the
   same code before choosing.
2. **What type do the entry methods take:** a function pointer, a closure or a
   `Parser`? A function pointer avoids a copy for each parser, but cannot
   capture anything. Measure each one in a derive.
3. **Where is the attribute loop:** in the derive, as now, or in the library?
   The library could then always find duplicates and report all errors.
4. **Can `item` replace the scanning in `open_enum.rs`** without losing any
   tokens? If not, what it cannot write back goes on the checklist.

## Steps

Each step is tested on **both** deser and args, so that it does not only fit
one of them. **A derive's features never change to make a step work.**

1. **Attribute types** (done): the form, the tokens and the whole name.
2. **Parse arguments on request**, so that helper attributes can have any
   grammar. This is step 1 of the [roadmap](./ROADMAP.md), which also says
   which derives to port next. Agree on the types first.
3. **Sort the open findings** into gap, API and port, starting with how often
   `deser-b` reads its attributes. Agree on the API before changing the ports.
4. **Entry methods:** use them in one derive of `args-b` and in the attribute
   parser of `deser-b`. Continue only if the code gets shorter, the checks
   below pass, and the derive is not bigger or slower.
5. **One attribute pass in `deser-b`**, with a typed result for code generation.
6. **One attribute API, then generics, emission and diagnostics.** Delete each
   old function when nothing uses it any more.

Every step needs:

- a test that fails without it, with syn's result as the expected one when
  there is one
- the full test suites of all four ports
- the same accepted and rejected forms as syn, or fewer differences than before
- no new differences in `just compare`
- `just bench-quick` before and after, then `just bench`. A run that is too
  noisy does not count. No step can make a derive bigger or slower, as
  [CONTRIBUTING.md](../CONTRIBUTING.md) says.
