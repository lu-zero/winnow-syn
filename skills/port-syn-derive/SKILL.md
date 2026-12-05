---
name: port-syn-derive
description: Port a Rust derive macro (proc-macro crate) from syn to winnow-syn, with the same features, expansions and error messages, then check it against the released derive. Use whenever someone wants to move a derive or proc macro off syn, make one build faster or smaller with winnow-syn, asks how a syn API (parse_nested_meta, DeriveInput, Punctuated, split_for_impl, syn::Error, LitStr) is written with winnow-syn, or is porting, reviewing or debugging a winnow-syn derive whose output or diagnostics differ from the syn original.
---

# Port a syn derive to winnow-syn

A port is done when the crate's own tests pass with it, and it expands every
input to the same code and reports every wrong input with the same message at
the same place as the released derive. The released derive is the
specification, so compare with it at each step, not at the end.

**Never cut a feature to make the port easier.** A port that does less is a
different derive, and its benchmarks compare nothing. When winnow-syn lacks
something, copy what it needs into the port and write it down as a gap.

## Commands

From the skill's directory:

- `scripts/syn_inventory.py DERIVE_DIR [--lines]`: every syn item the
  derive uses, with where it goes in winnow-syn, and what has no counterpart.
- `scripts/compare.py WORK --consumer DIR --dep NAME --port DIR [--features F]... [--edge FILE]...`:
  runs the consumer crate's tests with the released derive and the port,
  then compares the expansion and the diagnostics of every test target.
  `--help` explains each option.

## References

- `references/rosetta.md`: syn → winnow-syn, as a table and recipes. Read it
  before writing the first module.
- winnow-syn's crate documentation (`cargo doc -p winnow-syn --open`): the
  example derive at the top, and every type and parser.
- The ports in winnow-syn's repository, `ports/`: miette-b and
  args-b read attributes with grammars, thiserror-b mostly by hand. Their
  modules follow the originals', so they can be read side by side.
- The `winnow-1` skill, if available, for winnow's combinators and errors.

## Steps

### 1. Find the specification

- The derive's source, at the version to port: `~/.cargo/registry/src/*/NAME-VERSION/`.
- Its consumer: the crate whose tests use it (`miette` for `miette-derive`,
  `thiserror` for `thiserror-impl`). crates.io packages often leave tests out,
  so take them from the repository: `git archive TAG | tar -x -C DIR`.
- Which feature sets of the consumer change the derive's output, from its CI.

### 2. Take stock

Run `syn_inventory.py` on the derive. Read each "no counterpart" and "not in
the map" item in `rosetta.md`. List every attribute and option the derive
accepts and every error it can report: `grep -n 'Error::new' src/` finds
most of them.

### 3. Write the edge cases before the port

Two files for `--edge`. They are only expanded and compiled for their
diagnostics, so they need not type-check:

- `accepted.rs`: every attribute form, option and field shape, including
  generics, raw identifiers, tuple and unit variants, and attributes of
  other macros next to the derive's.
- `rejected.rs`: one wrong input per error message, as separate items. Its
  name must start with `rejected`, because it does not compile.

Run `compare.py` with the port pointing at a copy of the released derive
first: everything must be the same, or the cases depend on something else.

### 4. Set up the crate

```toml
[lib]
proc-macro = true

[dependencies]
proc-macro2 = "1"
quote = "1"
# The same winnow as winnow-syn: `cargo tree -i winnow`.
winnow = { version = "=1.0.5", default-features = false, features = ["std"] }
winnow-syn = { version = "0.1", default-features = false, features = ["derive", "diagnostics"] }
```

Add features as the inventory needs them, such as `attr-values` for
expressions in attributes. Only enable proc-macro2's `span-locations` in
`[dev-dependencies]`: it makes every build of the derive slower.

Keep the original's modules and names, and its license header with "a port
of NAME VERSION". Reproduce syn's behavior from the released derive's output,
not by copying syn's code.

### 5. Port in this order, comparing after each one

1. **Entry point:** `derive_input_with_helpers(tokens, &[])`. With
   grammars, give it no helper names: a named attribute is first read as a
   meta list, and that parser's errors would replace the derive's.
2. **One attribute, completely**, as a grammar: `key`, `eq`, `parens`,
   `list`, and `.cut()` on errors once the option is known. Check its
   accepted and rejected cases before the next attribute, because the others
   will copy it.
3. **The other attributes**, then walking the data, then emission:
   `generics_for_impl`, `quote!` with `field.ty_tokens` to keep spans.
4. **Errors:** a port error type when the derive combines errors, as in
   rosetta.md. Keep every message and span; `compile_error_ranged` for what
   syn underlines from one token to another.

### 6. Compare until nothing differs

```sh
compare.py WORK --consumer CONSUMER_DIR --dep DERIVE_NAME --port PORT_DIR \
    --features F1 --features F2 --edge accepted.rs --edge rejected.rs
```

For each `differs:` line, `diff` the two files it names. Then decide which it is:

- **The port is wrong:** fix it.
- **winnow-syn lacks something:** work around it in the port, and write the gap down.
- **Only the order or the formatting differs:** check that rustc reads it the same, and write the difference down.

Report every difference you leave. Do not explain one away.

### 7. Check what was gained

- `cargo tree -e normal,build --prefix none | grep '^syn '` in the consumer,
  with the port, then `cargo tree -e normal,build -i syn@VERSION` for each.
  If syn is still built, another proc macro needs it (miette's thiserror
  does), and the build-time win only comes when every macro in the graph
  avoids syn. Say so.
- Clean-build CPU time and the size of the derive's dylib, against the
  released one. In winnow-syn's repository, `bench/README.md` says how to add
  a family to `just bench`.

### 8. Write down what the port needed

The gaps from steps 5 and 6, with how many lines each copy took. They are
what winnow-syn should add next, so put them where its maintainers will see
them (`docs/CHECKLIST.md` in the repository lists the gaps the ports work around).
Changing winnow-syn itself is a separate decision.

## Mistakes that ports made

- **An error that `list`, `opt` or `alt` swallowed.** An option's error must
  be committed with `.cut()`, or the list ends there and the message becomes
  "expected end of arguments".
- **`attrs::lit_str` gives the value only.** When the span or the suffix
  matters, keep the token: `input.first()` before parsing it.
- **Spans that are not syn's.** A field's span is its name; syn's runs from
  the first token to the end of the type. `Type::span` is one token. Build
  the span from `ty_tokens` and `attr.tokens` where an underline matters.
- **Raw identifiers.** `ident.to_string()` keeps `r#`; use `emit::unraw`,
  and `winnow_syn::ident_is` to compare without allocating.
- **Invisible groups.** Tokens from a `macro_rules!` fragment come inside a
  `Delimiter::None` group. winnow-syn flattens them in derive input; a scan
  of tokens by hand must too.
- **syn's own messages**, such as "unexpected end of input, expected ...".
  Find each in the released derive's output and give the port the same words.
