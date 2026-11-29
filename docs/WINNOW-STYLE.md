# Winnow style review

Sources read: `../../winnow` (examples `ini`, `c_expression`, `http`; the
`_topic` docs `performance`, `error`, `stream`, `why`, `lexing`, `language`,
`partial` and `mod`), `../../portage-cli` (`portage-atom/src/dep_entry.rs`,
`cpn.rs`, `dep.rs`) and `../../brush`
(`brush-parser/src/parser/winnow_str/{helpers,and_or,redirections,types}.rs`).

## What the reference projects do

- Parser functions take `&mut Stream` and return `ModalResult<T>` /
  `ModalResult<T, Error>`; they end in `.parse_next(i)`, composing `repeat`,
  `separated_pair`, `delimited`, `preceded`, `terminated`, `opt`, `peek`,
  `take_while` and `one_of`.
- `dispatch! { peek(any); '|' => any_of, '(' => all_of, _ => fallback }`
  routes on the next token instead of a hand-written `match`.
- `.context(StrContext::Label("dependency atom"))` attaches structured labels
  to errors, and `cut_err` commits after a branch that cannot be abandoned.
- The `c_expression` example uses winnow's `expression()` combinator for Pratt
  parsing instead of a hand-rolled precedence loop.
- `Stream` is `&str` or `&[u8]`; `parse_peek` is used in unit tests.
- The special topics say: prefer `dispatch` when enough `alt` cases have
  unique prefixes; parse a simplified subset first and fall back to the full
  grammar; watch large return types (especially tuples of parsers); wrap long
  combinator chains in a closure to keep `impl Trait` build times low.
- `stream` names `&[MyItem]` / `TokenSlice<MyItem>` as the first level of
  custom-token parsing, and `error` allows a custom `ParserError` (with
  optional `AddContext` / `FromExternalError`) when `ContextError` is not enough.
- `lexing` offers parse-direct-to-AST versus `TokenSlice` plus a separate
  parser; `why` describes winnow as an introspectable toolbox of helpers,
  which explicitly includes hand-written parsers where that fits.
- Brush uses `LocatingSlice<&str>` with `checkpoint`/`reset`/`next_slice` to
  recover raw source slices, `impl ModalParser<...>` as the return type of
  combinator factories, and an explicit `ParseContext` argument passed to
  those factories. It uses `dispatch!` for larger token sets, where the peek
  amortizes over many arms, but keeps `alt()` for two alternatives with the
  note "dispatch! is slower due to peek overhead". So `dispatch!` is often
  the better choice, not a universal replacement for `alt()`; the break-even
  point is the cost of lookahead versus the number of branches.

## What we do

- `Input<'a> = &'a [TokenTree]`, `PResult<T> = winnow::ModalResult<T, SpanError>`.
- Hand-written functions over `&mut Input<'_>` with `any.verify_map`, `peek`,
  `group_with`, `raw_until_comma`, `split_commas` and `angle_args` as the
  shared primitives.
- `match input.first()` dispatch in `ty.rs`, `expr.rs`/`expr_ops.rs`, `pat.rs`,
  `meta.rs` and `derive.rs`.
- A hand-rolled Pratt loop and operator tables in `expr_ops.rs`.
- `SpanError` carries one `span` and one static `expected` string; parsing
  uses `ErrMode::Backtrack` throughout, with no `StrContext` labels or
  `cut_err`.

## Why the difference is mostly justified

We parse `proc_macro2::TokenTree`, not text. Groups are single tokens, literal
spans matter, and generated code needs the original tokens verbatim (`raw`
fields on attributes and meta). The AST owns its values rather than borrowing
from the input, so byte-slice parser helpers do not transfer directly.
Hand-written slice restores are cheap and explicit for token streams.

## Modernization candidates

| candidate | benefit | risk | decision |
|---|---|---|---|
| Use `winnow::ModalResult` for `PResult` | idiomatic, no behavior change | none | **applied** |
| `impl ModalParser<...>` return types for `punct`/`keyword` | idiomatic combinator factories | none | **applied** |
| `dispatch!` for token routing in `ty`/`expr`/`pat`/`meta` | less match boilerplate | medium: arms must be parser-shaped, no functional gain; `dispatch!` shines with many alternatives, but our token matches are already a zero-lookahead dispatch | defer until a new token grammar is added |
| `StrContext` labels / `AddContext` on `SpanError` | richer diagnostics, enables `.context()` | medium: error type would need a label stack | defer; static `expected` covers derive diagnostics |
| `cut_err` after committed keywords | better errors on malformed input | medium: changes backtracking, needs the 397-test gate | defer unless a concrete bad error appears |
| `expression()` instead of the hand-rolled Pratt loop | removes ~200 lines | high: changes AST construction and precedence | defer; current loop is tested and stable |
| `Stream::checkpoint/reset` for the three manual backtracks | uniform API | low benefit; slice restore is cheaper; brush uses it heavily only because shell parsing rewinds constantly | no |
| `use winnow::prelude::*` everywhere | cosmetic | none | no |

## Verdict

Our usage is not outdated so much as *different input*: a token-tree AST with
verbatim token preservation. The low-risk idioms — `winnow::ModalResult` and
`impl ModalParser` for combinator factories — are now in place. The special
topics confirm our shape: `&[TokenTree]` is the documented first level of
custom-token parsing, parsing direct to an owned AST is a supported mode,
simplified-subset-with-fallback is a recommended trick, and closure-wrapped
combinators keep `impl Trait` types small. Everything else
trades a measurable risk for style points, which is not a good trade behind a
397-test behavioral gate. Brush confirms that `dispatch!` is a win for larger
branching grammars, not a universal replacement for `alt()`. Revisit
`dispatch!` and `expression()` only if the grammar grows again.

The native `winnow-args-derive` port is the practical check on this choice: it
reads `winnow_syn::attrs`/`derive`/`emit` directly, with no `ParseStream`,
`Punctuated` or `MetaExt` shim, and passes the same 437 tests as the syn-based
derive. Dropping the shim removes about 1,600 source lines and 136 KB of
dylib; with matching release profiles both ports rebuild 1.24–1.38× faster
than the syn derive. The native port's rebuild time relative to the shim port
depends on the profile, so source clarity and dylib size are the stable wins,
not a fixed rebuild ratio. A winnow-shaped API is sufficient for the port
without imitating syn's callback API.
