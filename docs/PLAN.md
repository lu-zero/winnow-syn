# Parallel build plan for winnow-syn

This is the workload plan for scaling the crate from the current 14-test
subset to the full grammar inventory in [CHECKLIST.md](./CHECKLIST.md).
The plan is written before any pool is launched so the parallelism can be
gauged and the boundaries agreed first.

## 1. Current state (wave 0 — foundation)

The main agent owns the foundation and has already delivered it:

- `lib.rs`: `&[TokenTree]` input, `SpanError: ParserError`, `token_vec`,
  `parse_stream`, `ident`, `punct`, `keyword`, `literal`, `group_with`,
  `angle_args`, `split_commas`, `raw_until_comma`
- `attrs.rs`: attributes and meta lists (flags, `= value`, nested `(...)`)
- `expr.rs`: literals, paths, macros, unary operators, opaque fallback
- `ty.rs`: nominal/ref/tuple/array/fn/dyn/impl types, `idents()`, `span()`
- `generics.rs`: generic params and where predicates, shared by `bound(...)`
- `derive.rs`: struct/enum/union derive input, spans
- `deser_attrs.rs`: the typed deser attribute set with its hints
- 14 passing tests, feature gates, `size-demo/`, benchmark, checklist

**Freeze rule:** this foundation API is frozen. Grammar agents may call it but
may not change it; needed changes go through the main agent as a small wave-0
patch that every agent then picks up.

## 2. Work packages

One package = one owner = one set of files. Modules are disjoint so no two
agents edit the same file. "Split" is the number of children the owner may
spawn *after its foundation for that subset is complete*; the cap is two.

| ID | Owner files | Grammar surface | Depends on | Split |
|---|---|---|---|---|
| WP0 | `lib.rs`, `lex.rs`, `Cargo.toml` | tokens, literals, keywords, punctuation, spans, features | — | main only |
| WP1 | `attrs.rs`, `meta.rs` | attribute forms, doc comments, `cfg_attr`, tool attrs, nested meta | WP0 | 2 |
| WP2 | `path.rs`, `generics.rs` | paths, qself, generic args, bindings, params, where, HRTB | WP0 | 2 |
| WP3 | `ty.rs` | all type forms, pointers, macro types, qualified paths | WP0, WP2 | 2 |
| WP4 | `expr.rs` | atoms, operators, calls, control flow, closures, blocks | WP0, WP2 | 2 |
| WP5 | `pat.rs` | all patterns | WP0, WP2, WP4 | 0 |
| WP6 | `item.rs` | `use`, `mod`, `fn`, `trait`, `impl`, aliases, statics, macros | WP1, WP2, WP3, WP4, WP5 | 2 |
| WP7 | `derive.rs`, `deser_attrs.rs` | derive-input parity; deser directions, levels, forwarding, adapters | WP1, WP2, WP3, WP4 | 2 |
| WP8 | `error.rs`, `tests/` | `Spanned` helper, compile-fail corpus, conformance over deser sources | WP0, all grammar WPs | 2 |
| WP9 | `codegen.rs`, `ser/`, `de/`, `enums/` | `quote!` emission of Serialize/Deserialize, enums, forwarding | WP7, WP8 | 2 |

Dependency order (arrows mean "must land first"):

```text
WP0 ─┬─> WP1 ───────────────> WP6 ──┐
     ├─> WP2 ─> WP3 ────────> WP6   │
     ├─> WP2 ─> WP4 ─> WP5 ─> WP6   ├─> WP7 ─> WP8 ─> WP9
     └────────> WP3/WP4 ─────> WP7 ─┘
```

WP2/WP3/WP4 are the bottleneck: WP5, WP6, WP7 and WP8 all wait on them.
They therefore get the first wave together with WP1 and WP7's narrow scope.

## 3. Pool size and parallelism

| Stage | Agents launched | What they do | Gate to advance |
|---|---:|---|---|
| Wave 0 | 1 (main) | foundation, freeze API, docs | tests pass |
| Wave 1 | 9 primaries (WP1–WP9) | each builds its subset's AST + parser + first tests | `cargo test --all-features` green |
| Wave 2 | up to 18 children (2 per primary) | split each subset into two groups of syntax elements | each child's tests green |
| Wave 3 | main | integration, docs, benchmark, size re-measure | full checklist review |

