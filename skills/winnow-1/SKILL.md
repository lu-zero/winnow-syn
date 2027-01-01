---
name: winnow-1
description: Write, review and modernize Rust parsers that use winnow 1.x, with its current types and combinators instead of old nom or pre-1.0 winnow habits. Use whenever Rust code uses or should use winnow, including parsers over &str, bytes, or tokens such as proc_macro2 TokenTree, and when you see PResult, IResult, ErrMode::Backtrack built by hand, ModalResult without cut_err, parsers that move `*input = &input[1..]` by hand, or token parsing that clones. Also use it for winnow upgrades, bad parse errors, choosing between Result, ModalResult and cut_err, TokenSlice, dispatch!, or expression(), and when someone says a parser is stale, sloppy or not idiomatic.
---

# winnow 1.x

Most winnow code that a model remembers is from before 1.0. **Believe the source of the version in `Cargo.lock`, not your memory.** It is in `~/.cargo/registry/src/*/winnow-<version>/`. Start with `src/combinator/mod.rs`, which lists every parser, `examples/`, and `src/_topic/`.

`checks/` has working code for every claim here that is not obvious. Run it with `cargo test` in a copy. If the project uses another version, change the version in `checks/Cargo.toml` first. A claim that fails there is wrong for that version.

## Understand it first, then change it

Renaming types is easy, passes every test, and leaves the bad parser in place. Do these in order:

