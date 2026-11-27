# Failure analysis: winnow-syn derive vs deser's integration suite

`/home/lu_zero/Sources/deserde-test/derive-check/` compiles all 40 copied test modules with derives generated
by winnow-syn. The suite runs **397 tests: 331 pass, 66 fail**. Every failure
is a runtime assertion (event stream, parsed value or error message), not a
syntax or type error. This document groups the 66 by root cause and states
what has to change to clear them.

Reproduce: `cd /home/lu_zero/Sources/deserde-test/derive-check && cargo test --offline --test integration`.
Raw output used for this analysis: `/tmp/opencode/harness-full.txt`.

**Progress after two systematic passes:** 331 → **353 passing**, 66 → **44
failing**. The `winnow-syn` crate itself remains green (176 library tests + 7
integration tests), formatting clean.

**Coordinated completion pass: finished — 44 → 0 failures.** The harness now
runs `397 tests, 0 failed`. Three agents worked on disjoint files with the
harness as the shared gate:
- `src/de.rs` — flatten, one-or-many, collection sinks, update leftovers
- `src/enums.rs` — enum representations, `other`/default variants, variant adapters
- `src/codegen.rs`, `src/ser.rs`, `src/deser_attrs.rs` — directional names,
  skips, `expecting`, raw identifiers, repr discriminants

Each agent may send at most one note to another about a shared API; no other
coordination. File ownership is strict, so their edits cannot collide. Cleared so far: 10 content-shape cases (direct handles for
newtypes, adjacent/untagged branches, tag fields excluded from content), 2
rename-style cases (Unicode kebab-case and unit-variant names), 2 default
cases (explicit defaults start with an empty slot; container defaults use the
container's `Default` for skipped fields), 2 `rename_all_fields` cases, and 5
update cases (real `UpdateFields::update_field` dispatch instead of a null
sink). All 40 test modules still compile.

## 1. Newtype / tuple content shape — 17 failures

**Symptom.** A single-valued variant is wrapped in `SeqStart … SeqEnd` or a
map when the reference emits the value directly:

| Test | got | expected |
|---|---|---|
| `test_enums::test_untagged` | `[SeqStart, 1, SeqEnd]` | `[1]` |
| `test_enums::test_adjacently_tagged` | `c: SeqStart,1,SeqEnd` | `c: 1` |
| `test_adapters::test_enum_variants` | `[SeqStart,1,SeqEnd]` | `[1]` |
| `test_enums::test_skipped_tuple_fields` | `Unit → MapStart,MapEnd` | `Unit → Atom` |
| `test_other::test_external_tag_only` | `MapStart,Other,"foo",MapEnd` | `"foo"` |

Affected: `test_{adapters::test_enum_variants, enums::{test_generics,
test_untagged, test_adjacently_tagged, test_lifetimes_types_and_consts,
test_generic_helper_bounds, test_nesting, test_skipped_tuple_fields,
test_flatten_in_variants, test_untagged_variant_shapes, test_untagged_variants},
names::test_content_aliases, other::{test_adjacently_tagged,
test_external_tag_only, test_non_string_tags, test_external_capture,
test_program_config}, container_as::test_directional_fields}`.

**Needed.** `src/enums.rs` must model deser's `Content::{Newtype,Tuple,Struct,
Unit,Adapted}` instead of deciding from `Shape::Tuple` alone. A single active
field produces a direct `SerializeHandle`, not `SeqSer`; untagged newtypes emit
`Emit::Forward(handle)`; unit variants emit `Atom::Null` or the unit name
without a map. This is already fixed for the *external* representation; the
same fix must be applied to internal, adjacent and untagged branches, and to
the Deserialize-side builders (`__try.variant` closures). **Highest leverage.**

## 2. Naming, rename styles and repr — 11 failures

**Symptom.** `"Circle"` instead of `"circle"` (`rename_all = "lowercase"`),
`R#type` instead of `Type` (raw identifiers), `GROSS_ÄRGER` instead of
`GROSS-ÄRGER` (kebab-case with non-ASCII), missing `maxItems` / `item_id`
fields (aliases and `rename_all_fields`), `High` instead of `3` (`repr`
discriminants), `"unknown"` instead of `"custom"` (other-variant tag), missing
tag for the default variant.

