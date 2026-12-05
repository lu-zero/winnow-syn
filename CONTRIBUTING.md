# Contributing

This file covers this repository. [`AGENTS.md`](./AGENTS.md) adds rules for
coding agents.

## Goal

**Derives built on winnow-syn must be smaller and faster than the same derives
built on syn**, and at least as correct. We measure this with the deser and
winnow-args derives. For each one, that means:

- less CPU time for a clean build, and for a rebuild of the derive
- less CPU time to expand
- a smaller stripped dylib

It has to hold in `dev`, `release` and fully optimized builds, against syn 3
with only the features that the derive needs. An API that is easier to use is
how people are persuaded to switch, but it does not excuse being bigger or
slower.

We reimplement derives with winnow-syn for three reasons:

- to find the syn features that winnow-syn does not have yet
- to see how winnow-syn does in real use
- to see how good its API is to use, and what it lacks

deser and winnow-args are only examples. When a port has to work around
winnow-syn, first find out what winnow-syn lacks, and fix it there for every
derive. If the port is just using it badly, fix the port.

The target above is not a claim. [`bench/RESULTS.md`](./bench/RESULTS.md) says
where we are.

## Layout

| path | what it is |
|---|---|
| `src/` | the library: tokens, the Rust grammar, attributes, errors and emission |
| `ports/` | derives ported from syn to the library, in their own workspace: args-b, deser-b, thiserror-b, miette-b |
| `compat/` | a syn 3 facade to help with migration; it does not use the library |
| `compat/compiler-check/` | compares the facade with syn inside rustc |
| `tools/syn-compare/` | compares the library with syn on real code |
| `bench/` | the benchmark, in its own workspace; it builds the ports against the released derives |
| `skills/port-syn-derive/` | how to port a derive, with the syn → winnow-syn map and the commands to compare |
| `examples/` | `show` prints a parsed struct; `bench` times parsing against syn |
| `docs/` | [`CHECKLIST.md`](./docs/CHECKLIST.md) is the current status; the `history` branch has the design notes |

## What to run

Run `just` to list the recipes.

| after a change to | run |
|---|---|
| anything | `just check` |
| the parser or the emitter | `just compare <registry>`, with a cargo registry directory |
| anything that can change size or speed | `just bench-quick` before and after, then `just bench` once it is committed |

- `just check` tests the **whole workspace**. Plain `cargo test` only tests the
  root crate.
- `just compare` must report no differences and no panics. If something new is
  rejected, explain why.
- Passing derive tests do not replace `just compare`. They all passed while the
  parser was losing enum variants.
- A test that skips itself is still reported as passed. Do not count it as
  evidence.
- When you test an exported copy of the tree, use an empty target directory.
  Cargo can reuse a build from another copy.

## Benchmarks

`just bench` is the only source of performance numbers.

- **Do not write numbers by hand.** `just bench` generates
  `bench/RESULTS.md`. Other files link to it and do not repeat its numbers. A
  `perf:` commit message can quote them.
- **Never work around a failed check.** If the builds are not comparable, the
  benchmark stops without results. Find out why they are different. A new
  exception needs a reason next to it, and a review.
- **Compare the same features.** Both sides must implement the same version of
  the derive, pass the same tests, and have the same crate structure.
- **Never remove or turn off a derive's features for a benchmark.** If one side
  has fewer, add them to that side.
- **Commit first.** `just bench` refuses to run with uncommitted changes to
  anything it builds. `just bench-quick` allows them, but saves nothing.
- **Report the results that look bad too**, in the same table.
- Changes smaller than the spread between rounds are noise.

[`bench/README.md`](./bench/README.md) explains the checks.

## Code

- `cargo fmt` is clean and `just check` passes in every commit.
- No `unsafe` in the library or `compat`. Generated code can contain it, with
  a comment that says why it is sound.
- No catch-all match arms over our own AST enums. They hide variants that are
  not handled, which is how `Fn(..)` bounds were silently dropped.
- Never lose input silently. If the parser cannot represent something, it keeps
  the tokens or returns an error.
- A bug fix comes with a test that fails without it. When syn has an answer,
  use it as the expected result.
- A new public item has a doc comment. Older ones are still missing some, which
  the checklist tracks.
- Comments say why, not what. No line is over 150 characters and no paragraph
  is over 5 lines. Do not mention tasks, commits or issues.
- Tick an item in `docs/CHECKLIST.md` only when a test covers it. Record a
  deliberate difference from syn under its decisions.

## Dependencies

- A new dependency of the library or `compat`, or a new feature of one, needs
  benchmark results.
- Neither one can depend on syn. Tests, examples, tools and benchmarks can.
- Both use released crates only, without `[patch]`.

## Other projects' code

Do not copy code from syn, deser, winnow-args or any other project into the
library, the ports or `compat`. Reading it to learn how it behaves is fine.

The benchmark also builds the released deser and winnow-args derives. Cargo
fetches them, and checks them against `bench/Cargo.lock`. Changes to them are
small patches in `bench/cases/`.

## Working on changes

- Before you start, look for unfinished work in the branches **and worktrees**:
  `git branch -a` and `git worktree list`.
- Do not leave the only copy of any work in `/tmp`.
- Discuss a change to a widely used type or function before you update all of
  its users.
- Never push, open a pull request, comment or publish without approval of the
  exact text or command.

## Commits

- Small changes go directly on `main`. Longer work goes on a branch.
- Use [Conventional Commits](https://www.conventionalcommits.org/): `feat`,
  `fix`, `refactor`, `perf`, `docs`, `test`, `style` or `chore`.
- Say what changed and why. The comment limits apply to the message body too.
- Work done with an AI tool has an `Assisted-by: AGENT:MODEL` trailer, not
  `Co-Authored-By`. Only a person can add `Signed-off-by`.
