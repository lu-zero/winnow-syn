# Explicitize: implicit state machines found and refactored

Analysis of this crate and the `winnow-derive-proc` variant of deser-derive
found six real implicit state machines. All six were refactored without
changing behavior; `cargo test --offline` and the 397-test derive harness stay
green after every step.

## What changed

| Machine | Before | After | Commit |
|---|---|---|---|
| Directional attributes | `DeserAttrs` carried mirrored `rename`/`rename_all`/`as` slots plus per-direction slots; comments warned against using the wrong one | Mirrors removed. Plain attributes populate both directional slots; consumers use `*_for(direction)` only | `Remove mirrored directional attribute slots` |
| Adapter forwarding | `forward: Option<_>` + `wraps_derived: bool` duplicated in both emitters | One `AdapterMode::{DerivedOnly,ForwardOnly,WrapDerived}` computed in `codegen` | `Replace adapter forwarding tri-state with AdapterMode` |
| Serialize flatten emitter | `nested_emitter: Option<_>` + `nested_emitter_exhausted: bool` | Generated `__FlattenPhase::{NeedEmitter,Emitting}` enum | `Make flatten emitter phase explicit` |
| Generic bound inference | `has_special` plus `plain`/`adapted` identifier sets and scattered custom/skip checks | `FieldRole::{Plain,Adapted,Skipped,Custom}` classifies each field once | `Classify fields by role for bound inference` |
| Enum representations | Representation recomputed by `repr_of(attrs)` in each emitter | One `EnumPlan { repr, variants }` per direction from `collect_variants` | `Compute one EnumPlan per direction` |
| Deserialize sink routing | `flatten_current`, `used_N` flags and recovery/finish logic interleaved in the sink body | State invariants documented in one place; recovery and finish dispatches named and emitted once | `Name flatten sink recovery and finish transitions` |

## No change

- `open_enum.rs` — linear validate-and-emit pipeline, no cross-state coordination.
- `winnow-derive-proc` — single parse → direction → emit/diagnose dispatch, already explicit.
- Facade and harness crates — no runtime state machines.

## Why these decisions

All six are light refactors: typed enums/roles and named helpers, with no new
library and no generated-runtime shape changes. They improve DX and AX (the
invariants are now visible in types and comments) while keeping generated code
byte-for-byte compatible with the behavior verified by deser's suite. UX is
unchanged except for one real bug the analysis caught during the refactor: a
serialize-only `rename(serialize = "x")` briefly leaked into deserialization;
the slot removal makes that state unrepresentable.

## Verification

```sh
cd /home/lu_zero/Sources/winnow-syn && cargo test --offline
cd /home/lu_zero/Sources/deserde-test/derive-check && cargo test --offline
```

Both suites pass: 176 library + 7 integration tests in `winnow-syn`, 397/397
of deser's integration tests through the derive facade.
