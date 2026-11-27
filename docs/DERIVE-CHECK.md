# Derive conformance check (in progress)

The question "is what we have enough to pass deser-derive's tests?" is being
answered by a real harness at `/home/lu_zero/Sources/deserde-test/derive-check/`: a proc macro built from
winnow-syn's parser + codegen, a facade aliased as `deser`, and a verbatim copy
of deser's 40-file integration suite. The `deser` checkout is read-only.

## Findings so far

1. **The grammar is sufficient.** A read-only conformance scan parses 1356/1356
   real `#[deser(...)]` attributes and 1681/1681 derive-shaped items in the
   checkout. No grammar failure has appeared in the harness.
2. **The codegen was not.** First harness run: 19 errors, all from generated
   tokens — turbofish missing in patterns, lifetime placement in generic impls
   (`test_borrow.rs`), keyword `static` in generic args, untagged enum patterns.
   After the first round of fixes the failures moved to `expected expression`
   and implicit-elided-lifetime errors. A concrete root cause found locally:
   `codegen::expr_tokens` returned an empty stream for every expression variant
   beyond the original attribute subset, so `default = other_default()` emitted
   `unwrap_or_else(||)`. This is fixed by `TypeDefault::Verbatim(TokenStream)`,
   which preserves the source tokens for complex defaults. Remaining: lifetime
   placement in generic/flatten emitters and comma placement in tuple-struct
   codegen.
3. **`span-locations` has a cost.** Enabling proc-macro2's feature centrally
   made several span assertions that assumed collapsed spans fail (codegen,
   meta, expr_ops, expr.rs, generics). The diagnostics agent now provides
   mode-agnostic span helpers; owners are updating their assertions.

## Ownership resolutions during this phase

- `src/expr_ops.rs` / `src/expr_control.rs`: the active meta/expr agent owns
  them; the completed WP4 agent was told to stop editing (its implementation
  is preserved as the foundation).
- `src/generics.rs` / `src/path.rs`: no active owner after the codegen agent
  reverted its one-line edit; the codegen emitter restores joint apostrophes
  itself, so the legacy opaque lifetime representation can stay.
- `src/ty.rs`: `MappedArg::Lifetime` currently renders as `Type::Opaque`; no
  active owner, left as-is unless a proper `Type::Lifetime` variant is wanted.
- `src/codegen.rs` / `src/ser.rs`: Serialize/codegen agent.
- `src/de.rs` / `src/enums.rs`: Deserialize/enum agent.
- `src/error.rs` / `src/error_lex.rs`: diagnostics agent.
- `src/meta.rs`: meta/expr agent.
- `src/lib.rs`, `Cargo.toml`, docs, harness proc-macro and facade: main agent.

## Wiring completed here

- `winnow-syn/src/lib.rs` declares `open_enum` under the `codegen` feature;
  the open-enum module's 7 tests and its generated token shapes are green.
- The proc-macro crate includes the wrapper file at its root (proc-macro
  attributes cannot live in a submodule); the derive entry points were renamed
  to `expand_derive` to avoid colliding with the included file's helper.
- `deser-alt` re-exports `open_enum` / `variant`, and `deser-tests` enables its
  `open-enums` feature by default so `test_open_enums.rs` is compiled.

## Gate for completion

`cd /home/lu_zero/Sources/deserde-test/derive-check && cargo test --offline` must compile and pass all 40
copied test modules. The harness error count has fallen from 825 to **7** as codegen parity fixes
land: typed `Variant`/`UnitName` emission, `SerializeHandle` wrapping for
aggregate content, `&` on literal tag handles, `Text::borrowed` for variant
atoms, empty `where` clauses, `bound()` as an explicit "use the type's bounds"
marker, no inferred bounds for forwarding adapters, verbatim tokens for
complex defaults, the flatten emitter's lifetime transmute, skipped-variant
accessors, and marker bounds for skipped/adapted parameters.

**All 40 copied test modules now compile.** The last compile errors were
variant-adapter bounds (`Adapter: Serialize<(T, T)>` / the higher-ranked
`for<'x> Adapter: Serialize<(&'x T, &'x T)>`, adapters on tuple fields, and
tag fields excluded from adapted content). The suite then ran: **331 tests
pass, 66 fail on runtime event assertions**.

The remaining failures are behavioral, not parse or type errors. Sampled
causes: untagged newtype variants emit a map/sequence instead of the inner
atom, internally tagged enums repeat the tag as a field, and several
flatten/adapter cases produce different event streams. The grammar side is
settled: 176 library tests plus all integration suites are green in
`winnow-syn`, and the conformance scan parses the entire deser checkout.

**Final verdict after the coordinated completion pass: PASS.** The harness
runs `397 tests, 0 failed`, and `winnow-syn` itself runs 176 library tests plus
7 integration tests, all green. Deser's own derive suite passes unchanged with
derives generated entirely by winnow-syn (parser + codegen), through a facade
that re-exports the real runtime. The `deser` checkout was never modified.

The last fixes were: per-direction `Content` handling and `VariantRepr`
emission in `enums.rs`; directional naming, skip and `expecting` emission in
`codegen.rs`/`ser.rs`/`deser_attrs.rs`; real `UpdateFields` dispatch,
container/default slots, raw identifier expectations and newtype sink
expecting in `de.rs`. See [FAILURE-ANALYSIS.md](./FAILURE-ANALYSIS.md) for the
failure taxonomy that drove the work.
