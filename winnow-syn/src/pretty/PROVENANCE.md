# Provenance: `pretty` feature

## Credit

The formatting behavior of this module follows **prettyplease 0.3.0**
by **David Tolnay** (dtolnay@gmail.com), licensed under
**MIT OR Apache-2.0**. prettyplease is the reference implementation
whose output format this module aims to match.

## Development process

This module is a **behavior-compatible reimplementation** of prettyplease,
developed from a specification that was derived with reference access.
The specification described input/output behavior, formatting rules, and
edge cases. The implementation was written from that specification.

This is not a clean-room implementation: the specification was authored
with knowledge of the reference source, and some internal structural
elements (naming conventions, algorithm decomposition) reflect that
influence. The code is original work — no prettyplease source code is
included — but the development process was not fully isolated from the
reference.

## Verification

- 447 test inputs compared against the reference implementation
  (383 expression/type/pattern/path + 64 item-level)
- Byte-identical output achieved after fixing bugs found by black-box
  comparison
- 369 library tests + 14 pretty tests pass

## Known limitations

- **Recursion depth**: deeply nested ASTs (10,000+ levels) overflow the
  stack. The parser itself overflows at ~1,000 nested parentheses, so
  source-level inputs hit the parser limit first. Programmatic AST
  construction can reach the formatter limit directly.
- **Width measurement**: line width is measured in UTF-8 bytes, not
  Unicode characters. Non-ASCII text (CJK, emoji) may wrap earlier than
  expected. This matches prettyplease behavior.
- **Doc comment trailing spaces**: trailing spaces in doc comments are
  trimmed during reconstruction, which changes the `#[doc]` attribute
  value. This matches prettyplease behavior.
