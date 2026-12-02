# How the parsers use winnow

winnow-syn uses winnow 1.x, which it pins in `Cargo.toml`. `src/attrs.rs` follows these rules, and the other parsers are
being converted one at a time. Follow them in new code.

Proc macros and their dependencies are built **without optimization** by default, even with `--release`. There, every
combinator is a real call, compiled again for each set of types. So the choices below are about `dev` builds first.
`just bench` measures them.

## Input and errors

- Parse `Tokens<'t> = TokenSlice<'t, TokenTree>` from `src/tokens.rs`. It borrows tokens instead of cloning each one it
  looks at. Parsers that still take `Input<'a> = &'a [TokenTree]` call new ones through `tokens::borrowed`.
- Return `winnow::Result<T>` (`crate::Result`), with `SpanError` as the error. There is no `ErrMode`.
- `SpanError` can commit by itself, because it implements `ModalError`, so `cut_err` works without `ErrMode`. Commit
  after the token that decides the rule. Otherwise `opt`, `alt` and loops treat a real mistake as "no match".
- `tokens::parse_inside` and `tokens::inside` parse the contents of a group to its end. An error at the end of the
  contents points to the closing delimiter.

## Choosing what comes next

- Use `dispatch!` on `tokens::next`. It returns the kind of the next token, including `Next::End`, and never fails.
  `peek(any)` fails at the end of the input, so its `_` arm would never run there.
- Every `dispatch!` arm needs a comma after it, even one that ends in `}`. Arms take ownership of the variables they
  use, so borrow them before the macro.
- Use `alt` only when the next token does not decide. It tries its branches in order and makes an error for each one
  that fails.

## Optional tokens and lists

- Take an optional token with `tokens::eat` or `tokens::eat_path_sep`, not `opt(P(..))`. `opt` makes an error and
  then throws it away, and most optional tokens are missing.
- Write lists as plain loops. `repeat`, `separated` and `repeat_till` compile a loop for every kind of range they
  could get, and unoptimized code keeps all of them.
- Compute spans with `peek_finish` and `consumed_span` (in `src/attrs.rs`) instead of `.with_taken()`, and build
  text with a loop instead of `.join()`. Both adapters cost more code than they save.

## Changing a parser

1. Save what the current parser does on real inputs: each result or error, with its position. The tests miss cases.
2. Write down the grammar of the rule, and where it commits.
3. Convert the rule, compare the saved results, and run `just bench`. Explain every difference, or undo it.

These rules follow from measurements of the attribute parser, recorded in the messages of the commits that changed it.
Measure again before using one somewhere it was not measured.
