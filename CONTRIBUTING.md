# Contributing

Read [`docs/CHECKLIST.md`](./docs/CHECKLIST.md) first and keep it true: tick an
item only when a test covers it, and record a deliberate divergence from syn
as a **decision**. [`docs/ROSETTA.md`](./docs/ROSETTA.md) is the syn 3 API
translation; [`docs/PLAN.md`](./docs/PLAN.md) records how the grammar was
built. Work happens on the `main` branch.

## Tasks

```
cargo test --offline                 # library, integration, compile-fail and conformance tests
cargo test --offline -p winnow-syn-compat -p compiler-check   # the facade against syn, also in rustc
cargo fmt --check                    # rustfmt gate
cargo run --offline --example bench  # parse cost: syn vs winnow-syn
cargo build --release --offline -p demo-full -p demo-attrs   # feature-gated dylibs
```

After a parser or emitter change, also run
[`syn-compare`](./tools/syn-compare/README.md). It compares the results with
syn on real crates, and fails if anything is emitted differently.

The derive harness is a separate Cargo workspace. Run it after any codegen,
attribute or parser change:

```
cd ../deserde-test/derive-check
cargo test --offline                 # 397 copied deser integration tests
cargo build --release --offline -p bench-syn -p bench-winnow
```

Plain `cargo test` runs the doctests; a doctest is ignored only when it is a
macro example that cannot run in this crate.

## Layout

- `src/lib.rs` — token-level foundation: `Input = &[TokenTree]`, `SpanError`,
  `SharedStr`, token helpers and feature gates.
- `src/path.rs`, `generics.rs`, `ty.rs`, `expr.rs` (+ `expr_ops.rs`,
  `expr_control.rs`), `pat.rs`, `item.rs` — the Rust syntax subset that syn
  normally supplies.
- `src/attrs.rs`, `meta.rs`, `derive.rs`, `deser_attrs.rs`, `derive_levels.rs`,
  `deser_rules.rs` — attributes, nested meta, derive input and deser semantics.
- `src/open_enum.rs` — the open-enum attribute macros.
- `src/error.rs`, `error_lex.rs` — `Spanned`, token-exact spans and
  `compile_error!` rendering.
- `src/codegen.rs`, `ser.rs`, `de.rs`, `enums.rs` — `quote!` emission. The
  generated code refers to the runtime through `__deser`.
- `tests/` — 17 compile-fail fixtures, a read-only conformance walker over
  deser, and smoke tests. Unit tests live in `#[cfg(test)] mod tests`.
- `compat/` — `winnow-syn-compat`, the syn 3 facade described in
  `docs/SYN-FACADE.md`; it does not depend on the library.
  `compat/compiler-check/` compares it with syn inside rustc, unpublished.
- `bench/facade/` — a separate workspace that measures the facade against syn.
- `tools/syn-compare/` — the comparison with syn on real crates, unpublished.
- `size-demo/` — proc-macro dylibs built with `attrs` only and with `full`,
  unpublished; `examples/` — AST dump and parse benchmark, unpublished.
- `docs/` — checklist, plans, backstory, failure analysis, explicitize report,
  derive harness report, Rosetta table.

## Performance

The product is a faster, smaller derive, not faster generated code: user
binaries and runtime are identical by design. These rules decide between
designs.

- **Use one optimization level.** Plain `--release` does not optimize a macro's
  dependencies. Set `build-override` so that every crate gets the same level.
- **Measure, then quote.** Every performance claim goes in
  `../deserde-test/derive-check/BENCH.md`; a `perf:` commit quotes its numbers.
  Compare only on the same host and toolchain, and say whether the cargo cache
  wrapper was bypassed.
- **The win is in the compiler artifact**: the derive dylib is ~2.5× smaller
  and its rebuild ~1.34× faster than the syn-based derive. A change that grows
  either needs numbers.
- **No allocation work without a measurement.** User literals stay
  `Cow::Owned` because proc-macro2 cannot lend a `'static` borrow out of a
  token stream; changing that needs a profile, not an assumption.
- App-level compile time is dominated by macro expansion (~0.1 s for three
  derives) and is expected to be equal to syn's.

## Dependencies

The tree builds from a fresh clone on releases only: `winnow = "=1.0.5"`,
`proc-macro2 = "1.0.91"` with `span-locations`, `quote = "1.0.35"`. `syn` is a
dev-dependency for the benchmark and the tests that compare with it, and a
dependency of `tools/syn-compare`. Neither the library nor `compat` uses it.
No path dependency and no `[patch]` in this crate: what is built, tested and
measured is what a user gets.

`rust-version` in the workspace manifest is the MSRV. CI builds with the
current stable compiler and tests the published crate with the MSRV. A
dependency is not held back for an older compiler, and `rust-version` moves in
the commit that starts using a newer feature.

## Other projects' code

`deser` and `winnow-args` are read for behaviour and API, never copied from.
The conformance harness copies deser's test files into its own workspace; the
real checkout stays untouched.

## Style

- `rustfmt`; no dead code, no unused dependencies; no `unsafe` in this crate.
  Generated code may contain the lifetime transmute required by borrowck, but
  it must carry the reason in a comment next to it.
- Doc comments on every public item; rustdoc clean under `-D warnings`;
  doctests green.
- Comments say why, briefly: no line over 150 characters, no paragraph over 5
  lines, nothing that restates the code or cites a task, commit or issue.
- The derive's compile errors are pinned in `tests/compile_fail/`; a new one
  gets a fixture, and an intentional output change updates the fixture in the
  same commit.

## Commits

[Conventional Commits](https://www.conventionalcommits.org/): `feat`, `fix`,
`refactor`, `perf` (quote the numbers), `docs`, `test`, `style`, `chore`.
The body follows the comment limits: no line over 150 characters, no paragraph
over 5 lines. A commit significantly assisted by an AI tool says so with an
`Assisted-by:` trailer in the kernel's format, not `Co-Authored-By`.
[`AGENTS.md`](./AGENTS.md) has the rules for coding agents.