**Needed.** `codegen::field_name` / `name_tokens` / `variant_names` must apply
all eight `RenameAll` styles exactly as deser does, strip raw `r#` prefixes,
handle Unicode correctly, apply `rename_all_fields` to struct-variant fields,
include aliases in the tag matcher, derive discriminants for `#[deser(repr)]`,
and let `#[deser(other)]` use the configured tag name. Most parsing support
already exists in `deser_attrs.rs`; this is emission.

## 3. Skips, defaults and optionals — 8 failures

**Symptom.** `default = expr` and container `default` produce `None`/`0`
instead of the expression's value; skipped fields are still emitted as `null`
or `""`; `skip_serializing_optionals` keeps `second: null`; internally tagged
fields marked skip still appear.

**Needed.** `de.rs`/`ser.rs` must consume `DeserAttrs::default_value()` (raw
tokens) in all finish paths (structs, structs with flatten, tuple fields,
variants), apply container defaults to skipped fields, and honour
`skip_serializing_if` / `skip_serializing_optionals` in emitter arms. Note
`codegen::skipped_value` currently ignores `default_tokens`; the de side has a
local workaround that needs to become the shared helper.

## 4. One-or-many and lexical forms — 6 failures

**Symptom.** `"unexpected string, expected vec"` for fields that accept a
single value or a sequence; repeated keys produce `DuplicateKey`; a repeated
update drops all but the last value; one-element `Vec` fields serialized as
`""`.

**Needed.** Implement deser's one-or-many sink/emit adapters in the generated
code (`__private_collect_empty`, `retain_unknown`, repeated-field collection),
not just in the runtime. Affects `test_lexical::*`, `test_forms::test_one_or_many_multimap`.

## 5. Flatten — 6 failures (plus 4 overlapping with update)

**Symptom.** `InvalidState: failed to deserialize flattened field`, missing
field names in errors, unknown fields rejected instead of forwarded to a
flattened map, flattened internally tagged enums accepted when they should
fail, `no_field_slot` instead of a real sink.

**Needed.** `de.rs` flatten handling must build the same `FlatFields`/`FieldSlot`
structure as deser-derive, forward atoms and unknown keys to the nested sink,
collect duplicate/recovery state, and preserve the flattening field's name in
errors. The Serialize side needs `retain_unknown` and correct `skip_optionals`
propagation.

## 6. Update-in-place — 7 failures

**Symptom.** `Server { port: 80, … }` instead of `8080`, `Some(Tls{…})` instead
of `None`, `10` instead of `1` — the update path does not modify existing
values.

**Needed.** `Deserialize::deserialize_update` is currently a stub
(`SinkHandle::null()`). Generate a real `__deser::de::SinkHandle` that updates
fields in place, including nested structs, enums, options and flattened
fields, mirroring `deser-derive/src/de.rs::derive_update`.

## 7. Variant adapters — 3 failures

**Symptom.** `Unit` emitted as a bare atom where a tagged map with `c: true`
is expected; `Read` includes a skipped `A` value; internally tagged `Point`
uses `a`/`b` instead of renamed `x`/`y`.

**Needed.** Apply variant-level `as` adapters to unit variants, honour field
`skip_serializing` inside adapted variants, and apply variant field renames
before building the adapter's tuple/map.

## 8. Expecting, errors and soundness — 3 failures

**Symptom.** `expecting()` returns `"compatible type"` instead of `"f64"`;
untagged variants rejected with `UnknownVariant` where the reference finds a match; drop and
error-at-every-point soundness checks hit a `None`.

**Needed.** `codegen::expecting` must use the `expecting` attribute and the
field type's `expecting()`; untagged variant matching must try all candidates
with proper recovery; the generated builders must not leak or double-drop
arena sinks.

## Open order and estimate

1. **Content shape (17)** — one focused change in `enums.rs` (and the de
   builders); clears the largest group.
2. **Naming (11)** — mostly one emission helper plus repr.
3. **Skips/defaults (8)** and **one-or-many (6)** — shared helpers in
   `codegen.rs`/`de.rs`.
4. **Flatten (6+)** and **update (7)** — the two genuinely substantial
   generator features; update is currently only a stub.
5. **Variant adapters (3)** and **expecting/errors (3)** — targeted fixes.

The checks that remain after 1–3 are mostly runtime-behaviour parity, not
grammar work: the parser and AST already accept every input in the suite
(1356 attributes, 1681 derive-shaped items, 0 failures).
