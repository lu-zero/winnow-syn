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
with only the features that the derive needs. An easier API helps people
switch, but does not excuse being bigger or slower.

We reimplement derives with winnow-syn for three reasons:

- to find the syn features that winnow-syn does not have yet
- to see how winnow-syn does in real use
- to see how good its API is, and what it lacks

deser and winnow-args are only examples. When a port has to work around
winnow-syn, first find out what winnow-syn lacks, and fix it there for every
derive. If the port is just using it badly, fix the port.

The target above is not a claim. [`bench/RESULTS.md`](./bench/RESULTS.md) says
where we are.

## Layout

The tree is in the [README](./README.md#layout). `ports/` and `bench/` are
separate workspaces with their own manifests; the rest is the root workspace.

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

The library and `compat` are independent implementations: do not copy code
from syn, deser, winnow-args or any other project into them. Reading it to
learn how it behaves is fine.

A port in `ports/` may adapt another project's source, because its job is to
match that project's behavior exactly. One that does must keep the upstream
license files and `license` field, name the project, version and license in
the manifest, add a `PROVENANCE.md` saying what was adapted and what changed,
and credit other projects whose code it contains with their copyright lines.

The benchmark also builds the released deser and winnow-args derives. Changes
to them are small patches in `bench/cases/`.

## Working on changes

- Before you start, look for unfinished work in the branches **and worktrees**:
  `git branch -a` and `git worktree list`.
- Do not leave the only copy of any work in `/tmp`.
- Discuss a change to a widely used type or function before you update all of
  its users.
- Never push, open a pull request, comment or publish without approval of the
  exact text or command.

## Releasing

Downstream crates depend on `winnow-syn = "0.2"`, so a patch release must not
break the API: a public shape change is a minor release (`0.x` semver), not a
patch.

1. Decide the version: patch for fixes and additive APIs, minor for a public
   shape change.
2. Bump `version` in `winnow-syn/Cargo.toml`.
3. In `CHANGELOG.md`, rename `## Unreleased` to `## X.Y.Z (YYYY-MM-DD)`; keep a
   breaking change under Changed, with a note saying which release it needs.
4. Update the version the ports and bench pin (`ports/*/Cargo.toml`,
   `bench/cases/*/Cargo.toml`) and their lockfiles, for example
   `cargo update --manifest-path ports/Cargo.toml -p winnow-syn`.
5. `just check` and `just compare <registry>` must pass.
6. Commit as `chore: release X.Y.Z` on `main`.
7. Run `scripts/release.sh` — it validates the tree, runs `just check`, pushes
   the release commit (refusing if local main has diverged or has unpushed
   non-release commits), tags `vX.Y.Z`, publishes to crates.io, renders the
   release card, and creates the GitHub release. Use `--dry-run` to preview
   the plan without changing anything. The script is idempotent: re-running
   after a partial failure skips already-completed steps. It never destroys
   unpushed local commits.
8. Update the downstream consumers when the new version is not picked up
   automatically.

Publishing, tagging and pushing need the owner's approval, like any push.
The script asks for confirmation before irreversible steps; pass `--yes` to
skip the prompt.

## Commits

- Small changes go directly on `main`. Longer work goes on a branch.
- Use [Conventional Commits](https://www.conventionalcommits.org/): `feat`,
  `fix`, `refactor`, `perf`, `docs`, `test`, `style` or `chore`.
- Say what changed and why. The comment limits apply to the message body too.
- Work done with an AI tool has an `Assisted-by: AGENT:MODEL` trailer, not
  `Co-Authored-By`. Only a person can add `Signed-off-by`.