Numbers:

- **Primaries:** 9
- **Children allowed by the cap:** 9 × 2 = 18; planned realistic take-up is
  16 (WP5 needs no split; codegen can stay with one child initially)
- **Peak concurrency:** 18 subagents in wave 2 (plus the main agent =
  19 workers)
- **Total agents across all waves:** 1 + 9 + 16 = 26
- **Theoretical ceiling** if every child also used the cap recursively would
  be 1 + 9 + 18 + 36 = 64, but depth is capped at two: children do not spawn.
  That keeps ownership traceable and avoids merge storms.

If the harness cannot run 18 at once, launch wave 2 in two batches of 9
(WP1–WP4 and WP6–WP9 first; WP5 is unsplit). The dependency graph, not the
agent count, is the schedule.

## 4. Rules of engagement (the exact brief template)

Every subagent receives:

> You own **only** these files: `<owner files>`. Do not edit `lib.rs`,
> `Cargo.toml`, `docs/`, or any file owned by another work package; the main
> agent integrates features and merges. Start with the foundation for your
> subset: AST types + parser for its core forms + tests proving those forms,
> and report that foundation before going wider. **If the workload can be
> split once the foundation for that subset is complete, you may spawn at most
> two more subagents** to take care of the different groups of elements in
> parallel; each child inherits a disjoint file inside your ownership area and
> may not spawn further children. Every parser must preserve spans and expose
> `idents()`/`span()` helpers where the layer above needs them. Finish with
> `cargo test --offline` for your package and a short report: files changed,
> forms covered, tests added, gaps left.

Additional rules:

- New modules are gated by one feature each; only WP0 edits `Cargo.toml` and
  the `mod` declarations in `lib.rs`.
- Tests live in the owner's files (`#[cfg(test)] mod tests`) or a file named
  after the module; no shared test file.
- Opaque fallback is the default for unknown syntax; a new form must have a
  test before it is promoted out of `Opaque`.
- No agent changes a parser owned by another layer; ask the main agent for an
  API extension instead.
- All work stays in `/home/lu_zero/Sources/deserde-test/winnow-syn/`; the
  `deser` and `winnow-args` checkouts are never touched.

## 5. Integration protocol

1. Each wave ends with `cargo fmt`, `cargo test --offline`, and a one-paragraph
   report per agent (forms covered, tests, gaps).
2. The main agent adds the new feature to `full`, runs the whole suite, and
   updates the `[x]`/`[~]`/`[ ]` marks in the checklist.
3. Benchmark (`examples/bench.rs`) and dylib sizes (`size-demo/`) are re-run at
   the end of each wave; a regression greater than 20% is investigated before
   the next wave starts.
4. Only after wave 3 does the codegen package attempt a real derive against
   deser's test suite.

## 6. Risks and mitigations

- **Shared type churn:** freezing WP0 fixes `SpanError`, `Input`, `TokenStream`
  helpers and feature names. Extensions are batched by the main agent.
- **Duplicate grammar:** path parsing is the most likely duplication between
  WP2, WP3 and WP4. WP2 exposes `path.rs` as the single owner; WP3/WP4 call it.
- **Uneven load:** expressions and items are the largest packages; giving each
  two children is where the parallelism pays off. Patterns and diagnostics are
  smaller and stay unsplit or take one child.
- **Orphaned children:** a child may only write inside its parent's file set,
  so an idle or vanished child never blocks another package — the parent can
  finish the remaining group itself.
- **Context loss:** each brief repeats the paths, the frozen API, the file
  ownership and the two-child cap; no agent relies on another agent's memory.

## 7. What we tell our creators

See [IMPLEMENTATION-NOTES.md](./IMPLEMENTATION-NOTES.md) for the narrative of
how this plan was reached — the spikes, the failed unsynn route, the measured
winnow win, and why the pool is shaped this way.

## 8. Launch log

