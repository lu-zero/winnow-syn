# Errors

The tests named here are in `checks/tests/`. Read them for complete code.

## What happens to an error

| parser | on an error that can backtrack |
|---|---|
| `opt(p)` | resets the input and returns `None` |
| `repeat(n.., p)` | resets to before the failed element, and ends. Below the minimum, it returns an error. |
| `separated(n.., p, sep)` | the same, and the separator before that element is not consumed |
| `alt((a, b))` | resets and tries the next one. After the last one, it returns one error, made with `ParserError::or`. |
| `repeat_till(n.., p, end)` | tries `end` first. If that does not match, **it returns the error of `p`**. |
| `not(p)` | succeeds |
| a tuple, `seq!`, `preceded`, ... | returns it. **The input stays where it failed.** |

A committed error goes through all of them.

So an error at the end of a list can be about the wrong token: `separated(0.., num, ',')` on `1,2,x` points to the comma before `x` (`separated_hides_an_error_in_an_element`).

A failed parser does not put its input back (`a_failed_parser_does_not_restore_its_input`). This is how `parse` knows where the error is. If you go back by hand, use `input.checkpoint()` and `input.reset(&start)`. `opt` and `alt` already do.

## Which error `alt` keeps

The error type decides, with `ParserError::or`. Its default keeps the **last** one, even if another branch got further (`by_default_alt_keeps_the_last_error`). Better ways:

1. `dispatch!` on the next token runs only one branch, and keeps its error.
2. Commit in a branch when it cannot be another one.
3. Implement `or` to keep the error that got further. The error then has to know its position, for example from `input.eof_offset()`. A smaller number is further.

## Your own error type

Implement `ParserError<I>`. It needs `type Inner`, `from_input` and `into_inner`. These are optional:

- `AddContext<I, C>` for `.context(..)`
- `FromExternalError<I, E>` for `.try_map(..)`
- `is_backtrack` and `ModalError`, to commit without `ErrMode`:

```rust
impl<I: Stream> ParserError<I> for Error {
    // ...
    fn is_backtrack(&self) -> bool {
        !self.cut
    }
}

impl ModalError for Error {
    fn cut(self) -> Self {
        Self { cut: true, ..self }
    }
    fn backtrack(self) -> Self {
        Self { cut: false, ..self }
    }
}
```

`cut_err`, `opt` and `alt` then work with a plain `Result` (`an_error_type_can_commit_by_itself`). Callers do not see `ErrMode`, and have no `Incomplete` to handle. This fits an error type that is in a public API. `ErrMode` is the usual choice otherwise.

`add_context` runs on every error that passes through `.context(..)`, also one from deep inside. To keep the inner message, only change the error if nothing was consumed: compare `eof_offset()` of `input` with that of a copy that is reset to `start` (`Error` in `tokens.rs`).

## Where an error points

- `from_input` gets the input at the place where the error is made. `verify`, `verify_map` and `one_of` go back to the token they rejected first. A parser of your own that takes a token and then makes an error points **after** it. Test the position for every parser that makes its own errors.
- `ParseError::offset()` from `parse` is an offset into the input. For `TokenSlice`, it is the index of the token.
- **At the end of the input there is no token to point to.** Do not use a span that means something else. Keep it empty, and let the code that knows what comes next fill it in, such as a closing delimiter.
- For debugging, turn on the `debug` feature and put `trace("name", parser)` around a rule.
