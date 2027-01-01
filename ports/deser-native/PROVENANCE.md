# Provenance

`deser-native` is a port of [`deser-derive`] 0.10.2 by Armin Ronacher, the
proc-macro crate behind [`deser`]. It is distributed under the upstream
`Apache-2.0` license; `LICENSE` is the upstream license file, copied verbatim.

[`deser-derive`]: https://crates.io/crates/deser-derive/0.10.2
[`deser`]: https://github.com/mitsuhiko/deser

## What was adapted

- The module structure: `codegen`, `de`, `ser`, `enums`, `open_enum`,
  `derive_levels` and `deser_attrs` mirror the released derive.
- The observable behavior: the accepted attributes, the generated code and the
  diagnostics.

## What changed

- The modules import `winnow-syn` directly instead of `syn`; there is no
  `crate::attrs` / `crate::ty` re-export layer.
- It started as a copy of the port in the `deserde-test` repository at
  `3740ee9`, with a new `src/lib.rs` that joins the library and its macros in
  one crate.
- The port always has open enums, which are off by default in the released
  derive.
