# Provenance

`bon-native` is a port of [`bon-macros`] 3.10.3 by Elastio Software, the
proc-macro crate behind the [`bon`] crate. It is distributed under the
upstream `MIT OR Apache-2.0` license; `LICENSE-MIT` and `LICENSE-APACHE` are
the upstream license files, and the upstream copyright line is
`Copyright (c) 2024 Elastio Software Inc`.

[`bon-macros`]: https://crates.io/crates/bon-macros/3.10.3
[`bon`]: https://crates.io/crates/bon

## What was adapted

- The module structure: `builder`, `normalization`, `parsing`, `util`,
  `collections`, `error`, `privatize` and the item entry points mirror
  bon-macros.
- The observable behavior: the generated builder API, the accepted
  attributes, the diagnostics and the expanded output.

## What changed

- Parsing uses `winnow-syn` instead of `syn`. `winnow_compat` bridges the
  two, normalizing token input and converting errors.
- The meta-derive layer in `winnow_syn::meta` replaces `darling` for reading
  the macro's configuration attributes.
- The tests and snapshots were adapted to this tree.
