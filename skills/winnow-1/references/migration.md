# Old names and versions

From the `CHANGELOG.md` in winnow's repository. It is not in the published crate. Check a name that is not here in the source of your version.

| old | in 1.0 | since |
|---|---|---|
| `PResult<O, E>` | `winnow::Result<O, E>`, or `ModalResult<O, E>` if the grammar commits or its input is partial. **Not always `ModalResult`.** | deprecated in 0.6.25 |
| `IResult<I, O>` | a function that takes `&mut I` and returns a result | deprecated in 0.6.25 |
| `impl Parser<I, O, E>` with `ErrMode` implied | `impl Parser<I, O, E>`, or `impl ModalParser<I, O, E>` for modal errors | 0.7 |
| `ParserError::from_error_kind`, `ErrorKind` | `ParserError::from_input` | deprecated in 0.6.26 |
| `append(input, start, kind)`, `from_external_error(input, kind, e)` | no `kind` | 0.7 |
| `peek_token` and the other `Stream::peek_*` methods, which returned the stream too | they return only the value | 0.7 |
| `Located` | `LocatingSlice` | deprecated in 0.6.23 |
| `unpeek` | a parser over `&mut I` | deprecated in 0.6.23 |
| `combinator::rest`, `combinator::rest_len` | `token::rest`, `token::rest_len` | deprecated in 0.6.23 |
| `escaped_transform` | `escaped` | deprecated in 0.7 |
| `permutation` | `unordered_seq!` | deprecated in 0.7.15 |
| `Stream::raw` | `Stream::trace` | deprecated in 0.7.10, replaced in 1.0 |
| a loop of your own for operators | `expression()` | added in 0.7.14 |

Version 1.0 removed everything that was deprecated. Also new:

- **Features:** `parser`, `ascii` and `binary`. The last two are on by default, and turn on `parser`. With `default-features = false`, add what you need. Without `parser`, there are no parsers.
- **At most 10** parsers in a tuple or in `alt`. Use nested tuples.
- `Parser::parse_iter`.

## Upgrade

Go one step at a time, and make the tests pass after each one: the latest 0.6, then 0.7, then 1.0. Fix every deprecation before the next step. Follow the migration guides in the changelog.

The 0.7 guide has a step that is easy to miss: **if nothing uses `cut_err` or `Partial`, remove `ErrMode`**. Then read [Errors](../SKILL.md#errors), because the answer can change when you replace hand-written code with combinators.

An upgrade that compiles is not modern code yet. Do the steps in `SKILL.md` too.
