# syn facade draft

Status: **stage 1 is done** (`compat/`, the `winnow-syn-compat` crate). The
later stages are a draft. Scope agreed on 2026-11-30:

- It is a **migration aid**, not a drop-in replacement. Stage 2 is the first
  finish line; what it gains decides whether to go further.
- It covers **syn 3 only**.
- `winnow-args-derive` is to be ported to syn 3, then to the facade, then to
  the new native API if that API turns out well. That compares all three.
- The native API may break as often as needed.

The question: can unmodified syn client code build against winnow-syn? **Yes
for the parsing kernel. Not on top of the current AST**: the facade needs a
lossless core first.

This does not replace [API-DESIGN.md](./API-DESIGN.md). That document rightly
keeps `ParseStream` and `Punctuated` out of the native API. The facade would
be a separate, opt-in crate that a derive selects by renaming the dependency:

```toml
syn = { package = "winnow-syn-compat", version = "…" }
```

Its types are not interchangeable with real syn's, so a derive that also uses
a syn-based helper such as `darling` cannot switch.

## What clients use

The latest version of each proc-macro crate with a direct syn dependency in
the local cargo registry: 158 crates, matched by text search, so these are
estimates.

| API | crates | | API | crates |
|---|---:|---|---|---:|
| `parse_macro_input!` | 67% | | `ItemFn`/`ItemImpl`/`ItemTrait` | 35% |
| `Token![]` | 62% | | `parse_args[_with]` | 34% |
| `Punctuated` | 58% | | `parenthesized!` and friends | 32% |
| `DeriveInput`, `impl Parse` | 54% | | `parse_nested_meta` | 20% |
| `parse_quote!` | 52% | | visitors and folders | 17% |
| `peek` | 43% | | `custom_keyword!` | 14% |
| `split_for_impl` | 37% | | `step`/`Cursor` | 7% |

58% enable `full`; 27% enable `extra-traits`. 91 use syn 2, 58 use syn 3 and
9 use syn 1.

Custom parsing is the core of the API, not an extra. A facade limited to
`DeriveInput` would serve few of these crates.

The two derives already in the harness need different versions:

- `deser-derive` 0.10.2: syn 3 with default features, so no `full`.
- `winnow-args-derive` 0.6.5: syn **2** with `full`. A syn 3 facade cannot
  build it unmodified.

The first target is therefore syn 3.0.6, default features, `deser-derive`.

## Why the current AST cannot back it

syn's AST fields are public, so clients match on them and build them. A
conversion cannot restore what the current parsers discard:

| syn exposes | winnow-syn keeps |
|---|---|
| `Punctuated<T, P>`, separator and delimiter tokens | `Vec<T>` |
| raw `Meta::List` tokens, parsed on demand | eager `MetaItem`s; anything else is dropped or an error |
| `Path` in an attribute | `SharedStr` |
| `Lifetime` with its apostrophe's span | an `Ident` |
| generic defaults, lifetime bounds, parameter attributes | dropped from `Generics`, moved to `where`, or rejected |
| literals with their spelling and span | decoded text, mostly without spans |
| `GenericArgument`, `PathArguments` | `Vec<Type>`; parenthesized arguments are a separate `Type` |
| `Expr::Group`, `Type::Group` | invisible groups are mostly opaque |

The parsers also find boundaries by scanning ahead (`split_commas`,
`find_body_start`, `angle_args`) and then parse each slice. A scanner cannot
reliably tell whether `<` is a shift or opens generic arguments. The worst
cases are patched, but removing the ambiguity takes a grammar-driven parser,
whether or not there is a facade.

## Kernel

`compat/` implements the kernel under `#![forbid(unsafe_code)]`.

**One flat buffer.** Groups become index ranges in a single slice, so a nested
parser borrows its parent's lifetime and nothing is collected again at each
level. `&[Entry]` is already a winnow `Stream`. The number in `Open` is the
distance to its `Close`.

```rust
enum Entry { Tree(TokenTree), Open(Group, usize), Close }
type Input<'a> = &'a [Entry];
```

**A covariant `ParseBuffer`.** syn's `ParseStream<'a> = &'a ParseBuffer<'a>`
only works if `ParseBuffer` is covariant. `Cell<Input<'a>>` would make it
invariant, and syn avoids that with `unsafe`. Putting only an index in the
`Cell` avoids it safely.

**One bridge to winnow.** It commits the position only on success:

```rust
impl<'a> ParseBuffer<'a> {
    fn winnow<O>(&self, p: impl ModalParser<Input<'a>, O, TokenError>) -> Result<O>;
}
```

A `TokenError` at the end of its input has no span, because only the
`ParseBuffer` knows which group it is in. The bridge adds the span and makes
the `Error`, so backtracking does not build one.

**Invisible groups** follow four rules, all taken from syn's behaviour:

- Parsers for identifiers, punctuation, literals, lifetimes and visible groups
  look inside them. `TokenTree` takes the whole group. `parse::<Group>()` does
  not look inside.
- Reading the last token of one also steps past its end, so an input never
  starts with a `Close`.
- `is_empty()` counts an empty one as something.
- The check for leftover tokens does not.

