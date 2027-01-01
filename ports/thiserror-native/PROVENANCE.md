# Provenance

`thiserror-native` is a port of [`thiserror`] 2.0.21 by David Tolnay. The
derive's code lives in [`thiserror-impl`], the proc-macro crate of the same
project, which the `thiserror` facade pins exactly (`=2.0.21`). It is
distributed under the upstream `MIT OR Apache-2.0` license; `LICENSE-MIT` and
`LICENSE-APACHE` are the upstream license files, copied verbatim (identical in
the two crates; the MIT file carries no copyright line).

[`thiserror`]: https://crates.io/crates/thiserror/2.0.21
[`thiserror-impl`]: https://crates.io/crates/thiserror-impl/2.0.21

## What was adapted

- The module structure follows thiserror-impl's (`ast`, `attr`, `expand`,
  `fmt`, `generics`, `prop`, `scan_expr`, `valid` and the rest), so the two
  can be read side by side.
- The observable behavior: the generated impls, the accepted attributes and
  the diagnostics. Format arguments are scanned with the derive's own state
  machine rather than parsed as expressions, as the released derive does
  without syn's `full` feature.

## What changed

- Parsing uses `winnow-syn` instead of `syn`.
- The version stays 2.0.21 to match the `thiserror` runtime: its build script
  names the private module `__private<patch>` after its own patch version, and
  the port emits the same name from its own `CARGO_PKG_VERSION_PATCH`.