- Wave 0 foundation: done and frozen (module placeholders and features for
  all ten work packages are declared; `quote` added for WP9).
- Wave 1: **launched** — nine primaries (WP1–WP9) in parallel, each with
  disjoint file ownership and the two-child cap.
- WP1 (attributes/meta) reported its foundation first and then completed its
  subset: nested-meta AST, doc comments, `cfg_attr`, tool/inner attrs,
  qualified paths, helper attrs, 11 library tests green with `--features meta`.
- WP6 (items) completed its subset: full `use`/`mod`/`extern`/`fn`/`trait`/
  `impl`/aliases/statics/macros, 14 tests green with `--features item`.
- WP4 (expressions) complete: AST with old variants unchanged, Pratt
  precedence parser, two disjoint modules (`expr_ops.rs`, `expr_control.rs`)
  owned inside WP4; 32 tests pass with `--features expr,paths`. Covers calls,
  operators, casts, ranges, aggregates, closures, control flow, labels,
  async/await/try/unsafe. Patterns and cast types remain token streams at
  this layer (owned by WP5/WP3).
- WP2 (paths/generics) complete: `path.rs` + `generics.rs` only, 25 tests pass
  with `--features generics`; the `crate::path` API was confirmed stable for
  WP4.
- WP1 re-verified against the landed expression layer: 39 tests pass with
  `--features meta,expr`. Its conformance run now parses all 1356 attributes
  and 1706/1709 derive-shaped items in the `deser` checkout; the 3 remaining
  cases are macro-template artifacts (`$name` placeholders), not grammar gaps.
- WP3 (types) complete: pointers, `Self`, slices, macro/qualified types,
  associated bindings, HRTB/`?` bounds, array-length AST; 10 tests pass with
  `--features types,paths` and with WP7's feature set.
- WP7 (derive input + deser semantics) complete: structural derive parsing,
  tolerant diagnostics, `Direction`/`Directional`, rename styles, adapter
  rewrites with spans, cycle/`Self` checks, `default`/`repr` transforms, plus
  two disjoint child modules inside its own area (`derive_levels.rs`,
  `deser_rules.rs`) covering level/kind validation, conflicts, forwarding
  no-effect rules and a resolved-input view; 79 tests pass with
  `--features deser-attrs,derive`.
- WP5 (patterns) complete: wildcard/literal/path/struct/tuple/slice/ref/or/
  range/rest patterns, guards parsed through the landed expression grammar;
  15 tests pass with `--features pat`.
- WP8 (diagnostics/conformance) complete: `Spanned` trait + macro, rendering
  and `compile_error!` helpers (8 tests), 17 parse-error fixtures with exact
  span/form assertions, and a read-only conformance walker. Final scan of the
  `deser` checkout: 1388 attributes seen / 32 templates excluded / **1356
  parsed, 0 failed**; 1681 derive-shaped items / 36 excluded / **1681 parsed,
  0 failed**. The deser checkout was not modified.
- Cross-package integration is being checked incrementally: attributes/meta +
  expressions + paths + types + derive/deser-attrs now pass 69 library tests
  together; items were re-verified against the new derive parser. With all
  features enabled, **145 tests pass and 5 fail — all 5 in WP9's in-flight
  codegen files** (`codegen.rs`, `ser.rs`, `de.rs`, `enums.rs`); no failure is
  in a grammar package. WP8's standalone conformance tests also pass (7/7).
- **Harness finding:** the primaries do not have a subagent-spawn tool. The
  "at most two children per subset" rule is therefore administered centrally:
  the main agent launches wave-2 children with the same disjoint-file briefs,
  charging each to its parent's budget. No agent may edit another's files.
- Wave 2: no central launches were needed — WP4 and WP7 split their subsets
  into two disjoint files each, inside their own ownership; the other
  packages were done by their primary.
- Wave 3 integration: **done**. 149 library tests + 7 integration tests pass,
  `cargo fmt --check` clean, deser checkout untouched and fully parsed,
  benchmark and dylib sizes re-measured (see the checklist's wave-3 status).
  Open items are the remaining codegen parity and end-to-end derive conformance
  listed in the checklist.
