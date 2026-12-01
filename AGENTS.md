# For coding agents

[`CONTRIBUTING.md`](./CONTRIBUTING.md) has the rules for this repository: the
goal, what to run, benchmarks, code and commits. **Read it first.** This file
only adds what agents tend to get wrong.

## Slop warning

This codebase was largely AI-generated. Be skeptical of existing code,
comments and docs: a pattern being there does not make it correct.

## Working here

- **Check claims, including your own.** Passing tests and matching manifests
  have both hidden serious mistakes here. Check what was really built, parsed
  or run before you report it.
- **Read back every change that matters.** After an edit, a commit or a build,
  look at the result, not only at the exit status.
- **Report a mismatch when you find it**, even a small one. Do not reason it
  away.
- Never print files that can hold credentials, such as `~/.cargo/config.toml`.
  Search them only for the setting you need.
- Other repositories are read-only unless you are asked to change them. They
  can have someone else's uncommitted changes, so commit only the files you
  changed, by name.
- The trailer for commits you assist is `Assisted-by: AGENT:MODEL`, for example
  `Assisted-by: Claude:claude-opus-5-5`. Specialized analysis tools go after the
  model; git, cargo and editors are not listed.

## Unslop rules

Enforced. Each is something a past pass got wrong and had to clean up.

**Comments**

- Default to no comment. Add one only when the *why* is non-obvious: a hidden
  constraint, a workaround for a specific bug, an invariant a reader would
  break without warning.
- One sentence beats a paragraph. A comment that needs several paragraphs to
  justify a few lines means the code needs simplifying.
- Never restate what the names already say.
- Never reference the task, a commit, a PR or an issue number, or a session:
  that belongs in the commit message.
- No commented-out code and no `// removed: …` markers; git is the history.
- Hard limits: no comment line over **150 characters**, no paragraph over
  **5 lines** (3 is better). Hitting either means cut, not wrap. Longer
  justification goes in the commit message or `docs/IMPLEMENTATION-NOTES.md`.

**Dead weight**

- No speculative abstraction for a single call site: no knob, trait or
  feature flag without a second caller that needs it today.
- No error handling, fallback or validation for a case the caller's own
  guarantees rule out.
- `#[allow(dead_code)]` does not keep something "just in case": delete it.

**Never downgrade a domain type to make code fast**

- `SharedStr = Cow<'static, str>` is for text that is just text. Keep it as a
  `Cow` even when every current caller happens to own the string; proc-macro2
  cannot lend a `'static` borrow out of a token stream, so do not leak one.
- Generated code must keep deser's `__deser` path, spans and adapter tokens.
  Do not replace a typed AST field with raw tokens to shorten a branch.

**Tests exercise project logic, not the standard library**

- No test whose assertions would hold for any correct implementation of the
  primitive underneath.
- One test at the real decision point (a branch, an edge case, a regression)
  beats a test added so that "added a function, added a test" is true.

**Scope: stay inside what you were asked for**

- When work surfaces a different, deeper subsystem, stop and report before
  editing it. Agreement that an idea has merit is not authorization.
- A signature change that cascades through many call sites is a point to
  confirm the shape before the mechanical part.
- A change that was reverted once needs fresh, explicit confirmation to try
  again.