**`Punctuated`** keeps values and punctuation in two `Vec`s, so `Iter<'a, T>`
is a slice iterator. syn's layout needs a boxed iterator to hide `P`.

### Differences from syn

- Error messages can have different text. Their spans are the same.
- `Error` is not `Send` or `Sync`. syn needs `unsafe` for that.
- One-character tokens have `span` but not `spans`; syn has both through an
  `unsafe` cast. In a text search of the latest version of each crate in the local registry,
  22 files read `.span` from one, and none read `.spans`.
- Not there yet: `step`, `Cursor`, `lookahead1` and custom tokens.

### Gate

`compat/tests/same_source.rs` includes one client file twice, once with real
syn 3.0.6 and once with this crate, and compares values and error spans:

- all 101 `Token!` forms, each as itself, as the wrong token, at the end of the
  input, before `=`, in an invisible group and against a raw identifier
- 70 literal inputs, and literals made from values
- a grammar that uses `peek2`, `fork`, all three group macros,
  `parse_terminated`, `parse_separated_nonempty` and `combine`
- 2,000 random sequences of `Punctuated` operations
- 20,000 random sequences of parser calls on random tokens, many of them in
  invisible groups

A single run of the last test with 1,000,000 sequences also matched. Five bugs
put in on purpose were all caught, three of them only by that test.

`compat/compiler-check` runs the same client code inside rustc, on the
compiler's own tokens and spans. It includes `macro_rules!` fragments passed
through up to two macros, and 500 random sequences of parser calls on each
input.

### Cost

[`bench/facade`](../bench/facade/README.md) builds the same macro with each. On
its own, the kernel gains nothing over the same part of syn:

| against syn without its grammar | `dev`, the default for macros | optimized |
|---|---:|---:|
| clean build, wall time | about the same | about the same |
| clean build, CPU time | +30% | +14% |
| expansion above the floor, CPU time | +16% | about the same |
| code in the dylib | +16 KiB | +1 KiB |

Compiling winnow is the extra build cost. Without it, our kernel takes about as
long to compile as syn's. To match default syn on build CPU, our derive grammar
would have to compile in 45% of the time of syn's in `dev`, or 90% optimized.

## Options

| option | verdict |
|---|---|
| Convert the current AST to a syn-shaped one | No: the information is already gone. |
| Extend port A's `args_syn.rs` | No: it covers one derive's needs, and its `ParseStream` is an owned cursor used through `&mut`. |
| Separate syn-shaped grammar next to the current one | Works, but leaves two grammars to fix. Use only as a stepping stone. |
| **Lossless core shared by the facade and the native API** | **Recommended.** The native accessors become views over the core. |

The recommended option changes `Input`, so it touches every parser. Per
`AGENTS.md`, its shape needs agreement before any mechanical work starts.

## Stages and gates

Each stage ends at its gate. If a gate fails, stop and reconsider.

1. **Kernel** (done): buffer, `ParseBuffer`, `Parse`, `Parser`, tokens,
   `Punctuated`, `Error`, `Ident`/`Lit*`/`Lifetime`, and the group and
   `parse_quote!` macros.
   Gate: same-source tests against real syn, including spans. Error text does
   not have to match. Passed.
2. **Derive grammar** (started: `parse_macro_input!`, the check inside rustc
   and the first numbers): the default-feature surface, namely `DeriveInput`,
   generics, types, paths, attributes, `parse_nested_meta`, non-`full` `Expr`,
   `ToTokens`, `Spanned` and `split_for_impl`.
   Gate: `tools/syn-compare`, extended to the facade, finds no differences in
   derive input.
3. **Measure and decide**: build unmodified `deser-derive` 0.10.2 on the facade.
   Gate: 397/397, a dylib below syn's 2,866,256 B, and a clean build (facade
   plus derive) no slower than syn plus derive.
4. **Share the core**: move the native API onto it and delete the scanners.
   Gate: both native ports still pass and keep their size and rebuild wins.
5. **`full`** for `winnow-args-derive`, once it is ported to syn 3. Build the
   same source with syn 3 and the facade, then port it to the native API.
   Gate: 437/437 for each, with size and rebuild numbers for all three.
   Visitors wait for a client that needs them.

Stage 3 is where this is most likely to fail. The current wins come from a
narrow surface without `Punctuated`, typed tokens or a `Parse` impl per node.
The facade brings all of those back, and port A does not predict the cost
because its shim is much smaller. If the size win disappears, drop the facade
and keep the lossless core for the native API.

## Next decision

The kernel gives no reason to expect a faster or smaller facade, and the `dev`
budget for the grammar looks out of reach. Before writing the grammar:

1. **Try the kernel without winnow.** If it compiles in about the same time as
   syn's kernel, that shows what winnow costs. `ParseBuffer` and the tokens
   barely use winnow, so this is a small change. The grammar would then have to
   be written without winnow too, or pay for it again.
2. **Port one grammar slice**, such as types and paths, and compile it against
   the budget. Stop if it takes more than its share.

If neither gives a gain, the facade is still a way to migrate, but not to save
time or space. The lossless buffer is then worth keeping for the native API,
where the gains have to come from a smaller API.
