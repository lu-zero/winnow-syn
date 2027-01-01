# Provenance

`args-native` is a port of [`winnow-args-derive`] 0.6.8 by Luca Barbato, the
proc-macro crate behind [`winnow-args`]. It is distributed under the upstream
`MIT OR Apache-2.0` license; `LICENSE-MIT` and `LICENSE-APACHE` are the
upstream license files, and the upstream copyright line is
`Copyright (c) 2026 Luca Barbato`.

[`winnow-args-derive`]: https://crates.io/crates/winnow-args-derive/0.6.8
[`winnow-args`]: https://github.com/lu-zero/winnow-args

## What was adapted

- The module structure: `arg_group`, `args`, `common`, `grammar`, `occurrence`,
  `spec`, `subcommand` and `value_enum` mirror the released derive.
- The observable behavior: the accepted attributes, the generated code and the
  diagnostics.

## What changed

- Parsing and emission use winnow-syn's native AST and emit APIs instead of
  `syn`; there is no syn-shaped shim in this crate.
- It started as a copy of the port in the `deserde-test` repository at
  `3740ee9`.
- The differences that remain are error message texts and spans, recorded in
  `docs/CHECKLIST.md`.
