# Changelog

## 0.1.0 (2026-12-12)

The first release.

### Added

- Derive input parsing: `DeriveInput`, fields, variants, attributes, generics
  and `where` clauses, with span-bearing `SpanError`s.
- The wider grammar behind `full`: types, paths, generic arguments,
  expressions, patterns, items, attributes, `cfg_attr` and diagnostics.
- Cargo features for each layer: `grammar`, `attrs`, `types`, `generics`,
  `derive`, `diagnostics`, `attr-values`, `meta`, `expr`, `pat` and `item`.
- Grammar helpers over borrowed tokens (`Tokens`): `key`, `eq`, `parens`,
  `braces`, `brackets`, `list`, `lit_str`, `lit_bool`, `lit_int`/`LitInt`,
  `lit`/`Lit`, `lit_char`, `ident`/`any_ident`, `keyword`, `punct`,
  `lifetime`/`Lifetime` and `unquote_char`.
- `winnow-syn-compat`, a syn 3 facade for migrating an existing derive, and
  `winnow-syn-compat/compiler-check`, which compares it with syn inside rustc.
- Four derives ported in `ports/`, against winnow-args 0.6.5, deser 0.10.2,
  thiserror 2.0.21 and miette 7.6.0, with the suites that check them.
- A benchmark comparing each port with the released derive on syn, in three
  profiles, with its results and figures in the README.

### Notes

- The minimum supported Rust version is 1.71.
- `bench/RESULTS.md` records where winnow-syn is behind as well as ahead; the
  syn-compatibility facade is the one case that is slower to build than syn.
- Not represented yet: `Expr::Group`, `Type::Group`, `Pat::Type` and
  `Pat::Guard`. [docs/CHECKLIST.md](docs/CHECKLIST.md) has the open work.
