# WP8 diagnostics and conformance tests

## `compile_fail/`

Text fixtures, one rejected form per file. Each file starts with header
comments:

```
// error: <the exact SpanError::expected string>
// span:   <source text of the token the error points at, or call_site>
// parser: attrs | deser | derive | generics | type | expr
// level:  Container | Variant | NamedField | UnnamedField   (deser only)
```

`compile_fail.rs` parses the remaining text, requires an error, and asserts the
expected form and the error span. Span comparison uses `error::same_span`,
which is token-exact when proc-macro2's `span-locations` feature is enabled
(the manifest enables it); on a build without that feature the marker still
records the intended token and the assertion falls back to the debug span key.

## Conformance

`conformance.rs` walks `/home/lu_zero/Sources/deser` **read only**, extracts
`#[deser(...)]` attribute bodies and `#[derive(...)]` struct/enum/union items
with a comment/string-aware scanner, parses them with this crate, and prints
counts and the location of each failure (`cargo test --offline --test
conformance -- --nocapture`).

Excluded from the pass/fail tally, and reported separately:

* `deser/src/derive_errors.rs` and `deser/src/open_enum_errors.rs`: deliberate
  `compile_fail` doctests;
* paths containing `compile_fail`, `compile-fail` or `/ui/`;
* `quote!` templates with `...` or `$` placeholders, which are not real
  attribute bodies or items.

`conformance_smoke.rs` pins a handful of real deser spellings as literal
strings so the basic surface stays tested even when that checkout is absent.
