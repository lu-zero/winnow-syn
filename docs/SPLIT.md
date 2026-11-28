# Split: winnow-syn proper vs deser-derive-with-winnow-syn

`winnow-syn` is a general Rust-syntax subset for derive macros. The deser
semantics and code generation that were built on it live in the separate
`deser-derive-winnow` crate in this workspace.

## winnow-syn proper (root crate)

- `lib.rs` — `Input = &[TokenTree]`, `SpanError`, `SharedStr`, token helpers,
  `PResult`, feature gates
- `path.rs` — paths, qself, generic arguments
- `generics.rs` — params, bounds, where clauses, HRTB, const generics
- `ty.rs` — the type grammar and `ArrayLen`
- `expr.rs`, `expr_ops.rs`, `expr_control.rs` — full expression grammar
- `pat.rs` — patterns and guards
- `item.rs` — item forms through `impl` blocks
- `attrs.rs`, `meta.rs` — attributes, nested meta, cfg predicates, doc comments
- `derive.rs` — generic `DeriveInput`, fields, variants, visibility
- `emit.rs` — token rendering shared with downstream derives
  (`type_tokens`, `expr_tokens`, `path_tokens`, where clauses, name styles)
- `error.rs`, `error_lex.rs` — `Spanned`, span helpers, token-exact errors

## deser-derive-winnow (separate crate)

- `deser_attrs.rs` — every `#[deser(...)]` name, directional value and hint
- `derive_levels.rs`, `deser_rules.rs` — level/kind validation, forwarding
  checks, direction-resolved input
- `codegen.rs` — deser-specific entry points (`expand_*`), adapter modes,
  generics inference, naming helpers, field sinks
- `ser.rs`, `de.rs`, `enums.rs` — impl generation, all four enum
  representations, flatten/update/collections
- `open_enum.rs` — `#[deser::open_enum]` / `#[deser::variant]`

## Boundary rules

- The generic crate never imports the deser crate. Deser code imports
  `winnow_syn::{derive, emit, error, ...}`.
- `Spanned` impls for deser-owned types and `render_policy_diagnostics` live
  in the deser crate; the generic crate has no knowledge of `DeserAttrs`.
- `deser::Direction` and the codegen `Direction` live together in the deser
  crate; no `From` impl crosses the boundary.
- The proc-macro wrapper in `../deserde-test/derive-check/winnow-derive-proc`
  depends on both crates: parsing comes from `winnow-syn`, expansion from
  `deser-derive-winnow`.

The split keeps the same behavior: the 397-test derive harness is the gate.
