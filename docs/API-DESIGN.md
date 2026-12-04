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

**Proposed:** an attribute's arguments are read by the derive's own winnow
parser, written with ordinary combinators as in
[section 1](#1-parsing-one-entry-point-ordinary-combinators). The library keeps
the tokens and supplies small parsers. It has no entry type, no callback and no
list of entries split in advance.

```rust
pub struct Attribute {
    pub path: AttrPath,
    pub span: Span,
    // private: all of `#[...]` as written, and the arguments as tokens it owns
}

impl Attribute {
    /// `#[path]`, `#[path = ...]` or `#[path(...)]`.
    pub fn kind(&self) -> MetaKind;
    /// The tokens inside `(...)`, all read by `parser`. An error for the other forms.
    pub fn parse_args<'a, T>(&'a self, parser: impl Parser<Input<'a>, T, SpanError>) -> Result<T>;
}

// Small parsers for the pieces every attribute grammar has:
pub fn key(input: &mut Input<'_>) -> Result<Key>;      // an option's name
pub fn eq<'a, T>(value: impl Parser<Input<'a>, T, SpanError>) -> impl Parser<Input<'a>, T, SpanError>;
pub fn parens<'a, T>(inner: impl Parser<Input<'a>, T, SpanError>) -> impl Parser<Input<'a>, T, SpanError>;
// Values use the typed parsers that exist: lit_str, ty, path, expr.
```

A derive writes the grammar of its options and gets them typed, in one pass:

```rust
enum Opt { Name(LitStr), Validate(TokenStream), Group(Vec<GroupOpt>), Skip }

fn option(input: &mut Input<'_>) -> Result<Opt> {
    dispatch! { key;
        "name"     => cut_err(eq(lit_str)).map(Opt::Name),
        "validate" => cut_err(eq(expr.take())).map(|t| Opt::Validate(tokens(t))),
        "group"    => cut_err(parens(separated(0.., group_opt, ','))).map(Opt::Group),
        "skip"     => empty.value(Opt::Skip),
        _          => fail.context("unknown option"),
    }
    .parse_next(input)
}

let opts: Vec<Opt> = attr.parse_args(terminated(separated(0.., option, ','), opt(',')))?;
```

- **Each value ends where its own grammar ends.** `expr` stops at the comma
  after `a < b`. A scan of tokens cannot: only the grammar tells a comparison
  from generic arguments. The scan in `attrs.rs` goes away.
- **`Attribute` owns its argument tokens**, so `parse_args` lends them for the
  whole parse, and a parser can return slices of them (`expr.take()`).
- **One pass gives typed options.** A derive that reads an attribute in many
  places today parses it once into its own types. There is nothing to cache.
- **Errors** come from `cut_err` after the key and from `.context`. Errors at
  the end of the arguments point to the closing delimiter, as `parse_inside`
  already does. A port that must match syn's wording maps them, as
  `thiserror-b` already does.
- **`derive_input` keeps every attribute whole.** `meta`, `MetaItem`, the
  helper list of `derive_input_with_helpers` and the special case for other
  macros' attributes go away. `doc_text` reads the `= "..."` form.
- **Forms:** a derive that accepts `#[x]` or `#[x = ...]` reads `kind()`.

