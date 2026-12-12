# Tests

## `compile_fail/`

Text fixtures, one rejected form per file. Each file starts with header
comments:

```
// error: <the exact SpanError::expected string>
// span:   <source text of the token the error points at, or call_site>
// parser: attrs | derive | generics | type | expr
```

`compile_fail.rs` parses the remaining text, requires an error, and asserts the
expected form and the error span. Span comparison uses `error::same_span`,
which is token-exact with proc-macro2's `span-locations` feature, which the
dev-dependencies enable.

`ports/deser-native/tests/` has the same kind of corpus for `#[deser(...)]`, and
the conformance tests against a deser checkout.

## Against syn

`syn_roundtrip.rs` parses inputs with this crate, emits them, and compares the
tokens with what syn 3 produces.
