# Parsing tokens

All of this is in `checks/tests/tokens.rs`, which parses `proc_macro2` tokens.

## Use `TokenSlice`

```rust
type Tokens<'t> = winnow::stream::TokenSlice<'t, TokenTree>;
```

With `&[T]` as the input, `any` **clones** each token, also one that does not match. `TokenSlice` gives `&'t T` (`token_slice_does_not_clone_tokens`). Outputs can borrow from the tokens, and not from the cursor. It also:

- hides its position, so nothing can move it by hand
- derefs to `&[T]`, for `is_empty()`, `len()` and `first()`. What you get this way borrows from the cursor. For a `&'t [T]`, use a parser such as `rest` or `take_till`, or `input.peek_finish()` to leave the input where it is.
- is only `Copy` if `T` is. `.clone()` copies two slice references, and no tokens.
- has `previous_tokens()`, for errors

`.take()` gives the tokens that a rule consumed as `&'t [T]`. Use it instead of collecting them while parsing.

## Match tokens

**Your own token type:** implement `PartialEq<Kind>` for it, and `Eq`. Then `literal(Kind::Comma)` works, and returns a slice with the one token. To use `Kind` itself as a parser, implement `Parser` for it. For `one_of(Kind::Comma)`, implement `ContainsToken<&Token>` for `Kind`. winnow's `examples/arithmetic/parser_lexer.rs` has all of them.

**Tokens from another crate**, such as `TokenTree`: you cannot implement `PartialEq<char>` for them. Use `any.verify_map`, with the type of the token written out, or the compiler can choose the owned type:

```rust
any.verify_map(|token: &'t TokenTree| match token {
    TokenTree::Ident(ident) => Some(ident),
    _ => None,
})
```

A closure is also a set of tokens: `one_of(|t: &TokenTree| ..)`, `take_till(0.., |t: &TokenTree| ..)`.

For something as common as punctuation, make a small `struct P(char)` and implement `Parser` for it. Then `preceded(P('='), value)` reads like the grammar.

`proc_macro2` details to check in any grammar:

- `->`, `::` and `>>` are several `Punct`s. Only `Spacing::Joint` says that the next one follows directly. Split tokens such as `>>` must still close two lists of generic arguments.
- A lifetime is a joint `'` and an identifier.
- A group is **one** token. Its contents are another stream, and have to be collected to borrow from them.
- A `Delimiter::None` group comes from a macro variable. The grammar has to say where it looks inside.

## `dispatch!`

`dispatch! { peek(any); TokenTree::Ident(_) => .. }` does not compile: the first pattern makes the compiler guess `TokenTree`, not `&TokenTree`. Use a function that has the type:

```rust
fn next<'t>(input: &mut Tokens<'t>) -> Result<&'t TokenTree> {
    peek(any).parse_next(input)
}

dispatch! { next;
    TokenTree::Literal(_) => literal.map(..),
    TokenTree::Group(_) => group(Delimiter::Parenthesis, rule),
    _ => fail.context("number"),
}
```

At the end of the input, `next` fails, and no arm runs. If the rule can be empty, use `opt` or `alt`.

## Nested input, and "not general enough"

The tokens of a group are in a local `Vec`, so the parser for them has to work for **every** lifetime.

- **A function or a closure does:** take `impl FnMut(&mut Tokens<'_>) -> Result<T>`.
- **An adapter does not:** `.map(..)`, `.value(..)` and the others have the input type in their own type, and so one lifetime. Neither does a parser from `fn f<'t>() -> impl Parser<Tokens<'t>, ..>`, or `by_ref()`. A `for<'t> Parser<Tokens<'t>, ..>` bound rejects all of them.

So take a closure, and callers write `|input| preceded(a, b).map(..).parse_next(input)`. The compile-fail tests are in `checks/src/lib.rs`.

`group` and `parse_all` in `tokens.rs` show the complete pattern:

1. Match the group with `any.verify_map`.
2. Run `parse` on its contents, so nothing can be left.
3. Give an error at the end of the contents the span of the closing delimiter.
4. **Commit the error** if the delimiter decides what the group is. Otherwise `opt` or `alt` hides every error inside it. Do not commit it if another rule can also start with this group, such as `(T)` and `(A, B)`.

## Do not scan first

`split_commas(tokens)`, and then parsing each part, reads the tokens twice, and copies them. It also has to know where a nested `<..>` ends, and a scanner cannot always tell: `<` can be an operator. Let the grammar find the end. `separated(0.., rule, P(','))` stops where `rule` stops.

If a part has to be kept as tokens, take the tokens that a real rule consumed, with `.take()`. If there is no such rule, scan in one place and test it on real code.