1. **Audit.** Run `scripts/audit.py <src>`, and keep the output. `--lines` shows each match. Old names and `ErrMode` are only the surface. The real signs are moving the cursor by hand, looking ahead by hand, splitting tokens before parsing them, and copying them to parse again.
2. **Write down the grammar** of the part that you are going to change, in a few lines of EBNF. Compare it with the code. Where the code accepts or rejects something else, find out if that is a feature or a bug, and keep a list. **Hand-written scanners often have behavior that nobody planned.** Do not change it by accident.
3. **Find the commit points:** after which token can the input only be this rule? Errors after it must be reported, not hidden. This decides the error type, so decide it before you write any parser. See [Errors](#errors).
4. **Choose the input type.** For tokens, use `TokenSlice`. See `references/tokens.md`.
5. **Save what the current parser does** on real inputs: the output or the error, and its position. Existing tests usually miss some cases.
6. **Rewrite one rule completely**, from its tokens up, including its errors. Compare it with step 5, and measure whatever the project cares about, including code size and build time. See [Cost](#cost). **If it got worse, stop and say so.** Show this rule before you convert the others, because they will copy it.
7. **Convert the rest rule by rule.** Compare after each one. Delete each old helper when nothing uses it any more, and do not add wrappers to keep it.
8. **Audit again.** Explain what is left. Some hand-written code is right, such as a loop over output that was already parsed.

## Write the grammar

A parser should read like its grammar rule:

| grammar | winnow |
|---|---|
| `a b` | `(a, b)`, or `preceded`, `terminated`, `delimited`, `separated_pair`, or `seq!` for a struct |
| `a?` | `opt(a)` |
| `a*`, `a+` | `repeat(0.., a)`, `repeat(1.., a)`; with `.fold(..)`, no `Vec` is needed |
| `a (sep a)*` | `separated(1.., a, sep)`; for a list that fills its input, `repeat_till`, see [Errors](#errors) |
| `a \| b` | `dispatch!` if the next token decides; `alt` only if it does not |
| operators with precedence | `expression(operand).prefix(..).postfix(..).infix(..)` |
| a token of some kind | `any.verify_map(..)`, `one_of(..)`, or `literal(..)` |
| everything up to something | `take_till`, `take_while`, `repeat_till` |
| what a rule matched, as a slice | `.take()`, or `.with_taken()` for both |
| look ahead | `peek(..)`, `not(..)` |

- A rule is a function: `fn rule(input: &mut Input<'_>) -> Result<Out>`. It composes without `.parse_next`, as in `opt(rule)`.
- Call `.parse_next(input)` on the whole expression, not on every part. A few steps with `?` are fine when a later step needs an earlier value.
- `parser.parse(input)` runs a parser on **all** of its input. Use it where parsing starts. It also gives the offset of the error.
- If a function returns `impl Parser<..>`, put its combinators in a closure. Their types make builds slower.
- Parsers in `repeat` must consume something. If one does not, winnow panics in debug builds. In release builds it returns an error, which an outer `opt` or `alt` can hide unless it is committed. `ErrMode` commits it.
- Tuples, and the tuples in `alt`, have at most 10 parsers. Nest them, or use `dispatch!`.

**`dispatch!` on tokens.** Do not dispatch on `peek(any)`: it fails at the end of the input, so the `_` arm never runs there. Write one function that returns a small `Copy` value describing the next token, with a variant for the end, and that never fails. Then the arms are plain patterns without guards, such as `Next::Punct('=')`; `checks/tests/tokens.rs` has both. Two catches: every arm needs a comma after it, even one ending in `}`, and the arms move the variables they use, so borrow them before the macro.

## Errors

**`opt`, `repeat`, `separated` and `alt` treat an error as "no match"**, unless it is committed. This is the most important thing to get right:

```rust
// On "1,2,x": Ok([1, 2]), with ",x" left. The error in the third element is lost.
separated(0.., num, ',')

// On "->1": Ok(None), as if there were no return type.
opt(preceded("->", ty))

// On "->1": an error at the 1.
opt(preceded("->", cut_err(ty)))
```

Put `cut_err` after the token that decides the rule. Do not put it around a whole element that can be missing, such as an element of a list that can be empty or end with a comma.

**For a list that has to fill its input**, such as the contents of a delimited group, use `repeat_till`. It looks for the end first, and so it reports the error of a bad element without `cut_err`:

```rust
repeat_till(0.., terminated(item, alt((",", peek(eof)))), eof).map(|(list, _)| list)
```

Choose the result type from that:

| the grammar | the result |
|---|---|
| never commits, and its input is complete | `winnow::Result<T, E>`. **No `ErrMode`:** the error type would wrap every error for nothing. |
| commits | `ModalResult<T, E>` with `cut_err`, or `Result<T, E>` with an error type that implements `ModalError` itself |
| gets its input in parts (`Partial`) | `ModalResult` |

**Combinators can change this choice.** Hand-written code often returns its errors at once, and so it does not need to commit. The same grammar with `repeat` or `opt` does.

Let parsers make the errors. `ErrMode::Backtrack(..)` in many places is usually a sign of parsing by hand. Use `fail`, `verify_map`, `try_map`, and `.context(..)` to say what was expected.

`references/errors.md` has the details: custom error types, which error `alt` keeps, where errors point, and why a failed parser does not put its input back.

## Cost

Clearer code is not always smaller or faster. Each combinator is compiled again for each combination of types, and **Cargo does not optimize proc macros and their dependencies by default, even with `--release`**. There, every small adapter is a real call. Measure in the profile that users build with.

These are from winnow 1.0.5 and rustc 1.100 on aarch64, with `TokenSlice<TokenTree>` outside the compiler. Compare the numbers, but do not expect the same ones. IR is LLVM IR lines, without the code of the branches or elements, and times are for one call:

| | unoptimized IR | unoptimized | optimized |
|---|---:|---:|---:|
| `alt`, 2 / 4 / 8 branches | 225 / 459 / 927 | 263 / 420 / 701 ns | 21 / 32 / 47 ns |
| `dispatch!` on the next token | 83 / 113 / 173 | 161 / 168 / 173 ns | 11 / 12 / 12 ns |
| `match input.first()` | 43 / 63 / 103 | 122 / 127 / 137 ns | 11 / 12 / 12 ns |
| `repeat` / plain loop | 1396 / 157 | 353 / 306 ns | 21 / 25 ns |
| `separated` / plain loop | 1763 / 447 | 384 / 414 ns | 25 / 24 ns |
| `repeat_till` / plain loop | 1363 / 168 | 593 / 282 ns | 28 / 23 ns |
| `opt(P(','))` / `if` | 139 / 75 | 126 / 32 ns | 10 / 1.5 ns |

- **`alt` tries its branches in order**, so every branch adds code and time, also when optimized. Use `dispatch!` when the next token decides. Where all code counts, use `match`. With 2 branches, `alt` made the least optimized code (77 lines; 104 for `dispatch!`), but was still slower.
- **`repeat`, `separated` and `repeat_till` choose their loop from the range at run time**, so one use compiles a loop for every kind of range. Unoptimized code keeps all of them. When optimized, the gap in size nearly closes for the first two, but not for `repeat_till`.
- **`opt`, `alt` and `not` build an error even if they throw it away.** With a large error, or one that looks up a span, that is slow in a parser that usually does not match. Look ahead instead, in **one** small function such as `fn path_sep(input) -> bool`.
- Look for code that is not a parser, too. In one library, a `.join("::")` for a path added 699 lines of IR, and three `.with_taken()` added 507.

**What this did in a real parser.** One part of a proc-macro library was rewritten with combinators, and then made cheaper one step at a time. Every step gave the same results on 288,393 inputs. The total is the unoptimized IR of the whole library, compared with the hand-written parser. `dev` expansion is for two macros:

| step | total | `dev` expansion |
|---|---:|---:|
| combinators | +10.5% | +1.6% / +0.9% |
| plain loops for lists | +5.6% | +1.4% / +0.8% |
| `match` instead of `alt` | +4.9% | +1.5% / +1.0% |
| no `.join()` or `.with_taken()`, and simpler code | +2.2% | +1.1% to +1.3% / +0.5% to +0.7% |
| no discarded errors for `::` | +2.0% | +0.3% / +0.2 to 0.4% |
| `dispatch!` on a lookahead that cannot fail, instead of `match` | +2.0% | +0.8% / no change |

**Less code did not always mean faster.** The discarded errors cost the most expansion time, and fixing them removed only 198 lines. So measure time too, and test one cause at a time.

**Measure the noise before you believe a 1% difference.** Busy machines made the earlier rows look like noise or like a loss. Build two identical copies of one version, run on one core of a quiet machine with a fixed CPU governor, and alternate the versions in each round. The last two rows come from such a run, where the identical copies differed by 0.1 to 0.3%.

`cargo rustc -- --emit=llvm-ir -Ccodegen-units=1` shows which functions grew. Compare two versions function by function, not only their totals.

If the cost matters, keep the parts that fix something, such as `TokenSlice`, committed errors and correct positions. Use a plain loop or `match` where a combinator costs too much. This is a trade-off for the project to make. **Do not decide it because of style, in either direction.**

## References

- `references/errors.md`: before you choose or change an error type, or when errors are missing or point to the wrong place.
- `references/tokens.md`: to parse `TokenTree`s, or any tokens that are not text.
- `references/migration.md`: for an upgrade, or when a name does not exist.
