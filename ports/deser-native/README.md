# deser-native

A port of [deser-derive] 0.10.2, the derive behind
[deser](https://github.com/mitsuhiko/deser), from syn to winnow-syn. It
started as a copy of the ports in the deserde-test repository and grew its own
library and macro entry points in one crate.

[deser-derive]: https://crates.io/crates/deser-derive/0.10.2

Upstream is Apache-2.0. The ports always have open enums, so the benchmark
turns them on for the released derive too — they are off by default upstream,
and the numbers do not compare with that smaller build, because it does less.
The files in `tests/` are unit tests (`autotests = false` in the manifest).

`publish = false`: it exists to be benchmarked against the released derive
([bench/](../../bench/README.md), [results](../../bench/RESULTS.md)) and tested
in this tree. Behavior differences are recorded in
[docs/CHECKLIST.md](../../docs/CHECKLIST.md).
