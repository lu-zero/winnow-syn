# Provenance

`miette-native` is a port of [`miette-derive`] 7.6.0 by Kat Marchán, the
proc-macro crate behind [`miette`]. It is distributed under the upstream
`Apache-2.0` license; `LICENSE` is the upstream license file, copied verbatim.

[`miette-derive`]: https://crates.io/crates/miette-derive/7.6.0
[`miette`]: https://github.com/zkat/miette

## What was adapted

- The module structure follows miette-derive's (`diagnostic`,
  `diagnostic_arg`, `diagnostic_source`, `code`, `fmt`, `forward`, `help`,
  `label`, `related`, `severity`, `source_code`, `url` and the rest), so the
  two can be read side by side.
- The observable behavior: the accepted attributes, the generated code and the
  diagnostics.

## What changed

- Parsing uses `winnow-syn` instead of `syn`.
