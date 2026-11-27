# Implementation notes and backstory

How this work was done, why the parallel build is shaped the way it is, and
the story we would tell our creators when they ask where the plan came from.

## 1. How we got here

1. **Review.** We started by measuring the `deser` workspace: 91 MB on disk,
   of which almost all is test and benchmark fixtures; ~143.5k lines of Rust
   in production code; `deser-derive` itself is 8,669 lines in 10 files. The
   derive's syn usage split cleanly into parsing (attributes, `DeriveInput`),
   AST manipulation (generics, bounds, spans) and code generation (`quote!`).
2. **Two benchmark spikes.** In `/home/lu_zero/Sources/deserde-test/` we had two subagents build
   a JSON highlighter and a large portage-style TOML validator, each in
   serde_json/toml and deser versions. Results: serde_json ~1.17× faster on a
   5 MiB JSON document, deser-toml ~1.45× faster on a 2.17 MiB config, stripped
   binaries differing by at most ~200 KB. So neither library dominates; the
   interesting difference is compile-time architecture, not runtime.
3. **The unsynn route.** We spiked replacing `deser-derive`'s attribute parser
   with unsynn 0.3. Idiomatic unsynn turned out to be **quadratic** on a list
   because its transactional `Parse` clones `TokenIter` (O(n) per clone):
   12× slower than syn at 48 attributes. A hand-written linear parser was
   ~3× faster than syn, but unsynn ships no Rust grammar and its companion
   `unsynn-rust` is an incompatible 0.0.0.
4. **The winnow route.** Winnow 1.0.5 parses `&[TokenTree]` directly through
   its generic `Stream`, has no clone trap, and was the fastest parser measured
   (~4× faster than syn on attributes) at the same dylib size as unsynn and
   ~3.5× smaller than syn. It also has no Rust grammar — which is precisely
   the gap we are now filling.
5. **winnow-syn.** We built a feature-gated subset: tokens → attrs/expr/types
   → generics → deser-attrs/derive, with span-aware errors, an AST that owns
   its data, 14 passing tests, a benchmark and dylib-size demos.
6. **The checklist.** Following the `../winnow-args/docs/CHECKLIST.md` format,
   we wrote down everything we have, everything missing for deser, and then
   the *full* Rust grammar inventory with a dependency map showing which
   attribute needs which grammar layer.
7. **This plan.** Only now, with the foundation frozen and the work split into
   files and dependency layers, are we ready to hand subsets to a pool of
   subagents.

## 2. What we learned and applied

- **Measure before porting.** The unsynn idea looked attractive on paper; the
  microbenchmark killed it. Nothing in the plan relies on an unmeasured
  assumption about speed or size.
- **Own the grammar, not the whole language.** A derive needs spans, names,
  types and attribute values — not a complete Rust type checker. `Opaque`
  fallback keeps the parser small and lets support grow form by form.
- **Freeze the foundation.** Every grammar agent depends on `SpanError`,
  `Input`, the token helpers and the feature names. Changing those in parallel
  would invalidate everyone's work, so WP0 is owned by the main agent and
  frozen before wave 1.
- **Dependencies are the schedule.** The attribute dependency map is not
  documentation decoration: `expr` must precede typed names and defaults,
  `path` precedes function attributes, `generics` precedes `bound(...)`, and
  `deser-attrs` only wires those layers together.
- **Parallelism follows file ownership.** Two agents never edit the same file.
  Each work package owns its module(s); children inherit a disjoint file inside
  their parent's area. That is what makes many agents safe, not the sheer
  number of them.
- **The two-child cap is a traceability choice, not a throughput limit.** One
  agent splitting a subset into at most two groups keeps the ownership tree
  shallow (depth two), makes results attributable, and lets a parent finish an
  orphaned group itself.

## 3. How the pool brief is written

Every agent gets the same shape of instruction:

- exact path of the crate and the files it owns, plus the explicit list of
  files it must not touch;
- the frozen foundation API it may call;
- "build the foundation for your subset first: AST types, parser for the core
  forms, and tests";
- the literal rule: *if the workload can be split once the foundation for that
  subset is complete, you may spawn at most two more subagents* to handle the
  different groups of elements in parallel, with no further spawning by
  children;
- the finishing gate: `cargo test --offline` for its package and a short report
  of files, forms, tests and gaps.

The full plan, work-package table and agent counts are in [PLAN.md](./PLAN.md).

## 4. The backstory to tell our creators

> We began with a question about size and speed in a serialization library,
> and ended up designing a grammar from the bottom up. The first measurements
> told us the runtime differences were modest, so we looked instead at what
> the derive macro costs the compiler. We tried to replace syn with a smaller
> parser and found that the obvious candidate was slower in exactly the cases
> that matter, because its convenience layer clones the input; we wrote a
> linear parser and it was fast, but it still could not read Rust syntax. The
> next candidate was fast, small and general enough to read token trees — yet
> it too expected someone else to supply the grammar.
>
> That was the turning point. Rather than port eight thousand lines to a new
> parser in one pass, we built the grammar itself as a small, pay-what-you-use
> crate: a frozen lexical foundation, then feature-gated layers for
> attributes, expressions, paths, generics, types and derive input. We wrote
> a checklist in the same style as our other parser project, listing not only
> what deser needs today but the whole Rust surface we might eventually want,
> and a dependency map that makes the build order obvious.
>
> Only then did we think about parallelism — and even then we planned before
> launching. Nine agents can own nine disjoint modules; each may split its
> subset into at most two groups once its own foundation is green. That gives
> us a ceiling of eighteen concurrent workers without two of them ever
> editing the same file, and a shallow tree whose results we can attribute.
> The cap is deliberately small: we would rather finish a wave with verifiable
> tests than advertise a larger pool we cannot integrate.
>
> The lesson we would tell you is simple: the hard part was never typing the
> parsers. It was deciding what to parse, in what order, who owns each file,
> and which results we trust enough to build on. The plan is the product; the
> agents are just how we pay for it in parallel.

## 5. Status at the time of writing

- Foundation, 14 tests, checklist, plan and these notes: **done**.
- Wave 1 pool: **completed** — nine primaries (WP1–WP9), each with a frozen
  file boundary. WP4 and WP7 used their two-way split inside their own files;
  no central child launches were needed.
- Full grammar inventory and attribute dependency map: **in the checklist**.
- Wave 3 integration: **done** — 176 library + 7 integration tests pass;
  formatting clean; the deser checkout fully parses.
- Final coordinated pass: **done** — `/home/lu_zero/Sources/deserde-test/derive-check` runs deser's own 40-file
  integration suite with winnow-syn-generated derives: 397/397 pass. The derive
  is no longer a spike: it is behaviourally compatible with deser-derive's
  test suite. See `DERIVE-CHECK.md` and `FAILURE-ANALYSIS.md`.