**Checked against facet** ([its needs](./ROADMAP.md#what-facet-needs)): its
derive cannot know the grammar of every option, because other crates declare
them and they are checked in a later macro stage. So this design also needs:

- **`opaque`**: the tokens of a value up to the next comma, for a derive that
  forwards a value it does not know. It is a heuristic, so it is named and
  documented, never the default. It should backtrack on a `<` without a `>`,
  as unsynn does, which our scan does not.
- **`key` returns an `AttrPath`**, so that `xml::ns` and `ns::key` dispatch on
  both parts. A key that is a keyword, like facet's `where`, needs its own arm.
- **`parse_args` works for any token input**, not only for attributes: facet
  has about ten small proc macros whose input is generated tokens.

facet's grammar written this way is short:

```rust
dispatch! { peek(key);
    k if k.is("where") => preceded(key, rest).map(Entry::bounds),
    _ => (key, opt(alt((parens(rest), eq(opaque))))).map(Entry::new),
}
```

To decide before any code:

- **One public input type.** Public parsers take `&[TokenTree]` and internal
  ones a `TokenSlice`, with helpers that only convert. Choose one. This also
  decides whether `keyword("x")` can be used as a parser for any lifetime.
- **How `key` is matched in `dispatch!`** without allocating for each option.
  Comparing an `Ident` with text can allocate in a proc macro. Prototype it.
- **Build time.** Each derive compiles its grammar from generic combinators.
  Measure it on `thiserror-b`, then on one derive of `args-b`, before the rest.

**Not proposed any more:**

- Lookups by name such as `attrs.string("arg", "rename")`. They return `None`
  for a missing option and for `rename("x")`, which hides the mistake. They
  also search all entries again for every option, and cannot report unknown
  ones.
- Methods on entries (`expect_flag`, `parse_value`, ...) and a cached
  `entries()`. They keep a library-owned list of entries split in advance.
- A callback over entries, like syn's `parse_nested_meta`. It was tried (not
  committed): it parsed every attribute twice, and needed extra methods because
  its parser could not borrow the tokens.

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

Proposed, as one arm of the derive's grammar. `long("x")` is an error at the
`(`, because neither `= ...` nor the next `,` follows:

```rust
"long" => opt(eq(lit_str)).map(Opt::Long),
```

## Open questions

1. **Is there a `Parse` trait?** The branch `api/parse-emit` has one, with
   `T::parse` and `T::parse_tokens` in place of the `parse_*` functions. It has
   not been built or tested, and starts before the parser fixes. Its
   `DeriveInput::parse` copies the input but never advances it, so nothing can
   be parsed after it. It also cannot take the helper attribute names. The other
   choice is plain parsers with `parse_stream` or `parse_all`. Try both on the
   same code before choosing.
2. **Who finds repeated options?** With typed options, the derive can, when it
   collects them. A library combinator for it needs a second caller first.
3. **Can `item` replace the scanning in `open_enum.rs`** without losing any
   tokens? If not, what it cannot write back goes on the checklist.
4. **Review the helpers args-b asked for** once `miette-b` and `deser-b` use
   grammars: `value_or`, `item_or`, `parens_list`, `SpanError::ranged`, the
   `attr-values` recogniser, and `list` keeping an element's own error. Keep
   what a second derive uses; move the rest into args-b.
5. **Fewer generic copies.** args-b's grammars add about 20 KB of copies of
   these helpers. A non-generic core helped only for `list`'s loop: around
   `parse_args`, `parse_inside` and `value_or` it made the dylib bigger.

## What miette-b needed

miette-derive 7.6.0 was ported with grammars from the start, in 1,990 lines
against its 2,068. miette's tests, doc tests and examples pass, and the
expansions match the released derive's. Of the 29 errors in 25 wrong derives,
one message differs. What it needed, with what thiserror-b also needed:

- **syn's token types** (both): an identifier that is not a keyword, a string
  literal that keeps its token, an integer literal and a tuple index, and a
  member compared by name or position. Each port has its own copy (about 220
  lines here), so these belong in the library.
- **`parse_args` reads only `(...)`.** syn reads a list in any delimiter, so
  `#[diagnostic[...]]` falls back to `kind()` and loses the error location.
- **Errors at the end.** syn says "unexpected end of input, expected
  parentheses" at the closing delimiter. A derive cannot make an error that
  points there with its own words, because `or_at` is private.
- **Leftovers in `parens`** say "expected `)`", and syn says "unexpected
  token, expected `)`". The port checks the end itself.
- **Not used:** `value_or`, `item_or`, `parens_list`, `opaque` and the
  `attr-values` recogniser. miette's values are not `key = value` options, and
  its messages are syn's, not the derive's. `list`, `eq`, `parens`, `kind()`
  and `parse_args` were enough.

## Steps

Each step is tested on **both** deser and args, and on miette once it is
ported, so that it does not only fit one of them. **A derive's features never
change to make a step work.**

1. **Attribute types** (done): the form, the tokens and the whole name.
2. **Attribute grammars** ([section 2](#2-attributes-read-each-entry-once-in-the-form-it-must-have)),
   so that helper attributes can have any grammar. This is step 1 of the
   [roadmap](./ROADMAP.md). Agree on the types and the input type first, then
   prototype `key` and measure the build time on `thiserror-b`.
3. **Sort the open findings** into gap, API and port, starting with how often
   `deser-b` reads its attributes. Agree on the API before changing the ports.
4. **Grammars in the ports** (args-b done): one derive of `args-b`, with
   winnow-args' tests for a `<` in a closure, then the attribute parser of
   `deser-b`. Continue only if the code gets shorter, the checks below pass,
   and the derive is not bigger or slower.
5. **The rest of `args-b` and `deser-b`**, each with one typed pass.
6. **Port miette-derive** (7.6.0) as `miette-b`, with grammars from the start,
   as a smoke test on a derive the API was not designed around. Bench it against
   the released derive, and its syn 3 update when there is one; run miette's
   own tests against both. Note here what it needs from the library.
7. **The first release** has what the ports use. The open questions above stay
   open in it. Rename the crate (`wsyn`?) before publishing, not after.
8. **One attribute API, then generics, emission and diagnostics.** Delete each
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
